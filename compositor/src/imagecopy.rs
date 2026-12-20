//! Screen and window sharing, the newer way: ext-image-copy-capture fed by
//! ext-image-capture-source (a screen or a single window), with the window
//! list from ext-foreign-toplevel-list. xdg-desktop-portal-wlr 0.8+ uses
//! these when they are there, and they are what lets Discord or a browser
//! share one window instead of the whole screen.
//!
//! Buffers are shared memory only (XRGB8888), filled on the CPU and always
//! upright: GPU buffers froze on laptops with two graphics cards.

use std::sync::Mutex;
use std::time::Instant;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            element::{surface::WaylandSurfaceRenderElement, AsRenderElements},
            gles::GlesTexture,
            Bind, ExportMem, ImportAll, ImportMem, Offscreen, Renderer, Texture, TextureMapping,
        },
    },
    desktop::Window,
    output::Output,
    reexports::{
        wayland_protocols::ext::{
            image_capture_source::v1::server::{
                ext_foreign_toplevel_image_capture_source_manager_v1::{self, ExtForeignToplevelImageCaptureSourceManagerV1},
                ext_image_capture_source_v1::ExtImageCaptureSourceV1,
                ext_output_image_capture_source_manager_v1::{self, ExtOutputImageCaptureSourceManagerV1},
            },
            image_copy_capture::v1::server::{
                ext_image_copy_capture_cursor_session_v1::{self, ExtImageCopyCaptureCursorSessionV1},
                ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1, FailureReason},
                ext_image_copy_capture_manager_v1::{self, ExtImageCopyCaptureManagerV1},
                ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
            },
        },
        wayland_server::{
            backend::ClientId,
            protocol::{wl_buffer::WlBuffer, wl_output, wl_shm},
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
        },
    },
    utils::{Physical, Point, Rectangle, Scale, Size, Transform},
    wayland::foreign_toplevel_list::{ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState, ForeignToplevelWeakHandle},
};

use crate::{screencopy::KEEPALIVE, state::Wm};

/// What a capture source shows.
#[derive(Clone)]
pub enum Source {
    Screen(Output),
    Window(ForeignToplevelWeakHandle),
    /// Asked for something that is gone (or the pointer, which we do not offer).
    Nothing,
}

pub struct SessionData {
    source: Source,
    /// The buffer size we last announced.
    size: Mutex<Option<Size<i32, Physical>>>,
}

pub struct FrameData {
    session: ExtImageCopyCaptureSessionV1,
    /// The attached buffer, and whether capture was already asked.
    state: Mutex<(Option<WlBuffer>, bool)>,
}

/// A frame waiting for the next drawing.
pub struct Pending {
    frame: ExtImageCopyCaptureFrameV1,
    session: ExtImageCopyCaptureSessionV1,
    buffer: WlBuffer,
    since: Instant,
}

pub fn init(dh: &DisplayHandle) -> ForeignToplevelListState {
    dh.create_global::<Wm, ExtOutputImageCaptureSourceManagerV1, _>(1, ());
    dh.create_global::<Wm, ExtForeignToplevelImageCaptureSourceManagerV1, _>(1, ());
    dh.create_global::<Wm, ExtImageCopyCaptureManagerV1, _>(1, ());
    ForeignToplevelListState::new::<Wm>(dh)
}

impl ForeignToplevelListHandler for Wm {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.foreign_toplevels
    }
}
smithay::delegate_foreign_toplevel_list!(Wm);

impl Wm {
    /// Keep the published window list in step with the real one.
    pub fn sync_toplevels(&mut self) {
        let windows: Vec<Window> = self.all_windows().into_iter().map(|(w, _, _)| w).collect();
        let mut gone = Vec::new();
        self.toplevel_handles.retain(|(w, h)| {
            let keep = windows.contains(w);
            if !keep {
                gone.push(h.clone());
            }
            keep
        });
        for h in gone {
            self.foreign_toplevels.remove_toplevel(&h);
        }
        for w in windows {
            let (title, app_id) = (crate::deco::title_of(&w), crate::appicon::app_id(&w));
            match self.toplevel_handles.iter().find(|(x, _)| *x == w) {
                Some((_, h)) => {
                    if h.title() != title || h.app_id() != app_id {
                        h.send_title(&title);
                        h.send_app_id(&app_id);
                        h.send_done();
                    }
                }
                None => {
                    let h = self.foreign_toplevels.new_toplevel::<Wm>(title, app_id);
                    self.toplevel_handles.push((w, h));
                }
            }
        }
    }

    fn window_of(&self, handle: &ForeignToplevelWeakHandle) -> Option<Window> {
        let id = handle.upgrade()?.identifier();
        self.toplevel_handles.iter().find(|(_, h)| h.identifier() == id).map(|(w, _)| w.clone())
    }

    fn window_scale(&self, w: &Window) -> f64 {
        let output = self.space.outputs_for_element(w).into_iter().next().or_else(|| self.output());
        output.map(|o| o.current_scale().fractional_scale()).unwrap_or(1.0)
    }

