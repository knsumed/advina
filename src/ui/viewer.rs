//! The image viewer (`advina viewer [FILE|FOLDER]`): one picture at a time,
//! the others of its folder a key press away. Zoom with the wheel, drag to
//! move around, rotate, slideshow, full screen, set as wallpaper, copy,
//! move to the trash. Every colour comes from the theme, and changes with it.

use super::{icon, pill};
use crate::theme::{Config, Palette};
use iced::widget::{button, column, container, image, keyed_column, row, text, text_input, Space};
use iced::{keyboard, Alignment, Background, Border, Color, ContentFit, Element, Event, Font, Length, Subscription, Task, Theme};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const BAR_INPUT: &str = "viewer-bar-input";
/// Seconds per picture in a slideshow.
const SLIDE: u64 = 4;

// ------------------------------------------------------------------ logic

/// File names the viewer opens (by extension, case ignored).
pub fn is_image(path: &Path) -> bool {
    const EXT: [&str; 17] = ["png", "jpg", "jpeg", "jpe", "jfif", "gif", "webp", "bmp", "ico", "tif", "tiff", "tga", "pnm", "pbm", "pgm", "ppm", "qoi"];
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXT.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The pictures of a folder, in natural name order (img2 before img10).
pub fn siblings(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_image(p)).collect())
        .unwrap_or_default();
    v.sort_by(|a, b| {
        let n = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        crate::files::natural_cmp(&n(a), &n(b))
    });
    v
}

/// The list to browse and where to start, for what was asked to open: a
/// picture (with its folder's other pictures) or a folder.
pub fn browse(target: &Path) -> (Vec<PathBuf>, usize) {
    if target.is_dir() {
        return (siblings(target), 0);
    }
    let dir = target.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut list = siblings(dir);
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let want = canon(target);
    match list.iter().position(|p| canon(p) == want) {
        Some(i) => (list, i),
        None => {
            // Not an image by its name (or unreadable folder): show it alone.
            list = vec![target.to_path_buf()];
            (list, 0)
        }
    }
}

/// Next index going `step` (±1) round the list.
pub fn step(cur: usize, len: usize, step: i32) -> usize {
    if len == 0 {
        return 0;
    }
    (cur as i64 + step as i64).rem_euclid(len as i64) as usize
}

struct Picture {
    path: PathBuf,
    handle: image::Handle,
    /// Size as shown (after rotation).
    w: u32,
    h: u32,
    bytes: u64,
    modified: Option<SystemTime>,
}

/// Reads a picture, upright as its camera meant (EXIF), turned a further
/// `turns` quarter turns clockwise.
fn decode(path: PathBuf, turns: u8) -> Result<Picture, String> {
    use ::image::{ImageDecoder, ImageReader};
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    let reader = ImageReader::open(&path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().ok();
    let mut img = ::image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    img = match turns % 4 {
        1 => img.rotate90(),
        2 => img.rotate180(),
        3 => img.rotate270(),
        _ => img,
    };
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(Picture { handle: image::Handle::from_rgba(w, h, rgba.into_raw()), w, h, bytes: meta.len(), modified: meta.modified().ok(), path })
}

// ------------------------------------------------------------------ state

struct Viewer {
    p: Palette,
    modified: Option<SystemTime>,
    files: Vec<PathBuf>,
    cur: usize,
    pic: Option<Picture>,
    error: Option<String>,
    loading: bool,
    turns: u8,
    /// Changes to throw the zoom and pan away (a new picture, "Fit").
    view_id: u64,
    slideshow: bool,
    fullscreen: bool,
    info: bool,
    /// The "Open" path bar.
    bar: Option<String>,
    note: Option<(String, bool)>,
}

#[derive(Debug, Clone)]
enum Msg {
    Loaded(u64, Result<std::sync::Arc<PictureBox>, String>),
    Go(i32),
    First,
    Last,
    Rotate(bool),
    Fit,
    Slideshow,
    Slide,
    Fullscreen,
    Info,
    OpenBar,
    BarInput(String),
    BarSubmit,
    Escape,
    Wallpaper,
    Copy,
    Trash,
    Dropped(PathBuf),
    Tick,
    Quit,
}

/// A decoded picture passed through messages (which must be Clone + Debug).
struct PictureBox(std::sync::Mutex<Option<Picture>>);

impl std::fmt::Debug for PictureBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Picture")
    }
}

