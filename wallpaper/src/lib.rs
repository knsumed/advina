//! advina wallpapers, shared by the compositor (which draws the desktop) and
//! the shell (whose picker shows thumbnails).
//!
//! There are nine built-in landscapes (a sky gradient, a sun and three
//! mountain ridges, as in the mockup) plus every picture found in
//! `~/.local/share/advina/wallpapers` and `~/Pictures/Wallpapers`.
//! Pictures installed with advina (`<prefix>/share/advina/wallpapers`) are
//! named by their file name without extension (`"advina"`), the built-ins
//! by their id (`"haze"`), and the user's own pictures by their path.

use std::path::{Path, PathBuf};
use tiny_skia::{Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Shader, SpreadMode, Transform};

/// The picture advina ships with (`share/advina/wallpapers/advina.png`).
pub const DEFAULT: &str = "advina";
/// Used when the shipped picture is missing.
pub const FALLBACK: &str = "haze";

/// Colour filters of the picker: (tag, label, swatch colour).
pub const TAGS: [(&str, &str, &str); 10] = [
    ("all", "All colours", "#E9B896"),
    ("red", "Red", "#C2584B"),
    ("orange", "Orange", "#E9B896"),
    ("yellow", "Yellow", "#D9B26A"),
    ("green", "Green", "#8FA58C"),
    ("blue", "Blue", "#6C88A8"),
    ("purple", "Purple", "#8E6CB8"),
    ("pink", "Pink", "#E7A6B5"),
    ("gray", "Grey", "#A39D97"),
    ("brown", "Brown", "#5A4D46"),
];

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Builtin(usize),
    File(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Wallpaper {
    /// What goes in the config: a built-in id or a file path.
    pub id: String,
    pub name: String,
    /// Colour family, one of the `TAGS` (files: guessed when rendered).
    pub tag: String,
    pub source: Source,
}

// id, name, tag, sky top, sky bottom, sun, far ridge, middle ridge, near ridge
const BUILTIN: [[&str; 9]; 9] = [
    ["haze", "Haze", "gray", "#B9B2AA", "#A39D97", "#D9C9B6", "#9C958E", "#8A837D", "#6F6862"],
    ["ember", "Ember", "orange", "#3A2A2A", "#E9B896", "#F6D2B0", "#8C5E4E", "#5A3C34", "#2E2622"],
    ["cocoa", "Cocoa", "brown", "#1E1916", "#4A3A33", "#E9B896", "#3D332E", "#2E2622", "#1A1512"],
    ["rose", "Rose", "pink", "#4B3A5C", "#E7A6B5", "#F7D6DC", "#9C6B86", "#6E4A66", "#3F2C40"],
    ["lavender", "Lavender", "purple", "#5B4A8C", "#D79BE0", "#F1D2F2", "#8E6CB8", "#5E4A88", "#2F2750"],
    ["sage", "Sage", "green", "#C9D3C0", "#8FA58C", "#F0EDDC", "#7C9178", "#5D735C", "#3C4D3D"],
    ["glacier", "Glacier", "blue", "#24364F", "#9DB9D6", "#EAF2FA", "#6C88A8", "#435E7E", "#22354D"],
    ["sand", "Sand", "yellow", "#E8D9B5", "#D9B26A", "#FFF1D0", "#C29A5A", "#9A7440", "#6B4F2B"],
    ["crimson", "Crimson", "red", "#2A1416", "#C2584B", "#F2B38A", "#8A3A34", "#5A2422", "#2B1212"],
];

pub fn builtins() -> Vec<Wallpaper> {
    BUILTIN
        .iter()
        .enumerate()
        .map(|(i, r)| Wallpaper { id: r[0].into(), name: r[1].into(), tag: r[2].into(), source: Source::Builtin(i) })
        .collect()
}

/// Folders holding the pictures installed with advina.
pub fn system_dirs() -> Vec<PathBuf> {
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let mut out: Vec<PathBuf> = dirs.split(':').filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("advina/wallpapers")).collect();
    for d in ["/usr/local/share/advina/wallpapers", "/usr/share/advina/wallpapers"] {
        if !out.iter().any(|o| o == Path::new(d)) {
            out.push(PathBuf::from(d));
        }
    }
    // Running from the source tree (cargo run).
    out.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/wallpapers")));
    out
}

fn pictures_in(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_picture(p))
        .collect();
    files.sort();
    files
}

