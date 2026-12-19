//! Desktop widgets, as in the mockup: system usage (top right), now playing
//! and the weather (bottom left), synced lyrics (bottom right), notes to type in
//! (top left). Each one is a
//! small layer surface on the bottom layer: above the wallpaper, under the
//! windows, and the bare desktop around them still gets its right-click menu.

use super::{icon, icon_filled, scallop_points_turned};
use crate::sys::{self, Track};
use crate::theme::{Config, Palette};
use crate::widgetdata::{self as data, Sky, Weather};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{button, column, container, row, stack, text, text_editor, Space};
use iced::window::Id;
use iced::{mouse, Alignment, Background, Border, Color, Element, Font, Length, Point, Rectangle, Renderer, Subscription, Task, Theme};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer, NewLayerShellSettings, OutputOption};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;
use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Usage,
    Music,
    Weather,
    Lyrics,
    Notes,
}

pub const KINDS: [Kind; 5] = [Kind::Usage, Kind::Music, Kind::Weather, Kind::Lyrics, Kind::Notes];

impl Kind {
    /// Its config key.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Usage => "widget_usage",
            Kind::Music => "widget_music",
            Kind::Weather => "widget_weather",
            Kind::Lyrics => "widget_lyrics",
            Kind::Notes => "widget_notes",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Usage => "System usage",
            Kind::Music => "Music",
            Kind::Weather => "Weather",
            Kind::Lyrics => "Lyrics",
            Kind::Notes => "Notes",
        }
    }

    fn value(self, cfg: &Config) -> &str {
        match self {
            Kind::Usage => &cfg.widget_usage,
            Kind::Music => &cfg.widget_music,
            Kind::Weather => &cfg.widget_weather,
            Kind::Lyrics => &cfg.widget_lyrics,
            Kind::Notes => &cfg.widget_notes,
        }
    }

    pub fn shown(self, cfg: &Config) -> bool {
        self.value(cfg).trim() != "off"
    }

    /// Where it was put by hand: (x, y), each 0-1 across the free room.
    pub fn spot(self, cfg: &Config) -> Option<(f32, f32)> {
        let (x, y) = self.value(cfg).split_once(',')?;
        let (x, y) = (x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?);
        (x.is_finite() && y.is_finite()).then(|| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
    }

    pub fn size(self) -> (u32, u32) {
        size(self)
    }
}

/// The logical size of the main screen, if the compositor says.
pub fn screen() -> Option<(i32, i32)> {
    let outs = crate::displays::outputs();
    let o = outs.iter().find(|o| o.enabled && o.primary).or_else(|| outs.iter().find(|o| o.enabled))?;
    let (w, h) = crate::displays::DisplayConfig::of(o).logical_size();
    (w > 0 && h > 0).then_some((w, h))
}

/// Where a widget's top-left corner may go on a `w`×`h` screen, clear of
/// the bar: (left, top, room across, room down).
pub fn room(cfg: &Config, kind: Kind, (w, h): (i32, i32)) -> (i32, i32, i32, i32) {
    let (kw, kh) = size(kind);
    let bar = cfg.bar_thickness() as i32 + 8;
    // Never quite against the edge.
    const INSET: i32 = 12;
    let (mut x0, mut y0, mut x1, mut y1) = (INSET, INSET, w - INSET, h - INSET);
    match cfg.bar_position.as_str() {
        "bottom" => y1 -= bar,
        "left" => x0 += bar,
        "right" => x1 -= bar,
        _ => y0 += bar,
    }
    (x0, y0, (x1 - x0 - kw as i32).max(0), (y1 - y0 - kh as i32).max(0))
}

/// Top-left corner of a widget on a `w`×`h` screen.
pub fn corner(cfg: &Config, kind: Kind, (w, h): (i32, i32)) -> (i32, i32) {
    let (kw, kh) = size(kind);
    let (room_x, room_y) = ((w - kw as i32).max(0), (h - kh as i32).max(0));
    if let Some((fx, fy)) = kind.spot(cfg) {
        let (x0, y0, rx, ry) = room(cfg, kind, (w, h));
        return (x0 + (fx * rx as f32).round() as i32, y0 + (fy * ry as f32).round() as i32);
    }
    let (anchor, (t, r, b, l)) = usual_place(cfg, kind);
    let x = if anchor.contains(Anchor::Right) { w - r - kw as i32 } else { l };
    let y = if anchor.contains(Anchor::Bottom) { h - b - kh as i32 } else { t };
    (x.clamp(0, room_x), y.clamp(0, room_y))
}

/// What decides where the widgets go: the daemon starts again when it changes.
fn layout_key(cfg: &Config) -> String {
    format!("{}/{}", cfg.bar_position, cfg.bar_size)
}

const USAGE: (u32, u32) = (3 * 104 + 2 * 12, 104);
const MUSIC: (u32, u32) = (470, 180);
const WEATHER: (u32, u32) = (260, 280);
const LYRICS: (u32, u32) = (300, 292);
const NOTES: (u32, u32) = (300, 250);
const EDGE: i32 = 28;

const LINES: &str = "M4 7h16M4 12h10M4 17h13";
const PREV: &str = "M6 5h2v14H6zM20 5v14L9 12z";
const BACK10: &str = "M12 6v12L4 12zM20 6v12l-8-6z";
const FWD10: &str = "M12 6v12l8-6zM4 6v12l8-6z";
const NEXT: &str = "M16 5h2v14h-2zM4 5v14l11-7z";

