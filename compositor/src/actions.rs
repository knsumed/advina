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
    CycleWindows,
    ToggleMaximize,
    ToggleFullscreen,
    Minimize,
    Quit,
    /// Switch to virtual terminal N (Ctrl+Alt+F1..F12), real hardware only.
    Vt(i32),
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
    if mods.alt && !mods.logo && raw == keysyms::KEY_Tab {
        return Some(Action::CycleWindows);
    }
    if mods.ctrl && mods.shift && !mods.logo && (raw == keysyms::KEY_S || raw == keysyms::KEY_s) {
        return Some(sh("advina screenshot"));
    }
    if raw == keysyms::KEY_Print {
        return Some(sh("advina screenshot"));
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
        _ => {}
    }
    if !mods.logo {
        return None;
    }
    // Super + digit (using the key position, so it works on AZERTY too).
    if let Some(n) = digit(raw) {
        if n >= 1 && n <= WORKSPACES {
            return Some(if mods.shift { Action::MoveToWorkspace(n - 1) } else { Action::Workspace(n - 1) });
        }
    }
    let action = match raw {
        keysyms::KEY_space => sh("advina search"),
        keysyms::KEY_q | keysyms::KEY_Q => Action::Close,
        keysyms::KEY_h | keysyms::KEY_H => sh("advina settings"),
        keysyms::KEY_w | keysyms::KEY_W => sh("advina wallpapers"),
        keysyms::KEY_Return => sh("${TERMINAL:-foot}"),
        keysyms::KEY_e | keysyms::KEY_E if mods.shift => Action::Quit,
        keysyms::KEY_f | keysyms::KEY_F if mods.shift => Action::ToggleFullscreen,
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

pub fn spawn(argv: &[String], wayland_display: &std::ffi::OsStr) {
    let Some((cmd, args)) = argv.split_first() else { return };
    let child = std::process::Command::new(cmd)
        .args(args)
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
    pub fn run(&mut self, action: Action) {
        match action {
            Action::Spawn(argv) => spawn(&argv, &self.socket_name),
            Action::Close => {
                if let Some(w) = self.focused_window() {
                    if let Some(t) = w.toplevel() {
                        t.send_close();
                    } else if let Some(x) = w.x11_surface() {
                        let _ = x.close();
                    }
                }
            }
            Action::Workspace(n) => self.switch_workspace(n),
            Action::MoveToWorkspace(n) => self.move_focused_to(n),
            Action::CycleWindows => self.cycle_windows(),
            Action::ToggleMaximize => self.toggle_maximize(),
            Action::ToggleFullscreen => self.toggle_fullscreen(),
            Action::Minimize => self.minimize_focused(),
            Action::Quit => self.loop_signal.stop(),
            Action::Vt(_) => {} // handled by the hardware backend
        }
        self.redraw();
    }

    pub fn focused_window(&self) -> Option<Window> {
        let kb = self.seat.get_keyboard()?;
        match kb.current_focus()? {
            crate::xwayland::KbFocus::X11(x) => self.window_for_x11(&x),
            crate::xwayland::KbFocus::Wl(s) => self.window_for_surface(&s),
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
        self.space.elements().last().cloned()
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

    /// Alt+Tab: bring back a minimized window first, otherwise bring the
    /// bottom-most window to the front (cycles through all).
    pub fn cycle_windows(&mut self) {
        if let Some(i) = self.minimized.iter().rposition(|(_, _, ws)| *ws == self.workspace) {
            let (w, loc, _) = self.minimized.remove(i);
            self.space.map_element(w.clone(), loc, true);
            self.focus_window(Some(w));
            return;
        }
        let first = self.space.elements().next().cloned();
        if self.space.elements().count() > 1 {
            self.focus_window(first);
        }
    }

    pub fn minimize_focused(&mut self) {
        let Some(w) = self.focused_window() else { return };
        let loc = self.space.element_location(&w).unwrap_or_default();
        self.space.unmap_elem(&w);
        self.minimized.push((w, loc, self.workspace));
        let top = self.top_window();
        self.focus_window(top);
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
