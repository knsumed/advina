//! Desktop widgets, as in the mockup: system usage (top right), now playing
//! and the weather (bottom left), synced lyrics (bottom right). Each one is a
//! small layer surface on the bottom layer: above the wallpaper, under the
//! windows, and the bare desktop around them still gets its right-click menu.

use super::{icon, icon_filled, scallop_points_turned};
use crate::sys::{self, Track};
use crate::theme::{Config, Palette};
use crate::widgetdata::{self as data, Sky, Weather};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{button, column, container, row, stack, text, Space};
use iced::window::Id;
use iced::{mouse, Alignment, Background, Border, Color, Element, Font, Length, Point, Rectangle, Renderer, Subscription, Task, Theme};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer, NewLayerShellSettings, OutputOption};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Usage,
    Music,
    Weather,
    Lyrics,
}

const USAGE: (u32, u32) = (3 * 104 + 2 * 12, 104);
const MUSIC: (u32, u32) = (470, 180);
const WEATHER: (u32, u32) = (270, 180);
const LYRICS: (u32, u32) = (300, 292);
const EDGE: i32 = 28;

const CLOUD: &str = "M7 15a4 4 0 0 1-.6-7.96A5.5 5.5 0 0 1 17 8a3.5 3.5 0 0 1 .5 7z";
const SUN: &str = "M12 7a5 5 0 1 0 0 10a5 5 0 1 0 0-10zM12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4";
const PART_SUN: &str = "M8 3v1.5M3.5 8H2M4.3 4.3l1 1M12 8a4 4 0 0 0-7.4-2.1M9 19a4 4 0 0 1-.5-7.97A5 5 0 0 1 18 11a3.5 3.5 0 0 1 .5 7z";
const RAIN: &str = "M7 15a4 4 0 0 1-.6-7.96A5.5 5.5 0 0 1 17 8a3.5 3.5 0 0 1 .5 7zM9 18l-1 2M13 18l-1 2M17 18l-1 2";
const SNOW: &str = "M7 15a4 4 0 0 1-.6-7.96A5.5 5.5 0 0 1 17 8a3.5 3.5 0 0 1 .5 7zM8 19h.01M12 20h.01M16 19h.01M10 22h.01M14 22h.01";
const STORM: &str = "M7 15a4 4 0 0 1-.6-7.96A5.5 5.5 0 0 1 17 8a3.5 3.5 0 0 1 .5 7zM13 15l-2 4h3l-2 4";
const FOG: &str = "M4 10h16M6 14h12M4 18h16M7 6h10";
const LINES: &str = "M4 7h16M4 12h10M4 17h13";
const PREV: &str = "M6 5h2v14H6zM20 5v14L9 12z";
const BACK10: &str = "M12 6v12L4 12zM20 6v12l-8-6z";
const FWD10: &str = "M12 6v12l8-6zM4 6v12l8-6z";
const NEXT: &str = "M16 5h2v14h-2zM4 5v14l11-7z";

fn sky_glyph(s: Sky) -> &'static str {
    match s {
        Sky::Sun => SUN,
        Sky::PartSun => PART_SUN,
        Sky::Cloud => CLOUD,
        Sky::Fog => FOG,
        Sky::Rain => RAIN,
        Sky::Snow => SNOW,
        Sky::Storm => STORM,
    }
}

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
    ticks: u64,
}

#[to_layer_message(multi)]
#[derive(Debug, Clone)]
enum Msg {
    Tick,
    Frame,
    Player(&'static [&'static str]),
    Weather(Option<Weather>),
    Lyrics((String, String), Option<Vec<(f32, String)>>),
}

/// Where each widget goes, clear of the bar: (anchor, margin top/right/bottom/left).
fn place(cfg: &Config, kind: Kind) -> (Anchor, (i32, i32, i32, i32)) {
    let bar = cfg.bar_thickness() as i32 + 8;
    let off = |side: &str| if cfg.bar_position == side { bar } else { 0 };
    let (t, r, b, l) = (off("top") + 20, off("right") + EDGE, off("bottom") + EDGE, off("left") + EDGE);
    match kind {
        Kind::Usage => (Anchor::Top | Anchor::Right, (t, r, 0, 0)),
        Kind::Music => (Anchor::Bottom | Anchor::Left, (0, 0, b, l)),
        Kind::Weather => (Anchor::Bottom | Anchor::Left, (0, 0, b, l + MUSIC.0 as i32 + 14)),
        Kind::Lyrics => (Anchor::Bottom | Anchor::Right, (0, r, b, 0)),
    }
}