struct Widgets {
    p: Palette,
    cfg: Config,
    ids: HashMap<Id, Kind>,
    cpu_last: Option<(u64, u64)>,
    cpu: u8,
    /// GPU use, or disk use where the GPU says nothing (label, value).
    third: (&'static str, u8),
    ram: u8,
    track: Option<Track>,
    /// When `track` was read, to move the position on smoothly between reads.
    track_at: Instant,
    angle: f32,
    weather: Option<Weather>,
    weather_busy: bool,
    /// Lyrics of (title, artist); empty when there are none.
    lyrics: Option<((String, String), Vec<(f32, String)>)>,
    lyrics_busy: bool,
    /// After LRCLIB could not be reached: not before then.
    lyrics_retry: Option<Instant>,
    ticks: u64,
    /// Where the pointer last was inside each widget (for grabbing).
    inside: HashMap<Kind, Point>,
    /// A widget being dragged across the desktop.
    drag: Option<Drag>,
    /// The widget whose right-click menu is open.
    menu: Option<Id>,
    /// When the settings file last changed (to follow Settings at once).
    modified: Option<SystemTime>,
    /// The notes widget's text, and when it was last typed in (saved a moment later).
    notes: text_editor::Content,
    notes_dirty: Option<Instant>,
}

/// While dragging, the widget's surface covers the whole screen (so it keeps
/// the pointer) and draws the card under it.
#[derive(Debug, Clone, Copy)]
struct Drag {
    kind: Kind,
    id: Id,
    /// The card's top-left corner on the screen.
    at: (f32, f32),
    /// The surface has become full-screen.
    full: bool,
    moved: bool,
    /// The first pointer position seen once full-screen, and where the card
    /// was then. The card follows the pointer's movement from there: while
    /// the button is held, the compositor may still give positions relative
    /// to where the widget was when pressed, so they are not screen positions.
    base: Option<(Point, (f32, f32))>,
}

#[to_layer_message(multi)]
#[derive(Debug, Clone)]
enum Msg {
    Tick,
    Frame,
    Player(&'static [&'static str]),
    Weather(Option<Weather>),
    Lyrics((String, String), Option<Vec<(f32, String)>>),
    /// The pointer moved inside a widget.
    Inside(Kind, Point),
    /// Pressed on a widget's free space: start dragging it.
    Grab(Id),
    /// While dragging: the surface was resized, the pointer moved, the button let go.
    DragResized(Id),
    DragMove(Id, Point),
    Drop,
    /// Right-click menu: open, close, remove the widget, put it back in its usual place.
    Menu(Id),
    MenuClose,
    Remove(Kind),
    UsualPlace(Kind),
    /// Look whether Settings changed the widgets.
    Watch,
    /// Typing in the notes.
    Notes(text_editor::Action),
}

/// Where a widget goes: where it was put by hand, or its usual place.
fn place(cfg: &Config, kind: Kind, screen: Option<(i32, i32)>) -> (Anchor, (i32, i32, i32, i32)) {
    match (kind.spot(cfg), screen) {
        (Some(_), Some(scr)) => {
            let (x, y) = corner(cfg, kind, scr);
            (Anchor::Top | Anchor::Left, (y, 0, 0, x))
        }
        _ => usual_place(cfg, kind),
    }
}

/// Where each widget goes, clear of the bar: (anchor, margin top/right/bottom/left).
fn usual_place(cfg: &Config, kind: Kind) -> (Anchor, (i32, i32, i32, i32)) {
    let bar = cfg.bar_thickness() as i32 + 8;
    let off = |side: &str| if cfg.bar_position == side { bar } else { 0 };
    let (t, r, b, l) = (off("top") + 20, off("right") + EDGE, off("bottom") + EDGE, off("left") + EDGE);
    match kind {
        Kind::Usage => (Anchor::Top | Anchor::Right, (t, r, 0, 0)),
        Kind::Music => (Anchor::Bottom | Anchor::Left, (0, 0, b, l)),
        Kind::Weather => (Anchor::Bottom | Anchor::Left, (0, 0, b, l + MUSIC.0 as i32 + 14)),
        Kind::Lyrics => (Anchor::Bottom | Anchor::Right, (0, r, b, 0)),
        Kind::Notes => (Anchor::Top | Anchor::Left, (t, 0, 0, l)),
    }
}

