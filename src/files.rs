//! What the Files app does to the disk: list folders, the user's places
//! (Documents, Downloads…), copy, move, rename, new folder and the trash
//! (the freedesktop.org trash, shared with other desktops).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    /// Bytes (files), or number of items inside (folders, if readable).
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Image,
    Video,
    Audio,
    Text,
    Code,
    Pdf,
    Document,
    Sheet,
    Slides,
    Archive,
    Program,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Modified,
    Size,
    Kind,
}

pub fn kind_of(name: &str, is_dir: bool) -> Kind {
    if is_dir {
        return Kind::Folder;
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "avif" | "heic" | "tif" | "tiff" | "ico" => Kind::Image,
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "m4v" | "wmv" | "flv" => Kind::Video,
        "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" | "aac" | "wma" => Kind::Audio,
        "txt" | "md" | "log" | "csv" | "ini" | "conf" | "cfg" => Kind::Text,
        "rs" | "py" | "js" | "ts" | "c" | "h" | "cpp" | "hpp" | "java" | "go" | "rb" | "sh" | "html" | "css" | "json" | "toml"
        | "yaml" | "yml" | "xml" | "lua" | "php" | "kt" | "swift" => Kind::Code,
        "pdf" => Kind::Pdf,
        "doc" | "docx" | "odt" | "rtf" => Kind::Document,
        "xls" | "xlsx" | "ods" => Kind::Sheet,
        "ppt" | "pptx" | "odp" => Kind::Slides,
        "zip" | "tar" | "gz" | "xz" | "bz2" | "zst" | "7z" | "rar" | "tgz" | "deb" | "rpm" => Kind::Archive,
        "appimage" | "exe" | "msi" | "flatpakref" => Kind::Program,
        _ => Kind::Other,
    }
}

/// Pictures the app can show as a preview.
pub fn can_preview(e: &Entry) -> bool {
    let ext = e.name.rsplit_once('.').map(|(_, x)| x.to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp") && e.size < 25_000_000
}

pub fn is_hidden(name: &str) -> bool {
    name.starts_with('.') || name.ends_with('~')
}

pub fn list(dir: &Path, show_hidden: bool, sort: Sort, reverse: bool) -> io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for item in fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().to_string();
        if !show_hidden && is_hidden(&name) {
            continue;
        }
        let path = item.path();
        // Follow links, so a link to a folder opens like one.
        let meta = fs::metadata(&path).or_else(|_| item.metadata());
        let (is_dir, size, modified) = match &meta {
            Ok(m) if m.is_dir() => (true, fs::read_dir(&path).map(|r| r.count() as u64).unwrap_or(0), m.modified().ok()),
            Ok(m) => (false, m.len(), m.modified().ok()),
            Err(_) => (false, 0, None),
        };
        out.push(Entry { kind: kind_of(&name, is_dir), name, path, is_dir, size, modified });
    }
    sort_entries(&mut out, sort, reverse);
    Ok(out)
}

/// Folders first, then by the chosen order ("file2" before "file10").
pub fn sort_entries(v: &mut [Entry], sort: Sort, reverse: bool) {
    v.sort_by(|a, b| {
        let dirs = b.is_dir.cmp(&a.is_dir);
        if dirs != std::cmp::Ordering::Equal {
            return dirs;
        }
        let o = match sort {
            Sort::Name => natural_cmp(&a.name, &b.name),
            Sort::Modified => b.modified.cmp(&a.modified),
            Sort::Size => b.size.cmp(&a.size),
            Sort::Kind => (a.kind as u8).cmp(&(b.kind as u8)).then_with(|| natural_cmp(&a.name, &b.name)),
        };
        if reverse { o.reverse() } else { o }
    });
}

