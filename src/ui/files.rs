//! Files: browse folders, open, copy, move, rename and trash files, with the
//! advina look (same colours, rounded cards and pills as Settings and Store).

use super::{icon, pill};
use crate::files::{self, Entry, Kind, Sort};
use crate::theme::{Config, Palette};
use iced::keyboard::{key::Named, Key, Modifiers};
use iced::widget::{button, column, container, image, mouse_area, opaque, pin, row, scrollable, stack, text, text_input, Space};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Font, Length, Point, Size, Subscription, Task, Theme};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const SIDEBAR: f32 = 220.0;
const TILE: f32 = 116.0;
const GAP: f32 = 10.0;
const PAD: f32 = 20.0;
const DIALOG_INPUT: &str = "files-dialog";
const SEARCH_INPUT: &str = "files-search";

mod glyph {
    pub const FOLDER: &str = "M3 6.5A1.5 1.5 0 0 1 4.5 5H9l2 2.5h8.5A1.5 1.5 0 0 1 21 9v9.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5z";
    pub const NEW_FOLDER: &str = "M3 6.5A1.5 1.5 0 0 1 4.5 5H9l2 2.5h8.5A1.5 1.5 0 0 1 21 9v9.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5zM12 11v6M9 14h6";
    pub const FILE: &str = "M6 3h8l4 4v14H6zM14 3v4h4";
    pub const TEXT: &str = "M6 3h8l4 4v14H6zM14 3v4h4M9 12h6M9 16h6";
    pub const PDF: &str = "M6 3h8l4 4v14H6zM14 3v4h4M9 13h2.5a1.5 1.5 0 0 1 0 3H9v-3zM9 16v2";
    pub const IMAGE: &str = "M4 5h16v14H4zM4 16l5-5 4 4 2-2 5 5M15.5 9h.01";
    pub const VIDEO: &str = "M4 6h12v12H4zM16 10l5-3v10l-5-3";
    pub const CODE: &str = "M8 8l-4 4 4 4M16 8l4 4-4 4M13.5 6l-3 12";
    pub const ARCHIVE: &str = "M4 8h16v12H4zM3 4h18v4H3zM10 12h4";
    pub const SHEET: &str = "M4 4h16v16H4zM4 10h16M4 15h16M10 4v16";
    pub const SLIDES: &str = "M3 4h18v12H3zM12 16v4M8 20h8";
    pub const PROGRAM: &str = "M4 5h16v14H4zM7 10l3 2-3 2M12 15h5";
    pub const HOME: &str = "M3 11l9-7 9 7M5 9.5V20h14V9.5M10 20v-6h4v6";
    pub const DESKTOP: &str = "M3 4h18v12H3zM8 20h8M12 16v4";
    pub const DOWNLOADS: &str = "M12 4v11M7 10l5 5 5-5M5 20h14";
    pub const COMPUTER: &str = "M5 5h14v10H5zM2 19h20";
    pub const TRASH: &str = "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6";
    pub const BACK: &str = "M15 5l-7 7 7 7";
    pub const FORWARD: &str = "M9 5l7 7-7 7";
    pub const UP: &str = "M12 19V5M5 12l7-7 7 7";
    pub const GRID: &str = "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z";
    pub const LIST: &str = "M4 6h16M4 12h16M4 18h16";
    pub const COPY: &str = "M8 8h12v12H8zM16 8V4H4v12h4";
    pub const CUT: &str = "M6 4l12 14M18 4L6 18M6 18a2 2 0 1 0 0 .01M18 18a2 2 0 1 0 0 .01";
    pub const PASTE: &str = "M9 4h6v3H9zM7 5.5H5v15h14v-15h-2";
    pub const RENAME: &str = "M4 20h4L19 9l-4-4L4 16zM13 7l4 4";
    pub const OPEN: &str = "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6";
    pub const RESTORE: &str = "M4 11a8 8 0 1 1 2.3 5.7M4 4v7h7";
    pub const TERMINAL: &str = "M4 5h16v14H4zM7 10l3 2-3 2M12 15h5";
    pub const EYE: &str = "M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6a3 3 0 1 0 0-6z";
    pub const SORT: &str = "M7 4v16M3 16l4 4 4-4M17 20V4M13 8l4-4 4 4";
    pub const LINK: &str = "M10 14a4 4 0 0 0 6 0l3-3a4 4 0 0 0-6-6l-1 1M14 10a4 4 0 0 0-6 0l-3 3a4 4 0 0 0 6 6l1-1";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Open,
    Copy,
    Cut,
    Paste,
    Rename,
    NewFolder,
    Trash,
    Restore,
    DeleteForever,
    EmptyTrash,
    Terminal,
    Hidden,
    CopyPath,
    SelectAll,
    Sort(Sort),
    View,
}

#[derive(Debug, Clone)]
enum Ask {
    NewFolder,
    Rename(PathBuf),
    /// Yes / no for something that cannot be undone.
    Confirm(Act, String),
}

struct Dialog {
    ask: Ask,
    value: String,
    error: Option<String>,
}

struct Menu {
    at: Point,
    /// Opened on an item (else on the empty space).
    on_item: bool,
}