fn size(kind: Kind) -> (u32, u32) {
    match kind {
        Kind::Usage => USAGE,
        Kind::Music => MUSIC,
        Kind::Weather => WEATHER,
        Kind::Lyrics => LYRICS,
        Kind::Notes => NOTES,
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.ok()
}

impl Widgets {
    fn new() -> (Self, Task<Msg>) {
        let cfg = Config::load();
        OPACITY.store(cfg.widget_opacity, std::sync::atomic::Ordering::Relaxed);
        let mut s = Widgets {
            p: Palette::from_config(&cfg),
            cfg: cfg.clone(),
            ids: HashMap::new(),
            cpu_last: data::cpu_sample(),
            cpu: 0,
            third: ("GPU", 0),
            ram: data::mem_percent().unwrap_or(0),
            track: sys::track(),
            track_at: Instant::now(),
            angle: 0.0,
            weather: data::cached_weather(),
            weather_busy: false,
            lyrics: None,
            lyrics_busy: false,
            lyrics_retry: None,
            ticks: 0,
            inside: HashMap::new(),
            drag: None,
            menu: None,
            modified: Config::modified(),
            notes: text_editor::Content::with_text(&read_notes()),
            notes_dirty: None,
        };
        s.read_third();
        let mut tasks = Vec::new();
        let scr = screen();
        for kind in KINDS.into_iter().filter(|k| k.shown(&cfg)) {
            let (anchor, margin) = place(&cfg, kind, scr);
            let (id, task) = Msg::layershell_open(NewLayerShellSettings {
                size: Some(size(kind)),
                layer: Layer::Bottom,
                anchor,
                exclusive_zone: Some(-1),
                margin: Some(margin),
                // The notes take the keyboard when clicked.
                keyboard_interactivity: if kind == Kind::Notes { KeyboardInteractivity::OnDemand } else { KeyboardInteractivity::None },
                output_option: OutputOption::Active,
                events_transparent: false,
                namespace: Some("advina-widgets".into()),
            });
            s.ids.insert(id, kind);
            tasks.push(task);
        }
        tasks.push(s.refresh_weather());
        tasks.push(s.refresh_lyrics());
        (s, Task::batch(tasks))
    }

    /// Save the notes now if they were typed in (before the daemon quits).
    fn flush_notes(&mut self) {
        if self.notes_dirty.take().is_some() {
            write_notes(&self.notes.text());
        }
    }

    /// Follow the settings file: move, remove or add widgets at once.
    fn apply_config(&mut self) -> Task<Msg> {
        self.flush_notes();
        let cfg = Config::load();
        if !cfg.widgets || KINDS.iter().all(|k| !k.shown(&cfg)) {
            std::process::exit(0);
        }
        let added = KINDS.iter().any(|k| k.shown(&cfg) && !self.ids.values().any(|v| v == k));
        // A moved bar or a widget turned on: start again in the right places.
        if added || layout_key(&cfg) != layout_key(&self.cfg) {
            sys::release_instance("widgets");
            sys::spawn(&sys::self_exe(), &["widgets"]);
            std::process::exit(0);
        }
        self.p = Palette::from_config(&cfg);
        OPACITY.store(cfg.widget_opacity, std::sync::atomic::Ordering::Relaxed);
        self.cfg = cfg;
        let scr = screen();
        let mut tasks = Vec::new();
        let ids: Vec<(Id, Kind)> = self.ids.iter().map(|(i, k)| (*i, *k)).collect();
        for (id, kind) in ids {
            if self.drag.is_some_and(|d| d.id == id) {
                continue;
            }
            if !kind.shown(&self.cfg) {
                self.ids.remove(&id);
                if self.menu == Some(id) {
                    self.menu = None;
                }
                tasks.push(Task::done(Msg::RemoveWindow(id)));
                continue;
            }
            let (anchor, margin) = place(&self.cfg, kind, scr);
            tasks.push(Task::done(Msg::AnchorSizeChange { id, anchor, size: size(kind) }));
            tasks.push(Task::done(Msg::MarginChange { id, margin }));
        }
        Task::batch(tasks)
    }

    fn read_third(&mut self) {
        self.third = match data::gpu_percent() {
            Some(g) => ("GPU", g),
            None => ("DISK", data::disk_percent().unwrap_or(0)),
        };
    }

    /// Fetch the forecast when there is none, it is 30 minutes old, or the
    /// place was changed in Settings.
    fn refresh_weather(&mut self) -> Task<Msg> {
        let place = self.cfg.weather_place.clone();
        let may_locate = self.cfg.location;
        if place.trim().is_empty() && !may_locate {
            self.weather = None;
            return Task::none();
        }
        let stale = match &self.weather {
            None => true,
            Some(w) => chrono::Utc::now().timestamp() - w.at > 30 * 60 || w.asked != place,
        };
        if !stale || self.weather_busy {
            return Task::none();
        }
        self.weather_busy = true;
        Task::perform(blocking(move || data::fetch_weather(&place, may_locate)), |w| Msg::Weather(w.flatten()))
    }

    fn refresh_lyrics(&mut self) -> Task<Msg> {
        let Some(t) = &self.track else { return Task::none() };
        let key = (t.title.clone(), t.artist.clone());
        if key.0.is_empty() || self.lyrics_busy || self.lyrics.as_ref().is_some_and(|l| l.0 == key) {
            return Task::none();
        }
        if self.lyrics_retry.is_some_and(|at| Instant::now() < at) {
            return Task::none();
        }
        self.lyrics_retry = None;
        self.lyrics_busy = true;
        let length = t.length;
        let k = key.clone();
        Task::perform(blocking(move || data::fetch_lyrics(&k.0, &k.1, length)), move |l| Msg::Lyrics(key.clone(), l.flatten()))
    }

    /// Where the song is now, moving on between reads.
    fn position(&self) -> f32 {
        match &self.track {
            Some(t) if t.playing => (t.position + self.track_at.elapsed().as_secs_f32()).min(t.length.max(t.position)),
            Some(t) => t.position,
            None => 0.0,
        }
    }

    fn update(&mut self, m: Msg) -> Task<Msg> {
        match m {
            Msg::Tick => {
                if self.notes_dirty.is_some_and(|t| t.elapsed() >= Duration::from_millis(400)) {
                    self.flush_notes();
                }
                if self.cfg.game_pause_widgets && sys::game_on() {
                    return Task::none();
                }
                self.ticks += 1;
                if let Some(now) = data::cpu_sample() {
                    if let Some(before) = self.cpu_last {
                        self.cpu = data::cpu_percent(before, now);
                    }
                    self.cpu_last = Some(now);
                }
                self.ram = data::mem_percent().unwrap_or(self.ram);
                if self.ticks % 3 == 0 {
                    self.read_third();
                }
                self.track = sys::track();
                self.track_at = Instant::now();
                return Task::batch([self.refresh_weather(), self.refresh_lyrics()]);
            }
            Msg::Inside(kind, pt) => {
                if self.drag.is_none() {
                    self.inside.insert(kind, pt);
                }
            }
            Msg::Watch => {
                let now = Config::modified();
                if now != self.modified {
                    self.modified = now;
                    return self.apply_config();
                }
            }
            Msg::Menu(id) => {
                if self.drag.is_none() {
                    self.menu = Some(id);
                }
            }
            Msg::MenuClose => self.menu = None,
            Msg::Notes(action) => {
                let edit = action.is_edit();
                self.notes.perform(action);
                if edit {
                    self.notes_dirty = Some(Instant::now());
                }
            }
            Msg::Remove(kind) => {
                self.menu = None;
                Config::set(kind.key(), "off");
                self.modified = Config::modified();
                return self.apply_config();
            }
            Msg::UsualPlace(kind) => {
                self.menu = None;
                Config::set(kind.key(), "");
                self.modified = Config::modified();
                return self.apply_config();
            }
            Msg::Grab(id) => {
                self.menu = None;
                let Some(&kind) = self.ids.get(&id) else { return Task::none() };
                let Some(scr) = screen() else { return Task::none() };
                if self.drag.is_some() {
                    return Task::none();
                }
                let (x, y) = corner(&self.cfg, kind, scr);
                self.drag = Some(Drag { kind, id, at: (x as f32, y as f32), full: false, moved: false, base: None });
                // Cover the whole screen, above the windows, while dragging.
                return Task::batch([
                    Task::done(Msg::LayerChange { id, layer: Layer::Top }),
                    Task::done(Msg::ExclusiveZoneChange { id, zone_size: -1 }),
                    Task::done(Msg::MarginChange { id, margin: (0, 0, 0, 0) }),
                    Task::done(Msg::AnchorSizeChange { id, anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right, size: (0, 0) }),
                ]);
            }
            Msg::DragResized(id) => {
                if let Some(d) = self.drag.as_mut().filter(|d| d.id == id) {
                    d.full = true;
                }
            }
            Msg::DragMove(id, pt) => {
                let scr = screen();
                if let (Some(d), Some(scr)) = (self.drag.as_mut().filter(|d| d.id == id && d.full), scr) {
                    let (x0, y0, rx, ry) = room(&self.cfg, d.kind, scr);
                    let (p0, at0) = *d.base.get_or_insert((pt, d.at));
                    let x = (at0.0 + pt.x - p0.x).clamp(x0 as f32, (x0 + rx) as f32);
                    let y = (at0.1 + pt.y - p0.y).clamp(y0 as f32, (y0 + ry) as f32);
                    d.moved |= (x - d.at.0).abs() + (y - d.at.1).abs() > 0.5;
                    d.at = (x, y);
                }
            }
            Msg::Drop => {
                let Some(d) = self.drag.take() else { return Task::none() };
                if d.moved {
                    if let Some(scr) = screen() {
                        let (x0, y0, rx, ry) = room(&self.cfg, d.kind, scr);
                        let fx = ((d.at.0 - x0 as f32) / rx.max(1) as f32).clamp(0.0, 1.0);
                        let fy = ((d.at.1 - y0 as f32) / ry.max(1) as f32).clamp(0.0, 1.0);
                        Config::set(d.kind.key(), format!("{fx:.3},{fy:.3}"));
                        // Already in place: no need to start again.
                        self.cfg = Config::load();
                        self.modified = Config::modified();
                    }
                }
                let (anchor, margin) = place(&self.cfg, d.kind, screen());
                let id = d.id;
                return Task::batch([
                    Task::done(Msg::AnchorSizeChange { id, anchor, size: size(d.kind) }),
                    Task::done(Msg::MarginChange { id, margin }),
                    Task::done(Msg::ExclusiveZoneChange { id, zone_size: -1 }),
                    Task::done(Msg::LayerChange { id, layer: Layer::Bottom }),
                ]);
            }
            Msg::Frame => {
                // One turn every 8 seconds, as in the mockup.
                self.angle = (self.angle + std::f32::consts::TAU * 0.05 / 8.0) % std::f32::consts::TAU;
            }
            Msg::Player(args) => {
                sys::spawn("playerctl", args);
                std::thread::sleep(Duration::from_millis(120));
                self.track = sys::track();
                self.track_at = Instant::now();
            }
            Msg::Weather(w) => {
                self.weather_busy = false;
                if let Some(w) = w {
                    self.weather = Some(w);
                } else if let Some(w) = self.weather.as_mut() {
                    // Offline: keep what we have, try again later.
                    w.at = chrono::Utc::now().timestamp() - 20 * 60;
                    w.asked = self.cfg.weather_place.clone();
                }
            }
            Msg::Lyrics(key, l) => {
                self.lyrics_busy = false;
                match l {
                    Some(l) => self.lyrics = Some((key, l)),
                    // Not reached (offline): ask again in a while.
                    None => self.lyrics_retry = Some(Instant::now() + Duration::from_secs(30)),
                }
            }
            _ => {}
        }
        Task::none()
    }
}

// ---------------------------------------------------------------- drawing

/// A scalloped shape with an optional usage ring, as on the mockup's badges.
struct Badge {
    fill: Color,
    n: u32,
    amp: f32,
    ring: Option<(Color, f32)>,
}

impl<M> canvas::Program<M> for Badge {
    type State = ();
    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, b: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, b.size());
        let s = b.width.min(b.height);
        let c = Point::new(b.width / 2.0, b.height / 2.0);
        f.fill(&poly(&scallop_points_turned(c.x, c.y, s / 2.0, self.n, self.amp, 0.0)), self.fill);
        if let Some((color, frac)) = self.ring {
            let r = s * 0.4;
            let start = -std::f32::consts::FRAC_PI_2;
            let path = Path::new(|p| {
                let steps = (frac * 120.0).ceil().max(1.0) as usize;
                for i in 0..=steps {
                    let a = start + std::f32::consts::TAU * frac * i as f32 / steps as f32;
                    let pt = Point::new(c.x + r * a.cos(), c.y + r * a.sin());
                    if i == 0 { p.move_to(pt) } else { p.line_to(pt) }
                }
            });
            if frac > 0.0 {
                f.stroke(&path, Stroke::default().with_color(color).with_width(s * 0.04).with_line_cap(canvas::LineCap::Round));
            }
        }
        vec![f.into_geometry()]
    }
}

