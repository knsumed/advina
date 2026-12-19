//! Colours and user settings, shared by every part of the shell.
//!
//! The palette matches the mockup: an accent colour (peach by default) and a
//! background family (brown by default). Both are read from
//! `~/.config/advina/config.toml`.

use iced::Color;
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    /// peach, sky, mint, lilac, rose or butter
    pub accent: String,
    /// brown, slate, forest, plum, wine or graphite
    pub background: String,
    /// Font family name, e.g. "Outfit"
    pub font: String,
    pub clock_24h: bool,
    /// Built-in wallpaper id or picture path.
    pub wallpaper: String,
    pub favorite_wallpapers: Vec<String>,
    /// Bar opacity in percent (0 = fully transparent, 100 = solid).
    pub panel_opacity: u8,
    /// "top", "bottom", "left" or "right"
    pub bar_position: String,
    /// Bar items at the start (left, or top for a side bar), in order.
    pub bar_start: Vec<String>,
    /// Bar items at the end (right, or bottom for a side bar), in order.
    pub bar_end: Vec<String>,
    /// "s", "m" or "l"
    pub bar_size: String,
    pub battery_percentage: bool,
    /// Fades when windows open and wallpapers change.
    pub animations: bool,
    /// xkb layout such as "fr" (empty: the system default).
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
    /// Notifications are kept in the list but not shown as popups.
    pub do_not_disturb: bool,
    /// Widget cards, in percent (0 = see-through, 100 = solid).
    pub widget_opacity: u8,
    /// Warmer colours on every screen (drawn by the compositor).
    pub night_light: bool,
    /// System usage, music, weather and lyrics on the desktop.
    pub widgets: bool,
    /// Town for the weather widget; empty: found from the internet connection.
    pub weather_place: String,
    /// Show pop-ups from apps.
    pub notifications: bool,
    /// Show new notifications on the lock screen.
    pub lock_notifications: bool,
    /// Minutes without input before the screen locks (0: never).
    pub lock_after: u32,
    /// The weather may find the town from the internet connection.
    pub location: bool,
    /// Apps may use the camera and microphone.
    pub camera_mic: bool,
    /// Colours of the user's own ("#RRGGBB"), shown after the built-in ones.
    pub custom_accents: Vec<String>,
    pub custom_backgrounds: Vec<String>,
    /// Where each desktop widget sits: "" (its usual place), "off", or
    /// "x,y" (0-1, across the room the screen leaves it).
    pub widget_usage: String,
    pub widget_music: String,
    pub widget_weather: String,
    pub widget_lyrics: String,
    pub widget_notes: String,
    /// Icon theme for app logos (folder name in an icons directory).
    pub icon_theme: String,
    /// Cursor theme ("" = the system's) and size.
    pub cursor_theme: String,
    pub cursor_size: u32,
    /// The dock: on/off, edge (bottom, left, right), and when it shows:
    /// "always", "intellihide" (hides when a window touches it) or "autohide".
    pub dock: bool,
    pub dock_position: String,
    pub dock_mode: String,
    /// Pinned apps, by .desktop file name without `.desktop`.
    pub dock_pinned: Vec<String>,
    /// Game mode: turned on by hand, on by itself for fullscreen windows,
    /// and what it does.
    pub game_mode: bool,
    pub game_auto: bool,
    pub game_quiet: bool,
    pub game_no_animations: bool,
    pub game_pause_widgets: bool,
    pub game_performance: bool,
    /// How a minimized window goes away: "lamp" (Magic Lamp), "fade" or "none".
    pub minimize_animation: String,
    /// Speed of that animation, 1 (slow) to 10 (fast).
    pub minimize_speed: u8,
    /// Terminal for apps that need one ("" = Advine).
    pub terminal: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            accent: "peach".into(),
            background: "brown".into(),
            font: "Outfit".into(),
            clock_24h: true,
            wallpaper: advina_wallpaper::DEFAULT.into(),
            favorite_wallpapers: Vec::new(),
            panel_opacity: 72,
            bar_position: "top".into(),
            bar_size: "m".into(),
            bar_start: BAR_START.iter().map(|s| s.to_string()).collect(),
            bar_end: BAR_END.iter().map(|s| s.to_string()).collect(),
            battery_percentage: true,
            animations: true,
            keyboard_layout: String::new(),
            natural_scroll: true,
            tap_to_click: true,
            pointer_speed: 0.0,
            scale: 0.0,
            super_action: "search".into(),
            sleep_after: 0,
            do_not_disturb: false,
            widget_opacity: 94,
            night_light: false,
            widgets: true,
            weather_place: String::new(),
            notifications: true,
            lock_notifications: true,
            lock_after: 5,
            location: true,
            camera_mic: true,
            custom_accents: Vec::new(),
            custom_backgrounds: Vec::new(),
            widget_usage: String::new(),
            widget_music: String::new(),
            widget_weather: String::new(),
            widget_lyrics: String::new(),
            widget_notes: String::new(),
            icon_theme: crate::icons::DEFAULT_THEME.into(),
            cursor_theme: String::new(),
            cursor_size: 24,
            dock: false,
            dock_position: "bottom".into(),
            dock_mode: "intellihide".into(),
            dock_pinned: Vec::new(),
            game_mode: false,
            game_auto: true,
            game_quiet: true,
            game_no_animations: true,
            game_pause_widgets: true,
            game_performance: true,
            minimize_animation: "fade".into(),
            minimize_speed: 5,
            terminal: String::new(),
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("advina").join("config.toml")
    }

    /// Create the settings file from the defaults if needed, then open it.
    pub fn open_in_editor() {
        let path = Self::path();
        if !path.exists() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&path, include_str!("../assets/config.toml"));
        }
        crate::sys::spawn("xdg-open", &[&path.to_string_lossy()]);
    }

    /// Change one setting in the file, keeping the user's comments and
    /// layout, then tell the compositor to apply it.
    pub fn set(key: &str, value: impl Into<toml_edit::Value>) {
        let path = Self::path();
        let text = std::fs::read_to_string(&path).unwrap_or_else(|_| include_str!("../assets/config.toml").to_string());
        let mut doc: toml_edit::DocumentMut = text.parse().unwrap_or_default();
        doc[key] = toml_edit::value(value);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Write then rename, so nobody reads a half-written file.
        let tmp = path.with_extension("toml.tmp");
        if std::fs::write(&tmp, doc.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
        crate::sys::wm("reload");
    }

    /// Bar height in pixels for `bar_size`.
    pub fn bar_height(&self) -> u32 {
        match self.bar_size.as_str() {
            "s" => 36,
            "l" => 48,
            _ => 40,
        }
    }

    pub fn bar_at_bottom(&self) -> bool {
        self.bar_position == "bottom"
    }

    /// A bar on the left or right edge.
    pub fn bar_vertical(&self) -> bool {
        matches!(self.bar_position.as_str(), "left" | "right")
    }

    /// Thickness of the bar: its height, or its width when on a side.
    pub fn bar_thickness(&self) -> u32 {
        if self.bar_vertical() {
            self.bar_height() + 4
        } else {
            self.bar_height()
        }
    }

    /// The bar items on each side, cleaned up: known items only, each once;
    /// an item missing from both lists goes back to its default side.
    pub fn bar_layout(&self) -> (Vec<&'static str>, Vec<&'static str>) {
        let known = |id: &str| BAR_ITEMS.iter().copied().find(|k| *k == id);
        let mut seen = Vec::new();
        let mut take = |list: &[String]| -> Vec<&'static str> {
            list.iter()
                .filter_map(|id| known(id))
                .filter(|id| {
                    let new = !seen.contains(id);
                    seen.push(*id);
                    new
                })
                .collect()
        };
        let mut start = take(&self.bar_start);
        let mut end = take(&self.bar_end);
        for id in BAR_ITEMS {
            if !seen.contains(&id) {
                if BAR_START.contains(&id) {
                    start.push(id);
                } else {
                    end.push(id);
                }
            }
        }
        (start, end)
    }

    /// When the settings file was last changed.
    pub fn modified() -> Option<std::time::SystemTime> {
        std::fs::metadata(Self::path()).and_then(|m| m.modified()).ok()
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }
}