impl Viewer {
    fn new(target: Option<PathBuf>) -> (Self, Task<Msg>) {
        let cfg = Config::load();
        let (files, cur) = target.as_deref().map(browse).unwrap_or_default();
        let mut v = Viewer {
            p: Palette::from_config(&cfg),
            modified: Config::modified(),
            files,
            cur,
            pic: None,
            error: None,
            loading: false,
            turns: 0,
            view_id: 0,
            slideshow: false,
            fullscreen: false,
            info: false,
            bar: None,
            note: None,
        };
        if v.files.is_empty() {
            if let Some(t) = target {
                v.error = Some(format!("No pictures in {}", t.display()));
            }
            return (v, Task::none());
        }
        let task = v.load();
        (v, task)
    }

    fn load(&mut self) -> Task<Msg> {
        let Some(path) = self.files.get(self.cur).cloned() else {
            self.pic = None;
            return Task::none();
        };
        self.loading = true;
        self.view_id += 1;
        let id = self.view_id;
        let turns = self.turns;
        Task::perform(
            async move {
                // Decoding a big photo takes a while: off the window's thread.
                let (tx, rx) = iced::futures::channel::oneshot::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(decode(path, turns));
                });
                rx.await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r)
                    .map(|p| std::sync::Arc::new(PictureBox(std::sync::Mutex::new(Some(p)))))
            },
            move |r| Msg::Loaded(id, r),
        )
    }

    fn open(&mut self, target: &Path) -> Task<Msg> {
        let (files, cur) = browse(target);
        if files.is_empty() {
            self.note = Some((format!("No pictures in {}", target.display()), true));
            return Task::none();
        }
        self.files = files;
        self.cur = cur;
        self.turns = 0;
        self.note = None;
        self.load()
    }

    fn path(&self) -> Option<&PathBuf> {
        self.files.get(self.cur)
    }
}

fn set_fullscreen(on: bool) -> Task<Msg> {
    let mode = if on { iced::window::Mode::Fullscreen } else { iced::window::Mode::Windowed };
    iced::window::latest().and_then(move |id| iced::window::set_mode(id, mode))
}

