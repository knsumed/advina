//! Quick panel, opened from the status pill: clock, quick toggles, sliders,
//! power mode, clipboard history and shortcuts to settings / lock.

use super::{badge, icon, pill, popup_settings};
use crate::sys;
use crate::theme::{Config, Palette};
use iced::widget::{button, column, container, row, scrollable, slider, text, Space};
use iced::{Alignment, Background, Border, Color, Element, Length, Subscription, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;
use std::time::Duration;

struct Panel {
    cfg: Config,
    p: Palette,
    wifi: Option<bool>,
    ssid: Option<String>,
    bt: Option<bool>,
    night: bool,
    game: bool,
    volume: Option<(u8, bool)>,
    /// Apps playing sound, each with its own volume.
    apps: Vec<sys::AppSound>,
    brightness: Option<u8>,
    profile: Option<String>,
    clips: Vec<(String, String)>,
    confirm_lock: bool,
    notes: Vec<crate::notify::Note>,
    hold: std::collections::HashMap<&'static str, std::time::Instant>,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Tick,
    State(State),
    Ignore,
    Wifi,
    Bt,
    Night,
    Game,
    Record,
    Mute,
    Volume(u8),
    AppVolume(usize, u8),
    AppMute(usize),
    Brightness(u8),
    Profile(&'static str),
    Clip(usize),
    Dnd,
    ClearNotes,
    ForgetNote(u32),
    Settings,
    Lock,
    Key(iced::keyboard::Event),
}

impl Panel {
    fn new() -> (Self, Task<Msg>) {
        let cfg = Config::load();
        let s = Panel {
            p: Palette::from_config(&cfg),
            night: cfg.night_light,
            game: sys::game_on(),
            cfg,
            wifi: None,
            ssid: None,
            bt: None,
            volume: None,
            apps: vec![],
            brightness: None,
            profile: None,
            clips: vec![],
            confirm_lock: false,
            notes: crate::notify::history(),
            hold: std::collections::HashMap::new(),
        };
        // Show at once; the system state fills in as the tools answer.
        (s, read_state())
    }

    /// Keep what the user just chose on screen for a few seconds: radios,
    /// Bluetooth and audio take a moment to switch, and reading them back
    /// too early would flip the tile back as if the click had failed.
    fn hold(&mut self, what: &'static str) {
        self.hold.insert(what, std::time::Instant::now());
    }

    fn fresh(&self, what: &str) -> bool {
        self.hold.get(what).is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(6))
    }

    /// Take what the tools answered, except what the user just changed.
    fn apply(&mut self, st: State) {
        if self.fresh("wifi") {
            self.wifi = st.wifi;
        }
        self.ssid = st.ssid;
        if self.fresh("bt") {
            self.bt = st.bt;
        }
        self.night = st.night;
        if self.fresh("game") {
            self.game = st.game;
        }
        if self.fresh("volume") {
            self.volume = st.volume;
        }
        if self.fresh("apps") {
            self.apps = st.apps;
        }
        if self.fresh("brightness") {
            self.brightness = st.brightness;
        }
        if self.fresh("profile") {
            self.profile = st.profile;
        }
        self.clips = st.clips;
        self.notes = st.notes;
    }
}

/// What the system tools say, read all at once off the UI thread.
#[derive(Debug, Clone)]
pub struct State {
    wifi: Option<bool>,
    ssid: Option<String>,
    bt: Option<bool>,
    night: bool,
    game: bool,
    volume: Option<(u8, bool)>,
    /// Apps playing sound, each with its own volume.
    apps: Vec<sys::AppSound>,
    brightness: Option<u8>,
    profile: Option<String>,
    clips: Vec<(String, String)>,
    notes: Vec<crate::notify::Note>,
}

fn read_state() -> Task<Msg> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        // Every tool in parallel: the slowest one sets the pace, not the sum.
        let st = std::thread::scope(|sc| {
            let wifi = sc.spawn(sys::wifi_on);
            let ssid = sc.spawn(sys::wifi_ssid);
            let bt = sc.spawn(sys::bluetooth_on);
            let volume = sc.spawn(sys::volume);
            let apps = sc.spawn(sys::app_sounds);
            let brightness = sc.spawn(sys::brightness);
            let profile = sc.spawn(sys::power_profile);
            let clips = sc.spawn(|| sys::clipboard(4));
            State {
                night: sys::night_on(),
                game: sys::game_on(),
                notes: crate::notify::history(),
                wifi: wifi.join().ok().flatten(),
                ssid: ssid.join().ok().flatten(),
                bt: bt.join().ok().flatten(),
                volume: volume.join().ok().flatten(),
                apps: apps.join().unwrap_or_default(),
                brightness: brightness.join().ok().flatten(),
                profile: profile.join().ok().flatten(),
                clips: clips.join().unwrap_or_default(),
            }
        });
        let _ = tx.send(st);
    });
    Task::perform(async move { rx.await.ok() }, |st| match st {
        Some(st) => Msg::State(st),
        None => Msg::Ignore,
    })
}

