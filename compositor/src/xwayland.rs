//! X11 apps (XWayland): older apps and games that do not speak Wayland yet
//! open as ordinary advina windows, with our title bar, shadows and
//! shortcuts. Xwayland starts with the session; DISPLAY is set for
//! everything launched afterwards.
//!
//! X11 coordinates are the desktop's logical coordinates: a window at
//! (x, y) on screen is at (x, y) for X too, so menus and tooltips (which X
//! apps place themselves) land in the right spot.

use std::{borrow::Cow, os::fd::OwnedFd, process::Stdio};

use smithay::{
    desktop::{utils::under_from_surface_tree, Window, WindowSurfaceType},
    input::{
        keyboard::{KeyboardTarget, KeysymHandle, ModifiersState},
        pointer::{Focus, GrabStartData},
        Seat,
    },
    output::Output,
    reexports::wayland_server::{protocol::wl_surface::WlSurface, backend::ObjectId},
    utils::{IsAlive, Logical, Point, Rectangle, Serial, SERIAL_COUNTER},
    wayland::{
        seat::WaylandFocus,
        selection::{
            data_device::{clear_data_device_selection, request_data_device_client_selection, set_data_device_selection},
            primary_selection::{clear_primary_selection, request_primary_client_selection, set_primary_selection},
            SelectionTarget,
        },
        xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    },
    xwayland::{
        xwm::{Reorder, ResizeEdge as X11ResizeEdge, XwmId},
        X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler,
    },
};

use crate::{
    grabs::{resize_grab::ResizeEdge, MoveSurfaceGrab, ResizeSurfaceGrab},
    CalloopData, Wm,
};

/// Who has the keyboard: a Wayland surface, or an X11 window (which also
/// needs the X server told about it).
#[derive(Debug, Clone, PartialEq)]
pub enum KbFocus {
    Wl(WlSurface),
    X11(X11Surface),
}

impl KbFocus {
    pub fn wl(&self) -> Option<WlSurface> {
        match self {
            KbFocus::Wl(s) => Some(s.clone()),
            KbFocus::X11(x) => x.wl_surface(),
        }
    }

    /// The right focus for a window.
    pub fn of(window: &Window) -> Option<KbFocus> {
        match window.x11_surface() {
            Some(x) => Some(KbFocus::X11(x.clone())),
            None => window.toplevel().map(|t| KbFocus::Wl(t.wl_surface().clone())),
        }
    }
}

impl From<WlSurface> for KbFocus {
    fn from(s: WlSurface) -> Self {
        KbFocus::Wl(s)
    }
}

impl From<smithay::desktop::PopupKind> for KbFocus {
    fn from(p: smithay::desktop::PopupKind) -> Self {
        KbFocus::Wl(p.wl_surface().clone())
    }
}

/// Menus only exist on Wayland surfaces, so a popup grab never holds an
/// X11 window without one.
impl From<KbFocus> for WlSurface {
    fn from(f: KbFocus) -> Self {
        match f {
            KbFocus::Wl(s) => s,
            KbFocus::X11(x) => x.wl_surface().expect("X11 window without a surface in a menu grab"),
        }
    }
}

impl IsAlive for KbFocus {
    fn alive(&self) -> bool {
        match self {
            KbFocus::Wl(s) => s.alive(),
            KbFocus::X11(x) => x.alive(),
        }
    }
}

impl WaylandFocus for KbFocus {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        match self {
            KbFocus::Wl(s) => Some(Cow::Borrowed(s)),
            KbFocus::X11(x) => x.wl_surface().map(Cow::Owned),
        }
    }
    fn same_client_as(&self, id: &ObjectId) -> bool {
        match self {
            KbFocus::Wl(s) => s.same_client_as(id),
            KbFocus::X11(x) => x.wl_surface().map(|s| s.same_client_as(id)).unwrap_or(false),
        }
    }
}

