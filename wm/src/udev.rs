//! Running on real hardware, started from the login screen or a TTY:
//! the GPU draws straight to the screens, libinput reads keyboards and mice,
//! and logind (through libseat) hands over the devices.
//!
//! One GPU renders everything; screens on other GPUs still work through it.

use std::{collections::HashMap, io::Read, path::Path, time::Duration};

use smithay::{
    backend::{
        allocator::{
            dmabuf::Dmabuf,
            format::FormatSet,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
            Fourcc, Modifier,
        },
        drm::{
            compositor::FrameFlags,
            exporter::gbm::GbmFramebufferExporter,
            output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements},
            DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, NodeType,
        },
        egl::{EGLDevice, EGLDisplay},
        input::InputEvent,
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{
            element::{
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                surface::render_elements_from_surface_tree,
                Kind,
            },
            gles::GlesRenderer,
            multigpu::{gbm::GbmGlesBackend, GpuManager, MultiRenderer},
            ImportDma, ImportMemWl,
        },
        session::{libseat::LibSeatSession, Event as SessionEvent, Session},
        udev::{all_gpus, primary_gpu, UdevBackend, UdevEvent},
    },
    delegate_dmabuf,
    desktop::{layer_map_for_output, utils::OutputPresentationFeedback},
    input::pointer::{CursorImageAttributes, CursorImageStatus},
    output::{Mode as WlMode, Output, PhysicalProperties, Subpixel},
    reexports::{
        calloop::EventLoop,
        drm::control::{connector, crtc, Device as _, ModeTypeFlags},
        input::Libinput,
        rustix::fs::OFlags,
        wayland_server::backend::GlobalId,
    },
    utils::{DeviceFd, IsAlive, Scale, Transform},
    wayland::{
        compositor::with_states,
        dmabuf::{DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
    },
};
use tracing::{error, info, warn};

use crate::{actions::Action, render::WmElement, state::Wm, CalloopData};

type UdevRenderer<'a> = MultiRenderer<'a, 'a, GbmGlesBackend<GlesRenderer, DrmDeviceFd>, GbmGlesBackend<GlesRenderer, DrmDeviceFd>>;

type Out = DrmOutput<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, Option<OutputPresentationFeedback>, DrmDeviceFd>;

const FORMATS: &[Fourcc] = &[Fourcc::Abgr8888, Fourcc::Argb8888];

pub struct UdevData {
    pub session: LibSeatSession,
    primary_gpu: DrmNode,
    gpus: GpuManager<GbmGlesBackend<GlesRenderer, DrmDeviceFd>>,
    devices: HashMap<DrmNode, Device>,
    cursor: Cursor,
}

struct Device {
    manager: DrmOutputManager<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, Option<OutputPresentationFeedback>, DrmDeviceFd>,
    render_node: Option<DrmNode>,
    screens: HashMap<crtc::Handle, Screen>,
    /// Connectors we already set up, with their crtc.
    connected: HashMap<connector::Handle, crtc::Handle>,
}

struct Screen {
    output: Output,
    drm_output: Out,
    global: GlobalId,
    /// A frame was queued and its vblank has not come yet.
    pending: bool,
}

// ---------- dmabuf (GPU buffers from apps)

impl DmabufHandler for Wm {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf.as_mut().expect("dmabuf on hardware only").0
    }

    fn dmabuf_imported(&mut self, _global: &DmabufGlobal, _dmabuf: Dmabuf, notifier: ImportNotifier) {
        // The renderer imports the buffer when it first draws it.
        let _ = notifier.successful::<Wm>();
    }
}
delegate_dmabuf!(Wm);

// ---------- start

