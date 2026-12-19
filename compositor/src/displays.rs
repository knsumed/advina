//! Screens: which mode, scale, rotation and position each one uses.
//!
//! The choices live in ~/.config/advina/displays.toml, one `[[display]]`
//! per screen, found by its EDID id (maker, model, serial) so a screen keeps
//! its settings whatever port it is plugged into:
//!
//! ```toml
//! [[display]]
//! id = "DEL DELL U2720Q 8XYZ123"
//! name = "DP-1"          # the port, used when the screen has no EDID
//! enabled = true
//! primary = true         # the bar, new windows and the lock screen go here
//! mode = "3840x2160@60"  # width x height @ refresh (Hz)
//! scale = 1.5
//! rotation = 0           # 0, 90, 180 or 270
//! x = 0                  # position, in logical pixels
//! y = 0
//! ```
//!
//! The shell writes it (Settings > Display, and the welcome on first start)
//! and lists screens with the `outputs` command of the socket.

use serde::{Deserialize, Serialize};
use smithay::utils::Transform;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct DisplayConfig {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub primary: bool,
    pub mode: String,
    /// 0 means automatic.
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

#[derive(Debug, Default, Deserialize)]
struct File {
    #[serde(default)]
    display: Vec<DisplayConfig>,
}

pub fn path() -> std::path::PathBuf {
    crate::theme::config_path().with_file_name("displays.toml")
}

pub fn load() -> Vec<DisplayConfig> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| toml::from_str::<File>(&s).map_err(|e| tracing::warn!("displays.toml: {e}")).ok())
        .map(|f| f.display)
        .unwrap_or_default()
}

/// The settings for a screen: by EDID id first, then by port name.
pub fn find<'a>(configs: &'a [DisplayConfig], id: &str, name: &str) -> Option<&'a DisplayConfig> {
    configs
        .iter()
        .find(|c| !id.is_empty() && c.id == id)
        .or_else(|| configs.iter().find(|c| c.id.is_empty() && c.name == name))
}

// ---------- modes

/// A mode as the shell sees it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ModeInfo {
    pub width: u32,
    pub height: u32,
    /// In millihertz (60 Hz = 60000).
    pub refresh: u32,
    pub preferred: bool,
}

/// "2560x1440@143.9" -> (2560, 1440, Some(143.9)); the refresh is optional.
pub fn parse_mode(s: &str) -> Option<(u32, u32, Option<f64>)> {
    let (size, rate) = match s.split_once('@') {
        Some((a, b)) => (a, Some(b.trim().trim_end_matches("Hz").parse::<f64>().ok()?)),
        None => (s, None),
    };
    let (w, h) = size.trim().split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?, rate))
}

/// Which of `modes` to use for the wanted "WxH@R": the same size with the
/// closest refresh, else the screen's preferred mode, else the first.
pub fn pick_mode(modes: &[ModeInfo], wanted: &str) -> Option<usize> {
    let preferred = || modes.iter().position(|m| m.preferred).or(if modes.is_empty() { None } else { Some(0) });
    let Some((w, h, rate)) = parse_mode(wanted) else { return preferred() };
    let same: Vec<usize> = (0..modes.len()).filter(|&i| modes[i].width == w && modes[i].height == h).collect();
    if same.is_empty() {
        return preferred();
    }
    let best = match rate {
        Some(r) => {
            let r = (r * 1000.0) as i64;
            same.into_iter().min_by_key(|&i| (modes[i].refresh as i64 - r).abs())
        }
        // No refresh asked: the fastest at that size.
        None => same.into_iter().max_by_key(|&i| modes[i].refresh),
    };
    best.or_else(preferred)
}

pub fn transform(rotation: u32) -> Transform {
    match rotation {
        90 => Transform::_90,
        180 => Transform::_180,
        270 => Transform::_270,
        _ => Transform::Normal,
    }
}

/// Size on the desktop of a `w`x`h` mode at `scale`, once rotated.
pub fn logical_size(w: u32, h: u32, scale: f64, rotation: u32) -> (i32, i32) {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let (w, h) = if rotation == 90 || rotation == 270 { (h, w) } else { (w, h) };
    ((w as f64 / scale).round() as i32, (h as f64 / scale).round() as i32)
}

