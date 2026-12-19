//! Advine, the advina terminal: tabs, frosted glass, colours from the desktop theme.
//!
//! The window is see-through: the compositor puts a blurred copy of the
//! wallpaper behind it (app id "advina-terminal"), and the tab strip and the
//! terminal are drawn on top with the theme's surfaces at part opacity, so it
//! reads as frosted glass. Accent and background follow Settings live.

use super::icon;
use crate::theme::{self, Config, Palette};
use iced::keyboard::{key::Named, Key, Modifiers};
use iced::widget::{button, column, container, mouse_area, row, text, Space};
use iced::{Alignment, Background, Border, Color, Element, Font, Length, Size, Subscription, Task, Theme};
use iced_term::settings::{BackendSettings, FontSettings, Settings, ThemeSettings};
use iced_term::{ColorPalette, TerminalView};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

pub const APP_ID: &str = "advina-terminal";
/// Opacity of the terminal body over the frosted wallpaper.
const BODY_ALPHA: u8 = 0xB4;
/// Opacity of the tab strip (the compositor's title bar uses the same).
const STRIP_ALPHA: f32 = 150.0 / 255.0;
const FONT_SIZE: f32 = 14.0;
const ZOOM_STEPS: (f32, f32) = (8.0, 32.0);

mod glyph {
    pub const PLUS: &str = "M12 5v14M5 12h14";
    pub const CLOSE: &str = "M7 7l10 10M17 7L7 17";
    pub const PROMPT: &str = "M5 7l5 5-5 5M12 17h7";
}

// ---------- colours

