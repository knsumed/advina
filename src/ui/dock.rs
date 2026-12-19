//! The dock (`advina dock`): pinned apps and open ones, on an edge of the
//! main screen. Off until turned on in Settings > Desktop > Dock.
//!
//! When it shows (dock_mode): "always" (windows keep clear of it),
//! "intellihide" (slides away when a window touches it, comes back at the
//! edge) or "autohide" (only while the mouse is at the edge).

use crate::apps::{self, App};
use crate::theme::{Config, Palette};
use iced::widget::{button, column, container, mouse_area, row, text, Space};
use iced::{Alignment, Element, Length, Subscription, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings};
use iced_layershell::to_layer_message;
use serde::Deserialize;
use std::time::{Duration, Instant};

/// One app's place in the dock.
const CELL: u32 = 56;
const ICON: f32 = 42.0;
const GAP: u32 = 4;
const PAD: u32 = 8;
/// Thickness of the dock itself, and of the room around it.
const THICK: u32 = CELL + 2 * PAD;
const MARGIN: u32 = 8;
/// What stays on screen while hidden: the mouse finds it there.
const STRIP: u32 = 4;
/// Room for the right-click menu.
const MENU: u32 = 150;
const SLIDE: f32 = 0.18;

#[derive(Debug, Clone, Deserialize, Default)]
struct Win {
    id: u64,
    app_id: String,
    #[allow(dead_code)]
    title: String,
    focused: bool,
    minimized: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct WmState {
    covered: bool,
    game: bool,
    windows: Vec<Win>,
}

#[derive(Debug, Clone)]
struct Item {
    app: Option<App>,
    /// The pinned id (desktop file name), or the window's app id.
    key: String,
    name: String,
    wins: Vec<u64>,
    focused: bool,
    pinned: bool,
}

struct Dock {
    cfg: Config,
    p: Palette,
    apps: Vec<App>,
    modified: Option<std::time::SystemTime>,
    wm: WmState,
    hover: bool,
    /// When the mouse left, to wait a little before hiding.
    left_at: Option<Instant>,
    /// 0 hidden … 1 shown, and where it is going.
    shown: f32,
    target: f32,
    last_frame: Instant,
    /// Index of the item whose menu is open.
    menu: Option<usize>,
    /// The size asked of the compositor last time.
    asked: (u32, u32),
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Poll,
    State(WmState),
    Frame,
    Enter,
    Exit,
    Click(usize),
    New(usize),
    Menu(usize),
    CloseMenu,
    Pin(usize),
    CloseAll(usize),
    Check,
}

fn vertical(cfg: &Config) -> bool {
    matches!(cfg.dock_position.as_str(), "left" | "right")
}

fn anchor(cfg: &Config) -> Anchor {
    match cfg.dock_position.as_str() {
        "left" => Anchor::Left,
        "right" => Anchor::Right,
        _ => Anchor::Bottom,
    }
}

/// Which installed app a window belongs to.
fn app_for<'a>(apps: &'a [App], app_id: &str) -> Option<&'a App> {
    let id = app_id.to_lowercase();
    if id.is_empty() {
        return None;
    }
    let exe = |a: &App| a.exec.split_whitespace().next().unwrap_or("").rsplit('/').next().unwrap_or("").to_lowercase();
    apps.iter()
        .find(|a| a.id.to_lowercase() == id)
        .or_else(|| apps.iter().find(|a| a.wm_class.to_lowercase() == id))
        .or_else(|| apps.iter().find(|a| a.id.to_lowercase().ends_with(&format!(".{id}"))))
        .or_else(|| apps.iter().find(|a| exe(a) == id))
        .or_else(|| apps.iter().find(|a| a.name.to_lowercase() == id))
}

fn pretty(app_id: &str) -> String {
    let last = app_id.rsplit(['.', '-']).next().unwrap_or(app_id);
    let mut c = last.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_else(|| "Window".into())
}

impl Dock {
    fn items(&self) -> Vec<Item> {
        let mut items: Vec<Item> = self
            .cfg
            .dock_pinned
            .iter()
            .filter_map(|id| self.apps.iter().find(|a| &a.id == id))
            .map(|a| Item { app: Some(a.clone()), key: a.id.clone(), name: a.name.clone(), wins: vec![], focused: false, pinned: true })
            .collect();
        for w in &self.wm.windows {
            let app = app_for(&self.apps, &w.app_id);
            let key = app.map(|a| a.id.clone()).unwrap_or_else(|| w.app_id.clone());
            if key.is_empty() {
                continue;
            }
            match items.iter_mut().find(|i| i.key == key) {
                Some(i) => {
                    i.wins.push(w.id);
                    i.focused |= w.focused && !w.minimized;
                }
                None => items.push(Item {
                    name: app.map(|a| a.name.clone()).unwrap_or_else(|| pretty(&w.app_id)),
                    app: app.cloned(),
                    key,
                    wins: vec![w.id],
                    focused: w.focused && !w.minimized,
                    pinned: false,
                }),
            }
        }
        items
    }