fn poly(pts: &[Point]) -> Path {
    Path::new(|b| {
        b.move_to(pts[0]);
        for p in &pts[1..] {
            b.line_to(*p);
        }
        b.close();
    })
}

/// The record that turns while music plays, with its tone arm.
struct Disc {
    p: Palette,
    angle: f32,
}

impl<M> canvas::Program<M> for Disc {
    type State = ();
    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, b: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let p = self.p;
        let mut f = Frame::new(renderer, b.size());
        let u = b.width.min(b.height) / 100.0;
        let c = Point::new(50.0 * u, 50.0 * u);
        let shape = poly(&scallop_points_turned(c.x, c.y, 50.0 * u, 12, 0.09, self.angle));
        f.fill(&shape, p.s2);
        f.stroke(&shape, Stroke::default().with_color(p.accent).with_width(1.6 * u));
        for (r, a) in [(34.0, 0.35), (28.0, 0.5), (22.0, 0.35)] {
            f.stroke(&Path::circle(c, r * u), Stroke::default().with_color(Color { a, ..p.accent }).with_width(u));
        }
        // A mark on the label shows it turning.
        let mark = Point::new(c.x + 7.0 * u * self.angle.cos(), c.y + 7.0 * u * self.angle.sin());
        f.fill(&Path::circle(c, 12.0 * u), p.accent);
        f.fill(&Path::circle(mark, 1.6 * u), Color { a: 0.5, ..p.s1 });
        f.fill(&Path::circle(c, 3.0 * u), p.s1);
        let arm = Path::line(Point::new(86.0 * u, 8.0 * u), Point::new(60.0 * u, 44.0 * u));
        f.stroke(&arm, Stroke::default().with_color(p.accent).with_width(3.5 * u).with_line_cap(canvas::LineCap::Round));
        f.fill(&Path::circle(Point::new(86.0 * u, 8.0 * u), 5.0 * u), p.accent);
        vec![f.into_geometry()]
    }
}

