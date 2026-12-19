//! What the dock and game mode need from the compositor: the list of
//! windows (with a stable id each), bringing one forward, whether a window
//! covers the dock, and game mode itself.

use serde::Serialize;
use smithay::{
    desktop::Window,
    utils::{IsAlive, Logical, Rectangle},
};

use crate::{render::is_fullscreen, state::Wm};

/// A number that names a window for as long as it lives.
struct WinId(u64);

pub fn win_id(w: &Window) -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    w.user_data().get_or_insert(|| WinId(NEXT.fetch_add(1, Ordering::Relaxed))).0
}

#[derive(Serialize)]
pub struct WinInfo {
    pub id: u64,
    pub app_id: String,
    pub title: String,
    pub focused: bool,
    pub minimized: bool,
    /// 1-based.
    pub workspace: usize,
}

#[derive(Serialize)]
pub struct DockState {
    /// A window on screen touches the dock's place.
    pub covered: bool,
    /// Game mode is on.
    pub game: bool,
    pub windows: Vec<WinInfo>,
}

impl Wm {
    /// Every window of every workspace, the current workspace's first.
    pub fn all_windows(&self) -> Vec<(Window, usize, bool)> {
        let mut v: Vec<(Window, usize, bool)> = self.space.elements().filter(|w| !crate::deco::is_closing(w)).map(|w| (w.clone(), self.workspace, false)).collect();
        for (w, _, ws) in &self.minimized {
            v.push((w.clone(), *ws, true));
        }
        for (i, h) in self.hidden.iter().enumerate() {
            if i != self.workspace {
                v.extend(h.windows.iter().map(|(w, _)| (w.clone(), i, false)));
            }
        }
        v.retain(|(w, _, _)| w.alive());
        v
    }

    pub fn windows_info(&self) -> Vec<WinInfo> {
        let focused = self.focused_window();
        self.all_windows()
            .into_iter()
            .map(|(w, ws, minimized)| WinInfo {
                id: win_id(&w),
                app_id: crate::appicon::app_id(&w),
                title: crate::deco::title_of(&w),
                focused: focused.as_ref() == Some(&w),
                minimized: minimized || crate::deco::is_minimizing(&w),
                workspace: ws + 1,
            })
            .collect()
    }

    fn window_by_id(&self, id: u64) -> Option<(Window, usize, bool)> {
        self.all_windows().into_iter().find(|(w, _, _)| win_id(w) == id)
    }

    /// Dock click: bring the window forward, or put it away when it is
    /// already the one in front.
    pub fn activate_id(&mut self, id: u64, toggle: bool) -> bool {
        let Some((w, ws, minimized)) = self.window_by_id(id) else { return false };
        if toggle && !minimized && ws == self.workspace && self.focused_window().as_ref() == Some(&w) && !crate::deco::is_hiding(&w) {
            self.minimize_window(w);
            let top = self.top_window();
            self.focus_window(top);
            return true;
        }
        if ws != self.workspace && !minimized {
            self.switch_workspace(ws);
        } else if minimized && ws != self.workspace {
            self.switch_workspace(ws);
        }
        self.activate(w);
        true
    }

    pub fn close_id(&mut self, id: u64) -> bool {
        let Some((w, _, _)) = self.window_by_id(id) else { return false };
        self.close_window(w);
        true
    }

    /// Where a dock of this size sits on the main screen.
    fn dock_rect(&self, edge: &str, thickness: i32, length: i32) -> Option<Rectangle<i32, Logical>> {
        let geo = self.space.output_geometry(&self.output()?)?;
        let (x, y, w, h) = match edge {
            "left" => (geo.loc.x, geo.loc.y + (geo.size.h - length) / 2, thickness, length),
            "right" => (geo.loc.x + geo.size.w - thickness, geo.loc.y + (geo.size.h - length) / 2, thickness, length),
            _ => (geo.loc.x + (geo.size.w - length) / 2, geo.loc.y + geo.size.h - thickness, length, thickness),
        };
        Some(Rectangle::new((x, y).into(), (w, h).into()))
    }

    pub fn dock_state(&self, edge: &str, thickness: i32, length: i32) -> DockState {
        let covered = self.dock_rect(edge, thickness, length).is_some_and(|dock| {
            self.space.elements().filter(|w| !crate::deco::is_hiding(w)).any(|w| {
                let Some(loc) = self.space.element_location(w) else { return false };
                let title = if crate::deco::has_titlebar(w) { crate::deco::TITLE_H } else { 0 };
                let size = w.geometry().size;
                let r = Rectangle::new((loc.x, loc.y - title).into(), (size.w, size.h + title).into());
                r.overlaps(dock) || is_fullscreen(w)
            })
        });
        DockState { covered, game: self.game, windows: self.windows_info() }
    }

    /// Game mode: on by hand, or by itself while the window in front is
    /// fullscreen. Checked twice a second.
    pub fn update_game_mode(&mut self) {
        let fullscreen = self.focused_window().is_some_and(|w| is_fullscreen(&w));
        let want = self.theme.game_mode || (self.theme.game_auto && fullscreen);
        self.theme.animations = self.theme.animations_setting && !(want && self.theme.game_no_animations);
        if want == self.game {
            return;
        }
        self.game = want;
        let flag = game_flag();
        if want {
            let _ = std::fs::write(&flag, if self.theme.game_quiet { "quiet\n" } else { "\n" });
        } else {
            let _ = std::fs::remove_file(&flag);
        }
        if self.theme.game_performance || !want {
            power_profile(want);
        }
        tracing::info!("game mode {}", if want { "on" } else { "off" });
    }
}

/// `$XDG_RUNTIME_DIR/advina-game`: there while game mode is on (the
/// notifications and widgets look at it).
pub fn game_flag() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("advina-game")
}

/// The power profile before game mode switched to performance.
static BEFORE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Performance while playing, the earlier profile after (needs
/// power-profiles-daemon; nothing happens without it). On a thread: the
/// compositor must not wait for it.
fn power_profile(game: bool) {
    std::thread::spawn(move || {
        let run = |args: &[&str]| std::process::Command::new("powerprofilesctl").args(args).stderr(std::process::Stdio::null()).output().ok().filter(|o| o.status.success());
        if game {
            let Some(now) = run(&["get"]).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()) else { return };
            if now != "performance" {
                *BEFORE.lock().unwrap() = Some(now);
                let _ = run(&["set", "performance"]);
            }
        } else if let Some(before) = BEFORE.lock().unwrap().take() {
            let _ = run(&["set", &before]);
        }
    });
}