/// Case-insensitive, with numbers compared as numbers.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut n = String::new();
                while let Some(c) = x.peek().copied().filter(|c| c.is_ascii_digit()) {
                    n.push(c);
                    x.next();
                }
                let mut m = String::new();
                while let Some(d) = y.peek().copied().filter(|d| d.is_ascii_digit()) {
                    m.push(d);
                    y.next();
                }
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let o = n.len().cmp(&m.len()).then(n.cmp(m));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                if c != d {
                    return c.cmp(&d);
                }
                x.next();
                y.next();
            }
        }
    }
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else if v < 10.0 {
        format!("{v:.1} {}", UNITS[u])
    } else {
        format!("{v:.0} {}", UNITS[u])
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// The user's folders from ~/.config/user-dirs.dirs (localized names),
/// with the usual English names when that file says nothing.
pub fn places() -> Vec<(&'static str, PathBuf)> {
    let home = home();
    let text = fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    let read = |key: &str, default: &str| -> PathBuf {
        parse_user_dir(&text, key, &home).unwrap_or_else(|| home.join(default))
    };
    vec![
        ("Home", home.clone()),
        ("Desktop", read("XDG_DESKTOP_DIR", "Desktop")),
        ("Documents", read("XDG_DOCUMENTS_DIR", "Documents")),
        ("Downloads", read("XDG_DOWNLOAD_DIR", "Downloads")),
        ("Pictures", read("XDG_PICTURES_DIR", "Pictures")),
        ("Music", read("XDG_MUSIC_DIR", "Music")),
        ("Videos", read("XDG_VIDEOS_DIR", "Videos")),
    ]
}

/// `XDG_DOWNLOAD_DIR="$HOME/Téléchargements"` → /home/ana/Téléchargements.
pub fn parse_user_dir(text: &str, key: &str, home: &Path) -> Option<PathBuf> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(key).and_then(|r| r.strip_prefix('=')) {
            let v = rest.trim().trim_matches('"');
            let p = if let Some(r) = v.strip_prefix("$HOME") { home.join(r.trim_start_matches('/')) } else { PathBuf::from(v) };
            // "$HOME/" alone means the folder is not set.
            if p == home {
                return None;
            }
            return Some(p);
        }
    }
    None
}

/// "photo.jpg" taken → "photo (2).jpg", "photo (3).jpg"…
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| fs::symlink_metadata(p).is_err())
        .unwrap()
}

/// Names a file may not have.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    let t = name.trim();
    if t.is_empty() {
        return Err("The name is empty");
    }
    if t == "." || t == ".." {
        return Err("This name is reserved");
    }
    if t.contains('/') || t.contains('\0') {
        return Err("A name cannot contain “/”");
    }
    if t.len() > 255 {
        return Err("The name is too long");
    }
    Ok(())
}

pub fn new_folder(dir: &Path, name: &str) -> io::Result<PathBuf> {
    check_name(name).map_err(io::Error::other)?;
    let p = dir.join(name.trim());
    fs::create_dir(&p)?;
    Ok(p)
}

pub fn rename(path: &Path, name: &str) -> io::Result<PathBuf> {
    check_name(name).map_err(io::Error::other)?;
    let to = path.parent().unwrap_or(Path::new("/")).join(name.trim());
    if to == path {
        return Ok(to);
    }
    if fs::symlink_metadata(&to).is_ok() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Something with this name is already here"));
    }
    fs::rename(path, &to)?;
    Ok(to)
}

fn copy_rec(from: &Path, to: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(from)?;
        std::os::unix::fs::symlink(target, to)?;
    } else if meta.is_dir() {
        fs::create_dir(to)?;
        for item in fs::read_dir(from)? {
            let item = item?;
            copy_rec(&item.path(), &to.join(item.file_name()))?;
        }
        fs::set_permissions(to, meta.permissions())?;
    } else {
        fs::copy(from, to)?;
    }
    Ok(())
}

/// Copy into `dir`; a name already there gets " (2)".
pub fn copy_into(from: &Path, dir: &Path) -> io::Result<PathBuf> {
    let name = from.file_name().ok_or_else(|| io::Error::other("no name"))?.to_string_lossy().to_string();
    if dir.starts_with(from) {
        return Err(io::Error::other("A folder cannot go inside itself"));
    }
    let to = free_name(dir, &name);
    copy_rec(from, &to)?;
    Ok(to)
}

