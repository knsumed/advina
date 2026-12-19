//! Login screen (`advina greeter`), shown by greetd at start-up inside
//! `advina-compositor --greeter`. Same look as the lock screen: the
//! wallpaper dimmed, the turning clock badge, the user pill and the password
//! field; plus a user list, the session choice and the power buttons.
//! greetd itself checks the password and starts the session once we quit.

use super::lock::{clock_badge, wipe};
use super::{icon, pill};
use crate::greetd::{self, LoginError, Session, User};
use crate::sys;
use crate::theme::{Config, Palette};
use iced::widget::{button, column, container, image, row, stack, text, text_input, Id, Space};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Subscription, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings};
use iced_layershell::to_layer_message;
use std::time::{Duration, Instant};

const SHAKE: Duration = Duration::from_millis(450);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Open {
    Nothing,
    Users,
    Sessions,
    Power,
}

struct Greeter {
    p: Palette,
    cfg: Config,
    users: Vec<User>,
    user: usize,
    /// Typed login name, when there is no account list to pick from.
    typed_user: String,
    sessions: Vec<Session>,
    session: usize,
    password: String,
    checking: bool,
    error: Option<String>,
    shake: Option<Instant>,
    started: Instant,
    now: chrono::DateTime<chrono::Local>,
    show_date: bool,
    open: Open,
    wallpaper: Option<image::Handle>,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Input(String),
    TypedUser(String),
    Submit,
    Done(Result<(), LoginError>),
    PickUser(usize),
    PickSession(usize),
    Toggle(Open),
    Wallpaper(Option<image::Handle>),
    Frame,
    Tick,
    ToggleDate,
    Do(&'static str),
    Key(iced::keyboard::Event),
}

fn input_id() -> Id {
    Id::new("password")
}

impl Greeter {
    fn login(&self) -> String {
        match self.users.get(self.user) {
            Some(u) => u.login.clone(),
            None => self.typed_user.trim().to_string(),
        }
    }
}

fn boot() -> (Greeter, Task<Msg>) {
    let cfg = Config::load();
    let users = greetd::users();
    let sessions = greetd::sessions();
    let (last_user, last_session) = greetd::last();
    let user = last_user.and_then(|l| users.iter().position(|u| u.login == l)).unwrap_or(0);
    let session = last_session.and_then(|l| sessions.iter().position(|s| s.id == l)).unwrap_or(0);
    let id = cfg.wallpaper.clone();
    let s = Greeter {
        p: Palette::from_config(&cfg),
        cfg,
        users,
        user,
        typed_user: String::new(),
        sessions,
        session,
        password: String::new(),
        checking: false,
        error: None,
        shake: None,
        started: Instant::now(),
        now: chrono::Local::now(),
        show_date: false,
        open: Open::Nothing,
        wallpaper: None,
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

fn update(s: &mut Greeter, m: Msg) -> Task<Msg> {
    match m {
        Msg::Input(v) if !s.checking => {
            s.password = v;
            s.error = None;
        }
        Msg::TypedUser(v) if !s.checking => s.typed_user = v,
        Msg::Submit if !s.checking && !s.password.is_empty() && !s.login().is_empty() => {
            s.checking = true;
            s.open = Open::Nothing;
            let user = s.login();
            let session = s.sessions[s.session].clone();
            let mut password = std::mem::take(&mut s.password);
            return Task::perform(
                async move {
                    let (tx, rx) = iced::futures::channel::oneshot::channel();
                    std::thread::spawn(move || {
                        let r = greetd::login(&user, &password, session.cmd.clone(), greetd::session_env(&session));
                        wipe(&mut password);
                        if r.is_ok() {
                            greetd::remember(&user, &session.id);
                        }
                        let _ = tx.send(r);
                    });
                    rx.await.unwrap_or_else(|_| Err(LoginError::Other("the check stopped".into())))
                },
                Msg::Done,
            );
        }
        Msg::Done(r) => {
            s.checking = false;
            match r {
                // greetd starts the session as soon as we are gone.
                Ok(()) => std::process::exit(0),
                Err(e) => s.error = Some(e.to_string()),
            }
            s.shake = Some(Instant::now());
            return iced::widget::operation::focus(input_id());
        }
        Msg::PickUser(i) => {
            s.user = i;
            s.open = Open::Nothing;
            wipe(&mut s.password);
            s.error = None;
            return iced::widget::operation::focus(input_id());
        }
        Msg::PickSession(i) => {
            s.session = i;
            s.open = Open::Nothing;
            return iced::widget::operation::focus(input_id());
        }
        Msg::Toggle(o) => s.open = if s.open == o { Open::Nothing } else { o },
        Msg::Wallpaper(h) => s.wallpaper = h,
        Msg::Frame => {
            if s.shake.is_some_and(|t| t.elapsed() > SHAKE) {
                s.shake = None;
            }
        }
        Msg::Tick => {
            s.now = chrono::Local::now();
            if s.started.elapsed() < Duration::from_secs(4) && !s.users.is_empty() {
                return iced::widget::operation::focus(input_id());
            }
        }
        Msg::ToggleDate => s.show_date = !s.show_date,
        Msg::Do(a) => {
            s.open = Open::Nothing;
            match a {
                "sleep" => sys::spawn("systemctl", &["suspend"]),
                other => sys::power_action(other),
            }
        }
        Msg::Key(iced::keyboard::Event::KeyPressed { key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape), .. }) => {
            wipe(&mut s.password);
            s.error = None;
            s.open = Open::Nothing;
            return iced::widget::operation::focus(input_id());
        }
        _ => {}
    }
    Task::none()
}

fn initial(name: &str) -> String {
    name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
}

fn glass(p: Palette) -> Color {
    Color { a: 0.88, ..p.s1 }
}

fn user_pill(s: &Greeter) -> Element<'_, Msg> {
    let p = s.p;
    let Some(u) = s.users.get(s.user) else {
        // No list of accounts: type the login name.
        return text_input("User name", &s.typed_user)
            .on_input(Msg::TypedUser)
            .on_submit(Msg::Submit)
            .size(16)
            .padding([12, 22])
            .width(300)
            .style(move |_, _| text_input::Style {
                background: Background::Color(glass(p)),
                border: Border { radius: 26.0.into(), width: 1.0, color: p.s3 },
                icon: p.muted,
                placeholder: p.muted,
                value: p.text,
                selection: p.accent,
            })
            .into();
    };
    let mut r = row![super::badge(34.0, p.accent, 9, 0.12, text(initial(&u.name)).size(15).color(p.s1).into()), text(u.name.clone()).size(16).color(p.text)]
        .spacing(10)
        .align_y(Alignment::Center);
    if s.users.len() > 1 {
        r = r.push(icon("M7 10l5 5 5-5", p.muted, 16.0));
    }
    let b = button(r).padding([6, 18]).style(pill(p, false, glass(p), 26.0));
    if s.users.len() > 1 { b.on_press(Msg::Toggle(Open::Users)).into() } else { b.into() }
}

fn user_list(s: &Greeter) -> Element<'_, Msg> {
    let p = s.p;
    let items = s.users.iter().enumerate().map(|(i, u)| {
        let on = i == s.user;
        let fg = if on { p.s1 } else { p.text };
        button(
            row![
                super::badge(30.0, if on { p.s1 } else { p.accent }, 9, 0.12, text(initial(&u.name)).size(13).color(if on { p.accent } else { p.s1 }).into()),
                column![text(u.name.clone()).size(15).color(fg), text(u.login.clone()).size(11).color(if on { p.s2 } else { p.muted })],
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([8, 12])
        .style(pill(p, on, Color::TRANSPARENT, 20.0))
        .on_press(Msg::PickUser(i))
        .into()
    });
    container(column(items).spacing(2)).padding(8).width(300).style(super::card(glass(p), 24.0)).into()
}

fn password_row(s: &Greeter) -> Element<'_, Msg> {
    let p = s.p;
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
    let shift = s
        .shake
        .map(|t| {
            let k = t.elapsed().as_secs_f32() / SHAKE.as_secs_f32();
            (k * 6.0 * std::f32::consts::TAU).sin() * 14.0 * (1.0 - k).max(0.0)
        })
        .unwrap_or(0.0);
    let (left, right) = ((14.0 + shift).max(0.0), (14.0 - shift).max(0.0));
    container(row![field, go].spacing(10).align_y(Alignment::Center)).padding(iced::Padding { left, right, top: 0.0, bottom: 0.0 }).into()
}

fn session_corner(s: &Greeter) -> Element<'_, Msg> {
    let p = s.p;
    let current = s.sessions.get(s.session).map(|x| x.name.clone()).unwrap_or_default();
    let toggle = button(
        row![icon("M4 5h16v11H4zM8 20h8M12 16v4", p.text, 18.0), text(current).size(14).color(p.text)].spacing(10).align_y(Alignment::Center),
    )
    .padding([13, 18])
    .style(pill(p, false, glass(p), 24.0));
    let toggle = if s.sessions.len() > 1 { toggle.on_press(Msg::Toggle(Open::Sessions)) } else { toggle };
    if s.open != Open::Sessions {
        return toggle.into();
    }
    let items = s.sessions.iter().enumerate().map(|(i, x)| {
        button(text(x.name.clone()).size(14)).width(Length::Fill).padding([10, 14]).style(pill(p, i == s.session, Color::TRANSPARENT, 18.0)).on_press(Msg::PickSession(i)).into()
    });
    column![container(column(items).spacing(2)).padding(8).width(240).style(super::card(glass(p), 22.0)), toggle].spacing(8).into()
}

