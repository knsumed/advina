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

struct Bar {
    cfg: Config,
    p: Palette,
    time: String,
    battery: Option<u8>,
    workspaces: Vec<(u8, bool)>,
    modified: Option<std::time::SystemTime>,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Tick,
    /// Check whether the settings file changed.
    Check,
    Open(&'static str),
    Workspace(u8),
}

impl Bar {
    fn new() -> Self {
        let cfg = Config::load();
        let mut b = Bar { p: Palette::from_config(&cfg), cfg, time: String::new(), battery: None, workspaces: vec![], modified: Config::modified() };
        b.refresh();
        b
    }

    fn refresh(&mut self) {
        let now = chrono::Local::now();
        self.time = if self.cfg.clock_24h { now.format("%H:%M").to_string() } else { now.format("%-I:%M %p").to_string() };
        self.battery = sys::battery();
        self.workspaces = sys::workspaces();
    }
}

fn update(b: &mut Bar, m: Msg) -> Task<Msg> {
    match m {
        Msg::Tick => b.refresh(),
        Msg::Check => {
            let modified = Config::modified();
            if modified != b.modified {
                b.modified = modified;
                // Colours, transparency, size and position follow the settings file.
                let old = std::mem::replace(&mut b.cfg, Config::load());
                b.p = Palette::from_config(&b.cfg);
                b.refresh();
                if old.bar_height() != b.cfg.bar_height() || old.bar_position != b.cfg.bar_position {
                    let h = b.cfg.bar_height();
                    return Task::batch([
                        Task::done(Msg::AnchorSizeChange(anchor(&b.cfg), (0, h))),
                        Task::done(Msg::ExclusiveZoneChange(h as i32)),
                    ]);
                }
            }
        }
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

    let apps = button(row![super::logo(20.0), text("Applications").size(14)].spacing(8).align_y(Alignment::Center))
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
        let mut battery = row![icon(super::icon::BATTERY, p.text, 18.0)].spacing(4).align_y(Alignment::Center);
        if b.cfg.battery_percentage {
            battery = battery.push(text(format!("{pct}%")).size(13));
        }
        status = status.push(battery);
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
        .style(super::card(p.panel_alpha(b.cfg.panel_opacity.min(100) as f32 / 100.0), 0.0))
        .into()
}

fn subscription(_: &Bar) -> Subscription<Msg> {
    Subscription::batch([
        iced::time::every(Duration::from_secs(2)).map(|_| Msg::Tick),
        iced::time::every(Duration::from_millis(250)).map(|_| Msg::Check),
    ])
}

fn anchor(cfg: &Config) -> Anchor {
    let edge = if cfg.bar_at_bottom() { Anchor::Bottom } else { Anchor::Top };
    edge | Anchor::Left | Anchor::Right
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let cfg = Config::load();
    let (font, height) = (cfg.font.clone(), cfg.bar_height());
    iced_layershell::application(Bar::new, || "advina-bar".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(subscription)
        .settings(Settings {
            default_font: iced::Font::with_name(Box::leak(font.into_boxed_str())),
            antialiasing: true,
            layer_settings: LayerShellSettings {
                anchor: anchor(&cfg),
                size: Some((0, height)),
                exclusive_zone: height as i32,
                keyboard_interactivity: iced_layershell::reexport::KeyboardInteractivity::None,
                ..Default::default()
            },
            ..Default::default()
        })
        .run()
}
