//! The Settings app: a normal window (Super+H), with a sidebar of sections
//! as in the mockup. Every change is written to ~/.config/advina/config.toml
//! and applied at once by the compositor and the bar; sound, Wi-Fi,
//! Bluetooth, brightness and power modes go through the usual system tools.

use super::{icon, pill};
use crate::sys;
use super::widgets::KINDS;
use crate::theme::{accent_hex, bar_item_label, custom_hex, hex, hex_hsl, hsl_hex, surfaces, Config, Palette, BAR_END, BAR_START};
use iced::widget::{button, column, container, image, mouse_area, pick_list, row, scrollable, slider, text, text_input, toggler, Space};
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
    Desktop,
    Notifications,
    Privacy,
    Dock,
    Misc,
}

const SECTIONS: [(Section, &str, &str); 15] = [
    (Section::Appearance, "Appearance", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18zM12 3v18"),
    (Section::Display, "Display", "M6 4h12a3 3 0 0 1 3 3v7a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3zM8 21h8M12 17v4"),
    (Section::Sound, "Sound", "M11 5L6 9H3v6h3l5 4zM15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13"),
    (Section::Connections, "Connections", "M2 9a15 15 0 0 1 20 0M5 12.5a10 10 0 0 1 14 0M8.5 16a5 5 0 0 1 7 0M12 19.5h.01"),
    (Section::Panel, "Panel", "M5 4h14a2 2 0 0 1 2 2v3H3V6a2 2 0 0 1 2-2zM3 13h18M3 17h12"),
    (Section::Desktop, "Desktop", "M4 5h16v11H4zM9 20h6M12 16v4"),
    (Section::Dock, "Dock", "M3 17h18v3H3zM6 10h3v4H6zM10.5 8h3v6h-3zM15 11h3v3h-3z"),
    (Section::Notifications, "Notifications", "M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 20.5a2 2 0 0 0 4 0"),
    (Section::Keyboard, "Keyboard & mouse", "M4 7h16a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1zM7 11h.01M11 11h.01M15 11h.01M8 14h8"),
    (Section::Time, "Date & language", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18zM12 7v5l3 2"),
    (Section::Privacy, "Privacy & security", "M12 3l8 3v6c0 4.5-3.4 8.3-8 9-4.6-.7-8-4.5-8-9V6z"),
    (Section::Users, "Users", "M12 4a4 4 0 1 0 0 8a4 4 0 1 0 0-8zM4 21a8 8 0 0 1 16 0"),
    (Section::Misc, "Misc", "M5 5h5v5H5zM14 5h5v5h-5zM5 14h5v5H5zM14 14h5v5h-5z"),
    (Section::Power, "Power", "M12 3v8M6.3 6.8a8 8 0 1 0 11.4 0"),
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
    /// Installed apps (for the dock and default apps).
    apps: Vec<crate::apps::App>,
    /// Settings > Misc: what is read from outside advina's config.
    misc: Misc,
    // Live system state.
    volume: Option<(u8, bool)>,
    brightness: Option<u8>,
    night: bool,
    wifi: Option<bool>,
    ssid: Option<String>,
    networks: Vec<crate::net::Network>,
    devices: Vec<crate::net::Device>,
    /// The BlueZ service is running (many systems leave it off).
    bt_service: bool,
    wifi_scanning: bool,
    bt_scanning: bool,
    /// What went wrong starting Bluetooth.
    bt_note: Option<String>,
    /// Switches just flipped: the system takes a moment to follow.
    held: std::collections::HashMap<&'static str, std::time::Instant>,
    bt: Option<bool>,
    profile: Option<String>,
    battery: Option<u8>,
    sinks: Vec<(u32, String, bool)>,
    /// Slider values while dragging (written when released).
    opacity: u8,
    wopacity: u8,
    speed: f64,
    about: Vec<(&'static str, String)>,
    screens: super::screens::Screens,
    /// The weather town while it is being typed.
    place: String,
    /// Whole-computer settings, read when their page is open.
    facts: Facts,
    /// Your full name while it is being edited.
    full_name: Option<String>,
    new_login: String,
    new_full: String,
    /// The colour being made with the + swatch.
    colour: Option<ColourEdit>,
    /// The desktop in small, to place the widgets: screen size, pointer,
    /// and the widget being dragged (index, grab point inside it, where it is now).
    screen: (i32, i32),
    wpointer: iced::Point,
    wdrag: Option<(usize, iced::Vector, (f32, f32))>,
    ticks: u32,
}

/// A colour of your own being made: for "accent" or "background".
#[derive(Debug, Clone)]
struct ColourEdit {
    key: &'static str,
    h: f32,
    s: f32,
    l: f32,
    hex: String,
}

impl ColourEdit {
    fn new(key: &'static str) -> Self {
        let (h, s, l) = if key == "accent" { (330.0, 70.0, 82.0) } else { (20.0, 25.0, 22.0) };
        ColourEdit { key, h, s, l, hex: hsl_hex(h, s, l) }
    }

    fn sync(&mut self) {
        self.hex = hsl_hex(self.h, self.s, self.l);
    }
}

/// What the system pages show (read without a password).
#[derive(Default)]
struct Facts {
    autologin: Option<bool>,
    firewall: Option<bool>,
    ntp: Option<bool>,
    zone: String,
    zones: Vec<String>,
    locale: String,
    locales: Vec<String>,
    users: Vec<(String, String)>,
    notes: usize,
}

impl Facts {
    fn read(&mut self, sec: Section) {
        use crate::sysadmin as a;
        match sec {
            Section::Time => {
                self.ntp = a::ntp();
                self.zone = a::timezone();
                self.locale = a::locale();
                if self.zones.is_empty() {
                    self.zones = a::timezones();
                }
                if self.locales.is_empty() {
                    self.locales = a::locales();
                }
            }
            Section::Privacy => self.firewall = a::firewall(),
            Section::Users => {
                self.autologin = a::autologin();
                self.users = a::users();
            }
            Section::Notifications => self.notes = crate::notify::history().len(),
            _ => {}
        }
    }
}

#[derive(Debug, Clone)]
enum Msg {
    Section(Section),
    Set(&'static str, Val),
    DockOn(bool),
    /// Move a pinned app up (-1) or down (+1), or take it out.
    PinMove(usize, i32),
    Unpin(usize),
    MiscLoaded(Box<Misc>),
    /// The default app (by name) for kind n of `misc::KINDS`.
    DefaultApp(usize, String),
    StartupOn(String, bool),
    StartupRemove(String),
    /// Start this app (by name) with the session.
    StartupAdd(String),
    /// Icon theme, pointer theme or pointer size: also handed to GTK and Qt.
    Look(&'static str, Val),
    Opacity(u8),
    WOpacity(u8),
    Speed(f64),
    SpeedDone,
    Picker,
    Volume(u8),
    Mute,
    Brightness(u8),
    Night(bool),
    Wifi(bool),
    Connect(crate::net::Network),
    Disconnect(String),
    Forget(String),
    Rescan,
    Networks(Vec<crate::net::Network>),
    Refresh,
    Bt(bool),
    BtStart,
    BtStarted(Result<(), String>),
    BtScan,
    Devices(Vec<crate::net::Device>),
    BtConnect(crate::net::Device),
    BtDisconnect(String),
    BtForget(String),
    Loaded(Box<Loaded>),
    Sys(Box<SysState>),
    Ignore,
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
    /// Run advina-admin with these words (in a terminal, with sudo).
    Admin(Vec<String>),
    CameraMic(bool),
    LockNow,
    ClearNotes,
    EditName,
    NameInput(String),
    NameSave,
    NewLogin(String),
    NewFull(String),
    AddUser,
    /// Open (Some) or close the colour maker for "accent" / "background".
    NewColour(Option<&'static str>),
    Hue(u8),
    Sat(u8),
    Light(u8),
    HexInput(String),
    SaveColour,
    /// Forget a colour of your own (right-click on it).
    ForgetColour(&'static str, String),
    /// Choose a picture of your own for the desktop.
    AddWallpaper,
    /// Placing the widgets on the small desktop.
    WPointer(iced::Point),
    WGrab,
    WDrop,
    WShow(usize, bool),
    WReset,
    WallpaperAdded(Option<String>),
    Tick,
}

fn wallpaper_thumbs() -> Vec<(String, String, image::Handle)> {
    advina_wallpaper::list()
        .into_iter()
        .take(40)
        .filter_map(|w| {
            let pic = advina_wallpaper::render(&w, 192, 120)?;
            Some((w.id, w.name, image::Handle::from_rgba(pic.width, pic.height, pic.rgba)))
        })
        .collect()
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
    fn new() -> (Self, Task<Msg>) {
        let cfg = Config::load();
        // Pictures and fonts take a while: the window opens first.
        let thumbs = Vec::new();
        let fonts = vec![cfg.font.clone()];
        let mut s = Settings {
            section: Section::Appearance,
            p: Palette::from_config(&cfg),
            opacity: cfg.panel_opacity.min(100),
            wopacity: cfg.widget_opacity.min(100),
            speed: cfg.pointer_speed,
            cfg,
            thumbs,
            fonts,
            volume: None,
            brightness: None,
            night: false,
            wifi: None,
            ssid: None,
            networks: Vec::new(),
            apps: Vec::new(),
            misc: Misc::default(),
            devices: Vec::new(),
            bt_service: true,
            wifi_scanning: false,
            bt_scanning: false,
            bt_note: None,
            held: std::collections::HashMap::new(),
            bt: None,
            profile: None,
            battery: None,
            sinks: Vec::new(),
            about: about(),
            screens: super::screens::Screens::load(),
            place: String::new(),
            facts: Facts::default(),
            full_name: None,
            new_login: String::new(),
            new_full: String::new(),
            colour: None,
            screen: (1920, 1080),
            wpointer: iced::Point::ORIGIN,
            wdrag: None,
            ticks: 0,
        };
        s.place = s.cfg.weather_place.clone();
        let load = bg(|| Loaded { thumbs: wallpaper_thumbs(), fonts: installed_fonts(), apps: crate::apps::installed() }, |l| Msg::Loaded(Box::new(l)));
        (s, Task::batch([load, read_sys(), read_misc()]))
    }

    fn hold(&mut self, what: &'static str) {
        self.held.insert(what, std::time::Instant::now());
    }

    fn fresh(&self, what: &str) -> bool {
        self.held.get(what).is_none_or(|t| t.elapsed() > Duration::from_secs(6))
    }

    fn apply(&mut self, st: SysState) {
        self.volume = st.volume;
        self.brightness = st.brightness;
        self.night = st.night;
        if self.fresh("wifi") {
            self.wifi = st.wifi;
        }
        self.ssid = st.ssid;
        if self.fresh("bt") {
            self.bt = st.bt;
        }
        self.bt_service = st.bt_service;
        self.profile = st.profile;
        self.battery = st.battery;
        self.sinks = st.sinks;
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

/// Run blocking work on a thread; `done` turns its result into a message.
fn bg<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl Fn(T) -> Msg + Send + 'static) -> Task<Msg> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    Task::perform(async move { rx.await.ok() }, move |r| match r {
        Some(v) => done(v),
        None => Msg::Ignore,
    })
}

#[derive(Debug, Clone)]
pub struct Loaded {
    thumbs: Vec<(String, String, image::Handle)>,
    fonts: Vec<String>,
    apps: Vec<crate::apps::App>,
}

/// Settings > Misc: startup apps, default apps, terminals and themes found.
#[derive(Debug, Clone, Default)]
pub struct Misc {
    startup: Vec<crate::misc::Startup>,
    defaults: Vec<Option<String>>,
    terminals: Vec<String>,
    icon_themes: Vec<String>,
    cursor_themes: Vec<String>,
}

fn read_misc() -> Task<Msg> {
    bg(
        || Misc {
            startup: crate::misc::startup_apps(),
            defaults: crate::misc::defaults(),
            terminals: crate::misc::terminals(),
            icon_themes: crate::icons::installed_themes(),
            cursor_themes: crate::icons::installed_cursor_themes(),
        },
        |m| Msg::MiscLoaded(Box::new(m)),
    )
}

/// The system state the pages show, read off the UI thread, all tools at once.
#[derive(Debug, Clone)]
pub struct SysState {
    volume: Option<(u8, bool)>,
    brightness: Option<u8>,
    night: bool,
    wifi: Option<bool>,
    ssid: Option<String>,
    bt: Option<bool>,
    bt_service: bool,
    profile: Option<String>,
    battery: Option<u8>,
    sinks: Vec<(u32, String, bool)>,
}

fn read_sys() -> Task<Msg> {
    bg(
        || {
            std::thread::scope(|sc| {
                let volume = sc.spawn(sys::volume);
                let brightness = sc.spawn(sys::brightness);
                let wifi = sc.spawn(sys::wifi_on);
                let ssid = sc.spawn(sys::wifi_ssid);
                let bt_service = sc.spawn(crate::net::service_running);
                let bt = sc.spawn(sys::bluetooth_on);
                let profile = sc.spawn(sys::power_profile);
                let sinks = sc.spawn(sys::sinks);
                SysState {
                    night: sys::night_on(),
                    battery: sys::battery(),
                    volume: volume.join().ok().flatten(),
                    brightness: brightness.join().ok().flatten(),
                    wifi: wifi.join().ok().flatten(),
                    ssid: ssid.join().ok().flatten(),
                    bt_service: bt_service.join().unwrap_or(false),
                    bt: bt.join().ok().flatten(),
                    profile: profile.join().ok().flatten(),
                    sinks: sinks.join().unwrap_or_default(),
                }
            })
        },
        |st| Msg::Sys(Box::new(st)),
    )
}

fn read_networks(rescan: bool) -> Task<Msg> {
    bg(move || crate::net::networks(rescan), Msg::Networks)
}

fn read_devices() -> Task<Msg> {
    bg(crate::net::devices, Msg::Devices)
}

fn update(s: &mut Settings, m: Msg) -> Task<Msg> {
    match m {
        Msg::Section(sec) => {
            s.section = sec;
            if sec == Section::Desktop {
                s.screen = super::widgets::screen().unwrap_or((1920, 1080));
            }
            s.facts.read(sec);
            if sec == Section::Connections {
                return Task::batch([read_networks(false), read_devices()]);
            }
        }
        Msg::Set(key, v) => s.set(key, v),
        Msg::DockOn(on) => {
            s.set("dock", Val::Bool(on));
            // The dock leaves by itself when turned off.
            if on {
                sys::spawn(&sys::self_exe(), &["dock"]);
            }
        }
        Msg::MiscLoaded(m) => s.misc = *m,
        Msg::DefaultApp(k, name) => {
            if let Some(app) = s.apps.iter().find(|a| a.name == name) {
                if let Err(e) = crate::misc::set_default(k, &app.id) {
                    eprintln!("advina settings: default app: {e}");
                }
                if let Some(d) = s.misc.defaults.get_mut(k) {
                    *d = Some(app.id.clone());
                }
            }
        }
        Msg::StartupOn(file, on) => {
            if let Err(e) = crate::misc::set_startup_enabled(&file, on) {
                eprintln!("advina settings: startup app: {e}");
            }
            return read_misc();
        }
        Msg::StartupRemove(file) => {
            let _ = crate::misc::remove_startup(&file);
            return read_misc();
        }
        Msg::StartupAdd(name) => {
            if let Some(app) = s.apps.iter().find(|a| a.name == name) {
                if let Err(e) = crate::misc::add_startup(app) {
                    eprintln!("advina settings: startup app: {e}");
                }
            }
            return read_misc();
        }
        Msg::Look(key, v) => {
            s.set(key, v);
            let (icons, cursor, size) = (s.cfg.icon_theme.clone(), s.cfg.cursor_theme.clone(), s.cfg.cursor_size);
            std::thread::spawn(move || crate::misc::apply_look(&icons, &cursor, size));
        }
        Msg::PinMove(i, d) => {
            let mut v = s.cfg.dock_pinned.clone();
            let j = i as i32 + d;
            if i < v.len() && j >= 0 && (j as usize) < v.len() {
                v.swap(i, j as usize);
                s.set("dock_pinned", Val::List(v));
            }
        }
        Msg::Unpin(i) => {
            let mut v = s.cfg.dock_pinned.clone();
            if i < v.len() {
                v.remove(i);
                s.set("dock_pinned", Val::List(v));
            }
        }
        Msg::WPointer(pt) => {
            s.wpointer = pt;
            if let Some((i, grab, _)) = s.wdrag {
                let (k, _) = mini_scale(s.screen);
                let (x0, y0, rx, ry) = super::widgets::room(&s.cfg, KINDS[i], s.screen);
                let snap = |v: f32| if v < 0.02 { 0.0 } else if v > 0.98 { 1.0 } else { v };
                let fx = snap(((pt.x - grab.x - x0 as f32 * k) / (rx.max(1) as f32 * k)).clamp(0.0, 1.0));
                let fy = snap(((pt.y - grab.y - y0 as f32 * k) / (ry.max(1) as f32 * k)).clamp(0.0, 1.0));
                s.wdrag = Some((i, grab, (fx, fy)));
            }
        }
        Msg::WGrab => {
            let (k, _) = mini_scale(s.screen);
            let pt = s.wpointer;
            // The top-most widget under the pointer (drawn last).
            for (i, kind) in KINDS.iter().enumerate().rev() {
                if !kind.shown(&s.cfg) {
                    continue;
                }
                let (x, y) = super::widgets::corner(&s.cfg, *kind, s.screen);
                let (w, h) = kind.size();
                let r = iced::Rectangle { x: x as f32 * k, y: y as f32 * k, width: w as f32 * k, height: h as f32 * k };
                if r.contains(pt) {
                    let now = kind.spot(&s.cfg).unwrap_or_else(|| fraction(&s.cfg, s.screen, *kind, (x, y)));
                    s.wdrag = Some((i, pt - iced::Point::new(r.x, r.y), now));
                    break;
                }
            }
        }
        Msg::WDrop => {
            if let Some((i, _, (fx, fy))) = s.wdrag.take() {
                s.set(KINDS[i].key(), Val::Str(format!("{fx:.3},{fy:.3}")));
            }
        }
        Msg::WShow(i, on) => {
            s.set(KINDS[i].key(), Val::Str(if on { String::new() } else { "off".into() }));
            // All may have been off, and the widgets closed: start them.
            if on {
                return update(s, Msg::Widgets(true));
            }
        }
        Msg::WReset => {
            for kind in KINDS {
                if kind.shown(&s.cfg) {
                    Config::set(kind.key(), "");
                }
            }
            s.cfg = Config::load();
        }
        Msg::AddWallpaper => {
            return Task::perform(
                async {
                    let (tx, rx) = iced::futures::channel::oneshot::channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(sys::add_wallpaper());
                    });
                    rx.await.ok().flatten()
                },
                Msg::WallpaperAdded,
            )
        }
        Msg::WallpaperAdded(id) => {
            if id.is_some() {
                s.thumbs = wallpaper_thumbs();
                s.cfg = Config::load();
                s.p = Palette::from_config(&s.cfg);
            }
        }
        Msg::NewColour(k) => s.colour = k.map(ColourEdit::new),
        Msg::Hue(v) => {
            if let Some(c) = &mut s.colour {
                c.h = v as f32 * 2.0;
                c.sync();
            }
        }
        Msg::Sat(v) => {
            if let Some(c) = &mut s.colour {
                c.s = v as f32;
                c.sync();
            }
        }
        Msg::Light(v) => {
            if let Some(c) = &mut s.colour {
                c.l = v as f32;
                c.sync();
            }
        }
        Msg::HexInput(t) => {
            if let Some(c) = &mut s.colour {
                if let Some((h, sat, l)) = hex_hsl(&t) {
                    (c.h, c.s, c.l) = (h, sat, l);
                }
                c.hex = t;
            }
        }
        Msg::SaveColour => {
            if let Some(c) = s.colour.take() {
                if let Some(hexv) = custom_hex(c.hex.trim()) {
                    let list_key = if c.key == "accent" { "custom_accents" } else { "custom_backgrounds" };
                    let mut list = if c.key == "accent" { s.cfg.custom_accents.clone() } else { s.cfg.custom_backgrounds.clone() };
                    list.retain(|x| !x.eq_ignore_ascii_case(&hexv));
                    list.push(hexv.clone());
                    // Keep the last eight.
                    let extra = list.len().saturating_sub(8);
                    list.drain(..extra);
                    Config::set(list_key, Val::List(list));
                    s.set(c.key, Val::Str(hexv));
                }
            }
        }
        Msg::ForgetColour(key, hexv) => {
            let list_key = if key == "accent" { "custom_accents" } else { "custom_backgrounds" };
            let mut list = if key == "accent" { s.cfg.custom_accents.clone() } else { s.cfg.custom_backgrounds.clone() };
            list.retain(|x| x != &hexv);
            Config::set(list_key, Val::List(list));
            if (if key == "accent" { &s.cfg.accent } else { &s.cfg.background }) == &hexv {
                s.set(key, Val::Str((if key == "accent" { "peach" } else { "brown" }).into()));
            } else {
                s.set(key, Val::Str(if key == "accent" { s.cfg.accent.clone() } else { s.cfg.background.clone() }));
            }
        }
        Msg::WOpacity(v) => {
            // The widgets follow while dragging.
            s.wopacity = v;
            s.set("widget_opacity", Val::Int(v as i64));
        }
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
        Msg::Password => sys::spawn_shell("${ADVINA_TERMINAL:-advina terminal} -e passwd"),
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
            s.hold("wifi");
            if !on {
                s.networks.clear();
            } else {
                s.wifi_scanning = true;
                return bg(
                    || {
                        std::thread::sleep(Duration::from_secs(3));
                        crate::net::networks(true)
                    },
                    Msg::Networks,
                );
            }
        }
        Msg::Rescan => {
            s.wifi_scanning = true;
            return read_networks(true);
        }
        Msg::Networks(n) => {
            s.wifi_scanning = false;
            s.networks = n;
        }
        Msg::Connect(n) => {
            // A small window asks for the password and shows how it goes.
            let mut args = vec!["connect-wifi", n.ssid.as_str(), if n.secure { "secure" } else { "open" }];
            if n.known {
                args.push("known");
            }
            sys::spawn(&sys::self_exe(), &args);
        }
        Msg::Disconnect(ssid) => return bg(move || crate::net::disconnect(&ssid), |_| Msg::Refresh),
        Msg::Forget(ssid) => return bg(move || crate::net::forget(&ssid), |_| Msg::Refresh),
        Msg::Refresh => return Task::batch([read_sys(), read_networks(false), read_devices()]),
        Msg::Bt(on) => {
            sys::set_bluetooth(on);
            s.bt = Some(on);
            s.hold("bt");
        }
        Msg::BtStart => {
            s.bt_note = Some("Starting Bluetooth…".into());
            return bg(crate::net::start_service, Msg::BtStarted);
        }
        Msg::BtStarted(r) => {
            s.bt_note = r.err();
            return Task::batch([read_sys(), read_devices()]);
        }
        Msg::BtScan => {
            s.bt_scanning = true;
            return bg(|| crate::net::scan(10), Msg::Devices);
        }
        Msg::Devices(d) => {
            s.bt_scanning = false;
            s.devices = d;
        }
        Msg::BtConnect(d) => {
            let mut args = vec!["connect-bt", d.mac.as_str(), d.name.as_str()];
            if d.paired {
                args.push("paired");
            }
            sys::spawn(&sys::self_exe(), &args);
        }
        Msg::BtDisconnect(mac) => return bg(move || crate::net::disconnect_device(&mac), |_| Msg::Refresh),
        Msg::BtForget(mac) => return bg(move || crate::net::forget_device(&mac), |_| Msg::Refresh),
        Msg::Loaded(l) => {
            s.thumbs = l.thumbs;
            s.apps = l.apps;
            if !l.fonts.is_empty() {
                s.fonts = l.fonts;
            }
        }
        Msg::Sys(st) => s.apply(*st),
        Msg::Ignore => {}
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
        Msg::Admin(words) => {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            crate::sysadmin::admin(&words);
        }
        Msg::CameraMic(on) => {
            s.set("camera_mic", Val::Bool(on));
            crate::sysadmin::set_camera_mic(on);
        }
        Msg::LockNow => sys::spawn(&sys::self_exe(), &["lock"]),
        Msg::ClearNotes => {
            crate::notify::clear_history();
            s.facts.notes = 0;
        }
        Msg::EditName => s.full_name = Some(sys::account().1),
        Msg::NameInput(v) => s.full_name = Some(v),
        Msg::NameSave => {
            if let Some(name) = s.full_name.take() {
                let login = sys::account().0;
                crate::sysadmin::admin(&["fullname", &login, name.trim()]);
            }
        }
        Msg::NewLogin(v) => s.new_login = v.trim().to_lowercase(),
        Msg::NewFull(v) => s.new_full = v,
        Msg::AddUser => {
            if crate::sysadmin::valid_login(&s.new_login) {
                crate::sysadmin::admin(&["adduser", &s.new_login, s.new_full.trim()]);
                s.new_login.clear();
                s.new_full.clear();
            }
        }
        Msg::Place(v) => s.place = v,
        Msg::PlaceDone => s.set("weather_place", Val::Str(s.place.trim().to_string())),
        Msg::Tick => {
            // Pages showing system settings follow changes made in the terminal.
            s.ticks += 1;
            if s.ticks % 2 == 0 {
                s.facts.read(s.section);
            }
            s.screens.update(super::screens::DMsg::Tick);
            // Changes made elsewhere (the picker, the file) show up here too.
            let cfg = Config::load();
            s.p = Palette::from_config(&cfg);
            s.cfg = cfg;
            let mut tasks = vec![read_sys()];
            // Connections follow what the connect windows did.
            if s.section == Section::Connections && s.ticks % 2 == 0 {
                if !s.wifi_scanning && s.wifi == Some(true) {
                    tasks.push(read_networks(false));
                }
                if !s.bt_scanning && s.bt == Some(true) {
                    tasks.push(read_devices());
                }
            }
            return Task::batch(tasks);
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

/// Swatches, `per` on a line.
fn wrap_row<'a>(items: Vec<Element<'a, Msg>>, per: usize) -> Element<'a, Msg> {
    let mut col = column![].spacing(6).align_x(Alignment::End);
    let mut it = items.into_iter().peekable();
    while it.peek().is_some() {
        col = col.push(row(it.by_ref().take(per)).spacing(2));
    }
    col.into()
}

/// A colour of your own: click to use it, right-click to forget it.
fn own_swatch<'a>(p: Palette, fill: Color, on: bool, key: &'static str, value: &str) -> Element<'a, Msg> {
    mouse_area(swatch(p, fill, on, "Mine", Msg::Set(key, Val::Str(value.to_string())))).on_right_press(Msg::ForgetColour(key, value.to_string())).into()
}

/// The + at the end of a colour row.
fn plus_swatch<'a>(p: Palette, open: bool, key: &'static str) -> Element<'a, Msg> {
    let dot = container(icon("M12 6v12M6 12h12", if open { p.s1 } else { p.text }, 16.0)).center(30).style(super::card(if open { p.accent } else { p.s3 }, 15.0));
    let ring = container(dot).padding(3);
    let msg = if open { Msg::NewColour(None) } else { Msg::NewColour(Some(key)) };
    column![button(ring).padding(0).style(|_, _| button::Style::default()).on_press(msg), text("Add").size(11).color(p.muted)]
        .spacing(4)
        .align_x(Alignment::Center)
        .width(56)
        .into()
}

