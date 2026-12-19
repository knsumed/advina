//! Things the user can do: shortcuts, workspaces, focus, launching programs.

use smithay::{
    wayland::seat::WaylandFocus,
    desktop::Window,
    input::keyboard::{keysyms, Keysym, ModifiersState},
    reexports::wayland_protocols::xdg::shell::server::xdg_toplevel,
    utils::{Logical, Point, Rectangle, Size, SERIAL_COUNTER},
};

use crate::state::{Wm, WORKSPACES};

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Spawn(Vec<String>),
    Close,
    Workspace(usize),
    MoveToWorkspace(usize),
    ToggleMaximize,
    ToggleFullscreen,
    Minimize,
    Quit,
    /// Switch to virtual terminal N (Ctrl+Alt+F1..F12), real hardware only.
    Vt(i32),
    /// Super+A / Super+Tab: open or close the overview.
    Overview,
    /// Alt+Tab (true: backwards with Shift).
    Switcher(bool),
    SwitcherStep(i32),
    SwitcherCommit,
    SwitcherCancel,
    OverviewArrow(i32, i32),
    OverviewEnter,
    Screenshot(crate::screenshot::Kind),
    SelectWhole,
    SelectCancel,
    /// Super+Left / Super+Right: fill half of the screen.
    Snap(Side),
    /// Super+Up.
    Maximize,
    /// Super+Down: restore a maximized or snapped window, else minimize.
    RestoreOrMinimize,
    /// Super+D: hide every window, again to bring them back.
    ShowDesktop,
    /// Super+Ctrl+Left/Right: previous or next workspace.
    WorkspaceBy(i32),
    /// Super+C: put the window in the middle of the screen.
    Center,
    /// Swallow the key.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    Left,
    Right,
}

fn sh(cmd: &str) -> Action {
    Action::Spawn(vec!["sh".into(), "-c".into(), cmd.into()])
}