fn power_corner(s: &Greeter) -> Element<'_, Msg> {
    let p = s.p;
    let open = s.open == Open::Power;
    let toggle = button(container(icon(super::icon::POWER, p.text, 20.0)).center(48)).padding(0).style(pill(p, open, glass(p), 24.0)).on_press(Msg::Toggle(Open::Power));
    if !open {
        return toggle.into();
    }
    let item = |label: &'static str, a: &'static str| button(text(label).size(14)).padding([12, 16]).style(pill(p, false, Color { a: 0.9, ..p.s1 }, 22.0)).on_press(Msg::Do(a));
    row![item("Sleep", "sleep"), item("Restart", "restart"), item("Shut down", "shutdown"), toggle].spacing(8).align_y(Alignment::Center).into()
}

fn view(s: &Greeter) -> Element<'_, Msg> {
    let p = s.p;
    let back: Element<'_, Msg> = match &s.wallpaper {
        Some(h) => image(h.clone()).content_fit(ContentFit::Cover).width(Length::Fill).height(Length::Fill).into(),
        None => container(Space::new()).width(Length::Fill).height(Length::Fill).style(super::card(p.s0, 0.0)).into(),
    };
    let dim = container(Space::new()).width(Length::Fill).height(Length::Fill).style(super::card(Color { a: 0.45, ..Color::BLACK }, 0.0));

    let mut login = column![].spacing(14).align_x(Alignment::Center);
    if s.open == Open::Users {
        login = login.push(user_list(s));
    }
    login = login.push(user_pill(s)).push(password_row(s)).push(text(s.error.clone().unwrap_or_default()).size(14).color(p.accent));
    let middle = column![clock_badge(p, &s.cfg, s.started, s.now, s.show_date, Msg::ToggleDate), login].spacing(36).align_x(Alignment::Center);
    let page = column![Space::new().height(Length::Fill), middle, Space::new().height(Length::Fill)].padding(36).width(Length::Fill).align_x(Alignment::Center);

    let brand = container(row![super::logo(30.0, p.accent), text("advina").size(17).color(p.text)].spacing(10).align_y(Alignment::Center)).padding(36);
    let left = container(session_corner(s)).align_left(Length::Fill).align_bottom(Length::Fill).padding(36);
    let right = container(power_corner(s)).align_right(Length::Fill).align_bottom(Length::Fill).padding(36);
    stack![back, dim, page, brand, left, right].into()
}

fn subscription(s: &Greeter) -> Subscription<Msg> {
    let mut subs = vec![
        iced::time::every(Duration::from_secs(1)).map(|_| Msg::Tick),
        iced::event::listen_with(|e, _, _| match e {
            iced::Event::Keyboard(k) => Some(Msg::Key(k)),
            _ => None,
        }),
    ];
    if s.cfg.animations || s.shake.is_some() {
        subs.push(iced::time::every(Duration::from_millis(33)).map(|_| Msg::Frame));
    }
    Subscription::batch(subs)
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let cfg = Config::load();
    let settings = Settings {
        default_font: iced::Font::with_name(Box::leak(cfg.font.into_boxed_str())),
        antialiasing: true,
        layer_settings: LayerShellSettings {
            anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
            size: Some((0, 0)),
            exclusive_zone: -1,
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            layer: Layer::Overlay,
            ..Default::default()
        },
        ..Default::default()
    };
    iced_layershell::application(boot, || "advina-greeter".to_string(), update, view)
        .subscription(subscription)
        .settings(settings)
        .run()
}