pub fn init_udev(event_loop: &mut EventLoop<'static, CalloopData>, data: &mut CalloopData) -> Result<(), Box<dyn std::error::Error>> {
    let (session, notifier) = LibSeatSession::new().map_err(|e| format!("cannot open a session (run from a TTY or the login screen): {e}"))?;
    let seat = session.seat();

    let primary_gpu = std::env::var("ADVINA_DRM_DEVICE")
        .ok()
        .and_then(|p| DrmNode::from_path(p).ok())
        .or_else(|| {
            primary_gpu(&seat)
                .ok()
                .flatten()
                .and_then(|p| DrmNode::from_path(p).ok()?.node_with_type(NodeType::Render)?.ok())
        })
        .or_else(|| all_gpus(&seat).ok()?.into_iter().find_map(|p| DrmNode::from_path(p).ok()))
        .ok_or("no GPU found")?;
    info!("using {primary_gpu} as the main GPU");

    let gpus = GpuManager::new(GbmGlesBackend::default())?;
    data.udev = Some(UdevData { session, primary_gpu, gpus, devices: HashMap::new(), cursor: Cursor::load() });

    // Screens.
    let udev_backend = UdevBackend::new(&seat)?;
    for (device_id, path) in udev_backend.device_list() {
        if let Ok(node) = DrmNode::from_dev_id(device_id) {
            if let Err(e) = device_added(data, node, path) {
                warn!("skipping GPU {node}: {e}");
            }
        }
    }
    if data.udev.as_ref().unwrap().devices.is_empty() {
        return Err("no usable screen".into());
    }
    event_loop.handle().insert_source(udev_backend, |event, _, data| match event {
        UdevEvent::Added { device_id, path } => {
            if let Ok(node) = DrmNode::from_dev_id(device_id) {
                if let Err(e) = device_added(data, node, &path) {
                    warn!("skipping GPU {node}: {e}");
                }
            }
        }
        UdevEvent::Changed { device_id } => {
            if let Ok(node) = DrmNode::from_dev_id(device_id) {
                scan_connectors(data, node);
            }
        }
        UdevEvent::Removed { device_id } => {
            if let Ok(node) = DrmNode::from_dev_id(device_id) {
                device_removed(data, node);
            }
        }
    })?;

    // App buffers in GPU memory.
    {
        let udev = data.udev.as_mut().unwrap();
        let renderer = udev.gpus.single_renderer(&udev.primary_gpu)?;
        data.state.shm_state.update_formats(renderer.shm_formats());
        let formats = renderer.dmabuf_formats();
        let feedback = DmabufFeedbackBuilder::new(udev.primary_gpu.dev_id(), formats).build()?;
        let mut state = DmabufState::new();
        let global = state.create_global_with_default_feedback::<Wm>(&data.state.display_handle, &feedback);
        data.state.dmabuf = Some((state, global));
    }

    // Keyboards, mice, touchpads.
    let mut libinput = Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(data.udev.as_ref().unwrap().session.clone().into());
    libinput.udev_assign_seat(&seat).map_err(|_| "cannot read input devices")?;
    let input_backend = LibinputInputBackend::new(libinput.clone());
    event_loop.handle().insert_source(input_backend, |mut event, _, data| {
        match &mut event {
            InputEvent::DeviceAdded { device } => {
                crate::input::configure_device(device.clone(), &data.state.theme);
                data.state.input_devices.push(device.clone());
            }
            InputEvent::DeviceRemoved { device } => data.state.input_devices.retain(|d| d != device),
            _ => {}
        }
        if let Some(Action::Vt(n)) = data.state.process_input_event(event) {
            if let Some(udev) = data.udev.as_mut() {
                let _ = udev.session.change_vt(n);
            }
        }
    })?;

    // Switching to another TTY and back.
    event_loop.handle().insert_source(notifier, move |event, _, data| match event {
        SessionEvent::PauseSession => {
            libinput.suspend();
            if let Some(udev) = data.udev.as_mut() {
                for d in udev.devices.values_mut() {
                    d.manager.pause();
                }
            }
        }
        SessionEvent::ActivateSession => {
            let _ = libinput.resume();
            if let Some(udev) = data.udev.as_mut() {
                for d in udev.devices.values_mut() {
                    if let Err(e) = d.manager.activate(false) {
                        error!("cannot take the screen back: {e}");
                    }
                    for s in d.screens.values_mut() {
                        s.pending = false;
                    }
                }
            }
            data.state.redraw();
            render_all(data);
        }
    })?;

    data.state.redraw();
    Ok(())
}

fn device_added(data: &mut CalloopData, node: DrmNode, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let udev = data.udev.as_mut().unwrap();
    let fd = udev.session.open(path, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK)?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let (drm, notifier) = DrmDevice::new(fd.clone(), true)?;
    let gbm = GbmDevice::new(fd)?;

    data.state.loop_handle.insert_source(notifier, move |event, _, data| match event {
        DrmEvent::VBlank(crtc) => frame_done(data, node, crtc),
        DrmEvent::Error(e) => error!("screen error: {e:?}"),
    })?;

    // Can this GPU draw? (A display-only device is drawn by the main GPU.)
    let render_node = (|| {
        let display = unsafe { EGLDisplay::new(gbm.clone()).ok()? };
        let egl = EGLDevice::device_for_display(&display).ok()?;
        if egl.is_software() {
            return None;
        }
        let render_node = egl.try_get_render_node().ok().flatten().unwrap_or(node);
        udev.gpus.as_mut().add_node(render_node, gbm.clone()).ok()?;
        Some(render_node)
    })();

    let allocator = match render_node {
        Some(_) => GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT),
        None => udev
            .devices
            .values()
            .find(|d| d.render_node == Some(udev.primary_gpu))
            .map(|d| d.manager.allocator().clone())
            .ok_or("no GPU to draw this screen")?,
    };
    let exporter = GbmFramebufferExporter::new(gbm.clone(), render_node);
    let mut renderer = udev.gpus.single_renderer(&render_node.unwrap_or(udev.primary_gpu))?;
    let render_formats = renderer
        .as_mut()
        .egl_context()
        .dmabuf_render_formats()
        .iter()
        .filter(|f| render_node.is_some() || f.modifier == Modifier::Linear)
        .copied()
        .collect::<FormatSet>();
    let manager = DrmOutputManager::new(drm, allocator, exporter, Some(gbm), FORMATS.iter().copied(), render_formats);
    udev.devices.insert(node, Device { manager, render_node, screens: HashMap::new(), connected: HashMap::new() });
    scan_connectors(data, node);
    Ok(())
}