fn rgb(hex: &str) -> [f32; 3] {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    [(v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF].map(|c| c as f32)
}

fn to_hex(c: [f32; 3]) -> String {
    let c = c.map(|v| v.round().clamp(0.0, 255.0) as u8);
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// `a` moved toward `b` by `t` (0–1).
fn mix(a: &str, b: &str, t: f32) -> String {
    let (a, b) = (rgb(a), rgb(b));
    to_hex([0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t))
}

/// The sixteen colours, soft pastels warmed a little toward the accent, on
/// the theme's own background (see-through).
pub fn palette(cfg: &Config) -> ColorPalette {
    let s = theme::surfaces(&cfg.background);
    let accent = theme::accent_hex(&cfg.accent);
    let tint = |c: &str| mix(c, &accent, 0.16);
    let normal = ["#E58F8F", "#9CD3A6", "#EBCB8B", "#93B7E6", "#C7A6E8", "#8FD1CF"].map(tint);
    let bright = ["#F2A7A7", "#B4E3BC", "#F3DBA6", "#AECBF0", "#D8BFF2", "#A9E2E0"].map(tint);
    let fg = "#F3EAE4".to_string();
    let dim = |c: &str| mix(c, &s[0], 0.35);
    // Clear: the window paints the glass tint once, around the text too.
    let bg = format!("{}00", s[0]);
    ColorPalette {
        foreground: fg.clone(),
        background: bg,
        black: s[2].clone(),
        red: normal[0].clone(),
        green: normal[1].clone(),
        yellow: normal[2].clone(),
        blue: normal[3].clone(),
        magenta: normal[4].clone(),
        cyan: normal[5].clone(),
        white: "#D9CEC7".into(),
        bright_black: s[3].clone(),
        bright_red: bright[0].clone(),
        bright_green: bright[1].clone(),
        bright_yellow: bright[2].clone(),
        bright_blue: bright[3].clone(),
        bright_magenta: bright[4].clone(),
        bright_cyan: bright[5].clone(),
        bright_white: "#FFF8F2".into(),
        bright_foreground: Some("#FFF8F2".into()),
        dim_foreground: dim(&fg),
        dim_black: dim(&s[2]),
        dim_red: dim(&normal[0]),
        dim_green: dim(&normal[1]),
        dim_yellow: dim(&normal[2]),
        dim_blue: dim(&normal[3]),
        dim_magenta: dim(&normal[4]),
        dim_cyan: dim(&normal[5]),
        dim_white: dim("#D9CEC7"),
    }
}

// ---------- what runs in a tab

#[derive(Debug, Clone, Default)]
pub struct Launch {
    /// `-e cmd args…`: run this instead of the login shell.
    pub command: Vec<String>,
    pub dir: Option<PathBuf>,
}

impl Launch {
    /// `advina terminal [--dir PATH | PATH] [-e CMD ARGS…]`.
    pub fn from_args(args: &[String]) -> Launch {
        let mut l = Launch::default();
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "-e" | "--command" | "-x" => {
                    l.command = args[i + 1..].to_vec();
                    break;
                }
                "--dir" | "--working-directory" | "-d" => {
                    l.dir = args.get(i + 1).map(PathBuf::from);
                    i += 1;
                }
                a if !a.starts_with('-') && l.dir.is_none() => l.dir = Some(PathBuf::from(a)),
                _ => {}
            }
            i += 1;
        }
        l.dir = l.dir.filter(|d| d.is_dir());
        l
    }

    fn backend(&self) -> BackendSettings {
        let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/bash".into());
        let (program, args) = if self.command.is_empty() {
            (shell, vec![])
        } else {
            // Through the shell, so `-e "htop -d 5"` and pipes work too.
            ("/bin/sh".to_string(), vec!["-c".to_string(), r#"exec "$@""#.to_string(), "sh".to_string()].into_iter().chain(self.command.iter().cloned()).collect())
        };
        let mut env = HashMap::new();
        env.insert("TERM".into(), "xterm-256color".into());
        env.insert("COLORTERM".into(), "truecolor".into());
        env.insert("TERM_PROGRAM".into(), "advina-terminal".into());
        // The folder it was started from ("Open terminal here"), else home.
        let here = std::env::current_dir().ok().filter(|d| d.parent().is_some());
        let home = std::env::var("HOME").map(PathBuf::from).ok();
        BackendSettings { program, args, env, working_directory: self.dir.clone().or(here).or(home) }
    }
}

// ---------- app

struct Tab {
    term: iced_term::Terminal,
    title: String,
}

struct App {
    cfg: Config,
    p: Palette,
    modified: Option<SystemTime>,
    tabs: Vec<Tab>,
    current: usize,
    next_id: u64,
    font_size: f32,
    font: Font,
    first: Launch,
    hover_tab: Option<usize>,
}

#[derive(Debug, Clone)]
enum Msg {
    Term(iced_term::Event),
    NewTab,
    CloseTab(usize),
    Select(usize),
    HoverTab(Option<usize>),
    Key(Key, Modifiers),
    Tick,
}

fn font_settings(size: f32, font: Font) -> FontSettings {
    FontSettings { size, scale_factor: 1.3, font_type: font }
}

impl App {
    fn new(first: Launch) -> (App, Task<Msg>) {
        let cfg = Config::load();
        let p = Palette::from_config(&cfg);
        let mut app = App {
            p,
            modified: Config::modified(),
            tabs: Vec::new(),
            current: 0,
            next_id: 0,
            font_size: FONT_SIZE,
            font: Font::MONOSPACE,
            first,
            hover_tab: None,
            cfg,
        };
        let launch = app.first.clone();
        let task = app.open(launch);
        (app, task)
    }

    fn settings(&self, launch: &Launch) -> Settings {
        Settings {
            font: font_settings(self.font_size, self.font),
            theme: ThemeSettings::new(Box::new(palette(&self.cfg))),
            backend: launch.backend(),
        }
    }

    /// A new tab running `launch`, made current and focused.
    fn open(&mut self, launch: Launch) -> Task<Msg> {
        let id = self.next_id;
        self.next_id += 1;
        match iced_term::Terminal::new(id, self.settings(&launch)) {
            Ok(term) => {
                self.tabs.push(Tab { term, title: "Advine".into() });
                self.current = self.tabs.len() - 1;
                self.focus()
            }
            Err(e) => {
                eprintln!("advina terminal: cannot start the shell: {e}");
                if self.tabs.is_empty() {
                    iced::exit()
                } else {
                    Task::none()
                }
            }
        }
    }

    fn focus(&self) -> Task<Msg> {
        match self.tabs.get(self.current) {
            Some(t) => TerminalView::focus(t.term.widget_id().clone()),
            None => Task::none(),
        }
    }

    fn close(&mut self, i: usize) -> Task<Msg> {
        if i >= self.tabs.len() {
            return Task::none();
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            return iced::exit();
        }
        if self.current > i || self.current >= self.tabs.len() {
            self.current = self.current.saturating_sub(1);
        }
        self.focus()
    }

    fn zoom(&mut self, size: f32) {
        self.font_size = size.clamp(ZOOM_STEPS.0, ZOOM_STEPS.1);
        let f = font_settings(self.font_size, self.font);
        for t in &mut self.tabs {
            t.term.handle(iced_term::Command::ChangeFont(f.clone()));
        }
    }

    fn reload(&mut self) {
        self.cfg = Config::load();
        self.p = Palette::from_config(&self.cfg);
        let pal = palette(&self.cfg);
        for t in &mut self.tabs {
            t.term.handle(iced_term::Command::ChangeTheme(Box::new(pal.clone())));
        }
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Term(iced_term::Event::BackendCall(id, cmd)) => {
                let Some(i) = self.tabs.iter().position(|t| t.term.id == id) else { return Task::none() };
                match self.tabs[i].term.handle(iced_term::Command::ProxyToBackend(cmd)) {
                    iced_term::actions::Action::Shutdown => return self.close(i),
                    iced_term::actions::Action::ChangeTitle(t) => self.tabs[i].title = t,
                    _ => {}
                }
            }
            Msg::NewTab => {
                // New tabs start in the home folder with the login shell.
                return self.open(Launch { command: vec![], dir: self.first.dir.clone() });
            }
            Msg::CloseTab(i) => return self.close(i),
            Msg::Select(i) => {
                if i < self.tabs.len() {
                    self.current = i;
                    return self.focus();
                }
            }
            Msg::HoverTab(h) => self.hover_tab = h,
            Msg::Key(key, m) => return self.shortcut(key, m),
            Msg::Tick => {
                let now = Config::modified();
                if now != self.modified {
                    self.modified = now;
                    self.reload();
                }
            }
        }
        Task::none()
    }

    fn shortcut(&mut self, key: Key, m: Modifiers) -> Task<Msg> {
        if !iced_term::is_app_shortcut(&key, m) {
            return Task::none();
        }
        let n = self.tabs.len();
        match key.as_ref() {
            Key::Named(Named::Tab) | Key::Named(Named::PageUp) | Key::Named(Named::PageDown) if n > 0 => {
                let back = m.shift() || key == Key::Named(Named::PageUp);
                self.current = if back { (self.current + n - 1) % n } else { (self.current + 1) % n };
                self.focus()
            }
            Key::Character(c) => match c.to_ascii_lowercase().as_str() {
                "t" => self.update(Msg::NewTab),
                "w" => self.close(self.current),
                "n" => {
                    let _ = std::process::Command::new(std::env::current_exe().unwrap_or_else(|_| "advina".into())).arg("terminal").spawn();
                    Task::none()
                }
                "=" | "+" => {
                    self.zoom(self.font_size + 1.0);
                    Task::none()
                }
                "-" | "_" => {
                    self.zoom(self.font_size - 1.0);
                    Task::none()
                }
                "0" => {
                    self.zoom(FONT_SIZE);
                    Task::none()
                }
                d => {
                    let i = d.parse::<usize>().unwrap_or(1).saturating_sub(1);
                    self.update(Msg::Select(i.min(n.saturating_sub(1))))
                }
            },
            _ => Task::none(),
        }
    }

    fn title(&self) -> String {
        self.tabs.get(self.current).map(|t| t.title.clone()).unwrap_or_else(|| "Advine".into())
    }

    fn view(&self) -> Element<'_, Msg> {
        let p = self.p;
        let body: Element<'_, Msg> = match self.tabs.get(self.current) {
            Some(t) => TerminalView::show(&t.term).map(Msg::Term),
            None => Space::new().into(),
        };
        let body = container(body).padding(iced::Padding { top: 2.0, right: 4.0, bottom: 6.0, left: 10.0 }).style(move |_| container::Style {
            background: Some(Background::Color(Color::from_rgba8(0, 0, 0, 0.0))),
            ..Default::default()
        });
        // The body's own colour comes from the terminal palette (see-through);
        // a thin frame of the same colour keeps the padding glassy as well.
        let pal_bg = {
            let mut c = theme::hex(&theme::surfaces(&self.cfg.background)[0]);
            c.a = BODY_ALPHA as f32 / 255.0;
            c
        };
        let body = container(body).width(Length::Fill).height(Length::Fill).style(move |_| container::Style { background: Some(Background::Color(pal_bg)), ..Default::default() });
        column![self.strip(p), body].into()
    }

    /// The tab strip: rounded tabs, the current one lifted and lit with the accent.
    fn strip(&self, p: Palette) -> Element<'_, Msg> {
        let mut tabs = row![].spacing(6).align_y(Alignment::Center);
        let only = self.tabs.len() == 1;
        for (i, t) in self.tabs.iter().enumerate() {
            let on = i == self.current;
            let hovered = self.hover_tab == Some(i);
            let name = short(&t.title, if only { 60 } else { 28 });
            let mark = icon(glyph::PROMPT, if on { p.accent } else { p.muted }, 14.0);
            let close: Element<'_, Msg> = if on || hovered {
                button(icon(glyph::CLOSE, p.muted, 12.0))
                    .padding(3)
                    .on_press(Msg::CloseTab(i))
                    .style(move |_, s| button::Style {
                        background: matches!(s, button::Status::Hovered | button::Status::Pressed).then(|| Background::Color(Color { a: 0.12, ..p.text })),
                        border: Border { radius: 8.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
            } else {
                Space::new().width(18).into()
            };
            let label = text(name).size(13).color(if on { p.text } else { p.muted });
            let inner = row![mark, label, Space::new().width(Length::Fill), close].spacing(8).align_y(Alignment::Center);
            let tab = button(inner)
                .width(Length::Fill)
                .padding(iced::Padding { top: 6.0, right: 6.0, bottom: 6.0, left: 12.0 })
                .on_press(Msg::Select(i))
                .style(move |_, s| {
                    let bg = if on {
                        Color { a: 0.55, ..p.s2 }
                    } else if matches!(s, button::Status::Hovered) {
                        Color { a: 0.35, ..p.s2 }
                    } else {
                        Color::TRANSPARENT
                    };
                    button::Style {
                        background: Some(Background::Color(bg)),
                        border: Border { radius: 10.0.into(), width: if on { 1.0 } else { 0.0 }, color: Color { a: 0.45, ..p.accent } },
                        text_color: p.text,
                        ..Default::default()
                    }
                });
            let tab = mouse_area(tab).on_enter(Msg::HoverTab(Some(i))).on_exit(Msg::HoverTab(None));
            tabs = tabs.push(container(tab).width(Length::FillPortion(1)).max_width(240));
        }
        let plus = button(container(icon(glyph::PLUS, p.text, 16.0)).center_x(Length::Fill).center_y(Length::Fill))
            .width(Length::Fixed(32.0))
            .height(Length::Fixed(32.0))
            .padding(0)
            .on_press(Msg::NewTab).style(move |_, s| button::Style {
            background: Some(Background::Color(if matches!(s, button::Status::Hovered | button::Status::Pressed) { Color { a: 0.5, ..p.s2 } } else { Color::TRANSPARENT })),
            border: Border { radius: 10.0.into(), ..Default::default() },
            ..Default::default()
        });
        let tabs = container(tabs).width(Length::Fill).clip(true);
        container(row![tabs, Space::new().width(4), plus].spacing(6).align_y(Alignment::Center))
            .padding(iced::Padding { top: 4.0, right: 8.0, bottom: 6.0, left: 8.0 })
            .width(Length::Fill)
            .style(move |_| container::Style { background: Some(Background::Color(Color { a: STRIP_ALPHA, ..p.s1 })), ..Default::default() })
            .into()
    }

    fn subscription(&self) -> Subscription<Msg> {
        let mut subs: Vec<Subscription<Msg>> = self.tabs.iter().map(|t| t.term.subscription().map(Msg::Term)).collect();
        subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Msg::Tick));
        subs.push(iced::event::listen_with(|event, _status, _id| match event {
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => Some(Msg::Key(key, modifiers)),
            _ => None,
        }));
        Subscription::batch(subs)
    }
}