fn update(s: &mut Viewer, msg: Msg) -> Task<Msg> {
    match msg {
        Msg::Loaded(id, r) => {
            if id != s.view_id {
                return Task::none();
            }
            s.loading = false;
            match r.map(|b| b.0.lock().ok().and_then(|mut p| p.take())) {
                Ok(Some(p)) => {
                    s.pic = Some(p);
                    s.error = None;
                }
                Ok(None) => {}
                Err(e) => {
                    s.pic = None;
                    s.error = Some(format!("Could not open this picture: {e}"));
                }
            }
        }
        Msg::Go(n) => {
            if s.files.len() > 1 {
                s.cur = step(s.cur, s.files.len(), n);
                s.turns = 0;
                return s.load();
            }
        }
        Msg::First | Msg::Last if !s.files.is_empty() => {
            s.cur = if matches!(msg, Msg::First) { 0 } else { s.files.len() - 1 };
            s.turns = 0;
            return s.load();
        }
        Msg::First | Msg::Last => {}
        Msg::Rotate(right) => {
            if s.pic.is_some() {
                s.turns = (s.turns + if right { 1 } else { 3 }) % 4;
                return s.load();
            }
        }
        Msg::Fit => s.view_id += 1,
        Msg::Slideshow => {
            s.slideshow = !s.slideshow && s.files.len() > 1;
        }
        Msg::Slide => {
            if s.slideshow && !s.loading {
                return update(s, Msg::Go(1));
            }
        }
        Msg::Fullscreen => {
            s.fullscreen = !s.fullscreen;
            return set_fullscreen(s.fullscreen);
        }
        Msg::Info => s.info = !s.info,
        Msg::OpenBar => {
            let start = s.path().and_then(|p| p.parent()).map(|d| format!("{}/", d.display())).unwrap_or_else(|| format!("{}/", crate::files::home().display()));
            s.bar = Some(start);
            return iced::widget::operation::focus(BAR_INPUT);
        }
        Msg::BarInput(t) => s.bar = Some(t),
        Msg::BarSubmit => {
            if let Some(t) = s.bar.take() {
                return s.open(&expand(&t));
            }
        }
        Msg::Escape => {
            if s.bar.is_some() {
                s.bar = None;
            } else if s.slideshow {
                s.slideshow = false;
            } else if s.fullscreen {
                s.fullscreen = false;
                return set_fullscreen(false);
            }
        }
        Msg::Wallpaper => {
            if let Some(p) = s.path() {
                Config::set("wallpaper", p.to_string_lossy().to_string());
                s.note = Some(("Set as wallpaper".into(), false));
            }
        }
        Msg::Copy => {
            if let Some(p) = s.path() {
                let ok = std::fs::File::open(p)
                    .ok()
                    .and_then(|f| std::process::Command::new("wl-copy").arg("--type").arg(mime(p)).stdin(f).spawn().ok())
                    .is_some();
                s.note = Some(if ok { ("Copied to the clipboard".into(), false) } else { ("Could not copy (wl-copy missing)".into(), true) });
            }
        }
        Msg::Trash => {
            if let Some(p) = s.path().cloned() {
                match crate::files::trash(&p) {
                    Ok(_) => {
                        s.files.remove(s.cur);
                        s.note = Some((format!("Moved {} to the trash", name(&p)), false));
                        if s.files.is_empty() {
                            s.pic = None;
                            s.cur = 0;
                        } else {
                            s.cur = s.cur.min(s.files.len() - 1);
                            s.turns = 0;
                            return s.load();
                        }
                    }
                    Err(e) => s.note = Some((format!("Could not move to the trash: {e}"), true)),
                }
            }
        }
        Msg::Dropped(p) => return s.open(&p),
        Msg::Tick => {
            let now = Config::modified();
            if now != s.modified {
                s.modified = now;
                s.p = Palette::from_config(&Config::load());
            }
        }
        Msg::Quit => return iced::exit(),
    }
    Task::none()
}

fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("jpg" | "jpeg" | "jpe" | "jfif") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        Some("tif" | "tiff") => "image/tiff",
        _ => "image/png",
    }
}

fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    let p = p.strip_prefix("file://").unwrap_or(p);
    if p == "~" {
        return crate::files::home();
    }
    if let Some(rest) = p.strip_prefix("~/") {
        return crate::files::home().join(rest);
    }
    PathBuf::from(p)
}

// ------------------------------------------------------------------- view

mod paths {
    pub const OPEN: &str = "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";
    pub const PREV: &str = "M15 18l-6-6 6-6";
    pub const NEXT: &str = "M9 18l6-6-6-6";
    pub const LEFT: &str = "M4 12a8 8 0 1 0 2.3-5.7M4 4v4h4";
    pub const RIGHT: &str = "M20 12a8 8 0 1 1-2.3-5.7M20 4v4h-4";
    pub const FIT: &str = "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5";
    pub const PLAY: &str = "M7 5v14l11-7z";
    pub const PAUSE: &str = "M8 5v14M16 5v14";
    pub const FULL: &str = "M8 3H3v5M16 3h5v5M8 21H3v-5M16 21h5v-5";
    pub const INFO: &str = "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v6M12 7.5v.5";
    pub const WALL: &str = "M4 5h16v14H4zM4 15l5-5 4 4 3-3 4 4";
    pub const COPY: &str = "M9 9h11v11H9zM5 15H4V4h11v1";
    pub const TRASH: &str = "M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3";
    pub const PHOTO: &str = "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15.5 8.5h.01";
}