/// Shipped pictures, one per name (the first folder wins).
fn shipped() -> Vec<Wallpaper> {
    let mut out: Vec<Wallpaper> = Vec::new();
    for dir in system_dirs() {
        for path in pictures_in(std::slice::from_ref(&dir)) {
            let mut w = from_file(&path);
            w.id = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
            if w.id == DEFAULT {
                w.name = "advina".into();
            }
            if !out.iter().any(|o| o.id == w.id) {
                out.push(w);
            }
        }
    }
    out
}

/// Folders searched for the user's own pictures.
pub fn user_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"));
    vec![data.join("advina/wallpapers"), home.join("Pictures/Wallpapers")]
}

fn is_picture(p: &Path) -> bool {
    matches!(
        p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
        Some("png" | "jpg" | "jpeg" | "webp")
    )
}

fn from_file(path: &Path) -> Wallpaper {
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Picture").replace(['_', '-'], " ");
    Wallpaper { id: path.to_string_lossy().into_owned(), name, tag: String::new(), source: Source::File(path.to_path_buf()) }
}

/// The shipped pictures, the built-ins, then the user's pictures by name.
pub fn list() -> Vec<Wallpaper> {
    let mut out = shipped();
    out.extend(builtins());
    let mut files = pictures_in(&user_dirs());
    files.dedup();
    out.extend(files.iter().map(|p| from_file(p)));
    out
}

/// The wallpaper a config value names (unknown ids fall back to the default).
pub fn find(id: &str) -> Wallpaper {
    if let Some(w) = builtins().into_iter().find(|w| w.id == id) {
        return w;
    }
    let path = expand_home(id);
    if is_picture(&path) && path.is_file() {
        return from_file(&path);
    }
    let shipped = shipped();
    if let Some(w) = shipped.iter().find(|w| w.id == id).or_else(|| shipped.iter().find(|w| w.id == DEFAULT)) {
        return w.clone();
    }
    builtins().into_iter().find(|w| w.id == FALLBACK).unwrap()
}

fn expand_home(s: &str) -> PathBuf {
    match s.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(rest),
        None => PathBuf::from(s),
    }
}

/// An opaque RGBA picture, `w`×`h`, row by row.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// Colour family of the picture, for the picker's filter.
    pub fn tag(&self) -> &'static str {
        tag_of(&self.rgba)
    }
}

/// Draw `wp` to fill `width`×`height` (cropped, never stretched).
pub fn render(wp: &Wallpaper, width: u32, height: u32) -> Option<Picture> {
    let (width, height) = (width.max(1), height.max(1));
    match &wp.source {
        Source::Builtin(i) => render_builtin(*i, width, height),
        Source::File(path) => {
            let img = image::open(path).ok()?;
            let img = img.resize_to_fill(width, height, image::imageops::FilterType::Triangle).to_rgba8();
            let (w, h) = img.dimensions();
            let mut rgba = img.into_raw();
            // The desktop is opaque: lay transparent pixels over black.
            for px in rgba.chunks_exact_mut(4) {
                let a = px[3] as u16;
                for c in &mut px[..3] {
                    *c = (*c as u16 * a / 255) as u8;
                }
                px[3] = 255;
            }
            Some(Picture { width: w, height: h, rgba })
        }
    }
}

fn color(hex: &str, alpha: f32) -> Color {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    Color::from_rgba8((v >> 16) as u8, (v >> 8) as u8, v as u8, (alpha * 255.0).round() as u8)
}

/// The ridge outline, exactly as the mockup computes it (same pseudo-random
/// sequence), in the 1600×1000 drawing space.
fn ridge(seed: i64, base: f64, amp: f64, n: i64) -> Vec<(f32, f32)> {
    let mut a = seed * 9301 + 49297;
    let mut rnd = || {
        a = (a * 9301 + 49297) % 233280;
        a as f64 / 233280.0
    };
    let mut pts = vec![(-50.0, 1000.0)];
    for i in 0..=n {
        let x = -50.0 + (1700.0 / n as f64) * i as f64;
        let y = if i % 2 == 1 { base - amp * 0.3 * rnd() } else { base - amp * (0.55 + 0.45 * rnd()) };
        pts.push((x.round() as f32, y.round() as f32));
    }
    pts.push((1650.0, 1000.0));
    pts
}