/// Scale 2 for very dense screens, 1.5 for dense ones, otherwise 1.
pub fn guess_scale(width_px: u32, width_mm: u32) -> f64 {
    if width_mm == 0 {
        return 1.0;
    }
    let dpi = width_px as f64 / (width_mm as f64 / 25.4);
    if dpi > 230.0 {
        2.0
    } else if dpi > 170.0 {
        1.5
    } else {
        1.0
    }
}

// ---------- layout

/// Where each screen goes. `screens` are (logical size, wanted position).
/// Screens with a position keep it (moved so the desktop starts at 0,0);
/// the others are put in a row to the right.
pub fn layout(screens: &[((i32, i32), Option<(i32, i32)>)]) -> Vec<(i32, i32)> {
    let places = layout_saved(screens);
    let sizes: Vec<(i32, i32)> = screens.iter().map(|(s, _)| *s).collect();
    tidy(&sizes, places)
}

/// Screens must touch and not overlap, or the pointer cannot go from one
/// to the other (saved places go stale when a screen is turned vertical or
/// scaled). Each screen after the first is moved against the nearest one
/// already placed, sharing an edge with it; the order is kept.
pub fn tidy(sizes: &[(i32, i32)], places: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    type R = (i32, i32, i32, i32);
    let n = places.len();
    if n < 2 {
        return places;
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| (places[i].0, places[i].1));
    let overlaps = |a: R, b: R| a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3;
    let mut done: Vec<(usize, R)> = Vec::new();
    for &i in &order {
        let (w, h) = sizes[i];
        let mut r: R = (places[i].0, places[i].1, w.max(1), h.max(1));
        if let Some(&(_, near)) = done.iter().min_by_key(|(_, p)| {
            let dx = (p.0 + p.2 / 2 - (r.0 + r.2 / 2)) as i64;
            let dy = (p.1 + p.3 / 2 - (r.1 + r.3 / 2)) as i64;
            dx * dx + dy * dy
        }) {
            let (cx, cy) = (r.0 + r.2 / 2 - (near.0 + near.2 / 2), r.1 + r.3 / 2 - (near.1 + near.3 / 2));
            // Beside it when mostly to the side, else above or below.
            if cx.abs() as i64 * near.3 as i64 >= cy.abs() as i64 * near.2 as i64 {
                r.0 = if cx >= 0 { near.0 + near.2 } else { near.0 - r.2 };
                r.1 = r.1.clamp(near.1 - r.3 + 1, near.1 + near.3 - 1);
            } else {
                r.1 = if cy >= 0 { near.1 + near.3 } else { near.1 - r.3 };
                r.0 = r.0.clamp(near.0 - r.2 + 1, near.0 + near.2 - 1);
            }
            // Still on top of another screen: put it right of everything.
            if done.iter().any(|(_, p)| overlaps(r, *p)) {
                r.0 = done.iter().map(|(_, p)| p.0 + p.2).max().unwrap_or(0);
                r.1 = near.1;
            }
        }
        done.push((i, r));
    }
    let min_x = done.iter().map(|(_, r)| r.0).min().unwrap_or(0);
    let min_y = done.iter().map(|(_, r)| r.1).min().unwrap_or(0);
    let mut out = vec![(0, 0); n];
    for (i, r) in done {
        out[i] = (r.0 - min_x, r.1 - min_y);
    }
    out
}

fn layout_saved(screens: &[((i32, i32), Option<(i32, i32)>)]) -> Vec<(i32, i32)> {
    let placed: Vec<(i32, i32)> = screens.iter().filter_map(|(_, p)| *p).collect();
    let (min_x, min_y) = placed.iter().fold((i32::MAX, i32::MAX), |(a, b), (x, y)| (a.min(*x), b.min(*y)));
    let (min_x, min_y) = if placed.is_empty() { (0, 0) } else { (min_x, min_y) };
    let mut right = screens
        .iter()
        .filter_map(|((w, _), p)| p.map(|(x, _)| x - min_x + w))
        .max()
        .unwrap_or(0);
    screens
        .iter()
        .map(|((w, _), p)| match p {
            Some((x, y)) => (x - min_x, y - min_y),
            None => {
                let at = (right, 0);
                right += w;
                at
            }
        })
        .collect()
}

// ---------- EDID