fn tool<'a>(p: Palette, path: &'a str, tip: &'a str, on: bool, msg: Msg) -> Element<'a, Msg> {
    let fg = if on { p.s0 } else { p.text };
    iced::widget::tooltip(
        button(icon(path, fg, 17.0)).padding(8).style(pill(p, on, Color::TRANSPARENT, 12.0)).on_press(msg),
        container(text(tip).size(12).color(p.text)).padding([4, 8]).style(super::card(p.s2, 8.0)),
        iced::widget::tooltip::Position::Bottom,
    )
    .into()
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

fn picture(s: &Viewer) -> Element<'_, Msg> {
    let p = s.p;
    let center = |e: Element<'static, Msg>| container(e).center(Length::Fill).into();
    match (&s.pic, &s.error) {
        (_, Some(e)) => center(text(e.clone()).size(14).color(Color::from_rgb8(0xe8, 0x8a, 0x8a)).into()),
        (Some(pic), None) => {
            let v = image::viewer(pic.handle.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(ContentFit::ScaleDown)
                .min_scale(0.05)
                .max_scale(40.0)
                .scale_step(0.15);
            // A new key throws the zoom and pan away.
            keyed_column([(s.view_id, Element::from(v))]).width(Length::Fill).height(Length::Fill).into()
        }
        (None, None) if s.loading => center(text("Opening…").size(14).color(p.muted).into()),
        (None, None) => center(
            column![
                container(icon(paths::PHOTO, p.s1, 34.0)).center(64).style(super::card(p.accent, 20.0)),
                text("No picture open").size(16).color(p.text),
                text("Press Ctrl+O, or drop a picture here").size(13).color(p.muted),
                button(text("Open…").size(13)).padding([8, 16]).style(pill(p, true, p.s2, 14.0)).on_press(Msg::OpenBar),
            ]
            .spacing(12)
            .align_x(Alignment::Center)
            .into(),
        ),
    }
}

fn info_panel(s: &Viewer) -> Option<Element<'_, Msg>> {
    let pic = s.pic.as_ref().filter(|_| s.info)?;
    let p = s.p;
    let line = |k: &'static str, v: String| column![text(k).size(11).color(p.muted), text(v).size(13).color(p.text)].spacing(2);
    let when = pic.modified.map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
    let folder = pic.path.parent().map(|d| d.display().to_string()).unwrap_or_default();
    let mp = pic.w as f64 * pic.h as f64 / 1_000_000.0;
    Some(
        container(
            column![
                text("Details").size(14).font(Font { weight: iced::font::Weight::Bold, ..Font::default() }).color(p.text),
                line("Name", name(&pic.path)),
                line("Size", format!("{} × {} ({mp:.1} MP)", pic.w, pic.h)),
                line("File", crate::files::human_size(pic.bytes)),
                line("Type", mime(&pic.path).trim_start_matches("image/").to_uppercase()),
                line("Modified", when),
                line("Folder", folder),
            ]
            .spacing(12),
        )
        .padding(16)
        .width(240)
        .height(Length::Fill)
        .style(super::card(p.s1, 14.0))
        .into(),
    )
}