struct Files {
    p: Palette,
    places: Vec<(&'static str, PathBuf)>,
    cwd: PathBuf,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    entries: Vec<Entry>,
    /// Why the folder could not be read.
    unreadable: Option<String>,
    stamp: Option<SystemTime>,
    selected: Vec<PathBuf>,
    anchor: Option<usize>,
    hover: Option<usize>,
    grid: bool,
    hidden: bool,
    sort: Sort,
    reverse: bool,
    query: String,
    clip: Option<(Vec<PathBuf>, bool)>,
    menu: Option<Menu>,
    pointer: Point,
    dialog: Option<Dialog>,
    toast: Option<(String, bool)>,
    /// Seconds the note has been shown.
    toast_age: u32,
    busy: Option<String>,
    thumbs: HashMap<PathBuf, image::Handle>,
    mods: Modifiers,
    width: f32,
    height: f32,
    ticks: u32,
    /// Opened to choose a picture (`advina files --pick-image`): only folders
    /// and pictures show, and the chosen path is printed.
    pick: bool,
}

#[derive(Debug, Clone)]
enum Msg {
    Go(PathBuf),
    Back,
    Forward,
    Up,
    Click(usize),
    Open(usize),
    ClickEmpty,
    Context(Option<usize>),
    Hover(Option<usize>),
    Pointer(Point),
    CloseMenu,
    Act(Act),
    Query(String),
    DialogInput(String),
    DialogOk,
    DialogCancel,
    /// A job finished: what to say, and what to select.
    Done(Result<(String, Vec<PathBuf>), String>),
    Key(iced::keyboard::Event),
    Resized(Size),
    Dismiss,
    /// Pick mode: use the selected picture, or give up.
    Choose,
    Cancel,
    Tick,
}

/// Run slow work (copying a big folder) on its own thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.ok()
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn open_path(path: &Path) {
    let _ = std::process::Command::new("xdg-open")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

fn terminal_in(dir: &Path) {
    let _ = std::process::Command::new("sh")
        .args(["-c", "${ADVINA_TERMINAL:-advina terminal} &"])
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// "Today 14:32", "12 Mar", "12 Mar 2024".
fn when(t: Option<SystemTime>) -> String {
    let Some(t) = t else { return String::new() };
    let t: chrono::DateTime<chrono::Local> = t.into();
    let now = chrono::Local::now();
    if t.date_naive() == now.date_naive() {
        t.format("Today %H:%M").to_string()
    } else if t.format("%Y").to_string() == now.format("%Y").to_string() {
        t.format("%-d %b").to_string()
    } else {
        t.format("%-d %b %Y").to_string()
    }
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

/// A long name on two lines of `per` characters.
fn two_lines(s: &str, per: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= per {
        return s.to_string();
    }
    let first: String = chars[..per].iter().collect();
    let rest: String = chars[per..].iter().collect();
    format!("{first}\n{}", short(&rest, per))
}

fn kind_glyph(k: Kind) -> &'static str {
    match k {
        Kind::Folder => glyph::FOLDER,
        Kind::Image => glyph::IMAGE,
        Kind::Video => glyph::VIDEO,
        Kind::Audio => super::icon::MUSIC,
        Kind::Text | Kind::Document => glyph::TEXT,
        Kind::Code => glyph::CODE,
        Kind::Pdf => glyph::PDF,
        Kind::Sheet => glyph::SHEET,
        Kind::Slides => glyph::SLIDES,
        Kind::Archive => glyph::ARCHIVE,
        Kind::Program => glyph::PROGRAM,
        Kind::Other => glyph::FILE,
    }
}

/// Soft colours per kind; folders take the accent.
fn kind_color(p: Palette, k: Kind) -> Color {
    let c = |h: &str| crate::theme::hex(h);
    match k {
        Kind::Folder => p.accent,
        Kind::Image => c("#9CC3E6"),
        Kind::Video => c("#E6A3C8"),
        Kind::Audio => c("#C7B3F0"),
        Kind::Code => c("#A6D9B5"),
        Kind::Pdf => c("#E8A09A"),
        Kind::Sheet => c("#A6D9B5"),
        Kind::Slides => c("#F0C48A"),
        Kind::Archive => c("#D9C29C"),
        Kind::Program => c("#F0C48A"),
        _ => p.muted,
    }
}

fn place_glyph(name: &str) -> &'static str {
    match name {
        "Home" => glyph::HOME,
        "Desktop" => glyph::DESKTOP,
        "Documents" => glyph::TEXT,
        "Downloads" => glyph::DOWNLOADS,
        "Pictures" => glyph::IMAGE,
        "Music" => super::icon::MUSIC,
        "Videos" => glyph::VIDEO,
        _ => glyph::FOLDER,
    }
}

impl Files {
    fn new(start: PathBuf, pick: bool) -> (Self, Task<Msg>) {
        let cfg = Config::load();
        let mut s = Files {
            p: Palette::from_config(&cfg),
            places: files::places(),
            cwd: start.clone(),
            back: Vec::new(),
            forward: Vec::new(),
            entries: Vec::new(),
            unreadable: None,
            stamp: None,
            selected: Vec::new(),
            anchor: None,
            hover: None,
            grid: true,
            hidden: false,
            sort: Sort::Name,
            reverse: false,
            query: String::new(),
            clip: None,
            menu: None,
            pointer: Point::ORIGIN,
            dialog: None,
            toast: None,
            toast_age: 0,
            busy: None,
            thumbs: HashMap::new(),
            mods: Modifiers::empty(),
            width: 1000.0,
            height: 660.0,
            ticks: 0,
            pick,
        };
        s.load();
        (s, Task::none())
    }

    /// The folder above, except out of the trash.
    fn parent(&self) -> Option<PathBuf> {
        if self.cwd == files::trash_dir().join("files") {
            return None;
        }
        self.cwd.parent().map(Path::to_path_buf)
    }

    fn in_trash(&self) -> bool {
        files::in_trash(&self.cwd)
    }

    /// Read the folder again, keeping the selection that still exists.
    fn load(&mut self) {
        self.stamp = mtime(&self.cwd);
        match files::list(&self.cwd, self.hidden, self.sort, self.reverse) {
            Ok(v) => {
                self.entries = v;
                self.unreadable = None;
            }
            Err(e) => {
                self.entries.clear();
                self.unreadable = Some(match e.kind() {
                    std::io::ErrorKind::PermissionDenied => "You are not allowed to look inside this folder.".into(),
                    std::io::ErrorKind::NotFound => "This folder does not exist any more.".into(),
                    _ => e.to_string(),
                });
            }
        }
        let paths: Vec<PathBuf> = self.entries.iter().map(|e| e.path.clone()).collect();
        self.selected.retain(|p| paths.contains(p));
        self.hover = None;
        for e in &self.entries {
            if files::can_preview(e) && !self.thumbs.contains_key(&e.path) {
                self.thumbs.insert(e.path.clone(), image::Handle::from_path(&e.path));
            }
        }
        if self.thumbs.len() > 600 {
            self.thumbs.retain(|p, _| paths.contains(p));
        }
    }

    fn go(&mut self, dir: PathBuf) {
        if dir == self.cwd {
            return;
        }
        let old = std::mem::replace(&mut self.cwd, dir);
        self.back.push(old);
        self.forward.clear();
        self.enter();
    }

    fn enter(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.query.clear();
        self.menu = None;
        self.load();
    }

    /// What is shown: the folder, filtered by the search words.
    fn visible(&self) -> Vec<&Entry> {
        let q = self.query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q))
            .filter(|e| !self.pick || e.is_dir || files::can_preview(e))
            .collect()
    }

    fn is_selected(&self, p: &Path) -> bool {
        self.selected.iter().any(|s| s == p)
    }

    fn select_only(&mut self, i: usize) {
        if let Some(e) = self.visible().get(i) {
            let p = e.path.clone();
            self.selected = vec![p];
            self.anchor = Some(i);
        }
    }

    /// The picture chosen in pick mode: one selected picture.
    fn picked(&self) -> Option<PathBuf> {
        let [one] = self.selected.as_slice() else { return None };
        self.entries.iter().find(|e| &e.path == one && !e.is_dir && files::can_preview(e)).map(|e| e.path.clone())
    }

    /// Print the chosen picture for whoever asked, and close.
    fn choose(&self) -> Task<Msg> {
        match self.picked() {
            Some(p) => {
                println!("{}", p.display());
                iced::exit()
            }
            None => Task::none(),
        }
    }

