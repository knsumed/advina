//! First start: a short welcome over the desktop that sets up the essentials
//! (keyboard, colours, wallpaper, panel) and shows the shortcuts. Every
//! choice applies live, so the desktop changes behind the card as you go.
//!
//! The compositor starts `advina welcome --first-run` at login; it only
//! shows itself until it has been finished once. Settings > About can show
//! it again.

use super::settings::{bar_slider, segmented, swatch, Val, ACCENTS, LAYOUTS, SURFACES};
use super::{logo, pill};
use crate::sys;
use crate::theme::{accent_hex, hex, surfaces, Config, Palette};
use iced::widget::{button, column, container, image, row, stack, text, Space};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Font, Length, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;
use std::path::PathBuf;

const NAME: &str = "welcome";
const STEPS: usize = 7;
/// The screens step comes right after the greeting, like KDE's first start.
const SCREENS_STEP: usize = 1;

/// Written when the welcome has been completed.
fn done_marker() -> PathBuf {
    Config::path().with_file_name("welcome-done")
}

struct Welcome {
    step: usize,
    cfg: Config,
    p: Palette,
    thumbs: Vec<(String, String, image::Handle)>,
    opacity: u8,
    screens: super::screens::Screens,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Next,
    Back,
    Finish,
    Set(&'static str, Val),
    Opacity(u8),
    Screens(super::screens::DMsg),
    Key(iced::keyboard::Event),
}

impl Welcome {
    fn new() -> Self {
        let cfg = Config::load();
        let thumbs = advina_wallpaper::list()
            .into_iter()
            .take(advina_wallpaper::SHIPPED.len())
            .filter_map(|w| {
                let pic = advina_wallpaper::render(&w, 176, 110)?;
                Some((w.id, w.name, image::Handle::from_rgba(pic.width, pic.height, pic.rgba)))
            })
            .collect();
        Welcome { step: 0, p: Palette::from_config(&cfg), opacity: cfg.panel_opacity.min(100), cfg, thumbs, screens: super::screens::Screens::load() }
    }

