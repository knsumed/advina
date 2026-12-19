//! Finding app icons in the icon theme (Mignon pastel by default, see
//! Settings > Misc), then in the themes it builds on, then hicolor.
//!
//! Each theme folder is read once and kept as a name → file table: a
//! lookup is then a few hash-map reads, not hundreds of file checks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const DEFAULT_THEME: &str = "Mignon-pastel";

/// Folders that hold icon themes, the user's first.
pub fn base_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = crate::apps::data_dirs().into_iter().map(|d| d.join("icons")).collect();
    if let Some(h) = std::env::var_os("HOME") {
        v.insert(1.min(v.len()), PathBuf::from(h).join(".icons"));
    }
    v
}

/// Icon themes that are installed (folder names), cursor-only ones left out.
pub fn installed_themes() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for base in base_dirs() {
        let Ok(rd) = std::fs::read_dir(&base) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let dir = e.path();
            let has_index = dir.join("index.theme").exists();
            let only_cursors = dir.join("cursors").exists() && !["scalable", "48x48", "apps", "256x256", "64x64"].iter().any(|d| dir.join(d).exists());
            if has_index && !only_cursors && name != "hicolor" && name != "default" && !v.contains(&name) {
                v.push(name);
            }
        }
    }
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// Cursor themes that are installed.
pub fn installed_cursor_themes() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for base in base_dirs() {
        let Ok(rd) = std::fs::read_dir(&base) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if e.path().join("cursors").is_dir() && name != "default" && !v.contains(&name) {
                v.push(name);
            }
        }
    }
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// The folders of one theme (it can be split over several base folders).
fn theme_dirs(theme: &str) -> Vec<PathBuf> {
    base_dirs().into_iter().map(|b| b.join(theme)).filter(|d| d.is_dir()).collect()
}

/// `Inherits=` of a theme.
fn inherits(theme: &str) -> Vec<String> {
    for d in theme_dirs(theme) {
        if let Ok(t) = std::fs::read_to_string(d.join("index.theme")) {
            if let Some(line) = t.lines().find_map(|l| l.trim().strip_prefix("Inherits=")) {
                return line.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            }
        }
    }
    Vec::new()
}

/// How good a file is for a big, sharp icon: SVG first, then the biggest PNG.
fn rank(path: &Path) -> u32 {
    let svg = path.extension().is_some_and(|e| e == "svg");
    if svg {
        return 10_000;
    }
    // A size folder like 48x48, 48, 48@2x somewhere in the path.
    path.components()
        .filter_map(|c| {
            let s = c.as_os_str().to_string_lossy();
            let s = s.split('@').next().unwrap_or("");
            s.split('x').next().and_then(|n| n.parse::<u32>().ok())
        })
        .max()
        .unwrap_or(1)
}

/// Kinds of icons worth showing for apps and files.
const CONTEXTS: [&str; 6] = ["apps", "places", "devices", "mimetypes", "categories", "status"];

fn index_theme(theme: &str) -> HashMap<String, PathBuf> {
    index_dirs(&theme_dirs(theme))
}

fn index_dirs(dirs: &[PathBuf]) -> HashMap<String, PathBuf> {
    let mut map: HashMap<String, (u32, PathBuf)> = HashMap::new();
    let mut add = |path: PathBuf| {
        let Some(ext) = path.extension().map(|e| e.to_string_lossy().to_string()) else { return };
        if ext != "svg" && ext != "png" {
            return;
        }
        let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().to_string()) else { return };
        let r = rank(&path);
        match map.get(&stem) {
            Some((old, _)) if *old >= r => {}
            _ => {
                map.insert(stem, (r, path));
            }
        }
    };
    for dir in dirs {
        // Layouts: SIZE/CONTEXT (hicolor, Papirus, Mignon) or CONTEXT/SIZE (breeze).
        let Ok(top) = std::fs::read_dir(dir) else { continue };
        for a in top.flatten() {
            let a_path = a.path();
            if !a_path.is_dir() {
                continue;
            }
            let a_name = a.file_name().to_string_lossy().to_string();
            let Ok(mid) = std::fs::read_dir(&a_path) else { continue };
            for b in mid.flatten() {
                let b_path = b.path();
                let b_name = b.file_name().to_string_lossy().to_string();
                let wanted = CONTEXTS.contains(&b_name.as_str()) || CONTEXTS.contains(&a_name.as_str());
                if !wanted || !b_path.is_dir() {
                    continue;
                }
                let Ok(files) = std::fs::read_dir(&b_path) else { continue };
                for f in files.flatten() {
                    add(f.path());
                }
            }
        }
    }
    map.into_iter().map(|(k, (_, p))| (k, p)).collect()
}

