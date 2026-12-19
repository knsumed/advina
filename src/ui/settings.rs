//! The Settings app: a normal window (Super+H), with a sidebar of sections
//! as in the mockup. Every change is written to ~/.config/advina/config.toml
//! and applied at once by the compositor and the bar; sound, Wi-Fi,
//! Bluetooth, brightness and power modes go through the usual system tools.

use super::{icon, pill};
use crate::sys;
use crate::theme::{accent_hex, bar_item_label, hex, surfaces, Config, Palette, BAR_END, BAR_START};
use iced::widget::{button, column, container, image, pick_list, row, scrollable, slider, text, text_input, toggler, Space};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Font, Length, Subscription, Task, Theme};
use std::time::Duration;

pub const ACCENTS: [(&str, &str); 6] = [("peach", "Peach"), ("sky", "Sky"), ("mint", "Mint"), ("lilac", "Lilac"), ("rose", "Rose"), ("butter", "Butter")];
pub const SURFACES: [(&str, &str); 6] = [("brown", "Brown"), ("slate", "Slate"), ("forest", "Forest"), ("plum", "Plum"), ("wine", "Wine"), ("graphite", "Graphite")];
pub const LAYOUTS: [&str; 16] = ["us", "fr", "de", "gb", "es", "it", "be", "ch", "ca", "pt", "br", "nl", "se", "no", "dk", "pl"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Appearance,
    Panel,
    Display,
    Sound,
    Connections,
    Keyboard,
    Power,
    Time,
    Users,
    About,
}

