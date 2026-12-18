//! Screens, as the compositor reports them (`outputs` on its socket), and
//! ~/.config/advina/displays.toml where their settings are kept.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    /// Millihertz.
    pub refresh: u32,
    #[serde(default)]
    pub preferred: bool,
}

impl Mode {
    pub fn hz(&self) -> f64 {
        (self.refresh as f64 / 1000.0 * 100.0).round() / 100.0
    }
    /// "2560x1440@143.91"
    pub fn key(&self) -> String {
        format!("{}x{}@{}", self.width, self.height, self.hz())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Output {
    pub name: String,
    pub id: String,
    pub label: String,
    pub width_mm: u32,
    pub height_mm: u32,
    pub modes: Vec<Mode>,
    pub enabled: bool,
    pub primary: bool,
    pub current: Option<Mode>,
    pub scale: f64,
    pub rotation: u32,
    pub x: i32,
    pub y: i32,
    pub can_change_mode: bool,
}

/// One `[[display]]` of displays.toml (same fields as the compositor's).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub primary: bool,
    pub mode: String,
    pub scale: f64,
    pub rotation: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        DisplayConfig { id: String::new(), name: String::new(), enabled: true, primary: false, mode: String::new(), scale: 0.0, rotation: 0, x: None, y: None }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    display: Vec<DisplayConfig>,
}

impl DisplayConfig {
    /// The settings a screen has right now.
    pub fn of(o: &Output) -> Self {
        let mode = o.current.or_else(|| o.modes.iter().find(|m| m.preferred).copied()).or_else(|| o.modes.first().copied());
        DisplayConfig {
            id: o.id.clone(),
            name: o.name.clone(),
            enabled: o.enabled,
            primary: o.primary,
            mode: mode.map(|m| m.key()).unwrap_or_default(),
            scale: o.scale,
            rotation: o.rotation,
            x: Some(o.x),
            y: Some(o.y),
        }
    }

    fn same_screen(&self, other: &DisplayConfig) -> bool {
        if !self.id.is_empty() || !other.id.is_empty() {
            self.id == other.id
        } else {
            self.name == other.name
        }
    }

    /// (width, height) of the chosen mode.
    pub fn size(&self) -> Option<(u32, u32)> {
        let size = self.mode.split('@').next()?;
        let (w, h) = size.split_once('x')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    }