    fn set(&mut self, key: &str, v: Val) {
        Config::set(key, v);
        self.cfg = Config::load();
        self.p = Palette::from_config(&self.cfg);
    }
}

fn finish() -> ! {
    if let Some(dir) = done_marker().parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(done_marker(), "");
    sys::quit(NAME)
}

fn update(s: &mut Welcome, m: Msg) -> Task<Msg> {
    match m {
        Msg::Next if s.step + 1 < STEPS => {
            // Moving on keeps screen settings waiting to be confirmed.
            if s.screens.confirming() {
                s.screens.update(super::screens::DMsg::Keep);
            }
            s.step += 1;
        }
        Msg::Screens(d) => s.screens.update(d),
        Msg::Next | Msg::Finish => finish(),
        Msg::Back => s.step = s.step.saturating_sub(1),
        Msg::Set(k, v) => s.set(k, v),
        Msg::Opacity(v) => {
            s.opacity = v;
            s.set("panel_opacity", Val::Int(v as i64));
        }
        Msg::Key(iced::keyboard::Event::KeyPressed { key: iced::keyboard::Key::Named(k), .. }) => {
            use iced::keyboard::key::Named;
            match k {
                Named::Enter | Named::ArrowRight => return update(s, Msg::Next),
                Named::ArrowLeft => return update(s, Msg::Back),
                Named::Escape => finish(),
                _ => {}
            }
        }
        _ => {}
    }
    Task::none()
}

fn heading<'a>(p: Palette, title: &'a str, sub: &'a str) -> Element<'a, Msg> {
    column![
        text(title).size(30).font(Font { weight: iced::font::Weight::Bold, ..Font::default() }).color(p.text),
        text(sub).size(15).color(p.muted),
    ]
    .spacing(6)
    .align_x(Alignment::Center)
    .into()
}

fn page(s: &Welcome) -> Element<'_, Msg> {
    let p = s.p;
    if s.step == SCREENS_STEP {
        return column![
            heading(p, "Screens", "Resolution, scale and where each screen sits. Drag the screens to match your desk."),
            iced::widget::scrollable(container(s.screens.view(p).map(Msg::Screens)).padding(iced::Padding { right: 14.0, ..iced::Padding::ZERO })).height(Length::Fill),
        ]
        .spacing(18)
        .into();
    }
    let step = if s.step > SCREENS_STEP { s.step - 1 } else { s.step };
    match step {
        0 => column![
            logo(150.0, p.accent),
            heading(p, "Welcome to advina", "Your desktop, made from scratch. Let's set up a few things — it takes a minute."),
        ]
        .spacing(26)
        .align_x(Alignment::Center)
        .into(),
        1 => {
            let current = s.cfg.keyboard_layout.clone();
            let mut grid = column![].spacing(8).align_x(Alignment::Center);
            for chunk in LAYOUTS.chunks(8) {
                grid = grid.push(row(chunk.iter().map(|&l| {
                    let on = l == current;
                    button(text(l.to_uppercase()).size(14).align_x(Alignment::Center).width(Length::Fill))
                        .width(64)
                        .padding([10, 0])
                        .style(pill(p, on, p.s2, 18.0))
                        .on_press(Msg::Set("keyboard_layout", Val::Str(l.into())))
                        .into()
                }))
                .spacing(8));
            }
            column![heading(p, "Keyboard", "Pick your keyboard layout. Try typing anywhere: it applies right away."), grid]
                .spacing(28)
                .align_x(Alignment::Center)
                .into()
        }
        2 => column![
            heading(p, "Colours", "An accent for buttons and borders, a background for panels and title bars."),
            row(ACCENTS.iter().map(|&(id, label)| swatch(p, hex(&accent_hex(id)), s.cfg.accent == id, label, Msg::Set("accent", Val::Str(id.into()))))).spacing(6),
            row(SURFACES.iter().map(|&(id, label)| swatch(p, hex(&surfaces(id)[2]), s.cfg.background == id, label, Msg::Set("background", Val::Str(id.into()))))).spacing(6),
        ]
        .spacing(24)
        .align_x(Alignment::Center)
        .into(),
        3 => {
            let current = advina_wallpaper::find(&s.cfg.wallpaper).id;
            let cards: Vec<Element<Msg>> = s
                .thumbs
                .iter()
                .map(|(id, name, handle)| {
                    let on = *id == current;
                    let pic = image(handle.clone()).content_fit(ContentFit::Cover).width(112).height(70).border_radius(12.0);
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
            let mut grid = column![].spacing(10).align_x(Alignment::Center);
            let mut it = cards.into_iter().peekable();
            while it.peek().is_some() {
                grid = grid.push(row(it.by_ref().take(5)).spacing(10));
            }
            column![heading(p, "Wallpaper", "More later: right-click the desktop, then Wallpaper."), grid].spacing(24).align_x(Alignment::Center).into()
        }
        4 => column![
            heading(p, "Panel", "Where the bar sits, and how much of the wallpaper shows through it."),
            segmented(p, &[("top", "Top"), ("bottom", "Bottom")], &s.cfg.bar_position, |v| Msg::Set("bar_position", Val::Str(v.into()))),
            column![
                text(format!("Transparency · {}% opaque", s.opacity)).size(13).color(p.muted),
                bar_slider(p, 0..=100u8, s.opacity, Msg::Opacity).width(320),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        ]
        .spacing(26)
        .align_x(Alignment::Center)
        .into(),
        _ => {
            let keys = [
                ("Super", "Search apps"),
                ("Super + 1…4", "Workspaces"),
                ("Super + Q", "Close a window"),
                ("Alt + Tab", "Switch apps"),
                ("Super + H", "Settings"),
                ("Super + Return", "Terminal"),
            ];
            let grid = column(keys.iter().map(|&(k, what)| {
                row![
                    container(text(k).size(13)).padding([6, 12]).width(150).style(super::card(p.s2, 12.0)),
                    text(what).size(14).color(p.text),
                ]
                .spacing(16)
                .align_y(Alignment::Center)
                .into()
            }))
            .spacing(10);
            column![heading(p, "You're all set", "A few shortcuts to remember. Everything else lives in Settings."), grid]
                .spacing(26)
                .align_x(Alignment::Center)
                .into()
        }
    }
}

fn view(s: &Welcome) -> Element<'_, Msg> {
    let p = s.p;
    let dots = row((0..STEPS).map(|i| {
        let on = i == s.step;
        container(Space::new().width(if on { 22 } else { 8 }).height(8)).style(super::card(if on { p.accent } else { p.s3 }, 4.0)).into()
    }))
    .spacing(6)
    .align_y(Alignment::Center);
    let last = s.step + 1 == STEPS;
    let back: Element<Msg> = if s.step > 0 {
        button(text("Back").size(14)).padding([10, 20]).style(pill(p, false, p.s2, 20.0)).on_press(Msg::Back).into()
    } else {
        button(text("Skip").size(14)).padding([10, 20]).style(pill(p, false, Color::TRANSPARENT, 20.0)).on_press(Msg::Finish).into()
    };
    let next = button(text(if last { "Start using advina" } else if s.step == 0 { "Let's go" } else { "Next" }).size(14))
        .padding([10, 22])
        .style(pill(p, true, p.s2, 20.0))
        .on_press(Msg::Next);
    let footer = row![back, Space::new().width(Length::Fill), dots, Space::new().width(Length::Fill), next].align_y(Alignment::Center);

    let card = container(
        column![container(page(s)).center_x(Length::Fill).center_y(Length::Fill), footer].spacing(20),
    )
    .padding(32)
    .width(760)
    .height(540)
    .style(super::dialog_style(p, 34.0));

    let dim = container(Space::new().width(Length::Fill).height(Length::Fill)).style(super::card(Color { a: 0.35, ..Color::BLACK }, 0.0));
    stack![dim, container(card).center(Length::Fill)].into()
}

pub fn run(first_run: bool) -> Result<(), iced_layershell::Error> {
    if first_run && done_marker().exists() {
        return Ok(());
    }
    let mut settings = super::popup_settings(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 0), (0, 0, 0, 0), KeyboardInteractivity::Exclusive);
    settings.layer_settings.size = None;
    settings.layer_settings.layer = iced_layershell::reexport::Layer::Top;
    iced_layershell::application(Welcome::new, || "advina-welcome".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(|s: &Welcome| {
            let keys = iced::event::listen_with(|e, _, _| match e {
                iced::Event::Keyboard(k) => Some(Msg::Key(k)),
                _ => None,
            });
            if s.screens.confirming() {
                iced::Subscription::batch([keys, iced::time::every(std::time::Duration::from_secs(1)).map(|_| Msg::Screens(super::screens::DMsg::Tick))])
            } else {
                keys
            }
        })
        .settings(settings)
        .run()
}
