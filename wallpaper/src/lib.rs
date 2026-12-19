//! advina wallpapers, shared by the compositor (which draws the desktop) and
//! the shell (whose picker shows thumbnails).
//!
//! advina ships one picture (`advina.png`) in ten colours
//! (`advina-haze.png`, `advina-rose.png`...), installed in
//! `<prefix>/share/advina/wallpapers`, plus every picture found in
//! `~/.local/share/advina/wallpapers` and `~/Pictures/Wallpapers`.
//! Shipped pictures are named by their file name without extension
//! (`"advina-rose"`), the user's own pictures by their path.

use std::path::{Path, PathBuf};

/// The picture advina ships with (`share/advina/wallpapers/advina.png`).
pub const DEFAULT: &str = "advina";
/// Drawn when no shipped picture can be found: the background colour of
/// the default picture.
const FALLBACK_RGB: [u8; 3] = [0x64, 0x53, 0x46];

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

/// The colours of the shipped picture, in picker order: (file stem, name, tag).
pub const SHIPPED: [(&str, &str, &str); 10] = [
    ("advina", "advina", "brown"),
    ("advina-haze", "Haze", "gray"),
    ("advina-ember", "Ember", "orange"),
    ("advina-rose", "Rose", "pink"),
    ("advina-lavender", "Lavender", "purple"),
    ("advina-sage", "Sage", "green"),
    ("advina-glacier", "Glacier", "blue"),
    ("advina-sand", "Sand", "yellow"),
    ("advina-crimson", "Crimson", "red"),
    ("advina-night", "Night", "gray"),
];

/// Ids of the drawn landscapes of older versions, and the colour that
/// replaces each.
fn migrate(id: &str) -> Option<&'static str> {
    Some(match id {
        "haze" => "advina-haze",
        "ember" => "advina-ember",
        "cocoa" => "advina",
        "rose" => "advina-rose",
        "lavender" => "advina-lavender",
        "sage" => "advina-sage",
        "glacier" => "advina-glacier",
        "sand" => "advina-sand",
        "crimson" => "advina-crimson",
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    File(PathBuf),
    /// One flat colour, when no picture can be found.
    Plain([u8; 3]),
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

/// Shipped pictures, one per name (the first folder wins): the colours of
/// the advina picture first, in `SHIPPED` order, then any other.
fn shipped() -> Vec<Wallpaper> {
    let mut out: Vec<Wallpaper> = Vec::new();
    for dir in system_dirs() {
        for path in pictures_in(std::slice::from_ref(&dir)) {
            let mut w = from_file(&path);
            w.id = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
            if let Some(&(_, name, tag)) = SHIPPED.iter().find(|s| s.0 == w.id) {
                w.name = name.into();
                w.tag = tag.into();
            }
            if !out.iter().any(|o| o.id == w.id) {
                out.push(w);
            }
        }
    }
    let rank = |w: &Wallpaper| SHIPPED.iter().position(|s| s.0 == w.id).unwrap_or(SHIPPED.len());
    out.sort_by_key(rank);
    out
}

/// Folders searched for the user's own pictures.
pub fn user_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"));
    vec![data.join("advina/wallpapers"), home.join("Pictures/Wallpapers")]
}

/// Copy a picture of the user's into `~/.local/share/advina/wallpapers` (if
/// it is not already in one of the user's wallpaper folders) and return the
/// id to put in the config: its path.
pub fn import(src: &Path) -> std::io::Result<String> {
    if !is_picture(src) || !src.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a PNG, JPEG or WebP picture"));
    }
    let dirs = user_dirs();
    if dirs.iter().any(|d| src.parent() == Some(d.as_path())) {
        return Ok(src.to_string_lossy().into_owned());
    }
    let dir = &dirs[0];
    std::fs::create_dir_all(dir)?;
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "picture.png".into());
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.clone(), String::new()),
    };
    let size = std::fs::metadata(src)?.len();
    let mut dest = dir.join(&name);
    let mut n = 2;
    while dest.exists() {
        // Already imported: the same file is there.
        if std::fs::metadata(&dest).map(|m| m.len()).ok() == Some(size) {
            return Ok(dest.to_string_lossy().into_owned());
        }
        dest = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    std::fs::copy(src, &dest)?;
    Ok(dest.to_string_lossy().into_owned())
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

/// The shipped pictures, then the user's pictures by name.
pub fn list() -> Vec<Wallpaper> {
    let mut out = shipped();
    let mut files = pictures_in(&user_dirs());
    files.dedup();
    out.extend(files.iter().map(|p| from_file(p)));
    out
}

/// The wallpaper a config value names (unknown ids fall back to the default).
pub fn find(id: &str) -> Wallpaper {
    let id = migrate(id).unwrap_or(id);
    let path = expand_home(id);
    if is_picture(&path) && path.is_file() {
        return from_file(&path);
    }
    let all = shipped();
    if let Some(w) = all.iter().find(|w| w.id == id).or_else(|| all.iter().find(|w| w.id == DEFAULT)) {
        return w.clone();
    }
    all.into_iter().next().unwrap_or_else(|| Wallpaper {
        id: DEFAULT.into(),
        name: "advina".into(),
        tag: "brown".into(),
        source: Source::Plain(FALLBACK_RGB),
    })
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
        Source::Plain(c) => Some(Picture { width, height, rgba: [c[0], c[1], c[2], 255].repeat((width * height) as usize) }),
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
    fn ten_colours_in_order_and_default_exists() {
        // From the source tree, the shipped pictures are found in assets/.
        let all = list();
        let ids: Vec<&str> = all.iter().take(SHIPPED.len()).map(|w| w.id.as_str()).collect();
        assert_eq!(ids, SHIPPED.iter().map(|s| s.0).collect::<Vec<_>>());
        assert_eq!(find("nope").id, DEFAULT);
        assert!(matches!(find(DEFAULT).source, Source::File(_)));
        let rose = find("advina-rose");
        assert_eq!((rose.name.as_str(), rose.tag.as_str()), ("Rose", "pink"));
    }

    #[test]
    fn old_landscape_ids_move_to_a_colour() {
        assert_eq!(find("glacier").id, "advina-glacier");
        assert_eq!(find("cocoa").id, DEFAULT);
    }

    #[test]
    fn import_copies_once() {
        let tmp = std::env::temp_dir().join(format!("advina-wp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("src")).unwrap();
        std::env::set_var("XDG_DATA_HOME", tmp.join("data"));
        let pic = tmp.join("src/my cat.png");
        std::fs::write(&pic, b"not really a png").unwrap();
        let a = import(&pic).unwrap();
        assert!(a.ends_with("advina/wallpapers/my cat.png"), "{a}");
        assert_eq!(import(&pic).unwrap(), a);
        assert_eq!(import(Path::new(&a)).unwrap(), a);
        assert!(import(&tmp.join("src/notes.txt")).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn plain_fallback_renders() {
        let w = Wallpaper { id: DEFAULT.into(), name: String::new(), tag: String::new(), source: Source::Plain(FALLBACK_RGB) };
        let p = render(&w, 4, 3).unwrap();
        assert_eq!(p.rgba.len(), 4 * 3 * 4);
        assert_eq!(&p.rgba[..4], &[0x64, 0x53, 0x46, 255]);
    }

    #[test]
    fn tags_from_colour() {
        assert_eq!(tag_of(&[0x6C, 0x88, 0xA8, 255]), "blue");
        assert_eq!(tag_of(&[0x80, 0x80, 0x80, 255]), "gray");
        assert_eq!(tag_of(&[0x8F, 0xA5, 0x8C, 255]), "green");
    }
}