/// "MFR Model Serial" from an EDID blob, the way screens are recognised.
pub fn edid_id(edid: &[u8]) -> Option<String> {
    if edid.len() < 128 || edid[0..8] != [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00] {
        return None;
    }
    let m = u16::from_be_bytes([edid[8], edid[9]]);
    let letter = |v: u16| (b'A' + ((v & 0x1F) as u8).saturating_sub(1)) as char;
    let maker: String = [letter(m >> 10), letter(m >> 5), letter(m)].iter().collect();
    let product = u16::from_le_bytes([edid[10], edid[11]]);
    let serial_number = u32::from_le_bytes([edid[12], edid[13], edid[14], edid[15]]);
    let mut model = None;
    let mut serial = None;
    for d in (54..=108).step_by(18) {
        let block = &edid[d..d + 18];
        if block[0] != 0 || block[1] != 0 {
            continue; // a timing, not a text descriptor
        }
        let text = String::from_utf8_lossy(&block[5..18]).split('\n').next().unwrap_or("").trim().to_string();
        match block[3] {
            0xFC if !text.is_empty() => model = Some(text),
            0xFF if !text.is_empty() => serial = Some(text),
            _ => {}
        }
    }
    let model = model.unwrap_or_else(|| format!("{product:04X}"));
    let serial = serial.unwrap_or_else(|| if serial_number != 0 { serial_number.to_string() } else { String::new() });
    Some(format!("{maker} {model} {serial}").trim().to_string())
}

/// What the `outputs` socket command answers, one per screen.
#[derive(Debug, Clone, Serialize)]
pub struct OutputInfo {
    pub name: String,
    pub id: String,
    /// Friendly name, e.g. "DELL U2720Q" or "Built-in screen".
    pub label: String,
    pub width_mm: u32,
    pub height_mm: u32,
    pub modes: Vec<ModeInfo>,
    pub enabled: bool,
    pub primary: bool,
    pub current: Option<ModeInfo>,
    pub scale: f64,
    pub rotation: u32,
    pub x: i32,
    pub y: i32,
    /// The computer can change its mode (false in the nested window).
    pub can_change_mode: bool,
}

