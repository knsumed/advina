//! Screen locking (ext-session-lock-v1).
//!
//! `advina lock` asks to lock; from then on advina-compositor shows nothing but the
//! lock surfaces and sends all input to them. If the lock screen crashes the
//! session stays locked (the screens stay blank), and running `advina lock`
//! again replaces it — the same rules as GNOME and KDE.

use smithay::{
    backend::renderer::{
        element::{surface::render_elements_from_surface_tree, Kind},
        ImportAll, ImportMem, Renderer, Texture,
    },
    delegate_session_lock,
    output::Output,
    reexports::wayland_server::protocol::{wl_output::WlOutput, wl_surface::WlSurface},
    utils::{Logical, Point, Scale, SERIAL_COUNTER},
    wayland::session_lock::{LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker},
};

use crate::{render::WmElement, state::Wm};

impl SessionLockHandler for Wm {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.session_lock_state
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        // A new lock replaces a previous one whose client went away.
        self.lock_surfaces.clear();
        self.locked = true;
        self.lock_changed = Some(std::time::Instant::now());
        self.switcher = None;
        self.overview = None;
        self.shot.select = None;
        self.hover = None;
        self.super_alone = false;
        let serial = SERIAL_COUNTER.next_serial();
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.unset_grab(self, serial, 0);
        }
        if let Some(kb) = self.seat.get_keyboard() {
            kb.set_focus(self, None, serial);
        }
        confirmation.lock();
        self.needs_redraw = true;
    }

    fn unlock(&mut self) {
        self.locked = false;
        self.lock_changed = Some(std::time::Instant::now());
        self.lock_surfaces.clear();
        let top = self.top_window();
        self.focus_window(top);
        self.needs_redraw = true;
    }

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        let Some(output) = Output::from_resource(&output) else { return };
        configure(&surface, &output, self);
        self.lock_surfaces.retain(|(o, _)| *o != output);
        self.lock_surfaces.push((output, surface.clone()));
        // The keyboard goes to the lock screen right away.
        if let Some(kb) = self.seat.get_keyboard() {
            kb.set_focus(self, Some(surface.wl_surface().clone().into()), SERIAL_COUNTER.next_serial());
        }
        self.needs_redraw = true;
    }
}
delegate_session_lock!(Wm);

/// Size the lock surface to cover its screen.
fn configure(surface: &LockSurface, output: &Output, wm: &Wm) {
    let Some(geo) = wm.space.output_geometry(output) else { return };
    let size = (geo.size.w.max(1) as u32, geo.size.h.max(1) as u32);
    let changed = surface.with_pending_state(|s| {
        let new = Some(size.into());
        let changed = s.size != new;
        s.size = new;
        changed
    });
    if changed {
        surface.send_configure();
    }
}

impl Wm {
    /// The lock surface for `output`, if the lock screen made one.
    pub fn lock_surface_for(&self, output: &Output) -> Option<&LockSurface> {
        self.lock_surfaces.iter().find(|(o, s)| o == output && s.alive()).map(|(_, s)| s)
    }

    /// While locked: the lock surface under the pointer, or none at all.
    pub fn lock_surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.space.output_under(pos).next()?;
        let geo = self.space.output_geometry(output)?;
        let surface = self.lock_surface_for(output)?;
        Some((surface.wl_surface().clone(), geo.loc.to_f64()))
    }

    /// Keep the keyboard on the lock surface of the screen under the pointer.
    pub fn focus_lock_surface(&mut self) {
        let pos = self.seat.get_pointer().map(|p| p.current_location()).unwrap_or_default();
        let output = self.space.output_under(pos).next().cloned().or_else(|| self.output());
        let surface = output.as_ref().and_then(|o| self.lock_surface_for(o)).or_else(|| self.lock_surfaces.first().map(|(_, s)| s));
        let Some(surface) = surface.map(|s| s.wl_surface().clone()) else { return };
        if let Some(kb) = self.seat.get_keyboard() {
            let surface = crate::xwayland::KbFocus::from(surface);
            if kb.current_focus().as_ref() != Some(&surface) {
                kb.set_focus(self, Some(surface), SERIAL_COUNTER.next_serial());
            }
        }
    }
}

