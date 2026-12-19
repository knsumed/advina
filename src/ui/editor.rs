//! The text editor (`advina editor [FILE...]`), in the spirit of Kate:
//! tabs, line numbers, syntax colours, find and replace, undo and redo,
//! go to line, a folder browser on the side, and a prompt before unsaved
//! work is lost. Every colour comes from the theme, and changes with it.

use super::{icon, pill};
use crate::theme::{Config, Palette};
use iced::widget::text::LineHeight;
use iced::widget::text_editor::{self, Action, Binding, Content, Cursor, Edit, KeyPress, Position};
use iced::widget::{button, column, container, mouse_area, row, scrollable, text, text_input, Id, Space};
use iced::{keyboard, Alignment, Background, Border, Color, Element, Event, Font, Length, Padding, Subscription, Task, Theme};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SCROLL: &str = "editor-scroll";
const EDITOR: &str = "editor-text";
const BAR_INPUT: &str = "editor-bar-input";
const FIND_INPUT: &str = "editor-find";
const PAD: f32 = 10.0;
/// How far apart two keystrokes may be and still be undone together.
const UNDO_PAUSE: Duration = Duration::from_millis(900);
/// Files larger than this are not opened (the editor keeps it all in memory).
const MAX_FILE: u64 = 32 * 1024 * 1024;

// ------------------------------------------------------------------ logic

/// Byte offset in `text` of a (line, byte column) position.
pub fn offset_of(text: &str, pos: (usize, usize)) -> usize {
    let mut off = 0;
    for (i, line) in text.split('\n').enumerate() {
        if i == pos.0 {
            return off + pos.1.min(line.len());
        }
        off += line.len() + 1;
    }
    text.len()
}

/// The (line, byte column) of a byte offset in `text`.
pub fn position_of(text: &str, off: usize) -> (usize, usize) {
    let before = &text[..off.min(text.len())];
    let line = before.matches('\n').count();
    let col = before.len() - before.rfind('\n').map(|i| i + 1).unwrap_or(0);
    (line, col)
}

fn fold(s: &str, case: bool) -> std::borrow::Cow<'_, str> {
    // ASCII folding keeps byte offsets the same in both strings.
    if case {
        s.into()
    } else {
        s.to_ascii_lowercase().into()
    }
}

/// The next match of `needle` at or after `from` (a byte offset), going
/// round to the start; or the previous one before `from` when `back`.
pub fn find(text: &str, needle: &str, from: usize, case: bool, back: bool) -> Option<(usize, usize)> {
    if needle.is_empty() || needle.contains('\n') {
        return None;
    }
    let hay = fold(text, case);
    let n = fold(needle, case);
    let from = from.min(hay.len());
    let at = if back {
        let head = hay.get(..from).and_then(|h| h.rfind(n.as_ref()));
        head.or_else(|| hay.rfind(n.as_ref()))
    } else {
        let tail = hay.get(from..).and_then(|t| t.find(n.as_ref())).map(|i| i + from);
        tail.or_else(|| hay.find(n.as_ref()))
    }?;
    Some((at, at + needle.len()))
}

/// How many times `needle` is in `text`.
pub fn count(text: &str, needle: &str, case: bool) -> usize {
    if needle.is_empty() {
        return 0;
    }
    fold(text, case).matches(fold(needle, case).as_ref()).count()
}

/// `text` with every `needle` replaced, and how many there were.
pub fn replace_all(text: &str, needle: &str, with: &str, case: bool) -> (String, usize) {
    if needle.is_empty() {
        return (text.to_string(), 0);
    }
    let hay = fold(text, case);
    let n = fold(needle, case);
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut k = 0;
    for (i, _) in hay.match_indices(n.as_ref()) {
        out.push_str(&text[last..i]);
        out.push_str(with);
        last = i + needle.len();
        k += 1;
    }
    out.push_str(&text[last..]);
    (out, k)
}

/// The line numbers down the side.
pub fn gutter(lines: usize) -> String {
    let mut s = String::with_capacity(lines * 5);
    for i in 1..=lines.max(1) {
        if i > 1 {
            s.push('\n');
        }
        s.push_str(&i.to_string());
    }
    s
}

/// The language shown in the status bar, from the file's name.
pub fn language(path: Option<&Path>) -> &'static str {
    let Some(p) = path else { return "Plain text" };
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    match name.as_str() {
        "makefile" | "gnumakefile" => return "Makefile",
        "dockerfile" => return "Dockerfile",
        "cmakelists.txt" => return "CMake",
        "pkgbuild" | ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" => return "Bash",
        _ => {}
    }
    match name.rsplit_once('.').map(|(_, e)| e).unwrap_or("") {
        "rs" => "Rust",
        "py" => "Python",
        "js" | "mjs" | "cjs" => "JavaScript",
        "ts" => "TypeScript",
        "tsx" | "jsx" => "React",
        "c" | "h" => "C",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => "C++",
        "cs" => "C#",
        "go" => "Go",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "lua" => "Lua",
        "rb" => "Ruby",
        "php" => "PHP",
        "sh" | "bash" | "zsh" => "Bash",
        "fish" => "Fish",
        "html" | "htm" => "HTML",
        "css" => "CSS",
        "scss" => "SCSS",
        "json" => "JSON",
        "toml" => "TOML",
        "yaml" | "yml" => "YAML",
        "xml" | "svg" => "XML",
        "md" | "markdown" => "Markdown",
        "sql" => "SQL",
        "ini" | "conf" | "cfg" | "desktop" | "service" => "INI",
        "nix" => "Nix",
        "zig" => "Zig",
        "swift" => "Swift",
        "dart" => "Dart",
        "diff" | "patch" => "Diff",
        _ => "Plain text",
    }
}

/// What syntect is told to look for: the extension, or a stand-in.
fn token(path: Option<&Path>) -> String {
    let Some(p) = path else { return "txt".into() };
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    match name.as_str() {
        "makefile" | "gnumakefile" => return "Makefile".into(),
        "pkgbuild" | ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" => return "sh".into(),
        "dockerfile" => return "Dockerfile".into(),
        _ => {}
    }
    match name.rsplit_once('.') {
        Some((_, "desktop" | "service" | "conf" | "cfg")) => "ini".into(),
        Some((_, e)) => e.into(),
        None => "txt".into(),
    }
}