/// `s` cut to `n` characters with an ellipsis.
fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    }
}

pub fn run(args: Vec<String>) -> iced::Result {
    let launch = Launch::from_args(&args);
    let cfg = Config::load();
    let ui_font = Font::with_name(Box::leak(cfg.font.clone().into_boxed_str()));
    let window = iced::window::Settings {
        size: Size::new(860.0, 540.0),
        min_size: Some(Size::new(360.0, 200.0)),
        transparent: true,
        platform_specific: iced::window::settings::PlatformSpecific { application_id: APP_ID.into(), ..Default::default() },
        ..Default::default()
    };
    iced::application(move || App::new(launch.clone()), App::update, App::view)
        .title(App::title)
        .theme(|_: &App| Theme::Dark)
        .style(|_: &App, _| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: Color::WHITE })
        .subscription(App::subscription)
        .default_font(ui_font)
        .window(window)
        .antialiasing(true)
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_follow_the_theme() {
        let mut cfg = Config::default();
        cfg.background = "slate".into();
        cfg.accent = "mint".into();
        let a = palette(&cfg);
        assert_eq!(&a.background[..7], theme::surfaces("slate")[0]);
        assert_eq!(a.background.len(), 9, "see-through background");
        assert!(a.background.ends_with("00"));
        cfg.accent = "rose".into();
        let b = palette(&cfg);
        assert_ne!(a.red, b.red, "ANSI colours lean toward the accent");
        assert!(palette(&cfg).blue.starts_with('#') && palette(&cfg).blue.len() == 7);
    }

    #[test]
    fn launch_arguments() {
        let v = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let l = Launch::from_args(&v("-e htop -d 5"));
        assert_eq!(l.command, v("htop -d 5"));
        let l = Launch::from_args(&v("--dir /tmp"));
        assert_eq!(l.dir, Some(PathBuf::from("/tmp")));
        let l = Launch::from_args(&v("/no/such/folder"));
        assert_eq!(l.dir, None);
        let b = Launch { command: v("passwd"), dir: None }.backend();
        assert_eq!(b.program, "/bin/sh");
        assert_eq!(b.args.last().unwrap(), "passwd");
    }

    #[test]
    fn long_titles_are_cut() {
        assert_eq!(short("abc", 5), "abc");
        assert_eq!(short("abcdefgh", 5), "abcd…");
    }
}