/// A friendly name for a screen.
pub fn label(name: &str, id: &str) -> String {
    if name.starts_with("eDP") || name.starts_with("LVDS") || name.starts_with("DSI") {
        return "Built-in screen".into();
    }
    // "DEL DELL U2720Q 8XYZ" -> "DELL U2720Q"
    let mut parts: Vec<&str> = id.split_whitespace().collect();
    if parts.len() >= 3 {
        parts.pop();
    }
    if parts.len() >= 2 {
        parts.remove(0);
    }
    let model = parts.join(" ");
    if model.is_empty() {
        name.to_string()
    } else {
        model
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(width: u32, height: u32, hz: u32, preferred: bool) -> ModeInfo {
        ModeInfo { width, height, refresh: hz * 1000, preferred }
    }

    #[test]
    fn modes_are_parsed() {
        assert_eq!(parse_mode("2560x1440@143.9"), Some((2560, 1440, Some(143.9))));
        assert_eq!(parse_mode("1920x1080"), Some((1920, 1080, None)));
        assert_eq!(parse_mode("1920x1080@60Hz"), Some((1920, 1080, Some(60.0))));
        assert_eq!(parse_mode("big"), None);
    }

    #[test]
    fn the_closest_mode_is_picked() {
        let modes = [m(2560, 1440, 60, true), m(2560, 1440, 144, false), m(1920, 1080, 60, false)];
        assert_eq!(pick_mode(&modes, "2560x1440@143.9"), Some(1));
        assert_eq!(pick_mode(&modes, "2560x1440"), Some(1), "fastest when no refresh is given");
        assert_eq!(pick_mode(&modes, "1920x1080@75"), Some(2));
        assert_eq!(pick_mode(&modes, "800x600@60"), Some(0), "unknown size: the preferred mode");
        assert_eq!(pick_mode(&modes, ""), Some(0));
        assert_eq!(pick_mode(&[], "1920x1080"), None);
    }

    #[test]
    fn layout_keeps_positions_and_appends_the_rest() {
        let l = layout(&[((1920, 1080), Some((100, 50))), ((1280, 1024), Some((-1180, 50))), ((800, 600), None)]);
        assert_eq!(l, vec![(1280, 0), (0, 0), (3200, 0)]);
        assert_eq!(layout(&[((1920, 1080), None), ((1280, 720), None)]), vec![(0, 0), (1920, 0)]);
    }

    #[test]
    fn screens_are_kept_touching() {
        // Second screen saved right of a 1920 wide one, which is now vertical (1080 wide).
        assert_eq!(tidy(&[(1080, 1920), (1920, 1080)], vec![(0, 0), (1920, 0)]), vec![(0, 0), (1080, 0)]);
        // Overlapping after a scale change: pushed beside.
        assert_eq!(tidy(&[(2560, 1440), (1920, 1080)], vec![(0, 0), (1920, 0)]), vec![(0, 0), (2560, 0)]);
        // Already touching: unchanged.
        assert_eq!(tidy(&[(1920, 1080), (1920, 1080)], vec![(0, 0), (1920, 200)]), vec![(0, 0), (1920, 200)]);
        // Stacked: stays stacked, gap closed.
        assert_eq!(tidy(&[(1920, 1080), (1920, 1080)], vec![(0, 0), (0, 1500)]), vec![(0, 0), (0, 1080)]);
        // Left of the main one with a gap, and no shared rows.
        assert_eq!(tidy(&[(1920, 1080), (1280, 1024)], vec![(2000, 2000), (0, 0)]), vec![(1280, 0), (0, 0)].iter().map(|p| *p).collect::<Vec<_>>().into_iter().collect::<Vec<_>>().iter().map(|p| *p).collect::<Vec<_>>().clone().into_iter().collect::<Vec<_>>().iter().copied().collect::<Vec<_>>().to_vec());
    }

    #[test]
    fn logical_size_rotates_and_scales() {
        assert_eq!(logical_size(3840, 2160, 2.0, 0), (1920, 1080));
        assert_eq!(logical_size(1920, 1080, 1.0, 90), (1080, 1920));
        assert_eq!(logical_size(2880, 1800, 1.5, 0), (1920, 1200));
    }

    #[test]
    fn edid_gives_maker_model_and_serial() {
        let mut e = vec![0u8; 128];
        e[0..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00]);
        // "DEL": D=4, E=5, L=12 -> 0b0_00100_00101_01100
        let v: u16 = (4 << 10) | (5 << 5) | 12;
        e[8..10].copy_from_slice(&v.to_be_bytes());
        let text = |e: &mut Vec<u8>, at: usize, tag: u8, s: &str| {
            e[at + 3] = tag;
            let mut t = s.as_bytes().to_vec();
            t.push(b'\n');
            t.resize(13, b' ');
            e[at + 5..at + 18].copy_from_slice(&t);
        };
        e[54] = 1; // a timing descriptor, skipped
        text(&mut e, 72, 0xFC, "DELL U2720Q");
        text(&mut e, 90, 0xFF, "8XYZ123");
        assert_eq!(edid_id(&e).as_deref(), Some("DEL DELL U2720Q 8XYZ123"));
        assert_eq!(label("DP-1", "DEL DELL U2720Q 8XYZ123"), "DELL U2720Q");
        assert_eq!(label("eDP-1", "BOE 0A1B"), "Built-in screen");
        assert_eq!(edid_id(&[0u8; 10]), None);
    }

    #[test]
    fn screens_are_found_by_id_then_port() {
        let c = vec![
            DisplayConfig { id: "DEL A 1".into(), name: "DP-1".into(), ..Default::default() },
            DisplayConfig { id: String::new(), name: "HDMI-A-1".into(), scale: 2.0, ..Default::default() },
        ];
        assert_eq!(find(&c, "DEL A 1", "DP-2").map(|d| &d.name[..]), Some("DP-1"), "same screen, other port");
        assert_eq!(find(&c, "", "HDMI-A-1").map(|d| d.scale), Some(2.0));
        assert!(find(&c, "XYZ B 2", "DP-1").is_none(), "another screen on DP-1 is a new screen");
    }
}

// ---------- the screens the compositor knows

/// A plugged-in screen, lit or not.
#[derive(Debug, Clone)]
pub struct Known {
    pub name: String,
    pub id: String,
    pub width_mm: u32,
    pub height_mm: u32,
    pub modes: Vec<ModeInfo>,
    /// False for the nested window, whose size the host decides.
    pub can_change_mode: bool,
    /// Set while the screen is on.
    pub output: Option<smithay::output::Output>,
}

use crate::state::Wm;
use smithay::desktop::layer_map_for_output;
use smithay::output::Output;

impl Wm {
    /// The settings of a known screen.
    pub fn display_config(&self, k: &Known) -> DisplayConfig {
        find(&self.display_config, &k.id, &k.name).cloned().unwrap_or_else(|| DisplayConfig { id: k.id.clone(), name: k.name.clone(), ..Default::default() })
    }