/// What kind of edit, so that typing a word is undone in one go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Word,
    Space,
    Delete,
    Other,
}

pub fn kind_of(edit: &Edit) -> Kind {
    match edit {
        Edit::Insert(c) if c.is_alphanumeric() || *c == '_' => Kind::Word,
        Edit::Insert(_) => Kind::Space,
        Edit::Backspace | Edit::Delete => Kind::Delete,
        _ => Kind::Other,
    }
}

/// Whether to keep an undo step before this edit.
pub fn new_step(last: Option<(Instant, Kind)>, now: Instant, kind: Kind) -> bool {
    match last {
        None => true,
        Some((at, k)) => kind == Kind::Other || k != kind || now.duration_since(at) > UNDO_PAUSE,
    }
}

// ------------------------------------------------------------------ state

struct Snap {
    text: String,
    cursor: Cursor,
    version: u64,
}

struct Doc {
    path: Option<PathBuf>,
    content: Content,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    version: u64,
    saved: u64,
    last: Option<(Instant, Kind)>,
    lines: usize,
    gutter: String,
    /// Longest line, in characters (how wide the page is without wrapping).
    widest: usize,
    token: String,
}

impl Doc {
    fn new(path: Option<PathBuf>, body: &str) -> Self {
        let token = token(path.as_deref());
        let mut d = Doc {
            path,
            content: Content::with_text(body),
            undo: Vec::new(),
            redo: Vec::new(),
            version: 0,
            saved: 0,
            last: None,
            lines: 0,
            gutter: String::new(),
            widest: 0,
            token,
        };
        d.measure();
        d
    }

    fn name(&self) -> String {
        self.path
            .as_deref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".into())
    }

    fn dirty(&self) -> bool {
        self.version != self.saved
    }

    fn measure(&mut self) {
        let n = self.content.line_count().max(1);
        if n != self.lines {
            self.lines = n;
            self.gutter = gutter(n);
        }
        self.widest = self.content.lines().map(|l| l.text.chars().count()).max().unwrap_or(0);
    }

    fn snapshot(&self) -> Snap {
        Snap { text: self.content.text(), cursor: self.content.cursor(), version: self.version }
    }

    fn restore(&mut self, s: Snap) {
        self.content = Content::with_text(&s.text);
        self.content.move_to(s.cursor);
        self.version = s.version;
        self.last = None;
        self.measure();
    }

    /// Replace everything, as one undo step.
    fn set_text(&mut self, body: &str, cursor: Cursor) {
        let snap = self.snapshot();
        self.undo.push(snap);
        self.redo.clear();
        self.content = Content::with_text(body);
        let line = cursor.position.line.min(self.content.line_count().saturating_sub(1));
        self.content.move_to(Cursor { position: Position { line, column: 0 }, selection: None });
        self.bump();
        self.last = None;
        self.measure();
    }

    fn bump(&mut self) {
        // Every edit gets a number never seen before, so undoing back to the
        // saved text shows it as saved again.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.version = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn select(&mut self, a: usize, b: usize, text: &str) {
        let (l0, c0) = position_of(text, a);
        let (l1, c1) = position_of(text, b);
        self.content.move_to(Cursor {
            position: Position { line: l1, column: c1 },
            selection: Some(Position { line: l0, column: c0 }),
        });
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Bar {
    None,
    Open(String),
    SaveAs(String),
    GoTo(String),
    /// Unsaved work in this tab; `true` when quitting.
    Unsaved(usize, bool),
}

struct Editor {
    p: Palette,
    modified: Option<std::time::SystemTime>,
    docs: Vec<Doc>,
    cur: usize,
    bar: Bar,
    find_open: bool,
    find: String,
    replace: String,
    case: bool,
    side: bool,
    folder: PathBuf,
    entries: Vec<crate::files::Entry>,
    hidden: bool,
    wrap: bool,
    size: f32,
    view: (f32, f32, f32, f32),
    status: Option<(String, bool)>,
    admin_save: Option<PathBuf>,
    /// Tabs to close one by one when quitting.
    quitting: bool,
}

#[derive(Debug, Clone)]
enum Msg {
    Edit(Action),
    Indent(bool),
    Tab(usize),
    CloseTab(usize),
    NextTab(bool),
    New,
    OpenBar,
    SaveAsBar,
    GoToBar,
    BarInput(String),
    BarOk,
    CloseBars,
    Save,
    SaveAdmin,
    Discard,
    Undo,
    Redo,
    FindBar(bool),
    FindInput(String),
    ReplaceInput(String),
    FindNext(bool),
    ReplaceOne,
    ReplaceAll,
    Case,
    Side,
    Hidden,
    Folder(PathBuf),
    OpenPath(PathBuf),
    Wrap,
    Zoom(i32),
    Scrolled(scrollable::Viewport),
    CloseRequested,
    Tick,
}

impl Editor {
    fn new(files: Vec<PathBuf>) -> (Self, Task<Msg>) {
        let cfg = Config::load();
        let mut s = Editor {
            p: Palette::from_config(&cfg),
            modified: Config::modified(),
            docs: Vec::new(),
            cur: 0,
            bar: Bar::None,
            find_open: false,
            find: String::new(),
            replace: String::new(),
            case: false,
            side: true,
            folder: crate::files::home(),
            entries: Vec::new(),
            hidden: false,
            wrap: false,
            size: 14.0,
            view: (0.0, 0.0, 800.0, 600.0),
            status: None,
            admin_save: None,
            quitting: false,
        };
        for f in files {
            s.open(&f);
        }
        if s.docs.is_empty() {
            s.docs.push(Doc::new(None, ""));
        }
        if let Some(dir) = s.doc().path.as_deref().and_then(|p| p.parent()) {
            s.folder = dir.to_path_buf();
        }
        s.list();
        (s, iced::widget::operation::focus(EDITOR))
    }

    fn doc(&self) -> &Doc {
        &self.docs[self.cur]
    }

    fn doc_mut(&mut self) -> &mut Doc {
        &mut self.docs[self.cur]
    }

    fn list(&mut self) {
        self.entries = crate::files::list(&self.folder, self.hidden, crate::files::Sort::Name, false).unwrap_or_default();
        // Folders first, as in a file browser.
        self.entries.sort_by_key(|e| !e.is_dir);
    }

    fn say(&mut self, msg: impl Into<String>, error: bool) {
        self.status = Some((msg.into(), error));
    }

    fn open(&mut self, path: &Path) {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(&path)) {
            self.cur = i;
            return;
        }
        let body = match std::fs::metadata(&path) {
            Ok(m) if m.is_dir() => {
                self.folder = path;
                self.side = true;
                self.list();
                return;
            }
            Ok(m) if m.len() > MAX_FILE => {
                self.say(format!("{} is too large to open here", path.display()), true);
                return;
            }
            Ok(_) => match std::fs::read(&path) {
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(s) => s,
                    Err(e) => {
                        if e.as_bytes().iter().take(8192).any(|&b| b == 0) {
                            self.say(format!("{} is not a text file", path.display()), true);
                            return;
                        }
                        String::from_utf8_lossy(e.as_bytes()).into_owned()
                    }
                },
                Err(e) => {
                    self.say(format!("Could not open {}: {e}", path.display()), true);
                    return;
                }
            },
            // A file that does not exist yet: open it empty, made on save.
            Err(_) => String::new(),
        };
        let doc = Doc::new(Some(path), &body);
        // An untouched empty first tab makes way for the file.
        if self.docs.len() == 1 && self.docs[0].path.is_none() && !self.docs[0].dirty() && self.docs[0].content.text().is_empty() {
            self.docs[0] = doc;
            self.cur = 0;
        } else {
            self.docs.push(doc);
            self.cur = self.docs.len() - 1;
        }
    }

