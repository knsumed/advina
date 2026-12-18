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
    /// "top" or "bottom"
    pub bar_position: String,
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
            battery_percentage: true,
            animations: true,
            keyboard_layout: String::new(),
            natural_scroll: true,
            tap_to_click: true,
            pointer_speed: 0.0,
            scale: 0.0,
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

pub fn accent_hex(name: &str) -> &'static str {
    match name {
        "sky" => "#9CC3E6",
        "mint" => "#A6D9B5",
        "lilac" => "#C7B2EE",
        "rose" => "#F0A9B9",
        "butter" => "#EBD48A",
        _ => "#E9B896",
    }
}

pub fn surfaces(name: &str) -> [&'static str; 4] {
    match name {
        "slate" => ["#141A22", "#1F2833", "#2C3846", "#4A5A6E"],
        "forest" => ["#141C17", "#1F2B23", "#2C3B31", "#4A5E50"],
        "plum" => ["#1C1621", "#2A2131", "#392E43", "#594A66"],
        "wine" => ["#211517", "#312022", "#432C2F", "#64474B"],
        "graphite" => ["#161616", "#242424", "#333333", "#525252"],
        _ => ["#1E1916", "#2E2622", "#3D332E", "#5A4D46"],
    }
}

impl Palette {
    pub fn from_config(c: &Config) -> Self {
        let s = surfaces(&c.background);
        Palette {
            s0: hex(s[0]),
            s1: hex(s[1]),
            s2: hex(s[2]),
            s3: hex(s[3]),
            panel: hex(s[0]),
            accent: hex(accent_hex(&c.accent)),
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
    fn unknown_names_fall_back_to_defaults() {
        assert_eq!(accent_hex("nope"), "#E9B896");
        assert_eq!(surfaces("nope")[0], "#1E1916");
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(Palette::hex_of(hex("#E9B896")), "#E9B896");
    }

    #[test]
    fn config_parses_partial_files() {
        let c: Config = toml::from_str("accent = \"mint\"").unwrap();
        assert_eq!(c.accent, "mint");
        assert_eq!(c.background, "brown");
        assert!(c.clock_24h);
    }
}