/// Make a colour: hue, saturation, lightness or a #RRGGBB code.
fn colour_maker<'a>(p: Palette, c: &ColourEdit) -> Element<'a, Msg> {
    let ok = custom_hex(c.hex.trim()).is_some();
    let shown = if ok { hex(&c.hex) } else { hex(&hsl_hex(c.h, c.s, c.l)) };
    // A background is shown as the panels will be (kept dark).
    let fill = if c.key == "background" && ok { hex(&surfaces(c.hex.trim())[2]) } else { shown };
    let preview = container(Space::new().width(64).height(64)).style(super::card(fill, 32.0));
    let label = |t: &'static str| text(t).size(12).color(p.muted).width(84);
    let sliders = column![
        row![label("Hue"), bar_slider(p, 0..=180u8, (c.h / 2.0).round() as u8, Msg::Hue)].align_y(Alignment::Center),
        row![label("Saturation"), bar_slider(p, 0..=100u8, c.s.round() as u8, Msg::Sat)].align_y(Alignment::Center),
        row![label("Lightness"), bar_slider(p, 0..=100u8, c.l.round() as u8, Msg::Light)].align_y(Alignment::Center),
    ]
    .spacing(4);
    let code = text_input("#RRGGBB", &c.hex).on_input(Msg::HexInput).on_submit(Msg::SaveColour).size(14).width(110).padding([6, 10]);
    let mut save = button(text("Add colour").size(13)).padding([8, 14]).style(pill(p, true, p.s2, 16.0));
    if ok {
        save = save.on_press(Msg::SaveColour);
    }
    let cancel = button(text("Cancel").size(13)).padding([8, 14]).style(pill(p, false, p.s2, 16.0)).on_press(Msg::NewColour(None));
    let note = if c.key == "background" { "Panels stay dark so text is easy to read." } else { "Right-click a colour of yours to remove it." };
    container(
        column![
            row![preview, sliders].spacing(20).align_y(Alignment::Center),
            row![code, text(note).size(11).color(p.muted).width(Length::Fill), cancel, save].spacing(10).align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .padding(14)
    .style(super::card(p.s2, 18.0))
    .into()
}

// ---------------------------------------------------------------- pages

fn appearance(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let mut accents: Vec<Element<Msg>> = ACCENTS.iter().map(|&(id, label)| swatch(p, hex(&accent_hex(id)), s.cfg.accent == id, label, Msg::Set("accent", Val::Str(id.into())))).collect();
    for c in &s.cfg.custom_accents {
        accents.push(own_swatch(p, hex(&accent_hex(c)), s.cfg.accent.eq_ignore_ascii_case(c), "accent", c));
    }
    accents.push(plus_swatch(p, s.colour.as_ref().is_some_and(|c| c.key == "accent"), "accent"));
    let mut backgrounds: Vec<Element<Msg>> = SURFACES.iter().map(|&(id, label)| swatch(p, hex(&surfaces(id)[2]), s.cfg.background == id, label, Msg::Set("background", Val::Str(id.into())))).collect();
    for c in &s.cfg.custom_backgrounds {
        backgrounds.push(own_swatch(p, hex(&surfaces(c)[2]), s.cfg.background.eq_ignore_ascii_case(c), "background", c));
    }
    backgrounds.push(plus_swatch(p, s.colour.as_ref().is_some_and(|c| c.key == "background"), "background"));
    let accents = wrap_row(accents, 8);
    let backgrounds = wrap_row(backgrounds, 8);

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
    let mut thumbs = thumbs;
    let plus = container(column![icon("M12 5v14M5 12h14", p.text, 22.0), text("Your own").size(12).color(p.muted)].spacing(6).align_x(Alignment::Center))
        .center_x(132)
        .center_y(82)
        .style(super::card(p.s2, 12.0));
    thumbs.push(
        column![
            button(plus).padding(3).style(|_, _| button::Style::default()).on_press(Msg::AddWallpaper),
            text("Add").size(11).color(p.muted),
        ]
        .spacing(4)
        .align_x(Alignment::Center)
        .into(),
    );
    let mut grid = column![].spacing(10);
    let mut it = thumbs.into_iter().peekable();
    while it.peek().is_some() {
        grid = grid.push(row(it.by_ref().take(4)).spacing(10));
    }
    let more = button(text("All wallpapers…").size(13)).padding([8, 14]).style(pill(p, false, p.s2, 16.0)).on_press(Msg::Picker);

    let font = pick_list(s.fonts.clone(), Some(s.cfg.font.clone()), |f| Msg::Set("font", Val::Str(f))).text_size(14).width(220);

    column![
        title(p, "Appearance"),
        group(p, "Colours", {
            let mut lines = vec![line(p, "Accent colour", None, accents)];
            if let Some(c) = s.colour.as_ref().filter(|c| c.key == "accent") {
                lines.push(colour_maker(p, c));
            }
            lines.push(line(p, "Background colour", None, backgrounds));
            if let Some(c) = s.colour.as_ref().filter(|c| c.key == "background") {
                lines.push(colour_maker(p, c));
            }
            lines
        }),
        group(p, "Wallpaper", vec![grid.into(), row![Space::new().width(Length::Fill), more].padding([8, 0]).into()]),
        group(p, "Text", vec![line(p, "Font", Some("Used after the next login".into()), font.into())]),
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
    let btn = |label: &'static str, strong: bool, msg: Msg| -> Element<'_, Msg> { small_button(p, label, strong, Some(msg)) };
    let pair = |a: Element<'static, Msg>, b: Element<'static, Msg>| -> Element<'static, Msg> { row![a, b].spacing(6).align_y(Alignment::Center).into() };
    // ▂▄▆█ in the accent, the rest dim.
    let bars = |signal: u8| -> Element<'static, Msg> {
        let n = match signal {
            0..=24 => 1,
            25..=49 => 2,
            50..=74 => 3,
            _ => 4,
        };
        row((0..4).map(|i| {
            container(Space::new())
                .width(4)
                .height(4.0 + 3.0 * i as f32)
                .style(super::card(if i < n { p.accent } else { p.s3 }, 2.0))
                .into()
        }))
        .spacing(2)
        .align_y(Alignment::End)
        .into()
    };

    // ---- Wi-Fi
    let mut wifi = vec![match s.wifi {
        Some(on) => line(p, "Wi-Fi", s.ssid.clone().map(|n| format!("Connected to {n}")).or_else(|| Some(if on { "Not connected".into() } else { "Off".into() })), switch(p, on, Msg::Wifi)),
        None => line(p, "Wi-Fi", Some("NetworkManager is not running".into()), Space::new().into()),
    }];
    if s.wifi == Some(true) {
        for n in s.networks.iter().take(12) {
            let mut hint = vec![];
            if n.active {
                hint.push("Connected".to_string());
            } else if n.known {
                hint.push("Saved".to_string());
            }
            hint.push(if n.secure { "Secured".into() } else { "Open".into() });
            let label = row![bars(n.signal), text(n.ssid.as_str()).size(15).color(p.text)].spacing(10).align_y(Alignment::Center);
            let control: Element<Msg> = if n.active {
                pair(btn("Disconnect", false, Msg::Disconnect(n.ssid.clone())), btn("Forget", false, Msg::Forget(n.ssid.clone())))
            } else if n.known {
                pair(btn("Connect", true, Msg::Connect(n.clone())), btn("Forget", false, Msg::Forget(n.ssid.clone())))
            } else {
                btn("Connect", true, Msg::Connect(n.clone()))
            };
            wifi.push(
                row![column![label, text(hint.join(" · ")).size(12).color(p.muted)].spacing(3).width(Length::Fill), control]
                    .align_y(Alignment::Center)
                    .padding([4, 0])
                    .into(),
            );
        }
        let status = if s.wifi_scanning {
            "Looking for networks…".to_string()
        } else if s.networks.is_empty() {
            "No network found".to_string()
        } else {
            format!("{} networks", s.networks.len())
        };
        wifi.push(line(p, "Networks around", Some(status), small_button(p, "Refresh", false, (!s.wifi_scanning).then_some(Msg::Rescan))));
    }

    // ---- Bluetooth
    let mut bt = vec![];
    if !s.bt_service {
        bt.push(line(
            p,
            "Bluetooth",
            Some(s.bt_note.clone().unwrap_or_else(|| "The Bluetooth service is stopped".into())),
            small_button(p, "Turn on", true, Some(Msg::BtStart)),
        ));
    } else {
        bt.push(match s.bt {
            Some(on) => line(p, "Bluetooth", s.bt_note.clone().or_else(|| Some(if on { "On".into() } else { "Off".into() })), switch(p, on, Msg::Bt)),
            None => line(p, "Bluetooth", Some("No Bluetooth adapter".into()), Space::new().into()),
        });
    }
    let mut nearby = vec![];
    if s.bt_service && s.bt == Some(true) {
        let mut mine = vec![];
        for d in &s.devices {
            let hint = if d.connected { "Connected" } else if d.paired { "Paired" } else { "Nearby" };
            let control: Element<Msg> = if d.connected {
                pair(btn("Disconnect", false, Msg::BtDisconnect(d.mac.clone())), btn("Forget", false, Msg::BtForget(d.mac.clone())))
            } else if d.paired {
                pair(btn("Connect", true, Msg::BtConnect(d.clone())), btn("Forget", false, Msg::BtForget(d.mac.clone())))
            } else {
                btn("Connect", true, Msg::BtConnect(d.clone()))
            };
            let r = line(p, d.name.as_str(), Some(hint.into()), control);
            if d.paired || d.connected {
                mine.push(r);
            } else {
                nearby.push(r);
            }
        }
        bt.extend(mine);
        let status = if s.bt_scanning { "Searching, put your device in pairing mode…".to_string() } else { "Headphones, mice, phones…".to_string() };
        nearby.push(line(p, "Add a device", Some(status), small_button(p, if s.bt_scanning { "Searching…" } else { "Search" }, false, (!s.bt_scanning).then_some(Msg::BtScan))));
    }
    let mut page = column![title(p, "Connections"), group(p, "Wi-Fi", wifi), group(p, "Bluetooth", bt)].spacing(22);
    if !nearby.is_empty() {
        page = page.push(group(p, "Nearby devices", nearby));
    }
    page.into()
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
        ("Alt + Super + C", "Record the screen (again to stop)"),
        ("Super + E", "Files"),
        ("Super + W", "Wallpapers"),
        ("Ctrl + Alt + T", "Terminal"),
        ("Super + F", "Maximize"),
        ("F11", "Full screen and back"),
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

fn field<'a>(p: Palette, hint: &'a str, value: &str, width: f32, msg: impl Fn(String) -> Msg + 'a) -> iced::widget::TextInput<'a, Msg> {
    text_input(hint, value).on_input(msg).size(14).padding([8, 14]).width(width).style(move |_, _| text_input::Style {
        background: Background::Color(p.s0),
        border: Border { radius: 16.0.into(), width: 1.0, color: p.s3 },
        icon: p.muted,
        placeholder: p.muted,
        value: p.text,
        selection: Color { a: 0.5, ..p.accent },
    })
}

fn small_button<'a>(p: Palette, label: &'a str, on: bool, msg: Option<Msg>) -> Element<'a, Msg> {
    let b = button(text(label).size(13)).padding([8, 14]).style(pill(p, on, p.s2, 16.0));
    match msg {
        Some(m) => b.on_press(m).into(),
        None => b.into(),
    }
}

fn admin(words: &[&str]) -> Msg {
    Msg::Admin(words.iter().map(|w| w.to_string()).collect())
}

/// The hint under a setting that changes the whole computer.
fn needs_password(extra: &str) -> Option<String> {
    Some(if extra.is_empty() { "Asks for your password".into() } else { format!("{extra} · asks for your password") })
}

fn users(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let (login, full) = sys::account();
    let groups = read("id", &["-Gn"]).unwrap_or_default();
    let admin_user = login == "root" || groups.split_whitespace().any(|g| g == "wheel" || g == "sudo" || g == "admin");
    let initial = full.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let avatar = super::badge(72.0, p.accent, 9, 0.12, text(initial).size(30).color(p.s1).into());
    let name: Element<Msg> = match &s.full_name {
        Some(v) => row![
            field(p, "Your name", v, 220.0, Msg::NameInput).on_submit(Msg::NameSave),
            small_button(p, "Save", true, Some(Msg::NameSave)),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into(),
        None => column![text(full.clone()).size(22).color(p.text), text(if admin_user { "Administrator" } else { "Standard user" }).size(13).color(p.muted)].spacing(4).into(),
    };
    let header = row![avatar, column![name].width(Length::Fill), small_button(p, "Edit", false, s.full_name.is_none().then_some(Msg::EditName))]
        .spacing(18)
        .align_y(Alignment::Center);

    let mut account = vec![
        line(p, "User name", None, text(login.clone()).size(14).color(p.muted).into()),
        line(p, "Password", Some("Opens a terminal to change it".into()), small_button(p, "Change…", false, Some(Msg::Password))),
    ];
    account.push(match s.facts.autologin {
        Some(on) => {
            let l = login.clone();
            line(p, "Automatic login", needs_password("Skip the login screen"), switch(p, on, move |b| if b { admin(&["autologin", "on", &l]) } else { admin(&["autologin", "off"]) }))
        }
        None => line(p, "Automatic login", Some("No login screen found to set it on".into()), Space::new().into()),
    });

    let mut others: Vec<Element<Msg>> = s
        .facts
        .users
        .iter()
        .filter(|(l, _)| *l != login)
        .map(|(l, f)| {
            let shown = if f.is_empty() { l.clone() } else { f.clone() };
            let letter = shown.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            row![
                super::badge(36.0, p.s2, 9, 0.12, text(letter).size(15).color(p.accent).into()),
                column![text(shown).size(15).color(p.text), text(l.clone()).size(12).color(p.muted)].spacing(1),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into()
        })
        .collect();
    if others.is_empty() {
        others.push(text("Nobody else uses this computer yet.").size(13).color(p.muted).into());
    }
    let ok = crate::sysadmin::valid_login(&s.new_login);
    let hint = if s.new_login.is_empty() || ok { "Small letters, digits, - and _" } else { "Use small letters, digits, - and _ (not first)" };
    others.push(
        column![
            row![
                field(p, "Full name", &s.new_full, 200.0, Msg::NewFull),
                field(p, "user name", &s.new_login, 150.0, Msg::NewLogin).on_submit(Msg::AddUser),
                small_button(p, "Add user", true, ok.then_some(Msg::AddUser)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(format!("{hint} · asks for your password, then theirs")).size(12).color(p.muted),
        ]
        .spacing(6)
        .padding([8, 0])
        .into(),
    );
    column![title(p, "Users"), header, group(p, "Your account", account), group(p, "Other users", others)].spacing(22).into()
}

fn time(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let f = &s.facts;
    let mut clock = vec![];
    clock.push(match f.ntp {
        Some(on) => line(p, "Automatic time", needs_password("From the internet"), switch(p, on, |b| admin(&["ntp", if b { "on" } else { "off" }]))),
        None => line(p, "Automatic time", Some("timedatectl is not available".into()), Space::new().into()),
    });
    clock.push(line(p, "24-hour clock", None, switch(p, s.cfg.clock_24h, |b| Msg::Set("clock_24h", Val::Bool(b)))));
    let zone: Element<Msg> = if f.zones.is_empty() {
        text(f.zone.clone()).size(14).color(p.muted).into()
    } else {
        pick_list(f.zones.clone(), Some(f.zone.clone()), |z| admin(&["timezone", &z])).text_size(14).width(240).into()
    };
    clock.push(line(p, "Time zone", needs_password(""), zone));
    let lang: Element<Msg> = if f.locales.is_empty() {
        text(f.locale.clone()).size(14).color(p.muted).into()
    } else {
        pick_list(f.locales.clone(), Some(f.locale.clone()), |l| admin(&["locale", &l])).text_size(14).width(240).into()
    };
    column![
        title(p, "Date & language"),
        group(p, "Clock", clock),
        group(p, "Language", vec![line(p, "Language", needs_password("Used after the next login"), lang)]),
    ]
    .spacing(22)
    .into()
}

/// Width of the small desktop, and its scale from the real one.
const MINI_W: f32 = 560.0;

fn mini_scale(screen: (i32, i32)) -> (f32, f32) {
    let k = MINI_W / screen.0.max(1) as f32;
    (k, screen.1 as f32 * k)
}

/// A corner in pixels as (x, y) across the free room, 0-1.
fn fraction(cfg: &Config, screen: (i32, i32), kind: super::widgets::Kind, (x, y): (i32, i32)) -> (f32, f32) {
    let (x0, y0, rx, ry) = super::widgets::room(cfg, kind, screen);
    (((x - x0) as f32 / rx.max(1) as f32).clamp(0.0, 1.0), ((y - y0) as f32 / ry.max(1) as f32).clamp(0.0, 1.0))
}

/// The desktop in small: grab a widget and drop it where it should go.
fn widget_board(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let (k, mini_h) = mini_scale(s.screen);
    let current = advina_wallpaper::find(&s.cfg.wallpaper).id;
    let mut layers: Vec<Element<Msg>> = Vec::new();
    match s.thumbs.iter().find(|t| t.0 == current) {
        Some((_, _, h)) => layers.push(
            container(image(h.clone()).content_fit(ContentFit::Fill).width(MINI_W).height(mini_h).border_radius(14.0))
                .width(MINI_W)
                .height(mini_h)
                .clip(true)
                .into(),
        ),
        None => layers.push(container(Space::new()).width(MINI_W).height(mini_h).style(super::card(p.s0, 14.0)).into()),
    }
    // The bar.
    let t = s.cfg.bar_thickness() as f32 * k;
    let bar = container(Space::new()).style(super::card(p.panel_alpha(0.9), 0.0));
    let (bar, pad) = match s.cfg.bar_position.as_str() {
        "bottom" => (bar.width(MINI_W).height(t), iced::Padding { top: mini_h - t, ..Default::default() }),
        "left" => (bar.width(t).height(mini_h), iced::Padding::ZERO),
        "right" => (bar.width(t).height(mini_h), iced::Padding { left: MINI_W - t, ..Default::default() }),
        _ => (bar.width(MINI_W).height(t), iced::Padding::ZERO),
    };
    layers.push(container(bar).padding(pad).into());
    for (i, kind) in KINDS.iter().enumerate() {
        if !kind.shown(&s.cfg) {
            continue;
        }
        let dragging = s.wdrag.is_some_and(|d| d.0 == i);
        let (x, y) = match s.wdrag {
            Some((j, _, (fx, fy))) if j == i => {
                let (x0, y0, rx, ry) = super::widgets::room(&s.cfg, *kind, s.screen);
                (x0 + (fx * rx as f32).round() as i32, y0 + (fy * ry as f32).round() as i32)
            }
            _ => super::widgets::corner(&s.cfg, *kind, s.screen),
        };
        let (w, h) = kind.size();
        let accent = p.accent;
        let card = container(text(kind.label()).size(11).color(if dragging { p.s1 } else { p.text }))
            .center_x(w as f32 * k)
            .center_y(h as f32 * k)
            .style(move |_| container::Style {
                background: Some(Background::Color(if dragging { accent } else { Color { a: 0.92, ..p.s1 } })),
                border: Border { radius: 10.0.into(), width: 1.5, color: accent },
                ..container::Style::default()
            });
        layers.push(container(card).padding(iced::Padding { top: y as f32 * k, left: x as f32 * k, ..Default::default() }).into());
    }
    let board = container(iced::widget::stack(layers).width(MINI_W).height(mini_h)).width(MINI_W).height(mini_h).clip(true);
    mouse_area(board)
        .on_move(Msg::WPointer)
        .on_press(Msg::WGrab)
        .on_release(Msg::WDrop)
        .interaction(if s.wdrag.is_some() { iced::mouse::Interaction::Grabbing } else { iced::mouse::Interaction::Grab })
        .into()
}

fn desktop(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let mut placing: Vec<Element<Msg>> = vec![
        container(widget_board(s)).center_x(Length::Fill).into(),
        row![
            text("Grab a widget and drop it where you want it, one by one. On the desktop, drag it the same way, or right-click it to remove it.").size(12).color(p.muted).width(Length::Fill),
            small_button(p, "Usual places", false, Some(Msg::WReset)),
        ]
        .align_y(Alignment::Center)
        .into(),
    ];
    for (i, kind) in KINDS.iter().enumerate() {
        placing.push(line(p, kind.label(), None, switch(p, kind.shown(&s.cfg), move |b| Msg::WShow(i, b))));
    }
    column![
        title(p, "Desktop"),
        group(p, "Motion", vec![line(p, "Animations", Some("Windows and wallpapers fade in, the record turns".into()), switch(p, s.cfg.animations, |b| Msg::Set("animations", Val::Bool(b))))]),
        group(p, "Place the widgets", placing),
        group(p, "Widgets", vec![
            line(p, "Widgets", Some("System usage, music, weather, lyrics and notes on the desktop".into()), switch(p, s.cfg.widgets, Msg::Widgets)),
            line(
                p,
                "Transparency",
                Some(format!("{}% opaque · the widgets change as you drag", s.wopacity)),
                bar_slider(p, 0..=100u8, s.wopacity, Msg::WOpacity).into(),
            ),
            line(
                p,
                "Weather town",
                Some(if s.cfg.location { "Leave empty to find it from your internet connection".into() } else { "Location is off: type your town".into() }),
                place_input(s),
            ),
        ]),
        group(p, "Wallpaper", vec![line(p, "Wallpapers", Some("Also Super + W, or right-click the desktop".into()), small_button(p, "Choose…", false, Some(Msg::Picker)))]),
    ]
    .spacing(22)
    .into()
}

fn notifications(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let n = s.facts.notes;
    let kept = match n {
        0 => "Nothing kept".to_string(),
        1 => "1 notification kept".to_string(),
        n => format!("{n} notifications kept"),
    };
    column![
        title(p, "Notifications"),
        group(p, "Pop-ups", vec![
            line(p, "Notifications", Some("Show pop-ups from apps".into()), switch(p, s.cfg.notifications, |b| Msg::Set("notifications", Val::Bool(b)))),
            line(p, "Do not disturb", Some("Silence everything for now; urgent ones still show".into()), switch(p, s.cfg.do_not_disturb, |b| Msg::Set("do_not_disturb", Val::Bool(b)))),
            line(p, "On the lock screen", Some("Show the app and title of new ones when locked".into()), switch(p, s.cfg.lock_notifications, |b| Msg::Set("lock_notifications", Val::Bool(b)))),
        ]),
        group(p, "History", vec![line(p, "In the quick panel", Some(kept), small_button(p, "Clear", false, (n > 0).then_some(Msg::ClearNotes)))]),
    ]
    .spacing(22)
    .into()
}

fn dock(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let on = s.cfg.dock;
    let mut page = column![
        title(p, "Dock"),
        group(p, "Dock", vec![line(p, "Show the dock", Some("Pinned apps and open windows on an edge of the screen".into()), switch(p, on, Msg::DockOn))]),
    ]
    .spacing(22);
    if !on {
        return page.into();
    }
    page = page.push(group(p, "Place", vec![
        line(
            p,
            "Position",
            None,
            segmented(p, &[("bottom", "Bottom"), ("left", "Left"), ("right", "Right")], &s.cfg.dock_position, |v| Msg::Set("dock_position", Val::Str(v.into()))),
        ),
        line(
            p,
            "Visibility",
            Some(match s.cfg.dock_mode.as_str() {
                "always" => "Always on screen; windows keep clear of it".into(),
                "autohide" => "Hidden; shows when the mouse touches the edge".into(),
                _ => "Hides when a window touches it; the edge brings it back".into(),
            }),
            segmented(p, &[("intellihide", "Smart"), ("always", "Always"), ("autohide", "Hidden")], &s.cfg.dock_mode, |v| Msg::Set("dock_mode", Val::Str(v.into()))),
        ),
    ]));
    let pinned = &s.cfg.dock_pinned;
    let mut rows: Vec<Element<Msg>> = Vec::new();
    for (i, id) in pinned.iter().enumerate() {
        let app = s.apps.iter().find(|a| &a.id == id);
        let name = app.map(|a| a.name.clone()).unwrap_or_else(|| id.clone());
        let pic: Element<Msg> = match app {
            Some(a) => super::app_icon(a, 28.0),
            None => super::app_badge(&name, 28.0),
        };
        let arrow = |label: &'static str, msg: Option<Msg>| small_button(p, label, false, msg);
        let controls = row![
            arrow("↑", (i > 0).then_some(Msg::PinMove(i, -1))),
            arrow("↓", (i + 1 < pinned.len()).then_some(Msg::PinMove(i, 1))),
            arrow("Remove", Some(Msg::Unpin(i))),
        ]
        .spacing(6);
        rows.push(row![pic, text(name).size(15).color(p.text), Space::new().width(Length::Fill), controls].spacing(12).align_y(Alignment::Center).into());
    }
    if rows.is_empty() {
        rows.push(text("Nothing pinned yet").size(13).color(p.muted).into());
    }
    rows.push(text("To pin an app: open search, right click the app, then Pin to dock.").size(12).color(p.muted).into());
    page.push(group(p, "Pinned apps", rows)).into()
}

fn misc_page(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let c = &s.cfg;
    let mut page = column![title(p, "Misc")].spacing(22);

    // Game mode.
    let game = |key: &'static str| move |on: bool| Msg::Set(key, Val::Bool(on));
    let mut rows = vec![
        line(p, "Game mode", Some("On by hand (also from the quick panel)".into()), switch(p, c.game_mode, game("game_mode"))),
        line(p, "Turn on for full-screen apps", Some("Games and videos in full screen (F11) turn it on by themselves".into()), switch(p, c.game_auto, game("game_auto"))),
    ];
    rows.push(text("While a game is on:").size(13).color(p.muted).into());
    rows.push(line(p, "Hold notifications", Some("Urgent ones still show".into()), switch(p, c.game_quiet, game("game_quiet"))));
    rows.push(line(p, "No animations", None, switch(p, c.game_no_animations, game("game_no_animations"))));
    rows.push(line(p, "Pause the widgets", None, switch(p, c.game_pause_widgets, game("game_pause_widgets"))));
    rows.push(line(p, "Performance power mode", Some("Back to the previous mode afterwards".into()), switch(p, c.game_performance, game("game_performance"))));
    page = page.push(group(p, "Game mode", rows));

    // Minimizing.
    let mut rows = vec![line(
        p,
        "Minimize animation",
        Some("Turn on Magic Lamp to pour the window into the dock, or the bottom of the screen".into()),
        segmented(p, &[("fade", "Fade"), ("lamp", "Magic Lamp"), ("none", "None")], &c.minimize_animation, |v| Msg::Set("minimize_animation", Val::Str(v.into()))),
    )];
    if c.minimize_animation != "none" {
        let speed = c.minimize_speed.clamp(1, 10);
        let label = match speed {
            1..=2 => "Slow",
            3..=4 => "Relaxed",
            5..=6 => "Normal",
            7..=8 => "Fast",
            _ => "Very fast",
        };
        rows.push(line(p, "Speed", Some(label.into()), bar_slider(p, 1..=10u8, speed, |v| Msg::Set("minimize_speed", Val::Int(v as i64))).into()));
    }
    if !c.animations {
        rows.push(text("Animations are off (Appearance), so windows minimize at once.").size(12).color(p.muted).into());
    }
    page = page.push(group(p, "Windows", rows));

    // Default apps.
    let mut rows: Vec<Element<Msg>> = Vec::new();
    let terminal_name = |t: &str| if t.is_empty() { "advina Terminal".to_string() } else { t.to_string() };
    let mut terms: Vec<String> = s.misc.terminals.iter().map(|t| terminal_name(t)).collect();
    let current = terminal_name(&c.terminal);
    if !terms.contains(&current) {
        terms.push(current.clone());
    }
    rows.push(line(
        p,
        "Terminal",
        None,
        pick_list(terms, Some(current), |t| Msg::Set("terminal", Val::Str(if t == "advina Terminal" { String::new() } else { t }))).text_size(14).width(240).into(),
    ));
    for (k, (label, _)) in crate::misc::KINDS.iter().enumerate() {
        let names: Vec<String> = crate::misc::candidates(&s.apps, k).iter().map(|a| a.name.clone()).collect();
        let now = s.misc.defaults.get(k).cloned().flatten().and_then(|id| s.apps.iter().find(|a| a.id == id).map(|a| a.name.clone()));
        let control: Element<Msg> = if names.is_empty() {
            text("No app installed for this").size(13).color(p.muted).into()
        } else {
            pick_list(names, now, move |n| Msg::DefaultApp(k, n)).placeholder("Choose…").text_size(14).width(240).into()
        };
        rows.push(line(p, label, None, control));
    }
    page = page.push(group(p, "Default apps", rows));

    // Startup apps.
    let mut rows: Vec<Element<Msg>> = Vec::new();
    for a in &s.misc.startup {
        let file = a.file.clone();
        let mut controls = row![].spacing(8).align_y(Alignment::Center);
        if a.user_only {
            controls = controls.push(small_button(p, "Remove", false, Some(Msg::StartupRemove(file.clone()))));
        }
        controls = controls.push(switch(p, a.enabled, move |on| Msg::StartupOn(file.clone(), on)));
        rows.push(line(p, &a.name, None, controls.into()));
    }
    if rows.is_empty() {
        rows.push(text("Nothing starts with the session yet").size(13).color(p.muted).into());
    }
    let names: Vec<String> = s.apps.iter().filter(|a| !s.misc.startup.iter().any(|st| st.file == format!("{}.desktop", a.id))).map(|a| a.name.clone()).collect();
    rows.push(line(p, "Add an app", Some("It starts at the next login".into()), pick_list(names, None::<String>, Msg::StartupAdd).placeholder("Choose…").text_size(14).width(240).into()));
    page = page.push(group(p, "Startup apps", rows));

    // Icons and pointer.
    let mut icon_themes = s.misc.icon_themes.clone();
    if !icon_themes.contains(&c.icon_theme) {
        icon_themes.insert(0, c.icon_theme.clone());
    }
    let mut cursors: Vec<String> = vec!["System default".into()];
    cursors.extend(s.misc.cursor_themes.iter().cloned());
    let cursor_now = if c.cursor_theme.is_empty() { "System default".to_string() } else { c.cursor_theme.clone() };
    let size_now = match c.cursor_size {
        0..=27 => "24",
        28..=39 => "32",
        _ => "48",
    };
    page = page.push(group(p, "Icons & pointer", vec![
        line(p, "Icon theme", Some("Apps pick it up when they start again".into()), pick_list(icon_themes, Some(c.icon_theme.clone()), |t| Msg::Look("icon_theme", Val::Str(t))).text_size(14).width(240).into()),
        line(
            p,
            "Pointer",
            Some("Changes at the next login".into()),
            pick_list(cursors, Some(cursor_now), |t| Msg::Look("cursor_theme", Val::Str(if t == "System default" { String::new() } else { t }))).text_size(14).width(240).into(),
        ),
        line(p, "Pointer size", None, segmented(p, &[("24", "Normal"), ("32", "Large"), ("48", "Larger")], size_now, |v| Msg::Look("cursor_size", Val::Int(v.parse().unwrap_or(24))))),
    ]));
    page.into()
}

fn privacy(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let lock = match s.cfg.lock_after {
        0 => "0",
        1 => "1",
        2..=5 => "5",
        6..=15 => "15",
        _ => "30",
    };
    let firewall = match s.facts.firewall {
        Some(on) => line(p, "Firewall", needs_password("Block unwanted connections"), switch(p, on, |b| admin(&["firewall", if b { "on" } else { "off" }]))),
        None => line(p, "Firewall", Some("Install ufw (Debian, Ubuntu, Arch) or firewalld (Fedora)".into()), Space::new().into()),
    };
    column![
        title(p, "Privacy & security"),
        group(p, "Screen", vec![
            line(
                p,
                "Lock screen after",
                Some("Without keyboard or mouse use".into()),
                segmented(p, &[("0", "Never"), ("1", "1 min"), ("5", "5 min"), ("15", "15 min"), ("30", "30 min")], lock, |v| Msg::Set("lock_after", Val::Int(v.parse().unwrap_or(0)))),
            ),
            line(p, "Lock now", Some("Also Super + L".into()), small_button(p, "Lock", false, Some(Msg::LockNow))),
        ]),
        group(p, "Apps", vec![
            line(p, "Location", Some("The weather may find your town from your internet connection".into()), switch(p, s.cfg.location, |b| Msg::Set("location", Val::Bool(b)))),
            line(p, "Camera & microphone", Some("Off mutes microphones and blocks the camera for Flatpak apps".into()), switch(p, s.cfg.camera_mic, Msg::CameraMic)),
        ]),
        group(p, "Network", vec![firewall]),
    ]
    .spacing(22)
    .into()
}

fn about_page(s: &Settings) -> Element<'_, Msg> {
    let p = s.p;
    let logo = super::logo(88.0, p.accent);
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
        Section::Desktop => desktop(s),
        Section::Notifications => notifications(s),
        Section::Privacy => privacy(s),
        Section::Dock => dock(s),
        Section::Misc => misc_page(s),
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
    // A widget let go outside the small desktop still lands.
    if s.wdrag.is_some() {
        subs.push(iced::event::listen_with(|event, _, _| match event {
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => Some(Msg::WDrop),
            _ => None,
        }));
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