fn view(s: &Viewer) -> Element<'_, Msg> {
    let p = s.p;
    let has = s.pic.is_some();
    let many = s.files.len() > 1;
    let opt = |m: Msg, on: bool| if on { Some(m) } else { None };
    let t = |path: &'static str, tip: &'static str, on: bool, m: Option<Msg>| -> Element<'_, Msg> {
        match m {
            Some(m) => tool(p, path, tip, on, m),
            None => container(icon(path, Color { a: 0.35, ..p.text }, 17.0)).padding(8).into(),
        }
    };
    let logo = container(icon(paths::PHOTO, p.s1, 16.0)).center(28).style(super::card(p.accent, 9.0));
    let title = s.path().map(|f| name(f)).unwrap_or_else(|| "Image Viewer".into());
    let count = if many { format!("{} / {}", s.cur + 1, s.files.len()) } else { String::new() };
    let toolbar = row![
        logo,
        Space::new().width(6),
        t(paths::OPEN, "Open (Ctrl+O)", false, Some(Msg::OpenBar)),
        t(paths::PREV, "Previous (←)", false, opt(Msg::Go(-1), many)),
        t(paths::NEXT, "Next (→)", false, opt(Msg::Go(1), many)),
        Space::new().width(8),
        text(title).size(13).color(p.text),
        text(count).size(12).color(p.muted),
        Space::new().width(Length::Fill),
        t(paths::FIT, "Fit (0)", false, opt(Msg::Fit, has)),
        t(paths::LEFT, "Rotate left (Ctrl+L)", false, opt(Msg::Rotate(false), has)),
        t(paths::RIGHT, "Rotate right (Ctrl+R)", false, opt(Msg::Rotate(true), has)),
        t(if s.slideshow { paths::PAUSE } else { paths::PLAY }, "Slideshow (Space)", s.slideshow, opt(Msg::Slideshow, many)),
        t(paths::WALL, "Set as wallpaper", false, opt(Msg::Wallpaper, has)),
        t(paths::COPY, "Copy (Ctrl+C)", false, opt(Msg::Copy, has)),
        t(paths::TRASH, "Move to trash (Delete)", false, opt(Msg::Trash, has)),
        t(paths::INFO, "Details (I)", s.info, opt(Msg::Info, has)),
        t(paths::FULL, "Full screen (F11)", s.fullscreen, Some(Msg::Fullscreen)),
    ]
    .spacing(2)
    .align_y(Alignment::Center);

    let stage = container(picture(s)).width(Length::Fill).height(Length::Fill).style(super::card(if s.fullscreen { Color::BLACK } else { p.s1 }, if s.fullscreen { 0.0 } else { 14.0 }));
    let mut body = row![stage].spacing(8);
    if let Some(i) = info_panel(s) {
        body = body.push(i);
    }
    let mut main = column![].spacing(8);
    if !s.fullscreen {
        main = main.push(toolbar);
    }
    if let Some(v) = &s.bar {
        let field = text_input("Picture or folder", v).id(BAR_INPUT).on_input(Msg::BarInput).on_submit(Msg::BarSubmit).size(13).padding(0).style(input_style(p));
        main = main.push(
            container(row![text("Open").size(13).color(p.muted), field, button(text("Open").size(12)).padding([6, 12]).style(pill(p, true, p.s2, 12.0)).on_press(Msg::BarSubmit)].spacing(10).align_y(Alignment::Center))
                .padding([6, 12])
                .style(super::card(p.s2, 12.0)),
        );
    }
    main = main.push(body);
    if !s.fullscreen {
        let note: Element<Msg> = match &s.note {
            Some((m, err)) => text(m.clone()).size(12).color(if *err { Color::from_rgb8(0xe8, 0x8a, 0x8a) } else { p.muted }).into(),
            None => text(s.path().map(|f| f.display().to_string()).unwrap_or_default()).size(12).color(p.muted).into(),
        };
        let dims = s.pic.as_ref().map(|x| format!("{} × {}   {}", x.w, x.h, crate::files::human_size(x.bytes))).unwrap_or_default();
        main = main.push(row![note, Space::new().width(Length::Fill), text(dims).size(12).color(p.muted)].padding([0, 4]));
    }
    container(main)
        .padding(if s.fullscreen { 0 } else { 10 })
        .width(Length::Fill)
        .height(Length::Fill)
        .style(super::card(if s.fullscreen { Color::BLACK } else { p.s0 }, 0.0))
        .into()
}