    fn open_entry(&mut self, path: PathBuf, is_dir: bool) {
        if is_dir {
            self.go(path);
        } else if self.in_trash() {
            self.toast = Some(("Restore it first to open it.".into(), false));
        } else {
            open_path(&path);
        }
    }

    fn columns(&self) -> usize {
        let w = self.width - SIDEBAR - 2.0 * PAD - 14.0;
        (((w + GAP) / (TILE + GAP)).floor() as usize).max(1)
    }

    /// Ask, with the name field ready to type in.
    fn ask(&mut self, ask: Ask, value: String) -> Task<Msg> {
        self.menu = None;
        self.dialog = Some(Dialog { ask, value, error: None });
        Task::batch([iced::widget::operation::focus(DIALOG_INPUT), iced::widget::operation::select_all(DIALOG_INPUT)])
    }

    /// Copy or move on a thread, then say how it went.
    fn work(&mut self, label: &str, job: impl FnOnce() -> Result<(String, Vec<PathBuf>), String> + Send + 'static) -> Task<Msg> {
        self.busy = Some(label.into());
        self.menu = None;
        Task::perform(blocking(job), |r| Msg::Done(r.unwrap_or_else(|| Err("stopped".into()))))
    }

    fn act(&mut self, a: Act) -> Task<Msg> {
        self.menu = None;
        let sel = self.selected.clone();
        let count = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
        match a {
            Act::Open if self.pick && self.picked().is_some() => return self.choose(),
            Act::Open => {
                if let Some(p) = sel.first() {
                    let is_dir = p.is_dir();
                    if sel.len() == 1 || is_dir {
                        self.open_entry(p.clone(), is_dir);
                    } else {
                        for p in &sel {
                            open_path(p);
                        }
                    }
                }
            }
            Act::Copy | Act::Cut => {
                if !sel.is_empty() {
                    let cut = a == Act::Cut;
                    let n = sel.len();
                    let text = sel.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join("\n");
                    self.clip = Some((sel, cut));
                    self.toast = Some((format!("{} {}. Paste them in another folder.", count(n, "item"), if cut { "cut" } else { "copied" }), false));
                    return iced::clipboard::write(text);
                }
            }
            Act::Paste => {
                if self.in_trash() || self.busy.is_some() {
                    return Task::none();
                }
                if let Some((paths, cut)) = self.clip.clone() {
                    if cut {
                        self.clip = None;
                    }
                    let dir = self.cwd.clone();
                    return self.work(if cut { "Moving…" } else { "Copying…" }, move || {
                        let mut made = Vec::new();
                        for p in &paths {
                            let r = if cut { files::move_into(p, &dir) } else { files::copy_into(p, &dir) };
                            match r {
                                Ok(to) => made.push(to),
                                Err(e) => return Err(format!("{}: {e}", p.file_name().unwrap_or_default().to_string_lossy())),
                            }
                        }
                        let done = made.len();
                        Ok((format!("{} {}.", if done == 1 { "1 item".to_string() } else { format!("{done} items") }, if cut { "moved" } else { "pasted" }), made))
                    });
                }
            }
            Act::Rename => {
                if let Some(p) = sel.first().cloned() {
                    if !self.in_trash() {
                        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                        return self.ask(Ask::Rename(p), name);
                    }
                }
            }
            Act::NewFolder => {
                if !self.in_trash() {
                    let name = files::free_name(&self.cwd, "New folder").file_name().unwrap_or_default().to_string_lossy().to_string();
                    return self.ask(Ask::NewFolder, name);
                }
            }
            Act::Trash => {
                if sel.is_empty() {
                    return Task::none();
                }
                if self.in_trash() {
                    return self.act(Act::DeleteForever);
                }
                let n = sel.len();
                return self.work("Moving to the trash…", move || {
                    for p in &sel {
                        files::trash(p).map_err(|e| format!("{}: {e}", p.file_name().unwrap_or_default().to_string_lossy()))?;
                    }
                    Ok((format!("{} moved to the trash. Find it in Trash to put it back.", if n == 1 { "1 item".to_string() } else { format!("{n} items") }), Vec::new()))
                });
            }
            Act::Restore => {
                if sel.is_empty() {
                    return Task::none();
                }
                return self.work("Restoring…", move || {
                    for p in &sel {
                        files::restore(p).map_err(|e| format!("{}: {e}", p.file_name().unwrap_or_default().to_string_lossy()))?;
                    }
                    Ok(("Put back where it was.".into(), Vec::new()))
                });
            }
            Act::DeleteForever => {
                if sel.is_empty() {
                    return Task::none();
                }
                let what = if sel.len() == 1 {
                    format!("“{}”", sel[0].file_name().unwrap_or_default().to_string_lossy())
                } else {
                    format!("these {} items", sel.len())
                };
                self.menu = None;
                self.dialog = Some(Dialog { ask: Ask::Confirm(Act::DeleteForever, format!("Delete {what} for good? This cannot be undone.")), value: String::new(), error: None });
            }
            Act::EmptyTrash => {
                self.dialog = Some(Dialog {
                    ask: Ask::Confirm(Act::EmptyTrash, "Empty the trash? Everything in it is deleted for good.".into()),
                    value: String::new(),
                    error: None,
                });
            }
            Act::Terminal => terminal_in(&self.cwd),
            Act::Hidden => {
                self.hidden = !self.hidden;
                self.load();
            }
            Act::CopyPath => {
                let text = if sel.is_empty() { self.cwd.to_string_lossy().to_string() } else { sel.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join("\n") };
                self.toast = Some(("Location copied.".into(), false));
                return iced::clipboard::write(text);
            }
            Act::SelectAll => {
                self.selected = self.visible().iter().map(|e| e.path.clone()).collect();
            }
            Act::Sort(s) => {
                if self.sort == s {
                    self.reverse = !self.reverse;
                } else {
                    self.sort = s;
                    self.reverse = false;
                }
                files::sort_entries(&mut self.entries, self.sort, self.reverse);
            }
            Act::View => self.grid = !self.grid,
        }
        Task::none()
    }

    /// The dialog's OK.
    fn answer(&mut self) -> Task<Msg> {
        let Some(d) = self.dialog.as_mut() else { return Task::none() };
        match d.ask.clone() {
            Ask::NewFolder => match files::new_folder(&self.cwd, &d.value) {
                Ok(p) => {
                    self.dialog = None;
                    self.load();
                    self.selected = vec![p];
                }
                Err(e) => d.error = Some(e.to_string()),
            },
            Ask::Rename(from) => match files::rename(&from, &d.value) {
                Ok(p) => {
                    self.dialog = None;
                    self.thumbs.remove(&from);
                    self.load();
                    self.selected = vec![p];
                }
                Err(e) => d.error = Some(e.to_string()),
            },
            Ask::Confirm(act, _) => {
                self.dialog = None;
                let sel = self.selected.clone();
                return match act {
                    Act::EmptyTrash => self.work("Emptying the trash…", || files::empty_trash().map(|_| ("The trash is empty.".into(), Vec::new())).map_err(|e| e.to_string())),
                    _ => self.work("Deleting…", move || {
                        for p in &sel {
                            files::delete_forever(p).map_err(|e| e.to_string())?;
                        }
                        Ok(("Deleted for good.".into(), Vec::new()))
                    }),
                };
            }
        }
        Task::none()
    }