/// The keyboard shortcuts. `None` means the key goes to the focused app.
pub fn shortcut(mods: &ModifiersState, sym: Keysym) -> Option<Action> {
    let raw = sym.raw();
    if mods.ctrl && mods.alt && (keysyms::KEY_XF86Switch_VT_1..=keysyms::KEY_XF86Switch_VT_12).contains(&raw) {
        return Some(Action::Vt((raw - keysyms::KEY_XF86Switch_VT_1 + 1) as i32));
    }
    if mods.alt && !mods.logo && raw == keysyms::KEY_F4 {
        return Some(Action::Close);
    }
    if mods.alt && !mods.logo && !mods.ctrl && (raw == keysyms::KEY_Tab || raw == keysyms::KEY_ISO_Left_Tab) {
        return Some(Action::Switcher(mods.shift || raw == keysyms::KEY_ISO_Left_Tab));
    }
    use crate::screenshot::Kind;
    let is_s = raw == keysyms::KEY_S || raw == keysyms::KEY_s;
    if mods.shift && is_s && (mods.ctrl != mods.logo) && !mods.alt {
        // Ctrl+Shift+S or Super+Shift+S: choose an area.
        return Some(Action::Screenshot(Kind::Area));
    }
    if raw == keysyms::KEY_Print || raw == keysyms::KEY_Sys_Req {
        return Some(Action::Screenshot(if mods.shift {
            Kind::Area
        } else if mods.alt {
            Kind::Window
        } else {
            Kind::Screen
        }));
    }
    if mods.ctrl && mods.alt && !mods.logo {
        match raw {
            keysyms::KEY_t | keysyms::KEY_T => return Some(sh("${ADVINA_TERMINAL:-advina terminal}")),
            keysyms::KEY_Delete | keysyms::KEY_KP_Delete => return Some(Action::Spawn(vec!["advina".into(), "power".into()])),
            _ => {}
        }
    }
    // Media keys work without modifiers.
    match raw {
        keysyms::KEY_XF86AudioRaiseVolume => return Some(sh("wpctl set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%+")),
        keysyms::KEY_XF86AudioLowerVolume => return Some(sh("wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-")),
        keysyms::KEY_XF86AudioMute => return Some(sh("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle")),
        keysyms::KEY_XF86AudioPlay => return Some(sh("playerctl play-pause")),
        keysyms::KEY_XF86AudioNext => return Some(sh("playerctl next")),
        keysyms::KEY_XF86AudioPrev => return Some(sh("playerctl previous")),
        keysyms::KEY_XF86MonBrightnessUp => return Some(sh("brightnessctl set 5%+")),
        keysyms::KEY_XF86MonBrightnessDown => return Some(sh("brightnessctl set 5%-")),
        // F11 alone puts the focused window in full screen and back.
        keysyms::KEY_F11 if !mods.logo && !mods.ctrl && !mods.alt && !mods.shift => return Some(Action::ToggleFullscreen),
        _ => {}
    }
    if !mods.logo {
        return None;
    }
    // Alt+Super+C: start or stop recording the screen.
    if mods.alt && !mods.ctrl && (raw == keysyms::KEY_c || raw == keysyms::KEY_C) {
        tracing::info!("Alt+Super+C: screen recording");
        return Some(Action::Spawn(vec!["advina".into(), "record".into()]));
    }
    // Super + digit (using the key position, so it works on AZERTY too).
    if let Some(n) = digit(raw) {
        if n >= 1 && n <= WORKSPACES {
            return Some(if mods.shift { Action::MoveToWorkspace(n - 1) } else { Action::Workspace(n - 1) });
        }
    }
    if mods.ctrl {
        return match raw {
            keysyms::KEY_Left | keysyms::KEY_KP_Left => Some(Action::WorkspaceBy(-1)),
            keysyms::KEY_Right | keysyms::KEY_KP_Right => Some(Action::WorkspaceBy(1)),
            _ => None,
        };
    }
    let action = match raw {
        keysyms::KEY_space => sh("advina search"),
        keysyms::KEY_period | keysyms::KEY_semicolon => sh("advina emoji"),
        keysyms::KEY_a | keysyms::KEY_A | keysyms::KEY_Tab => Action::Overview,
        keysyms::KEY_Page_Up => Action::WorkspaceBy(-1),
        keysyms::KEY_Page_Down => Action::WorkspaceBy(1),
        keysyms::KEY_Left | keysyms::KEY_KP_Left => Action::Snap(Side::Left),
        keysyms::KEY_Right | keysyms::KEY_KP_Right => Action::Snap(Side::Right),
        keysyms::KEY_Up | keysyms::KEY_KP_Up => Action::Maximize,
        keysyms::KEY_Down | keysyms::KEY_KP_Down => Action::RestoreOrMinimize,
        keysyms::KEY_d | keysyms::KEY_D => Action::ShowDesktop,
        keysyms::KEY_c | keysyms::KEY_C => Action::Center,
        keysyms::KEY_e | keysyms::KEY_E if !mods.shift => sh("advina files"),
        keysyms::KEY_q | keysyms::KEY_Q => Action::Close,
        keysyms::KEY_h | keysyms::KEY_H => sh("advina settings"),
        keysyms::KEY_w | keysyms::KEY_W => sh("advina wallpapers"),
        keysyms::KEY_Return => sh("${ADVINA_TERMINAL:-advina terminal}"),
        keysyms::KEY_e | keysyms::KEY_E if mods.shift => Action::Quit,
        keysyms::KEY_f | keysyms::KEY_F => Action::ToggleMaximize,
        keysyms::KEY_m | keysyms::KEY_M => Action::Minimize,
        keysyms::KEY_l | keysyms::KEY_L => Action::Spawn(vec!["advina".into(), "lock".into()]),
        _ => return None,
    };
    Some(action)
}

/// 1..9 from the number row, also the AZERTY symbols on those keys.
fn digit(raw: u32) -> Option<usize> {
    match raw {
        keysyms::KEY_1..=keysyms::KEY_9 => Some((raw - keysyms::KEY_0) as usize),
        keysyms::KEY_exclam => Some(1),
        keysyms::KEY_ampersand => Some(1),
        keysyms::KEY_eacute => Some(2),
        keysyms::KEY_at => Some(2),
        keysyms::KEY_quotedbl => Some(3),
        keysyms::KEY_numbersign => Some(3),
        keysyms::KEY_apostrophe => Some(4),
        keysyms::KEY_dollar => Some(4),
        _ => None,
    }
}

/// PATH with the folder advina-compositor runs from in front, so `advina
/// terminal` and the other parts are found even when the login manager left
/// ~/.local/bin out of the session's PATH.
pub fn path_with_advina() -> std::ffi::OsString {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into());
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf())) else { return path };
    let mut dirs: Vec<std::path::PathBuf> = std::env::split_paths(&path).collect();
    if dirs.contains(&dir) {
        return path;
    }
    dirs.insert(0, dir);
    std::env::join_paths(dirs).unwrap_or(path)
}