const SECTIONS: [(Section, &str, &str); 10] = [
    (Section::Appearance, "Appearance", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18zM12 3v18"),
    (Section::Panel, "Panel", "M5 4h14a2 2 0 0 1 2 2v3H3V6a2 2 0 0 1 2-2zM3 13h18M3 17h12"),
    (Section::Display, "Display", "M6 4h12a3 3 0 0 1 3 3v7a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3zM8 21h8M12 17v4"),
    (Section::Sound, "Sound", "M11 5L6 9H3v6h3l5 4zM15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13"),
    (Section::Connections, "Connections", "M2 9a15 15 0 0 1 20 0M5 12.5a10 10 0 0 1 14 0M8.5 16a5 5 0 0 1 7 0M12 19.5h.01"),
    (Section::Keyboard, "Keyboard & mouse", "M4 7h16a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1zM7 11h.01M11 11h.01M15 11h.01M8 14h8"),
    (Section::Power, "Power", "M12 3v8M6.3 6.8a8 8 0 1 0 11.4 0"),
    (Section::Time, "Date & time", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18zM12 7v5l3 2"),
    (Section::Users, "Users", "M12 4a4 4 0 1 0 0 8a4 4 0 1 0 0-8zM4 21a8 8 0 0 1 16 0"),
    (Section::About, "About", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18zM12 11v5M12 7.5h.01"),
];

/// A value to store in the settings file.
#[derive(Debug, Clone)]
pub enum Val {
    Str(String),
    Bool(bool),
    Int(i64),
    Float(f64),
    List(Vec<String>),
}

impl From<Val> for toml_edit::Value {
    fn from(v: Val) -> Self {
        match v {
            Val::Str(s) => s.into(),
            Val::Bool(b) => b.into(),
            Val::Int(i) => i.into(),
            Val::Float(f) => ((f * 100.0).round() / 100.0).into(),
            Val::List(l) => l.iter().collect::<toml_edit::Array>().into(),
        }
    }
}

struct Settings {
    section: Section,
    cfg: Config,
    p: Palette,
    thumbs: Vec<(String, String, image::Handle)>,
    fonts: Vec<String>,
    // Live system state.
    volume: Option<(u8, bool)>,
    brightness: Option<u8>,
    night: bool,
    wifi: Option<bool>,
    ssid: Option<String>,
    networks: Vec<String>,
    bt: Option<bool>,
    profile: Option<String>,
    battery: Option<u8>,
    sinks: Vec<(u32, String, bool)>,
    /// Slider values while dragging (written when released).
    opacity: u8,
    speed: f64,
    about: Vec<(&'static str, String)>,
    screens: super::screens::Screens,
    /// The weather town while it is being typed.
    place: String,
}

#[derive(Debug, Clone)]
enum Msg {
    Section(Section),
    Set(&'static str, Val),
    Opacity(u8),
    Speed(f64),
    SpeedDone,
    Picker,
    Volume(u8),
    Mute,
    Brightness(u8),
    Night(bool),
    Wifi(bool),
    Connect(String),
    Bt(bool),
    Profile(&'static str),
    Welcome,
    /// Move a bar item up (-1) or down (+1) within its side.
    MoveItem(&'static str, i32),
    /// Send a bar item to the other side.
    SwapSide(&'static str),
    ResetPanel,
    Sink(u32),
    Password,
    Screens(super::screens::DMsg),
    Widgets(bool),
    Place(String),
    PlaceDone,
    Tick,
}

fn read(cmd: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(cmd).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
}

fn installed_fonts() -> Vec<String> {
    let mut fonts: Vec<String> = read("fc-list", &[":", "family"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split(',').next())
        .map(|f| f.trim().to_string())
        .filter(|f| !f.is_empty())
        .collect();
    fonts.sort();
    fonts.dedup();
    fonts
}

fn about() -> Vec<(&'static str, String)> {
    let os = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())))
        .unwrap_or_else(|| "Linux".into());
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("model name").map(|v| v.trim_start_matches([' ', '\t', ':']).to_string())))
        .unwrap_or_else(|| "Unknown".into());
    let mem = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("MemTotal:").and_then(|v| v.split_whitespace().next()?.parse::<f64>().ok())))
        .map(|kb| format!("{:.1} GB", kb / 1024.0 / 1024.0))
        .unwrap_or_else(|| "Unknown".into());
    let host = std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()).unwrap_or_default();
    vec![
        ("Desktop", format!("advina {}", env!("CARGO_PKG_VERSION"))),
        ("Window manager", "advina-compositor".into()),
        ("System", os),
        ("Kernel", read("uname", &["-r"]).unwrap_or_default()),
        ("Processor", cpu),
        ("Memory", mem),
        ("Device name", host),
    ]
}

impl Settings {
    fn new() -> Self {
        let cfg = Config::load();
        let thumbs = advina_wallpaper::list()
            .into_iter()
            .take(24)
            .filter_map(|w| {
                let pic = advina_wallpaper::render(&w, 192, 120)?;
                Some((w.id, w.name, image::Handle::from_rgba(pic.width, pic.height, pic.rgba)))
            })
            .collect();
        let mut s = Settings {
            section: Section::Appearance,
            p: Palette::from_config(&cfg),
            opacity: cfg.panel_opacity.min(100),
            speed: cfg.pointer_speed,
            cfg,
            thumbs,
            fonts: installed_fonts(),
            volume: None,
            brightness: None,
            night: false,
            wifi: None,
            ssid: None,
            networks: Vec::new(),
            bt: None,
            profile: None,
            battery: None,
            sinks: Vec::new(),
            about: about(),
            screens: super::screens::Screens::load(),
            place: String::new(),
        };
        s.place = s.cfg.weather_place.clone();
        s.refresh();
        s
    }

    fn refresh(&mut self) {
        self.volume = sys::volume();
        self.brightness = sys::brightness();
        self.night = sys::night_on();
        self.wifi = sys::wifi_on();
        self.ssid = sys::wifi_ssid();
        self.bt = sys::bluetooth_on();
        self.profile = sys::power_profile();
        self.battery = sys::battery();
        self.sinks = sys::sinks();
    }

    fn save_bar(&mut self, start: Vec<&str>, end: Vec<&str>) {
        self.set("bar_start", Val::List(start.iter().map(|s| s.to_string()).collect()));
        self.set("bar_end", Val::List(end.iter().map(|s| s.to_string()).collect()));
    }

    fn set(&mut self, key: &str, v: Val) {
        Config::set(key, v);
        self.cfg = Config::load();
        self.p = Palette::from_config(&self.cfg);
    }
}

fn update(s: &mut Settings, m: Msg) -> Task<Msg> {
    match m {
        Msg::Section(sec) => {
            s.section = sec;
            if sec == Section::Connections && s.wifi == Some(true) {
                s.networks = sys::wifi_networks();
            }
        }
        Msg::Set(key, v) => s.set(key, v),
        Msg::Opacity(v) => {
            // The bar follows while dragging.
            s.opacity = v;
            s.set("panel_opacity", Val::Int(v as i64));
        }
        Msg::Speed(v) => s.speed = v,
        Msg::SpeedDone => s.set("pointer_speed", Val::Float(s.speed)),
        Msg::Picker => sys::open_popup("wallpapers"),
        Msg::Welcome => sys::spawn(&sys::self_exe(), &["welcome"]),
        Msg::MoveItem(id, d) => {
            let (mut start, mut end) = s.cfg.bar_layout();
            for list in [&mut start, &mut end] {
                if let Some(i) = list.iter().position(|x| *x == id) {
                    let j = (i as i32 + d).clamp(0, list.len() as i32 - 1) as usize;
                    list.swap(i, j);
                }
            }
            s.save_bar(start, end);
        }
        Msg::SwapSide(id) => {
            let (mut start, mut end) = s.cfg.bar_layout();
            if let Some(i) = start.iter().position(|x| *x == id) {
                start.remove(i);
                end.insert(0, id);
            } else if let Some(i) = end.iter().position(|x| *x == id) {
                end.remove(i);
                start.push(id);
            }
            s.save_bar(start, end);
        }
        Msg::ResetPanel => {
            s.save_bar(BAR_START.to_vec(), BAR_END.to_vec());
            s.set("bar_position", Val::Str("top".into()));
            s.set("bar_size", Val::Str("m".into()));
            s.opacity = 72;
            s.set("panel_opacity", Val::Int(72));
        }
        Msg::Sink(id) => {
            sys::set_default_sink(id);
            s.sinks.iter_mut().for_each(|k| k.2 = k.0 == id);
        }
        Msg::Password => sys::spawn_shell("${TERMINAL:-foot} -e passwd"),
        Msg::Volume(v) => {
            sys::set_volume(v);
            s.volume = Some((v, false));
        }
        Msg::Mute => {
            sys::toggle_mute();
            s.volume = sys::volume();
        }
        Msg::Brightness(v) => {
            sys::set_brightness(v);
            s.brightness = Some(v);
        }
        Msg::Night(on) => {
            sys::set_night(on);
            s.night = on;
        }
        Msg::Wifi(on) => {
            sys::set_wifi(on);
            s.wifi = Some(on);
            if !on {
                s.networks.clear();
            }
        }
        Msg::Connect(ssid) => sys::connect_wifi(&ssid),
        Msg::Bt(on) => {
            sys::set_bluetooth(on);
            s.bt = Some(on);
        }
        Msg::Profile(p) => {
            sys::set_power_profile(p);
            s.profile = Some(p.into());
        }
        Msg::Screens(d) => s.screens.update(d),
        Msg::Widgets(on) => {
            s.set("widgets", Val::Bool(on));
            // The widgets close by themselves when turned off.
            if on {
                sys::spawn(&sys::self_exe(), &["widgets"]);
            }
        }
        Msg::Place(v) => s.place = v,
        Msg::PlaceDone => s.set("weather_place", Val::Str(s.place.trim().to_string())),
        Msg::Tick => {
            s.screens.update(super::screens::DMsg::Tick);
            s.refresh();
            // Changes made elsewhere (the picker, the file) show up here too.
            let cfg = Config::load();
            s.p = Palette::from_config(&cfg);
            s.cfg = cfg;
        }
    }
    Task::none()
}

// ---------------------------------------------------------------- widgets

/// The weather town, saved on Enter or when the field loses focus.
fn place_input(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let changed = s.place.trim() != s.cfg.weather_place;
    let input = text_input("Automatic", &s.place).on_input(Msg::Place).on_submit(Msg::PlaceDone).size(14).padding([8, 14]).width(200).style(move |_, _| text_input::Style {
        background: Background::Color(p.s0),
        border: Border { radius: 16.0.into(), width: 1.0, color: p.s3 },
        icon: p.muted,
        placeholder: p.muted,
        value: p.text,
        selection: Color { a: 0.5, ..p.accent },
    });
    let mut r = row![input].spacing(8).align_y(Alignment::Center);
    if changed {
        r = r.push(button(text("Save").size(13)).padding([7, 14]).style(super::pill(p, true, p.s2, 16.0)).on_press(Msg::PlaceDone));
    }
    r.into()
}

fn title<'a>(p: Palette, t: &'a str) -> Element<'a, Msg> {
    text(t).size(26).font(Font { weight: iced::font::Weight::Bold, ..Font::default() }).color(p.text).into()
}