    fn key(&mut self, k: Key, m: Modifiers) -> Task<Msg> {
        if self.dialog.is_some() {
            return match k {
                Key::Named(Named::Escape) => {
                    self.dialog = None;
                    Task::none()
                }
                Key::Named(Named::Enter) => self.answer(),
                _ => Task::none(),
            };
        }
        if let Key::Named(Named::Escape) = k {
            if self.menu.is_some() {
                self.menu = None;
            } else if !self.query.is_empty() {
                self.query.clear();
            } else {
                self.selected.clear();
            }
            return Task::none();
        }
        let n = self.visible().len();
        let step = |s: &mut Files, d: isize| {
            if n == 0 {
                return;
            }
            let cur = s.anchor.map(|a| a as isize).unwrap_or(if d > 0 { -1 } else { n as isize });
            let i = (cur + d).clamp(0, n as isize - 1) as usize;
            s.select_only(i);
        };
        let cols = if self.grid { self.columns() as isize } else { 1 };
        match k {
            Key::Character(c) if m.command() => match c.to_lowercase().as_str() {
                "c" => return self.act(Act::Copy),
                "x" => return self.act(Act::Cut),
                "v" => return self.act(Act::Paste),
                "a" => return self.act(Act::SelectAll),
                "h" => return self.act(Act::Hidden),
                "l" => return self.act(Act::CopyPath),
                "f" => return iced::widget::operation::focus(SEARCH_INPUT),
                "n" if m.shift() => return self.act(Act::NewFolder),
                "1" => self.grid = true,
                "2" => self.grid = false,
                _ => {}
            },
            Key::Named(Named::Delete) if m.shift() && !self.selected.is_empty() => {
                self.dialog = None;
                return self.act(Act::DeleteForever);
            }
            Key::Named(Named::Delete) => return self.act(Act::Trash),
            Key::Named(Named::F2) => return self.act(Act::Rename),
            Key::Named(Named::F5) => self.load(),
            Key::Named(Named::Enter) => return self.act(Act::Open),
            Key::Named(Named::Backspace) => return self.update(Msg::Up),
            Key::Named(Named::ArrowUp) if m.alt() => return self.update(Msg::Up),
            Key::Named(Named::ArrowLeft) if m.alt() => return self.update(Msg::Back),
            Key::Named(Named::ArrowRight) if m.alt() => return self.update(Msg::Forward),
            Key::Named(Named::ArrowLeft) => step(self, -1),
            Key::Named(Named::ArrowRight) => step(self, 1),
            Key::Named(Named::ArrowUp) => step(self, -cols),
            Key::Named(Named::ArrowDown) => step(self, cols),
            Key::Named(Named::Home) if n > 0 => self.select_only(0),
            Key::Named(Named::End) if n > 0 => self.select_only(n - 1),
            _ => {}
        }
        Task::none()
    }

    fn update(&mut self, m: Msg) -> Task<Msg> {
        let before = self.toast.clone();
        let task = self.update_inner(m);
        if self.toast != before {
            self.toast_age = 0;
        }
        task
    }

    fn update_inner(&mut self, m: Msg) -> Task<Msg> {
        match m {
            Msg::Go(dir) => self.go(dir),
            Msg::Back => {
                if let Some(d) = self.back.pop() {
                    let old = std::mem::replace(&mut self.cwd, d);
                    self.forward.push(old);
                    self.enter();
                }
            }
            Msg::Forward => {
                if let Some(d) = self.forward.pop() {
                    let old = std::mem::replace(&mut self.cwd, d);
                    self.back.push(old);
                    self.enter();
                }
            }
            Msg::Up => {
                if let Some(parent) = self.parent() {
                    let from = self.cwd.clone();
                    self.go(parent);
                    // Land on the folder we came out of.
                    if let Some(i) = self.visible().iter().position(|e| e.path == from) {
                        self.select_only(i);
                    }
                }
            }
            Msg::Click(i) => {
                self.menu = None;
                let vis: Vec<PathBuf> = self.visible().iter().map(|e| e.path.clone()).collect();
                let Some(p) = vis.get(i).cloned() else { return Task::none() };
                if self.mods.shift() {
                    let a = self.anchor.unwrap_or(i);
                    let (lo, hi) = (a.min(i), a.max(i));
                    self.selected = vis[lo..=hi].to_vec();
                } else if self.mods.command() {
                    if let Some(k) = self.selected.iter().position(|s| *s == p) {
                        self.selected.remove(k);
                    } else {
                        self.selected.push(p);
                    }
                    self.anchor = Some(i);
                } else {
                    self.select_only(i);
                }
            }
            Msg::Open(i) => {
                if let Some(e) = self.visible().get(i) {
                    let (p, d) = (e.path.clone(), e.is_dir);
                    if self.pick && !d {
                        self.selected = vec![p];
                        return self.choose();
                    }
                    self.open_entry(p, d);
                }
            }
            Msg::Choose => return self.choose(),
            Msg::Cancel => return iced::exit(),
            Msg::ClickEmpty => {
                self.menu = None;
                if !self.mods.command() && !self.mods.shift() {
                    self.selected.clear();
                }
            }
            Msg::Context(item) => {
                if let Some(i) = item {
                    let p = self.visible().get(i).map(|e| e.path.clone());
                    if let Some(p) = p {
                        if !self.is_selected(&p) {
                            self.select_only(i);
                        }
                    }
                } else {
                    self.selected.clear();
                }
                self.menu = Some(Menu { at: self.pointer, on_item: item.is_some() });
            }
            Msg::Hover(h) => self.hover = h,
            Msg::Pointer(p) => self.pointer = p,
            Msg::CloseMenu => self.menu = None,
            Msg::Act(a) => return self.act(a),
            Msg::Query(q) => {
                self.query = q;
                self.selected.clear();
                self.anchor = None;
            }
            Msg::DialogInput(v) => {
                if let Some(d) = self.dialog.as_mut() {
                    d.value = v;
                    d.error = None;
                }
            }
            Msg::DialogOk => return self.answer(),
            Msg::DialogCancel => self.dialog = None,
            Msg::Done(r) => {
                self.busy = None;
                let pick = match r {
                    Ok((t, pick)) => {
                        self.toast = Some((t, false));
                        pick
                    }
                    Err(e) => {
                        self.toast = Some((e, true));
                        Vec::new()
                    }
                };
                self.load();
                if !pick.is_empty() {
                    self.selected = pick;
                }
            }
            Msg::Key(iced::keyboard::Event::ModifiersChanged(m)) => self.mods = m,
            Msg::Key(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                self.mods = modifiers;
                return self.key(key, modifiers);
            }
            Msg::Key(_) => {}
            Msg::Resized(s) => {
                self.width = s.width;
                self.height = s.height;
            }
            Msg::Dismiss => self.toast = None,
            Msg::Tick => {
                // Pick up changes made by other apps.
                if self.busy.is_none() && mtime(&self.cwd) != self.stamp {
                    self.load();
                }
                self.ticks += 1;
                if self.toast.is_some() {
                    self.toast_age += 1;
                    // Errors stay until dismissed.
                    if self.toast_age >= 6 && !self.toast.as_ref().is_some_and(|t| t.1) {
                        self.toast = None;
                    }
                } else {
                    self.toast_age = 0;
                }
                if self.ticks % 3 == 0 {
                    self.p = Palette::from_config(&Config::load());
                }
            }
        }
        Task::none()
    }
}

