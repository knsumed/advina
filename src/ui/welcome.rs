//! First start, full screen: stars fall from the top while a short intro
//! types itself out ("Welcome", "a desktop made for you", then the logo and
//! a "Hold to start" button), then the setup steps (screens, keyboard,
//! colours, wallpaper, panel, shortcuts) float over the stars. Every choice
//! applies live: the sky turns see-through during setup so the desktop
//! changes behind it as you go.
//!
//! The compositor starts `advina welcome --first-run` at login; it only
//! shows itself until it has been finished once. Settings > About can show
//! it again.

use super::settings::{bar_slider, segmented, swatch, Val, ACCENTS, LAYOUTS, SURFACES};
use super::{logo, pill};
use crate::sys;
use crate::theme::{accent_hex, hex, surfaces, Config, Palette};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{button, canvas as canvas_widget, column, container, image, mouse_area, row, stack, text, Space};
use iced::{mouse, Alignment, Background, Border, Color, ContentFit, Element, Font, Length, Padding, Point, Rectangle, Renderer, Task, Theme};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const NAME: &str = "welcome";
/// Screens, keyboard, colours, wallpaper, panel, shortcuts.
const STEPS: usize = 6;
const SCREENS_STEP: usize = 0;
/// How long "Hold to start" must be held.
const HOLD: f32 = 0.8;
/// Frames per second of the animation.
const FPS: u64 = 60;

// ----------------------------------------------------------------- timeline

/// When each part of the intro happens, in seconds from the start.
mod at {
    pub const SKY: (f32, f32) = (0.0, 1.2);
    pub const WELCOME: (f32, f32) = (0.7, 1.5);
    pub const WELCOME_OUT: (f32, f32) = (2.9, 3.3);
    pub const TAGLINE: (f32, f32) = (3.5, 4.9);
    pub const YOU: (f32, f32) = (4.9, 5.35);
    pub const TAGLINE_OUT: (f32, f32) = (6.6, 7.0);
    pub const LOGO: (f32, f32) = (7.2, 8.6);
    pub const NAME: (f32, f32) = (7.5, 8.5);
    pub const BUTTON: (f32, f32) = (8.6, 9.2);
    /// Everything is on screen.
    pub const END: f32 = 9.2;
}

/// 0 before `span.0`, 1 after `span.1`, eased in between.
fn phase(t: f32, span: (f32, f32)) -> f32 {
    let x = ((t - span.0) / (span.1 - span.0)).clamp(0.0, 1.0);
    // ease-out cubic
    1.0 - (1.0 - x).powi(3)
}

/// How much of a typed line shows: the number of letters fully or partly in.
fn typed(t: f32, span: (f32, f32), letters: usize) -> f32 {
    ((t - span.0) / (span.1 - span.0)).clamp(0.0, 1.0) * letters as f32
}

/// A fixed pseudo-random number in 0..1 for (star, salt).
fn rand(i: u32, salt: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x as f32) / (u32::MAX as f32)
}

/// Where star `i` is at time `t` on a `w`×`h` sky: (x, y, length, size, brightness).
pub fn star(i: u32, t: f32, w: f32, h: f32) -> (f32, f32, f32, f32, f32) {
    let depth = rand(i, 1); // 0 far, 1 near
    let speed = 40.0 + depth * depth * 260.0; // px per second
    let len = 8.0 + depth * 70.0;
    let size = 0.6 + depth * 1.6;
    let x = rand(i, 2) * w + (t * (6.0 + depth * 10.0)).sin() * 2.0;
    let span = h + len + 20.0;
    let y = (rand(i, 3) * span + t * speed).rem_euclid(span) - len - 10.0;
    let twinkle = 0.65 + 0.35 * (t * (1.5 + rand(i, 4) * 3.0) + rand(i, 5) * 6.28).sin();
    (x, y, len, size, (0.35 + depth * 0.65) * twinkle)
}

/// The falling stars, drawn over the sky colour.
struct Sky {
    t: f32,
    /// Opacity of the sky itself (the stars stay bright).
    alpha: f32,
    p: Palette,
}