fn keys(event: Event, status: iced::event::Status, _: iced::window::Id) -> Option<Msg> {
    if let Event::Window(iced::window::Event::FileDropped(p)) = event {
        return Some(Msg::Dropped(p));
    }
    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, physical_key, .. }) = event else { return None };
    use keyboard::key::Named;
    if let keyboard::Key::Named(n) = key.as_ref() {
        // Typing in the path bar keeps its own keys.
        if status == iced::event::Status::Captured && !matches!(n, Named::Escape) {
            return None;
        }
        return match n {
            Named::ArrowRight | Named::ArrowDown | Named::PageDown => Some(Msg::Go(1)),
            Named::ArrowLeft | Named::ArrowUp | Named::PageUp | Named::Backspace => Some(Msg::Go(-1)),
            Named::Home => Some(Msg::First),
            Named::End => Some(Msg::Last),
            Named::Space => Some(Msg::Slideshow),
            Named::F11 => Some(Msg::Fullscreen),
            Named::F5 => Some(Msg::Slideshow),
            Named::Delete => Some(Msg::Trash),
            Named::Escape => Some(Msg::Escape),
            _ => None,
        };
    }
    if status == iced::event::Status::Captured {
        return None;
    }
    let c = key.to_latin(physical_key)?;
    if modifiers.control() {
        return match c {
            'o' => Some(Msg::OpenBar),
            'c' => Some(Msg::Copy),
            'l' => Some(Msg::Rotate(false)),
            'r' => Some(Msg::Rotate(true)),
            'q' | 'w' => Some(Msg::Quit),
            _ => None,
        };
    }
    match c {
        '0' | 'f' => Some(Msg::Fit),
        'i' => Some(Msg::Info),
        'r' => Some(Msg::Rotate(true)),
        'l' => Some(Msg::Rotate(false)),
        _ => None,
    }
}

fn subscription(s: &Viewer) -> Subscription<Msg> {
    let mut subs = vec![iced::event::listen_with(keys), iced::time::every(Duration::from_secs(2)).map(|_| Msg::Tick)];
    if s.slideshow {
        subs.push(iced::time::every(Duration::from_secs(SLIDE)).map(|_| Msg::Slide));
    }
    Subscription::batch(subs)
}

fn title(s: &Viewer) -> String {
    match s.path() {
        Some(p) => format!("{} — Image Viewer", name(p)),
        None => "Image Viewer".into(),
    }
}

pub fn run(args: Vec<String>) -> iced::Result {
    let cfg = Config::load();
    let font = Font::with_name(Box::leak(cfg.font.clone().into_boxed_str()));
    let target = args.into_iter().find(|a| !a.starts_with('-')).map(|a| expand(&a));
    let window = iced::window::Settings {
        size: iced::Size::new(1100.0, 760.0),
        min_size: Some(iced::Size::new(520.0, 380.0)),
        platform_specific: iced::window::settings::PlatformSpecific { application_id: "advina-viewer".into(), ..Default::default() },
        ..Default::default()
    };
    iced::application(move || Viewer::new(target.clone()), update, view)
        .title(title)
        .theme(|_: &Viewer| Theme::Dark)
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
    fn knows_pictures() {
        assert!(is_image(Path::new("a/b.PNG")));
        assert!(is_image(Path::new("photo.jpeg")));
        assert!(!is_image(Path::new("notes.txt")));
        assert!(!is_image(Path::new("png")));
    }

    #[test]
    fn steps_go_round() {
        assert_eq!(step(0, 3, -1), 2);
        assert_eq!(step(2, 3, 1), 0);
        assert_eq!(step(1, 3, 1), 2);
        assert_eq!(step(0, 0, 1), 0);
    }

    #[test]
    fn browses_the_folder() {
        let dir = std::env::temp_dir().join(format!("advina-viewer-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["img10.png", "img2.png", "img1.jpg", "notes.txt"] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        let (list, i) = browse(&dir.join("img2.png"));
        let names: Vec<String> = list.iter().map(|p| name(p)).collect();
        assert_eq!(names, ["img1.jpg", "img2.png", "img10.png"]);
        assert_eq!(i, 1);
        let (list, i) = browse(&dir);
        assert_eq!((list.len(), i), (3, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decodes_and_turns() {
        let dir = std::env::temp_dir().join(format!("advina-viewer-dec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("wide.png");
        ::image::RgbaImage::from_pixel(4, 2, ::image::Rgba([1, 2, 3, 255])).save(&f).unwrap();
        let p = decode(f.clone(), 0).unwrap();
        assert_eq!((p.w, p.h), (4, 2));
        let p = decode(f, 1).unwrap();
        assert_eq!((p.w, p.h), (2, 4));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
