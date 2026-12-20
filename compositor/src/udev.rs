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

/// Screen buffer formats, best first. The opaque ones come first: every
/// Intel, AMD and NVIDIA display engine can show them, while some older ones
/// cannot show the formats with alpha on the main plane.
const FORMATS: &[Fourcc] = &[Fourcc::Xrgb8888, Fourcc::Xbgr8888, Fourcc::Argb8888, Fourcc::Abgr8888];

/// Why there is no picture, in words a person can act on.
fn gpu_hint() -> String {
    let read = |p: &str| std::fs::read_to_string(p).map(|s| s.trim().to_string()).ok();
    if read("/sys/module/nvidia/version").is_some() {
        if read("/sys/module/nvidia_drm/parameters/modeset").as_deref() == Some("N") {
            return "the NVIDIA driver runs without modesetting: add nvidia-drm.modeset=1 to the kernel parameters, then restart".into();
        }
        if let Some(v) = read("/sys/module/nvidia/version") {
            let major: u32 = v.split('.').next().and_then(|m| m.parse().ok()).unwrap_or(0);
            if major > 0 && major < 495 {
                return format!("the NVIDIA driver {v} is too old for Wayland: version 495 or newer is needed (535 or newer recommended)");
            }
        }
    }
    if !std::path::Path::new("/dev/dri").exists() {
        return "no /dev/dri: the graphics driver is not loaded (on a virtual machine, turn on 3D acceleration or use virtio-gpu)".into();
    }
    "check that the graphics driver is installed (mesa for Intel and AMD, the proprietary driver 535+ or nouveau for NVIDIA)".into()
}

/// ADVINA_NO_MODIFIERS=1 makes buffers use the plain layout, for drivers
/// whose tiled buffers show garbage or a black screen.
fn modifiers_off() -> bool {
    std::env::var("ADVINA_NO_MODIFIERS").is_ok_and(|v| v == "1")
}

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
    /// Lit connectors, with their crtc.
    connected: HashMap<connector::Handle, crtc::Handle>,
    /// Every plugged-in connector, lit or not.
    known: HashMap<connector::Handle, connector::Info>,
}

struct Screen {
    output: Output,
    drm_output: Out,
    global: GlobalId,
    /// A frame was queued and its vblank has not come yet.
    pending: bool,
    mode: smithay::reexports::drm::control::Mode,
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

impl smithay::wayland::drm_syncobj::DrmSyncobjHandler for Wm {
    fn drm_syncobj_state(&mut self) -> Option<&mut smithay::wayland::drm_syncobj::DrmSyncobjState> {
        self.syncobj.as_mut()
    }
}
smithay::delegate_drm_syncobj!(Wm);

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
        .ok_or_else(|| format!("no GPU found: {}", gpu_hint()))?;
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
        return Err(format!("no usable screen: {}", gpu_hint()).into());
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