impl<M> canvas::Program<M> for Sky {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Color { a: self.alpha, ..self.p.s0 });
        // A soft glow of the accent rising from the bottom.
        let top = h * 0.45;
        let glow = canvas::gradient::Linear::new(Point::new(0.0, top), Point::new(0.0, h))
            .add_stop(0.0, Color { a: 0.0, ..self.p.accent })
            .add_stop(1.0, Color { a: 0.16 * self.alpha, ..self.p.accent });
        frame.fill(&Path::rectangle(Point::new(0.0, top), iced::Size::new(w, h - top)), glow);
        let count = ((w * h) / 14_000.0).clamp(60.0, 260.0) as u32;
        for i in 0..count {
            let (x, y, len, size, light) = star(i, self.t, w, h);
            // One star in five is in the accent colour, the rest in the text colour.
            let base = if rand(i, 6) < 0.2 { self.p.accent } else { self.p.text };
            let head = Point::new(x, y + len);
            // The trail: a few segments fading towards the top.
            let parts = 5;
            for s in 0..parts {
                let a0 = y + len * s as f32 / parts as f32;
                let a1 = y + len * (s + 1) as f32 / parts as f32;
                let fade = (s + 1) as f32 / parts as f32;
                frame.stroke(
                    &Path::line(Point::new(x, a0), Point::new(x, a1)),
                    Stroke::default().with_color(Color { a: light * fade * fade * 0.55, ..base }).with_width(size),
                );
            }
            frame.fill(&Path::circle(head, size * 0.9), Color { a: light, ..base });
            // Near stars sparkle: a small cross around the head.
            if rand(i, 7) > 0.86 {
                let r = size * 3.2 * light;
                let c = Color { a: light * 0.6, ..base };
                frame.stroke(&Path::line(Point::new(x - r, head.y), Point::new(x + r, head.y)), Stroke::default().with_color(c).with_width(0.8));
                frame.stroke(&Path::line(Point::new(x, head.y - r), Point::new(x, head.y + r)), Stroke::default().with_color(c).with_width(0.8));
            }
        }
        vec![frame.into_geometry()]
    }
}

// -------------------------------------------------------------------- state

/// Written when the welcome has been completed.
fn done_marker() -> PathBuf {
    Config::path().with_file_name("welcome-done")
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Intro,
    /// Setup steps; the instant they started (to fade in).
    Setup(Instant),
    /// Fading out before quitting.
    Leaving(Instant),
}

struct Welcome {
    start: Instant,
    now: Instant,
    stage: Stage,
    hold: Option<Instant>,
    step: usize,
    cfg: Config,
    p: Palette,
    thumbs: Vec<(String, String, image::Handle)>,
    opacity: u8,
    screens: super::screens::Screens,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Frame,
    HoldStart,
    HoldEnd,
    Next,
    Back,
    Finish,
    Set(&'static str, Val),
    Opacity(u8),
    Screens(super::screens::DMsg),
    Key(iced::keyboard::Event),
}

impl Welcome {
    fn new() -> Self {
        let cfg = Config::load();
        let thumbs = advina_wallpaper::list()
            .into_iter()
            .take(advina_wallpaper::SHIPPED.len())
            .filter_map(|w| {
                let pic = advina_wallpaper::render(&w, 176, 110)?;
                Some((w.id, w.name, image::Handle::from_rgba(pic.width, pic.height, pic.rgba)))
            })
            .collect();
        let now = Instant::now();
        Welcome {
            start: now,
            now,
            stage: Stage::Intro,
            hold: None,
            step: 0,
            p: Palette::from_config(&cfg),
            opacity: cfg.panel_opacity.min(100),
            cfg,
            thumbs,
            screens: super::screens::Screens::load(),
        }
    }

    fn t(&self) -> f32 {
        self.now.duration_since(self.start).as_secs_f32()
    }

    fn set(&mut self, key: &str, v: Val) {
        Config::set(key, v);
        self.cfg = Config::load();
        self.p = Palette::from_config(&self.cfg);
    }

    /// 0..1 of the hold on "Hold to start".
    fn held(&self) -> f32 {
        self.hold.map(|h| (self.now.duration_since(h).as_secs_f32() / HOLD).min(1.0)).unwrap_or(0.0)
    }

    fn begin_setup(&mut self) {
        if self.stage == Stage::Intro {
            self.stage = Stage::Setup(self.now);
            self.hold = None;
        }
    }

    fn leave(&mut self) {
        if !matches!(self.stage, Stage::Leaving(_)) {
            if self.screens.confirming() {
                self.screens.update(super::screens::DMsg::Keep);
            }
            self.stage = Stage::Leaving(self.now);
        }
    }

