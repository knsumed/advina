//! Emoji picker (Super+.): search or browse, click or Enter, and the emoji
//! is typed into the app you were in (and copied, for apps that can't take it).

use super::{icon, popup_settings};
use crate::sys;
use crate::theme::{Config, Palette};
use emojis::{Emoji, Group};
use iced::keyboard::{key::Named, Event, Key};
use iced::widget::{button, column, container, mouse_area, row, scrollable, text, text_input, Id, Space};
use iced::{Alignment, Background, Border, Color, Element, Length, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;

const COLS: usize = 9;

/// Colour emoji, whatever the UI font has for them.
const EMOJI_FONT: iced::Font = iced::Font::with_name("Noto Color Emoji");
const RECENT_MAX: usize = 27;
const LIMIT: usize = 270;

/// The tabs: recent, then each group with an emoji standing for it.
const GROUPS: [(Group, &str, &str); 9] = [
    (Group::SmileysAndEmotion, "😀", "Smileys"),
    (Group::PeopleAndBody, "👋", "People"),
    (Group::AnimalsAndNature, "🐻", "Animals & nature"),
    (Group::FoodAndDrink, "🍓", "Food & drink"),
    (Group::TravelAndPlaces, "✈️", "Travel & places"),
    (Group::Activities, "⚽", "Activities"),
    (Group::Objects, "💡", "Objects"),
    (Group::Symbols, "❤️", "Symbols"),
    (Group::Flags, "🏁", "Flags"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tab {
    Recent,
    Group(usize),
}

struct Picker {
    p: Palette,
    query: String,
    tab: Tab,
    recent: Vec<String>,
    selected: usize,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Query(String),
    Tab(Tab),
    Hover(usize),
    Pick(usize),
    Key(Event),
}

fn input_id() -> Id {
    Id::new("emoji-query")
}

fn recent_path() -> std::path::PathBuf {
    Config::path().with_file_name("emoji-recent")
}

fn load_recent() -> Vec<String> {
    std::fs::read_to_string(recent_path()).unwrap_or_default().lines().filter(|l| emojis::get(l).is_some()).map(String::from).collect()
}

/// Put `e` first in the recent list, keeping it short.
pub fn remember(list: &mut Vec<String>, e: &str) {
    list.retain(|x| x != e);
    list.insert(0, e.to_string());
    list.truncate(RECENT_MAX);
}

/// Emoji whose name or shortcode has every word of `query`.
pub fn search(query: &str, limit: usize) -> Vec<&'static Emoji> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() {
        return vec![];
    }
    let mut hits: Vec<(usize, &'static Emoji)> = emojis::iter()
        .filter_map(|e| {
            let name = e.name().to_lowercase();
            let codes: Vec<&str> = e.shortcodes().collect();
            let has = |w: &str| name.contains(w) || codes.iter().any(|c| c.contains(w));
            if !words.iter().all(|w| has(w)) {
                return None;
            }
            // The emoji named just that first, then names that start with it.
            let w = &words[0];
            let rank = if name == *w || codes.iter().any(|c| c == w) {
                0
            } else if name.starts_with(w.as_str()) || codes.iter().any(|c| c.starts_with(w.as_str())) {
                1
            } else {
                2
            };
            Some((rank, e))
        })
        .collect();
    hits.sort_by_key(|h| h.0);
    hits.into_iter().map(|h| h.1).take(limit).collect()
}

fn shown(s: &Picker) -> Vec<&'static Emoji> {
    if !s.query.trim().is_empty() {
        return search(&s.query, LIMIT);
    }
    match s.tab {
        Tab::Recent => s.recent.iter().filter_map(|e| emojis::get(e)).collect(),
        Tab::Group(i) => GROUPS[i].0.emojis().filter(|e| matches!(e.skin_tone(), None | Some(emojis::SkinTone::Default))).collect(),
    }
}

/// Type the emoji into the app that had the keyboard, once this popup has
/// gone, and copy it too.
fn send(e: &str) {
    let script = "printf %s \"$1\" | wl-copy 2>/dev/null; sleep 0.2; command -v wtype >/dev/null && LC_ALL=C.UTF-8 wtype -- \"$1\"";
    sys::spawn("sh", &["-c", script, "sh", e]);
}

fn pick(s: &mut Picker, i: usize) {
    let Some(e) = shown(s).get(i).map(|e| e.as_str().to_string()) else { return };
    remember(&mut s.recent, &e);
    let _ = std::fs::write(recent_path(), s.recent.join("\n"));
    send(&e);
    sys::quit("emoji");
}

fn update(s: &mut Picker, m: Msg) -> Task<Msg> {
    match m {
        Msg::Query(q) => {
            s.query = q;
            s.selected = 0;
        }
        Msg::Tab(t) => {
            s.tab = t;
            s.query.clear();
            s.selected = 0;
        }
        Msg::Hover(i) => s.selected = i,
        Msg::Pick(i) => pick(s, i),
        Msg::Key(Event::KeyPressed { key, .. }) => {
            let n = shown(s).len();
            match key {
                Key::Named(Named::Escape) => sys::quit("emoji"),
                Key::Named(Named::Enter) => pick(s, s.selected),
                Key::Named(Named::ArrowRight) => s.selected = (s.selected + 1).min(n.saturating_sub(1)),
                Key::Named(Named::ArrowLeft) => s.selected = s.selected.saturating_sub(1),
                Key::Named(Named::ArrowDown) => s.selected = (s.selected + COLS).min(n.saturating_sub(1)),
                Key::Named(Named::ArrowUp) => s.selected = s.selected.saturating_sub(COLS),
                Key::Named(Named::Tab) => {
                    // Next tab.
                    s.query.clear();
                    s.selected = 0;
                    s.tab = match s.tab {
                        Tab::Recent => Tab::Group(0),
                        Tab::Group(i) if i + 1 < GROUPS.len() => Tab::Group(i + 1),
                        Tab::Group(_) => Tab::Recent,
                    };
                }
                _ => {}
            }
        }
        _ => {}
    }
    Task::none()
}

const CLOCK: &str = "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18zM12 7v5l3 2";

fn view(s: &Picker) -> Element<'_, Msg> {
    let p = s.p;
    let input = text_input("Search emoji", &s.query)
        .id(input_id())
        .on_input(Msg::Query)
        .size(17)
        .padding(0)
        .style(move |_, _| text_input::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: Border::default(),
            icon: p.muted,
            placeholder: p.muted,
            value: p.text,
            selection: p.accent,
        });
    let bar = container(row![icon(super::icon::SEARCH, p.muted, 18.0), input].spacing(12).align_y(Alignment::Center))
        .padding([12, 16])
        .style(super::card(p.s1, 22.0));

    let searching = !s.query.trim().is_empty();
    let tab_button = |content: Element<'static, Msg>, tab: Tab| {
        let on = !searching && s.tab == tab;
        button(container(content).center(30)).width(34).height(34).padding(0).style(super::pill(p, on, Color::TRANSPARENT, 17.0)).on_press(Msg::Tab(tab))
    };
    let mut tabs = row![tab_button(icon(CLOCK, if !searching && s.tab == Tab::Recent { p.s1 } else { p.muted }, 16.0).into(), Tab::Recent)].spacing(3);
    for (i, (_, glyph, _)) in GROUPS.iter().enumerate() {
        tabs = tabs.push(tab_button(text(*glyph).size(17).font(EMOJI_FONT).into(), Tab::Group(i)));
    }

    let list = shown(s);
    let grid: Element<Msg> = if list.is_empty() {
        let msg = if searching { "No emoji found" } else { "Emoji you use show here" };
        container(text(msg).size(13).color(p.muted)).center_x(Length::Fill).padding(30).into()
    } else {
        let rows = list.chunks(COLS).enumerate().map(|(r, chunk)| {
            row(chunk.iter().enumerate().map(|(c, e)| {
                let i = r * COLS + c;
                let on = i == s.selected;
                let b = button(container(text(e.as_str()).size(24).font(EMOJI_FONT)).center(Length::Fill))
                    .width(44)
                    .height(44)
                    .padding(0)
                    .style(move |_, st| button::Style {
                        background: Some(Background::Color(match (on, st) {
                            (true, _) => Color { a: 0.35, ..p.accent },
                            (false, button::Status::Hovered) => p.s2,
                            _ => Color::TRANSPARENT,
                        })),
                        border: Border { radius: 12.0.into(), ..Border::default() },
                        ..button::Style::default()
                    })
                    .on_press(Msg::Pick(i));
                mouse_area(b).on_enter(Msg::Hover(i)).into()
            }))
            .spacing(2)
            .into()
        });
        scrollable(column(rows).spacing(2).padding(iced::Padding { right: 10.0, ..Default::default() })).height(Length::Fill).into()
    };

    let title = if searching {
        "Results"
    } else {
        match s.tab {
            Tab::Recent => "Recent",
            Tab::Group(i) => GROUPS[i].2,
        }
    };
    let hint = list.get(s.selected).map(|e| e.name().to_string()).unwrap_or_default();
    let footer = row![text(title).size(12).color(p.muted), Space::new().width(Length::Fill), text(hint).size(12).color(p.text)].align_y(Alignment::Center);

    container(column![bar, tabs, container(grid).height(Length::Fill), footer].spacing(10))
        .padding(14)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(super::panel_style(p, 30.0))
        .into()
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let p = Palette::from_config(&Config::load());
    let boot = move || {
        let recent = load_recent();
        let tab = if recent.is_empty() { Tab::Group(0) } else { Tab::Recent };
        let s = Picker { p, query: String::new(), tab, recent, selected: 0 };
        (s, iced::widget::operation::focus(input_id()))
    };
    iced_layershell::application(boot, || "advina-emoji".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(|_| {
            iced::event::listen_with(|e, _, _| match e {
                iced::Event::Keyboard(k) => Some(Msg::Key(k)),
                _ => None,
            })
        })
        .settings(popup_settings(Anchor::Top, (460, 470), (110, 0, 0, 0), KeyboardInteractivity::Exclusive))
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_emoji_by_name_and_shortcode() {
        let hits = search("thumbs up", 10);
        assert!(hits.iter().any(|e| e.as_str() == "👍"));
        let hits = search("heart", 50);
        assert_eq!(hits[0].as_str(), "❤️");
        assert!(search("   ", 10).is_empty());
        assert!(search("zzzqqq", 10).is_empty());
    }

    #[test]
    fn recent_keeps_newest_first_once() {
        let mut r = vec!["😀".to_string(), "👍".to_string()];
        remember(&mut r, "👍");
        assert_eq!(r, vec!["👍", "😀"]);
        for _ in 0..40 {
            remember(&mut r, "🎉");
        }
        assert_eq!(r[0], "🎉");
        assert_eq!(r.len(), 3);
    }
}
