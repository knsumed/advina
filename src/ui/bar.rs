//! The top bar: Applications, workspaces, music, status pill and power.

use super::{icon, pill};
use crate::sys;
use crate::theme::{Config, Palette};
use iced::widget::{button, container, row, text, Space};
use iced::{Alignment, Element, Length, Subscription, Task};
use iced_layershell::reexport::Anchor;
use iced_layershell::settings::{LayerShellSettings, Settings};
use iced_layershell::to_layer_message;
use std::time::Duration;

pub const HEIGHT: u32 = 40;

struct Bar {
    cfg: Config,
    p: Palette,
    time: String,
    battery: Option<u8>,
    workspaces: Vec<(u8, bool)>,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Tick,
    Open(&'static str),
    Workspace(u8),
}

impl Bar {
    fn new() -> Self {
        let cfg = Config::load();
        let mut b = Bar { p: Palette::from_config(&cfg), cfg, time: String::new(), battery: None, workspaces: vec![] };
        b.refresh();
        b
    }

    fn refresh(&mut self) {
        // Colours follow the settings file without a restart.
        self.cfg = Config::load();
        self.p = Palette::from_config(&self.cfg);
        let now = chrono::Local::now();
        self.time = if self.cfg.clock_24h { now.format("%H:%M").to_string() } else { now.format("%-I:%M %p").to_string() };
        self.battery = sys::battery();
        self.workspaces = sys::workspaces();
    }
}

fn update(b: &mut Bar, m: Msg) -> Task<Msg> {
    match m {
        Msg::Tick => b.refresh(),
        Msg::Open(name) => sys::open_popup(name),
        Msg::Workspace(i) => {
            sys::focus_workspace(i);
            b.workspaces.iter_mut().for_each(|w| w.1 = w.0 == i);
        }
        _ => {}
    }
    Task::none()
}

fn view(b: &Bar) -> Element<'_, Msg> {
    let p = b.p;
    let round = |content: Element<'static, Msg>, msg: Msg| -> Element<'static, Msg> {
        button(container(content).center(30)).padding(0).width(30).height(30).style(pill(p, false, p.s1, 15.0)).on_press(msg).into()
    };

    let apps = button(row![icon(super::icon::APPS, p.text, 16.0), text("Applications").size(14)].spacing(8).align_y(Alignment::Center))
        .padding([6, 12])
        .style(pill(p, false, p.s1, 15.0))
        .on_press(Msg::Open("search"));

    let dots = row(b.workspaces.iter().map(|&(i, on)| {
        let w = if on { 22.0 } else { 8.0 };
        button(Space::new().width(w).height(8))
            .padding(0)
            .style(pill(p, on, p.s3, 4.0))
            .on_press(Msg::Workspace(i))
            .into()
    }))
    .spacing(6)
    .align_y(Alignment::Center);
    let dots = container(dots).padding([11, 10]).style(super::card(p.s1, 15.0));

    let mut status = row![icon(super::icon::WIFI, p.text, 16.0), icon(super::icon::SOUND, p.text, 16.0)].spacing(12).align_y(Alignment::Center);
    if let Some(pct) = b.battery {
        status = status.push(row![icon(super::icon::BATTERY, p.text, 18.0), text(format!("{pct}%")).size(13)].spacing(4).align_y(Alignment::Center));
    }
    status = status.push(text(b.time.clone()).size(14));
    let status = button(status).padding([6, 14]).style(pill(p, false, p.s1, 15.0)).on_press(Msg::Open("panel"));

    let content = row![
        apps,
        dots,
        Space::new().width(Length::Fill),
        round(icon(super::icon::MUSIC, p.text, 16.0).into(), Msg::Open("music")),
        status,
        round(icon(super::icon::POWER, p.text, 16.0).into(), Msg::Open("power")),
    ]
    .spacing(8)
    .padding([5, 12])
    .align_y(Alignment::Center);

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(super::card(p.panel_alpha(0.72), 0.0))
        .into()
}

fn subscription(_: &Bar) -> Subscription<Msg> {
    iced::time::every(Duration::from_secs(2)).map(|_| Msg::Tick)
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let font = Config::load().font;
    iced_layershell::application(Bar::new, || "advina-bar".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(subscription)
        .settings(Settings {
            default_font: iced::Font::with_name(Box::leak(font.into_boxed_str())),
            antialiasing: true,
            layer_settings: LayerShellSettings {
                anchor: Anchor::Top | Anchor::Left | Anchor::Right,
                size: Some((0, HEIGHT)),
                exclusive_zone: HEIGHT as i32,
                keyboard_interactivity: iced_layershell::reexport::KeyboardInteractivity::None,
                ..Default::default()
            },
            ..Default::default()
        })
        .run()
}