impl KeyboardTarget<Wm> for KbFocus {
    fn enter(&self, seat: &Seat<Wm>, data: &mut Wm, keys: Vec<KeysymHandle<'_>>, serial: Serial) {
        match self {
            KbFocus::Wl(s) => KeyboardTarget::enter(s, seat, data, keys, serial),
            KbFocus::X11(x) => KeyboardTarget::enter(x, seat, data, keys, serial),
        }
    }
    fn leave(&self, seat: &Seat<Wm>, data: &mut Wm, serial: Serial) {
        match self {
            KbFocus::Wl(s) => KeyboardTarget::leave(s, seat, data, serial),
            KbFocus::X11(x) => KeyboardTarget::leave(x, seat, data, serial),
        }
    }
    fn key(
        &self,
        seat: &Seat<Wm>,
        data: &mut Wm,
        key: KeysymHandle<'_>,
        state: smithay::backend::input::KeyState,
        serial: Serial,
        time: u32,
    ) {
        match self {
            KbFocus::Wl(s) => KeyboardTarget::key(s, seat, data, key, state, serial, time),
            KbFocus::X11(x) => KeyboardTarget::key(x, seat, data, key, state, serial, time),
        }
    }
    fn modifiers(&self, seat: &Seat<Wm>, data: &mut Wm, modifiers: ModifiersState, serial: Serial) {
        match self {
            KbFocus::Wl(s) => KeyboardTarget::modifiers(s, seat, data, modifiers, serial),
            KbFocus::X11(x) => KeyboardTarget::modifiers(x, seat, data, modifiers, serial),
        }
    }
}

/// Start Xwayland. It becomes usable a moment later (see `ready`).
pub fn start(data: &mut CalloopData) {
    if std::env::var("ADVINA_NO_XWAYLAND").map(|v| v == "1").unwrap_or(false) {
        return;
    }
    let dh = data.state.display_handle.clone();
    let (xwayland, client) = match XWayland::spawn(&dh, None, std::iter::empty::<(String, String)>(), true, Stdio::null(), Stdio::null(), |_| ()) {
        Ok(x) => x,
        Err(e) => {
            tracing::warn!("X11 apps will not open: Xwayland did not start ({e}). Install the xwayland package.");
            return;
        }
    };
    let handle = data.state.loop_handle.clone();
    let res = handle.insert_source(xwayland, move |event, _, data: &mut CalloopData| match event {
        XWaylandEvent::Ready { x11_socket, display_number } => {
            match X11Wm::start_wm(data.state.loop_handle.clone(), x11_socket, client.clone()) {
                Ok(wm) => {
                    data.state.xwm = Some(wm);
                    data.state.xdisplay = Some(display_number);
                    std::env::set_var("DISPLAY", format!(":{display_number}"));
                    crate::import_environment();
                    tracing::info!("X11 apps open on DISPLAY=:{display_number}");
                }
                Err(e) => tracing::warn!("X11 window manager did not start: {e}"),
            }
        }
        XWaylandEvent::Error => tracing::warn!("Xwayland stopped while starting; X11 apps will not open"),
    });
    if let Err(e) = res {
        tracing::warn!("Xwayland: {e}");
    }
}

impl XWaylandShellHandler for Wm {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.xwayland_shell_state
    }
}
smithay::delegate_xwayland_shell!(Wm);

impl XWaylandShellHandler for CalloopData {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.state.xwayland_shell_state
    }
}

impl XwmHandler for Wm {
    fn xwm_state(&mut self, _xwm: XwmId) -> &mut X11Wm {
        self.xwm.as_mut().expect("X11 window manager")
    }