/// Progress as a wave up to where the song is, then a flat line.
struct Wave {
    p: Palette,
    frac: f32,
    amp: f32,
    period: f32,
    knob: bool,
    /// Moves the wave along while playing.
    phase: f32,
}

impl<M> canvas::Program<M> for Wave {
    type State = ();
    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, b: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let p = self.p;
        let mut f = Frame::new(renderer, b.size());
        let cy = b.height / 2.0;
        let w = b.width - 4.0;
        let x1 = 2.0 + w * self.frac.clamp(0.0, 1.0);
        let wave = Path::new(|pb| {
            let mut x = 2.0;
            pb.move_to(Point::new(x, cy));
            while x <= x1 {
                pb.line_to(Point::new(x, cy + ((x / self.period + self.phase) * std::f32::consts::TAU).sin() * self.amp));
                x += 2.0;
            }
        });
        let round = |c: Color, wd: f32| Stroke::default().with_color(c).with_width(wd).with_line_cap(canvas::LineCap::Round);
        f.stroke(&Path::line(Point::new(x1 + 4.0, cy), Point::new(2.0 + w, cy)), round(p.s3, 3.0));
        if x1 > 3.0 {
            f.stroke(&wave, round(p.accent, 3.0));
        }
        if self.knob {
            f.fill(&Path::rounded_rectangle(Point::new(x1 - 2.5, 0.0), iced::Size::new(5.0, b.height), 2.5.into()), p.text);
        }
        vec![f.into_geometry()]
    }
}

fn bold() -> Font {
    Font { weight: iced::font::Weight::Bold, ..Font::default() }
}

fn semibold() -> Font {
    Font { weight: iced::font::Weight::Semibold, ..Font::default() }
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Card opacity from the settings, in percent.
static OPACITY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(94);

fn card_alpha() -> f32 {
    OPACITY.load(std::sync::atomic::Ordering::Relaxed).min(100) as f32 / 100.0
}

/// The rounded card every widget sits on.
fn card<'a>(p: Palette, content: impl Into<Element<'a, Msg>>, pad: [f32; 4]) -> Element<'a, Msg> {
    container(content)
        .padding(iced::Padding { top: pad[0], right: pad[1], bottom: pad[2], left: pad[3] })
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(p.panel_alpha(card_alpha()))),
            text_color: Some(p.text),
            border: Border { radius: 40.0.into(), ..Border::default() },
            ..container::Style::default()
        })
        .into()
}

fn usage(s: &Widgets) -> Element<'_, Msg> {
    let p = s.p;
    // (label, value, n waves, fill, text colour)
    let items = [("CPU", s.cpu, 12, p.s1, p.text), (s.third.0, s.third.1, 8, p.accent, p.s1), ("RAM", s.ram, 10, p.s2, p.text)];
    row(items.into_iter().map(|(k, v, n, fill, fg)| {
        let ring = if fg == p.s1 { Color::from_rgba8(30, 25, 22, 0.35) } else { Color { a: 0.85, ..p.accent } };
        let label = column![text(format!("{v}%")).size(26).font(bold()).color(fg), text(k).size(12).color(Color { a: 0.8, ..fg })].align_x(Alignment::Center).spacing(4);
        stack![
            canvas::Canvas::new(Badge { fill, n, amp: 0.08, ring: Some((ring, v as f32 / 100.0)) }).width(104).height(104),
            container(label).center(104),
        ]
        .into()
    }))
    .spacing(12)
    .into()
}

fn round_button<'a>(p: Palette, glyph: &'static str, args: &'static [&'static str], main: bool) -> Element<'a, Msg> {
    let (w, h) = if main { (60.0, 40.0) } else { (34.0, 34.0) };
    let fg = if main { p.s1 } else { p.text };
    button(container(icon_filled(glyph, fg, if main { 16.0 } else { 14.0 })).center(Length::Fill))
        .width(w)
        .height(h)
        .padding(0)
        .style(move |_, st| button::Style {
            background: Some(Background::Color(match (main, st) {
                (true, _) => p.accent,
                (false, button::Status::Hovered) => p.s2,
                _ => p.s1,
            })),
            border: Border { radius: (h / 2.0).into(), ..Border::default() },
            ..button::Style::default()
        })
        .on_press(Msg::Player(args))
        .into()
}

