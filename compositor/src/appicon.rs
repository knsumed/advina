//! Which app a window belongs to: its name and icon, found through the
//! app's `.desktop` file and the icon theme (PNG or SVG), cached.

use std::{cell::RefCell, collections::HashMap, path::{Path, PathBuf}};

use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    desktop::Window,
    utils::Transform,
    wayland::{compositor::with_states, shell::xdg::XdgToplevelSurfaceData},
};

/// Icons are drawn from pictures of this size.
pub const ICON_PX: u32 = 96;

#[derive(Clone)]
pub struct AppInfo {
    pub name: String,
    /// Premultiplied RGBA, ICON_PX square; `None`: draw a letter instead.
    pub icon: Option<MemoryRenderBuffer>,
}

thread_local! {
    static CACHE: RefCell<HashMap<String, AppInfo>> = RefCell::new(HashMap::new());
    /// The icon theme chosen in Settings, looked in before the usual ones.
    static THEME: RefCell<String> = RefCell::new("Mignon-pastel".into());
}

/// A new icon theme: forget the icons found so far.
pub fn set_theme(name: &str) {
    let changed = THEME.with(|t| {
        let mut t = t.borrow_mut();
        let changed = *t != name;
        *t = name.to_string();
        changed
    });
    if changed {
        CACHE.with(|c| c.borrow_mut().clear());
    }
}

/// The app id of a window: xdg app_id, or the X11 class.
pub fn app_id(w: &Window) -> String {
    if let Some(t) = w.toplevel() {
        return with_states(t.wl_surface(), |s| {
            s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().ok()?.app_id.clone())
        })
        .unwrap_or_default();
    }
    if let Some(x) = w.x11_surface() {
        let class = x.class();
        return if class.is_empty() { x.instance() } else { class };
    }
    String::new()
}

pub fn info(w: &Window) -> AppInfo {
    let id = app_id(w);
    CACHE.with(|c| {
        if let Some(i) = c.borrow().get(&id) {
            return i.clone();
        }
        let i = lookup(&id, w);
        c.borrow_mut().insert(id, i.clone());
        i
    })
}

fn lookup(id: &str, w: &Window) -> AppInfo {
    let desktop = find_desktop(id);
    let name = desktop
        .as_ref()
        .and_then(|d| d.name.clone())
        .unwrap_or_else(|| pretty_name(id, &crate::deco::title_of(w)));
    // The desktop file's icon first, then icons named like the app.
    let mut names: Vec<String> = desktop.and_then(|d| d.icon).into_iter().collect();
    names.push(id.to_string());
    names.push(id.to_lowercase());
    let icon = names
        .iter()
        .filter(|n| !n.is_empty())
        .flat_map(|n| find_icons(n))
        .filter_map(|p| load(&p))
        .find(|px| px.chunks_exact(4).any(|p| p[3] > 0));
    let icon = icon.map(|px| MemoryRenderBuffer::from_slice(&px, Fourcc::Abgr8888, (ICON_PX as i32, ICON_PX as i32), 1, Transform::Normal, None));
    AppInfo { name, icon }
}

/// "org.gnome.Calculator" → "Calculator", "advina-settings" → "Settings".
pub fn pretty_name(id: &str, title: &str) -> String {
    let last = id.rsplit(['.', '-']).next().unwrap_or("").trim();
    if last.is_empty() {
        return if title.is_empty() { "Window".into() } else { title.to_string() };
    }
    let mut c = last.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => "Window".into(),
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Desktop {
    pub name: Option<String>,
    pub icon: Option<String>,
    pub wm_class: Option<String>,
}

pub fn parse_desktop(text: &str) -> Desktop {
    let mut d = Desktop::default();
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim().to_string();
            match k.trim() {
                "Name" => d.name = Some(v),
                "Icon" => d.icon = Some(v),
                "StartupWMClass" => d.wm_class = Some(v),
                _ => {}
            }
        }
    }
    d
}