/// Move into `dir` (rename when on the same disk, else copy then delete).
pub fn move_into(from: &Path, dir: &Path) -> io::Result<PathBuf> {
    let name = from.file_name().ok_or_else(|| io::Error::other("no name"))?.to_string_lossy().to_string();
    if from.parent() == Some(dir) {
        return Ok(from.to_path_buf());
    }
    if dir.starts_with(from) {
        return Err(io::Error::other("A folder cannot go inside itself"));
    }
    let to = free_name(dir, &name);
    match fs::rename(from, &to) {
        Ok(()) => Ok(to),
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            copy_rec(from, &to)?;
            remove(from)?;
            Ok(to)
        }
        Err(e) => Err(e),
    }
}

fn remove(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

// ---------- trash (freedesktop.org Trash spec, home trash)

pub fn trash_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"))
        .join("Trash")
}

fn encode_path(p: &Path) -> String {
    let mut out = String::new();
    for b in p.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode_path(s: &str) -> PathBuf {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    PathBuf::from(String::from_utf8_lossy(&out).to_string())
}

/// Put a file or folder in the trash; returns its place there.
pub fn trash(path: &Path) -> io::Result<PathBuf> {
    let base = trash_dir();
    let files = base.join("files");
    let info = base.join("info");
    fs::create_dir_all(&files)?;
    fs::create_dir_all(&info)?;
    let abs = fs::canonicalize(path.parent().unwrap_or(Path::new("/")))?.join(path.file_name().unwrap_or_default());
    let name = abs.file_name().unwrap_or_default().to_string_lossy().to_string();
    // The .trashinfo name is reserved first, so two trashings never clash.
    let mut target = free_name(&files, &name);
    let mut info_file;
    loop {
        let tname = target.file_name().unwrap().to_string_lossy().to_string();
        info_file = info.join(format!("{tname}.trashinfo"));
        match fs::OpenOptions::new().write(true).create_new(true).open(&info_file) {
            Ok(mut f) => {
                use std::io::Write;
                let date = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
                write!(f, "[Trash Info]\nPath={}\nDeletionDate={date}\n", encode_path(&abs))?;
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                target = free_name(&files, &format!("{tname}_"));
            }
            Err(e) => return Err(e),
        }
    }
    match move_into_exact(&abs, &target) {
        Ok(()) => Ok(target),
        Err(e) => {
            let _ = fs::remove_file(&info_file);
            Err(e)
        }
    }
}

fn move_into_exact(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            copy_rec(from, to)?;
            remove(from)
        }
        Err(e) => Err(e),
    }
}

/// Where a trashed item came from.
pub fn trash_origin(trashed: &Path) -> Option<PathBuf> {
    let name = trashed.file_name()?.to_string_lossy().to_string();
    let text = fs::read_to_string(trash_dir().join("info").join(format!("{name}.trashinfo"))).ok()?;
    text.lines().find_map(|l| l.strip_prefix("Path=")).map(decode_path)
}

/// Put a trashed item back where it was (with " (2)" if that name is taken).
pub fn restore(trashed: &Path) -> io::Result<PathBuf> {
    let origin = trash_origin(trashed).ok_or_else(|| io::Error::other("Its original place is unknown"))?;
    let dir = origin.parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(dir)?;
    let name = origin.file_name().unwrap_or_default().to_string_lossy().to_string();
    let to = free_name(dir, &name);
    move_into_exact(trashed, &to)?;
    let tname = trashed.file_name().unwrap_or_default().to_string_lossy().to_string();
    let _ = fs::remove_file(trash_dir().join("info").join(format!("{tname}.trashinfo")));
    Ok(to)
}

/// Delete for good (only used inside the trash).
pub fn delete_forever(trashed: &Path) -> io::Result<()> {
    remove(trashed)?;
    if let Some(name) = trashed.file_name() {
        let _ = fs::remove_file(trash_dir().join("info").join(format!("{}.trashinfo", name.to_string_lossy())));
    }
    Ok(())
}

pub fn empty_trash() -> io::Result<()> {
    let base = trash_dir();
    for sub in ["files", "info"] {
        let d = base.join(sub);
        if d.exists() {
            fs::remove_dir_all(&d)?;
            fs::create_dir_all(&d)?;
        }
    }
    Ok(())
}