fn music(s: &Widgets) -> Element<'_, Msg> {
    let p = s.p;
    let (title, sub, frac, playing) = match &s.track {
        Some(t) => (
            short(if t.title.is_empty() { "Unknown title" } else { &t.title }, 30),
            short(&t.artist, 40),
            if t.length > 0.0 { s.position() / t.length } else { 0.0 },
            t.playing,
        ),
        None => ("Nothing playing".into(), "Start music in any player".into(), 0.0, false),
    };
    let play = if playing { super::icon::PAUSE } else { super::icon::PLAY };
    let controls = row![
        round_button(p, PREV, &["previous"], false),
        round_button(p, BACK10, &["position", "10-"], false),
        round_button(p, play, &["play-pause"], true),
        round_button(p, FWD10, &["position", "10+"], false),
        round_button(p, NEXT, &["next"], false),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let mut info = column![text(title).size(19).font(semibold()).color(p.text)].spacing(2);
    if !sub.is_empty() {
        info = info.push(text(sub).size(12).color(p.muted));
    }
    let wave = canvas::Canvas::new(Wave { p, frac, amp: 5.0, period: 12.0, knob: true, phase: -s.angle * 3.0 }).width(Length::Fill).height(20);
    let right = column![info, wave, controls].spacing(12).width(Length::Fill);
    card(
        p,
        row![canvas::Canvas::new(Disc { p, angle: s.angle }).width(148).height(148), right].spacing(20).align_y(Alignment::Center),
        [16.0, 22.0, 16.0, 16.0],
    )
}

fn weather(s: &Widgets) -> Element<'_, Msg> {
    let p = s.p;
    let deg = |t: f32| format!("{}°", t.round() as i32);
    let (temp, line1, line2, art) = match &s.weather {
        Some(w) => {
            let today = w.days.first().map(|d| format!(" · {} / {}", deg(d.hi), deg(d.lo))).unwrap_or_default();
            let place = if w.place.is_empty() { today.trim_start_matches(" · ").to_string() } else { format!("{}{today}", short(&w.place, 14)) };
            (deg(w.temp), data::describe(w.code).to_string(), place, sky_art(data::sky(w.code), w.day))
        }
        None => {
            let msg = if s.weather_busy {
                "Looking at the sky…"
            } else if !s.cfg.location && s.cfg.weather_place.trim().is_empty() {
                "Type your town in Settings"
            } else {
                "Shows once online"
            };
            ("—".to_string(), msg.to_string(), String::new(), sky_art(Sky::Cloud, true))
        }
    };
    // Each piece sits at a fixed spot along the tilted capsule.
    let at = |top: f32, left: f32, e: Element<'static, Msg>| -> Element<'static, Msg> {
        container(e).padding(iced::Padding { top, left, right: 0.0, bottom: 0.0 }).width(Length::Fill).height(Length::Fill).into()
    };
    let centered = |t: String, size: f32, w: f32, c: Color, f: Font| -> Element<'static, Msg> {
        text(t).size(size).font(f).color(c).width(w).align_x(Alignment::Center).into()
    };
    let art = iced::widget::svg(iced::widget::svg::Handle::from_memory(art.into_bytes())).width(100).height(93);
    stack![
        canvas::Canvas::new(Capsule { color: p.panel_alpha(card_alpha()) }).width(Length::Fill).height(Length::Fill),
        at(66.0, 98.0, centered(temp, 46.0, 130.0, p.text, bold())),
        at(124.0, 53.0, column![centered(line1, 13.0, 150.0, p.text, Font::default()), centered(line2, 11.0, 150.0, p.muted, Font::default())].spacing(2).into()),
        at(156.0, 50.0, art.into()),
    ]
    .into()
}

/// The weather's tilted capsule, rounded at both ends.
struct Capsule {
    color: Color,
}

impl<M> canvas::Program<M> for Capsule {
    type State = ();
    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, b: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, b.size());
        let (w, l) = (140.0_f32, 240.0_f32);
        f.with_save(|f| {
            f.translate(iced::Vector::new(b.width / 2.0, b.height / 2.0));
            f.rotate(38.0_f32.to_radians());
            f.fill(&Path::rounded_rectangle(Point::new(-w / 2.0, -l / 2.0), iced::Size::new(w, l), (w / 2.0).into()), self.color);
        });
        vec![f.into_geometry()]
    }
}

