//! Minimal search bar: type, see matching apps, Enter launches.

use super::{icon, popup_settings};
use crate::apps::{self, App};
use crate::sys;
use crate::theme::{Config, Palette};
use iced::keyboard::{key::Named, Event, Key};
use iced::widget::{button, column, container, mouse_area, row, text, text_input, Id, Space};
use iced::{Alignment, Background, Border, Element, Length, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;

const LIMIT: usize = 6;

struct Search {
    p: Palette,
    apps: Vec<App>,
    query: String,
    selected: usize,
    /// Result whose right-click choice ("Pin to dock") is showing.
    menu: Option<usize>,
    /// Pinned apps, to say "Unpin" for them.
    pinned: Vec<String>,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Query(String),
    Launch(usize),
    Key(Event),
    Menu(usize),
    Pin(usize),
}

fn input_id() -> Id {
    Id::new("query")
}

fn results(s: &Search) -> Vec<&App> {
    apps::search(&s.apps, &s.query, LIMIT)
}

fn launch(s: &Search, i: usize) -> Task<Msg> {
    if let Some(app) = results(s).get(i) {
        apps::launch(app);
    }
    sys::quit("search")
}

fn update(s: &mut Search, m: Msg) -> Task<Msg> {
    match m {
        Msg::Query(q) => {
            s.query = q;
            s.selected = 0;
            s.menu = None;
        }
        Msg::Menu(i) => s.menu = if s.menu == Some(i) { None } else { Some(i) },
        Msg::Pin(i) => {
            if let Some(app) = results(s).get(i) {
                let id = app.id.clone();
                super::dock::toggle_pin(&id);
                s.pinned = Config::load().dock_pinned;
            }
            s.menu = None;
        }
        Msg::Launch(i) => return launch(s, i),
        Msg::Key(Event::KeyPressed { key, .. }) => match key {
            Key::Named(Named::Escape) if s.menu.is_some() => s.menu = None,
            Key::Named(Named::Escape) => sys::quit("search"),
            Key::Named(Named::Enter) => return launch(s, s.selected),
            Key::Named(Named::ArrowDown) => s.selected = (s.selected + 1).min(results(s).len().saturating_sub(1)),
            Key::Named(Named::ArrowUp) => s.selected = s.selected.saturating_sub(1),
            _ => {}
        },
        _ => {}
    }
    Task::none()
}

fn view(s: &Search) -> Element<'_, Msg> {
    let p = s.p;
    let input = text_input("Search apps", &s.query)
        .id(input_id())
        .on_input(Msg::Query)
        .size(18)
        .padding(0)
        .style(move |_, _| text_input::Style {
            background: Background::Color(iced::Color::TRANSPARENT),
            border: Border::default(),
            icon: p.muted,
            placeholder: p.muted,
            value: p.text,
            selection: p.accent,
        });
    let bar = container(row![icon(super::icon::SEARCH, p.muted, 20.0), input].spacing(12).align_y(Alignment::Center))
        .padding([14, 18])
        .style(super::card(p.s1, 26.0));

    let list = column(results(s).into_iter().enumerate().map(|(i, a)| {
        let on = i == s.selected;
        let fg = if on { p.s1 } else { p.text };
        let mut line = row![super::app_icon(a, 32.0), text(a.name.clone()).size(15).color(fg), Space::new().width(Length::Fill)].spacing(12).align_y(Alignment::Center);
        // Right click: a choice to pin it to the dock (or unpin it).
        if s.menu == Some(i) {
            let pinned = s.pinned.iter().any(|x| *x == a.id);
            let label = if pinned { "Unpin from dock" } else { "Pin to dock" };
            line = line.push(button(text(label).size(13)).padding([5, 12]).style(super::pill(p, true, p.s2, 14.0)).on_press(Msg::Pin(i)));
        }
        let b = button(line).width(Length::Fill).padding([6, 10]).style(super::pill(p, on, iced::Color::TRANSPARENT, 20.0)).on_press(Msg::Launch(i));
        mouse_area(b).on_right_press(Msg::Menu(i)).into()
    }))
    .spacing(4);

    container(column![bar, list].spacing(10))
        .padding(10)
        .width(Length::Fill)
        .style(super::panel_style(p, 32.0))
        .into()
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let p = Palette::from_config(&Config::load());
    let boot = move || {
        let s = Search { p, apps: apps::installed(), query: String::new(), selected: 0, menu: None, pinned: Config::load().dock_pinned };
        (s, iced::widget::operation::focus(input_id()))
    };
    iced_layershell::application(boot, || "advina-search".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(|_| {
            // Listen to every key, even the ones the text field already used,
            // so Enter, arrows and Escape always work.
            iced::event::listen_with(|e, _, _| match e {
                iced::Event::Keyboard(k) => Some(Msg::Key(k)),
                _ => None,
            })
        })
        .settings(popup_settings(Anchor::Top, (560, 420), (110, 0, 0, 0), KeyboardInteractivity::Exclusive))
        .run()
}
