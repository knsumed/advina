//! Colours shared with the shell, read from ~/.config/advina/config.toml.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
struct Config {
    accent: String,
    background: String,
    font: String,
    wallpaper: String,
    animations: bool,
    keyboard_layout: String,
    natural_scroll: bool,
    tap_to_click: bool,
    pointer_speed: f64,
    scale: f64,
    super_action: String,
    sleep_after: u32,
    lock_after: u32,
    night_light: bool,
    icon_theme: String,
    cursor_theme: String,
    cursor_size: u32,
    terminal: String,
    game_mode: bool,
    game_auto: bool,
    game_quiet: bool,
    game_no_animations: bool,
    game_performance: bool,
    minimize_animation: String,
    minimize_speed: u8,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            accent: "peach".into(),
            background: "brown".into(),
            font: "Outfit".into(),
            wallpaper: advina_wallpaper::DEFAULT.into(),
            animations: true,
            keyboard_layout: String::new(),
            natural_scroll: true,
            tap_to_click: true,
            pointer_speed: 0.0,
            scale: 0.0,
            super_action: "search".into(),
            sleep_after: 0,
            lock_after: 5,
            night_light: false,
            icon_theme: "Mignon-pastel".into(),
            cursor_theme: String::new(),
            cursor_size: 24,
            terminal: String::new(),
            game_mode: false,
            game_auto: true,
            game_quiet: true,
            game_no_animations: true,
            game_performance: true,
            minimize_animation: "lamp".into(),
            minimize_speed: 5,
        }
    }
}

/// RGBA, 0–255.
pub type Rgba = [u8; 4];

#[derive(Debug, Clone)]
pub struct Theme {
    /// Desktop background.
    pub s0: Rgba,
    /// Title bars, cards.
    pub s1: Rgba,
    /// Buttons at rest.
    pub s2: Rgba,
    pub accent: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub font: String,
    /// Built-in wallpaper id or picture path.
    pub wallpaper: String,
    /// Bumped on every reload, so cached decorations get redrawn.
    pub generation: u64,
    /// Fades when windows open and wallpapers change.
    pub animations: bool,
    /// Warm tint over every screen.
    pub night: bool,
    /// xkb layout, e.g. "fr" or "us" (empty: the system default).
    pub keyboard_layout: String,
    pub natural_scroll: bool,
    pub tap_to_click: bool,
    /// -1.0 (slow) to 1.0 (fast).
    pub pointer_speed: f64,
    /// Screen scale; 0 means automatic.
    pub scale: f64,
    /// What tapping Super alone does: "search" or "none".
    pub super_action: String,
    /// Minutes without input before the computer sleeps (0: never).
    pub sleep_after: u32,
    /// Minutes without input before the screen locks (0: never).
    pub lock_after: u32,
    /// The animations setting itself (`animations` is turned off while a
    /// game runs, if the user asked for that).
    pub animations_setting: bool,
    pub icon_theme: String,
    pub cursor_theme: String,
    pub cursor_size: u32,
    /// The terminal chosen in Settings (empty: advina's own).
    pub terminal: String,
    /// Game mode turned on by hand; on by itself for fullscreen windows.
    pub game_mode: bool,
    pub game_auto: bool,
    pub game_quiet: bool,
    pub game_no_animations: bool,
    pub game_performance: bool,
    /// How a window goes away when minimized: "lamp" (Magic Lamp), "fade" or "none".
    pub minimize_animation: String,
    /// Length of that animation in seconds (from the speed setting, 1–10).
    pub minimize_secs: f32,
}

/// Seconds for a minimize speed of 1 (slow) to 10 (fast).
pub fn minimize_secs(speed: u8) -> f32 {
    1.2 * 0.8f32.powi(speed.clamp(1, 10) as i32 - 1)
}

fn hex(s: &str) -> Rgba {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]
}

fn accent_hex(name: &str) -> String {
    if let Some(c) = custom_hex(name) {
        return c;
    }
    let named = match name {
        "sky" => "#9CC3E6",
        "mint" => "#A6D9B5",
        "lilac" => "#C7B2EE",
        "rose" => "#F0A9B9",
        "butter" => "#EBD48A",
        _ => "#E9B896",
    };
    named.to_string()
}

/// A colour of the user's own, written "#RRGGBB" in the config.
fn custom_hex(name: &str) -> Option<String> {
    let h = name.strip_prefix('#')?;
    (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("#{}", h.to_ascii_uppercase()))
}