fn update(s: &mut Panel, m: Msg) -> Task<Msg> {
    match m {
        Msg::Tick => return read_state(),
        Msg::State(st) => s.apply(st),
        Msg::Ignore => {}
        Msg::Wifi => {
            let on = !s.wifi.unwrap_or(false);
            sys::set_wifi(on);
            s.wifi = Some(on);
            s.hold("wifi");
        }
        Msg::Bt => {
            let on = !s.bt.unwrap_or(false);
            sys::set_bluetooth(on);
            s.bt = Some(on);
            s.hold("bt");
        }
        Msg::Night => {
            s.night = !s.night;
            sys::set_night(s.night);
        }
        Msg::Game => {
            s.game = !s.game;
            // On by hand stays on; off also lets a full-screen game turn it
            // back on by itself (when that is allowed in Settings).
            Config::set("game_mode", s.game);
            s.hold("game");
        }
        Msg::Record => {
            // Close first, so the panel is not in the video.
            sys::spawn(&sys::self_exe(), &["record"]);
            sys::quit("panel");
        }
        Msg::Mute => {
            sys::toggle_mute();
            if let Some(v) = &mut s.volume {
                v.1 = !v.1;
            }
            s.hold("volume");
        }
        Msg::Volume(v) => {
            sys::set_volume(v);
            s.volume = Some((v, false));
            s.hold("volume");
        }
        Msg::AppVolume(i, v) => {
            if let Some(a) = s.apps.get_mut(i) {
                sys::set_app_volume(&a.ids, v);
                a.volume = v;
                a.muted = false;
                s.hold("apps");
            }
        }
        Msg::AppMute(i) => {
            if let Some(a) = s.apps.get_mut(i) {
                a.muted = !a.muted;
                sys::set_app_mute(&a.ids, a.muted);
                s.hold("apps");
            }
        }
        Msg::Brightness(v) => {
            sys::set_brightness(v);
            s.brightness = Some(v);
            s.hold("brightness");
        }
        Msg::Profile(name) => {
            sys::set_power_profile(name);
            s.profile = Some(name.to_string());
            s.hold("profile");
        }
        Msg::Clip(i) => {
            if let Some((line, _)) = s.clips.get(i) {
                sys::clipboard_copy(line);
            }
            sys::quit("panel")
        }
        Msg::Dnd => {
            s.cfg.do_not_disturb = !s.cfg.do_not_disturb;
            Config::set("do_not_disturb", s.cfg.do_not_disturb);
        }
        Msg::ClearNotes => {
            crate::notify::clear_history();
            s.notes.clear();
        }
        Msg::ForgetNote(id) => {
            crate::notify::forget(id);
            s.notes.retain(|n| n.id != id);
        }
        Msg::Settings => {
            // No Settings app yet: open the config file in the user's editor.
            sys::spawn(&sys::self_exe(), &["settings"]);
            sys::quit("panel")
        }
        Msg::Lock => {
            if s.confirm_lock {
                sys::power_action("lock");
                sys::quit("panel")
            }
            s.confirm_lock = true;
        }
        Msg::Key(e) if super::escape_closes(&e) => sys::quit("panel"),
        _ => {}
    }
    Task::none()
}

fn tile<'a>(p: Palette, path: &'static str, label: &'a str, sub: String, on: bool, msg: Msg) -> Element<'a, Msg> {
    let fg = if on { p.s1 } else { p.text };
    button(
        column![
            badge(44.0, if on { p.accent } else { p.s2 }, 9, 0.13, icon(path, fg, 20.0).into()),
            text(label).size(13),
            text(sub).size(11).color(p.muted),
        ]
        .spacing(4)
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 4])
    .style(pill(p, false, p.s1, 22.0))
    .on_press(msg)
    .into()
}