type Index = HashMap<String, PathBuf>;

fn indexes() -> &'static Mutex<HashMap<String, std::sync::Arc<Index>>> {
    static I: OnceLock<Mutex<HashMap<String, std::sync::Arc<Index>>>> = OnceLock::new();
    I.get_or_init(Default::default)
}

fn theme_index(theme: &str) -> std::sync::Arc<Index> {
    if let Some(i) = indexes().lock().unwrap().get(theme) {
        return i.clone();
    }
    let i = std::sync::Arc::new(index_theme(theme));
    indexes().lock().unwrap().insert(theme.to_string(), i.clone());
    i
}

/// The theme chain: the chosen theme, what it builds on, then common ones.
fn chain() -> Vec<String> {
    static CHAIN: OnceLock<Vec<String>> = OnceLock::new();
    CHAIN
        .get_or_init(|| {
            let chosen = crate::theme::Config::load().icon_theme;
            let chosen = if chosen.trim().is_empty() { DEFAULT_THEME.to_string() } else { chosen };
            let mut v = vec![chosen.clone()];
            for t in inherits(&chosen) {
                if !v.contains(&t) {
                    v.push(t);
                }
            }
            for t in ["hicolor", "Adwaita", "breeze", "Papirus"] {
                if !v.iter().any(|x| x == t) {
                    v.push(t.to_string());
                }
            }
            v
        })
        .clone()
}

/// The file for an icon name (or a path, which is checked), if any.
pub fn lookup(name: &str) -> Option<PathBuf> {
    let name = name.trim().strip_prefix("file://").unwrap_or(name.trim());
    if name.is_empty() {
        return None;
    }
    let p = Path::new(name);
    if p.is_absolute() {
        return p.exists().then(|| p.to_path_buf());
    }
    // Some .desktop files write the extension.
    let name = name.strip_suffix(".svg").or_else(|| name.strip_suffix(".png")).unwrap_or(name);
    for theme in chain() {
        if let Some(f) = theme_index(&theme).get(name) {
            return Some(f.clone());
        }
    }
    for dir in crate::apps::data_dirs() {
        for ext in ["svg", "png"] {
            let f = dir.join(format!("pixmaps/{name}.{ext}"));
            if f.exists() {
                return Some(f);
            }
        }
    }
    None
}

/// The icon of an app: its `Icon=`, else its id or name as an icon name.
pub fn for_app(app: &crate::apps::App) -> Option<PathBuf> {
    lookup(&app.icon).or_else(|| lookup(&app.id)).or_else(|| lookup(&app.name.to_lowercase().replace(' ', "-")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_beats_any_png() {
        assert!(rank(Path::new("/i/scalable/apps/a.svg")) > rank(Path::new("/i/512x512/apps/a.png")));
        assert!(rank(Path::new("/i/256x256/apps/a.png")) > rank(Path::new("/i/48x48/apps/a.png")));
        assert!(rank(Path::new("/i/apps/64/a.png")) > rank(Path::new("/i/apps/48/a.png")));
    }

    #[test]
    fn a_theme_folder_is_indexed() {
        let t = std::env::temp_dir().join(format!("advina-icons-{}", std::process::id()));
        std::fs::create_dir_all(t.join("48x48/apps")).unwrap();
        std::fs::create_dir_all(t.join("scalable/apps")).unwrap();
        std::fs::create_dir_all(t.join("apps/64")).unwrap();
        std::fs::write(t.join("48x48/apps/firefox.png"), b"x").unwrap();
        std::fs::write(t.join("scalable/apps/firefox.svg"), b"x").unwrap();
        std::fs::write(t.join("apps/64/steam.png"), b"x").unwrap();
        let map = index_dirs(&[t.clone()]);
        assert!(map["firefox"].ends_with("scalable/apps/firefox.svg"));
        assert!(map["steam"].ends_with("apps/64/steam.png"));
        let _ = std::fs::remove_dir_all(&t);
    }
}