    // Explicit sync (what NVIDIA's driver wants), when the main GPU and the
    // kernel can do it (Linux 6.6 and up: zen, lts, cachyos…).
    {
        let udev = data.udev.as_ref().unwrap();
        let card = udev.primary_gpu.node_with_type(NodeType::Primary).and_then(|n| n.ok()).unwrap_or(udev.primary_gpu);
        let device = udev.devices.get(&card).or_else(|| udev.devices.values().find(|d| d.render_node == Some(udev.primary_gpu)));
        if let Some(device) = device {
            let fd = device.manager.device().device_fd().clone();
            if std::env::var_os("ADVINA_NO_EXPLICIT_SYNC").is_none() && smithay::wayland::drm_syncobj::supports_syncobj_eventfd(&fd) {
                info!("explicit sync on");
                data.state.syncobj = Some(smithay::wayland::drm_syncobj::DrmSyncobjState::new::<Wm>(&data.state.display_handle, fd));
            } else {
                info!("explicit sync off (the GPU or kernel cannot do it)");
            }
        }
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
            // Screens may have been plugged or unplugged meanwhile.
            let nodes: Vec<DrmNode> = data.udev.as_ref().map(|u| u.devices.keys().copied().collect()).unwrap_or_default();
            for node in nodes {
                scan_connectors(data, node);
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
        .filter(|f| if render_node.is_none() || modifiers_off() { f.modifier == Modifier::Linear || f.modifier == Modifier::Invalid } else { true })
        .copied()
        .collect::<FormatSet>();
    let manager = DrmOutputManager::new(drm, allocator, exporter, Some(gbm), FORMATS.iter().copied(), render_formats);
    udev.devices.insert(node, Device { manager, render_node, screens: HashMap::new(), connected: HashMap::new(), known: HashMap::new() });
    scan_connectors(data, node);
    Ok(())
}

fn device_removed(data: &mut CalloopData, node: DrmNode) {
    let Some(udev) = data.udev.as_mut() else { return };
    if let Some(device) = udev.devices.remove(&node) {
        for (_, s) in device.screens {
            data.state.screen_going(&s.output);
            data.state.display_handle.remove_global::<Wm>(s.global);
        }
        let names: Vec<String> = device.known.values().map(connector_name).collect();
        data.state.screens.retain(|k| !names.contains(&k.name));
        if let Some(rn) = device.render_node {
            udev.gpus.as_mut().remove_node(&rn);
        }
    }
    data.state.arrange_screens();
}

fn connector_name(info: &connector::Info) -> String {
    format!("{}-{}", info.interface().as_str(), info.interface_id())
}

/// The modes a screen offers (no interlaced ones, no duplicates), with the
/// DRM mode behind each.
fn modes_of(info: &connector::Info) -> Vec<(crate::displays::ModeInfo, smithay::reexports::drm::control::Mode)> {
    use smithay::reexports::drm::control::ModeFlags;
    let mut out: Vec<(crate::displays::ModeInfo, _)> = Vec::new();
    for m in info.modes() {
        if m.flags().contains(ModeFlags::INTERLACE) {
            continue;
        }
        let (w, h) = m.size();
        let mi = crate::displays::ModeInfo {
            width: w as u32,
            height: h as u32,
            refresh: WlMode::from(*m).refresh as u32,
            preferred: m.mode_type().contains(ModeTypeFlags::PREFERRED),
        };
        match out.iter_mut().find(|(o, _)| o.width == mi.width && o.height == mi.height && o.refresh == mi.refresh) {
            Some(o) => o.0.preferred |= mi.preferred,
            None => out.push((mi, *m)),
        }
    }
    // Biggest first, then fastest.
    out.sort_by(|(a, _), (b, _)| (b.width * b.height, b.refresh).cmp(&(a.width * a.height, a.refresh)));
    out
}

/// The screen's EDID id (maker, model, serial), or "" without EDID.
fn edid_id(drm: &DrmDevice, handle: connector::Handle) -> String {
    let Ok(props) = drm.get_properties(handle) else { return String::new() };
    let (ids, values) = props.as_props_and_values();
    for (id, value) in ids.iter().zip(values) {
        let Ok(info) = drm.get_property(*id) else { continue };
        if info.name().to_str() == Ok("EDID") && *value != 0 {
            if let Ok(blob) = drm.get_property_blob(*value) {
                return crate::displays::edid_id(&blob).unwrap_or_default();
            }
        }
    }
    String::new()
}

/// Find plugged and unplugged screens.
fn scan_connectors(data: &mut CalloopData, node: DrmNode) {
    let Some(udev) = data.udev.as_mut() else { return };
    let Some(device) = udev.devices.get_mut(&node) else { return };
    let drm = device.manager.device();
    let Ok(res) = drm.resource_handles() else { return };
    let infos: Vec<connector::Info> = res.connectors().iter().filter_map(|c| drm.get_connector(*c, true).ok()).collect();
    let connected = |h: &connector::Handle| infos.iter().any(|i| i.handle() == *h && i.state() == connector::State::Connected);

    // Unplugged.
    let gone: Vec<connector::Handle> = device.known.keys().filter(|h| !connected(h)).copied().collect();
    for h in gone {
        turn_off(data, node, h);
        let udev = data.udev.as_mut().unwrap();
        let device = udev.devices.get_mut(&node).unwrap();
        if let Some(info) = device.known.remove(&h) {
            let name = connector_name(&info);
            info!("screen {name} unplugged");
            data.state.screens.retain(|k| k.name != name);
        }
    }

    // Plugged.
    let udev = data.udev.as_mut().unwrap();
    let device = udev.devices.get_mut(&node).unwrap();
    for info in infos {
        if info.state() != connector::State::Connected || device.known.contains_key(&info.handle()) {
            continue;
        }
        let name = connector_name(&info);
        let id = edid_id(device.manager.device(), info.handle());
        let (mm_w, mm_h) = info.size().unwrap_or((0, 0));
        info!("screen {name} plugged in: {}", if id.is_empty() { "no EDID" } else { &id });
        data.state.screens.retain(|k| k.name != name);
        data.state.screens.push(crate::displays::Known {
            name,
            id,
            width_mm: mm_w,
            height_mm: mm_h,
            modes: modes_of(&info).into_iter().map(|(m, _)| m).collect(),
            can_change_mode: true,
            output: None,
        });
        device.known.insert(info.handle(), info);
    }
    apply_displays(data);
}

/// Turn screens on or off and set their modes as displays.toml says, then
/// lay them out. At least one screen always stays on.
pub fn apply_displays(data: &mut CalloopData) {
    let Some(udev) = data.udev.as_ref() else { return };
    let wanted_on = |k: &crate::displays::Known| data.state.display_config(k).enabled;
    let mut on: Vec<String> = data.state.screens.iter().filter(|k| wanted_on(k)).map(|k| k.name.clone()).collect();
    if on.is_empty() {
        // Never leave the computer without a screen: keep the built-in one.
        let mut names: Vec<&crate::displays::Known> = data.state.screens.iter().collect();
        names.sort_by_key(|k| (!k.name.starts_with("eDP"), k.name.clone()));
        on.extend(names.first().map(|k| k.name.clone()));
    }
    let nodes: Vec<DrmNode> = udev.devices.keys().copied().collect();
    for node in &nodes {
        let handles: Vec<connector::Handle> = data.udev.as_ref().unwrap().devices[node].known.keys().copied().collect();
        // Off first, so their crtcs are free for the others.
        for h in &handles {
            let name = connector_name(&data.udev.as_ref().unwrap().devices[node].known[h]);
            if !on.contains(&name) {
                turn_off(data, *node, *h);
            }
        }
        for h in &handles {
            let name = connector_name(&data.udev.as_ref().unwrap().devices[node].known[h]);
            if on.contains(&name) {
                turn_on(data, *node, *h);
            }
        }
    }
    data.state.arrange_screens();
}

fn turn_off(data: &mut CalloopData, node: DrmNode, handle: connector::Handle) {
    let Some(device) = data.udev.as_mut().and_then(|u| u.devices.get_mut(&node)) else { return };
    let Some(crtc) = device.connected.remove(&handle) else { return };
    let Some(screen) = device.screens.remove(&crtc) else { return };
    let name = screen.output.name();
    info!("screen {name} off");
    data.state.screen_going(&screen.output);
    if let Err(e) = screen.drm_output.with_compositor(|c| c.clear()) {
        warn!("turning {name} off: {e}");
    }
    data.state.display_handle.remove_global::<Wm>(screen.global);
    for k in data.state.screens.iter_mut().filter(|k| k.name == name) {
        k.output = None;
    }
}

/// Light a screen up, or switch it to the wanted mode if already on.
fn turn_on(data: &mut CalloopData, node: DrmNode, handle: connector::Handle) {
    let udev = data.udev.as_mut().unwrap();
    let primary = udev.primary_gpu;
    let device = udev.devices.get_mut(&node).unwrap();
    let info = device.known[&handle].clone();
    let name = connector_name(&info);
    let modes = modes_of(&info);
    let Some(known) = data.state.screens.iter().find(|k| k.name == name).cloned() else { return };
    let cfg = data.state.display_config(&known);
    let infos: Vec<_> = modes.iter().map(|(m, _)| *m).collect();
    let Some(index) = crate::displays::pick_mode(&infos, &cfg.mode) else {
        warn!("screen {name} has no mode");
        return;
    };
    let mode = modes[index].1;

    let mut renderer = match udev.gpus.single_renderer(&device.render_node.unwrap_or(primary)) {
        Ok(r) => r,
        Err(e) => {
            warn!("no renderer for {name}: {e}");
            return;
        }
    };

    // Already on: only the mode may change.
    if let Some(crtc) = device.connected.get(&handle).copied() {
        let Some(screen) = device.screens.get_mut(&crtc) else { return };
        if screen.mode == mode {
            return;
        }
        match screen.drm_output.use_mode::<_, WmElement<UdevRenderer<'_>>>(mode, &mut renderer, &DrmOutputRenderElements::default()) {
            Ok(()) => {
                info!("screen {name}: {}x{}@{}", mode.size().0, mode.size().1, mode.vrefresh());
                screen.mode = mode;
                let wl_mode = WlMode::from(mode);
                screen.output.change_current_state(Some(wl_mode), None, None, None);
                screen.pending = false;
            }
            Err(e) => warn!("screen {name} cannot use {}x{}: {e}", mode.size().0, mode.size().1),
        }
        return;
    }

    // A free crtc this connector can use.
    let drm = device.manager.device();
    let Ok(res) = drm.resource_handles() else { return };
    let used: Vec<crtc::Handle> = device.connected.values().copied().collect();
    let Some(crtc) = info
        .encoders()
        .iter()
        .filter_map(|e| drm.get_encoder(*e).ok())
        .flat_map(|enc| res.filter_crtcs(enc.possible_crtcs()))
        .find(|c| !used.contains(c))
    else {
        warn!("no free display controller for {name} (too many screens on this GPU)");
        return;
    };

    let output = Output::new(
        name.clone(),
        PhysicalProperties {
            size: (known.width_mm as i32, known.height_mm as i32).into(),
            subpixel: Subpixel::Unknown,
            make: known.id.split_whitespace().next().unwrap_or("advina").into(),
            model: crate::displays::label(&name, &known.id),
        },
    );
    let global = output.create_global::<Wm>(&data.state.display_handle);
    let wl_mode = WlMode::from(mode);
    if let Some((preferred, _)) = modes.iter().find(|(m, _)| m.preferred) {
        output.set_preferred(WlMode { size: (preferred.width as i32, preferred.height as i32).into(), refresh: preferred.refresh as i32 });
    }
    output.change_current_state(Some(wl_mode), Some(Transform::Normal), None, None);

    let planes = device.manager.device().planes(&crtc).ok();
    let drm_output = match device.manager.initialize_output::<_, WmElement<UdevRenderer<'_>>>(
        crtc,
        mode,
        &[handle],
        &output,
        planes,
        &mut renderer,
        &DrmOutputRenderElements::default(),
    ) {
        Ok(o) => o,
        Err(e) => {
            warn!("cannot light up {name}: {e} (if the screen stays black, try ADVINA_NO_MODIFIERS=1)");
            data.state.display_handle.remove_global::<Wm>(global);
            return;
        }
    };
    info!("screen {name} on: {}x{}@{}", mode.size().0, mode.size().1, mode.vrefresh());
    device.connected.insert(handle, crtc);
    device.screens.insert(crtc, Screen { output: output.clone(), drm_output, global, pending: false, mode });
    // Placed by arrange_screens; mapped right away so it is never orphaned.
    let x: i32 = data.state.space.outputs().filter_map(|o| data.state.space.output_geometry(o)).map(|g| g.loc.x + g.size.w).max().unwrap_or(0);
    data.state.space.map_output(&output, (x, 0));
    for k in data.state.screens.iter_mut().filter(|k| k.name == name) {
        k.output = Some(output.clone());
    }
    layer_map_for_output(&output).arrange();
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
    let mut changed = false;
    match screen.drm_output.render_frame(&mut renderer, &elements, wm.theme.background_f32(), FrameFlags::DEFAULT) {
        Ok(result) => {
            changed = !result.is_empty;
            if !result.is_empty {
                match screen.drm_output.queue_frame(None) {
                    Ok(()) => screen.pending = true,
                    Err(e) => warn!("queue frame: {e}"),
                }
            }
        }
        Err(e) => warn!("render: {e}"),
    }
    drop(elements);
    crate::screenshot::capture_if_requested(&mut renderer, wm, &output);
    crate::screencopy::serve(&mut renderer, wm, &output, changed);
    crate::imagecopy::serve(&mut renderer, wm, &output, changed);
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
    wm.send_x11_frames(output, time);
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
    // A resize arrow over a window edge, else what the app asked for.
    let name = match (&wm.edge_cursor, &wm.cursor_status) {
        (Some(n), _) => n.to_string(),
        (None, CursorImageStatus::Named(icon)) => icon.name().to_string(),
        _ => "default".to_string(),
    };
    let (buf, hot) = cursor.image(&name, scale.x.max(1.0) as u32);
    let loc = rel.to_physical(scale) - smithay::utils::Point::<f64, smithay::utils::Physical>::from((hot.0 as f64, hot.1 as f64));
    match MemoryRenderBufferRenderElement::from_buffer(renderer, loc, &buf, None, None, None, Kind::Cursor) {
        Ok(e) => vec![WmElement::Memory(e)],
        Err(_) => vec![],
    }
}