    /// Length of the dock along its edge.
    fn length(&self) -> u32 {
        let n = self.items().len().max(1) as u32;
        n * CELL + (n - 1) * GAP + 2 * PAD
    }

    /// Should it be on screen now?
    fn wanted(&self) -> bool {
        if self.wm.game {
            return false;
        }
        match self.cfg.dock_mode.as_str() {
            "always" => true,
            "autohide" => self.hover,
            _ => self.hover || !self.wm.covered,
        }
    }

    /// The surface size: the whole dock, the strip, or the dock and its menu.
    fn surface(&self) -> (u32, u32) {
        let len = self.length() + if self.menu.is_some() { 120 } else { 0 };
        let thick = if self.shown <= 0.0 && self.target <= 0.0 { STRIP } else { THICK + MARGIN + if self.menu.is_some() { MENU } else { 0 } };
        if vertical(&self.cfg) { (thick, len) } else { (len, thick) }
    }

    fn resize(&mut self) -> Task<Msg> {
        let size = self.surface();
        if size == self.asked {
            return Task::none();
        }
        self.asked = size;
        Task::done(Msg::SizeChange(size))
    }
}

fn poll(cfg: &Config, len: u32) -> Task<Msg> {
    let cmd = format!("dock {} {} {}", cfg.dock_position, THICK + MARGIN, len);
    Task::perform(
        async move {
            let (tx, rx) = iced::futures::channel::oneshot::channel();
            std::thread::spawn(move || {
                let s = crate::sys::wm(&cmd).and_then(|r| serde_json::from_str::<WmState>(r.trim()).ok()).unwrap_or_default();
                let _ = tx.send(s);
            });
            rx.await.unwrap_or_default()
        },
        Msg::State,
    )
}

fn launch(app: &App) {
    apps::launch(app);
}

fn update(d: &mut Dock, m: Msg) -> Task<Msg> {
    match m {
        Msg::Poll => return poll(&d.cfg, d.length()),
        Msg::State(s) => {
            d.wm = s;
            if d.left_at.is_some_and(|t| t.elapsed() > Duration::from_millis(350)) {
                d.left_at = None;
            }
            d.target = if d.wanted() || d.left_at.is_some() { 1.0 } else { 0.0 };
            return d.resize();
        }
        Msg::Frame => {
            let dt = d.last_frame.elapsed().as_secs_f32().min(0.05);
            d.last_frame = Instant::now();
            let step = dt / SLIDE;
            d.shown = if d.target > d.shown { (d.shown + step).min(1.0) } else { (d.shown - step).max(0.0) };
            return d.resize();
        }
        Msg::Enter => {
            d.hover = true;
            d.left_at = None;
            d.target = 1.0;
            d.last_frame = Instant::now();
            return d.resize();
        }
        Msg::Exit => {
            d.hover = false;
            d.left_at = Some(Instant::now());
            d.menu = None;
            return d.resize();
        }
        Msg::Click(i) => {
            d.menu = None;
            let items = d.items();
            let Some(item) = items.get(i) else { return d.resize() };
            match item.wins.len() {
                0 => {
                    if let Some(a) = &item.app {
                        launch(a);
                    }
                }
                1 => {
                    crate::sys::wm(&format!("activate {} toggle", item.wins[0]));
                }
                _ => {
                    // Several windows: the next one each click.
                    let focused = d.wm.windows.iter().position(|w| w.focused && item.wins.contains(&w.id));
                    let next = match focused {
                        Some(f) => {
                            let fid = d.wm.windows[f].id;
                            let k = item.wins.iter().position(|w| *w == fid).unwrap_or(0);
                            item.wins[(k + 1) % item.wins.len()]
                        }
                        None => item.wins[0],
                    };
                    crate::sys::wm(&format!("activate {next}"));
                }
            }
            return Task::batch([d.resize(), poll(&d.cfg, d.length())]);
        }
        Msg::New(i) => {
            d.menu = None;
            if let Some(a) = d.items().get(i).and_then(|i| i.app.clone()) {
                launch(&a);
            }
            return d.resize();
        }
        Msg::Menu(i) => {
            d.menu = if d.menu == Some(i) { None } else { Some(i) };
            return d.resize();
        }
        Msg::CloseMenu => {
            d.menu = None;
            return d.resize();
        }
        Msg::Pin(i) => {
            d.menu = None;
            if let Some(item) = d.items().get(i) {
                if let Some(a) = &item.app {
                    toggle_pin(&a.id);
                    d.cfg = Config::load();
                    d.modified = Config::modified();
                }
            }
            return d.resize();
        }
        Msg::CloseAll(i) => {
            d.menu = None;
            if let Some(item) = d.items().get(i) {
                for w in &item.wins {
                    crate::sys::wm(&format!("close {w}"));
                }
            }
            return d.resize();
        }
        Msg::Check => {
            let modified = Config::modified();
            if modified != d.modified {
                d.modified = modified;
                let old = std::mem::replace(&mut d.cfg, Config::load());
                d.p = Palette::from_config(&d.cfg);
                if !d.cfg.dock {
                    crate::sys::quit("dock");
                }
                if old.dock_position != d.cfg.dock_position || old.dock_mode != d.cfg.dock_mode {
                    d.asked = d.surface();
                    let zone = if d.cfg.dock_mode == "always" { (THICK + MARGIN) as i32 } else { 0 };
                    return Task::batch([Task::done(Msg::AnchorSizeChange(anchor(&d.cfg), d.asked)), Task::done(Msg::ExclusiveZoneChange(zone))]);
                }
            }
        }
        _ => {}
    }
    Task::none()
}