    fn save(&mut self, i: usize) -> bool {
        let Some(path) = self.docs[i].path.clone() else {
            self.cur = i;
            self.bar = Bar::SaveAs(format!("{}/", self.folder.display()));
            return false;
        };
        let body = self.docs[i].content.text();
        match std::fs::write(&path, body) {
            Ok(()) => {
                let d = &mut self.docs[i];
                d.saved = d.version;
                self.admin_save = None;
                self.say(format!("Saved {}", path.display()), false);
                if path.parent() == Some(self.folder.as_path()) {
                    self.list();
                }
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                self.admin_save = Some(path.clone());
                self.say(format!("No permission to write {}", path.display()), true);
                false
            }
            Err(e) => {
                self.say(format!("Could not save {}: {e}", path.display()), true);
                false
            }
        }
    }

    fn close(&mut self, i: usize) -> Task<Msg> {
        self.docs.remove(i);
        if self.docs.is_empty() {
            if self.quitting {
                return iced::exit();
            }
            self.docs.push(Doc::new(None, ""));
        }
        self.cur = self.cur.min(self.docs.len() - 1);
        if i < self.cur {
            self.cur -= 1;
        }
        self.bar = Bar::None;
        if self.quitting {
            return self.quit();
        }
        Task::none()
    }

    /// Close every tab, asking about unsaved ones one by one.
    fn quit(&mut self) -> Task<Msg> {
        self.quitting = true;
        match self.docs.iter().position(|d| d.dirty()) {
            Some(i) => {
                self.cur = i;
                self.bar = Bar::Unsaved(i, true);
                Task::none()
            }
            None => iced::exit(),
        }
    }

    fn line_px(&self) -> f32 {
        (self.size * 1.45).round()
    }

    fn char_px(&self) -> f32 {
        self.size * 0.61
    }

    /// Scroll so the cursor stays in sight.
    fn follow(&self) -> Task<Msg> {
        let d = self.doc();
        let c = d.content.cursor().position;
        let lh = self.line_px();
        let (x, y, w, h) = self.view;
        let top = PAD + c.line as f32 * lh;
        let mut to_y = None;
        if top < y {
            to_y = Some(top - PAD);
        } else if top + lh > y + h {
            to_y = Some(top + lh + PAD - h);
        }
        let mut to_x = None;
        if !self.wrap {
            let col = d.content.line(c.line).map(|l| l.text.get(..c.column).unwrap_or(&l.text).chars().count()).unwrap_or(0);
            let left = PAD + col as f32 * self.char_px();
            let gut = self.gutter_px();
            if left < x {
                to_x = Some((left - PAD).max(0.0));
            } else if left + gut + 3.0 * self.char_px() > x + w {
                to_x = Some(left + gut + 3.0 * self.char_px() - w);
            }
        }
        if to_x.is_none() && to_y.is_none() {
            return Task::none();
        }
        iced::widget::operation::scroll_to(
            SCROLL,
            scrollable::AbsoluteOffset { x: to_x.map(|v| v.max(0.0)), y: to_y.map(|v| v.max(0.0)) },
        )
    }

    fn gutter_px(&self) -> f32 {
        let digits = self.doc().lines.to_string().len().max(2) as f32;
        digits * self.char_px() + 26.0
    }

    fn find_from_cursor(&mut self, back: bool) {
        let needle = self.find.clone();
        let case = self.case;
        let d = self.doc_mut();
        let body = d.content.text();
        let cur = d.content.cursor();
        let here = offset_of(&body, (cur.position.line, cur.position.column));
        let start = match (back, cur.selection) {
            // Searching back starts before the current match.
            (true, Some(sel)) => here.min(offset_of(&body, (sel.line, sel.column))),
            _ => here,
        };
        match find(&body, &needle, start, case, back) {
            Some((a, b)) => {
                d.select(a, b, &body);
                let n = count(&body, &needle, case);
                self.say(format!("{n} match{}", if n == 1 { "" } else { "es" }), false);
            }
            None if !needle.is_empty() => self.say(format!("\"{needle}\" not found"), true),
            None => self.status = None,
        }
    }
}