thread_local! {
    /// When the lock screen of the current lock first had a picture.
    static SHOWN: std::cell::Cell<(Option<std::time::Instant>, Option<std::time::Instant>)> = const { std::cell::Cell::new((None, None)) };
}

/// How long locking and unlocking animate.
const LOCK_ANIM: f32 = 0.55;

/// 0 → 1 (eased) while the lock / unlock animation runs, None after it.
pub fn progress(since: Option<std::time::Instant>, animate: bool) -> Option<f32> {
    let t = since?.elapsed().as_secs_f32() / LOCK_ANIM;
    (animate && t < 1.0).then(|| 1.0 - (1.0 - t).powi(3))
}

/// What a locked screen shows: the lock surface only (black until it
/// exists). While locking animates, the lock screen fades and settles in
/// over the darkening desktop; input already goes to the lock only.
pub fn locked_elements<R>(wm: &Wm, renderer: &mut R, output: &Output, front: Vec<WmElement<R>>) -> Vec<WmElement<R>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    use smithay::backend::renderer::element::utils::RescaleRenderElement;
    let mut out = front;
    // The desktop darkens from the moment of locking...
    let t = progress(wm.lock_changed, wm.theme.animations);
    let scale = Scale::from(output.current_scale().fractional_scale());
    let has_buffer = |s: &WlSurface| smithay::backend::renderer::utils::with_renderer_surface_state(s, |st| st.buffer().is_some()).unwrap_or(false);
    let surface = wm.lock_surface_for(output);
    if let Some(surface) = surface {
        configure(surface, output, wm);
    }
    // ...and the lock screen fades in from its first picture, however long
    // its program took to start.
    let shown = surface.filter(|s| has_buffer(s.wl_surface())).map(|_| {
        SHOWN.with(|c| {
            let (lock, at) = c.get();
            if lock != wm.lock_changed || at.is_none() {
                let now = std::time::Instant::now();
                c.set((wm.lock_changed, Some(now)));
                now
            } else {
                at.unwrap()
            }
        })
    });
    let appear = shown.and_then(|at| progress(Some(at), wm.theme.animations));
    if appear.is_some() {
        crate::render::ANIMATING.with(|a| a.set(true));
    }
    if let (Some(surface), Some(_)) = (surface, shown) {
        let t = appear;
        let alpha = t.unwrap_or(1.0);
        let elems = render_elements_from_surface_tree(renderer, surface.wl_surface(), (0, 0), scale, alpha, Kind::Unspecified);
        match t {
            Some(t) => {
                let size = output.current_mode().map(|m| output.current_transform().transform_size(m.size)).unwrap_or_default();
                let center = smithay::utils::Point::<i32, smithay::utils::Physical>::from((size.w / 2, size.h / 2));
                let zoom = 1.0 + 0.05 * (1.0 - t as f64);
                out.extend(elems.into_iter().map(|e| WmElement::Scaled(RescaleRenderElement::from_element(e, center, zoom))));
            }
            None => out.extend(elems.into_iter().map(WmElement::Surface)),
        }
    }
    if let Some(t) = t {
        // The desktop underneath, sinking into the dark.
        if let Some(veil) = crate::render::solid(output, [0.0, 0.0, 0.0, 0.25 + 0.75 * t], &crate::render::LOCK_VEIL_ID) {
            out.push(WmElement::Solid(veil));
        }
        out.extend(crate::render::screen_elements(wm, renderer, output, Vec::new()));
        crate::render::ANIMATING.with(|a| a.set(true));
    }
    out
}

/// Frame callbacks for lock surfaces, so the lock screen keeps drawing.
pub fn send_frames(wm: &Wm, output: &Output) {
    if let Some(surface) = wm.lock_surface_for(output) {
        let time = wm.start_time.elapsed();
        smithay::desktop::utils::send_frames_surface_tree(surface.wl_surface(), output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
    }
}
