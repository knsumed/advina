//! Lock screen (`advina lock`), from the mockup: the wallpaper dimmed, the
//! wavy clock badge turning slowly (HH in the accent colour over MM), the
//! user pill, the password field with its round accent button, the music
//! card when something plays, and the power button.
//!
//! It locks through ext-session-lock, so advina-compositor shows nothing else and
//! keeps every screen locked even if this program crashes.

use super::{icon, pill, turning_badge};
use crate::sys;
use crate::theme::{Config, Palette};
use iced::widget::{button, column, container, image, mouse_area, row, stack, text, text_input, Id, Space};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Subscription, Task};
use iced_sessionlock::to_session_message;
use std::time::{Duration, Instant};

/// One turn of the badge's edge per minute: alive but calm.
const TURN_SECONDS: f32 = 60.0;
const SHAKE: Duration = Duration::from_millis(450);

struct Lock {
    p: Palette,
    cfg: Config,
    login: String,
    name: String,
    password: String,
    checking: bool,
    error: Option<String>,
    shake: Option<Instant>,
    started: Instant,
    /// First frame actually drawn: the intro starts there.
    intro_at: Option<Instant>,
    now: chrono::DateTime<chrono::Local>,
    show_date: bool,
    power_open: bool,
    wallpaper: Option<image::Handle>,
    track: Option<sys::Track>,
    /// Notifications that came while locked (newest first).
    notes: Vec<crate::notify::Note>,
    locked_at: i64,
}

#[to_session_message]
#[derive(Debug, Clone)]
enum Msg {
    Input(String),
    Submit,
    Checked(Result<bool, String>),
    Wallpaper(Option<image::Handle>),
    Frame,
    Tick,
    ToggleDate,
    Power,
    Do(&'static str),
    Player(&'static str),
    Key(iced::keyboard::Event),
}

fn input_id() -> Id {
    Id::new("password")
}

fn boot() -> (Lock, Task<Msg>) {
    let cfg = Config::load();
    let (login, name) = sys::account();
    let id = cfg.wallpaper.clone();
    let s = Lock {
        p: Palette::from_config(&cfg),
        cfg,
        login,
        name,
        password: String::new(),
        checking: false,
        error: None,
        shake: None,
        started: Instant::now(),
        intro_at: None,
        now: chrono::Local::now(),
        show_date: false,
        power_open: false,
        wallpaper: None,
        track: sys::track(),
        notes: Vec::new(),
        locked_at: chrono::Local::now().timestamp(),
    };
    let wallpaper = Task::perform(
        async move {
            let wp = advina_wallpaper::find(&id);
            let pic = advina_wallpaper::render(&wp, 1920, 1080)?;
            Some(image::Handle::from_rgba(pic.width, pic.height, pic.rgba))
        },
        Msg::Wallpaper,
    );
    (s, Task::batch([wallpaper, iced::widget::operation::focus(input_id())]))
}

/// Overwrite the typed password before dropping it.
pub fn wipe(s: &mut String) {
    // SAFETY: zero bytes are valid UTF-8.
    unsafe { s.as_mut_vec().iter_mut().for_each(|b| *b = 0) };
    s.clear();
}

fn update(s: &mut Lock, m: Msg) -> Task<Msg> {
    match m {
        Msg::Input(v) if !s.checking => {
            s.password = v;
            s.error = None;
        }
        Msg::Submit if !s.checking && !s.password.is_empty() => {
            s.checking = true;
            let user = s.login.clone();
            let mut password = std::mem::take(&mut s.password);
            return Task::perform(
                async move {
                    // PAM can take a few seconds after a wrong password.
                    let (tx, rx) = iced::futures::channel::oneshot::channel();
                    std::thread::spawn(move || {
                        let r = crate::pam::check(&user, &password);
                        wipe(&mut password);
                        let _ = tx.send(r);
                    });
                    rx.await.unwrap_or_else(|_| Err("the check stopped".into()))
                },
                Msg::Checked,
            );
        }
        Msg::Checked(r) => {
            s.checking = false;
            match r {
                Ok(true) => return Task::done(Msg::UnLock),
                Ok(false) => s.error = Some("Wrong password".into()),
                Err(e) => s.error = Some(e),
            }
            s.shake = Some(Instant::now());
            return iced::widget::operation::focus(input_id());
        }
        Msg::Wallpaper(h) => s.wallpaper = h,
        Msg::Frame => {
            s.intro_at.get_or_insert_with(Instant::now);
            if s.shake.is_some_and(|t| t.elapsed() > SHAKE) {
                s.shake = None;
            }
        }
        Msg::Tick => {
            s.now = chrono::Local::now();
            s.track = sys::track();
            if s.cfg.lock_notifications {
                let since = s.locked_at;
                s.notes = crate::notify::history().into_iter().filter(|n| n.time >= since).take(3).collect();
            }
            // The screens appear one by one: keep the field focused at first.
            if s.started.elapsed() < Duration::from_secs(4) {
                return iced::widget::operation::focus(input_id());
            }
        }
        Msg::ToggleDate => s.show_date = !s.show_date,
        Msg::Power => s.power_open = !s.power_open,
        Msg::Do(a) => {
            s.power_open = false;
            sys::power_action(a);
        }
        Msg::Player(c) => {
            sys::player(c);
            s.track = sys::track();
        }
        Msg::Key(iced::keyboard::Event::KeyPressed { key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape), .. }) => {
            wipe(&mut s.password);
            s.error = None;
            s.power_open = false;
            return iced::widget::operation::focus(input_id());
        }
        _ => {}
    }
    Task::none()
}

fn clock(s: &Lock) -> Element<'_, Msg> {
    clock_badge(s.p, &s.cfg, s.started, s.now, s.show_date, Msg::ToggleDate)
}