/// Everything the bar can show.
pub const BAR_ITEMS: [&str; 6] = ["apps", "workspaces", "music", "updates", "status", "power"];
pub const BAR_START: [&str; 2] = ["apps", "workspaces"];
pub const BAR_END: [&str; 4] = ["music", "updates", "status", "power"];

/// Name of a bar item, for Settings.
pub fn bar_item_label(id: &str) -> &'static str {
    match id {
        "apps" => "Applications",
        "workspaces" => "Workspaces",
        "music" => "Music",
        "status" => "Status and clock",
        "updates" => "Updates",
        _ => "Power",
    }
}

/// Every colour the shell draws with.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// Darkest surface (behind segmented controls).
    pub s0: Color,
    /// Card surface.
    pub s1: Color,
    /// Raised / selected surface.
    pub s2: Color,
    /// Borders, idle switches.
    pub s3: Color,
    /// Panel background (used with alpha).
    pub panel: Color,
    pub accent: Color,
    pub text: Color,
    pub muted: Color,
}

pub fn hex(s: &str) -> Color {
    let s = s.trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).unwrap_or(0);
    Color::from_rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub fn accent_hex(name: &str) -> String {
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

/// A colour from hue (0-360), saturation and lightness (0-100), as "#RRGGBB".
pub fn hsl_hex(h: f32, s: f32, l: f32) -> String {
    let (s, l) = (s / 100.0, l / 100.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{:02X}{:02X}{:02X}", to(r), to(g), to(b))
}

/// Hue, saturation and lightness of "#RRGGBB" (None if it is not one).
pub fn hex_hsl(text: &str) -> Option<(f32, f32, f32)> {
    let h = custom_hex(text.trim())?;
    let v = u32::from_str_radix(&h[1..], 16).ok()?;
    let [r, g, b] = [(v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF].map(|c| c as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return Some((0.0, 0.0, l * 100.0));
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    Some((h, s * 100.0, l * 100.0))
}

/// A colour of the user's own, written "#RRGGBB" in the config.
pub fn custom_hex(name: &str) -> Option<String> {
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

pub fn surfaces(name: &str) -> [String; 4] {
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

impl Palette {
    pub fn from_config(c: &Config) -> Self {
        let s = surfaces(&c.background);
        Palette {
            s0: hex(&s[0]),
            s1: hex(&s[1]),
            s2: hex(&s[2]),
            s3: hex(&s[3]),
            panel: hex(&s[0]),
            accent: hex(&accent_hex(&c.accent)),
            text: hex("#F3EAE4"),
            muted: hex("#B3A398"),
        }
    }

    pub fn panel_alpha(&self, a: f32) -> Color {
        Color { a, ..self.panel }
    }

    pub fn hex_of(c: Color) -> String {
        let [r, g, b, _] = c.into_rgba8();
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_colours() {
        assert_eq!(accent_hex("#a1b2c3"), "#A1B2C3");
        assert_eq!(accent_hex("#zz"), "#E9B896");
        assert_eq!(hsl_hex(0.0, 100.0, 50.0), "#FF0000");
        let (h, s, l) = hex_hsl("#E9B896").unwrap();
        assert_eq!(hsl_hex(h, s, l), "#E9B896");
        // A light background is darkened so text stays readable.
        let sf = surfaces("#FFFFFF");
        assert_eq!(sf[2], "#484848");
        assert_eq!(surfaces("brown")[2], "#3D332E");
    }

    #[test]
    fn unknown_names_fall_back_to_defaults() {
        assert_eq!(accent_hex("nope"), "#E9B896");
        assert_eq!(surfaces("nope")[0], "#1E1916");
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(Palette::hex_of(hex("#E9B896")), "#E9B896");
    }

    #[test]
    fn bar_layout_keeps_every_item_once() {
        let c: Config = toml::from_str("bar_start = [\"power\", \"apps\", \"apps\", \"nope\"]\nbar_end = [\"status\"]").unwrap();
        let (start, end) = c.bar_layout();
        assert_eq!(start, vec!["power", "apps", "workspaces"]);
        assert_eq!(end, vec!["status", "music", "updates"]);
    }

    #[test]
    fn config_parses_partial_files() {
        let c: Config = toml::from_str("accent = \"mint\"").unwrap();
        assert_eq!(c.accent, "mint");
        assert_eq!(c.background, "brown");
        assert!(c.clock_24h);
    }
}