    /// The sky's own opacity: solid for the intro, see-through for setup.
    fn sky_alpha(&self) -> f32 {
        let t = self.t();
        match self.stage {
            Stage::Intro => phase(t, at::SKY),
            Stage::Setup(s) => 1.0 - 0.45 * phase(self.now.duration_since(s).as_secs_f32(), (0.0, 0.8)),
            Stage::Leaving(_) => 0.55,
        }
    }

    /// Fade of everything while leaving.
    fn fade(&self) -> f32 {
        match self.stage {
            Stage::Leaving(s) => 1.0 - phase(self.now.duration_since(s).as_secs_f32(), (0.0, 0.6)),
            _ => 1.0,
        }
    }
}

fn finish() -> ! {
    if let Some(dir) = done_marker().parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(done_marker(), "");
    sys::quit(NAME)
}

fn update(s: &mut Welcome, m: Msg) -> Task<Msg> {
    match m {
        Msg::Frame => {
            s.now = Instant::now();
            if s.held() >= 1.0 {
                s.begin_setup();
            }
            if let Stage::Leaving(at) = s.stage {
                if s.now.duration_since(at) > Duration::from_millis(650) {
                    finish();
                }
            }
        }
        Msg::HoldStart if s.t() >= at::BUTTON.0 => s.hold = Some(Instant::now()),
        Msg::HoldStart => {}
        Msg::HoldEnd => s.hold = None,
        Msg::Next => match s.stage {
            Stage::Intro if s.t() >= at::END => s.begin_setup(),
            // Before the intro is done, Next jumps to its end.
            Stage::Intro => s.start = s.now - Duration::from_secs_f32(at::END),
            Stage::Setup(_) if s.step + 1 < STEPS => {
                // Moving on keeps screen settings waiting to be confirmed.
                if s.screens.confirming() {
                    s.screens.update(super::screens::DMsg::Keep);
                }
                s.step += 1;
            }
            Stage::Setup(_) => s.leave(),
            Stage::Leaving(_) => {}
        },
        Msg::Screens(d) => s.screens.update(d),
        Msg::Finish => s.leave(),
        Msg::Back => s.step = s.step.saturating_sub(1),
        Msg::Set(k, v) => s.set(k, v),
        Msg::Opacity(v) => {
            s.opacity = v;
            s.set("panel_opacity", Val::Int(v as i64));
        }
        Msg::Key(iced::keyboard::Event::KeyPressed { key: iced::keyboard::Key::Named(k), .. }) => {
            use iced::keyboard::key::Named;
            let setup = matches!(s.stage, Stage::Setup(_));
            match k {
                Named::Enter | Named::Space if !setup => return update(s, Msg::Next),
                Named::Enter | Named::ArrowRight if setup => return update(s, Msg::Next),
                Named::ArrowLeft if setup => return update(s, Msg::Back),
                Named::Escape if setup => s.leave(),
                Named::Escape => s.start = s.now - Duration::from_secs_f32(at::END),
                _ => {}
            }
        }
        _ => {}
    }
    Task::none()
}

// --------------------------------------------------------------------- view

fn bold() -> Font {
    Font { weight: iced::font::Weight::Bold, ..Font::default() }
}

/// A line that types itself: each letter fades in and rises into place.
fn typewriter<'a>(line: &str, shown: f32, size: f32, color: Color, alpha: f32) -> Element<'a, Msg> {
    let rise = size * 0.22;
    row(line.chars().enumerate().map(|(i, ch)| {
        let k = (shown - i as f32).clamp(0.0, 1.0);
        let k = 1.0 - (1.0 - k).powi(3);
        let lift = rise * (1.0 - k);
        let ch = if ch == ' ' { '\u{00A0}' } else { ch };
        container(text(ch.to_string()).size(size).font(bold()).color(Color { a: color.a * k * alpha, ..color }))
            .padding(Padding { top: lift, bottom: rise - lift, ..Padding::ZERO })
            .into()
    }))
    .into()
}

fn intro(s: &Welcome) -> Element<'_, Msg> {
    let p = s.p;
    let t = s.t();
    let fade = s.fade();
    let mut layers: Vec<Element<Msg>> = Vec::new();

    // 1. "Welcome"
    let out = 1.0 - phase(t, at::WELCOME_OUT);
    if out > 0.0 && t >= at::WELCOME.0 {
        layers.push(container(typewriter("Welcome", typed(t, at::WELCOME, 7), 76.0, p.text, out * fade)).center(Length::Fill).into());
    }