fn update(s: &mut Editor, msg: Msg) -> Task<Msg> {
    match msg {
        Msg::Edit(action) => {
            if let Action::Scroll { lines } = action {
                let dy = lines as f32 * s.line_px();
                return iced::widget::operation::scroll_by(SCROLL, scrollable::AbsoluteOffset { x: 0.0, y: dy });
            }
            let edit = if let Action::Edit(e) = &action { Some(kind_of(e)) } else { None };
            let d = s.doc_mut();
            if let Some(kind) = edit {
                let now = Instant::now();
                if new_step(d.last, now, kind) {
                    let snap = d.snapshot();
                    d.undo.push(snap);
                    if d.undo.len() > 500 {
                        d.undo.remove(0);
                    }
                }
                d.redo.clear();
                d.last = Some((now, kind));
            } else {
                d.last = None;
            }
            let is_click = matches!(action, Action::Click(_) | Action::Drag(_));
            d.content.perform(action);
            if edit.is_some() {
                d.bump();
                d.measure();
            }
            if is_click {
                return Task::none();
            }
            return s.follow();
        }
        Msg::Indent(back) => {
            let edit = if back { Edit::Unindent } else { Edit::Indent };
            return update(s, Msg::Edit(Action::Edit(edit)));
        }
        Msg::Tab(i) => {
            s.cur = i.min(s.docs.len() - 1);
            return iced::widget::operation::focus(EDITOR);
        }
        Msg::NextTab(back) => {
            let n = s.docs.len();
            s.cur = if back { (s.cur + n - 1) % n } else { (s.cur + 1) % n };
        }
        Msg::CloseTab(i) => {
            if s.docs[i].dirty() {
                s.cur = i;
                s.bar = Bar::Unsaved(i, false);
                return Task::none();
            }
            return s.close(i);
        }
        Msg::New => {
            s.docs.push(Doc::new(None, ""));
            s.cur = s.docs.len() - 1;
            return iced::widget::operation::focus(EDITOR);
        }
        Msg::OpenBar => {
            s.bar = Bar::Open(format!("{}/", s.folder.display()));
            return iced::widget::operation::focus(BAR_INPUT);
        }
        Msg::SaveAsBar => {
            let start = match &s.doc().path {
                Some(p) => p.display().to_string(),
                None => format!("{}/", s.folder.display()),
            };
            s.bar = Bar::SaveAs(start);
            return iced::widget::operation::focus(BAR_INPUT);
        }
        Msg::GoToBar => {
            s.bar = Bar::GoTo(String::new());
            return iced::widget::operation::focus(BAR_INPUT);
        }
        Msg::BarInput(v) => match &mut s.bar {
            Bar::Open(x) | Bar::SaveAs(x) => *x = v,
            Bar::GoTo(x) => *x = v.chars().filter(|c| c.is_ascii_digit()).collect(),
            _ => {}
        },
        Msg::BarOk => match std::mem::replace(&mut s.bar, Bar::None) {
            Bar::Open(p) => {
                let p = expand(&p);
                s.open(&p);
                return iced::widget::operation::focus(EDITOR);
            }
            Bar::SaveAs(p) => {
                let p = expand(&p);
                if p.as_os_str().is_empty() || p.to_string_lossy().ends_with('/') || p.is_dir() {
                    s.say("Type a file name to save as", true);
                    s.bar = Bar::SaveAs(p.display().to_string());
                    return Task::none();
                }
                if let Some(dir) = p.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let d = s.doc_mut();
                d.token = token(Some(&p));
                d.path = Some(p);
                let i = s.cur;
                if s.save(i) && s.quitting {
                    return s.quit();
                }
                return iced::widget::operation::focus(EDITOR);
            }
            Bar::GoTo(n) => {
                if let Ok(n) = n.parse::<usize>() {
                    let d = s.doc_mut();
                    let line = n.saturating_sub(1).min(d.lines - 1);
                    d.content.move_to(Cursor { position: Position { line, column: 0 }, selection: None });
                    return Task::batch([iced::widget::operation::focus(EDITOR), s.follow()]);
                }
            }
            other => s.bar = other,
        },
        Msg::CloseBars => {
            if s.bar != Bar::None {
                s.bar = Bar::None;
                s.quitting = false;
            } else {
                s.find_open = false;
            }
            return iced::widget::operation::focus(EDITOR);
        }
        Msg::Save => {
            let i = match s.bar {
                Bar::Unsaved(i, _) => i,
                _ => s.cur,
            };
            let was = s.bar.clone();
            if s.save(i) {
                if let Bar::Unsaved(i, _) = was {
                    return s.close(i);
                }
            } else if matches!(s.bar, Bar::SaveAs(_)) {
                return iced::widget::operation::focus(BAR_INPUT);
            }
        }
        Msg::SaveAdmin => {
            if let Some(path) = s.admin_save.take() {
                let body = s.doc().content.text();
                let ok = std::process::Command::new("pkexec")
                    .args(["tee", "--"])
                    .arg(&path)
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .and_then(|mut c| {
                        use std::io::Write;
                        c.stdin.take().map(|mut i| i.write_all(body.as_bytes())).transpose()?;
                        c.wait()
                    })
                    .map(|st| st.success())
                    .unwrap_or(false);
                if ok {
                    if let Some(d) = s.docs.iter_mut().find(|d| d.path.as_deref() == Some(&path)) {
                        d.saved = d.version;
                    }
                    s.say(format!("Saved {} as administrator", path.display()), false);
                } else {
                    s.say("Not saved: the administrator password was not given", true);
                }
            }
        }
        Msg::Discard => {
            if let Bar::Unsaved(i, _) = s.bar {
                return s.close(i);
            }
        }
        Msg::Undo => {
            let d = s.doc_mut();
            if let Some(snap) = d.undo.pop() {
                let now = d.snapshot();
                d.redo.push(now);
                d.restore(snap);
                return s.follow();
            }
        }
        Msg::Redo => {
            let d = s.doc_mut();
            if let Some(snap) = d.redo.pop() {
                let now = d.snapshot();
                d.undo.push(now);
                d.restore(snap);
                return s.follow();
            }
        }
        Msg::FindBar(replace) => {
            s.find_open = true;
            if let Some(sel) = s.doc().content.selection() {
                if !sel.contains('\n') && !sel.is_empty() {
                    s.find = sel;
                }
            }
            let _ = replace;
            return iced::widget::operation::focus(FIND_INPUT);
        }
        Msg::FindInput(v) => {
            s.find = v;
            // Find as you type, from where the current match starts.
            let d = s.doc_mut();
            let c = d.content.cursor();
            let start = c.selection.map(|p| if (p.line, p.column) < (c.position.line, c.position.column) { p } else { c.position }).unwrap_or(c.position);
            d.content.move_to(Cursor { position: start, selection: None });
            s.find_from_cursor(false);
            return s.follow();
        }
        Msg::ReplaceInput(v) => s.replace = v,
        Msg::FindNext(back) => {
            s.find_from_cursor(back);
            return s.follow();
        }
        Msg::ReplaceOne => {
            let (needle, with, case) = (s.find.clone(), s.replace.clone(), s.case);
            let d = s.doc_mut();
            let selected = d.content.selection().map(|t| fold(&t, case).into_owned());
            if !needle.is_empty() && selected.as_deref() == Some(fold(&needle, case).as_ref()) {
                let snap = d.snapshot();
                d.undo.push(snap);
                d.redo.clear();
                d.last = None;
                if with.is_empty() {
                    d.content.perform(Action::Edit(Edit::Delete));
                } else {
                    d.content.perform(Action::Edit(Edit::Paste(std::sync::Arc::new(with))));
                }
                d.bump();
                d.measure();
            }
            s.find_from_cursor(false);
            return s.follow();
        }
        Msg::ReplaceAll => {
            let (needle, with, case) = (s.find.clone(), s.replace.clone(), s.case);
            let d = s.doc_mut();
            let (body, n) = replace_all(&d.content.text(), &needle, &with, case);
            if n > 0 {
                let c = d.content.cursor();
                d.set_text(&body, c);
            }
            s.say(format!("Replaced {n} time{}", if n == 1 { "" } else { "s" }), n == 0);
        }
        Msg::Case => {
            s.case = !s.case;
        }
        Msg::Side => s.side = !s.side,
        Msg::Hidden => {
            s.hidden = !s.hidden;
            s.list();
        }
        Msg::Folder(p) => {
            s.folder = p;
            s.list();
        }
        Msg::OpenPath(p) => {
            if p.is_dir() {
                s.folder = p;
                s.list();
            } else {
                s.open(&p);
                return iced::widget::operation::focus(EDITOR);
            }
        }
        Msg::Wrap => s.wrap = !s.wrap,
        Msg::Zoom(d) => {
            s.size = match d {
                0 => 14.0,
                d => (s.size + d as f32).clamp(8.0, 40.0),
            };
        }
        Msg::Scrolled(v) => {
            let o = v.absolute_offset();
            let b = v.bounds();
            s.view = (o.x, o.y, b.width, b.height);
        }
        Msg::CloseRequested => return s.quit(),
        Msg::Tick => {
            let now = Config::modified();
            if now != s.modified {
                s.modified = now;
                s.p = Palette::from_config(&Config::load());
            }
        }
    }
    Task::none()
}