/// A group of rows on a rounded card.
fn group<'a>(p: Palette, label: &'a str, rows: Vec<Element<'a, Msg>>) -> Element<'a, Msg> {
    column![
        text(label.to_uppercase()).size(12).color(p.muted),
        container(column(rows).spacing(4)).padding([8, 18]).width(Length::Fill).style(super::card(p.s1, 22.0)),
    ]
    .spacing(8)
    .into()
}

/// One line: label (and a hint under it) on the left, the control on the right.
fn line<'a>(p: Palette, label: &'a str, hint: Option<String>, control: Element<'a, Msg>) -> Element<'a, Msg> {
    let mut left = column![text(label).size(15).color(p.text)].spacing(2);
    if let Some(h) = hint {
        left = left.push(text(h).size(12).color(p.muted));
    }
    row![left.width(Length::Fill), control].align_y(Alignment::Center).padding([10, 0]).spacing(16).into()
}

pub fn switch<'a, M: Clone + 'a>(p: Palette, on: bool, msg: impl Fn(bool) -> M + 'a) -> Element<'a, M> {
    toggler(on)
        .on_toggle(msg)
        .size(24)
        .style(move |_, status| {
            let on = matches!(status, toggler::Status::Active { is_toggled: true } | toggler::Status::Hovered { is_toggled: true });
            toggler::Style {
                background: Background::Color(if on { p.accent } else { p.s3 }),
                background_border_width: 0.0,
                background_border_color: Color::TRANSPARENT,
                foreground: Background::Color(if on { p.s1 } else { p.text }),
                foreground_border_width: 0.0,
                foreground_border_color: Color::TRANSPARENT,
                text_color: None,
                border_radius: None,
                padding_ratio: 0.12,
            }
        })
        .into()
}

/// Pill buttons where one option is selected.
pub fn segmented<'a, M: Clone + 'a>(p: Palette, options: &[(&'static str, &'static str)], current: &str, msg: impl Fn(&'static str) -> M) -> Element<'a, M> {
    let buttons = options.iter().map(|&(value, label)| {
        let on = value == current;
        button(text(label).size(13)).padding([7, 14]).style(pill(p, on, Color::TRANSPARENT, 16.0)).on_press(msg(value)).into()
    });
    container(row(buttons).spacing(2)).padding(3).style(super::card(p.s0, 19.0)).into()
}

pub fn bar_slider<'a, M: Clone + 'a>(p: Palette, range: std::ops::RangeInclusive<u8>, value: u8, msg: impl Fn(u8) -> M + 'a) -> iced::widget::Slider<'a, u8, M> {
    slider(range, value, msg).width(240).height(28).style(move |_, _| slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(p.accent), Background::Color(p.s3)),
            width: 8.0,
            border: Border { radius: 4.0.into(), ..Border::default() },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 10.0 },
            background: Background::Color(p.text),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    })
}

pub fn swatch<'a, M: Clone + 'a>(p: Palette, fill: Color, on: bool, label: &'static str, msg: M) -> Element<'a, M> {
    let dot = container(Space::new().width(30).height(30)).style(super::card(fill, 15.0));
    let ring = container(dot).padding(3).style(super::card(if on { p.text } else { Color::TRANSPARENT }, 18.0));
    column![button(ring).padding(0).style(|_, _| button::Style::default()).on_press(msg), text(label).size(11).color(p.muted)]
        .spacing(4)
        .align_x(Alignment::Center)
        .width(56)
        .into()
}

// ---------------------------------------------------------------- pages

fn appearance(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let accents = row(ACCENTS.iter().map(|&(id, label)| swatch(p, hex(accent_hex(id)), s.cfg.accent == id, label, Msg::Set("accent", Val::Str(id.into())))));
    let backgrounds = row(SURFACES.iter().map(|&(id, label)| swatch(p, hex(surfaces(id)[2]), s.cfg.background == id, label, Msg::Set("background", Val::Str(id.into())))));

    let current = advina_wallpaper::find(&s.cfg.wallpaper).id;
    let thumbs: Vec<Element<Msg>> = s
        .thumbs
        .iter()
        .map(|(id, name, handle)| {
            let on = *id == current;
            let pic = image(handle.clone()).content_fit(ContentFit::Cover).width(132).height(82).border_radius(12.0);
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
    let mut grid = column![].spacing(10);
    let mut it = thumbs.into_iter().peekable();
    while it.peek().is_some() {
        grid = grid.push(row(it.by_ref().take(4)).spacing(10));
    }
    let more = button(text("All wallpapers…").size(13)).padding([8, 14]).style(pill(p, false, p.s2, 16.0)).on_press(Msg::Picker);

    let font = pick_list(s.fonts.clone(), Some(s.cfg.font.clone()), |f| Msg::Set("font", Val::Str(f))).text_size(14).width(220);

    column![
        title(p, "Appearance"),
        group(p, "Colours", vec![
            line(p, "Accent colour", None, accents.spacing(2).into()),
            line(p, "Background colour", None, backgrounds.spacing(2).into()),
        ]),
        group(p, "Wallpaper", vec![grid.into(), row![Space::new().width(Length::Fill), more].padding([8, 0]).into()]),
        group(p, "Text and motion", vec![
            line(p, "Font", Some("Used after the next login".into()), font.into()),
            line(p, "Animations", Some("Windows and wallpapers fade in".into()), switch(p, s.cfg.animations, |b| Msg::Set("animations", Val::Bool(b)))),
        ]),
        group(p, "Desktop", vec![
            line(p, "Widgets", Some("System usage, music, weather and lyrics on the desktop".into()), switch(p, s.cfg.widgets, Msg::Widgets)),
            line(p, "Weather town", Some("Leave empty to find it from your internet connection".into()), place_input(s)),
        ]),
    ]
    .spacing(22)
    .into()
}

fn panel(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    column![
        title(p, "Panel"),
        group(p, "Layout", vec![
            line(p, "Position", None, segmented(p, &[("top", "Top"), ("bottom", "Bottom"), ("left", "Left"), ("right", "Right")], &s.cfg.bar_position, |v| Msg::Set("bar_position", Val::Str(v.into())))),
            line(p, "Size", None, segmented(p, &[("s", "Small"), ("m", "Medium"), ("l", "Large")], &s.cfg.bar_size, |v| Msg::Set("bar_size", Val::Str(v.into())))),
        ]),
        group(p, "Look", vec![line(
            p,
            "Transparency",
            Some(format!("{}% opaque · the bar changes as you drag", s.opacity)),
            bar_slider(p, 0..=100u8, s.opacity, Msg::Opacity).into(),
        )]),
        icon_layout(s),
        group(p, "Status", vec![
            line(p, "24-hour clock", None, switch(p, s.cfg.clock_24h, |b| Msg::Set("clock_24h", Val::Bool(b)))),
            line(p, "Battery percentage", None, switch(p, s.cfg.battery_percentage, |b| Msg::Set("battery_percentage", Val::Bool(b)))),
        ]),
        row![
            Space::new().width(Length::Fill),
            button(text("Reset panel").size(13)).padding([8, 14]).style(pill(p, false, p.s2, 16.0)).on_press(Msg::ResetPanel)
        ],
    ]
    .spacing(22)
    .into()
}

/// The bar items on each side, with buttons to reorder them.
fn icon_layout(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let vertical = s.cfg.bar_vertical();
    let (start, end) = s.cfg.bar_layout();
    let (start_name, end_name) = if vertical { ("Top", "Bottom") } else { ("Left", "Right") };
    let small = |glyph: &'static str, msg: Msg| -> Element<'static, Msg> {
        button(container(icon(glyph, p.text, 14.0)).center(30)).padding(0).width(30).height(30).style(pill(p, false, p.s2, 15.0)).on_press(msg).into()
    };
    let (up, down) = if vertical { ("M6 15l6-6 6 6", "M6 9l6 6 6-6") } else { ("M15 6l-6 6 6 6", "M9 6l6 6-6 6") };
    let mut rows: Vec<Element<Msg>> = Vec::new();
    for (side, items, other) in [(start_name, &start, end_name), (end_name, &end, start_name)] {
        rows.push(text(side).size(12).color(p.muted).into());
        if items.is_empty() {
            rows.push(text("Nothing here").size(13).color(p.muted).into());
        }
        for &id in items.iter() {
            let swap = button(text(format!("To {}", other.to_lowercase())).size(12).width(Length::Fill).align_x(Alignment::Center)).width(84).padding([6, 10]).style(pill(p, false, p.s2, 15.0)).on_press(Msg::SwapSide(id));
            rows.push(line(
                p,
                bar_item_label(id),
                None,
                row![small(up, Msg::MoveItem(id, -1)), small(down, Msg::MoveItem(id, 1)), swap].spacing(6).align_y(Alignment::Center).into(),
            ));
        }
    }
    group(p, "Icon layout", rows)
}

fn display(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let mut rows = Vec::new();
    if let Some(b) = s.brightness {
        rows.push(line(p, "Brightness", Some(format!("{b}%")), bar_slider(p, 0..=100u8, b, Msg::Brightness).into()));
    }
    rows.push(line(p, "Night mode", Some("Warmer colours in the evening".into()), switch(p, s.night, Msg::Night)));
    column![
        title(p, "Display"),
        column![text("SCREENS").size(12).color(p.muted), s.screens.view(p).map(Msg::Screens)].spacing(8),
        group(p, "Comfort", rows),
    ]
    .spacing(22)
    .into()
}

fn sound(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let rows = match s.volume {
        Some((v, muted)) => vec![
            line(p, "Volume", Some(format!("{v}%")), bar_slider(p, 0..=100u8, v, Msg::Volume).into()),
            line(p, "Mute", None, switch(p, muted, |_| Msg::Mute)),
        ],
        None => vec![line(p, "No sound server", Some("Install PipeWire and WirePlumber".into()), Space::new().into())],
    };
    let mut page = column![title(p, "Sound"), group(p, "Volume", rows)].spacing(22);
    if !s.sinks.is_empty() {
        let devices = s
            .sinks
            .iter()
            .map(|(id, name, on)| {
                let choose: Element<Msg> = if *on {
                    container(text("In use").size(12).color(p.s1)).padding([6, 12]).style(super::card(p.accent, 14.0)).into()
                } else {
                    button(text("Use").size(12)).padding([6, 12]).style(pill(p, false, p.s2, 14.0)).on_press(Msg::Sink(*id)).into()
                };
                line(p, name, None, choose)
            })
            .collect();
        page = page.push(group(p, "Output device", devices));
    }
    page.into()
}

fn connections(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let mut wifi = vec![match s.wifi {
        Some(on) => line(p, "Wi-Fi", s.ssid.clone().or_else(|| Some(if on { "Not connected".into() } else { "Off".into() })), switch(p, on, Msg::Wifi)),
        None => line(p, "Wi-Fi", Some("NetworkManager is not running".into()), Space::new().into()),
    }];
    for net in s.networks.iter().filter(|n| Some(*n) != s.ssid.as_ref()).take(8) {
        let connect = button(text("Connect").size(13)).padding([6, 12]).style(pill(p, false, p.s2, 14.0)).on_press(Msg::Connect(net.clone()));
        wifi.push(line(p, net, None, connect.into()));
    }
    let bt = vec![match s.bt {
        Some(on) => line(p, "Bluetooth", None, switch(p, on, Msg::Bt)),
        None => line(p, "Bluetooth", Some("No Bluetooth adapter".into()), Space::new().into()),
    }];
    column![title(p, "Connections"), group(p, "Wireless", wifi), group(p, "Devices", bt)].spacing(22).into()
}

fn keyboard(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let layouts: Vec<String> = LAYOUTS.iter().map(|l| l.to_string()).collect();
    let current = if s.cfg.keyboard_layout.is_empty() { None } else { Some(s.cfg.keyboard_layout.clone()) };
    let layout = pick_list(layouts, current, |l| Msg::Set("keyboard_layout", Val::Str(l))).placeholder("System default").text_size(14).width(180);
    let speed = slider(-1.0..=1.0, s.speed, Msg::Speed).step(0.05).on_release(Msg::SpeedDone).width(240);
    let speed = speed.style(move |_, _| slider::Style {
        rail: slider::Rail { backgrounds: (Background::Color(p.accent), Background::Color(p.s3)), width: 8.0, border: Border { radius: 4.0.into(), ..Border::default() } },
        handle: slider::Handle { shape: slider::HandleShape::Circle { radius: 10.0 }, background: Background::Color(p.text), border_width: 0.0, border_color: Color::TRANSPARENT },
    });
    let keys: Vec<Element<Msg>> = [
        ("Super", "Search"),
        ("Super + Q · Alt + F4", "Close window"),
        ("Super + 1…4", "Go to workspace"),
        ("Super + Shift + 1…4", "Move window to workspace"),
        ("Alt + Tab", "Switch apps"),
        ("Super + A · Super + Tab", "Overview"),
        ("Ctrl + Shift + S", "Screenshot an area"),
        ("Print · Alt + Print", "Screenshot the screen · the window"),
        ("Super + Left · Right", "Fill left · right half"),
        ("Super + Up · Down", "Maximize · restore or minimize"),
        ("Super + D", "Show desktop"),
        ("Super + Ctrl + Left · Right", "Previous · next workspace"),
        ("Super + C", "Center window"),
        ("Super + E", "Files"),
        ("Super + W", "Wallpapers"),
        ("Ctrl + Alt + T", "Terminal"),
        ("Super + F", "Maximize"),
        ("Super + M", "Minimize"),
        ("Super + H", "Settings"),
        ("Super + Return", "Terminal"),
        ("Super + L", "Lock"),
    ]
    .iter()
    .map(|&(k, what)| line(p, what, None, container(text(k).size(13)).padding([5, 10]).style(super::card(p.s2, 10.0)).into()))
    .collect();
    column![
        title(p, "Keyboard & mouse"),
        group(p, "Keyboard", vec![
            line(p, "Layout", None, layout.into()),
            line(p, "Super key", Some("What tapping Super alone does".into()), segmented(p, &[("search", "Search"), ("none", "Nothing")], &s.cfg.super_action, |v| Msg::Set("super_action", Val::Str(v.into())))),
        ]),
        group(p, "Mouse and touchpad", vec![
            line(p, "Pointer speed", None, speed.into()),
            line(p, "Natural scrolling", Some("Content follows your fingers on the touchpad".into()), switch(p, s.cfg.natural_scroll, |b| Msg::Set("natural_scroll", Val::Bool(b)))),
            line(p, "Tap to click", None, switch(p, s.cfg.tap_to_click, |b| Msg::Set("tap_to_click", Val::Bool(b)))),
        ]),
        group(p, "Shortcuts", keys),
    ]
    .spacing(22)
    .into()
}

fn power(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let mut rows = vec![match &s.profile {
        Some(cur) => line(
            p,
            "Power mode",
            None,
            segmented(p, &[("power-saver", "Saver"), ("balanced", "Balanced"), ("performance", "Performance")], cur, Msg::Profile),
        ),
        None => line(p, "Power mode", Some("Install power-profiles-daemon".into()), Space::new().into()),
    }];
    if let Some(b) = s.battery {
        rows.insert(0, line(p, "Battery", Some(format!("{b}%")), Space::new().into()));
    }
    let sleep = match s.cfg.sleep_after {
        0 => "0",
        1..=15 => "15",
        16..=30 => "30",
        _ => "60",
    };
    rows.push(line(
        p,
        "Sleep after",
        Some("Without keyboard or mouse use; never during fullscreen video".into()),
        segmented(p, &[("0", "Never"), ("15", "15 min"), ("30", "30 min"), ("60", "1 hour")], sleep, |v| Msg::Set("sleep_after", Val::Int(v.parse().unwrap_or(0)))),
    ));
    column![title(p, "Power"), group(p, "Energy", rows)].spacing(22).into()
}

fn users(_s: &Settings) -> Element<'_, Msg> {
    let p = _s.p;
    let login = std::env::var("USER").ok().filter(|u| !u.is_empty()).or_else(|| read("id", &["-un"])).unwrap_or_default();
    // Full name from the account database (the GECOS field).
    let full = read("getent", &["passwd", &login])
        .and_then(|l| l.split(':').nth(4).map(|g| g.split(',').next().unwrap_or("").to_string()))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| login.clone());
    let groups = read("id", &["-Gn"]).unwrap_or_default();
    let admin = login == "root" || groups.split_whitespace().any(|g| g == "wheel" || g == "sudo" || g == "admin");
    let initial = full.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let avatar = super::badge(72.0, p.accent, 9, 0.12, text(initial).size(30).color(p.s1).into());
    let password = button(text("Change…").size(13)).padding([8, 14]).style(pill(p, false, p.s2, 16.0)).on_press(Msg::Password);
    column![
        title(p, "Users"),
        row![avatar, column![text(full).size(22).color(p.text), text(if admin { "Administrator" } else { "Standard user" }).size(13).color(p.muted)].spacing(4)]
            .spacing(18)
            .align_y(Alignment::Center),
        group(p, "Your account", vec![
            line(p, "User name", None, text(login).size(14).color(p.muted).into()),
            line(p, "Password", Some("Opens a terminal to change it".into()), password.into()),
        ]),
    ]
    .spacing(22)
    .into()
}

fn time(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let zone = read("timedatectl", &["show", "-p", "Timezone", "--value"]).unwrap_or_else(|| "Unknown".into());
    column![
        title(p, "Date & time"),
        group(p, "Clock", vec![
            line(p, "24-hour clock", None, switch(p, s.cfg.clock_24h, |b| Msg::Set("clock_24h", Val::Bool(b)))),
            line(p, "Time zone", Some(zone), Space::new().into()),
        ]),
    ]
    .spacing(22)
    .into()
}

fn about_page(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let logo = super::logo(88.0);
    let rows = s.about.iter().map(|(k, v)| line(p, k, None, text(v.clone()).size(14).color(p.muted).into())).collect();
    column![
        title(p, "About"),
        row![logo, column![text("advina").size(24).color(p.text), text("A desktop made from scratch").size(13).color(p.muted)].spacing(4)]
            .spacing(18)
            .align_y(Alignment::Center),
        group(p, "This computer", rows),
        row![Space::new().width(Length::Fill), button(text("Show the welcome again").size(13)).padding([8, 14]).style(pill(p, false, p.s2, 16.0)).on_press(Msg::Welcome)],
    ]
    .spacing(22)
    .into()
}

fn view(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let nav = column(SECTIONS.iter().map(|&(sec, label, path)| {
        let on = s.section == sec;
        let fg = if on { p.s1 } else { p.text };
        button(row![icon(path, fg, 18.0), text(label).size(14).color(fg)].spacing(12).align_y(Alignment::Center))
            .width(Length::Fill)
            .padding([10, 14])
            .style(pill(p, on, Color::TRANSPARENT, 20.0))
            .on_press(Msg::Section(sec))
            .into()
    }))
    .spacing(2);
    let nav = container(scrollable(nav)).width(220).height(Length::Fill).padding([16, 12]);

    let page = match s.section {
        Section::Appearance => appearance(s),
        Section::Panel => panel(s),
        Section::Display => display(s),
        Section::Sound => sound(s),
        Section::Connections => connections(s),
        Section::Keyboard => keyboard(s),
        Section::Power => power(s),
        Section::Time => time(s),
        Section::Users => users(s),
        Section::About => about_page(s),
    };
    let page = container(scrollable(container(page).padding([24, 32]).max_width(720)).height(Length::Fill)).width(Length::Fill);

    container(row![nav, page]).width(Length::Fill).height(Length::Fill).style(super::card(p.s0, 0.0)).into()
}

fn subscription(s: &Settings) -> Subscription<Msg> {
    let mut subs = vec![iced::time::every(Duration::from_secs(3)).map(|_| Msg::Tick)];
    if s.screens.confirming() {
        subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Msg::Screens(super::screens::DMsg::Tick)));
    }
    Subscription::batch(subs)
}

pub fn run() -> iced::Result {
    let cfg = Config::load();
    let font = Font::with_name(Box::leak(cfg.font.clone().into_boxed_str()));
    let window = iced::window::Settings {
        size: iced::Size::new(960.0, 660.0),
        resizable: false,
        platform_specific: iced::window::settings::PlatformSpecific { application_id: "advina-settings".into(), ..Default::default() },
        ..Default::default()
    };
    iced::application(Settings::new, update, view)
        .title("Settings")
        .theme(|_: &Settings| Theme::Dark)
        .subscription(subscription)
        .default_font(font)
        .window(window)
        .antialiasing(true)
        .run()
}