    // 2. "a desktop made for [you]"
    let out = 1.0 - phase(t, at::TAGLINE_OUT);
    if out > 0.0 && t >= at::TAGLINE.0 {
        let line = "a desktop made for";
        let pop = phase(t, at::YOU);
        let you = container(text("you").size(40.0).font(bold()).color(Color { a: pop * out * fade, ..p.s0 }))
            .padding([4.0 + 6.0 * pop, 10.0 + 14.0 * pop])
            .style(super::card(Color { a: pop * out * fade, ..p.accent }, 40.0));
        layers.push(
            container(row![typewriter(line, typed(t, at::TAGLINE, line.chars().count()), 34.0, p.text, out * fade), you].spacing(16).align_y(Alignment::Center))
                .center(Length::Fill)
                .into(),
        );
    }

    // 3. Logo, name, button.
    if t >= at::LOGO.0 {
        let l = phase(t, at::LOGO) * fade;
        let size = 170.0 + 20.0 * l;
        let mut logo_box = container(logo(size, Color { a: l, ..p.accent })).center_x(Length::Fill).height(200);
        logo_box = logo_box.padding(Padding { top: (1.0 - l) * 24.0, ..Padding::ZERO });
        let name = typewriter("advina", typed(t, at::NAME, 6), 54.0, p.accent, fade);
        let sub = text("Your desktop, made from scratch.").size(15).color(Color { a: phase(t, at::BUTTON) * fade, ..p.muted });
        let b = phase(t, at::BUTTON) * fade;
        let held = s.held();
        let width = 300.0;
        let label = if held > 0.0 { "Keep holding…" } else { "Hold to start" };
        let fill = container(Space::new().width(width * held).height(48)).style(super::card(Color { a: b, ..p.accent }, 24.0));
        let caption = container(text(label).size(15).font(bold()).color(Color { a: b, ..if held > 0.5 { p.s0 } else { p.text } })).center_x(width).center_y(48);
        let base = container(stack![Space::new().width(width).height(48), fill, caption]).width(width).height(48).style(move |_: &Theme| container::Style {
            background: Some(Background::Color(Color { a: 0.85 * b, ..p.s1 })),
            border: Border { radius: 24.0.into(), width: 1.0, color: Color { a: 0.5 * b, ..p.accent } },
            ..container::Style::default()
        });
        let hold = mouse_area(base).on_press(Msg::HoldStart).on_release(Msg::HoldEnd).interaction(mouse::Interaction::Pointer);
        let hint = text("or press Enter").size(12).color(Color { a: 0.7 * b, ..p.muted });
        layers.push(
            container(column![logo_box, name, sub, Space::new().height(26), hold, hint].spacing(8).align_x(Alignment::Center))
                .center(Length::Fill)
                .into(),
        );
    }
    let skip: Element<Msg> = if t < at::END {
        container(button(text("Skip intro  ›").size(13).color(Color { a: 0.8 * fade, ..p.muted })).style(pill(p, false, Color::TRANSPARENT, 16.0)).padding([8, 14]).on_press(Msg::Next))
            .align_right(Length::Fill)
            .align_bottom(Length::Fill)
            .padding(24)
            .into()
    } else {
        Space::new().into()
    };
    layers.push(skip);
    stack(layers).width(Length::Fill).height(Length::Fill).into()
}

fn heading<'a>(p: Palette, title: &'a str, sub: &'a str) -> Element<'a, Msg> {
    column![text(title).size(30).font(bold()).color(p.text), text(sub).size(15).color(p.muted)]
        .spacing(6)
        .align_x(Alignment::Center)
        .into()
}