/// `~` and relative paths, as typed in the bars.
fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    if p == "~" {
        return crate::files::home();
    }
    if let Some(rest) = p.strip_prefix("~/") {
        return crate::files::home().join(rest);
    }
    PathBuf::from(p)
}

// ------------------------------------------------------------------- view

fn bold() -> Font {
    Font { weight: iced::font::Weight::Bold, ..Font::default() }
}

mod paths {
    pub const NEW: &str = "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5M12 11v6M9 14h6";
    pub const OPEN: &str = "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";
    pub const SAVE: &str = "M5 3h11l3 3v13a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM7 3v5h8V3M7 21v-7h10v7";
    pub const UNDO: &str = "M9 14 4 9l5-5M4 9h11a5 5 0 0 1 0 10h-3";
    pub const REDO: &str = "m15 14 5-5-5-5M20 9H9a5 5 0 0 0 0 10h3";
    pub const FIND: &str = "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM21 21l-5-5";
    pub const SIDE: &str = "M4 4h16v16H4zM9 4v16";
    pub const CLOSE: &str = "M6 6l12 12M18 6 6 18";
    pub const UP: &str = "M12 19V5M5 12l7-7 7 7";
    pub const FOLDER: &str = "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";
    pub const FILE: &str = "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5";
    pub const EYE: &str = "M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z";
    pub const EDIT: &str = "M4 20h4L19 9l-4-4L4 16zM14 6l4 4";
}

fn tool<'a>(p: Palette, path: &'a str, label: &'a str, msg: Msg) -> Element<'a, Msg> {
    button(row![icon(path, p.text, 16.0), text(label).size(13).color(p.text)].spacing(7).align_y(Alignment::Center))
        .padding([7, 11])
        .style(pill(p, false, Color::TRANSPARENT, 14.0))
        .on_press(msg)
        .into()
}

fn small<'a>(p: Palette, label: &'a str, on: bool, msg: Msg) -> Element<'a, Msg> {
    button(text(label).size(12)).padding([6, 11]).style(pill(p, on, p.s2, 12.0)).on_press(msg).into()
}

fn input_style(p: Palette) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, _| text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        icon: p.muted,
        placeholder: p.muted,
        value: p.text,
        selection: Color { a: 0.45, ..p.accent },
    }
}

fn field<'a>(p: Palette, hint: &'a str, value: &'a str, id: &'static str, on: fn(String) -> Msg, submit: Msg, width: f32) -> Element<'a, Msg> {
    container(text_input(hint, value).id(id).on_input(on).on_submit(submit).size(13).padding(0).style(input_style(p)))
        .padding([8, 12])
        .width(width)
        .style(super::card(p.s2, 12.0))
        .into()
}

