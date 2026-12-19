//! Power menu: a card with a greeting, then Lock, Sleep, Log out, Restart
//! and Shut down as big rounded buttons. Arrow keys move, Enter confirms.

use super::{badge, icon, popup_settings};
use crate::sys;
use crate::theme::{Config, Palette};
use iced::keyboard::{key::Named, Event as KeyEvent, Key};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Background, Border, Element, Length, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;

/// (label, action, icon path)
const ITEMS: [(&str, &str, &str); 5] = [
    ("Lock", "lock", "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3M12 15v2"),
    ("Sleep", "sleep", "M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z"),
    ("Log out", "logout", "M14 4h5v16h-5M10 8l-4 4 4 4M6 12h10"),
    ("Restart", "restart", "M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5"),
    ("Shut down", "shutdown", "M12 3v8M7 6.3a8 8 0 1 0 10 0"),
];

const BATTERY: &str = "M3 8h15v8H3zM21 11v2";

struct Power {
    p: Palette,
    /// The highlighted button (Sleep by default, like a laptop lid).
    sel: usize,
    name: String,
    sub: String,
    battery: Option<u8>,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Do(usize),
    Hover(usize),
    Key(KeyEvent),
}

fn update(s: &mut Power, m: Msg) -> Task<Msg> {
    match m {
        Msg::Do(i) => {
            sys::power_action(ITEMS[i].1);
            sys::quit("power")
        }
        Msg::Hover(i) => {
            s.sel = i;
            Task::none()
        }
        Msg::Key(e) if super::escape_closes(&e) => sys::quit("power"),
        Msg::Key(KeyEvent::KeyPressed { key, .. }) => {
            match key {
                Key::Named(Named::ArrowLeft) => s.sel = (s.sel + ITEMS.len() - 1) % ITEMS.len(),
                Key::Named(Named::ArrowRight) | Key::Named(Named::Tab) => s.sel = (s.sel + 1) % ITEMS.len(),
                Key::Named(Named::Enter) | Key::Named(Named::Space) => return update(s, Msg::Do(s.sel)),
                Key::Character(c) => {
                    // First letter of a label jumps to it: L, S, O, R, D.
                    let c = c.to_lowercase();
                    let hit = match c.as_str() {
                        "l" => Some(0),
                        "s" => Some(1),
                        "o" => Some(2),
                        "r" => Some(3),
                        "d" | "p" => Some(4),
                        _ => None,
                    };
                    if let Some(i) = hit {
                        s.sel = i;
                    }
                }
                _ => {}
            }
            Task::none()
        }
        _ => Task::none(),
    }
}

fn view(s: &Power) -> Element<'_, Msg> {
    let p = s.p;
    let initial = s.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    let avatar = badge(44.0, p.accent, 10, 0.09, text(initial).size(18).color(p.s1).into());
    let mut head = row![
        avatar,
        column![text(format!("See you soon, {}", s.name)).size(16), text(s.sub.clone()).size(12).color(p.muted)].spacing(2),
        space::horizontal(),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    if let Some(b) = s.battery {
        head = head.push(
            container(row![icon(BATTERY, p.text, 16.0), text(format!("{b}%")).size(12)].spacing(6).align_y(Alignment::Center))
                .padding([5, 10])
                .style(super::card(p.s2, 12.0)),
        );
    }

    let buttons = row(ITEMS.iter().enumerate().map(|(i, (label, _, path))| {
        let on = i == s.sel;
        let fg = if on { p.s1 } else { p.text };
        let tile = button(container(icon(path, fg, 24.0)).center(64))
            .padding(0)
            .style(move |_, _| button::Style {
                background: Some(Background::Color(if on { p.accent } else { p.s2 })),
                border: Border { radius: 22.0.into(), ..Border::default() },
                ..button::Style::default()
            })
            .on_press(Msg::Do(i));
        let tile = iced::widget::mouse_area(tile).on_enter(Msg::Hover(i));
        column![tile, text(*label).size(12).color(if on { p.text } else { p.muted })]
            .spacing(8)
            .align_x(Alignment::Center)
            .width(Length::Fixed(78.0))
            .into()
    }))
    .spacing(6);

    let hint = text("← →  choose   ·   Enter  confirm   ·   Esc  close").size(11).color(p.muted);

    container(
        column![head, container(buttons).center_x(Length::Fill), container(hint).center_x(Length::Fill)]
            .spacing(18),
    )
    .padding([18, 20])
    .width(Length::Fill)
    .height(Length::Fill)
    .style(super::panel_style(p, 28.0))
    .into()
}

/// "up 3 h 12 min · Saturday 19 December"
fn subtitle() -> String {
    let up = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
        .map(|secs| {
            let m = (secs / 60.0) as u64;
            if m >= 60 { format!("up {} h {} min", m / 60, m % 60) } else { format!("up {m} min") }
        });
    let day = chrono::Local::now().format("%A %-d %B").to_string();
    match up {
        Some(u) => format!("{u} · {day}"),
        None => day,
    }
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let p = Palette::from_config(&Config::load());
    let (_, name) = sys::account();
    let name = name.split_whitespace().next().unwrap_or("").to_string();
    let sub = subtitle();
    let battery = sys::battery();
    iced_layershell::application(
        move || Power { p, sel: 1, name: name.clone(), sub: sub.clone(), battery },
        || "advina-power".to_string(),
        update,
        view,
    )
    .style(super::transparent_bg)
    .subscription(|_| iced::keyboard::listen().map(Msg::Key))
    .settings(popup_settings(Anchor::empty(), (460, 236), (0, 0, 0, 0), KeyboardInteractivity::Exclusive))
    .run()
}