    /// The picture size of a source in pixels (None: it is gone).
    fn source_size(&self, source: &Source) -> Option<Size<i32, Physical>> {
        let size = match source {
            Source::Screen(o) => {
                let geo = self.space.output_geometry(o)?;
                geo.size.to_f64().to_physical(o.current_scale().fractional_scale()).to_i32_round()
            }
            Source::Window(h) => {
                let w = self.window_of(h)?;
                w.geometry().size.to_f64().to_physical(self.window_scale(&w)).to_i32_round()
            }
            Source::Nothing => return None,
        };
        (size.w > 0 && size.h > 0).then_some(size)
    }
}

/// Tell the client which buffers to bring; false: the source is gone and
/// the session was stopped.
fn announce(wm: &Wm, session: &ExtImageCopyCaptureSessionV1, data: &SessionData) -> bool {
    let Some(size) = wm.source_size(&data.source) else {
        session.stopped();
        return false;
    };
    session.buffer_size(size.w as u32, size.h as u32);
    session.shm_format(wl_shm::Format::Xrgb8888);
    session.done();
    *data.size.lock().unwrap() = Some(size);
    true
}

impl GlobalDispatch<ExtOutputImageCaptureSourceManagerV1, ()> for Wm {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, resource: New<ExtOutputImageCaptureSourceManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ExtOutputImageCaptureSourceManagerV1, ()> for Wm {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ExtOutputImageCaptureSourceManagerV1,
        request: ext_output_image_capture_source_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let ext_output_image_capture_source_manager_v1::Request::CreateSource { source, output } = request {
            let what = Output::from_resource(&output).map(Source::Screen).unwrap_or(Source::Nothing);
            data_init.init(source, what);
        }
    }
}

impl GlobalDispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ()> for Wm {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, resource: New<ExtForeignToplevelImageCaptureSourceManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ()> for Wm {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ExtForeignToplevelImageCaptureSourceManagerV1,
        request: ext_foreign_toplevel_image_capture_source_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let ext_foreign_toplevel_image_capture_source_manager_v1::Request::CreateSource { source, toplevel_handle } = request {
            let what = ForeignToplevelHandle::from_resource(&toplevel_handle).map(|h| Source::Window(h.downgrade())).unwrap_or(Source::Nothing);
            data_init.init(source, what);
        }
    }
}