fn device_removed(data: &mut CalloopData, node: DrmNode) {
    let Some(udev) = data.udev.as_mut() else { return };
    if let Some(device) = udev.devices.remove(&node) {
        for (_, s) in device.screens {
            data.state.space.unmap_output(&s.output);
            data.state.display_handle.remove_global::<Wm>(s.global);
        }
        if let Some(rn) = device.render_node {
            udev.gpus.as_mut().remove_node(&rn);
        }
    }
    data.state.redraw();
}

/// Find plugged and unplugged screens.
fn scan_connectors(data: &mut CalloopData, node: DrmNode) {
    let Some(udev) = data.udev.as_mut() else { return };
    let Some(device) = udev.devices.get_mut(&node) else { return };
    let drm = device.manager.device();
    let Ok(res) = drm.resource_handles() else { return };
    let infos: Vec<connector::Info> = res.connectors().iter().filter_map(|c| drm.get_connector(*c, true).ok()).collect();

    // Unplugged.
    let gone: Vec<connector::Handle> = device
        .connected
        .keys()
        .filter(|h| infos.iter().find(|i| i.handle() == **h).map(|i| i.state() != connector::State::Connected).unwrap_or(true))
        .copied()
        .collect();
    for h in gone {
        if let Some(crtc) = device.connected.remove(&h) {
            if let Some(s) = device.screens.remove(&crtc) {
                data.state.space.unmap_output(&s.output);
                data.state.display_handle.remove_global::<Wm>(s.global);
            }
        }
    }

    // Plugged: pick a free crtc for each new screen, then light them up.
    let mut to_connect = Vec::new();
    for info in infos {
        if info.state() != connector::State::Connected || device.connected.contains_key(&info.handle()) {
            continue;
        }
        let used: Vec<crtc::Handle> = device.connected.values().copied().collect();
        let crtc = info
            .encoders()
            .iter()
            .filter_map(|e| drm.get_encoder(*e).ok())
            .flat_map(|enc| res.filter_crtcs(enc.possible_crtcs()))
            .find(|c| !used.contains(c) && !to_connect.iter().any(|(_, t)| t == c));
        if let Some(crtc) = crtc {
            to_connect.push((info, crtc));
        }
    }
    for (info, crtc) in &to_connect {
        device.connected.insert(info.handle(), *crtc);
    }
    for (info, crtc) in to_connect {
        connector_connected(data, node, info, crtc);
    }
    arrange_outputs(&mut data.state);
    data.state.redraw();
}