fn slider_row<'a>(p: Palette, path: &'static str, value: u8, msg: fn(u8) -> Msg, click: Option<Msg>) -> Element<'a, Msg> {
    let ic = button(container(icon(path, p.text, 18.0)).center(34)).padding(0).width(34).height(34).style(pill(p, false, p.s2, 17.0));
    let ic = match click {
        Some(m) => ic.on_press(m),
        None => ic,
    };
    let sl = slider(0..=100u8, value, msg).height(28).style(move |_, _| slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(p.accent), Background::Color(p.s2)),
            width: 8.0,
            border: Border { radius: 4.0.into(), ..Border::default() },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 9.0 },
            background: Background::Color(p.text),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    });
    row![ic, sl, text(format!("{value}%")).size(12).color(p.muted).width(36)].spacing(10).align_y(Alignment::Center).into()
}

/// One app's volume: its name over a thin slider; the badge mutes it.
fn app_row<'a>(p: Palette, a: &'a sys::AppSound, i: usize) -> Element<'a, Msg> {
    let initial = a.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let fg = if a.muted { p.muted } else { p.text };
    let badge = button(container(text(initial).size(13).color(fg)).center(26)).padding(0).width(26).height(26).style(pill(p, false, p.s2, 13.0)).on_press(Msg::AppMute(i));
    let sl = slider(0..=100u8, a.volume.min(100), move |v| Msg::AppVolume(i, v)).height(18).style(move |_, _| slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(if a.muted { p.s3 } else { Color { a: 0.8, ..p.accent } }), Background::Color(p.s2)),
            width: 5.0,
            border: Border { radius: 3.0.into(), ..Border::default() },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 7.0 },
            background: Background::Color(p.text),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    });
    let label = if a.muted { "Muted".to_string() } else { format!("{}%", a.volume) };
    let name: String = a.name.chars().take(28).collect();
    row![
        Space::new().width(8),
        badge,
        column![text(name).size(12).color(fg), sl].spacing(0).width(Length::Fill),
        text(label).size(11).color(p.muted).width(36),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

fn view(s: &Panel) -> Element<'_, Msg> {
    let p = s.p;
    let now = chrono::Local::now();
    let time = if s.cfg.clock_24h { now.format("%H:%M").to_string() } else { now.format("%-I:%M").to_string() };
    let header = row![
        badge(92.0, p.accent, 12, 0.1, text(time).size(22).color(p.s1).into()),
        column![text(now.format("%A").to_string()).size(20), text(now.format("%-d %B").to_string()).size(14).color(p.muted)].spacing(2),
    ]
    .spacing(16)
    .align_y(Alignment::Center);

    let onoff = |v: Option<bool>| match v {
        Some(true) => "On".to_string(),
        Some(false) => "Off".to_string(),
        None => "—".to_string(),
    };
    let wifi_sub = if s.wifi == Some(true) { s.ssid.clone().unwrap_or_else(|| "On".into()) } else { onoff(s.wifi) };
    let muted = s.volume.map(|v| v.1).unwrap_or(false);
    let tiles = row![
        tile(p, super::icon::WIFI, "Wi-Fi", wifi_sub, s.wifi == Some(true), Msg::Wifi),
        tile(p, super::icon::BT, "Bluetooth", onoff(s.bt), s.bt == Some(true), Msg::Bt),
        tile(p, super::icon::MOON, "Night", onoff(Some(s.night)), s.night, Msg::Night),
        tile(p, super::icon::GAME, "Game", onoff(Some(s.game)), s.game, Msg::Game),
        {
            let rec = crate::record::recording_since().is_some();
            tile(p, super::icon::RECORD, "Record", if rec { "Stop".into() } else { "Screen".into() }, rec, Msg::Record)
        },
        tile(p, super::icon::SOUND, "Sound", if muted { "Muted".into() } else { "On".into() }, !muted && s.volume.is_some(), Msg::Mute),
    ]
    .spacing(8);

    let mut sliders = column![].spacing(8);
    if let Some(b) = s.brightness {
        sliders = sliders.push(slider_row(p, super::icon::SUN, b, Msg::Brightness, None));
    }
    if let Some((v, _)) = s.volume {
        sliders = sliders.push(slider_row(p, super::icon::SOUND, v, Msg::Volume, Some(Msg::Mute)));
        // Each app playing sound, under the main volume.
        for (i, a) in s.apps.iter().enumerate() {
            sliders = sliders.push(app_row(p, a, i));
        }
    }

    let current = s.profile.clone().unwrap_or_default();
    let seg = |label: &'static str, name: &'static str| {
        button(container(text(label).size(13)).center_x(Length::Fill))
            .width(Length::Fill)
            .padding([8, 0])
            .style(pill(p, current == name, Color::TRANSPARENT, 16.0))
            .on_press(Msg::Profile(name))
    };
    let profiles = container(row![seg("Saver", "power-saver"), seg("Balanced", "balanced"), seg("Performance", "performance")].spacing(4))
        .padding(4)
        .style(super::card(p.s0, 20.0));

    let clips: Element<'_, Msg> = if s.clips.is_empty() {
        text("Clipboard is empty").size(13).color(p.muted).into()
    } else {
        column(s.clips.iter().enumerate().map(|(i, (_, t))| {
            button(text(t.clone()).size(13)).width(Length::Fill).padding([7, 12]).style(pill(p, false, p.s1, 14.0)).on_press(Msg::Clip(i)).into()
        }))
        .spacing(4)
        .into()
    };
    let clipboard = column![row![icon(super::icon::CLIP, p.muted, 14.0), text("Clipboard").size(13).color(p.muted)].spacing(6), clips].spacing(6);

    // Notifications: do not disturb, the latest ones, clear.
    let dnd = s.cfg.do_not_disturb;
    let dnd_button = button(
        row![icon(if dnd { super::icon::BELL_OFF } else { super::icon::BELL }, if dnd { p.s1 } else { p.text }, 13.0), text("Do not disturb").size(11)]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .padding([5, 8])
    .style(pill(p, dnd, p.s1, 14.0))
    .on_press(Msg::Dnd);
    let mut notes_head = row![icon(super::icon::BELL, p.muted, 14.0), text("Notifications").size(13).color(p.muted), Space::new().width(Length::Fill)]
        .spacing(6)
        .align_y(Alignment::Center);
    if !s.notes.is_empty() {
        notes_head = notes_head.push(
            button(text("Clear").size(12)).padding([5, 10]).style(pill(p, false, p.s1, 14.0)).on_press(Msg::ClearNotes),
        );
    }
    notes_head = notes_head.push(dnd_button);
    let now_ts = now.timestamp();
    let notes: Element<'_, Msg> = if s.notes.is_empty() {
        text("No notifications").size(13).color(p.muted).into()
    } else {
        column(s.notes.iter().take(5).map(|n| {
            let icon_path = crate::notify::note_icon(n);
            let mut words = column![row![
                text(n.summary.clone()).size(13),
                Space::new().width(Length::Fill),
                text(crate::notify::when(n.time, now_ts, s.cfg.clock_24h)).size(11).color(p.muted),
            ]
            .spacing(6)]
            .spacing(1)
            .width(Length::Fill);
            if !n.body.is_empty() {
                let body: String = n.body.lines().next().unwrap_or("").chars().take(60).collect();
                words = words.push(text(body).size(12).color(p.muted));
            }
            let x = button(container(icon(super::icon::CLOSE, p.muted, 10.0)).center(18.0)).padding(0).style(pill(p, false, p.s1, 9.0)).on_press(Msg::ForgetNote(n.id));
            container(row![super::notifications::note_badge(p, icon_path.as_ref(), 28.0), words, x].spacing(10).align_y(Alignment::Center))
                .padding([7, 10])
                .style(super::card(p.s1, 14.0))
                .into()
        }))
        .spacing(4)
        .into()
    };
    let notifications = column![notes_head, notes].spacing(6);

    let lock_label = if s.confirm_lock { "Lock now?" } else { "Lock" };
    let footer = row![
        button(row![icon(super::icon::SETTINGS, p.text, 16.0), text("Settings").size(14)].spacing(8).align_y(Alignment::Center))
            .padding([9, 14])
            .style(pill(p, false, p.s1, 18.0))
            .on_press(Msg::Settings),
        Space::new().width(Length::Fill),
        button(row![icon(super::icon::LOCK, if s.confirm_lock { p.s1 } else { p.text }, 16.0), text(lock_label).size(14)].spacing(8).align_y(Alignment::Center))
            .padding([9, 14])
            .style(pill(p, s.confirm_lock, p.s1, 18.0))
            .on_press(Msg::Lock),
    ];

    container(scrollable(column![header, tiles, sliders, profiles, notifications, clipboard, footer].spacing(16).padding(iced::Padding { right: 12.0, ..Default::default() })))
        .padding(18)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(super::panel_style(p, 30.0))
        .into()
}

fn subscription(_: &Panel) -> Subscription<Msg> {
    Subscription::batch([iced::time::every(Duration::from_secs(3)).map(|_| Msg::Tick), iced::keyboard::listen().map(Msg::Key)])
}

pub fn run() -> Result<(), iced_layershell::Error> {
    iced_layershell::application(Panel::new, || "advina-panel".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(subscription)
        .settings(popup_settings(Anchor::Top | Anchor::Right, (404, 660), (12, 12, 0, 0), KeyboardInteractivity::OnDemand))
        .run()
}