impl Dispatch<ExtImageCaptureSourceV1, Source> for Wm {
    fn request(_: &mut Self, _: &Client, _: &ExtImageCaptureSourceV1, _: <ExtImageCaptureSourceV1 as Resource>::Request, _: &Source, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {}
}

impl GlobalDispatch<ExtImageCopyCaptureManagerV1, ()> for Wm {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, resource: New<ExtImageCopyCaptureManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ExtImageCopyCaptureManagerV1, ()> for Wm {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ExtImageCopyCaptureManagerV1,
        request: ext_image_copy_capture_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            ext_image_copy_capture_manager_v1::Request::CreateSession { session, source, .. } => {
                let source = source.data::<Source>().cloned().unwrap_or(Source::Nothing);
                let session = data_init.init(session, SessionData { source, size: Mutex::new(None) });
                if let Some(data) = session.data::<SessionData>() {
                    announce(state, &session, data);
                }
            }
            ext_image_copy_capture_manager_v1::Request::CreatePointerCursorSession { session, .. } => {
                data_init.init(session, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, ()> for Wm {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ExtImageCopyCaptureCursorSessionV1,
        request: ext_image_copy_capture_cursor_session_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        // The pointer is not offered on its own: such sessions stop at once.
        if let ext_image_copy_capture_cursor_session_v1::Request::GetCaptureSession { session } = request {
            data_init.init(session, SessionData { source: Source::Nothing, size: Mutex::new(None) }).stopped();
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, SessionData> for Wm {
    fn request(
        _: &mut Self,
        _: &Client,
        session: &ExtImageCopyCaptureSessionV1,
        request: ext_image_copy_capture_session_v1::Request,
        _: &SessionData,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let ext_image_copy_capture_session_v1::Request::CreateFrame { frame } = request {
            data_init.init(frame, FrameData { session: session.clone(), state: Mutex::new((None, false)) });
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, session: &ExtImageCopyCaptureSessionV1, _: &SessionData) {
        state.capture_frames.retain(|p| &p.session != session);
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, FrameData> for Wm {
    fn request(
        state: &mut Self,
        _: &Client,
        frame: &ExtImageCopyCaptureFrameV1,
        request: ext_image_copy_capture_frame_v1::Request,
        data: &FrameData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let mut st = data.state.lock().unwrap();
        match request {
            ext_image_copy_capture_frame_v1::Request::AttachBuffer { buffer } => st.0 = Some(buffer),
            ext_image_copy_capture_frame_v1::Request::Capture => {
                if st.1 {
                    frame.post_error(ext_image_copy_capture_frame_v1::Error::AlreadyCaptured, "frame already captured");
                    return;
                }
                let Some(buffer) = st.0.clone() else {
                    frame.post_error(ext_image_copy_capture_frame_v1::Error::NoBuffer, "no buffer attached");
                    return;
                };
                st.1 = true;
                state.capture_frames.push(Pending { frame: frame.clone(), session: data.session.clone(), buffer, since: Instant::now() });
                state.redraw();
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, frame: &ExtImageCopyCaptureFrameV1, _: &FrameData) {
        state.capture_frames.retain(|p| &p.frame != frame);
    }
}

impl Pending {
    pub fn waited(&self, d: std::time::Duration) -> bool {
        self.since.elapsed() >= d
    }
}

/// After `output` was drawn: fill the frames of this screen, and of any
/// window, that something changed for (or that waited long enough).
pub fn serve<R>(renderer: &mut R, wm: &mut Wm, output: &Output, changed: bool)
where
    R: Renderer + ImportAll + ImportMem + Offscreen<GlesTexture> + Bind<GlesTexture> + ExportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    wm.sync_toplevels();
    let source = |p: &Pending| p.session.data::<SessionData>().map(|d| d.source.clone()).unwrap_or(Source::Nothing);
    let due = |p: &Pending| {
        let mine = match source(p) {
            Source::Screen(o) => &o == output,
            _ => true,
        };
        mine && (changed || p.since.elapsed() >= KEEPALIVE)
    };
    if !wm.capture_frames.iter().any(|p| due(p)) {
        return;
    }
    let (ready, rest): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut wm.capture_frames).into_iter().partition(|p| due(p));
    wm.capture_frames = rest;
    let mut screen: Option<Result<Vec<u8>, String>> = None;
    for p in ready {
        if !p.frame.is_alive() {
            continue;
        }
        let Some(data) = p.session.data::<SessionData>() else { continue };
        let size = wm.source_size(&data.source);
        if size.is_none() {
            p.frame.failed(FailureReason::Stopped);
            p.session.stopped();
            continue;
        }
        if size != *data.size.lock().unwrap() {
            // Resized: new buffer sizes first, then this frame is redone.
            announce(wm, &p.session, data);
            p.frame.failed(FailureReason::BufferConstraints);
            continue;
        }
        let size = size.unwrap();
        let rgba = match &data.source {
            Source::Screen(o) => screen
                .get_or_insert_with(|| {
                    let (d, s, f) = crate::screenshot::render_rgba(renderer, wm, o, Transform::Normal)?;
                    Ok(crate::screenshot::crop(&d, s.w as usize, s.h as usize, Rectangle::from_size(s), f))
                })
                .clone(),
            Source::Window(h) => match wm.window_of(h) {
                Some(w) => render_window(renderer, &w, wm.window_scale(&w), size),
                None => Err("window is gone".into()),
            },
            Source::Nothing => Err("nothing to capture".into()),
        };
        let filled = match rgba {
            Ok(rgba) => crate::screencopy::fill_shm(&p.buffer, &rgba, size.w as usize, size.h as usize),
            Err(e) => {
                tracing::warn!("window sharing: {e}");
                false
            }
        };
        if !filled {
            p.frame.failed(FailureReason::BufferConstraints);
            continue;
        }
        p.frame.transform(wl_output::Transform::Normal);
        p.frame.damage(0, 0, size.w, size.h);
        let now = crate::screencopy::monotonic();
        let secs = now.as_secs();
        p.frame.presentation_time((secs >> 32) as u32, secs as u32, now.subsec_nanos());
        p.frame.ready();
    }
}

/// Draw one window alone (its content, without our title bar) off-screen:
/// upright RGBA rows of `size`.
fn render_window<R>(renderer: &mut R, w: &Window, scale: f64, size: Size<i32, Physical>) -> Result<Vec<u8>, String>
where
    R: Renderer + ImportAll + ImportMem + Offscreen<GlesTexture> + Bind<GlesTexture> + ExportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    let buffer_size = Size::from((size.w, size.h));
    let mut tex: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, buffer_size).map_err(|e| e.to_string())?;
    let mut fb = renderer.bind(&mut tex).map_err(|e| e.to_string())?;
    // The window's own shadow/margin sits before its geometry: shift it out.
    let off: Point<i32, Physical> = w.geometry().loc.to_f64().to_physical(scale).to_i32_round();
    let elements: Vec<WaylandSurfaceRenderElement<R>> = w.render_elements(renderer, Point::from((-off.x, -off.y)), Scale::from(scale), 1.0);
    let mut damage = OutputDamageTracker::new(size, scale, Transform::Normal);
    damage
        .render_output(renderer, &mut fb, 0, &elements, [0.0, 0.0, 0.0, 1.0])
        .map_err(|e| format!("{e:?}"))?;
    let mapping = renderer
        .copy_framebuffer(&fb, Rectangle::from_size(buffer_size), Fourcc::Abgr8888)
        .map_err(|e| e.to_string())?;
    let flipped = !mapping.flipped();
    let data = renderer.map_texture(&mapping).map_err(|e| e.to_string())?.to_vec();
    Ok(crate::screenshot::crop(&data, size.w as usize, size.h as usize, Rectangle::from_size(size), flipped))
}