// ---------- cursor

/// Pointer pictures from the cursor theme, loaded by name when first needed.
pub struct Cursor {
    theme: String,
    size: u32,
    icons: HashMap<String, Vec<xcursor::parser::Image>>,
    cache: HashMap<(String, u32), MemoryRenderBuffer>,
}

/// Other names the same picture goes by in cursor themes.
fn cursor_names(name: &str) -> &'static [&'static str] {
    match name {
        "nw-resize" => &["nw-resize", "top_left_corner", "nwse-resize", "size_fdiag"],
        "se-resize" => &["se-resize", "bottom_right_corner", "nwse-resize", "size_fdiag"],
        "ne-resize" => &["ne-resize", "top_right_corner", "nesw-resize", "size_bdiag"],
        "sw-resize" => &["sw-resize", "bottom_left_corner", "nesw-resize", "size_bdiag"],
        "n-resize" => &["n-resize", "top_side", "ns-resize", "size_ver"],
        "s-resize" => &["s-resize", "bottom_side", "ns-resize", "size_ver"],
        "e-resize" => &["e-resize", "right_side", "ew-resize", "size_hor"],
        "w-resize" => &["w-resize", "left_side", "ew-resize", "size_hor"],
        "grabbing" => &["grabbing", "closedhand", "fleur", "dnd-move"],
        "pointer" => &["pointer", "hand2", "pointing_hand"],
        "text" => &["text", "xterm", "ibeam"],
        _ => &[],
    }
}

