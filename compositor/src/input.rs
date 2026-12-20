//! Keyboard and mouse: shortcuts first, then the focused app.

use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent, KeyState,
        KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
    },
    desktop::{layer_map_for_output, WindowSurfaceType},
    input::{
        keyboard::{keysyms, FilterResult},
        pointer::{AxisFrame, ButtonEvent, Focus, GrabStartData, MotionEvent, RelativeMotionEvent},
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::{
        pointer_constraints::{with_pointer_constraint, PointerConstraint},
        shell::wlr_layer::{KeyboardInteractivity, Layer},
    },
};

use crate::{
    deco::{Button, Hit},
    actions::{shortcut, Action},
    grabs::{MoveSurfaceGrab, ResizeSurfaceGrab},
    state::Wm,
};

thread_local! {
    static LAST_TITLE_CLICK: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

impl Wm {
    /// Returns an action the backend must handle itself (switching VT).
    pub fn process_input_event<I: InputBackend>(&mut self, event: InputEvent<I>) -> Option<Action> {
        self.last_input = std::time::Instant::now();
        match event {
            InputEvent::Keyboard { event, .. } => return self.on_key(event.key_code(), event.state(), event.time_msec()),
            InputEvent::PointerMotion { event, .. } => {
                let pointer = self.seat.get_pointer().unwrap();
                let now = pointer.current_location();
                // An app holding the pointer (a game's camera, a grab): locked
                // means it does not move, confined means it stays inside.
                let mut locked = false;
                let mut confined: Option<(WlSurface, Point<f64, Logical>, Option<smithay::wayland::compositor::RegionAttributes>)> = None;
                let under_now = self.surface_under(now);
                if let Some((surface, origin)) = &under_now {
                    with_pointer_constraint(surface, &pointer, |c| match c {
                        Some(c) if c.is_active() => {
                            let inside = c.region().is_none_or(|r| r.contains((now - *origin).to_i32_round()));
                            if inside {
                                match &*c {
                                    PointerConstraint::Locked(_) => locked = true,
                                    PointerConstraint::Confined(cf) => confined = Some((surface.clone(), *origin, cf.region().cloned())),
                                }
                            }
                        }
                        _ => {}
                    });
                }
                pointer.relative_motion(
                    self,
                    under_now.clone(),
                    &RelativeMotionEvent { delta: event.delta(), delta_unaccel: event.delta_unaccel(), utime: event.time() },
                );
                if locked {
                    pointer.frame(self);
                    return None;
                }
                let mut pos = self.clamp_to_outputs(now + event.delta());
                if let Some((surface, origin, region)) = confined {
                    let stays = self.surface_under(pos).is_some_and(|(s, _)| s == surface)
                        && region.is_none_or(|r| r.contains((pos - origin).to_i32_round()));
                    if !stays {
                        pos = now;
                    }
                }
                self.pointer_to(pos, event.time_msec());
                self.activate_constraint(pos);
                pointer.frame(self);
            }
            InputEvent::PointerMotionAbsolute { event, .. } => {
                let Some(output) = self.output() else { return None };
                let geo = self.space.output_geometry(&output).unwrap();
                let pos = event.position_transformed(geo.size) + geo.loc.to_f64();
                self.pointer_to(pos, event.time_msec());
                self.seat.get_pointer().unwrap().frame(self);
            }
            InputEvent::PointerButton { event, .. } => self.on_button(event.button_code(), event.state(), event.time_msec()),
            InputEvent::PointerAxis { event, .. } => {
                let source = event.source();
                let h = event.amount(Axis::Horizontal).unwrap_or_else(|| event.amount_v120(Axis::Horizontal).unwrap_or(0.0) * 15.0 / 120.);
                let v = event.amount(Axis::Vertical).unwrap_or_else(|| event.amount_v120(Axis::Vertical).unwrap_or(0.0) * 15.0 / 120.);
                let mut frame = AxisFrame::new(event.time_msec()).source(source);
                if h != 0.0 {
                    frame = frame.value(Axis::Horizontal, h);
                    if let Some(d) = event.amount_v120(Axis::Horizontal) {
                        frame = frame.v120(Axis::Horizontal, d as i32);
                    }
                }
                if v != 0.0 {
                    frame = frame.value(Axis::Vertical, v);
                    if let Some(d) = event.amount_v120(Axis::Vertical) {
                        frame = frame.v120(Axis::Vertical, d as i32);
                    }
                }
                if source == AxisSource::Finger {
                    if event.amount(Axis::Horizontal) == Some(0.0) {
                        frame = frame.stop(Axis::Horizontal);
                    }
                    if event.amount(Axis::Vertical) == Some(0.0) {
                        frame = frame.stop(Axis::Vertical);
                    }
                }
                let pointer = self.seat.get_pointer().unwrap();
                pointer.axis(self, frame);
                pointer.frame(self);
            }
            _ => {}
        }
        None
    }

    fn on_key(&mut self, code: smithay::backend::input::Keycode, state: KeyState, time: u32) -> Option<Action> {
        if self.locked {
            self.focus_lock_surface();
        }
        let serial = SERIAL_COUNTER.next_serial();
        let keyboard = self.seat.get_keyboard().unwrap();
        let action = keyboard.input::<Action, _>(self, code, state, serial, time, |wm, mods, handle| {
            let sym = handle.modified_sym();
            let raw = sym.raw();
            tracing::debug!(?sym, ?state, alt = mods.alt, logo = mods.logo, "key");
            let is_super = raw == keysyms::KEY_Super_L || raw == keysyms::KEY_Super_R;
            if wm.locked {
                // Locked: keys go to the lock screen; only switching consoles works.
                wm.super_alone = false;
                if state == KeyState::Pressed {
                    if let Some(Action::Vt(n)) = shortcut(mods, sym) {
                        return FilterResult::Intercept(Action::Vt(n));
                    }
                }
                return FilterResult::Forward;
            }
            if let Some(result) = wm.modal_key(mods, sym, &handle.raw_syms(), state, is_super) {
                return result;
            }
            if state == KeyState::Pressed {
                if is_super {
                    wm.super_alone = true;
                    return FilterResult::Forward;
                }
                wm.super_alone = false;
                // Look at both the shifted and unshifted symbol of the key.
                let found = shortcut(mods, sym).or_else(|| handle.raw_syms().iter().find_map(|s| shortcut(mods, *s)));
                // Ctrl+Shift+S is a game control too (crouch, sprint, back):
                // a full-screen window keeps it. Print and Super+Shift+S still work.
                let game_keys = !mods.logo && wm.top_layer_hidden();
                if let Some(action) = found.filter(|a| !(game_keys && matches!(a, Action::Screenshot(crate::screenshot::Kind::Area)) && !is_print(raw))) {
                    return FilterResult::Intercept(action);
                }
            } else if is_super && wm.super_alone {
                // Super tapped alone: open the search bar (unless turned off).
                wm.super_alone = false;
                if wm.theme.super_action == "search" {
                    return FilterResult::Intercept(Action::Spawn(vec!["advina".into(), "search".into()]));
                }
            }
            FilterResult::Forward
        });
        match action {
            Some(Action::Vt(n)) => return Some(Action::Vt(n)),
            Some(a) => self.run(a),
            None => {}
        }
        None
    }

    fn on_button(&mut self, button: u32, state: ButtonState, time: u32) {
        let pointer = self.seat.get_pointer().unwrap();
        let keyboard = self.seat.get_keyboard().unwrap();
        let serial = SERIAL_COUNTER.next_serial();
        self.super_alone = false;
        let pos = pointer.current_location();
        self.button_down = (state == ButtonState::Pressed).then_some(button);

        if self.locked {
            self.focus_lock_surface();
            pointer.button(self, &ButtonEvent { button, state, serial, time });
            pointer.frame(self);
            return;
        }
        if self.modal() && !pointer.is_grabbed() && self.modal_button(button, state, pos) {
            pointer.frame(self);
            return;
        }
        if state == ButtonState::Pressed && !pointer.is_grabbed() && self.layer_wanting_focus_at(pos).is_none() {
            if let Some((window, loc, hit)) = self.decoration_at(pos) {
                self.focus_window(Some(window.clone()));
                if button == BTN_LEFT {
                    self.on_decoration(window, loc, hit, pos, button, serial);
                }
                return;
            }
        }
        if state == ButtonState::Pressed && !pointer.is_grabbed() {
            // A click on a layer that wants the keyboard (search, panel) focuses it.
            if let Some(surface) = self.layer_wanting_focus_at(pos) {
                keyboard.set_focus(self, Some(surface.into()), serial);
            } else if let Some((window, loc)) = self.space.element_under(pos).filter(|(w, _)| !crate::deco::is_hiding(w)).map(|(w, l)| (w.clone(), l)) {
                self.focus_window(Some(window.clone()));
                // Super + drag moves, Super + right drag resizes.
                if keyboard.modifier_state().logo {
                    pointer.button(self, &ButtonEvent { button, state, serial, time });
                    let start = GrabStartData { focus: None, button, location: pos };
                    if button == BTN_LEFT {
                        let grab = MoveSurfaceGrab { start_data: start, window, initial_window_location: loc };
                        pointer.set_grab(self, grab, serial, Focus::Clear);
                    } else if button == BTN_RIGHT {
                        let rect = smithay::utils::Rectangle::new(loc, window.geometry().size);
                        let grab = ResizeSurfaceGrab::start(start, window, crate::grabs::resize_grab::ResizeEdge::BOTTOM_RIGHT, rect);
                        pointer.set_grab(self, grab, serial, Focus::Clear);
                    }
                    pointer.frame(self);
                    return;
                }
            } else if let Some(surface) = self.desktop_layer_wanting_focus_at(pos) {
                // A desktop widget you can type in (the notes).
                keyboard.set_focus(self, Some(surface.into()), serial);
            } else if self.surface_under(pos).is_none() {
                self.focus_window(None);
                // Right click on the bare desktop: the desktop menu.
                if button == BTN_RIGHT {
                    let origin = self.space.output_under(pos).next().and_then(|o| self.space.output_geometry(o)).map(|g| g.loc.to_f64()).unwrap_or_default();
                    let at = pos - origin;
                    let argv = vec!["advina".into(), "menu".into(), (at.x as i32).to_string(), (at.y as i32).to_string()];
                    crate::actions::spawn(&argv, &self.socket_name);
                }
            }
        }
        pointer.button(self, &ButtonEvent { button, state, serial, time });
        pointer.frame(self);
    }

    fn layer_wanting_focus_at(&self, pos: Point<f64, Logical>) -> Option<WlSurface> {
        let output = self.space.output_under(pos).next()?;
        let geo = self.space.output_geometry(output)?;
        let map = layer_map_for_output(output);
        for layer in [Layer::Overlay, Layer::Top] {
            if layer == Layer::Top && self.top_layer_hidden() {
                continue;
            }
            if let Some(l) = map.layer_under(layer, pos - geo.loc.to_f64()) {
                if l.can_receive_keyboard_focus() {
                    return Some(l.wl_surface().clone());
                }
                return None;
            }
        }
        None
    }

    /// A layer under the windows (a desktop widget) at `pos` that takes the keyboard.
    fn desktop_layer_wanting_focus_at(&self, pos: Point<f64, Logical>) -> Option<WlSurface> {
        let output = self.space.output_under(pos).next()?;
        let geo = self.space.output_geometry(output)?;
        let map = layer_map_for_output(output);
        for layer in [Layer::Bottom, Layer::Background] {
            if let Some(l) = map.layer_under(layer, pos - geo.loc.to_f64()) {
                return l.can_receive_keyboard_focus().then(|| l.wl_surface().clone());
            }
        }
        None
    }

    /// Give the keyboard to a layer surface that asks for it exclusively
    /// (the search bar), or back to the top window when it goes away.
    pub fn update_layer_focus(&mut self) {
        if self.locked {
            return;
        }
        let Some(output) = self.output() else { return };
        let exclusive = {
            let map = layer_map_for_output(&output);
            let found = map
                .layers()
                .rev()
                .find(|l| {
                    matches!(l.layer(), Layer::Top | Layer::Overlay)
                        && l.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
                })
                .map(|l| l.wl_surface().clone());
            found
        };
        let keyboard = self.seat.get_keyboard().unwrap();
        let current = keyboard.current_focus();
        match exclusive {
            Some(s) if current.as_ref().and_then(|f| f.wl()).as_ref() != Some(&s) => {
                keyboard.set_focus(self, Some(s.into()), SERIAL_COUNTER.next_serial());
            }
            Some(_) => {}
            None => {
                // Focus on a surface that no longer exists, or on nothing: back to the top window.
                let alive = current.as_ref().map(|f| match f {
                    crate::xwayland::KbFocus::X11(x) => self.window_for_x11(x).is_some(),
                    crate::xwayland::KbFocus::Wl(s) => {
                        // A layer surface on any screen (the notes may be on another one).
                        self.window_for_surface(s).is_some() || self.space.outputs().any(|o| layer_map_for_output(o).layer_for_surface(s, WindowSurfaceType::TOPLEVEL).is_some())
                    }
                });
                if alive != Some(true) {
                    let top = self.top_window();
                    self.focus_window(top);
                }
            }
        }
    }

    /// The top-most window whose title bar or edge is under `pos`.
    pub fn decoration_at(&self, pos: Point<f64, Logical>) -> Option<(smithay::desktop::Window, Point<i32, Logical>, Hit)> {
        if self.surface_under(pos).is_some() {
            return None;
        }
        for w in self.space.elements().rev().filter(|w| !crate::deco::is_hiding(w)) {
            let loc = self.space.element_location(w)?;
            if let Some(hit) = crate::deco::decorated_hit(w, pos - loc.to_f64()) {
                return Some((w.clone(), loc, hit));
            }
            if w.bbox().to_f64().contains(pos - (loc - w.geometry().loc).to_f64()) {
                return None;
            }
        }
        None
    }

    fn on_decoration(&mut self, window: smithay::desktop::Window, loc: Point<i32, Logical>, hit: Hit, pos: Point<f64, Logical>, button: u32, serial: smithay::utils::Serial) {
        let pointer = self.seat.get_pointer().unwrap();
        let start = GrabStartData { focus: None, button, location: pos };
        match hit {
            Hit::Button(Button::Close) => self.run(Action::Close),
            Hit::Button(Button::Minimize) => self.run(Action::Minimize),
            Hit::Button(Button::Fullscreen) => self.run(Action::ToggleFullscreen),
            Hit::Title => {
                // Double-click maximizes, like on every desktop.
                let now = std::time::Instant::now();
                let double = LAST_TITLE_CLICK.with(|c| {
                    let prev = c.replace(Some(now));
                    prev.map(|p| now.duration_since(p).as_millis() < 400).unwrap_or(false)
                });
                if double {
                    LAST_TITLE_CLICK.with(|c| c.set(None));
                    self.run(Action::ToggleMaximize);
                    return;
                }
                let grab = MoveSurfaceGrab { start_data: start, window, initial_window_location: loc };
                pointer.set_grab(self, grab, serial, Focus::Clear);
            }
            Hit::Edge(edge) => {
                let rect = smithay::utils::Rectangle::new(loc, window.geometry().size);
                if let Some(t) = window.toplevel() {
                    t.with_pending_state(|s| s.states.set(smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Resizing));
                    t.send_pending_configure();
                }
                let grab = ResizeSurfaceGrab::start(start, window, edge, rect);
                pointer.set_grab(self, grab, serial, Focus::Clear);
            }
        }
    }

    fn update_hover(&mut self, pos: Point<f64, Logical>) {
        let hit = self.decoration_at(pos);
        // Keep the arrow while a resize is under way, even if the pointer runs ahead.
        if !self.seat.get_pointer().map(|p| p.is_grabbed()).unwrap_or(false) {
            self.edge_cursor = match &hit {
                Some((_, _, Hit::Edge(e))) => Some(crate::deco::edge_cursor(*e)),
                _ => None,
            };
        }
        let new = match hit {
            Some((w, _, Hit::Button(b))) => Some((w, b)),
            _ => None,
        };
        if new != self.hover {
            self.hover = new;
            self.redraw();
        }
    }

    fn pointer_to(&mut self, pos: Point<f64, Logical>, time: u32) {
        self.update_hover(pos);
        if self.shot.select.is_some() {
            self.select_motion(pos);
        } else if self.overview.is_some() {
            self.overview_motion(pos);
        } else if self.switcher.is_some() {
            self.switcher_hover(pos);
        }
        let serial = SERIAL_COUNTER.next_serial();
        let pointer = self.seat.get_pointer().unwrap();
        let under = self.surface_under(pos);
        pointer.motion(self, under, &MotionEvent { location: pos, serial, time });
        self.redraw();
    }

    /// The pointer came onto an app that asked to lock or confine it.
    fn activate_constraint(&mut self, pos: Point<f64, Logical>) {
        let pointer = self.seat.get_pointer().unwrap();
        let Some((surface, origin)) = self.surface_under(pos) else { return };
        if pointer.current_focus().as_ref() != Some(&surface) {
            return;
        }
        with_pointer_constraint(&surface, &pointer, |c| {
            if let Some(c) = c {
                if !c.is_active() && c.region().is_none_or(|r| r.contains((pos - origin).to_i32_round())) {
                    c.activate();
                }
            }
        });
    }

    fn clamp_to_outputs(&self, pos: Point<f64, Logical>) -> Point<f64, Logical> {
        let mut best = pos;
        let mut best_dist = f64::MAX;
        for o in self.space.outputs() {
            let Some(g) = self.space.output_geometry(o) else { continue };
            let x = pos.x.clamp(g.loc.x as f64, (g.loc.x + g.size.w - 1) as f64);
            let y = pos.y.clamp(g.loc.y as f64, (g.loc.y + g.size.h - 1) as f64);
            let d = (x - pos.x).powi(2) + (y - pos.y).powi(2);
            if d < best_dist {
                best_dist = d;
                best = (x, y).into();
            }
        }
        best
    }
}

impl Wm {
    /// Keys while the switcher, overview or screenshot selection is open.
    /// `None`: not handled here, go on as usual.
    fn modal_key(
        &mut self,
        mods: &smithay::input::keyboard::ModifiersState,
        sym: smithay::input::keyboard::Keysym,
        raw_syms: &[smithay::input::keyboard::Keysym],
        state: KeyState,
        is_super: bool,
    ) -> Option<FilterResult<Action>> {
        let raw = sym.raw();
        let pressed = state == KeyState::Pressed;
        let k = keysyms::KEY_Escape;
        if self.shot.select.is_some() {
            if !pressed {
                return Some(FilterResult::Forward);
            }
            return Some(FilterResult::Intercept(match raw {
                x if x == k => Action::SelectCancel,
                keysyms::KEY_Return | keysyms::KEY_KP_Enter | keysyms::KEY_space => Action::SelectWhole,
                _ => Action::Nothing,
            }));
        }
        if self.switcher.is_some() {
            let alt_key = raw == keysyms::KEY_Alt_L || raw == keysyms::KEY_Alt_R || raw == keysyms::KEY_Meta_L || raw == keysyms::KEY_Meta_R;
            if (!pressed && alt_key) || !mods.alt {
                return Some(FilterResult::Intercept(Action::SwitcherCommit));
            }
            if !pressed {
                return Some(FilterResult::Forward);
            }
            return Some(FilterResult::Intercept(match raw {
                keysyms::KEY_Tab => Action::SwitcherStep(if mods.shift { -1 } else { 1 }),
                keysyms::KEY_ISO_Left_Tab | keysyms::KEY_Left | keysyms::KEY_Up => Action::SwitcherStep(-1),
                keysyms::KEY_Right | keysyms::KEY_Down | keysyms::KEY_grave => Action::SwitcherStep(1),
                keysyms::KEY_Return | keysyms::KEY_KP_Enter => Action::SwitcherCommit,
                x if x == k => Action::SwitcherCancel,
                _ => Action::Nothing,
            }));
        }
        if self.overview.is_some() {
            if !pressed {
                if is_super && self.super_alone {
                    // Tapping Super closes the overview.
                    self.super_alone = false;
                    return Some(FilterResult::Intercept(Action::Overview));
                }
                return Some(FilterResult::Forward);
            }
            if is_super {
                self.super_alone = true;
                return Some(FilterResult::Forward);
            }
            self.super_alone = false;
            let found = shortcut(mods, sym).or_else(|| raw_syms.iter().find_map(|s| shortcut(mods, *s)));
            let action = match (raw, found) {
                (x, _) if x == k => Action::Overview,
                (_, Some(a @ (Action::Overview | Action::Workspace(_) | Action::WorkspaceBy(_) | Action::Screenshot(_)))) => a,
                (_, Some(Action::Switcher(_))) => Action::Nothing,
                (_, Some(a)) => {
                    self.overview = None;
                    a
                }
                (keysyms::KEY_Left, None) => Action::OverviewArrow(-1, 0),
                (keysyms::KEY_Right, None) => Action::OverviewArrow(1, 0),
                (keysyms::KEY_Up, None) => Action::OverviewArrow(0, -1),
                (keysyms::KEY_Down, None) => Action::OverviewArrow(0, 1),
                (keysyms::KEY_Tab, None) => Action::OverviewArrow(1, 0),
                (keysyms::KEY_Return | keysyms::KEY_KP_Enter | keysyms::KEY_space, None) => Action::OverviewEnter,
                (_, None) => {
                    // Digits switch workspace, with or without Super.
                    let n = raw_syms.iter().chain(std::iter::once(&sym)).find_map(|s| digit_key(s.raw()));
                    match n {
                        Some(n) if n >= 1 && n <= crate::state::WORKSPACES => Action::Workspace(n - 1),
                        _ => Action::Nothing,
                    }
                }
            };
            return Some(FilterResult::Intercept(action));
        }
        None
    }

    /// Mouse buttons while a compositor screen is open. True when used up.
    fn modal_button(&mut self, button: u32, state: ButtonState, pos: Point<f64, Logical>) -> bool {
        let pressed = state == ButtonState::Pressed;
        let left = button == BTN_LEFT;
        if self.shot.select.is_some() {
            self.select_button(pressed, left);
            return true;
        }
        if self.switcher.is_some() {
            if pressed && left {
                if let Some(i) = self.switcher_tile_at(pos) {
                    if let Some(s) = self.switcher.as_mut() {
                        s.index = i;
                    }
                    self.switcher_commit();
                }
            }
            return true;
        }
        if self.overview.is_some() {
            // The bar and its popups still work.
            let pressing = self.overview.as_ref().map(|o| o.press.is_some()).unwrap_or(false);
            if self.surface_under(pos).is_some() && !pressing {
                return false;
            }
            self.overview_button(pressed, left);
            return true;
        }
        false
    }

    fn switcher_tile_at(&self, pos: Point<f64, Logical>) -> Option<usize> {
        let s = self.switcher.as_ref()?;
        let geo = self.space.output_geometry(&s.output)?;
        let (_, tiles) = crate::overview::switcher_layout(geo.size, s.items.len());
        let p = pos.to_i32_round() - geo.loc;
        tiles.iter().position(|t| t.contains(p))
    }

    fn switcher_hover(&mut self, pos: Point<f64, Logical>) {
        if let Some(i) = self.switcher_tile_at(pos) {
            if let Some(s) = self.switcher.as_mut() {
                if s.index != i {
                    s.index = i;
                    self.redraw();
                }
            }
        }
    }
}

fn is_print(raw: u32) -> bool {
    raw == keysyms::KEY_Print || raw == keysyms::KEY_Sys_Req
}

fn digit_key(raw: u32) -> Option<usize> {
    match raw {
        keysyms::KEY_1..=keysyms::KEY_9 => Some((raw - keysyms::KEY_0) as usize),
        keysyms::KEY_KP_1..=keysyms::KEY_KP_9 => Some((raw - keysyms::KEY_KP_0) as usize),
        _ => None,
    }
}

/// Apply the touchpad and mouse settings to one libinput device.
pub fn configure_device(mut device: smithay::reexports::input::Device, theme: &crate::theme::Theme) {
    if device.config_tap_finger_count() > 0 {
        let _ = device.config_tap_set_enabled(theme.tap_to_click);
        let _ = device.config_dwt_set_enabled(true);
    }
    if device.config_scroll_has_natural_scroll() {
        // Natural scrolling is a touchpad habit; mice keep the usual direction
        // unless they have no touchpad-like tap support at all.
        let touchpad = device.config_tap_finger_count() > 0;
        let _ = device.config_scroll_set_natural_scroll_enabled(touchpad && theme.natural_scroll);
    }
    if device.config_accel_is_available() {
        let _ = device.config_accel_set_speed(theme.pointer_speed);
    }
}