fn connector_connected(data: &mut CalloopData, node: DrmNode, info: connector::Info, crtc: crtc::Handle) {
    let udev = data.udev.as_mut().unwrap();
    let primary = udev.primary_gpu;
    let device = udev.devices.get_mut(&node).unwrap();
    let Some(&mode) = info
        .modes()
        .iter()
        .find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))
        .or_else(|| info.modes().first())
    else {
        return;
    };
    let name = format!("{}-{}", info.interface().as_str(), info.interface_id());
    let (mm_w, mm_h) = info.size().unwrap_or((0, 0));
    let output = Output::new(
        name.clone(),
        PhysicalProperties { size: (mm_w as i32, mm_h as i32).into(), subpixel: Subpixel::Unknown, make: "advina".into(), model: name.clone() },
    );
    let global = output.create_global::<Wm>(&data.state.display_handle);
    let wl_mode = WlMode::from(mode);
    output.set_preferred(wl_mode);
    let scale = match data.state.theme.scale {
        s if s > 0.0 => smithay::output::Scale::Fractional(s),
        _ => smithay::output::Scale::Integer(guess_scale(&info, mode.size())),
    };
    output.change_current_state(Some(wl_mode), Some(Transform::Normal), Some(scale), None);

    let mut renderer = match udev.gpus.single_renderer(&device.render_node.unwrap_or(primary)) {
        Ok(r) => r,
        Err(e) => {
            warn!("no renderer for {name}: {e}");
            return;
        }
    };
    let planes = device.manager.device().planes(&crtc).ok();
    let drm_output = match device.manager.initialize_output::<_, WmElement<UdevRenderer<'_>>>(
        crtc,
        mode,
        &[info.handle()],
        &output,
        planes,
        &mut renderer,
        &DrmOutputRenderElements::default(),
    ) {
        Ok(o) => o,
        Err(e) => {
            warn!("cannot light up {name}: {e}");
            return;
        }
    };
    info!("screen {name}: {}x{}", mode.size().0, mode.size().1);
    device.screens.insert(crtc, Screen { output: output.clone(), drm_output, global, pending: false });
    // Put it to the right of the others.
    let x: i32 = data.state.space.outputs().filter_map(|o| data.state.space.output_geometry(o)).map(|g| g.size.w).sum();
    data.state.space.map_output(&output, (x, 0));
}

/// Scale 2 for very dense laptop screens, otherwise 1.
fn guess_scale(info: &connector::Info, size: (u16, u16)) -> i32 {
    let Some((mm_w, _)) = info.size() else { return 1 };
    if mm_w == 0 {
        return 1;
    }
    let dpi = size.0 as f32 / (mm_w as f32 / 25.4);
    if dpi > 190.0 && size.0 >= 2560 {
        2
    } else {
        1
    }
}

fn arrange_outputs(wm: &mut Wm) {
    let mut x = 0;
    for o in wm.space.outputs().cloned().collect::<Vec<_>>() {
        wm.space.map_output(&o, (x, 0));
        layer_map_for_output(&o).arrange();
        x += wm.space.output_geometry(&o).map(|g| g.size.w).unwrap_or(0);
    }
}

// ---------- drawing

fn frame_done(data: &mut CalloopData, node: DrmNode, crtc: crtc::Handle) {
    let Some(udev) = data.udev.as_mut() else { return };
    let Some(screen) = udev.devices.get_mut(&node).and_then(|d| d.screens.get_mut(&crtc)) else { return };
    if let Err(e) = screen.drm_output.frame_submitted() {
        warn!("frame error: {e}");
    }
    screen.pending = false;
    if data.state.needs_redraw {
        render_screen(data, node, crtc);
    }
}

/// Called after every batch of events: draw if something changed.
pub fn render_if_needed(data: &mut CalloopData) {
    if data.udev.is_some() && data.state.needs_redraw {
        render_all(data);
    }
}

fn render_all(data: &mut CalloopData) {
    let Some(udev) = data.udev.as_ref() else { return };
    if !udev.session.is_active() {
        return;
    }
    let targets: Vec<(DrmNode, crtc::Handle)> = udev.devices.iter().flat_map(|(n, d)| d.screens.keys().map(move |c| (*n, *c))).collect();
    data.state.needs_redraw = false;
    for (n, c) in targets {
        render_screen(data, n, c);
    }
    if crate::render::take_animating() {
        data.state.needs_redraw = true;
    }
}

fn render_screen(data: &mut CalloopData, node: DrmNode, crtc: crtc::Handle) {
    let wm = &mut data.state;
    let Some(udev) = data.udev.as_mut() else { return };
    let primary = udev.primary_gpu;
    let Some(device) = udev.devices.get_mut(&node) else { return };
    let Some(screen) = device.screens.get_mut(&crtc) else { return };
    if screen.pending {
        // Drawn again when the screen is ready (frame_done).
        wm.needs_redraw = true;
        return;
    }
    let render_node = device.render_node.unwrap_or(primary);
    let renderer = if render_node == primary {
        udev.gpus.single_renderer(&render_node)
    } else {
        udev.gpus.renderer(&primary, &render_node, screen.drm_output.format())
    };
    let mut renderer = match renderer {
        Ok(r) => r,
        Err(e) => {
            warn!("renderer: {e}");
            return;
        }
    };

    let output = screen.output.clone();
    let cursor = cursor_elements(wm, &mut udev.cursor, &mut renderer, &output);
    let elements = crate::render::output_elements(wm, &mut renderer, &output, cursor);
    match screen.drm_output.render_frame(&mut renderer, &elements, wm.theme.background_f32(), FrameFlags::DEFAULT) {
        Ok(result) => {
            if !result.is_empty {
                match screen.drm_output.queue_frame(None) {
                    Ok(()) => screen.pending = true,
                    Err(e) => warn!("queue frame: {e}"),
                }
            }
        }
        Err(e) => warn!("render: {e}"),
    }
    send_frames(wm, &output);
}