impl Cursor {
    fn load() -> Cursor {
        let theme = std::env::var("XCURSOR_THEME").unwrap_or_else(|_| "default".into());
        let size = std::env::var("XCURSOR_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
        let mut c = Cursor { theme, size, icons: HashMap::new(), cache: HashMap::new() };
        if c.find("default").is_none() {
            c.icons.insert(
                "default".into(),
                vec![xcursor::parser::Image {
                    size: 32,
                    width: 64,
                    height: 64,
                    xhot: 1,
                    yhot: 1,
                    delay: 1,
                    pixels_rgba: include_bytes!("../resources/cursor.rgba").to_vec(),
                    pixels_argb: vec![],
                }],
            );
        }
        c
    }

    fn read(theme: &str, name: &str) -> Option<Vec<xcursor::parser::Image>> {
        let path = xcursor::CursorTheme::load(theme).load_icon(name)?;
        let mut data = Vec::new();
        std::fs::File::open(path).ok()?.read_to_end(&mut data).ok()?;
        xcursor::parser::parse_xcursor(&data).filter(|i| !i.is_empty())
    }

    /// Load `name` (or one of its other names) once; None if the theme lacks it.
    fn find(&mut self, name: &str) -> Option<String> {
        if self.icons.contains_key(name) {
            return Some(name.to_string());
        }
        let mut tries: Vec<&str> = vec![name];
        tries.extend(cursor_names(name).iter().copied());
        for n in tries {
            for theme in [self.theme.clone(), "Adwaita".to_string()] {
                if let Some(images) = Self::read(&theme, n) {
                    self.icons.insert(name.to_string(), images);
                    return Some(name.to_string());
                }
            }
        }
        // Remember the miss: the arrow stands in.
        None
    }

    /// The picture called `name` (the arrow if the theme has none) and its hotspot.
    fn image(&mut self, name: &str, scale: u32) -> (MemoryRenderBuffer, (i32, i32)) {
        let name = self.find(name).unwrap_or_else(|| "default".to_string());
        let want = self.size * scale;
        let img = self.icons[&name].iter().min_by_key(|i| (i.size as i32 - want as i32).abs()).unwrap().clone();
        let hot = (img.xhot as i32, img.yhot as i32);
        let key = (name, img.size);
        let buf = self
            .cache
            .entry(key)
            .or_insert_with(|| MemoryRenderBuffer::from_slice(&img.pixels_rgba, Fourcc::Argb8888, (img.width as i32, img.height as i32), 1, Transform::Normal, None))
            .clone();
        (buf, hot)
    }
}