fn tabs(s: &Editor) -> Element<'_, Msg> {
    let p = s.p;
    let items = s.docs.iter().enumerate().map(|(i, d)| {
        let on = i == s.cur;
        let fg = if on { p.text } else { p.muted };
        let mark: Element<Msg> = if d.dirty() {
            container(text("●").size(11).color(p.accent)).center(18).into()
        } else {
            button(icon(paths::CLOSE, p.muted, 12.0)).padding(3).style(pill(p, false, Color::TRANSPARENT, 9.0)).on_press(Msg::CloseTab(i)).into()
        };
        let label = text(d.name()).size(13).color(fg).font(if on { bold() } else { Font::default() });
        let tab = button(row![label, mark].spacing(8).align_y(Alignment::Center))
            .padding([6, 8])
            .style(move |_, st| button::Style {
                background: Some(Background::Color(match st {
                    _ if on => p.s1,
                    button::Status::Hovered => p.s2,
                    _ => Color::TRANSPARENT,
                })),
                text_color: fg,
                border: Border { radius: iced::border::Radius { top_left: 10.0, top_right: 10.0, bottom_left: 0.0, bottom_right: 0.0 }, ..Border::default() },
                ..button::Style::default()
            })
            .on_press(Msg::Tab(i));
        mouse_area(tab).on_middle_press(Msg::CloseTab(i)).into()
    });
    let list = row(items).spacing(2).align_y(Alignment::End);
    let plus = button(text("+").size(16).color(p.muted)).padding([2, 10]).style(pill(p, false, Color::TRANSPARENT, 10.0)).on_press(Msg::New);
    row![
        scrollable(list).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(3).scroller_width(3))).width(Length::Shrink),
        plus
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .into()
}

fn sidebar(s: &Editor) -> Element<'_, Msg> {
    let p = s.p;
    let name = s.folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into());
    let up: Element<Msg> = match s.folder.parent() {
        Some(parent) => button(icon(paths::UP, p.text, 14.0)).padding(5).style(pill(p, false, Color::TRANSPARENT, 9.0)).on_press(Msg::Folder(parent.to_path_buf())).into(),
        None => Space::new().width(24).into(),
    };
    let eye = button(icon(paths::EYE, if s.hidden { p.accent } else { p.muted }, 14.0)).padding(5).style(pill(p, false, Color::TRANSPARENT, 9.0)).on_press(Msg::Hidden);
    let head = row![up, text(name).size(13).font(bold()).color(p.text).width(Length::Fill), eye].spacing(6).align_y(Alignment::Center);
    let current = s.doc().path.clone();
    let items = column(s.entries.iter().map(|e| {
        let on = current.as_deref() == Some(e.path.as_path());
        let ic = if e.is_dir { paths::FOLDER } else { paths::FILE };
        let fg = if on { p.s1 } else { p.text };
        button(row![icon(ic, if e.is_dir { p.accent } else { fg }, 14.0), text(e.name.as_str()).size(13).color(fg)].spacing(8).align_y(Alignment::Center))
            .width(Length::Fill)
            .padding([5, 8])
            .style(pill(p, on, Color::TRANSPARENT, 9.0))
            .on_press(Msg::OpenPath(e.path.clone()))
            .into()
    }))
    .spacing(1);
    container(column![head, scrollable(items).height(Length::Fill)].spacing(10)).width(230).height(Length::Fill).padding([12, 10]).into()
}

fn page(s: &Editor) -> Element<'_, Msg> {
    let p = s.p;
    let d = s.doc();
    let lh = s.line_px();
    let line_height = LineHeight::Absolute(lh.into());
    let at = d.content.cursor().position.line;
    let ed = iced::widget::text_editor(&d.content)
        .id(EDITOR)
        .on_action(Msg::Edit)
        .font(Font::MONOSPACE)
        .size(s.size)
        .line_height(line_height)
        .padding(PAD)
        .height(Length::Shrink)
        .min_height(s.view.3.max(lh))
        .wrapping(if s.wrap { text::Wrapping::WordOrGlyph } else { text::Wrapping::None })
        .key_binding(|k: KeyPress| {
            use keyboard::key::Named;
            if !matches!(k.status, text_editor::Status::Focused { .. }) {
                return None;
            }
            match k.key.as_ref() {
                keyboard::Key::Named(Named::Tab) if !k.modifiers.control() => Some(Binding::Custom(Msg::Indent(k.modifiers.shift()))),
                _ => Binding::from_key_press(k),
            }
        })
        .highlight(&d.token, iced::highlighter::Theme::Base16Mocha)
        .style(move |_, _| text_editor::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: Border::default(),
            placeholder: p.muted,
            value: p.text,
            selection: Color { a: 0.4, ..p.accent },
        });
    let body: Element<Msg> = if s.wrap {
        // Wrapped lines have no fixed height, so no numbers beside them.
        scrollable(ed).id(Id::new(SCROLL)).on_scroll(Msg::Scrolled).height(Length::Fill).into()
    } else {
        let num = |t: String, c: Color| text(t).font(Font::MONOSPACE).size(s.size).line_height(line_height).color(c);
        let before = (at > 0).then(|| gutter(at));
        let after = (at + 1 < d.lines).then(|| (at + 2..=d.lines).map(|i| i.to_string()).collect::<Vec<_>>().join("\n"));
        let mut nums = column![].align_x(Alignment::End);
        if let Some(b) = before {
            nums = nums.push(num(b, Color { a: 0.55, ..p.muted }));
        }
        nums = nums.push(num((at + 1).to_string(), p.accent));
        if let Some(a) = after {
            nums = nums.push(num(a, Color { a: 0.55, ..p.muted }));
        }
        let gut = container(nums).padding(Padding { top: PAD, bottom: PAD, left: 8.0, right: 12.0 }).width(s.gutter_px()).align_x(Alignment::End);
        let width = (d.widest as f32 * s.char_px() + 2.0 * PAD + 60.0).max(s.view.2 - s.gutter_px());
        let sheet = row![gut, container(ed).width(width)];
        scrollable(sheet)
            .id(Id::new(SCROLL))
            .on_scroll(Msg::Scrolled)
            .direction(scrollable::Direction::Both { vertical: scrollable::Scrollbar::default(), horizontal: scrollable::Scrollbar::default() })
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    };
    container(body).width(Length::Fill).height(Length::Fill).style(super::card(p.s1, 14.0)).into()
}