/// Pin an app (by .desktop name) or unpin it. Also used by search.
pub fn toggle_pin(id: &str) {
    let mut pinned = Config::load().dock_pinned;
    if let Some(k) = pinned.iter().position(|p| p == id) {
        pinned.remove(k);
    } else {
        pinned.push(id.to_string());
    }
    let mut arr = toml_edit::Array::new();
    for p in pinned {
        arr.push(p);
    }
    Config::set("dock_pinned", arr);
}

fn view(d: &Dock) -> Element<'_, Msg> {
    let p = d.p;
    let vert = vertical(&d.cfg);
    let items = d.items();
    // Hidden: just the strip that brings it back.
    if d.shown <= 0.0 && d.target <= 0.0 {
        return mouse_area(Space::new().width(Length::Fill).height(Length::Fill)).on_enter(Msg::Enter).into();
    }

    let cell = |i: usize, item: &Item| -> Element<'_, Msg> {
        let logo: Element<Msg> = match &item.app {
            Some(a) => super::app_icon(a, ICON),
            None => super::app_badge(&item.name, ICON),
        };
        let dot_color = if item.focused { p.accent } else { p.muted };
        let dots: Element<Msg> = if item.wins.is_empty() {
            Space::new().width(5).height(5).into()
        } else {
            let n = item.wins.len().min(3);
            let dot = || container(Space::new().width(5).height(5)).style(super::card(dot_color, 3.0));
            if vert {
                column((0..n).map(|_| dot().into())).spacing(3).into()
            } else {
                row((0..n).map(|_| dot().into())).spacing(3).into()
            }
        };
        let pic: Element<Msg> = container(logo).center(ICON + 4.0).into();
        let inner: Element<Msg> = if vert {
            // The dots sit on the screen-edge side.
            let r = if d.cfg.dock_position == "left" { row![dots, pic] } else { row![pic, dots] };
            r.spacing(2).align_y(Alignment::Center).into()
        } else {
            column![pic, dots].spacing(2).align_x(Alignment::Center).into()
        };
        let bg = if item.focused { p.s2 } else { iced::Color::TRANSPARENT };
        let b = button(container(inner).center(CELL as f32)).padding(0).style(super::pill(p, false, bg, 16.0)).on_press(Msg::Click(i));
        mouse_area(b).on_right_press(Msg::Menu(i)).on_middle_press(Msg::New(i)).into()
    };
    let cells: Vec<Element<Msg>> = items.iter().enumerate().map(|(i, it)| cell(i, it)).collect();
    let body: Element<Msg> = if items.is_empty() {
        text("Pin apps from search: right click").size(12).color(p.muted).into()
    } else if vert {
        column(cells).spacing(GAP as f32).into()
    } else {
        row(cells).spacing(GAP as f32).into()
    };
    let alpha = super::popup_alpha();
    let bar = container(body).padding(PAD as u16).style(super::styled_panel(p, 22.0, alpha, false));

    // The menu, beside the item it belongs to.
    let menu: Option<Element<Msg>> = d.menu.and_then(|i| items.get(i).map(|it| (i, it))).map(|(i, it)| {
        let entry = |label: String, msg: Msg| -> Element<Msg> {
            button(text(label).size(13).color(p.text)).width(Length::Fill).padding([6, 12]).style(super::pill(p, false, iced::Color::TRANSPARENT, 12.0)).on_press(msg).into()
        };
        let mut c = column![text(it.name.clone()).size(12).color(p.muted)].spacing(2).padding(8).width(180);
        if it.app.is_some() {
            c = c.push(entry("New window".into(), Msg::New(i)));
            c = c.push(entry(if it.pinned { "Unpin from dock".into() } else { "Pin to dock".into() }, Msg::Pin(i)));
        }
        if !it.wins.is_empty() {
            let label = if it.wins.len() > 1 { format!("Close {} windows", it.wins.len()) } else { "Close".into() };
            c = c.push(entry(label, Msg::CloseAll(i)));
        }
        container(c).style(super::styled_panel(p, 16.0, alpha, false)).into()
    });

    // Slide in from the edge.
    let off = ((1.0 - ease(d.shown)) * (THICK + MARGIN) as f32) as u16;
    let edge_pad = MARGIN as u16;
    let content: Element<Msg> = match d.cfg.dock_position.as_str() {
        "left" => {
            let mut r = row![bar].spacing(8).align_y(Alignment::Center);
            if let Some(m) = menu {
                r = r.push(m);
            }
            container(r).padding(iced::Padding { left: edge_pad as f32 - off as f32, ..Default::default() }).height(Length::Fill).align_y(Alignment::Center).into()
        }
        "right" => {
            let mut r = row![].spacing(8).align_y(Alignment::Center);
            if let Some(m) = menu {
                r = r.push(m);
            }
            r = r.push(bar);
            container(r).padding(iced::Padding { right: edge_pad as f32 - off as f32, ..Default::default() }).width(Length::Fill).height(Length::Fill).align_x(Alignment::End).align_y(Alignment::Center).into()
        }
        _ => {
            let mut c = column![].spacing(8).align_x(Alignment::Center);
            if let Some(m) = menu {
                c = c.push(m);
            }
            c = c.push(bar);
            container(c).padding(iced::Padding { bottom: edge_pad as f32 - off as f32, ..Default::default() }).width(Length::Fill).height(Length::Fill).align_x(Alignment::Center).align_y(Alignment::End).into()
        }
    };
    let area = mouse_area(content).on_enter(Msg::Enter).on_exit(Msg::Exit);
    if d.menu.is_some() {
        // A click beside the menu closes it.
        mouse_area(area).on_press(Msg::CloseMenu).into()
    } else {
        area.into()
    }
}

fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

fn subscription(d: &Dock) -> Subscription<Msg> {
    let mut subs = vec![iced::time::every(Duration::from_millis(300)).map(|_| Msg::Poll), iced::time::every(Duration::from_secs(1)).map(|_| Msg::Check)];
    if (d.shown - d.target).abs() > 0.001 {
        subs.push(iced::time::every(Duration::from_millis(16)).map(|_| Msg::Frame));
    }
    Subscription::batch(subs)
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let cfg = Config::load();
    if !cfg.dock {
        return Ok(());
    }
    let font = cfg.font.clone();
    let boot = || {
        let cfg = Config::load();
        let mut d = Dock {
            p: Palette::from_config(&cfg),
            apps: apps::installed(),
            modified: Config::modified(),
            wm: WmState::default(),
            hover: false,
            left_at: None,
            shown: 0.0,
            target: 1.0,
            last_frame: Instant::now(),
            menu: None,
            asked: (0, 0),
            cfg,
        };
        d.asked = d.surface();
        let first = poll(&d.cfg, d.length());
        (d, first)
    };
    let mut d0 = Dock {
        p: Palette::from_config(&cfg),
        apps: Vec::new(),
        modified: None,
        wm: WmState::default(),
        hover: false,
        left_at: None,
        shown: 0.0,
        target: 1.0,
        last_frame: Instant::now(),
        menu: None,
        asked: (0, 0),
        cfg: cfg.clone(),
    };
    d0.apps = apps::installed();
    let size = d0.surface();
    let zone = if cfg.dock_mode == "always" { (THICK + MARGIN) as i32 } else { 0 };
    iced_layershell::application(boot, || "advina-dock".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(subscription)
        .settings(Settings {
            default_font: iced::Font::with_name(Box::leak(font.into_boxed_str())),
            antialiasing: true,
            layer_settings: LayerShellSettings {
                anchor: anchor(&cfg),
                size: Some(size),
                exclusive_zone: zone,
                layer: Layer::Top,
                keyboard_interactivity: KeyboardInteractivity::None,
                ..Default::default()
            },
            ..Default::default()
        })
        .run()
}