fn size(kind: Kind) -> (u32, u32) {
    match kind {
        Kind::Usage => USAGE,
        Kind::Music => MUSIC,
        Kind::Weather => WEATHER,
        Kind::Lyrics => LYRICS,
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
            ticks: 0,
        };
        s.read_third();
        let mut tasks = Vec::new();
        for kind in [Kind::Usage, Kind::Music, Kind::Weather, Kind::Lyrics] {
            let (anchor, margin) = place(&cfg, kind);
            let (id, task) = Msg::layershell_open(NewLayerShellSettings {
                size: Some(size(kind)),
                layer: Layer::Bottom,
                anchor,
                exclusive_zone: Some(0),
                margin: Some(margin),
                keyboard_interactivity: KeyboardInteractivity::None,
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
                if self.ticks % 3 == 0 {
                    let cfg = Config::load();
                    if !cfg.widgets {
                        std::process::exit(0);
                    }
                    // A moved or resized bar: start again in the right places.
                    if cfg.bar_position != self.cfg.bar_position || cfg.bar_size != self.cfg.bar_size {
                        sys::release_instance("widgets");
                        sys::spawn(&sys::self_exe(), &["widgets"]);
                        std::process::exit(0);
                    }
                    self.p = Palette::from_config(&cfg);
                    self.cfg = cfg;
                }
                return Task::batch([self.refresh_weather(), self.refresh_lyrics()]);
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
                self.lyrics = Some((key, l.unwrap_or_default()));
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

/// The rounded card every widget sits on.
fn card<'a>(p: Palette, content: impl Into<Element<'a, Msg>>, pad: [f32; 4]) -> Element<'a, Msg> {
    container(content)
        .padding(iced::Padding { top: pad[0], right: pad[1], bottom: pad[2], left: pad[3] })
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(p.panel_alpha(0.94))),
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
    let Some(w) = &s.weather else {
        let msg = if s.weather_busy {
            "Looking at the sky…"
        } else if !s.cfg.location && s.cfg.weather_place.trim().is_empty() {
            "Location is off. Type your town in Settings › Desktop."
        } else {
            "No weather yet. It shows once the computer is online."
        };
        return card(p, container(column![icon(CLOUD, p.muted, 34.0), text(msg).size(12).color(p.muted).align_x(Alignment::Center)].spacing(8).align_x(Alignment::Center)).center(Length::Fill), [14.0; 4]);
    };
    let deg = |t: f32| format!("{}°", t.round() as i32);
    let head = row![
        container(icon(sky_glyph(data::sky(w.code)), p.text, 40.0)).padding([0, 6]),
        Space::new().width(Length::Fill),
        column![
            text(deg(w.temp)).size(30).font(bold()).color(p.text),
            text(short(&if w.place.is_empty() { data::describe(w.code).to_string() } else { format!("{} · {}", data::describe(w.code), w.place) }, 28)).size(12).color(p.muted),
        ]
        .align_x(Alignment::End)
        .spacing(4),
    ]
    .padding([0, 6])
    .align_y(Alignment::Start);
    // The warmest day stands out, like Saturday on the mockup.
    let warm = w.days.iter().enumerate().max_by(|a, b| a.1.hi.total_cmp(&b.1.hi)).map(|(i, _)| i);
    let days = row(w.days.iter().enumerate().map(|(i, d)| {
        let on = Some(i) == warm;
        let (bg, fg) = if on { (p.accent, p.s1) } else { (p.s2, p.text) };
        container(
            column![
                text(d.name.clone()).size(12).font(semibold()).color(fg),
                icon(sky_glyph(data::sky(d.code)), fg, 20.0),
                text(deg(d.hi)).size(15).font(bold()).color(fg),
                text(deg(d.lo)).size(11).color(Color { a: 0.7, ..fg }),
            ]
            .spacing(3)
            .align_x(Alignment::Center),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(super::card(bg, 26.0))
        .into()
    }))
    .spacing(8)
    .height(Length::Fill);
    card(p, column![head, days].spacing(8), [14.0; 4])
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

fn view(s: &Widgets, id: Id) -> Element<'_, Msg> {
    match s.ids.get(&id) {
        Some(Kind::Usage) => usage(s),
        Some(Kind::Music) => music(s),
        Some(Kind::Weather) => weather(s),
        Some(Kind::Lyrics) => lyrics(s),
        None => Space::new().into(),
    }
}

fn subscription(s: &Widgets) -> Subscription<Msg> {
    let mut subs = vec![iced::time::every(Duration::from_secs(1)).map(|_| Msg::Tick)];
    // The record only turns while music plays.
    if s.track.as_ref().is_some_and(|t| t.playing) && s.cfg.animations {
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
        let (_, m) = place(&cfg, Kind::Usage);
        assert!(m.0 > cfg.bar_thickness() as i32);
        let (_, m) = place(&cfg, Kind::Music);
        assert_eq!(m.2, EDGE);
        cfg.bar_position = "bottom".into();
        let (_, m) = place(&cfg, Kind::Music);
        assert!(m.2 > cfg.bar_thickness() as i32 + EDGE);
        cfg.bar_position = "left".into();
        let (_, m) = place(&cfg, Kind::Weather);
        assert_eq!(m.3, cfg.bar_thickness() as i32 + 8 + EDGE + MUSIC.0 as i32 + 14);
    }
}