fn find_bar(s: &Editor) -> Element<'_, Msg> {
    let p = s.p;
    let find = field(p, "Find", &s.find, FIND_INPUT, Msg::FindInput, Msg::FindNext(false), 240.0);
    let repl = field(p, "Replace with", &s.replace, "editor-replace", Msg::ReplaceInput, Msg::ReplaceOne, 240.0);
    let close = button(icon(paths::CLOSE, p.muted, 14.0)).padding(6).style(pill(p, false, Color::TRANSPARENT, 10.0)).on_press(Msg::CloseBars);
    row![
        find,
        small(p, "Previous", false, Msg::FindNext(true)),
        small(p, "Next", false, Msg::FindNext(false)),
        small(p, "Aa", s.case, Msg::Case),
        Space::new().width(10),
        repl,
        small(p, "Replace", false, Msg::ReplaceOne),
        small(p, "All", false, Msg::ReplaceAll),
        Space::new().width(Length::Fill),
        close
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

fn prompt(s: &Editor) -> Option<Element<'_, Msg>> {
    let p = s.p;
    let close = button(icon(paths::CLOSE, p.muted, 14.0)).padding(6).style(pill(p, false, Color::TRANSPARENT, 10.0)).on_press(Msg::CloseBars);
    let label = |t: &'static str| text(t).size(13).font(bold()).color(p.text);
    let el: Element<Msg> = match &s.bar {
        Bar::None => return None,
        Bar::Open(v) => row![label("Open"), field(p, "File or folder", v, BAR_INPUT, Msg::BarInput, Msg::BarOk, 480.0), small(p, "Open", true, Msg::BarOk), Space::new().width(Length::Fill), close].spacing(10).align_y(Alignment::Center).into(),
        Bar::SaveAs(v) => row![label("Save as"), field(p, "File name", v, BAR_INPUT, Msg::BarInput, Msg::BarOk, 480.0), small(p, "Save", true, Msg::BarOk), Space::new().width(Length::Fill), close].spacing(10).align_y(Alignment::Center).into(),
        Bar::GoTo(v) => row![label("Go to line"), field(p, "Line", v, BAR_INPUT, Msg::BarInput, Msg::BarOk, 120.0), text(format!("of {}", s.doc().lines)).size(13).color(p.muted), Space::new().width(Length::Fill), close].spacing(10).align_y(Alignment::Center).into(),
        Bar::Unsaved(i, _) => {
            let name = s.docs.get(*i).map(|d| d.name()).unwrap_or_default();
            row![
                text(format!("Save the changes to \"{name}\" before closing?")).size(13).color(p.text),
                Space::new().width(Length::Fill),
                small(p, "Cancel", false, Msg::CloseBars),
                small(p, "Don't save", false, Msg::Discard),
                small(p, "Save", true, Msg::Save)
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        }
    };
    Some(el)
}

fn status(s: &Editor) -> Element<'_, Msg> {
    let p = s.p;
    let d = s.doc();
    let c = d.content.cursor().position;
    let col = d.content.line(c.line).map(|l| l.text.get(..c.column).unwrap_or(&l.text).chars().count()).unwrap_or(0) + 1;
    let msg: Element<Msg> = match &s.status {
        Some((m, err)) => {
            let t = text(m.as_str()).size(12).color(if *err { Color::from_rgb8(0xe8, 0x8a, 0x8a) } else { p.muted });
            if s.admin_save.is_some() {
                row![t, small(p, "Save as administrator", true, Msg::SaveAdmin)].spacing(10).align_y(Alignment::Center).into()
            } else {
                t.into()
            }
        }
        None => text(d.path.as_deref().map(|p| p.display().to_string()).unwrap_or_else(|| "Not saved yet".into())).size(12).color(p.muted).into(),
    };
    let info = |t: String| text(t).size(12).color(p.muted);
    row![
        msg,
        Space::new().width(Length::Fill),
        info(format!("Ln {}, Col {col}", c.line + 1)),
        info(format!("{} lines", d.lines)),
        info(language(d.path.as_deref()).into()),
        info("UTF-8".into()),
        small(p, "Wrap", s.wrap, Msg::Wrap),
        small(p, "−", false, Msg::Zoom(-1)),
        info(format!("{}%", (s.size / 14.0 * 100.0).round())),
        small(p, "+", false, Msg::Zoom(1)),
    ]
    .spacing(14)
    .align_y(Alignment::Center)
    .into()
}

fn view(s: &Editor) -> Element<'_, Msg> {
    let p = s.p;
    let logo = container(icon(paths::EDIT, p.s1, 16.0)).center(28).style(super::card(p.accent, 9.0));
    let toolbar = row![
        logo,
        Space::new().width(4),
        tool(p, paths::SIDE, "Files", Msg::Side),
        tool(p, paths::NEW, "New", Msg::New),
        tool(p, paths::OPEN, "Open", Msg::OpenBar),
        tool(p, paths::SAVE, "Save", Msg::Save),
        tool(p, paths::UNDO, "Undo", Msg::Undo),
        tool(p, paths::REDO, "Redo", Msg::Redo),
        tool(p, paths::FIND, "Find", Msg::FindBar(false)),
    ]
    .spacing(2)
    .align_y(Alignment::Center);
    let mut main = column![tabs(s), page(s)].spacing(0);
    if s.find_open {
        main = main.push(container(find_bar(s)).padding(Padding { top: 8.0, ..Padding::ZERO }));
    }
    if let Some(bar) = prompt(s) {
        main = main.push(container(bar).padding([8, 12]).width(Length::Fill).style(super::card(p.s2, 12.0)));
    }
    main = main.push(container(status(s)).padding([6, 4]));
    let body = if s.side { row![sidebar(s), main.width(Length::Fill)] } else { row![main.width(Length::Fill)] };
    container(column![container(toolbar).padding([8, 10]), container(body.spacing(6)).padding(Padding { top: 0.0, right: 12.0, bottom: 6.0, left: if s.side { 0.0 } else { 12.0 } })])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(super::card(p.s0, 0.0))
        .into()
}