// ---------------------------------------------------------------- widgets

fn bold() -> Font {
    Font { weight: iced::font::Weight::Bold, ..Font::default() }
}

fn with_alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

/// A round icon button for the toolbar.
fn tool<'a>(p: Palette, path: &str, on: bool, msg: Option<Msg>) -> Element<'a, Msg> {
    let fg = if msg.is_none() { with_alpha(p.muted, 0.45) } else if on { p.s1 } else { p.text };
    let b = button(container(icon(path, fg, 18.0)).center(Length::Fill)).width(36).height(36).padding(0).style(pill(p, on, p.s1, 18.0));
    match msg {
        Some(m) => b.on_press(m).into(),
        None => b.into(),
    }
}

/// A picture of the file: its preview, or its kind on a soft badge.
fn badge<'a>(s: &Files, e: &Entry, size: f32) -> Element<'a, Msg> {
    let p = s.p;
    if let Some(h) = s.thumbs.get(&e.path) {
        return container(image(h.clone()).width(size).height(size).content_fit(ContentFit::Cover).border_radius(size * 0.18))
            .width(size)
            .height(size)
            .into();
    }
    let c = kind_color(p, e.kind);
    let glyph = if e.kind == Kind::Folder && e.path.is_symlink() { glyph::LINK } else { kind_glyph(e.kind) };
    container(icon(glyph, c, size * 0.5))
        .center(size)
        .style(super::card(if e.kind == Kind::Folder { with_alpha(c, 0.22) } else { p.s2 }, size * 0.28))
        .into()
}

fn tile_style(p: Palette, selected: bool, hover: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(if selected {
            with_alpha(p.accent, 0.22)
        } else if hover {
            p.s1
        } else {
            Color::TRANSPARENT
        })),
        border: Border { radius: 16.0.into(), width: if selected { 1.5 } else { 0.0 }, color: p.accent },
        ..container::Style::default()
    }
}

fn detail(e: &Entry) -> String {
    if e.is_dir {
        if e.size == 1 { "1 item".into() } else { format!("{} items", e.size) }
    } else {
        files::human_size(e.size)
    }
}

fn tile<'a>(s: &Files, i: usize, e: &Entry) -> Element<'a, Msg> {
    let p = s.p;
    let sel = s.is_selected(&e.path);
    let cut = matches!(&s.clip, Some((v, true)) if v.contains(&e.path));
    let name = text(two_lines(&e.name, 14)).size(12).color(if cut { p.muted } else { p.text }).align_x(Alignment::Center).width(Length::Fill);
    let body = column![badge(s, e, 64.0), name].spacing(8).align_x(Alignment::Center);
    let c = container(body).padding([12, 6]).width(Length::Fill).height(Length::Fill).style(tile_style(p, sel, s.hover == Some(i)));
    mouse_area(c)
        .on_press(Msg::Click(i))
        .on_double_click(Msg::Open(i))
        .on_right_press(Msg::Context(Some(i)))
        .on_enter(Msg::Hover(Some(i)))
        .on_exit(Msg::Hover(None))
        .into()
}

fn list_row<'a>(s: &'a Files, i: usize, e: &Entry) -> Element<'a, Msg> {
    let p = s.p;
    let sel = s.is_selected(&e.path);
    let r = row![
        badge(s, e, 28.0),
        text(short(&e.name, 70)).size(13).color(p.text).width(Length::FillPortion(6)),
        text(when(e.modified)).size(12).color(p.muted).width(Length::FillPortion(2)),
        text(detail(e)).size(12).color(p.muted).width(Length::FillPortion(1)),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    let hover = s.hover == Some(i);
    let c = container(r).padding([5, 12]).width(Length::Fill).style(move |t: &Theme| {
        let mut st = tile_style(p, sel, hover)(t);
        st.border.radius = 12.0.into();
        st
    });
    mouse_area(c)
        .on_press(Msg::Click(i))
        .on_double_click(Msg::Open(i))
        .on_right_press(Msg::Context(Some(i)))
        .on_enter(Msg::Hover(Some(i)))
        .on_exit(Msg::Hover(None))
        .into()
}

/// Column titles of the list; a click sorts by that column.
fn list_head<'a>(s: &Files) -> Element<'a, Msg> {
    let p = s.p;
    let head = |label: &str, sort: Sort, portion: u16| -> Element<'a, Msg> {
        let mark = if s.sort == sort { if s.reverse { " ↑" } else { " ↓" } } else { "" };
        button(text(format!("{label}{mark}")).size(12).color(if s.sort == sort { p.accent } else { p.muted }))
            .padding([4, 0])
            .style(|_, _| button::Style::default())
            .width(Length::FillPortion(portion))
            .on_press(Msg::Act(Act::Sort(sort)))
            .into()
    };
    row![Space::new().width(28), head("Name", Sort::Name, 6), head("Modified", Sort::Modified, 2), head("Size", Sort::Size, 1)]
        .spacing(12)
        .padding([0, 12])
        .into()
}