    fn new_window(&mut self, _xwm: XwmId, _window: X11Surface) {}
    fn new_override_redirect_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn map_window_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if window.set_mapped(true).is_err() {
            return;
        }
        let w = Window::new_x11_window(window.clone());
        self.place_new_window(&w);
        let loc = self.space.element_location(&w).unwrap_or_default();
        let mut size = window.geometry().size;
        if size.w <= 1 || size.h <= 1 {
            let area = self.output_of(&w).map(|o| self.usable_area_on(&o)).unwrap_or_else(|| self.usable_area());
            size = (area.size.w * 3 / 5, area.size.h * 3 / 5).into();
        }
        let _ = window.configure(Rectangle::new(loc, size));
        self.pending_focus.push(w);
        self.redraw();
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        // Menus, tooltips, drop-downs: placed by the app, drawn above windows.
        self.x11_overlays.retain(|x| x != &window);
        self.x11_overlays.push(window);
        self.redraw();
    }

    fn unmapped_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.forget_x11(&window);
        if !window.is_override_redirect() {
            let _ = window.set_mapped(false);
        }
    }

    fn destroyed_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.forget_x11(&window);
    }

    fn configure_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _reorder: Option<Reorder>,
    ) {
        let mut geo = window.geometry();
        if let Some(w) = w {
            geo.size.w = w as i32;
        }
        if let Some(h) = h {
            geo.size.h = h as i32;
        }
        match self.window_for_x11(&window) {
            // Placed windows stay where the user put them; only the size may change.
            Some(win) => {
                if let Some(loc) = self.space.element_location(&win) {
                    geo.loc = loc;
                }
            }
            None => {
                if let Some(x) = x {
                    geo.loc.x = x;
                }
                if let Some(y) = y {
                    geo.loc.y = y;
                }
            }
        }
        let _ = window.configure(geo);
    }

    fn configure_notify(&mut self, _xwm: XwmId, _window: X11Surface, _geometry: Rectangle<i32, Logical>, _above: Option<u32>) {
        self.redraw();
    }

    fn maximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if !window.is_maximized() {
            self.with_focused(&window, Wm::toggle_maximize);
        }
    }
    fn unmaximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if window.is_maximized() {
            self.with_focused(&window, Wm::toggle_maximize);
        }
    }
    fn fullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if !window.is_fullscreen() {
            self.with_focused(&window, Wm::toggle_fullscreen);
        }
    }
    fn unfullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if window.is_fullscreen() {
            self.with_focused(&window, Wm::toggle_fullscreen);
        }
    }
    fn minimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.with_focused(&window, Wm::minimize_focused);
    }

    fn resize_request(&mut self, _xwm: XwmId, window: X11Surface, button: u32, edge: X11ResizeEdge) {
        let Some(win) = self.window_for_x11(&window) else { return };
        let Some(start) = self.x11_grab_start(button) else { return };
        let Some(loc) = self.space.element_location(&win) else { return };
        let edge = match edge {
            X11ResizeEdge::Top => ResizeEdge::TOP,
            X11ResizeEdge::Bottom => ResizeEdge::BOTTOM,
            X11ResizeEdge::Left => ResizeEdge::LEFT,
            X11ResizeEdge::Right => ResizeEdge::RIGHT,
            X11ResizeEdge::TopLeft => ResizeEdge::TOP_LEFT,
            X11ResizeEdge::TopRight => ResizeEdge::TOP_RIGHT,
            X11ResizeEdge::BottomLeft => ResizeEdge::BOTTOM_LEFT,
            X11ResizeEdge::BottomRight => ResizeEdge::BOTTOM_RIGHT,
        };
        let rect = Rectangle::new(loc, win.geometry().size);
        let grab = ResizeSurfaceGrab::start(start, win, edge, rect);
        let pointer = self.seat.get_pointer().unwrap();
        pointer.set_grab(self, grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
    }

    fn move_request(&mut self, _xwm: XwmId, window: X11Surface, button: u32) {
        let Some(win) = self.window_for_x11(&window) else { return };
        let Some(start) = self.x11_grab_start(button) else { return };
        let Some(loc) = self.space.element_location(&win) else { return };
        let grab = MoveSurfaceGrab { start_data: start, window: win, initial_window_location: loc };
        let pointer = self.seat.get_pointer().unwrap();
        pointer.set_grab(self, grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
    }

    // Copy and paste between X11 and Wayland apps.

    fn allow_selection_access(&mut self, _xwm: XwmId, _selection: SelectionTarget) -> bool {
        // Only the app with the keyboard may read the clipboard.
        let kb = self.seat.get_keyboard().unwrap();
        matches!(kb.current_focus(), Some(KbFocus::X11(_)))
    }

    fn send_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_type: String, fd: OwnedFd) {
        if selection == SelectionTarget::Clipboard {
            if let Some(png) = self.shot.clip_image.clone() {
                if mime_type == "image/png" {
                    crate::screenshot::write_clip(png, fd);
                }
                return;
            }
        }
        let seat = &self.seat;
        let res = match selection {
            SelectionTarget::Clipboard => request_data_device_client_selection(seat, mime_type, fd).map_err(|e| e.to_string()),
            SelectionTarget::Primary => request_primary_client_selection(seat, mime_type, fd).map_err(|e| e.to_string()),
        };
        if let Err(e) = res {
            tracing::debug!("paste into an X11 app: {e}");
        }
    }

    fn new_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_types: Vec<String>) {
        let dh = &self.display_handle;
        match selection {
            SelectionTarget::Clipboard => {
                self.shot.clip_image = None;
                set_data_device_selection(dh, &self.seat, mime_types, crate::screenshot::Clip::X11)
            }
            SelectionTarget::Primary => set_primary_selection(dh, &self.seat, mime_types, crate::screenshot::Clip::X11),
        }
    }

    fn cleared_selection(&mut self, _xwm: XwmId, selection: SelectionTarget) {
        let dh = &self.display_handle;
        match selection {
            SelectionTarget::Clipboard => clear_data_device_selection(dh, &self.seat),
            SelectionTarget::Primary => clear_primary_selection(dh, &self.seat),
        }
    }

    fn disconnected(&mut self, _xwm: XwmId) {
        tracing::warn!("Xwayland went away; X11 apps closed");
        self.xwm = None;
        self.x11_overlays.clear();
    }
}