fn keys(event: Event, _: iced::event::Status, _: iced::window::Id) -> Option<Msg> {
    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, physical_key, .. }) = event else { return None };
    use keyboard::key::Named;
    if let keyboard::Key::Named(n) = key.as_ref() {
        return match n {
            Named::Escape => Some(Msg::CloseBars),
            Named::F3 => Some(Msg::FindNext(modifiers.shift())),
            Named::Tab if modifiers.control() => Some(Msg::NextTab(modifiers.shift())),
            Named::PageDown if modifiers.control() => Some(Msg::NextTab(false)),
            Named::PageUp if modifiers.control() => Some(Msg::NextTab(true)),
            _ => None,
        };
    }
    if !modifiers.control() {
        return None;
    }
    let shift = modifiers.shift();
    match key.to_latin(physical_key)? {
        'n' => Some(Msg::New),
        'o' => Some(Msg::OpenBar),
        's' if shift => Some(Msg::SaveAsBar),
        's' => Some(Msg::Save),
        'w' => Some(Msg::CloseTab(usize::MAX)),
        'z' if shift => Some(Msg::Redo),
        'z' => Some(Msg::Undo),
        'y' => Some(Msg::Redo),
        'f' => Some(Msg::FindBar(false)),
        'h' | 'r' => Some(Msg::FindBar(true)),
        'g' | 'l' => Some(Msg::GoToBar),
        'b' => Some(Msg::Side),
        '+' | '=' => Some(Msg::Zoom(1)),
        '-' => Some(Msg::Zoom(-1)),
        '0' => Some(Msg::Zoom(0)),
        'q' => Some(Msg::CloseRequested),
        _ => None,
    }
}

fn subscription(_: &Editor) -> Subscription<Msg> {
    Subscription::batch([
        iced::event::listen_with(keys),
        iced::window::close_requests().map(|_| Msg::CloseRequested),
        iced::time::every(Duration::from_secs(2)).map(|_| Msg::Tick),
    ])
}

fn route(s: &mut Editor, msg: Msg) -> Task<Msg> {
    // Ctrl+W closes the tab in front.
    let msg = match msg {
        Msg::CloseTab(usize::MAX) => Msg::CloseTab(s.cur),
        m => m,
    };
    update(s, msg)
}

fn title(s: &Editor) -> String {
    let d = s.doc();
    format!("{}{} — Text Editor", if d.dirty() { "● " } else { "" }, d.name())
}

pub fn run(files: Vec<String>) -> iced::Result {
    let cfg = Config::load();
    let font = Font::with_name(Box::leak(cfg.font.clone().into_boxed_str()));
    let files: Vec<PathBuf> = files.into_iter().filter(|f| !f.starts_with('-')).map(|f| PathBuf::from(f.strip_prefix("file://").unwrap_or(&f))).collect();
    let window = iced::window::Settings {
        size: iced::Size::new(1100.0, 720.0),
        min_size: Some(iced::Size::new(640.0, 420.0)),
        exit_on_close_request: false,
        platform_specific: iced::window::settings::PlatformSpecific { application_id: "advina-editor".into(), ..Default::default() },
        ..Default::default()
    };
    iced::application(move || Editor::new(files.clone()), route, view)
        .title(title)
        .theme(|_: &Editor| Theme::Dark)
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
    fn offsets_round_trip() {
        let t = "ab\ncdé\n\nx";
        for off in [0, 1, 2, 3, 5, 7, 8, 9, t.len()] {
            let pos = position_of(t, off);
            assert_eq!(offset_of(t, pos), off, "{off} -> {pos:?}");
        }
        assert_eq!(position_of(t, 3), (1, 0));
        assert_eq!(offset_of(t, (3, 0)), 9);
    }

    #[test]
    fn find_goes_round() {
        let t = "foo bar foo";
        assert_eq!(find(t, "foo", 1, true, false), Some((8, 11)));
        assert_eq!(find(t, "foo", 9, true, false), Some((0, 3)));
        assert_eq!(find(t, "FOO", 0, true, false), None);
        assert_eq!(find(t, "FOO", 0, false, false), Some((0, 3)));
        assert_eq!(find(t, "foo", 8, true, true), Some((0, 3)));
        assert_eq!(find(t, "foo", 0, true, true), Some((8, 11)));
        assert_eq!(find(t, "", 0, true, false), None);
    }

    #[test]
    fn replaces_everything() {
        assert_eq!(replace_all("a-A-a", "a", "bb", true), ("bb-A-bb".into(), 2));
        assert_eq!(replace_all("a-A-a", "a", "", false), ("--".into(), 3));
        assert_eq!(count("a-A-a", "a", false), 3);
    }

    #[test]
    fn numbers_and_languages() {
        assert_eq!(gutter(3), "1\n2\n3");
        assert_eq!(gutter(0), "1");
        assert_eq!(language(Some(Path::new("/x/main.rs"))), "Rust");
        assert_eq!(language(Some(Path::new("/x/PKGBUILD"))), "Bash");
        assert_eq!(language(None), "Plain text");
        assert_eq!(token(Some(Path::new("a.desktop"))), "ini");
    }

    #[test]
    fn undo_steps_group_words() {
        let t = Instant::now();
        assert!(new_step(None, t, Kind::Word));
        assert!(!new_step(Some((t, Kind::Word)), t, Kind::Word));
        assert!(new_step(Some((t, Kind::Word)), t, Kind::Space));
        assert!(new_step(Some((t, Kind::Word)), t + Duration::from_secs(2), Kind::Word));
        assert!(new_step(Some((t, Kind::Other)), t, Kind::Other));
    }
}