/// A soft, coloured picture of the sky (moon instead of sun at night).
fn sky_art(sky: Sky, day: bool) -> String {
    const DEFS: &str = r##"<defs><linearGradient id="m" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#E4ECFF"/><stop offset="1" stop-color="#9CB4E6"/></linearGradient><radialGradient id="s" cx="0.4" cy="0.35" r="0.7"><stop offset="0" stop-color="#FFF1A8"/><stop offset="1" stop-color="#F4A640"/></radialGradient><linearGradient id="c" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#FFFFFF"/><stop offset="1" stop-color="#C9CED8"/></linearGradient><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#B8BDC8"/><stop offset="1" stop-color="#8A909C"/></linearGradient><linearGradient id="d" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#8E8A9C"/><stop offset="1" stop-color="#5C5868"/></linearGradient></defs>"##;
    let cloud = |dx: i32, dy: i32, fill: &str| {
        format!(r##"<g transform="translate({dx} {dy})"><path d="M60 116h62a18 18 0 0 0 2-36 26 26 0 0 0-49-6 20 20 0 0 0-15 42z" fill="url(#{fill})"/></g>"##)
    };
    let light = |x: i32, y: i32, r: i32| {
        if day {
            format!(r##"<circle cx="{x}" cy="{y}" r="{r}" fill="url(#s)"/>"##)
        } else {
            // A crescent: a disc with a bite out of its lower right.
            let (a, b) = (r as f32, r as f32 * 0.85);
            format!(
                r##"<path d="M{x0} {y0}a{a} {a} 0 1 0 {dx} {dy}A{b} {b} 0 0 1 {x0} {y0}z" fill="url(#m)"/>"##,
                x0 = x as f32 - a * 0.1,
                y0 = y as f32 - a,
                dx = a * 0.95,
                dy = a * 1.55,
            )
        }
    };
    let body = match sky {
        Sky::Sun => light(75, 68, 40),
        Sky::PartSun => format!("{}{}", light(58, 50, 34), cloud(0, 0, "c")),
        Sky::Cloud => format!("{}{}", cloud(-44, -34, "g"), cloud(-6, -6, "c")),
        Sky::Fog => format!(
            "{}{}",
            cloud(-12, -38, "c"),
            r##"<path d="M30 102h90M44 116h76M30 130h70" stroke="#C9CED8" stroke-width="7" stroke-linecap="round"/>"##
        ),
        Sky::Rain => format!(
            "{}{}",
            cloud(-12, -40, "c"),
            r##"<path d="M58 96l-6 14M82 96l-6 14M106 96l-6 14M70 118l-5 12M94 118l-5 12" stroke="#7FB2EA" stroke-width="6" stroke-linecap="round"/>"##
        ),
        Sky::Snow => format!(
            "{}{}",
            cloud(-12, -40, "c"),
            r##"<g fill="#FFFFFF"><circle cx="56" cy="102" r="5"/><circle cx="80" cy="106" r="5"/><circle cx="104" cy="102" r="5"/><circle cx="68" cy="124" r="5"/><circle cx="92" cy="124" r="5"/></g>"##
        ),
        Sky::Storm => format!(
            "{}{}",
            cloud(-12, -40, "d"),
            r##"<path d="M84 88l-16 24h14l-8 22 22-30H82l8-16z" fill="#F8D36A"/>"##
        ),
    };
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 150 140">{DEFS}{body}</svg>"#)
}

fn lyrics(s: &Widgets) -> Element<'_, Msg> {
    let p = s.p;
    let title = s.track.as_ref().map(|t| short(&t.title, 18)).filter(|t| !t.is_empty()).unwrap_or_else(|| "Lyrics".into());
    let head = row![
        super::badge(50.0, p.accent, 12, 0.09, icon(super::icon::MUSIC, p.s1, 20.0).into()),
        text(title).size(17).font(semibold()).color(p.text).width(Length::Fill),
        container(icon(LINES, p.accent, 14.0)).center(30).style(super::card(p.s2, 15.0)),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let pos = s.position();
    let body: Element<Msg> = match (&s.track, &s.lyrics) {
        (None, _) => text("Play some music and its words show here.").size(13).color(p.muted).into(),
        (Some(t), Some((key, lines))) if key.0 == t.title && !lines.is_empty() => {
            let synced = lines.iter().any(|l| l.0 > 0.0);
            let cur = if synced { data::current_line(lines, pos) } else { None };
            let at = cur.unwrap_or(0) as isize;
            let mut col = column![].spacing(7);
            for d in -2..=2isize {
                let i = at + d;
                let line = if i < 0 || i as usize >= lines.len() { String::new() } else { lines[i as usize].1.clone() };
                let line = if line.is_empty() && d == 0 { "♪".to_string() } else { line };
                let (size, color, font) = match (d, cur.is_some()) {
                    (0, true) => (19.0, p.accent, bold()),
                    (0, false) | (-1 | 1, _) => (15.0, Color { a: 0.6, ..p.text }, Font::default()),
                    _ => (14.0, Color { a: 0.3, ..p.text }, Font::default()),
                };
                col = col.push(text(short(&line, if d == 0 { 23 } else { 33 })).size(size).color(color).font(font).wrapping(iced::widget::text::Wrapping::None));
            }
            col.into()
        }
        (Some(_), _) if s.lyrics_busy => text("Finding the words…").size(13).color(p.muted).into(),
        (Some(_), _) => text("No lyrics found for this song.").size(13).color(p.muted).into(),
    };
    let frac = s.track.as_ref().filter(|t| t.length > 0.0).map(|t| pos / t.length).unwrap_or(0.0);
    let wave = canvas::Canvas::new(Wave { p, frac, amp: 4.0, period: 9.0, knob: false, phase: -s.angle * 3.0 }).width(Length::Fill).height(14);
    card(p, column![head, container(body).padding([4, 4]).height(Length::Fill), wave].spacing(10), [18.0; 4])
}

const PENCIL: &str = "M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4";

/// Where the notes are kept.
fn notes_path() -> std::path::PathBuf {
    Config::path().with_file_name("notes.txt")
}

fn read_notes() -> String {
    std::fs::read_to_string(notes_path()).unwrap_or_default()
}

fn write_notes(t: &str) {
    let path = notes_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Write then rename, so a crash never leaves half the notes.
    let tmp = path.with_extension("txt.tmp");
    if std::fs::write(&tmp, t).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// A sticky note: click and type, it is saved by itself.
fn notes(s: &Widgets) -> Element<'_, Msg> {
    let p = s.p;
    let head = row![
        super::badge(40.0, p.accent, 10, 0.09, icon(PENCIL, p.s1, 16.0).into()),
        text("Notes").size(17).font(semibold()).color(p.text).width(Length::Fill),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    let editor = text_editor(&s.notes)
        .placeholder("Click and write something…")
        .on_action(Msg::Notes)
        .size(14)
        .height(Length::Fill)
        .padding([4, 2])
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        .style(move |_, _| text_editor::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: Border::default(),
            placeholder: p.muted,
            value: p.text,
            selection: Color { a: 0.35, ..p.accent },
        });
    card(p, column![head, editor].spacing(8), [18.0, 20.0, 16.0, 20.0])
}

/// The right-click menu over a widget: back to its usual place, or remove it.
fn menu<'a>(p: Palette, kind: Kind) -> Element<'a, Msg> {
    let pill = |label: &'a str, msg: Msg, strong: bool| {
        button(text(label).size(13))
            .padding([7, 14])
            .on_press(msg)
            .style(move |_, st| {
                let hot = matches!(st, button::Status::Hovered | button::Status::Pressed);
                let bg = match (strong, hot) {
                    (true, false) => p.accent,
                    (true, true) => Color { a: 0.85, ..p.accent },
                    (false, false) => p.s2,
                    (false, true) => p.s3,
                };
                button::Style {
                    background: Some(Background::Color(bg)),
                    text_color: if strong { p.s0 } else { p.text },
                    border: Border { radius: 16.0.into(), ..Border::default() },
                    ..button::Style::default()
                }
            })
    };
    let mut items = row![].spacing(8).align_y(Alignment::Center);
    if kind.spot(&Config::load()).is_some() {
        items = items.push(pill("Usual place", Msg::UsualPlace(kind), false));
    }
    items = items.push(pill("Remove", Msg::Remove(kind), true));
    let veil = container(items)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(Color { a: 0.55, ..p.s0 })),
            border: Border { radius: 40.0.into(), ..Border::default() },
            ..container::Style::default()
        });
    // Leaving the widget or clicking beside the buttons closes the menu.
    iced::widget::mouse_area(veil).on_press(Msg::MenuClose).on_right_press(Msg::MenuClose).on_exit(Msg::MenuClose).into()
}