impl Wm {
    /// Give the keyboard to an X11 window, then run a window action on it.
    fn with_focused(&mut self, window: &X11Surface, action: fn(&mut Wm)) {
        if let Some(w) = self.window_for_x11(window) {
            self.focus_window(Some(w));
            action(self);
        }
    }
}

/// The X11 window manager runs on the event loop, whose data wraps the
/// compositor state: forward everything to it.
impl XwmHandler for CalloopData {
    fn xwm_state(&mut self, xwm: XwmId) -> &mut X11Wm {
        self.state.xwm_state(xwm)
    }
    fn new_window(&mut self, xwm: XwmId, window: X11Surface) {
        self.state.new_window(xwm, window)
    }
    fn new_override_redirect_window(&mut self, xwm: XwmId, window: X11Surface) {
        self.state.new_override_redirect_window(xwm, window)
    }
    fn map_window_request(&mut self, xwm: XwmId, window: X11Surface) {
        self.state.map_window_request(xwm, window)
    }
    fn mapped_override_redirect_window(&mut self, xwm: XwmId, window: X11Surface) {
        self.state.mapped_override_redirect_window(xwm, window)
    }
    fn unmapped_window(&mut self, xwm: XwmId, window: X11Surface) {
        self.state.unmapped_window(xwm, window)
    }
    fn destroyed_window(&mut self, xwm: XwmId, window: X11Surface) {
        self.state.destroyed_window(xwm, window)
    }
    fn configure_request(
        &mut self,
        xwm: XwmId,
        window: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        reorder: Option<Reorder>,
    ) {
        self.state.configure_request(xwm, window, x, y, w, h, reorder)
    }
    fn configure_notify(&mut self, xwm: XwmId, window: X11Surface, geometry: Rectangle<i32, Logical>, above: Option<u32>) {
        self.state.configure_notify(xwm, window, geometry, above)
    }
    fn maximize_request(&mut self, xwm: XwmId, window: X11Surface) {
        self.state.maximize_request(xwm, window)
    }
    fn unmaximize_request(&mut self, xwm: XwmId, window: X11Surface) {
        self.state.unmaximize_request(xwm, window)
    }
    fn fullscreen_request(&mut self, xwm: XwmId, window: X11Surface) {
        self.state.fullscreen_request(xwm, window)
    }
    fn unfullscreen_request(&mut self, xwm: XwmId, window: X11Surface) {
        self.state.unfullscreen_request(xwm, window)
    }
    fn minimize_request(&mut self, xwm: XwmId, window: X11Surface) {
        self.state.minimize_request(xwm, window)
    }
    fn resize_request(&mut self, xwm: XwmId, window: X11Surface, button: u32, edge: X11ResizeEdge) {
        self.state.resize_request(xwm, window, button, edge)
    }
    fn move_request(&mut self, xwm: XwmId, window: X11Surface, button: u32) {
        self.state.move_request(xwm, window, button)
    }
    fn allow_selection_access(&mut self, xwm: XwmId, selection: SelectionTarget) -> bool {
        self.state.allow_selection_access(xwm, selection)
    }
    fn send_selection(&mut self, xwm: XwmId, selection: SelectionTarget, mime_type: String, fd: OwnedFd) {
        self.state.send_selection(xwm, selection, mime_type, fd)
    }
    fn new_selection(&mut self, xwm: XwmId, selection: SelectionTarget, mime_types: Vec<String>) {
        self.state.new_selection(xwm, selection, mime_types)
    }
    fn cleared_selection(&mut self, xwm: XwmId, selection: SelectionTarget) {
        self.state.cleared_selection(xwm, selection)
    }
    fn disconnected(&mut self, xwm: XwmId) {
        self.state.disconnected(xwm)
    }
}