fn data_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(h) = std::env::var_os("XDG_DATA_HOME") {
        v.push(PathBuf::from(h));
    } else if let Some(h) = &home {
        v.push(h.join(".local/share"));
    }
    if let Some(h) = &home {
        v.push(h.join(".local/share/flatpak/exports/share"));
    }
    let sys = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    v.extend(sys.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    for extra in ["/var/lib/flatpak/exports/share", "/usr/local/share", "/usr/share"] {
        let p = PathBuf::from(extra);
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

/// How well a desktop file `stem` matches the app id (lower is better).
pub fn desktop_match(id: &str, stem: &str, d: &Desktop) -> Option<u8> {
    let id = id.to_lowercase();
    let stem = stem.to_lowercase();
    if id.is_empty() {
        return None;
    }
    if stem == id {
        return Some(0);
    }
    if d.wm_class.as_ref().map(|c| c.to_lowercase() == id).unwrap_or(false) {
        return Some(1);
    }
    // "debian-xterm" for "xterm", "org.gnome.Calculator" for "gnome-calculator".
    let tail = stem.rsplit(['.', '-']).next().unwrap_or("");
    let id_tail = id.rsplit(['.', '-']).next().unwrap_or("");
    if tail == id || tail == id_tail {
        return Some(2);
    }
    if d.name.as_ref().map(|n| n.to_lowercase() == id).unwrap_or(false) {
        return Some(3);
    }
    None
}

fn find_desktop(id: &str) -> Option<Desktop> {
    let mut best: Option<(u8, Desktop)> = None;
    for dir in data_dirs() {
        let Ok(rd) = std::fs::read_dir(dir.join("applications")) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "desktop") {
                continue;
            }
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let d = parse_desktop(&text);
            if let Some(score) = desktop_match(id, &stem, &d) {
                if best.as_ref().map(|(b, _)| score < *b).unwrap_or(true) {
                    best = Some((score, d));
                }
            }
        }
    }
    best.map(|(_, d)| d)
}

/// Every picture for icon `name`, best first.
fn find_icons(name: &str) -> Vec<PathBuf> {
    let p = Path::new(name);
    if p.is_absolute() {
        return if p.exists() { vec![p.to_path_buf()] } else { Vec::new() };
    }
    let mut found = Vec::new();
    let sizes = ["scalable", "256x256", "128x128", "512x512", "96x96", "64x64", "48x48", "32x32"];
    let chosen = THEME.with(|t| t.borrow().clone());
    let mut themes = vec![chosen.as_str()];
    themes.extend(["hicolor", "Adwaita", "breeze", "Papirus"].into_iter().filter(|t| *t != chosen));
    for dir in data_dirs() {
        for theme in themes.iter().copied() {
            for size in sizes {
                for ext in ["svg", "png"] {
                    let f = dir.join(format!("icons/{theme}/{size}/apps/{name}.{ext}"));
                    if f.exists() {
                        found.push(f);
                    }
                }
            }
        }
        for ext in ["svg", "png"] {
            let f = dir.join(format!("pixmaps/{name}.{ext}"));
            if f.exists() {
                found.push(f);
            }
        }
    }
    found
}

/// The picture at `path` as premultiplied RGBA, ICON_PX square.
fn load(path: &Path) -> Option<Vec<u8>> {
    let data = std::fs::read(path).ok()?;
    if path.extension().is_some_and(|e| e == "svg") {
        return svg(&data);
    }
    png_icon(&data)
}

fn svg(data: &[u8]) -> Option<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_data(data, &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let s = ICON_PX as f32 / size.width().max(size.height());
    let mut pixmap = resvg::tiny_skia::Pixmap::new(ICON_PX, ICON_PX)?;
    let dx = (ICON_PX as f32 - size.width() * s) / 2.0;
    let dy = (ICON_PX as f32 - size.height() * s) / 2.0;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_row(s, 0.0, 0.0, s, dx, dy), &mut pixmap.as_mut());
    Some(pixmap.take())
}

