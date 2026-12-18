//! Music popup: what is playing (via playerctl) with previous / play / next.

use super::{badge, icon, icon_filled, pill, popup_settings};
use crate::sys::{self, Track};
use crate::theme::{Config, Palette};
use iced::widget::{button, column, container, progress_bar, row, text, Space};
use iced::{Alignment, Element, Length, Subscription, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;
use std::time::Duration;

struct Music {
    p: Palette,
    track: Option<Track>,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Tick,
    Player(&'static str),
    Key(iced::keyboard::Event),
}

fn update(s: &mut Music, m: Msg) -> Task<Msg> {
    match m {
        Msg::Tick => s.track = sys::track(),
        Msg::Player(c) => {
            sys::player(c);
            s.track = sys::track();
        }
        Msg::Key(e) if super::escape_closes(&e) => sys::quit("music"),
        _ => {}
    }
    Task::none()
}

fn fmt(secs: f32) -> String {
    let s = secs.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

fn view(s: &Music) -> Element<'_, Msg> {
    let p = s.p;
    let body: Element<'_, Msg> = match &s.track {
        None => column![
            badge(72.0, p.s2, 10, 0.12, icon(super::icon::MUSIC, p.muted, 28.0).into()),
            text("Nothing playing").size(15).color(p.muted),
        ]
        .spacing(12)
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .into(),
        Some(t) => {
            let ctl = |path: &'static str, msg: &'static str, main: bool| {
                let size = if main { 52.0 } else { 40.0 };
                let fg = if main { p.s1 } else { p.text };
                button(container(icon_filled(path, fg, if main { 22.0 } else { 16.0 })).center(size))
                    .padding(0)
                    .width(size)
                    .height(size)
                    .style(pill(p, main, p.s2, size / 2.0))
                    .on_press(Msg::Player(msg))
            };
            let ratio = if t.length > 0.0 { t.position / t.length } else { 0.0 };
            column![
                row![
                    badge(64.0, p.accent, 10, 0.12, icon(super::icon::MUSIC, p.s1, 26.0).into()),
                    column![text(t.title.clone()).size(16), text(t.artist.clone()).size(13).color(p.muted)].spacing(2),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
                progress_bar(0.0..=1.0, ratio).girth(6).style(move |_| progress_bar::Style {
                    background: p.s2.into(),
                    bar: p.accent.into(),
                    border: iced::Border { radius: 3.0.into(), ..Default::default() },
                }),
                row![text(fmt(t.position)).size(12).color(p.muted), Space::new().width(Length::Fill), text(fmt(t.length)).size(12).color(p.muted)],
                row![
                    ctl(super::icon::PREV, "previous", false),
                    ctl(if t.playing { super::icon::PAUSE } else { super::icon::PLAY }, "play-pause", true),
                    ctl(super::icon::NEXT, "next", false),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
            ]
            .spacing(12)
            .align_x(Alignment::Center)
            .into()
        }
    };
    container(body).padding(18).center_y(Length::Fill).width(Length::Fill).style(super::panel_style(p, 28.0)).into()
}

fn subscription(_: &Music) -> Subscription<Msg> {
    Subscription::batch([iced::time::every(Duration::from_secs(1)).map(|_| Msg::Tick), iced::keyboard::listen().map(Msg::Key)])
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let p = Palette::from_config(&Config::load());
    iced_layershell::application(move || Music { p, track: sys::track() }, || "advina-music".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(subscription)
        .settings(popup_settings(Anchor::Top | Anchor::Right, (340, 250), (12, 230, 0, 0), KeyboardInteractivity::OnDemand))
        .run()
}