    /// Size on the desktop, once scaled and rotated.
    pub fn logical_size(&self) -> (i32, i32) {
        let (w, h) = self.size().unwrap_or((1920, 1080));
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        let (w, h) = if self.rotation == 90 || self.rotation == 270 { (h, w) } else { (w, h) };
        ((w as f64 / scale).round() as i32, (h as f64 / scale).round() as i32)
    }
}

pub fn path() -> std::path::PathBuf {
    crate::theme::Config::path().with_file_name("displays.toml")
}

/// The screens plugged in now (empty if the compositor does not answer).
pub fn outputs() -> Vec<Output> {
    // Debug builds only: fake screens from a JSON file, to try this page
    // with several screens inside the nested window.
    #[cfg(debug_assertions)]
    if let Some(file) = std::env::var_os("ADVINA_TEST_OUTPUTS") {
        return std::fs::read_to_string(file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    }
    crate::sys::wm("outputs").and_then(|s| serde_json::from_str(s.trim()).ok()).unwrap_or_default()
}

/// The file as it is, to put it back if the new settings are not kept.
pub fn snapshot() -> Option<String> {
    std::fs::read_to_string(path()).ok()
}

pub fn restore(old: Option<String>) {
    match old {
        Some(text) => write_text(&text),
        None => {
            let _ = std::fs::remove_file(path());
        }
    }
    let _ = crate::sys::wm("reload");
}

/// Save these screens' settings, keeping those of screens not plugged in.
pub fn save(screens: &[DisplayConfig]) {
    let mut file: File = snapshot().and_then(|s| toml::from_str(&s).ok()).unwrap_or_default();
    file.display.retain(|old| !screens.iter().any(|s| s.same_screen(old)));
    // Only one main screen.
    if screens.iter().any(|s| s.primary) {
        for d in &mut file.display {
            d.primary = false;
        }
    }
    file.display.extend(screens.iter().cloned());
    let text = format!(
        "# Screens, written by Settings > Display. One [[display]] per screen,\n# found by its EDID id (or port name).\n\n{}",
        toml::to_string(&file).unwrap_or_default()
    );
    write_text(&text);
    let _ = crate::sys::wm("reload");
}

fn write_text(text: &str) {
    let path = path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("toml.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// Where a screen dropped at `(x, y)` lands: touching the closest edge of
/// another screen, never overlapping, so the desktop has no holes.
pub fn snap(size: (i32, i32), at: (i32, i32), others: &[((i32, i32), (i32, i32))]) -> (i32, i32) {
    if others.is_empty() {
        return (0, 0);
    }
    let (w, h) = size;
    let mut best = None;
    for &((ox, oy), (ow, oh)) in others {
        // Beside (left or right), sliding along the edge; above or below likewise.
        let ys = [oy, oy + oh - h, at.1.clamp(oy - h + 1, oy + oh - 1)];
        let xs = [ox, ox + ow - w, at.0.clamp(ox - w + 1, ox + ow - 1)];
        let mut candidates = Vec::new();
        for y in ys {
            candidates.push((ox - w, y));
            candidates.push((ox + ow, y));
        }
        for x in xs {
            candidates.push((x, oy - h));
            candidates.push((x, oy + oh));
        }
        for c in candidates {
            let overlaps = others.iter().any(|&((x, y), (ow, oh))| c.0 < x + ow && x < c.0 + w && c.1 < y + oh && y < c.1 + h);
            if overlaps {
                continue;
            }
            let d = (c.0 - at.0).pow(2) + (c.1 - at.1).pow(2);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, c));
            }
        }
    }
    best.map(|(_, c)| c).unwrap_or((others.iter().map(|((x, _), (w, _))| x + w).max().unwrap_or(0), 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_touches_without_overlap() {
        let laptop = ((0, 0), (1920, 1080));
        // Dropped a bit right of the laptop and slightly lower: sits on its right edge.
        assert_eq!(snap((2560, 1440), (1950, 40), &[laptop]), (1920, 40));
        // Dropped mostly above: goes on top.
        assert_eq!(snap((1920, 1080), (100, -1000), &[laptop]), (100, -1080));
        // Dropped right on it: pushed to the nearest free side.
        let p = snap((1920, 1080), (300, 0), &[laptop]);
        assert!(p == (1920, 0) || p == (-1920, 0) || p.1 == 1080 || p.1 == -1080, "{p:?}");
        assert_eq!(snap((800, 600), (5, 5), &[]), (0, 0));
    }

    #[test]
    fn modes_and_sizes() {
        let m = Mode { width: 2560, height: 1440, refresh: 143_912, preferred: false };
        assert_eq!(m.key(), "2560x1440@143.91");
        let c = DisplayConfig { mode: m.key(), scale: 1.25, rotation: 90, ..Default::default() };
        assert_eq!(c.size(), Some((2560, 1440)));
        assert_eq!(c.logical_size(), (1152, 2048));
    }

    #[test]
    fn compositor_answer_parses() {
        let json = r#"[{"name":"winit","id":"","label":"winit","width_mm":0,"height_mm":0,"modes":[{"width":1280,"height":800,"refresh":60000,"preferred":true}],"enabled":true,"primary":true,"current":{"width":1280,"height":800,"refresh":60000,"preferred":true},"scale":1.0,"rotation":0,"x":0,"y":0,"can_change_mode":false}]"#;
        let o: Vec<Output> = serde_json::from_str(json).unwrap();
        assert_eq!(DisplayConfig::of(&o[0]).mode, "1280x800@60");
    }
}
