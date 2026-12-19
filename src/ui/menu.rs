//! Desktop right-click menu: Terminal, Wallpaper, Settings.
//! The compositor starts it as `advina menu X Y` with the click position.
//! It covers the screen invisibly, so a click anywhere else closes it.

use super::{icon, panel_style};
use crate::sys;
use crate::theme::{Config, Palette};
use iced::widget::{button, column, container, row, text, Space};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;

const NAME: &str = "menu";
const WIDTH: f32 = 220.0;
const HEIGHT: f32 = 160.0;
const TERMINAL: &str = "M4 17l6-5-6-5M12 19h8";
const PICTURE: &str = "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM3 16l5-5 4 4 3-3 6 6";

struct Menu {
    p: Palette,
    at: (f32, f32),
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Terminal,
    Wallpaper,
    Settings,
    Close,
    Key(iced::keyboard::Event),
}

fn update(_: &mut Menu, m: Msg) -> Task<Msg> {
    match m {
        Msg::Terminal => {
            sys::spawn_shell("${ADVINA_TERMINAL:-advina terminal}");
            sys::quit(NAME)
        }
        Msg::Wallpaper => {
            sys::release_instance(NAME);
            sys::open_popup("wallpapers");
            std::process::exit(0)
        }
        Msg::Settings => {
            sys::spawn(&sys::self_exe(), &["settings"]);
            sys::quit(NAME)
        }
        Msg::Close => sys::quit(NAME),
        Msg::Key(e) if super::escape_closes(&e) => sys::quit(NAME),
        _ => Task::none(),
    }
}

fn menu<'a>(p: Palette) -> Element<'a, Msg> {
    let item = |glyph: &'static str, label: &'static str, msg: Msg| {
        button(row![icon(glyph, p.text, 18.0), text(label).size(15)].spacing(12).align_y(Alignment::Center))
            .width(Length::Fill)
            .padding([11, 14])
            .style(move |_, status| button::Style {
                background: Some(Background::Color(if status == button::Status::Hovered { p.s1 } else { Color::TRANSPARENT })),
                text_color: p.text,
                border: Border { radius: 21.0.into(), ..Border::default() },
                ..button::Style::default()
            })
            .on_press(msg)
    };
    container(
        column![
            item(TERMINAL, "Terminal", Msg::Terminal),
            item(PICTURE, "Change wallpaper", Msg::Wallpaper),
            item(super::icon::SETTINGS, "Settings", Msg::Settings),
        ]
        .spacing(2),
    )
    .padding(8)
    .width(WIDTH)
    .style(panel_style(p, 26.0))
    .into()
}

fn view(s: &Menu) -> Element<'_, Msg> {
    let (p, at) = (s.p, s.at);
    let placed = iced::widget::responsive(move |size| {
        // Keep the menu on screen near the click.
        let x = at.0.min(size.width - WIDTH - 8.0).max(8.0);
        let y = at.1.min(size.height - HEIGHT - 8.0).max(8.0);
        container(menu(p)).padding(Padding { top: y, left: x, right: 0.0, bottom: 0.0 }).into()
    });

    let backdrop = button(Space::new().width(Length::Fill).height(Length::Fill))
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(Msg::Close);
    iced::widget::stack![backdrop, placed].into()
}

pub fn run(x: f32, y: f32) -> Result<(), iced_layershell::Error> {
    let p = Palette::from_config(&Config::load());
    let mut settings = super::popup_settings(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 0), (0, 0, 0, 0), KeyboardInteractivity::OnDemand);
    settings.layer_settings.size = None;
    iced_layershell::application(move || Menu { p, at: (x, y) }, || "advina-menu".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(|_| iced::keyboard::listen().map(Msg::Key))
        .settings(settings)
        .run()
}