fn page(s: &Welcome) -> Element<'_, Msg> {
    let p = s.p;
    match s.step {
        SCREENS_STEP => column![
            heading(p, "Screens", "Resolution, scale and where each screen sits. Drag the screens to match your desk."),
            iced::widget::scrollable(container(s.screens.view(p).map(Msg::Screens)).padding(Padding { right: 14.0, ..Padding::ZERO })).height(Length::Fill),
        ]
        .spacing(18)
        .into(),
        1 => {
            let current = s.cfg.keyboard_layout.clone();
            let mut grid = column![].spacing(8).align_x(Alignment::Center);
            for chunk in LAYOUTS.chunks(8) {
                grid = grid.push(
                    row(chunk.iter().map(|&l| {
                        let on = l == current;
                        button(text(l.to_uppercase()).size(14).align_x(Alignment::Center).width(Length::Fill))
                            .width(64)
                            .padding([10, 0])
                            .style(pill(p, on, p.s2, 18.0))
                            .on_press(Msg::Set("keyboard_layout", Val::Str(l.into())))
                            .into()
                    }))
                    .spacing(8),
                );
            }
            column![heading(p, "Keyboard", "Pick your keyboard layout. Try typing anywhere: it applies right away."), grid]
                .spacing(28)
                .align_x(Alignment::Center)
                .into()
        }
        2 => column![
            heading(p, "Colours", "An accent for buttons, borders and the stars, a background for panels and title bars."),
            row(ACCENTS.iter().map(|&(id, label)| swatch(p, hex(&accent_hex(id)), s.cfg.accent == id, label, Msg::Set("accent", Val::Str(id.into()))))).spacing(6),
            row(SURFACES.iter().map(|&(id, label)| swatch(p, hex(&surfaces(id)[2]), s.cfg.background == id, label, Msg::Set("background", Val::Str(id.into()))))).spacing(6),
        ]
        .spacing(24)
        .align_x(Alignment::Center)
        .into(),
        3 => {
            let current = advina_wallpaper::find(&s.cfg.wallpaper).id;
            let cards: Vec<Element<Msg>> = s
                .thumbs
                .iter()
                .map(|(id, name, handle)| {
                    let on = *id == current;
                    let pic = image(handle.clone()).content_fit(ContentFit::Cover).width(112).height(70).border_radius(12.0);
                    let framed = button(pic)
                        .padding(3)
                        .style(move |_, _| button::Style {
                            background: Some(Background::Color(if on { p.accent } else { Color::TRANSPARENT })),
                            border: Border { radius: 15.0.into(), ..Border::default() },
                            ..button::Style::default()
                        })
                        .on_press(Msg::Set("wallpaper", Val::Str(id.clone())));
                    column![framed, text(name.clone()).size(11).color(p.muted)].spacing(4).align_x(Alignment::Center).into()
                })
                .collect();
            let mut grid = column![].spacing(10).align_x(Alignment::Center);
            let mut it = cards.into_iter().peekable();
            while it.peek().is_some() {
                grid = grid.push(row(it.by_ref().take(5)).spacing(10));
            }
            column![heading(p, "Wallpaper", "More later: right-click the desktop, then Wallpaper."), grid].spacing(24).align_x(Alignment::Center).into()
        }
        4 => column![
            heading(p, "Panel", "Where the bar sits, and how much of the wallpaper shows through it."),
            segmented(p, &[("top", "Top"), ("bottom", "Bottom")], &s.cfg.bar_position, |v| Msg::Set("bar_position", Val::Str(v.into()))),
            column![text(format!("Transparency · {}% opaque", s.opacity)).size(13).color(p.muted), bar_slider(p, 0..=100u8, s.opacity, Msg::Opacity).width(320)]
                .spacing(8)
                .align_x(Alignment::Center),
        ]
        .spacing(26)
        .align_x(Alignment::Center)
        .into(),
        _ => {
            let keys = [
                ("Super", "Search apps"),
                ("Super + 1…4", "Workspaces"),
                ("Super + Q", "Close a window"),
                ("Alt + Tab", "Switch apps"),
                ("Super + H", "Settings"),
                ("Super + Return", "Terminal"),
                ("Alt + Super + C", "Record the screen"),
            ];
            let grid = column(keys.iter().map(|&(k, what)| {
                row![container(text(k).size(13)).padding([6, 12]).width(150).style(super::card(p.s2, 12.0)), text(what).size(14).color(p.text)]
                    .spacing(16)
                    .align_y(Alignment::Center)
                    .into()
            }))
            .spacing(10);
            column![heading(p, "You're all set", "A few shortcuts to remember. Everything else lives in Settings."), grid]
                .spacing(26)
                .align_x(Alignment::Center)
                .into()
        }
    }
}