fn places<'a>(s: &Files) -> Element<'a, Msg> {
    let p = s.p;
    let item = |label: String, path: PathBuf, g: &'static str| -> Element<'a, Msg> {
        let on = s.cwd == path;
        let fg = if on { p.s1 } else { p.text };
        button(row![icon(g, fg, 18.0), text(label).size(14).color(fg)].spacing(12).align_y(Alignment::Center))
            .width(Length::Fill)
            .padding([9, 14])
            .style(pill(p, on, Color::TRANSPARENT, 20.0))
            .on_press(Msg::Go(path))
            .into()
    };
    let mut col = column![].spacing(2);
    for (name, path) in &s.places {
        if *name == "Home" || path.is_dir() {
            col = col.push(item(name.to_string(), path.clone(), place_glyph(name)));
        }
    }
    let other = column![
        text("DEVICES").size(11).color(p.muted),
        item("Computer".into(), PathBuf::from("/"), glyph::COMPUTER),
        item("Trash".into(), files::trash_dir().join("files"), glyph::TRASH),
    ]
    .spacing(2);
    let header = row![super::logo(30.0, p.accent), text("Files").size(18).font(bold()).color(p.text)].spacing(10).align_y(Alignment::Center);

    // How full the disk of this folder is.
    let disk: Element<Msg> = match files::disk_space(&s.cwd) {
        Some((free, total)) if total > 0 => {
            let used = 1.0 - free as f32 / total as f32;
            let bar = container(container(Space::new().width(Length::Fill).height(6)).width(Length::FillPortion((used * 100.0).round().max(1.0) as u16)).style(super::card(p.accent, 3.0)));
            let rest = Space::new().width(Length::FillPortion(((1.0 - used) * 100.0).round().max(1.0) as u16));
            column![
                container(row![bar, rest]).width(Length::Fill).style(super::card(p.s2, 3.0)),
                text(format!("{} free of {}", files::human_size(free), files::human_size(total))).size(11).color(p.muted),
            ]
            .spacing(6)
            .into()
        }
        _ => Space::new().into(),
    };
    container(
        column![
            container(header).padding([6, 10]),
            col,
            container(other).padding(iced::Padding { top: 12.0, ..iced::Padding::ZERO }),
            Space::new().height(Length::Fill),
            container(disk).padding([0, 10]),
        ]
        .spacing(14),
    )
    .width(SIDEBAR)
    .height(Length::Fill)
    .padding([16, 12])
    .into()
}

/// The path as pills: Home › Pictures › Holidays.
fn crumbs<'a>(s: &Files) -> Element<'a, Msg> {
    let p = s.p;
    let home = files::home();
    let trash = files::trash_dir().join("files");
    let (root, root_name, rest): (PathBuf, String, PathBuf) = if let Ok(r) = s.cwd.strip_prefix(&trash) {
        (trash.clone(), "Trash".into(), r.to_path_buf())
    } else if let Ok(r) = s.cwd.strip_prefix(&home) {
        (home.clone(), "Home".into(), r.to_path_buf())
    } else {
        (PathBuf::from("/"), "Computer".into(), s.cwd.strip_prefix("/").map(Path::to_path_buf).unwrap_or_default())
    };
    let mut parts: Vec<(String, PathBuf)> = vec![(root_name, root.clone())];
    let mut at = root;
    for c in rest.components() {
        at = at.join(c);
        parts.push((c.as_os_str().to_string_lossy().to_string(), at.clone()));
    }
    // Long paths keep their end.
    let skip = parts.len().saturating_sub(5);
    let last = parts.len() - 1;
    let mut r = row![].spacing(4).align_y(Alignment::Center);
    if skip > 0 {
        r = r.push(text("…").size(13).color(p.muted));
    }
    for (i, (name, path)) in parts.into_iter().enumerate().skip(skip) {
        if i > skip || skip > 0 {
            r = r.push(text("›").size(14).color(p.muted));
        }
        let on = i == last;
        r = r.push(
            button(text(short(&name, 24)).size(13).font(if on { bold() } else { Font::default() }).color(p.text))
                .padding([6, 12])
                .style(pill(p, false, if on { p.s2 } else { Color::TRANSPARENT }, 16.0))
                .on_press(Msg::Go(path)),
        );
    }
    r.into()
}

fn toolbar<'a>(s: &Files) -> Element<'a, Msg> {
    let p = s.p;
    let input = text_input("Search this folder", &s.query).id(SEARCH_INPUT).on_input(Msg::Query).size(13).padding(0).style(move |_, _| text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        icon: p.muted,
        placeholder: p.muted,
        value: p.text,
        selection: with_alpha(p.accent, 0.5),
    });
    let search = container(row![icon(super::icon::SEARCH, p.muted, 15.0), input].spacing(8).align_y(Alignment::Center)).padding([9, 14]).width(210).style(super::card(p.s1, 18.0));
    let up = s.parent().map(|_| Msg::Up);
    row![
        tool(p, glyph::BACK, false, (!s.back.is_empty()).then_some(Msg::Back)),
        tool(p, glyph::FORWARD, false, (!s.forward.is_empty()).then_some(Msg::Forward)),
        tool(p, glyph::UP, false, up),
        container(crumbs(s)).width(Length::Fill).clip(true),
        search,
        tool(p, if s.grid { glyph::LIST } else { glyph::GRID }, false, Some(Msg::Act(Act::View))),
        tool(p, glyph::EYE, s.hidden, Some(Msg::Act(Act::Hidden))),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

/// The bottom line: what is here, what is picked, and what can be done.
fn status<'a>(s: &Files) -> Element<'a, Msg> {
    let p = s.p;
    let vis = s.visible();
    let n = vis.len();
    let mut info = if n == 1 { "1 item".to_string() } else { format!("{n} items") };
    if !s.selected.is_empty() {
        let bytes: u64 = s.entries.iter().filter(|e| !e.is_dir && s.is_selected(&e.path)).map(|e| e.size).sum();
        info = format!("{} selected", s.selected.len());
        if bytes > 0 {
            info.push_str(&format!(" · {}", files::human_size(bytes)));
        }
    }
    if let Some(b) = &s.busy {
        info = b.clone();
    }
    let act = |label: &'a str, g: &'static str, a: Act, on: bool| -> Element<'a, Msg> {
        button(row![icon(g, if on { p.s1 } else { p.text }, 15.0), text(label).size(13)].spacing(7).align_y(Alignment::Center))
            .padding([7, 14])
            .style(pill(p, on, p.s1, 16.0))
            .on_press(Msg::Act(a))
            .into()
    };
    let mut right = row![].spacing(6);
    if s.pick {
        let ok = s.picked().is_some();
        let mut choose = button(row![icon(glyph::OPEN, p.s1, 15.0), text("Use as wallpaper").size(13)].spacing(7).align_y(Alignment::Center))
            .padding([7, 14])
            .style(pill(p, true, p.s1, 16.0));
        if ok {
            choose = choose.on_press(Msg::Choose);
        }
        let cancel = button(text("Cancel").size(13)).padding([7, 14]).style(pill(p, false, p.s1, 16.0)).on_press(Msg::Cancel);
        let hint = if ok { info } else { "Choose a picture (PNG, JPEG, WebP)".to_string() };
        return container(row![text(hint).size(12).color(p.muted).width(Length::Fill), cancel, choose].spacing(10).align_y(Alignment::Center))
            .padding([8, 14])
            .height(50)
            .align_y(Alignment::Center)
            .into();
    }
    let trash = s.in_trash();
    if trash {
        if !s.selected.is_empty() {
            right = right.push(act("Restore", glyph::RESTORE, Act::Restore, true)).push(act("Delete for good", glyph::TRASH, Act::DeleteForever, false));
        } else if n > 0 {
            right = right.push(act("Empty trash", glyph::TRASH, Act::EmptyTrash, false));
        }
    } else {
        if !s.selected.is_empty() {
            right = right
                .push(act("Open", glyph::OPEN, Act::Open, true))
                .push(act("Copy", glyph::COPY, Act::Copy, false))
                .push(act("Cut", glyph::CUT, Act::Cut, false));
            if s.selected.len() == 1 {
                right = right.push(act("Rename", glyph::RENAME, Act::Rename, false));
            }
            right = right.push(act("Trash", glyph::TRASH, Act::Trash, false));
        }
        if s.clip.is_some() {
            right = right.push(act("Paste here", glyph::PASTE, Act::Paste, s.selected.is_empty()));
        }
    }
    container(row![text(info).size(12).color(p.muted).width(Length::Fill), right].spacing(10).align_y(Alignment::Center))
        .padding([8, 14])
        .height(50)
        .align_y(Alignment::Center)
        .into()
}