/// The four surface shades of a background of the user's own, from the
/// shade shown on its swatch (kept dark so light text stays readable).
fn custom_surfaces(base: &str) -> [String; 4] {
    let v = u32::from_str_radix(&base[1..], 16).unwrap_or(0);
    let mut rgb = [(v >> 16) as f32, ((v >> 8) & 0xFF) as f32, (v & 0xFF) as f32];
    let max = rgb.iter().cloned().fold(0.0, f32::max);
    if max > 72.0 {
        rgb.iter_mut().for_each(|c| *c *= 72.0 / max);
    }
    [0.49, 0.75, 1.0, 1.48].map(|k| {
        let c = rgb.map(|c| (c * k).round().clamp(0.0, 255.0) as u8);
        format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
    })
}

fn surfaces(name: &str) -> [String; 4] {
    if let Some(c) = custom_hex(name) {
        return custom_surfaces(&c);
    }
    let named: [&str; 4] = match name {
        "slate" => ["#141A22", "#1F2833", "#2C3846", "#4A5A6E"],
        "forest" => ["#141C17", "#1F2B23", "#2C3B31", "#4A5E50"],
        "plum" => ["#1C1621", "#2A2131", "#392E43", "#594A66"],
        "wine" => ["#211517", "#312022", "#432C2F", "#64474B"],
        "graphite" => ["#161616", "#242424", "#333333", "#525252"],
        _ => ["#1E1916", "#2E2622", "#3D332E", "#5A4D46"],
    };
    named.map(String::from)
}

/// ~/.config/advina/config.toml
pub fn config_path() -> std::path::PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .unwrap_or_default()
        .join("advina/config.toml")
}

impl Theme {
    pub fn load() -> Theme {
        let path = config_path();
        let cfg: Config = std::fs::read_to_string(path).ok().and_then(|s| toml::from_str(&s).ok()).unwrap_or_default();
        let s = surfaces(&cfg.background);
        Theme {
            s0: hex(&s[0]),
            s1: hex(&s[1]),
            s2: hex(&s[2]),
            accent: hex(&accent_hex(&cfg.accent)),
            text: hex("#F3EAE4"),
            muted: hex("#B3A398"),
            font: cfg.font,
            wallpaper: cfg.wallpaper,
            generation: 0,
            animations: cfg.animations,
            keyboard_layout: cfg.keyboard_layout,
            natural_scroll: cfg.natural_scroll,
            tap_to_click: cfg.tap_to_click,
            pointer_speed: cfg.pointer_speed.clamp(-1.0, 1.0),
            scale: if (0.5..=4.0).contains(&cfg.scale) { cfg.scale } else { 0.0 },
            super_action: cfg.super_action,
            sleep_after: cfg.sleep_after,
            lock_after: cfg.lock_after,
            night: cfg.night_light,
            animations_setting: cfg.animations,
            icon_theme: cfg.icon_theme,
            cursor_theme: cfg.cursor_theme,
            cursor_size: if (8..=256).contains(&cfg.cursor_size) { cfg.cursor_size } else { 24 },
            terminal: cfg.terminal.trim().to_string(),
            game_mode: cfg.game_mode,
            game_auto: cfg.game_auto,
            game_quiet: cfg.game_quiet,
            game_no_animations: cfg.game_no_animations,
            game_performance: cfg.game_performance,
            minimize_animation: match cfg.minimize_animation.as_str() {
                "fade" | "none" => cfg.minimize_animation,
                _ => "lamp".into(),
            },
            minimize_secs: minimize_secs(cfg.minimize_speed),
        }
    }

    /// Tell what we start which terminal to open (Super+Return, apps that
    /// run in a terminal): the one chosen in Settings, else advina's own.
    /// One set in ~/.config/advina/environment is left alone unless a
    /// terminal is chosen in Settings.
    pub fn export_terminal(&self) {
        use std::sync::atomic::{AtomicBool, Ordering};
        static OURS: AtomicBool = AtomicBool::new(false);
        if !self.terminal.is_empty() {
            std::env::set_var("ADVINA_TERMINAL", &self.terminal);
            OURS.store(true, Ordering::Relaxed);
        } else if OURS.swap(false, Ordering::Relaxed) {
            std::env::remove_var("ADVINA_TERMINAL");
        }
    }

    /// Clear colour for the renderer.
    pub fn background_f32(&self) -> [f32; 4] {
        [self.s0[0] as f32 / 255.0, self.s0[1] as f32 / 255.0, self.s0[2] as f32 / 255.0, 1.0]
    }
}
