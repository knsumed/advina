//! Pointer lock and confinement (games turning the camera with the mouse,
//! Xwayland's grabs) and raw mouse movement.

use smithay::{
    delegate_pointer_constraints, delegate_relative_pointer,
    input::pointer::PointerHandle,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
    wayland::pointer_constraints::{with_pointer_constraint, PointerConstraintsHandler},
};

use crate::Wm;

impl PointerConstraintsHandler for Wm {
    fn new_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>) {
        // Granted at once when the app already has the pointer; otherwise
        // when the pointer comes onto it.
        if pointer.current_focus().as_ref() == Some(surface) {
            with_pointer_constraint(surface, pointer, |c| {
                if let Some(c) = c {
                    c.activate();
                }
            });
        }
    }

    fn cursor_position_hint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>, location: Point<f64, Logical>) {
        // Where the app drew the pointer while it was locked: put it there
        // when the lock ends.
        let active = with_pointer_constraint(surface, pointer, |c| c.is_some_and(|c| c.is_active()));
        if !active {
            return;
        }
        let origin = self.surface_under(pointer.current_location()).filter(|(s, _)| s == surface).map(|(_, o)| o);
        if let Some(origin) = origin {
            pointer.set_location(origin + location);
        }
    }
}
delegate_pointer_constraints!(Wm);
delegate_relative_pointer!(Wm);