impl Wm {
    pub fn window_for_x11(&self, x: &X11Surface) -> Option<Window> {
        self.space.elements().find(|w| w.x11_surface() == Some(x)).cloned()
    }

    /// An X11 window went away (closed or hidden by the app).
    fn forget_x11(&mut self, x: &X11Surface) {
        self.x11_overlays.retain(|o| o != x);
        let is = |w: &Window| w.x11_surface() == Some(x);
        let was_mapped = self.space.elements().find(|w| is(w)).cloned();
        if let Some(w) = &was_mapped {
            self.space.unmap_elem(w);
        }
        self.minimized.retain(|(w, _, _)| !is(w));
        self.pending_focus.retain(|w| !is(w));
        if self.hover.as_ref().map(|(w, _)| is(w)).unwrap_or(false) {
            self.hover = None;
        }
        for ws in &mut self.hidden {
            ws.windows.retain(|(w, _)| !is(w));
        }
        if was_mapped.is_some() {
            let top = self.top_window();
            self.focus_window(top);
        }
        self.redraw();
    }

    /// Move/resize asked by an X11 app: only while that button is held.
    fn x11_grab_start(&self, button: u32) -> Option<GrabStartData<Wm>> {
        let pointer = self.seat.get_pointer()?;
        // X numbers buttons 1, 2, 3; we only need one to still be held.
        let _ = button;
        let btn = self.button_down?;
        Some(GrabStartData { focus: None, button: btn, location: pointer.current_location() })
    }

    /// Tell X where each window is, after the user moved it.
    pub fn sync_x11(&mut self) {
        for w in self.space.elements() {
            let Some(x) = w.x11_surface() else { continue };
            let Some(loc) = self.space.element_location(w) else { continue };
            let geo = x.geometry();
            if geo.loc != loc && !x.is_override_redirect() {
                let _ = x.configure(Rectangle::new(loc, geo.size));
            }
        }
    }

    /// Raise an X11 window in the X stack too (menus open on the right one).
    pub fn raise_x11(&mut self, window: &Window) {
        if let (Some(x), Some(xwm)) = (window.x11_surface(), self.xwm.as_mut()) {
            let _ = xwm.raise_window(x);
        }
    }

    /// An X11 menu or tooltip under the pointer.
    pub fn x11_overlay_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        for x in self.x11_overlays.iter().rev() {
            let geo = x.geometry();
            if !geo.to_f64().contains(pos) {
                continue;
            }
            let Some(s) = x.wl_surface() else { continue };
            if let Some((s, p)) = under_from_surface_tree(&s, pos - geo.loc.to_f64(), (0, 0), WindowSurfaceType::ALL) {
                return Some((s, (p + geo.loc).to_f64()));
            }
        }
        None
    }

    pub fn send_x11_frames(&self, output: &Output, time: std::time::Duration) {
        for x in &self.x11_overlays {
            if let Some(s) = x.wl_surface() {
                smithay::desktop::utils::send_frames_surface_tree(&s, output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
            }
        }
    }
}
