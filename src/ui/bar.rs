//! The top bar: Applications, workspaces, music, status pill and power.

use super::{icon, pill};
use crate::sys;
use crate::theme::{Config, Palette};
use crate::tray;
use iced::widget::{button, column, container, row, text, Space};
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
    /// Seconds since the screen recording started, while it runs.
    rec: Option<u64>,
    /// The system tray (apps' icons), once the D-Bus side is up.
    tray: Option<tray::Tray>,
    tray_starting: bool,
    tray_items: Vec<(tray::Item, TrayIcon)>,
    /// Pointer position over the bar, to place tray menus under it.
    cursor: iced::Point,
}

/// A tray icon ready to draw (decoded once, not every frame).
#[derive(Debug, Clone)]
enum TrayIcon {
    Svg(iced::widget::svg::Handle),
    Image(iced::widget::image::Handle),
    None,
}

impl TrayIcon {
    fn from(icon: &tray::Icon) -> Self {
        match icon {
            tray::Icon::File(f) if f.extension().is_some_and(|x| x == "svg") => TrayIcon::Svg(iced::widget::svg::Handle::from_path(f)),
            tray::Icon::File(f) => TrayIcon::Image(iced::widget::image::Handle::from_path(f)),
            tray::Icon::Pixels(w, h, rgba) => TrayIcon::Image(iced::widget::image::Handle::from_rgba(*w, *h, rgba.clone())),
            tray::Icon::None => TrayIcon::None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Click {
    Left,
    Right,
    Middle,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Tick,
    /// Ask the compositor for the workspaces (often, so the dots follow Super+1..4 at once).
    PollWorkspaces,
    Workspaces(Vec<(u8, bool)>),
    /// Check whether the settings file changed.
    Check,
    Open(&'static str),
    Workspace(u8),
    StopRecording,
    Update,
    TrayReady(Option<tray::Tray>),
    TrayItems(Vec<tray::Item>),
    Tray(usize, Click),
    Cursor(iced::Point),
}

impl Bar {
    fn new() -> Self {
        let cfg = Config::load();
        let mut b = Bar { p: Palette::from_config(&cfg), cfg, time: String::new(), battery: None, workspaces: vec![], modified: Config::modified(), rec: None, tray: None, tray_starting: false, tray_items: vec![], cursor: iced::Point::ORIGIN };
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
        Msg::Tick => {
            b.refresh();
            if let Some(t) = b.tray.clone() {
                return Task::perform(tray::poll(t), Msg::TrayItems);
            }
            if !b.tray_starting {
                b.tray_starting = true;
                return Task::perform(tray::start(), Msg::TrayReady);
            }
        }
        Msg::TrayReady(t) => {
            b.tray_starting = false;
            if let Some(t) = t {
                b.tray = Some(t.clone());
                return Task::perform(tray::poll(t), Msg::TrayItems);
            }
        }
        Msg::TrayItems(items) => {
            let same = items.len() == b.tray_items.len() && items.iter().zip(&b.tray_items).all(|(a, (b, _))| a == b);
            if !same {
                b.tray_items = items.into_iter().map(|i| {
                    let icon = TrayIcon::from(&i.icon);
                    (i, icon)
                }).collect();
            }
        }
        Msg::Cursor(p) => b.cursor = p,
        Msg::Tray(i, click) => {
            let (Some(t), Some((item, _))) = (b.tray.clone(), b.tray_items.get(i).cloned()) else { return Task::none() };
            let (x, y) = menu_spot(&b.cfg, b.cursor);
            let conn = t.conn.clone();
            let key = item.key.clone();
            let menu = matches!(click, Click::Right) || (matches!(click, Click::Left) && item.is_menu);
            if menu {
                match &item.menu {
                    Some(path) => {
                        let exe = sys::self_exe();
                        sys::spawn(&exe, &["tray-menu", &key, path, &x.to_string(), &y.to_string()]);
                    }
                    None => return Task::perform(tray::context_menu(conn, key, x, y), |_| Msg::Check),
                }
            } else if matches!(click, Click::Middle) {
                return Task::perform(tray::secondary(conn, key, x, y), |_| Msg::Check);
            } else {
                return Task::perform(tray::activate(conn, key, x, y), |_| Msg::Check);
            }
        }
        Msg::PollWorkspaces => return Task::perform(async { sys::workspaces() }, Msg::Workspaces),
        Msg::Workspaces(w) => {
            if b.workspaces != w {
                b.workspaces = w;
            }
        }
        Msg::Check => {
            b.rec = crate::record::recording_since().map(|t| t.elapsed().map(|d| d.as_secs()).unwrap_or(0));
            let modified = Config::modified();
            if modified != b.modified {
                b.modified = modified;
                // Colours, transparency, size and position follow the settings file.
                let old = std::mem::replace(&mut b.cfg, Config::load());
                b.p = Palette::from_config(&b.cfg);
                crate::fetch::write();
                b.refresh();
                if old.bar_thickness() != b.cfg.bar_thickness() || old.bar_position != b.cfg.bar_position {
                    return Task::batch([
                        Task::done(Msg::AnchorSizeChange(anchor(&b.cfg), size(&b.cfg))),
                        Task::done(Msg::ExclusiveZoneChange(b.cfg.bar_thickness() as i32)),
                    ]);
                }
            }
        }
        Msg::Open(name) => sys::open_popup(name),
        Msg::Update => sys::spawn(&sys::self_exe(), &["update"]),
        Msg::StopRecording => {
            b.rec = None;
            sys::spawn(&sys::self_exe(), &["record"]);
        }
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
    let vertical = b.cfg.bar_vertical();
    let round = |content: Element<'static, Msg>, msg: Msg| -> Element<'static, Msg> {
        button(container(content).center(30)).padding(0).width(30).height(30).style(pill(p, false, p.s1, 15.0)).on_press(msg).into()
    };

    let item = |id: &str| -> Element<'_, Msg> {
        match id {
            "apps" if vertical => round(super::logo(20.0, p.accent).into(), Msg::Open("search")),
            "apps" => button(row![super::logo(20.0, p.accent), text("Applications").size(14)].spacing(8).align_y(Alignment::Center))
                .padding([6, 12])
                .style(pill(p, false, p.s1, 15.0))
                .on_press(Msg::Open("search"))
                .into(),
            "workspaces" => {
                let dot = |i: u8, on: bool| -> Element<Msg> {
                    let (w, h) = if on { (22.0, 8.0) } else { (8.0, 8.0) };
                    let (w, h) = if vertical { (h, w) } else { (w, h) };
                    button(Space::new().width(w).height(h)).padding(0).style(pill(p, on, p.s3, 4.0)).on_press(Msg::Workspace(i)).into()
                };
                // While the screen is recorded: a small red ball (blinking)
                // next to the workspaces; a click stops the recording.
                let rec = b.rec.as_ref().map(|secs| -> Element<Msg> {
                    let lit = secs % 2 == 0;
                    let red = iced::Color { a: if lit { 1.0 } else { 0.45 }, ..iced::Color::from_rgb8(0xe0, 0x4f, 0x4f) };
                    button(Space::new().width(10).height(10)).padding(0).style(pill(p, false, red, 5.0)).on_press(Msg::StopRecording).into()
                });
                let dots: Element<Msg> = if vertical {
                    column(b.workspaces.iter().map(|&(i, on)| dot(i, on))).push(rec).spacing(6).align_x(Alignment::Center).into()
                } else {
                    row(b.workspaces.iter().map(|&(i, on)| dot(i, on))).push(rec).spacing(6).align_y(Alignment::Center).into()
                };
                container(dots).padding(if vertical { [10, 11] } else { [11, 10] }).style(super::card(p.s1, 15.0)).into()
            }
            "music" => round(icon(super::icon::MUSIC, p.text, 16.0).into(), Msg::Open("music")),
            // Updates the system in a terminal.
            "updates" => round(icon(super::icon::UPDATE, p.text, 16.0).into(), Msg::Update),
            "status" => {
                let battery = b.battery.map(|pct| {
                    let mut r = row![icon(super::icon::BATTERY, p.text, 18.0)].spacing(4).align_y(Alignment::Center);
                    if b.cfg.battery_percentage && !vertical {
                        r = r.push(text(format!("{pct}%")).size(13));
                    }
                    r
                });
                let content: Element<Msg> = if vertical {
                    // Hours over minutes, to fit the narrow bar.
                    let (h, m) = b.time.split_once(':').unwrap_or((&b.time, ""));
                    let mut c = column![icon(super::icon::WIFI, p.text, 16.0), icon(super::icon::SOUND, p.text, 16.0)].spacing(10).align_x(Alignment::Center);
                    if let Some(bat) = battery {
                        c = c.push(bat);
                    }
                    let m = m.split_whitespace().next().unwrap_or("");
                    c.push(column![text(h.to_string()).size(13), text(m.to_string()).size(13)].align_x(Alignment::Center)).into()
                } else {
                    let mut r = row![icon(super::icon::WIFI, p.text, 16.0), icon(super::icon::SOUND, p.text, 16.0)].spacing(12).align_y(Alignment::Center);
                    if let Some(bat) = battery {
                        r = r.push(bat);
                    }
                    r.push(text(b.time.clone()).size(14)).into()
                };
                button(content).padding(if vertical { [12, 6] } else { [6, 14] }).style(pill(p, false, p.s1, 15.0)).on_press(Msg::Open("panel")).into()
            }
            _ => round(icon(super::icon::POWER, p.text, 16.0).into(), Msg::Open("power")),
        }
    };

    // The apps' tray icons, in their own pill before the right-hand items.
    let tray: Option<Element<Msg>> = (!b.tray_items.is_empty()).then(|| {
        let icons = b.tray_items.iter().enumerate().map(|(i, (_, ic))| -> Element<Msg> {
            let pic: Element<Msg> = match ic {
                TrayIcon::Svg(h) => iced::widget::svg(h.clone()).width(18).height(18).into(),
                TrayIcon::Image(h) => iced::widget::image(h.clone()).width(18).height(18).into(),
                TrayIcon::None => icon(super::icon::SETTINGS, p.muted, 16.0).into(),
            };
            let btn = button(container(pic).center(24)).padding(0).width(24).height(24).style(pill(p, false, p.s1, 12.0)).on_press(Msg::Tray(i, Click::Left));
            iced::widget::mouse_area(btn).on_right_press(Msg::Tray(i, Click::Right)).on_middle_press(Msg::Tray(i, Click::Middle)).into()
        });
        let group: Element<Msg> = if vertical {
            column(icons).spacing(4).align_x(Alignment::Center).into()
        } else {
            row(icons).spacing(4).align_y(Alignment::Center).into()
        };
        container(group).padding(3).style(super::card(p.s1, 15.0)).into()
    });

    let (start, end) = b.cfg.bar_layout();
    let content: Element<Msg> = if vertical {
        column(start.iter().map(|id| item(id)))
            .push(Space::new().height(Length::Fill))
            .push(tray)
            .extend(end.iter().map(|id| item(id)))
            .spacing(8)
            .padding([12, 5])
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .into()
    } else {
        row(start.iter().map(|id| item(id)))
            .push(Space::new().width(Length::Fill))
            .push(tray)
            .extend(end.iter().map(|id| item(id)))
            .spacing(8)
            .padding([5, 12])
            .align_y(Alignment::Center)
            .into()
    };

    let bar = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(super::card(p.panel_alpha(b.cfg.panel_opacity.min(100) as f32 / 100.0), 0.0));
    iced::widget::mouse_area(bar).on_move(Msg::Cursor).into()
}

/// Where a tray menu opens (screen coordinates): under the pointer, just
/// past the bar. Far values are pulled back on screen by the menu itself.
fn menu_spot(cfg: &Config, at: iced::Point) -> (i32, i32) {
    let past = cfg.bar_thickness() as i32 + 6;
    match cfg.bar_position.as_str() {
        "bottom" => (at.x as i32, 100_000),
        "left" => (past, at.y as i32),
        "right" => (100_000, at.y as i32),
        _ => (at.x as i32, past),
    }
}

fn subscription(_: &Bar) -> Subscription<Msg> {
    Subscription::batch([
        iced::time::every(Duration::from_secs(2)).map(|_| Msg::Tick),
        iced::time::every(Duration::from_millis(250)).map(|_| Msg::Check),
        iced::time::every(Duration::from_millis(80)).map(|_| Msg::PollWorkspaces),
    ])
}

fn anchor(cfg: &Config) -> Anchor {
    match cfg.bar_position.as_str() {
        "bottom" => Anchor::Bottom | Anchor::Left | Anchor::Right,
        "left" => Anchor::Left | Anchor::Top | Anchor::Bottom,
        "right" => Anchor::Right | Anchor::Top | Anchor::Bottom,
        _ => Anchor::Top | Anchor::Left | Anchor::Right,
    }
}

/// Layer size: (0, height) along the top or bottom, (width, 0) on a side.
fn size(cfg: &Config) -> (u32, u32) {
    if cfg.bar_vertical() {
        (cfg.bar_thickness(), 0)
    } else {
        (0, cfg.bar_thickness())
    }
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let cfg = Config::load();
    let font = cfg.font.clone();
    iced_layershell::application(Bar::new, || "advina-bar".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(subscription)
        .settings(Settings {
            default_font: iced::Font::with_name(Box::leak(font.into_boxed_str())),
            antialiasing: true,
            layer_settings: LayerShellSettings {
                anchor: anchor(&cfg),
                size: Some(size(&cfg)),
                exclusive_zone: cfg.bar_thickness() as i32,
                keyboard_interactivity: iced_layershell::reexport::KeyboardInteractivity::None,
                ..Default::default()
            },
            ..Default::default()
        })
        .run()
}