/// Tell apps on this screen they may draw their next frame.
fn send_frames(wm: &Wm, output: &Output) {
    let time = wm.start_time.elapsed();
    for w in wm.space.elements() {
        w.send_frame(output, time, Some(Duration::ZERO), |_, _| Some(output.clone()));
    }
    for l in layer_map_for_output(output).layers() {
        l.send_frame(output, time, Some(Duration::ZERO), |_, _| Some(output.clone()));
    }
    crate::lock::send_frames(wm, output);
    if let CursorImageStatus::Surface(s) = &wm.cursor_status {
        smithay::desktop::utils::send_frames_surface_tree(s, output, time, Some(Duration::ZERO), |_, _| Some(output.clone()));
    }
}

fn cursor_elements<'a>(wm: &mut Wm, cursor: &mut Cursor, renderer: &mut UdevRenderer<'a>, output: &Output) -> Vec<WmElement<UdevRenderer<'a>>> {
    let Some(geo) = wm.space.output_geometry(output) else { return vec![] };
    let pos = wm.seat.get_pointer().unwrap().current_location();
    if !geo.to_f64().contains(pos) {
        return vec![];
    }
    let scale = Scale::from(output.current_scale().fractional_scale());
    let rel = pos - geo.loc.to_f64();
    if let CursorImageStatus::Surface(s) = &wm.cursor_status {
        if s.alive() {
            let hotspot = with_states(s, |st| {
                st.data_map.get::<std::sync::Mutex<CursorImageAttributes>>().map(|a| a.lock().unwrap().hotspot).unwrap_or_default()
            });
            let loc = (rel - hotspot.to_f64()).to_physical(scale).to_i32_round();
            return render_elements_from_surface_tree(renderer, s, loc, scale, 1.0, Kind::Cursor);
        }
        wm.cursor_status = CursorImageStatus::default_named();
    }
    if matches!(wm.cursor_status, CursorImageStatus::Hidden) {
        return vec![];
    }
    let (buf, hot) = cursor.image(scale.x.max(1.0) as u32);
    let loc = rel.to_physical(scale) - smithay::utils::Point::<f64, smithay::utils::Physical>::from((hot.0 as f64, hot.1 as f64));
    match MemoryRenderBufferRenderElement::from_buffer(renderer, loc, &buf, None, None, None, Kind::Cursor) {
        Ok(e) => vec![WmElement::Memory(e)],
        Err(_) => vec![],
    }
}

// ---------- cursor

pub struct Cursor {
    images: Vec<xcursor::parser::Image>,
    size: u32,
    cache: Option<(u32, MemoryRenderBuffer)>,
}

impl Cursor {
    fn load() -> Cursor {
        let theme = std::env::var("XCURSOR_THEME").unwrap_or_else(|_| "default".into());
        let size = std::env::var("XCURSOR_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
        let images = xcursor::CursorTheme::load(&theme)
            .load_icon("default")
            .or_else(|| xcursor::CursorTheme::load("Adwaita").load_icon("default"))
            .and_then(|p| {
                let mut data = Vec::new();
                std::fs::File::open(p).ok()?.read_to_end(&mut data).ok()?;
                xcursor::parser::parse_xcursor(&data)
            })
            .unwrap_or_else(|| {
                vec![xcursor::parser::Image {
                    size: 32,
                    width: 64,
                    height: 64,
                    xhot: 1,
                    yhot: 1,
                    delay: 1,
                    pixels_rgba: include_bytes!("../resources/cursor.rgba").to_vec(),
                    pixels_argb: vec![],
                }]
            });
        Cursor { images, size, cache: None }
    }

    /// The arrow picture and its hotspot.
    fn image(&mut self, scale: u32) -> (MemoryRenderBuffer, (i32, i32)) {
        let want = self.size * scale;
        let img = self.images.iter().min_by_key(|i| (i.size as i32 - want as i32).abs()).unwrap();
        let hot = (img.xhot as i32, img.yhot as i32);
        if self.cache.as_ref().map(|c| c.0) != Some(img.size) {
            let buf = MemoryRenderBuffer::from_slice(&img.pixels_rgba, Fourcc::Argb8888, (img.width as i32, img.height as i32), 1, Transform::Normal, None);
            self.cache = Some((img.size, buf));
        }
        (self.cache.as_ref().unwrap().1.clone(), hot)
    }
}