/// The big wavy clock (hours in the accent colour over minutes), turning
/// slowly; a click shows the date. Shared with the login screen.
pub fn clock_badge<'a, M: Clone + 'a>(p: Palette, cfg: &Config, started: Instant, now: chrono::DateTime<chrono::Local>, show_date: bool, on_press: M) -> Element<'a, M> {
    let angle = if cfg.animations {
        started.elapsed().as_secs_f32() / TURN_SECONDS * std::f32::consts::TAU
    } else {
        0.0
    };
    let inside: Element<'a, M> = if show_date {
        column![
            text(now.format("%A").to_string()).size(22).color(p.text),
            text(now.format("%-d").to_string()).size(84).color(p.accent),
            text(now.format("%B").to_string()).size(22).color(p.text),
        ]
        .align_x(Alignment::Center)
        .into()
    } else {
        let hour = if cfg.clock_24h { now.format("%H") } else { now.format("%I") };
        column![
            text(hour.to_string()).size(96).line_height(0.95).color(p.accent),
            text(now.format("%M").to_string()).size(96).line_height(0.95).color(p.text),
        ]
        .align_x(Alignment::Center)
        .into()
    };
    mouse_area(turning_badge(280.0, p.s1, 12, 0.08, angle, inside)).on_press(on_press).into()
}

