//! Wallpaper picker, as in the mockup: the screen dims, a toolbar shows the
//! name, favourite, shuffle and colour filters, and the pictures sit in a
//! carousel with the current one large in the middle. Choosing a picture
//! applies it straight away; scroll or the arrow keys browse, Esc closes.

use super::{icon, icon_filled, pill};
use crate::sys;
use crate::theme::{hex, Config, Palette};
use advina_wallpaper::{Source, Wallpaper, TAGS};
use iced::widget::{button, column, container, image, mouse_area, responsive, row, stack, text, Space};
use iced::{mouse, Alignment, Background, Border, Color, ContentFit, Element, Length, Padding, Subscription, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;
use std::time::Duration;

const NAME: &str = "wallpapers";
const THUMB: (u32, u32) = (560, 340);
const STAR: &str = "M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9z";
const SHUFFLE: &str = "M16 4h4v4M4 20L20 4M20 16v4h-4M15 15l5 5M4 4l5 5";
const PLUS: &str = "M12 5v14M5 12h14";
const CLOSE: &str = "M6 6l12 12M18 6L6 18";

struct Picker {
    p: Palette,
    all: Vec<Wallpaper>,
    thumbs: Vec<Option<image::Handle>>,
    filter: &'static str,
    /// The applied wallpaper.
    current: String,
    favs: Vec<String>,
    /// Carousel position, eased towards the selected card.
    pos: f32,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Pick(String),
    Step(i32),
    Filter(&'static str),
    Fav,
    Shuffle,
    /// Add a picture of your own (closes the picker while you choose).
    Add,
    Close,
    Frame,
    Thumb(usize, Option<(image::Handle, &'static str)>),
    Key(iced::keyboard::Event),
    Ignore,
}

impl Picker {
    fn visible(&self) -> Vec<usize> {
        (0..self.all.len()).filter(|&i| self.filter == "all" || self.all[i].tag == self.filter).collect()
    }

    /// Index of the current wallpaper among the visible ones.
    fn selected(&self) -> usize {
        self.visible().iter().position(|&i| self.all[i].id == self.current).unwrap_or(0)
    }

    fn apply(&mut self, id: String) {
        if id != self.current {
            Config::set("wallpaper", id.as_str());
            self.current = id;
        }
    }

    fn current_name(&self) -> String {
        self.all.iter().find(|w| w.id == self.current).map(|w| w.name.clone()).unwrap_or_default()
    }
}

fn thumb(w: &Wallpaper) -> Option<(image::Handle, &'static str)> {
    let pic = advina_wallpaper::render(w, THUMB.0, THUMB.1)?;
    let tag = pic.tag();
    Some((image::Handle::from_rgba(pic.width, pic.height, pic.rgba), tag))
}

fn new() -> (Picker, Task<Msg>) {
    let cfg = Config::load();
    let all = advina_wallpaper::list();
    let current = advina_wallpaper::find(&cfg.wallpaper).id;
    // Built-ins are quick to draw; pictures load in the background.
    let mut thumbs = Vec::with_capacity(all.len());
    let mut tasks = Vec::new();
    for (i, w) in all.iter().enumerate() {
        match w.source {
            Source::Plain(_) => thumbs.push(thumb(w).map(|t| t.0)),
            Source::File(_) => {
                thumbs.push(None);
                let w = w.clone();
                tasks.push(Task::perform(async move { thumb(&w) }, move |t| Msg::Thumb(i, t)));
            }
        }
    }
    let mut picker = Picker { p: Palette::from_config(&cfg), all, thumbs, filter: "all", current, favs: cfg.favorite_wallpapers, pos: 0.0 };
    picker.pos = picker.selected() as f32;
    (picker, Task::batch(tasks))
}

fn update(s: &mut Picker, m: Msg) -> Task<Msg> {
    match m {
        Msg::Pick(id) => s.apply(id),
        Msg::Step(d) => {
            let vis = s.visible();
            if !vis.is_empty() {
                let i = (s.selected() as i32 + d).clamp(0, vis.len() as i32 - 1) as usize;
                s.apply(s.all[vis[i]].id.clone());
            }
        }
        Msg::Filter(tag) => {
            s.filter = tag;
            // Keep showing something from the chosen colour.
            let vis = s.visible();
            if let Some(&first) = vis.first() {
                if !vis.iter().any(|&i| s.all[i].id == s.current) {
                    s.apply(s.all[first].id.clone());
                }
            }
            s.pos = s.selected() as f32;
        }
        Msg::Fav => {
            if let Some(i) = s.favs.iter().position(|f| *f == s.current) {
                s.favs.remove(i);
            } else {
                s.favs.push(s.current.clone());
            }
            Config::set("favorite_wallpapers", s.favs.iter().collect::<toml_edit::Array>());
        }
        Msg::Shuffle => {
            let vis: Vec<usize> = s.visible().into_iter().filter(|&i| s.all[i].id != s.current).collect();
            if !vis.is_empty() {
                let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
                s.apply(s.all[vis[n as usize % vis.len()]].id.clone());
            }
        }
        Msg::Add => {
            sys::spawn(&sys::self_exe(), &["add-wallpaper"]);
            sys::quit(NAME);
        }
        Msg::Close => sys::quit(NAME),
        Msg::Frame => {
            let target = s.selected() as f32;
            let d = target - s.pos;
            s.pos = if d.abs() < 0.002 { target } else { s.pos + d * 0.22 };
        }
        Msg::Thumb(i, t) => {
            if let Some((handle, tag)) = t {
                s.thumbs[i] = Some(handle);
                if s.all[i].tag.is_empty() {
                    s.all[i].tag = tag.to_string();
                }
            }
        }
        Msg::Key(iced::keyboard::Event::KeyPressed { key: iced::keyboard::Key::Named(k), .. }) => {
            use iced::keyboard::key::Named;
            match k {
                Named::Escape | Named::Enter => sys::quit(NAME),
                Named::ArrowRight | Named::ArrowDown => return update(s, Msg::Step(1)),
                Named::ArrowLeft | Named::ArrowUp => return update(s, Msg::Step(-1)),
                _ => {}
            }
        }
        _ => {}
    }
    Task::none()
}

/// Card size and left edge for a card `d` places from the middle (fractional
/// while the carousel moves), relative to the screen centre `cx`.
fn card_geometry(d: f32, cx: f32) -> (f32, f32, f32) {
    let a = d.abs();
    let side_h = |a: f32| (300.0 - a * 24.0).max(200.0);
    if a < 1.0 {
        let w = 560.0 - 448.0 * a;
        let h = 340.0 + (side_h(1.0) - 340.0) * a;
        let left = if d >= 0.0 { (cx - 280.0) + (572.0 * a) } else { (cx - 280.0) - (124.0 * a) };
        (w, h, left)
    } else if d > 0.0 {
        (112.0, side_h(a), cx + 292.0 + (a - 1.0) * 124.0)
    } else {
        (112.0, side_h(a), cx - 404.0 - (a - 1.0) * 124.0)
    }
}

fn round_button<'a>(content: Element<'a, Msg>, on: bool, p: Palette, msg: Msg) -> Element<'a, Msg> {
    button(container(content).center(36)).padding(0).width(36).height(36).style(pill(p, on, p.s1, 18.0)).on_press(msg).into()
}

fn view(s: &Picker) -> Element<'_, Msg> {
    let p = s.p;
    let is_fav = s.favs.contains(&s.current);

    // ---- toolbar
    let name = container(text(s.current_name()).size(14)).padding([9, 16]).style(super::card(p.s1, 18.0));
    let dots = row(TAGS.iter().map(|&(tag, _label, color)| {
        let on = s.filter == tag;
        let swatch: Element<Msg> = if tag == "all" {
            // A small rainbow for "all colours".
            row(["#C2584B", "#D9B26A", "#8FA58C", "#6C88A8", "#8E6CB8"].iter().map(|c| {
                container(Space::new().width(4.4).height(22)).style(super::card(hex(c), 0.0)).into()
            }))
            .into()
        } else {
            Space::new().width(22).height(22).into()
        };
        let dot = container(swatch).width(22).height(22).clip(true).style(super::card(hex(color), 11.0));
        button(container(dot).center(32))
            .padding(0)
            .width(32)
            .height(32)
            .style(move |_, _| button::Style {
                background: Some(Background::Color(if on { p.text } else { Color::TRANSPARENT })),
                border: Border { radius: 16.0.into(), ..Border::default() },
                ..button::Style::default()
            })
            .on_press(Msg::Filter(tag))
            .into()
    }))
    .spacing(4)
    .align_y(Alignment::Center);
    let sep = || container(Space::new().width(1).height(24)).style(super::card(p.s2, 0.0));
    let star_color = if is_fav { p.s1 } else { p.text };
    let toolbar = container(
        row![
            name,
            round_button(icon_filled(STAR, star_color, 16.0).into(), is_fav, p, Msg::Fav),
            round_button(icon(SHUFFLE, p.text, 16.0).into(), false, p, Msg::Shuffle),
            round_button(icon(PLUS, p.text, 16.0).into(), false, p, Msg::Add),
            sep(),
            dots,
            sep(),
            round_button(icon(CLOSE, p.text, 16.0).into(), false, p, Msg::Close),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding(6)
    .style(super::panel_style(p, 26.0));

    // ---- carousel
    let vis = s.visible();
    let pos = s.pos;
    let carousel = responsive(move |size| {
        let cx = size.width / 2.0;
        let mut order: Vec<(usize, usize, f32)> = vis.iter().enumerate().map(|(k, &i)| (k, i, k as f32 - pos)).collect();
        // Far cards first, so the middle one is drawn on top.
        order.sort_by(|a, b| b.2.abs().total_cmp(&a.2.abs()));
        let mut layers: Vec<Element<Msg>> = Vec::new();
        for (_, i, d) in order {
            let (w, h, left) = card_geometry(d, cx);
            if left + w < 0.0 || left > size.width {
                continue;
            }
            let wp = &s.all[i];
            let selected = wp.id == s.current;
            let ring = if selected { 4.0 } else { 0.0 };
            let picture: Element<Msg> = match &s.thumbs[i] {
                Some(handle) => image(handle.clone())
                    .content_fit(ContentFit::Cover)
                    .width(w - 2.0 * ring)
                    .height(h - 2.0 * ring)
                    .border_radius(20.0 - ring)
                    .into(),
                None => container(Space::new()).width(w - 2.0 * ring).height(h - 2.0 * ring).style(super::card(p.s1, 20.0 - ring)).into(),
            };
            let mut card = stack![picture];
            if s.favs.contains(&wp.id) {
                let badge = container(icon_filled(STAR, p.accent, 14.0)).center(28).style(super::card(p.panel_alpha(0.85), 14.0));
                card = card.push(container(badge).padding([12, 14]));
            }
            let framed = button(card)
                .padding(ring)
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(if selected { p.accent } else { p.s1 })),
                    border: Border { radius: 20.0.into(), ..Border::default() },
                    shadow: iced::Shadow {
                        color: Color { a: if selected { 0.45 } else { 0.3 }, ..Color::BLACK },
                        offset: iced::Vector::new(0.0, if selected { 24.0 } else { 12.0 }),
                        blur_radius: if selected { 60.0 } else { 30.0 },
                    },
                    ..button::Style::default()
                })
                .on_press(Msg::Pick(wp.id.clone()));
            let top = (size.height - h) / 2.0;
            layers.push(container(framed).padding(Padding { top, left: left.max(0.0), right: 0.0, bottom: 0.0 }).into());
        }
        stack(layers).width(Length::Fill).height(Length::Fill).into()
    });
    let carousel = mouse_area(container(carousel).width(Length::Fill).height(400)).on_scroll(|delta| {
        let v = match delta {
            mouse::ScrollDelta::Lines { x, y } => if y.abs() > x.abs() { y } else { -x },
            mouse::ScrollDelta::Pixels { x, y } => if y.abs() > x.abs() { y } else { -x },
        };
        if v < 0.0 {
            Msg::Step(1)
        } else if v > 0.0 {
            Msg::Step(-1)
        } else {
            Msg::Ignore
        }
    });

    let hint = text("Click a wallpaper to apply it · + adds your own · scroll to browse · Esc to close").size(14).color(p.text);
    let content = column![
        Space::new().height(Length::FillPortion(1)),
        container(toolbar).center_x(Length::Fill),
        Space::new().height(36),
        carousel,
        Space::new().height(28),
        container(hint).center_x(Length::Fill),
        Space::new().height(Length::FillPortion(2)),
    ];

    // Clicking the dimmed backdrop closes the picker.
    let backdrop = button(Space::new().width(Length::Fill).height(Length::Fill))
        .padding(0)
        .style(|_, _| button::Style { background: Some(Background::Color(Color::from_rgba8(20, 16, 14, 0.3))), ..button::Style::default() })
        .on_press(Msg::Close);
    stack![backdrop, content].into()
}