pub fn in_trash(path: &Path) -> bool {
    path.starts_with(trash_dir().join("files"))
}

/// Free and total space of the disk holding `path`.
pub fn disk_space(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // Safety: a valid C string and a zeroed struct to fill.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let bs = s.f_frsize as u64;
    Some((s.f_bavail as u64 * bs, s.f_blocks as u64 * bs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("advina-files-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn natural_order_and_folders_first() {
        let d = tmp("sort");
        for f in ["file10.txt", "file2.txt", "B.txt", "a.txt", ".hidden"] {
            fs::write(d.join(f), "x").unwrap();
        }
        fs::create_dir(d.join("zfolder")).unwrap();
        let names: Vec<String> = list(&d, false, Sort::Name, false).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["zfolder", "a.txt", "B.txt", "file2.txt", "file10.txt"]);
        assert_eq!(list(&d, true, Sort::Name, false).unwrap().len(), 6);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1_500), "1.5 KB");
        assert_eq!(human_size(42_000_000), "42 MB");
    }

    #[test]
    fn user_dirs_are_parsed() {
        let text = "XDG_DOWNLOAD_DIR=\"$HOME/Téléchargements\"\nXDG_DESKTOP_DIR=\"$HOME/\"\n";
        let home = Path::new("/home/ana");
        assert_eq!(parse_user_dir(text, "XDG_DOWNLOAD_DIR", home), Some(PathBuf::from("/home/ana/Téléchargements")));
        assert_eq!(parse_user_dir(text, "XDG_DESKTOP_DIR", home), None);
        assert_eq!(parse_user_dir(text, "XDG_MUSIC_DIR", home), None);
    }

    #[test]
    fn free_names_and_checks() {
        let d = tmp("names");
        fs::write(d.join("photo.jpg"), "x").unwrap();
        assert_eq!(free_name(&d, "photo.jpg"), d.join("photo (2).jpg"));
        assert_eq!(free_name(&d, "new.jpg"), d.join("new.jpg"));
        assert!(check_name("a/b").is_err());
        assert!(check_name("  ").is_err());
        assert!(check_name("ok name").is_ok());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn copy_move_rename() {
        let d = tmp("ops");
        let src = d.join("src");
        fs::create_dir_all(src.join("inner")).unwrap();
        fs::write(src.join("inner/f.txt"), "hello").unwrap();
        let dst = d.join("dst");
        fs::create_dir(&dst).unwrap();
        let c = copy_into(&src, &dst).unwrap();
        assert_eq!(fs::read_to_string(c.join("inner/f.txt")).unwrap(), "hello");
        let c2 = copy_into(&src, &dst).unwrap();
        assert_eq!(c2, dst.join("src (2)"));
        assert!(copy_into(&src, &src.join("inner")).is_err(), "not into itself");
        let m = move_into(&c2, &d).unwrap();
        assert!(m.exists() && !c2.exists());
        let r = rename(&m, "renamed").unwrap();
        assert_eq!(r, d.join("renamed"));
        assert!(rename(&r, "dst").is_err(), "name taken");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn trash_and_restore() {
        let d = tmp("trash");
        let data = d.join("data");
        std::env::set_var("XDG_DATA_HOME", &data);
        let f = d.join("note 1.txt");
        fs::write(&f, "x").unwrap();
        let t = trash(&f).unwrap();
        assert!(!f.exists() && t.exists() && in_trash(&t));
        assert_eq!(trash_origin(&t), Some(f.clone()));
        // Same name trashed twice gets its own place.
        fs::write(&f, "y").unwrap();
        let t2 = trash(&f).unwrap();
        assert_ne!(t, t2);
        let back = restore(&t).unwrap();
        assert_eq!(back, f);
        assert_eq!(fs::read_to_string(&f).unwrap(), "x");
        delete_forever(&t2).unwrap();
        assert!(!t2.exists());
        std::env::remove_var("XDG_DATA_HOME");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of("a.JPG", false), Kind::Image);
        assert_eq!(kind_of("x", true), Kind::Folder);
        assert_eq!(kind_of("Makefile", false), Kind::Other);
        assert_eq!(kind_of("archive.tar.gz", false), Kind::Archive);
    }
}