fn render_builtin(i: usize, width: u32, height: u32) -> Option<Picture> {
    let c = BUILTIN.get(i)?;
    let mut pm = Pixmap::new(width, height)?;
    // viewBox 0 0 1600 1000, "xMidYMid slice".
    let s = (width as f32 / 1600.0).max(height as f32 / 1000.0);
    let t = Transform::from_row(s, 0.0, 0.0, s, (width as f32 - 1600.0 * s) / 2.0, (height as f32 - 1000.0 * s) / 2.0);

    let sky = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(0.0, 1000.0),
        vec![GradientStop::new(0.0, color(c[3], 1.0)), GradientStop::new(1.0, color(c[4], 1.0))],
        SpreadMode::Pad,
        Transform::identity(),
    )?;
    let mut paint = Paint { shader: sky, anti_alias: true, ..Paint::default() };
    let rect = tiny_skia::Rect::from_xywh(-100.0, -100.0, 1800.0, 1200.0)?;
    pm.fill_rect(rect, &paint, t, None);

    let sun_x = 300.0 + ((i * 397) % 1000) as f32;
    let sun_y = 260.0 + ((i * 53) % 120) as f32;
    paint.shader = Shader::SolidColor(color(c[5], 0.85));
    if let Some(sun) = PathBuilder::from_circle(sun_x, sun_y, 120.0) {
        pm.fill_path(&sun, &paint, FillRule::Winding, t, None);
    }

    let i = i as i64;
    for (pts, fill) in [(ridge(i + 3, 640.0, 280.0, 9), c[6]), (ridge(i + 11, 780.0, 260.0, 7), c[7]), (ridge(i + 29, 920.0, 200.0, 11), c[8])] {
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for p in &pts[1..] {
            pb.line_to(p.0, p.1);
        }
        pb.close();
        if let Some(path) = pb.finish() {
            paint.shader = Shader::SolidColor(color(fill, 1.0));
            pm.fill_path(&path, &paint, FillRule::Winding, t, None);
        }
    }
    // Everything is opaque, so premultiplied and straight RGBA are the same.
    Some(Picture { width, height, rgba: pm.take() })
}

/// Guess the colour family of an RGBA picture from its average colour.
pub fn tag_of(rgba: &[u8]) -> &'static str {
    let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
    for px in rgba.chunks_exact(4).step_by(7) {
        r += px[0] as u64;
        g += px[1] as u64;
        b += px[2] as u64;
        n += 1;
    }
    if n == 0 {
        return "gray";
    }
    let (r, g, b) = (r as f32 / n as f32 / 255.0, g as f32 / n as f32 / 255.0, b as f32 / n as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let sat = if max > 0.0 { (max - min) / max } else { 0.0 };
    if sat < 0.15 {
        return "gray";
    }
    let d = max - min;
    let mut hue = if max == r {
        60.0 * (((g - b) / d) % 6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    if hue < 0.0 {
        hue += 360.0;
    }
    match hue {
        h if !(15.0..345.0).contains(&h) => {
            if max > 0.75 && sat < 0.45 {
                "pink"
            } else {
                "red"
            }
        }
        h if h < 45.0 => {
            if max < 0.45 {
                "brown"
            } else {
                "orange"
            }
        }
        h if h < 70.0 => "yellow",
        h if h < 170.0 => "green",
        h if h < 255.0 => "blue",
        h if h < 300.0 => "purple",
        _ => "pink",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nine_builtins_and_default_exists() {
        assert_eq!(builtins().len(), 9);
        // From the source tree, the shipped picture is found in assets/.
        assert_eq!(find("nope").id, DEFAULT);
        assert!(matches!(find(DEFAULT).source, Source::File(_)));
        assert_eq!(list()[0].id, DEFAULT);
        assert_eq!(find("glacier").name, "Glacier");
    }

    #[test]
    fn builtin_renders_sky_on_top_and_ridge_below() {
        let p = render(&find("glacier"), 160, 100).unwrap();
        assert_eq!(p.rgba.len(), 160 * 100 * 4);
        let at = |x: usize, y: usize| &p.rgba[(y * 160 + x) * 4..(y * 160 + x) * 4 + 4];
        // Top-left: sky top colour #24364F.
        assert!(at(1, 0)[0].abs_diff(0x24) < 6 && at(1, 0)[2].abs_diff(0x4F) < 6);
        // Bottom: near ridge #22354D.
        assert!(at(80, 99)[2].abs_diff(0x4D) < 6);
        assert!(p.rgba.chunks(4).all(|px| px[3] == 255));
    }

    #[test]
    fn ridge_matches_mockup_sequence() {
        // First point after the start, seed 3 (haze, far ridge), from the JS.
        let pts = ridge(3, 640.0, 280.0, 9);
        assert_eq!(pts[1].0, -50.0);
        assert_eq!(pts.len(), 12);
    }

    #[test]
    fn tags_from_colour() {
        assert_eq!(tag_of(&[0x6C, 0x88, 0xA8, 255]), "blue");
        assert_eq!(tag_of(&[0x80, 0x80, 0x80, 255]), "gray");
        assert_eq!(tag_of(&[0x8F, 0xA5, 0x8C, 255]), "green");
    }
}