fn setup(s: &Welcome, since: Instant) -> Element<'_, Msg> {
    let p = s.p;
    let k = phase(s.now.duration_since(since).as_secs_f32(), (0.15, 0.85)) * s.fade();
    let dots = row((0..STEPS).map(|i| {
        let on = i == s.step;
        container(Space::new().width(if on { 22 } else { 8 }).height(8)).style(super::card(if on { p.accent } else { p.s3 }, 4.0)).into()
    }))
    .spacing(6)
    .align_y(Alignment::Center);
    let last = s.step + 1 == STEPS;
    let back: Element<Msg> = if s.step > 0 {
        button(text("Back").size(14)).padding([10, 20]).style(pill(p, false, p.s2, 20.0)).on_press(Msg::Back).into()
    } else {
        button(text("Skip").size(14)).padding([10, 20]).style(pill(p, false, Color::TRANSPARENT, 20.0)).on_press(Msg::Finish).into()
    };
    let next = button(text(if last { "Start using advina" } else { "Next" }).size(14)).padding([10, 22]).style(pill(p, true, p.s2, 20.0)).on_press(Msg::Next);
    let footer = row![back, Space::new().width(Length::Fill), dots, Space::new().width(Length::Fill), next].align_y(Alignment::Center);
    let card = container(column![container(page(s)).center_x(Length::Fill).center_y(Length::Fill), footer].spacing(20))
        .padding(32)
        .width(780)
        .height(560)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(Color { a: 0.92 * k, ..p.s0 })),
            border: Border { radius: 34.0.into(), width: 1.0, color: Color { a: 0.35 * k, ..p.accent } },
            shadow: iced::Shadow { color: Color { a: 0.45 * k, ..Color::BLACK }, offset: iced::Vector::new(0.0, 18.0), blur_radius: 60.0 },
            ..container::Style::default()
        });
    // The card slides up a little as it fades in.
    container(card).center_x(Length::Fill).center_y(Length::Fill).padding(Padding { top: (1.0 - k) * 40.0, ..Padding::ZERO }).into()
}

fn view(s: &Welcome) -> Element<'_, Msg> {
    let sky = canvas_widget(Sky { t: s.t(), alpha: s.sky_alpha() * s.fade(), p: s.p }).width(Length::Fill).height(Length::Fill);
    let front = match s.stage {
        Stage::Intro => intro(s),
        Stage::Setup(since) | Stage::Leaving(since) => setup(s, since),
    };
    stack![sky, front].into()
}

pub fn run(first_run: bool) -> Result<(), iced_layershell::Error> {
    if first_run && done_marker().exists() {
        return Ok(());
    }
    let mut settings = super::popup_settings(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 0), (0, 0, 0, 0), KeyboardInteractivity::Exclusive);
    settings.layer_settings.size = None;
    settings.layer_settings.layer = iced_layershell::reexport::Layer::Overlay;
    settings.layer_settings.exclusive_zone = -1;
    iced_layershell::application(Welcome::new, || "advina-welcome".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(|s: &Welcome| {
            let keys = iced::event::listen_with(|e, _, _| match e {
                iced::Event::Keyboard(k) => Some(Msg::Key(k)),
                _ => None,
            });
            let frames = iced::time::every(Duration::from_millis(1000 / FPS)).map(|_| Msg::Frame);
            if s.screens.confirming() {
                iced::Subscription::batch([keys, frames, iced::time::every(Duration::from_secs(1)).map(|_| Msg::Screens(super::screens::DMsg::Tick))])
            } else {
                iced::Subscription::batch([keys, frames])
            }
        })
        .settings(settings)
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_are_eased_and_clamped() {
        assert_eq!(phase(0.0, (1.0, 2.0)), 0.0);
        assert_eq!(phase(3.0, (1.0, 2.0)), 1.0);
        let mid = phase(1.5, (1.0, 2.0));
        assert!(mid > 0.5 && mid < 1.0, "{mid}");
        assert_eq!(typed(1.5, (1.0, 2.0), 8), 4.0);
    }

    #[test]
    fn stars_fall_and_wrap() {
        let (w, h) = (1920.0, 1080.0);
        for i in 0..50 {
            let (x0, y0, len, _, light) = star(i, 0.0, w, h);
            let (_, y1, _, _, _) = star(i, 0.05, w, h);
            assert!((-3.0..=w + 3.0).contains(&x0));
            assert!(y0 >= -len - 10.0 && y0 <= h + 10.0, "{y0}");
            assert!(light > 0.0 && light <= 1.0);
            // Moving down, unless it just went round to the top.
            assert!(y1 > y0 || y1 < y0 - h / 2.0);
        }
    }

    #[test]
    fn random_is_stable_and_spread() {
        assert_eq!(rand(7, 3), rand(7, 3));
        let mean: f32 = (0..1000).map(|i| rand(i, 9)).sum::<f32>() / 1000.0;
        assert!((mean - 0.5).abs() < 0.05, "{mean}");
    }
}