fn view(s: &Widgets, id: Id) -> Element<'_, Msg> {
    let Some(&kind) = s.ids.get(&id) else { return Space::new().into() };
    let body = match kind {
        Kind::Usage => usage(s),
        Kind::Music => music(s),
        Kind::Weather => weather(s),
        Kind::Lyrics => lyrics(s),
        Kind::Notes => notes(s),
    };
    match s.drag.filter(|d| d.id == id) {
        // Full screen: the card where the pointer has taken it, over a light veil.
        Some(d) if d.full => {
            let (w, h) = size(kind);
            let card = container(body).width(w as f32).height(h as f32);
            container(card)
                .padding(iced::Padding { top: d.at.1, left: d.at.0, ..Default::default() })
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|_| container::Style { background: Some(Background::Color(Color { a: 0.18, ..Color::BLACK })), ..Default::default() })
                .into()
        }
        // Between the grab and the full-screen resize: the surface may
        // already be screen-sized, and the card would stretch over all of it
        // (a big light sheet on real screens). Show nothing for that frame.
        Some(_) => Space::new().into(),
        None if s.menu == Some(id) => stack![body, menu(s.p, kind)].into(),
        None => iced::widget::mouse_area(body)
            .on_move(move |p| Msg::Inside(kind, p))
            .on_press(Msg::Grab(id))
            .on_right_press(Msg::Menu(id))
            .interaction(mouse::Interaction::Grab)
            .into(),
    }
}

fn subscription(s: &Widgets) -> Subscription<Msg> {
    // A game is on: the widgets stay where they are but stop working,
    // apart from a slow tick that notices the game is over.
    let paused = s.cfg.game_pause_widgets && sys::game_on();
    let tick = if paused { Duration::from_secs(5) } else { Duration::from_secs(1) };
    let mut subs = vec![
        iced::time::every(tick).map(|_| Msg::Tick),
        iced::time::every(Duration::from_millis(250)).map(|_| Msg::Watch),
        // Always listening: a drag starts by turning the surface full-screen,
        // and the resize or the release may come before a drag-only listener
        // would be in place (the widget then stayed stuck).
        iced::event::listen_with(|event, _status, id| match event {
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Msg::Drop),
            iced::Event::Window(iced::window::Event::Resized(size)) if size.width > 600.0 => Some(Msg::DragResized(id)),
            _ => None,
        }),
    ];
    if s.drag.is_some() {
        subs.push(iced::event::listen_with(|event, _status, id| match event {
            iced::Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Msg::DragMove(id, position)),
            _ => None,
        }));
    }
    // The record only turns while music plays.
    if !paused && s.track.as_ref().is_some_and(|t| t.playing) && s.cfg.animations {
        subs.push(iced::time::every(Duration::from_millis(50)).map(|_| Msg::Frame));
    }
    Subscription::batch(subs)
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let cfg = Config::load();
    if !cfg.widgets {
        return Ok(());
    }
    let font = Font::with_name(Box::leak(cfg.font.into_boxed_str()));
    iced_layershell::build_pattern::daemon(Widgets::new, || "advina-widgets".to_string(), Widgets::update, view)
        .style(super::transparent_bg)
        .subscription(subscription)
        .settings(Settings {
            default_font: font,
            antialiasing: true,
            layer_settings: LayerShellSettings { start_mode: StartMode::Background, ..Default::default() },
            ..Default::default()
        })
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widgets_keep_clear_of_the_bar() {
        let mut cfg = Config::default();
        cfg.bar_position = "top".into();
        let (_, m) = usual_place(&cfg, Kind::Usage);
        assert!(m.0 > cfg.bar_thickness() as i32);
        let (_, m) = usual_place(&cfg, Kind::Music);
        assert_eq!(m.2, EDGE);
        cfg.bar_position = "bottom".into();
        let (_, m) = usual_place(&cfg, Kind::Music);
        assert!(m.2 > cfg.bar_thickness() as i32 + EDGE);
        cfg.bar_position = "left".into();
        let (_, m) = usual_place(&cfg, Kind::Weather);
        assert_eq!(m.3, cfg.bar_thickness() as i32 + 8 + EDGE + MUSIC.0 as i32 + 14);
    }

    #[test]
    fn widgets_put_by_hand() {
        let mut cfg = Config::default();
        let scr = (1920, 1080);
        // Usual place: music at the bottom left, clear of the edge.
        assert_eq!(corner(&cfg, Kind::Music, scr), (EDGE, 1080 - EDGE - MUSIC.1 as i32));
        cfg.widget_music = "1,0".into();
        // Top right, just under the bar.
        let below_bar = cfg.bar_thickness() as i32 + 8 + 12;
        assert_eq!(corner(&cfg, Kind::Music, scr), (1920 - 12 - MUSIC.0 as i32, below_bar));
        assert_eq!(place(&cfg, Kind::Music, Some(scr)), (Anchor::Top | Anchor::Left, (below_bar, 0, 0, 1920 - 12 - MUSIC.0 as i32)));
        // Without the screen size, the usual place.
        assert_eq!(place(&cfg, Kind::Music, None).0, Anchor::Bottom | Anchor::Left);
        cfg.widget_lyrics = "off".into();
        assert!(!Kind::Lyrics.shown(&cfg));
        assert!(Kind::Music.shown(&cfg));
        cfg.widget_weather = "nonsense".into();
        assert_eq!(Kind::Weather.spot(&cfg), None);
    }
}