fn png_icon(data: &[u8]) -> Option<Vec<u8>> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (frame.width as usize, frame.height as usize);
    let rgba: Vec<u8> = match frame.color_type {
        png::ColorType::Rgba => buf[..w * h * 4].to_vec(),
        png::ColorType::Rgb => buf[..w * h * 3].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..w * h * 2].chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf[..w * h].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        _ => return None,
    };
    Some(resize_premultiplied(&rgba, w, h, ICON_PX as usize))
}

/// Straight RGBA `w`×`h` → premultiplied, `n`×`n` (box filter / nearest).
pub fn resize_premultiplied(rgba: &[u8], w: usize, h: usize, n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n * n * 4];
    if w == 0 || h == 0 {
        return out;
    }
    let side = w.max(h) as f32;
    let (ox, oy) = ((side - w as f32) / 2.0, (side - h as f32) / 2.0);
    let step = side / n as f32;
    for y in 0..n {
        for x in 0..n {
            let (sx0, sy0) = (x as f32 * step - ox, y as f32 * step - oy);
            let mut acc = [0f32; 4];
            let mut count = 0f32;
            let k = step.ceil().max(1.0) as usize;
            for j in 0..k {
                for i in 0..k {
                    let (sx, sy) = (sx0 + (i as f32 + 0.5) * step / k as f32, sy0 + (j as f32 + 0.5) * step / k as f32);
                    count += 1.0;
                    if sx < 0.0 || sy < 0.0 || sx >= w as f32 || sy >= h as f32 {
                        continue;
                    }
                    let p = &rgba[((sy as usize) * w + sx as usize) * 4..][..4];
                    let a = p[3] as f32 / 255.0;
                    acc[0] += p[0] as f32 * a;
                    acc[1] += p[1] as f32 * a;
                    acc[2] += p[2] as f32 * a;
                    acc[3] += p[3] as f32;
                }
            }
            let o = &mut out[(y * n + x) * 4..][..4];
            for c in 0..4 {
                o[c] = (acc[c] / count).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_ids() {
        assert_eq!(pretty_name("org.gnome.Calculator", ""), "Calculator");
        assert_eq!(pretty_name("advina-settings", ""), "Settings");
        assert_eq!(pretty_name("", "Some title"), "Some title");
    }

    #[test]
    fn desktop_matching() {
        let xterm = parse_desktop("[Desktop Entry]\nName=XTerm\nIcon=mini.xterm\nStartupWMClass=XTerm\n");
        assert_eq!(xterm.icon.as_deref(), Some("mini.xterm"));
        assert_eq!(desktop_match("XTerm", "debian-xterm", &xterm), Some(1));
        let foot = parse_desktop("[Desktop Entry]\nName=Foot\nIcon=foot\n");
        assert_eq!(desktop_match("foot", "org.codeberg.dnkl.foot", &foot), Some(2));
        assert_eq!(desktop_match("advina-settings", "advina-settings", &Desktop::default()), Some(0));
        assert_eq!(desktop_match("firefox", "vim", &Desktop::default()), None);
    }

    #[test]
    fn resize_keeps_opaque_colour() {
        let px: Vec<u8> = (0..4 * 4).flat_map(|_| [200, 100, 50, 255]).collect();
        let out = resize_premultiplied(&px, 4, 4, 2);
        assert_eq!(&out[..4], &[200, 100, 50, 255]);
    }

    #[test]
    fn svg_renders() {
        let svg_data = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="red"/></svg>"#;
        let px = svg(svg_data).unwrap();
        assert_eq!(px.len(), (ICON_PX * ICON_PX * 4) as usize);
        let mid = ((ICON_PX / 2 * ICON_PX + ICON_PX / 2) * 4) as usize;
        assert_eq!(&px[mid..mid + 4], &[255, 0, 0, 255]);
    }
}