fn empty_note<'a>(p: Palette, head: String, body: &'a str, g: &'static str) -> Element<'a, Msg> {
    container(
        column![
            container(icon(g, p.muted, 34.0)).center(76).style(super::card(p.s1, 26.0)),
            text(head).size(17).font(bold()).color(p.text),
            text(body).size(13).color(p.muted),
        ]
        .spacing(10)
        .align_x(Alignment::Center),
    )
    .center(Length::Fill)
    .into()
}

fn content<'a>(s: &'a Files) -> Element<'a, Msg> {
    let p = s.p;
    let vis = s.visible();
    let inner: Element<Msg> = if let Some(why) = &s.unreadable {
        empty_note(p, "Can't open this folder".into(), why, glyph::FOLDER)
    } else if vis.is_empty() {
        if !s.query.trim().is_empty() {
            empty_note(p, format!("Nothing called “{}”", s.query.trim()), "Try other words.", super::icon::SEARCH)
        } else if s.in_trash() {
            empty_note(p, "The trash is empty".into(), "Things you delete wait here until you empty it.", glyph::TRASH)
        } else {
            empty_note(p, "This folder is empty".into(), "Right-click to make a new folder, or paste files here.", glyph::FOLDER)
        }
    } else if s.grid {
        let tiles = vis.iter().enumerate().map(|(i, e)| tile(s, i, e));
        let g = iced::widget::grid(tiles).columns(s.columns()).spacing(GAP).height(iced::widget::grid::Sizing::AspectRatio(TILE / 136.0));
        scrollable(container(g).padding([4.0, PAD])).height(Length::Fill).into()
    } else {
        let rows = column(vis.iter().enumerate().map(|(i, e)| list_row(s, i, e))).spacing(2);
        column![list_head(s), scrollable(container(rows).padding([0.0, PAD - 8.0])).height(Length::Fill)].spacing(4).into()
    };
    // Clicks on the empty space clear the selection; right-click opens the folder menu.
    mouse_area(container(inner).width(Length::Fill).height(Length::Fill)).on_press(Msg::ClickEmpty).on_right_press(Msg::Context(None)).into()
}

/// The right-click menu, at the pointer.
fn menu<'a>(s: &Files, m: &Menu) -> Element<'a, Msg> {
    let p = s.p;
    let item = |label: &'a str, g: &'static str, a: Act| -> Element<'a, Msg> {
        button(row![icon(g, p.text, 16.0), text(label).size(13).color(p.text)].spacing(10).align_y(Alignment::Center))
            .width(Length::Fill)
            .padding([7, 12])
            .style(pill(p, false, Color::TRANSPARENT, 12.0))
            .on_press(Msg::Act(a))
            .into()
    };
    let line = || container(Space::new().width(Length::Fill).height(1)).style(super::card(p.s2, 0.0)).padding([0, 6]);
    let trash = s.in_trash();
    let mut v: Vec<Element<'a, Msg>> = Vec::new();
    if m.on_item {
        if trash {
            v.push(item("Restore", glyph::RESTORE, Act::Restore));
            v.push(item("Delete for good", glyph::TRASH, Act::DeleteForever));
        } else {
            v.push(item("Open", glyph::OPEN, Act::Open));
            v.push(line().into());
            v.push(item("Copy", glyph::COPY, Act::Copy));
            v.push(item("Cut", glyph::CUT, Act::Cut));
            if s.selected.len() == 1 {
                v.push(item("Rename…", glyph::RENAME, Act::Rename));
            }
            v.push(item("Copy location", glyph::LINK, Act::CopyPath));
            v.push(line().into());
            v.push(item("Move to trash", glyph::TRASH, Act::Trash));
        }
    } else if trash {
        v.push(item("Empty trash", glyph::TRASH, Act::EmptyTrash));
        v.push(item("Select all", glyph::GRID, Act::SelectAll));
    } else {
        v.push(item("New folder", glyph::NEW_FOLDER, Act::NewFolder));
        if s.clip.is_some() {
            v.push(item("Paste", glyph::PASTE, Act::Paste));
        }
        v.push(line().into());
        v.push(item("Select all", glyph::GRID, Act::SelectAll));
        v.push(item(if s.hidden { "Hide hidden files" } else { "Show hidden files" }, glyph::EYE, Act::Hidden));
        v.push(item(if s.grid { "Show as list" } else { "Show as grid" }, if s.grid { glyph::LIST } else { glyph::GRID }, Act::View));
        let (label, next) = match s.sort {
            Sort::Name => ("Sort by date", Sort::Modified),
            Sort::Modified => ("Sort by size", Sort::Size),
            Sort::Size => ("Sort by type", Sort::Kind),
            Sort::Kind => ("Sort by name", Sort::Name),
        };
        v.push(item(label, glyph::SORT, Act::Sort(next)));
        v.push(line().into());
        v.push(item("Open terminal here", glyph::TERMINAL, Act::Terminal));
        v.push(item("Copy location", glyph::LINK, Act::CopyPath));
    }
    let rows = v.len() as f32;
    let col = column(v).spacing(1);
    let w = 220.0;
    let h = rows * 32.0 + 12.0;
    // Keep it inside the window.
    let x = m.at.x.min(s.width - w - 8.0).max(4.0);
    let y = m.at.y.min(s.height - h - 8.0).max(4.0);
    pin(opaque(container(col).width(w).padding(6).style(super::dialog_style(p, 16.0)))).x(x).y(y).into()
}