pub fn spawn(argv: &[String], wayland_display: &std::ffi::OsStr) {
    let Some((cmd, args)) = argv.split_first() else { return };
    let child = std::process::Command::new(cmd)
        .args(args)
        .env("PATH", path_with_advina())
        .env("WAYLAND_DISPLAY", wayland_display)
        .env("XDG_CURRENT_DESKTOP", "advina")
        .env("XDG_SESSION_TYPE", "wayland")
        .stdin(std::process::Stdio::null())
        .spawn();
    // Collect the exit status, so finished programs don't linger as zombies.
    if let Ok(mut child) = child {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

impl Wm {
    /// Ask a window to close, after a short fade-out when animations are on.
    pub fn close_window(&mut self, w: smithay::desktop::Window) {
        fn send(w: &smithay::desktop::Window) {
            if let Some(t) = w.toplevel() {
                t.send_close();
            } else if let Some(x) = w.x11_surface() {
                let _ = x.close();
            }
        }
        if !self.theme.animations {
            send(&w);
            return;
        }
        if !crate::deco::start_closing(&w) {
            return;
        }
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let delay = std::time::Duration::from_secs_f32(crate::deco::CLOSE_ANIM);
        let _ = self.loop_handle.insert_source(Timer::from_duration(delay), move |_, _, _| {
            send(&w);
            TimeoutAction::Drop
        });
    }

    pub fn run(&mut self, action: Action) {
        match action {
            Action::Spawn(argv) => spawn(&argv, &self.socket_name),
            Action::Close => {
                if let Some(w) = self.focused_window() {
                    self.close_window(w);
                }
            }
            Action::Workspace(n) => self.switch_workspace(n),
            Action::MoveToWorkspace(n) => self.move_focused_to(n),
            Action::ToggleMaximize => self.toggle_maximize(),
            Action::ToggleFullscreen => self.toggle_fullscreen(),
            Action::Minimize => self.minimize_focused(),
            Action::Quit => self.loop_signal.stop(),
            Action::Vt(_) => {} // handled by the hardware backend
            Action::Overview => self.toggle_overview(),
            Action::Switcher(back) => self.switcher_start(back),
            Action::SwitcherStep(by) => self.switcher_step(by),
            Action::SwitcherCommit => self.switcher_commit(),
            Action::SwitcherCancel => self.switcher_cancel(),
            Action::OverviewArrow(dx, dy) => self.overview_arrow(dx, dy),
            Action::OverviewEnter => self.overview_enter(),
            Action::Screenshot(kind) => self.screenshot(kind),
            Action::SelectWhole => self.select_whole(),
            Action::SelectCancel => self.select_cancel(),
            Action::Snap(side) => self.snap(side),
            Action::Maximize => {
                if self.focused_window().map(|w| !crate::render::is_maximized(&w)).unwrap_or(false) {
                    self.toggle_maximize();
                }
            }
            Action::RestoreOrMinimize => self.restore_or_minimize(),
            Action::ShowDesktop => self.toggle_show_desktop(),
            Action::WorkspaceBy(d) => {
                let n = self.workspace as i32 + d;
                if n >= 0 && (n as usize) < WORKSPACES {
                    self.switch_workspace(n as usize);
                }
            }
            Action::Center => self.center_focused(),
            Action::Nothing => {}
        }
        self.redraw();
    }

    pub fn focused_window(&self) -> Option<Window> {
        let kb = self.seat.get_keyboard()?;
        match kb.current_focus()? {
            crate::xwayland::KbFocus::X11(x) => self.window_for_x11(&x),
            // A menu has the keys while open: its window is the one behind.
            crate::xwayland::KbFocus::Wl(s) => self.window_for_surface(&s).or_else(|| {
                let popup = self.popups.find_popup(&s)?;
                let root = smithay::desktop::find_popup_root_surface(&popup).ok()?;
                self.window_for_surface(&root)
            }),
        }
    }

    /// Raise a window and give it the keyboard.
    pub fn focus_window(&mut self, window: Option<Window>) {
        if self.locked {
            // Windows may still open behind the lock, but never get the keyboard.
            if let Some(w) = window {
                self.space.raise_element(&w, true);
            }
            return;
        }
        let serial = SERIAL_COUNTER.next_serial();
        let Some(kb) = self.seat.get_keyboard() else { return };
        match window {
            Some(w) => {
                self.space.raise_element(&w, true);
                self.raise_x11(&w);
                kb.set_focus(self, crate::xwayland::KbFocus::of(&w), serial);
            }
            None => {
                self.space.elements().for_each(|w| {
                    w.set_activated(false);
                });
                kb.set_focus(self, None, serial);
            }
        }
        self.space.elements().for_each(|w| {
            if let Some(t) = w.toplevel() {
                t.send_pending_configure();
            }
        });
        self.redraw();
    }

    /// The window on top of the stack, if any.
    pub fn top_window(&self) -> Option<Window> {
        self.space.elements().filter(|w| !crate::deco::is_hiding(w)).last().cloned()
    }

    pub fn switch_workspace(&mut self, n: usize) {
        if n == self.workspace || n >= WORKSPACES {
            return;
        }
        // Put the current windows away, remembering their places.
        let current: Vec<(Window, Point<i32, Logical>)> = self
            .space
            .elements()
            .map(|w| (w.clone(), self.space.element_location(w).unwrap_or_default()))
            .collect();
        for (w, _) in &current {
            self.space.unmap_elem(w);
        }
        self.hidden[self.workspace].windows = current;
        // Bring the others back, in the same stacking order.
        for (w, loc) in std::mem::take(&mut self.hidden[n].windows) {
            self.space.map_element(w, loc, false);
        }
        self.workspace = n;
        let top = self.top_window();
        self.focus_window(top);
    }

    pub fn move_focused_to(&mut self, n: usize) {
        if n == self.workspace || n >= WORKSPACES {
            return;
        }
        let Some(w) = self.focused_window() else { return };
        let loc = self.space.element_location(&w).unwrap_or_default();
        self.space.unmap_elem(&w);
        self.hidden[n].windows.push((w, loc));
        let top = self.top_window();
        self.focus_window(top);
    }

    pub fn minimize_focused(&mut self) {
        let Some(w) = self.focused_window() else { return };
        self.minimize_window(w);
        let top = self.top_window();
        self.focus_window(top);
    }

    /// Put a window away, after a short fade-out when animations are on.
    pub fn minimize_window(&mut self, w: Window) {
        let ws = self.workspace;
        if !self.theme.animations || self.theme.minimize_animation == "none" {
            let loc = self.space.element_location(&w).unwrap_or_default();
            self.space.unmap_elem(&w);
            self.minimized.push((w, loc, ws));
            return;
        }
        if !crate::deco::start_minimizing(&w) {
            return;
        }
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let delay = std::time::Duration::from_secs_f32(self.theme.minimize_secs);
        let _ = self.loop_handle.insert_source(Timer::from_duration(delay), move |_, _, data| {
            let wm = &mut data.state;
            // Still on screen and not brought back meanwhile.
            if crate::deco::is_minimizing(&w) {
                if let Some(loc) = wm.space.element_location(&w) {
                    wm.space.unmap_elem(&w);
                    wm.minimized.push((w.clone(), loc, ws));
                }
                crate::deco::end_minimizing(&w);
            }
            TimeoutAction::Drop
        });
    }

    pub fn toggle_fullscreen(&mut self) {
        let Some(w) = self.focused_window() else { return };
        let Some(key) = w.wl_surface().map(|s| s.into_owned()) else { return };
        let Some(output) = self.output() else { return };
        let Some(geo) = self.space.output_geometry(&output) else { return };
        if crate::render::is_fullscreen(&w) {
            let restore = RESTORE.with(|r| r.borrow_mut().remove(&key));
            let loc = restore.map(|r| r.loc).unwrap_or(geo.loc + Point::<i32, Logical>::from((60, 80)));
            set_window_state(&w, WindowState::Fullscreen, false, restore.map(|r| r.size), loc);
            self.space.map_element(w.clone(), loc, true);
        } else {
            let loc = self.space.element_location(&w).unwrap_or_default();
            RESTORE.with(|r| {
                r.borrow_mut().entry(key).or_insert(Rectangle::new(loc, w.geometry().size));
            });
            set_window_state(&w, WindowState::Fullscreen, true, Some(geo.size), geo.loc);
            self.space.map_element(w.clone(), geo.loc, true);
        }
    }

    pub fn toggle_maximize(&mut self) {
        let Some(w) = self.focused_window() else { return };
        let Some(key) = w.wl_surface().map(|s| s.into_owned()) else { return };
        let area = self.usable_area();
        if crate::render::is_maximized(&w) {
            let restore = RESTORE.with(|r| r.borrow_mut().remove(&key));
            let loc = restore.map(|r| r.loc).unwrap_or(area.loc + Point::<i32, Logical>::from((40, 40)));
            set_window_state(&w, WindowState::Maximized, false, restore.map(|r| r.size), loc);
            self.space.map_element(w.clone(), loc, true);
        } else {
            let loc = self.space.element_location(&w).unwrap_or_default();
            let rect = Rectangle::new(loc, w.geometry().size);
            RESTORE.with(|r| r.borrow_mut().insert(key, rect));
            let title = if crate::deco::has_titlebar(&w) { crate::deco::TITLE_H } else { 0 };
            let loc = area.loc + Point::<i32, Logical>::from((0, title));
            set_window_state(&w, WindowState::Maximized, true, Some((area.size.w, area.size.h - title).into()), loc);
            self.space.map_element(w.clone(), loc, true);
        }
    }

    /// Fill the left or right half of the usable area.
    pub fn snap(&mut self, side: Side) {
        let Some(w) = self.focused_window() else { return };
        let Some(key) = w.wl_surface().map(|s| s.into_owned()) else { return };
        if crate::render::is_fullscreen(&w) {
            return;
        }
        let area = self.usable_area();
        let loc = self.space.element_location(&w).unwrap_or_default();
        if crate::render::is_maximized(&w) {
            set_window_state(&w, WindowState::Maximized, false, None, loc);
        } else {
            RESTORE.with(|r| {
                r.borrow_mut().entry(key).or_insert(Rectangle::new(loc, w.geometry().size));
            });
        }
        let title = if crate::deco::has_titlebar(&w) { crate::deco::TITLE_H } else { 0 };
        let half = area.size.w / 2;
        let x = match side {
            Side::Left => area.loc.x,
            Side::Right => area.loc.x + area.size.w - half,
        };
        let rect = Rectangle::new((x, area.loc.y + title).into(), (half, area.size.h - title).into());
        set_tiled(&w, Some(side), rect);
        self.space.map_element(w.clone(), rect.loc, true);
    }

    /// Super+Down: back to the size before maximize or snap, else minimize.
    pub fn restore_or_minimize(&mut self) {
        let Some(w) = self.focused_window() else { return };
        if crate::render::is_maximized(&w) {
            self.toggle_maximize();
            return;
        }
        let key = w.wl_surface().map(|s| s.into_owned());
        let restore = key.and_then(|k| RESTORE.with(|r| r.borrow_mut().remove(&k)));
        match restore {
            Some(rect) => {
                set_tiled(&w, None, rect);
                self.space.map_element(w.clone(), rect.loc, true);
            }
            None => self.minimize_focused(),
        }
    }

    /// Super+D: put every window away; again (or any window shown) brings them back.
    pub fn toggle_show_desktop(&mut self) {
        let visible: Vec<Window> = self.space.elements().cloned().collect();
        if visible.is_empty() {
            for w in std::mem::take(&mut self.show_desktop) {
                if let Some(i) = self.minimized.iter().position(|(m, _, ws)| *m == w && *ws == self.workspace) {
                    let (w, loc, _) = self.minimized.remove(i);
                    if self.theme.animations {
                        crate::deco::start_restoring(&w);
                    }
                    self.space.map_element(w, loc, true);
                }
            }
            let top = self.top_window();
            self.focus_window(top);
            return;
        }
        for w in &visible {
            self.minimize_window(w.clone());
        }
        self.show_desktop = visible;
        self.focus_window(None);
    }

    pub fn center_focused(&mut self) {
        let Some(w) = self.focused_window() else { return };
        if crate::render::is_maximized(&w) || crate::render::is_fullscreen(&w) {
            return;
        }
        let area = self.usable_area();
        let size = w.geometry().size;
        let title = if crate::deco::has_titlebar(&w) { crate::deco::TITLE_H } else { 0 };
        let x = area.loc.x + (area.size.w - size.w) / 2;
        let y = area.loc.y + title + (area.size.h - title - size.h) / 2;
        let loc = Point::from((x.max(area.loc.x), y.max(area.loc.y + title)));
        if let Some(x11) = w.x11_surface() {
            let _ = x11.configure(Rectangle::new(loc, size));
        }
        self.space.map_element(w.clone(), loc, true);
    }

    /// Where a new window goes: centred in the usable area, cascading a bit.
    pub fn place_new_window(&mut self, window: &Window) {
        let area = self.usable_area();
        let size = window.geometry().size;
        let (w, h) = if size.w > 0 { (size.w, size.h) } else { (area.size.w * 3 / 5, area.size.h * 3 / 5) };
        let offset = (self.space.elements().count() as i32 % 6) * 32;
        let title = crate::deco::TITLE_H;
        let x = area.loc.x + (area.size.w - w).max(0) / 2 + offset - 80;
        let y = area.loc.y + title + (area.size.h - title - h).max(0) / 2 + offset - 80;
        let loc = (x.max(area.loc.x), y.max(area.loc.y + title));
        if let Some(t) = window.toplevel() {
            t.with_pending_state(|s| s.bounds = Some(area.size));
        }
        self.space.map_element(window.clone(), loc, true);
    }

    /// Workspace list for the bar: (number starting at 1, is current, has windows).
    pub fn workspace_summary(&self) -> Vec<(usize, bool, bool)> {
        (0..WORKSPACES)
            .map(|i| {
                let busy = if i == self.workspace { self.space.elements().count() > 0 } else { !self.hidden[i].windows.is_empty() };
                (i + 1, i == self.workspace, busy)
            })
            .collect()
    }
}

thread_local! {
    /// Size and place of windows before they were maximized.
    static RESTORE: std::cell::RefCell<std::collections::HashMap<smithay::reexports::wayland_server::protocol::wl_surface::WlSurface, Rectangle<i32, Logical>>> = Default::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(logo: bool, shift: bool) -> ModifiersState {
        ModifiersState { logo, shift, ..Default::default() }
    }

    #[test]
    fn workspace_keys_qwerty_and_azerty() {
        assert_eq!(shortcut(&mods(true, false), Keysym::from(keysyms::KEY_2)), Some(Action::Workspace(1)));
        assert_eq!(shortcut(&mods(true, false), Keysym::from(keysyms::KEY_eacute)), Some(Action::Workspace(1)));
        assert_eq!(shortcut(&mods(true, true), Keysym::from(keysyms::KEY_4)), Some(Action::MoveToWorkspace(3)));
    }

    #[test]
    fn plain_keys_go_to_apps() {
        assert_eq!(shortcut(&mods(false, false), Keysym::from(keysyms::KEY_q)), None);
        assert_eq!(shortcut(&mods(true, false), Keysym::from(keysyms::KEY_q)), Some(Action::Close));
    }
}

/// Give a window a size and place, telling Wayland apps which side it is
/// tiled against (so they square those corners), or none to restore.
fn set_tiled(w: &Window, side: Option<Side>, rect: Rectangle<i32, Logical>) {
    if let Some(t) = w.toplevel() {
        use xdg_toplevel::State;
        t.with_pending_state(|s| {
            for st in [State::TiledLeft, State::TiledRight, State::TiledTop, State::TiledBottom] {
                s.states.unset(st);
            }
            match side {
                Some(Side::Left) => {
                    s.states.set(State::TiledLeft);
                    s.states.set(State::TiledTop);
                    s.states.set(State::TiledBottom);
                }
                Some(Side::Right) => {
                    s.states.set(State::TiledRight);
                    s.states.set(State::TiledTop);
                    s.states.set(State::TiledBottom);
                }
                None => {}
            }
            s.size = Some(rect.size);
        });
        t.send_pending_configure();
    } else if let Some(x) = w.x11_surface() {
        let _ = x.configure(rect);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum WindowState {
    Maximized,
    Fullscreen,
}

/// Turn maximized or fullscreen on or off, for Wayland and X11 apps alike.
fn set_window_state(w: &Window, which: WindowState, on: bool, size: Option<Size<i32, Logical>>, loc: Point<i32, Logical>) {
    if let Some(t) = w.toplevel() {
        let flag = match which {
            WindowState::Maximized => xdg_toplevel::State::Maximized,
            WindowState::Fullscreen => xdg_toplevel::State::Fullscreen,
        };
        t.with_pending_state(|s| {
            if on {
                if which == WindowState::Fullscreen {
                    s.states.unset(xdg_toplevel::State::Maximized);
                }
                s.states.set(flag);
            } else {
                s.states.unset(flag);
            }
            s.size = size;
        });
        t.send_pending_configure();
    } else if let Some(x) = w.x11_surface() {
        let _ = match which {
            WindowState::Maximized => x.set_maximized(on),
            WindowState::Fullscreen => {
                if on {
                    let _ = x.set_maximized(false);
                }
                x.set_fullscreen(on)
            }
        };
        let size = size.unwrap_or_else(|| x.geometry().size);
        let _ = x.configure(Rectangle::new(loc, size));
    }
}