fn subscription(s: &Picker) -> Subscription<Msg> {
    let keys = iced::event::listen_with(|e, _, _| match e {
        iced::Event::Keyboard(k) => Some(Msg::Key(k)),
        _ => None,
    });
    if (s.pos - s.selected() as f32).abs() > 0.0 {
        Subscription::batch([keys, iced::time::every(Duration::from_millis(16)).map(|_| Msg::Frame)])
    } else {
        keys
    }
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let mut settings = super::popup_settings(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 0), (0, 0, 0, 0), KeyboardInteractivity::Exclusive);
    settings.layer_settings.size = None;
    iced_layershell::application(new, || "advina-wallpapers".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(subscription)
        .settings(settings)
        .run()
}

#[cfg(test)]
mod tests {
    use super::card_geometry;

    #[test]
    fn carousel_matches_mockup_and_is_continuous() {
        // Mockup at 1280 wide: centre card 360..920, neighbours at 932 and 236.
        assert_eq!(card_geometry(0.0, 640.0), (560.0, 340.0, 360.0));
        assert_eq!(card_geometry(1.0, 640.0).2, 932.0);
        assert_eq!(card_geometry(-1.0, 640.0).2, 236.0);
        assert_eq!(card_geometry(2.0, 640.0).2, 1056.0);
        for d in [0.999_f32, -0.999] {
            let (a, b) = (card_geometry(d, 640.0), card_geometry(d.signum(), 640.0));
            assert!((a.0 - b.0).abs() < 1.0 && (a.2 - b.2).abs() < 1.0);
        }
    }
}
