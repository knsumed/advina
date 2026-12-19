use crate::{grabs::resize_grab, state::ClientState, Wm};
use smithay::{
    wayland::seat::WaylandFocus,
    backend::renderer::utils::on_commit_buffer_handler,
    delegate_compositor, delegate_shm,
    reexports::calloop::Interest,
    reexports::wayland_server::{
        protocol::{wl_buffer, wl_surface::WlSurface},
        Client, Resource,
    },
    wayland::{
        buffer::BufferHandler,
        compositor::{
            add_blocker, add_pre_commit_hook, get_parent, is_sync_subsurface, with_states, BufferAssignment,
            CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes,
        },
        dmabuf::get_dmabuf,
        drm_syncobj::DrmSyncobjCachedState,
        shm::{ShmHandler, ShmState},
    },
};

use super::xdg_shell;

impl CompositorHandler for Wm {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        if let Some(x) = client.get_data::<smithay::xwayland::XWaylandClientData>() {
            return &x.compositor_state;
        }
        &client.get_data::<ClientState>().unwrap().compositor_state
    }

    /// Show an app's GPU frame only once the GPU has finished drawing it:
    /// wait for its explicit sync point (NVIDIA) or, without one, for the
    /// buffer itself. Otherwise frames tear, flicker or come out black.
    fn new_surface(&mut self, surface: &WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, move |state, _dh, surface| {
            let mut acquire_point = None;
            let dmabuf = with_states(surface, |data| {
                acquire_point.clone_from(&data.cached_state.get::<DrmSyncobjCachedState>().pending().acquire_point);
                data.cached_state.get::<SurfaceAttributes>().pending().buffer.as_ref().and_then(|b| match b {
                    BufferAssignment::NewBuffer(buffer) => get_dmabuf(buffer).cloned().ok(),
                    _ => None,
                })
            });
            let Some(dmabuf) = dmabuf else { return };
            let Some(client) = surface.client() else { return };
            let wake = move |data: &mut crate::CalloopData| {
                let dh = data.state.display_handle.clone();
                data.state.client_compositor_state(&client).blocker_cleared(&mut data.state, &dh);
            };
            if let Some(point) = acquire_point {
                if let Ok((blocker, source)) = point.generate_blocker() {
                    let wake = wake.clone();
                    if state.loop_handle.insert_source(source, move |_, _, data| {
                        wake(data);
                        Ok(())
                    }).is_ok() {
                        add_blocker(surface, blocker);
                        return;
                    }
                }
            }
            if let Ok((blocker, source)) = dmabuf.generate_blocker(Interest::READ) {
                if state.loop_handle.insert_source(source, move |_, _, data| {
                    wake(data);
                    Ok(())
                }).is_ok() {
                    add_blocker(surface, blocker);
                }
            }
        });
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            if let Some(window) = self
                .space
                .elements()
                .find(|w| w.wl_surface().as_deref() == Some(&root))
            {
                window.on_commit();
            }
        };

        xdg_shell::handle_commit(&mut self.popups, &self.space, surface);
        resize_grab::handle_commit(&mut self.space, surface);
        self.layer_commit(surface);
        if let Some(i) = self.pending_focus.iter().position(|w| {
            w.wl_surface().as_deref() == Some(surface)
                && smithay::backend::renderer::utils::with_renderer_surface_state(surface, |s| s.buffer().is_some()).unwrap_or(false)
        }) {
            let w = self.pending_focus.remove(i);
            self.focus_window(Some(w));
        }
        self.redraw();
    }
}

impl BufferHandler for Wm {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for Wm {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

delegate_compositor!(Wm);
delegate_shm!(Wm);