    /// Scale, rotation and place of every lit screen, from displays.toml.
    pub fn arrange_screens(&mut self) {
        let mut entries = Vec::new();
        for k in self.screens.clone() {
            let Some(output) = k.output.clone() else { continue };
            let cfg = self.display_config(&k);
            let Some(mode) = output.current_mode() else { continue };
            let (w, h) = (mode.size.w.max(1) as u32, mode.size.h.max(1) as u32);
            let scale = if cfg.scale > 0.0 {
                cfg.scale
            } else if self.theme.scale > 0.0 {
                self.theme.scale
            } else {
                guess_scale(w, k.width_mm)
            };
            let scale = smithay::output::Scale::Fractional(scale.clamp(0.5, 4.0));
            let rotation = if k.can_change_mode { cfg.rotation } else { 0 };
            if k.can_change_mode {
                output.change_current_state(None, Some(transform(rotation)), Some(scale), None);
            } else {
                output.change_current_state(None, None, Some(scale), None);
            }
            let size = logical_size(w, h, scale.fractional_scale(), rotation);
            entries.push((output, size, cfg.x.zip(cfg.y), cfg.primary));
        }
        let places = layout(&entries.iter().map(|(_, s, p, _)| (*s, *p)).collect::<Vec<_>>());
        for ((output, ..), place) in entries.iter().zip(places) {
            self.space.map_output(output, place);
            layer_map_for_output(output).arrange();
        }
        self.primary_output = entries.iter().find(|e| e.3).or(entries.first()).map(|e| e.0.clone());
        self.rescue_windows();
        self.needs_redraw = true;
    }

    /// Before a screen goes away: its bar and panels move to another screen.
    pub fn screen_going(&mut self, output: &Output) {
        let to = self.space.outputs().find(|o| *o != output).cloned();
        let layers: Vec<_> = layer_map_for_output(output).layers().cloned().collect();
        {
            let mut map = layer_map_for_output(output);
            for l in &layers {
                map.unmap_layer(l);
            }
        }
        if let Some(to) = to {
            let mut map = layer_map_for_output(&to);
            for l in layers {
                let _ = map.map_layer(&l);
            }
        }
        self.lock_surfaces.retain(|(o, _)| o != output);
        self.space.unmap_output(output);
        if self.primary_output.as_ref() == Some(output) {
            self.primary_output = None;
        }
    }

    /// Windows left outside every screen come back onto the main one.
    fn rescue_windows(&mut self) {
        let screens: Vec<_> = self.space.outputs().filter_map(|o| self.space.output_geometry(o)).collect();
        if screens.is_empty() {
            return;
        }
        let area = self.usable_area();
        for w in self.space.elements().cloned().collect::<Vec<_>>() {
            let Some(geo) = self.space.element_geometry(&w) else { continue };
            if screens.iter().any(|s| s.overlaps(geo)) {
                continue;
            }
            let x = area.loc.x + (area.size.w - geo.size.w).max(0) / 2;
            let y = area.loc.y + (area.size.h - geo.size.h).max(0) / 2;
            self.space.map_element(w, (x, y), false);
        }
    }

    /// The answer to the `outputs` socket command.
    pub fn outputs_info(&self) -> Vec<OutputInfo> {
        self.screens
            .iter()
            .map(|k| {
                let cfg = self.display_config(k);
                let (current, scale, x, y) = match &k.output {
                    Some(o) => {
                        let mode = o.current_mode().map(|m| ModeInfo {
                            width: m.size.w as u32,
                            height: m.size.h as u32,
                            refresh: m.refresh as u32,
                            preferred: o.preferred_mode() == Some(m),
                        });
                        let loc = self.space.output_geometry(o).map(|g| g.loc).unwrap_or_default();
                        (mode, o.current_scale().fractional_scale(), loc.x, loc.y)
                    }
                    None => (None, if cfg.scale > 0.0 { cfg.scale } else { 1.0 }, cfg.x.unwrap_or(0), cfg.y.unwrap_or(0)),
                };
                OutputInfo {
                    name: k.name.clone(),
                    id: k.id.clone(),
                    label: label(&k.name, &k.id),
                    width_mm: k.width_mm,
                    height_mm: k.height_mm,
                    modes: k.modes.clone(),
                    enabled: k.output.is_some(),
                    primary: k.output.is_some() && k.output == self.primary_output,
                    current,
                    scale,
                    rotation: if k.can_change_mode { cfg.rotation } else { 0 },
                    x,
                    y,
                    can_change_mode: k.can_change_mode,
                }
            })
            .collect()
    }
}