fn dialog<'a>(s: &'a Files, d: &'a Dialog) -> Element<'a, Msg> {
    let p = s.p;
    let (head, body, ok): (&str, Option<&str>, &str) = match &d.ask {
        Ask::NewFolder => ("New folder", None, "Create"),
        Ask::Rename(_) => ("Rename", None, "Rename"),
        Ask::Confirm(_, q) => ("Are you sure?", Some(q.as_str()), "Delete"),
    };
    let mut col = column![text(head).size(18).font(bold()).color(p.text)].spacing(14);
    if let Some(b) = body {
        col = col.push(text(b).size(13).color(p.muted));
    } else {
        let input = text_input("Name", &d.value).id(DIALOG_INPUT).on_input(Msg::DialogInput).on_submit(Msg::DialogOk).size(14).padding([10, 14]).style(move |_, _| text_input::Style {
            background: Background::Color(p.s0),
            border: Border { radius: 14.0.into(), width: 1.5, color: p.accent },
            icon: p.muted,
            placeholder: p.muted,
            value: p.text,
            selection: with_alpha(p.accent, 0.5),
        });
        col = col.push(input);
        if let Some(e) = &d.error {
            col = col.push(text(e.clone()).size(12).color(Color::from_rgb8(0xe0, 0x7a, 0x6f)));
        }
    }
    col = col.push(
        row![
            Space::new().width(Length::Fill),
            button(text("Cancel").size(13)).padding([8, 16]).style(pill(p, false, p.s2, 16.0)).on_press(Msg::DialogCancel),
            button(text(ok).size(13)).padding([8, 18]).style(pill(p, true, p.s2, 16.0)).on_press(Msg::DialogOk),
        ]
        .spacing(8),
    );
    let card = container(col).width(380).padding(22).style(super::dialog_style(p, 22.0));
    opaque(
        mouse_area(container(card).center(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(Color { a: 0.45, ..Color::BLACK })),
            ..container::Style::default()
        }))
        .on_press(Msg::DialogCancel),
    )
}

fn view(s: &Files) -> Element<'_, Msg> {
    let p = s.p;
    let mut main = column![container(toolbar(s)).padding(iced::Padding { top: 14.0, right: PAD, bottom: 10.0, left: PAD - 4.0 }), content(s)];
    if let Some((msg, bad)) = &s.toast {
        let dot = container(Space::new().width(8).height(8)).style(super::card(if *bad { Color::from_rgb8(0xe0, 0x7a, 0x6f) } else { p.accent }, 4.0));
        main = main.push(
            container(
                container(
                    row![dot, text(msg.clone()).size(13).color(p.text).width(Length::Fill), button(text("OK").size(12)).padding([5, 12]).style(pill(p, false, p.s3, 14.0)).on_press(Msg::Dismiss)]
                        .spacing(12)
                        .align_y(Alignment::Center),
                )
                .padding([8, 14])
                .style(super::card(p.s2, 18.0)),
            )
            .padding([4.0, PAD]),
        );
    }
    main = main.push(status(s));
    let body = row![places(s), container(main).width(Length::Fill).height(Length::Fill).style(super::card(p.s1, 0.0))];

    let mut layers = stack![container(body).width(Length::Fill).height(Length::Fill).style(super::card(p.s0, 0.0))].width(Length::Fill).height(Length::Fill);
    if let Some(m) = &s.menu {
        // A click anywhere else closes the menu.
        layers = layers.push(opaque(mouse_area(Space::new().width(Length::Fill).height(Length::Fill)).on_press(Msg::CloseMenu).on_right_press(Msg::CloseMenu)));
        layers = layers.push(menu(s, m));
    }
    if let Some(d) = &s.dialog {
        layers = layers.push(dialog(s, d));
    }
    // Track the pointer for the menu position.
    mouse_area(layers).on_move(Msg::Pointer).into()
}

fn subscription(_: &Files) -> Subscription<Msg> {
    Subscription::batch([
        iced::time::every(Duration::from_secs(1)).map(|_| Msg::Tick),
        iced::keyboard::listen().map(Msg::Key),
        iced::window::resize_events().map(|(_, size)| Msg::Resized(size)),
    ])
}

/// Where to start: the given folder, or a file's folder, or home.
fn start_dir(arg: Option<String>) -> PathBuf {
    let Some(a) = arg else { return files::home() };
    let a = a.strip_prefix("file://").map(|s| s.to_string()).unwrap_or(a);
    let path = PathBuf::from(&a);
    let path = if path.is_relative() { std::env::current_dir().unwrap_or_default().join(path) } else { path };
    if path.is_dir() {
        path
    } else {
        path.parent().filter(|d| d.is_dir()).map(Path::to_path_buf).unwrap_or_else(files::home)
    }
}

pub fn run(arg: Option<String>) -> iced::Result {
    run_with(arg, false)
}

/// Choose a picture: its path is printed on stdout (nothing if cancelled).
pub fn run_pick() -> iced::Result {
    let home = files::home();
    let start = files::places().into_iter().find(|(n, _)| *n == "Pictures").map(|(_, p)| p).filter(|p| p.is_dir()).unwrap_or(home);
    run_with(Some(start.to_string_lossy().into_owned()), true)
}

fn run_with(arg: Option<String>, pick: bool) -> iced::Result {
    let cfg = Config::load();
    let font = Font::with_name(Box::leak(cfg.font.clone().into_boxed_str()));
    let start = start_dir(arg);
    let window = iced::window::Settings {
        size: Size::new(1000.0, 660.0),
        min_size: Some(Size::new(640.0, 420.0)),
        platform_specific: iced::window::settings::PlatformSpecific { application_id: "advina-files".into(), ..Default::default() },
        ..Default::default()
    };
    iced::application(move || Files::new(start.clone(), pick), Files::update, view)
        .title(|s: &Files| {
            if s.pick {
                "Choose a wallpaper".into()
            } else if s.cwd == files::home() {
                "Home".into()
            } else if s.cwd == files::trash_dir().join("files") {
                "Trash".into()
            } else {
                s.cwd.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Computer".into())
            }
        })
        .theme(|_: &Files| Theme::Dark)
        .subscription(subscription)
        .default_font(font)
        .window(window)
        .antialiasing(true)
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_wrap_on_two_lines() {
        assert_eq!(two_lines("short", 14), "short");
        assert_eq!(two_lines("a-very-long-file-name-indeed.txt", 14), "a-very-long-fi\nle-name-indee…");
    }

    #[test]
    fn start_folder_falls_back() {
        assert_eq!(start_dir(Some("/".into())), PathBuf::from("/"));
        assert_eq!(start_dir(Some("file:///".into())), PathBuf::from("/"));
        assert_eq!(start_dir(Some("/no/such/place/at/all".into())), files::home());
    }
}