fn login_box(s: &Lock) -> Element<'_, Msg> {
    let p = s.p;
    let initial = s.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let user = container(
        row![
            super::badge(34.0, p.accent, 9, 0.12, text(initial).size(15).color(p.s1).into()),
            text(s.name.clone()).size(16).color(p.text),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([6, 18])
    .style(super::card(Color { a: 0.85, ..p.s1 }, 26.0));

    let mut field = text_input(if s.checking { "Checking…" } else { "Password" }, &s.password)
        .id(input_id())
        .secure(true)
        .size(16)
        .padding([0, 22])
        .line_height(iced::widget::text::LineHeight::Absolute(52.0.into()))
        .width(300)
        .style(move |_, _| text_input::Style {
            background: Background::Color(Color { a: 0.9, ..p.s1 }),
            border: Border { radius: 26.0.into(), width: 1.0, color: if s.error.is_some() { p.accent } else { p.s3 } },
            icon: p.muted,
            placeholder: p.muted,
            value: p.text,
            selection: p.accent,
        });
    if !s.checking {
        field = field.on_input(Msg::Input).on_submit(Msg::Submit);
    }
    let go = button(container(icon("M5 12h14M13 6l6 6-6 6", p.s1, 22.0)).center(52))
        .padding(0)
        .style(pill(p, true, p.accent, 26.0))
        .on_press_maybe((!s.checking).then_some(Msg::Submit));

    // A wrong password shakes the field side to side.
    let shift = s
        .shake
        .map(|t| {
            let k = t.elapsed().as_secs_f32() / SHAKE.as_secs_f32();
            (k * 6.0 * std::f32::consts::TAU).sin() * 14.0 * (1.0 - k).max(0.0)
        })
        .unwrap_or(0.0);
    let left = (14.0 + shift).max(0.0);
    let right = (14.0 - shift).max(0.0);
    let entry = container(row![field, go].spacing(10).align_y(Alignment::Center)).padding(iced::Padding { left, right, top: 0.0, bottom: 0.0 });

    let message = text(s.error.clone().unwrap_or_default()).size(14).color(p.accent);
    column![user, entry, message].spacing(14).align_x(Alignment::Center).into()
}

fn music(s: &Lock) -> Element<'_, Msg> {
    let p = s.p;
    let Some(t) = &s.track else { return Space::new().into() };
    let ctl = |path: &str, c: &'static str, main: bool| {
        button(container(super::icon_filled(path, if main { p.s1 } else { p.text }, 18.0)).center(40))
            .padding(0)
            .style(pill(p, main, p.s2, 20.0))
            .on_press(Msg::Player(c))
    };
    let play = if t.playing { super::icon::PAUSE } else { super::icon::PLAY };
    container(
        row![
            super::badge(48.0, p.accent, 9, 0.12, icon(super::icon::MUSIC, p.s1, 22.0).into()),
            column![text(t.title.clone()).size(15).color(p.text), text(t.artist.clone()).size(13).color(p.muted)].spacing(2).width(Length::Fill),
            ctl(super::icon::PREV, "previous", false),
            ctl(play, "play-pause", true),
            ctl(super::icon::NEXT, "next", false),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([12, 16])
    .width(460)
    .style(super::card(Color { a: 0.88, ..p.s1 }, 28.0))
    .into()
}

/// What arrived while locked: app and title only, never the text.
fn notes(s: &Lock) -> Element<'_, Msg> {
    let p = s.p;
    if s.notes.is_empty() {
        return Space::new().into();
    }
    let now = chrono::Local::now().timestamp();
    column(s.notes.iter().map(|n| {
        let app = if n.app.is_empty() { "Notification".to_string() } else { n.app.clone() };
        container(
            row![
                super::badge(34.0, p.s2, 9, 0.12, icon(super::icon::BELL, p.accent, 16.0).into()),
                column![text(app).size(12).color(p.muted), text(n.summary.clone()).size(14).color(p.text)].spacing(1).width(Length::Fill),
                text(crate::notify::when(n.time, now, s.cfg.clock_24h)).size(11).color(p.muted),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .padding([8, 14])
        .width(460)
        .style(super::card(Color { a: 0.82, ..p.s1 }, 22.0))
        .into()
    }))
    .spacing(6)
    .into()
}

fn power(s: &Lock) -> Element<'_, Msg> {
    let p = s.p;
    let toggle = button(container(icon(super::icon::POWER, p.text, 20.0)).center(48))
        .padding(0)
        .style(pill(p, s.power_open, Color { a: 0.85, ..p.s1 }, 24.0))
        .on_press(Msg::Power);
    if !s.power_open {
        return toggle.into();
    }
    let item = |label: &'static str, a: &'static str| {
        button(text(label).size(14)).padding([12, 16]).style(pill(p, false, Color { a: 0.9, ..p.s1 }, 22.0)).on_press(Msg::Do(a))
    };
    row![item("Sleep", "sleep"), item("Restart", "restart"), item("Shut down", "shutdown"), toggle].spacing(8).align_y(Alignment::Center).into()
}

fn view(s: &Lock, _window: iced::window::Id) -> Element<'_, Msg> {
    let p = s.p;
    let back: Element<'_, Msg> = match &s.wallpaper {
        Some(h) => image(h.clone()).content_fit(ContentFit::Cover).width(Length::Fill).height(Length::Fill).into(),
        None => container(Space::new()).width(Length::Fill).height(Length::Fill).style(super::card(p.s0, 0.0)).into(),
    };
    // Coming in: the picture dims and the clock and password rise into place.
    let intro = if s.cfg.animations { s.intro_at.map_or(0.0, |t| (t.elapsed().as_secs_f32() / 0.7).min(1.0)) } else { 1.0 };
    let e = 1.0 - (1.0 - intro).powi(3);
    let dim = container(Space::new()).width(Length::Fill).height(Length::Fill).style(super::card(Color { a: 0.45 * e, ..Color::BLACK }, 0.0));

    let middle = column![clock(s), login_box(s)].spacing(36).align_x(Alignment::Center);
    let page = column![
        Space::new().height(Length::Fill),
        Space::new().height(120.0 * (1.0 - e)),
        middle,
        Space::new().height(Length::Fill),
        container(notes(s)).center_x(Length::Fill),
        container(music(s)).center_x(Length::Fill),
    ]
    .spacing(12)
    .padding(36)
    .align_x(Alignment::Center);
    let corner = container(power(s)).align_right(Length::Fill).align_bottom(Length::Fill).padding(36);
    stack![back, dim, page, corner].into()
}

fn subscription(s: &Lock) -> Subscription<Msg> {
    let mut subs = vec![iced::time::every(Duration::from_secs(1)).map(|_| Msg::Tick), iced::keyboard::listen().map(Msg::Key)];
    if s.cfg.animations || s.shake.is_some() {
        subs.push(iced::time::every(Duration::from_millis(33)).map(|_| Msg::Frame));
    }
    Subscription::batch(subs)
}

pub fn run() -> Result<(), iced_sessionlock::Error> {
    iced_sessionlock::application(boot, update, view).subscription(subscription).run()
}
