mod compositor;
mod layers;
mod pointer;
mod xdg_shell;

use crate::Wm;

//
// Wl Seat
//

use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::Resource;
use smithay::wayland::output::OutputHandler;
use smithay::wayland::selection::data_device::{
    set_data_device_focus, ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
use smithay::wayland::selection::SelectionHandler;
use smithay::{delegate_data_device, delegate_output, delegate_seat};

impl SeatHandler for Wm {
    type KeyboardFocus = crate::xwayland::KbFocus;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Wm> {
        &mut self.seat_state
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: smithay::input::pointer::CursorImageStatus) {
        self.cursor_status = image;
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&crate::xwayland::KbFocus>) {
        let dh = &self.display_handle;
        let client = focused.and_then(|f| f.wl()).and_then(|s| dh.get_client(s.id()).ok());
        set_data_device_focus(dh, seat, client);
    }
}

delegate_seat!(Wm);

//
// Wl Data Device
//

impl SelectionHandler for Wm {
    type SelectionUserData = crate::screenshot::Clip;

    fn new_selection(
        &mut self,
        ty: smithay::wayland::selection::SelectionTarget,
        source: Option<smithay::wayland::selection::SelectionSource>,
        _seat: Seat<Self>,
    ) {
        // An app copied something: our screenshot is no longer the clipboard.
        if ty == smithay::wayland::selection::SelectionTarget::Clipboard {
            self.shot.clip_image = None;
        }
        if let Some(xwm) = self.xwm.as_mut() {
            if let Err(e) = xwm.new_selection(ty, source.map(|s| s.mime_types())) {
                tracing::debug!("clipboard to X11 apps: {e}");
            }
        }
    }

    fn send_selection(
        &mut self,
        ty: smithay::wayland::selection::SelectionTarget,
        mime_type: String,
        fd: std::os::fd::OwnedFd,
        _seat: Seat<Self>,
        user_data: &crate::screenshot::Clip,
    ) {
        if let crate::screenshot::Clip::Image(png) = user_data {
            if mime_type == "image/png" {
                crate::screenshot::write_clip(png.clone(), fd);
            }
            return;
        }
        // A Wayland app pastes what an X11 app copied.
        if let Some(xwm) = self.xwm.as_mut() {
            if let Err(e) = xwm.send_selection(ty, mime_type, fd, self.loop_handle.clone()) {
                tracing::debug!("paste from an X11 app: {e}");
            }
        }
    }
}

impl DataDeviceHandler for Wm {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl ClientDndGrabHandler for Wm {}
impl ServerDndGrabHandler for Wm {}

delegate_data_device!(Wm);

//
// Wl Output & Xdg Output
//

impl OutputHandler for Wm {}
delegate_output!(Wm);

//
// Selections other apps use: middle-click paste and clipboard managers (cliphist)
//

use smithay::wayland::selection::primary_selection::{PrimarySelectionHandler, PrimarySelectionState};
use smithay::wayland::selection::wlr_data_control::{DataControlHandler, DataControlState};
use smithay::{delegate_data_control, delegate_primary_selection};

impl PrimarySelectionHandler for Wm {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection_state
    }
}
delegate_primary_selection!(Wm);

impl DataControlHandler for Wm {
    fn data_control_state(&self) -> &DataControlState {
        &self.data_control_state
    }
}
delegate_data_control!(Wm);

//
// Decorations: ours (title bar with buttons on the left) whenever the app accepts.
//

use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode;
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::ToplevelSurface;
use smithay::{delegate_viewporter, delegate_xdg_decoration};

impl XdgDecorationHandler for Wm {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|s| s.decoration_mode = Some(DecorationMode::ServerSide));
        toplevel.send_pending_configure();
    }
    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: DecorationMode) {
        // We always prefer our own title bar so every window looks the same.
        self.new_decoration(toplevel);
    }
    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.new_decoration(toplevel);
    }
}
delegate_xdg_decoration!(Wm);
delegate_viewporter!(Wm);

// Virtual keyboards: the emoji picker types its emoji with wtype.
smithay::delegate_virtual_keyboard_manager!(Wm);
