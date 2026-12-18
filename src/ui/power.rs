//! Power menu: Sleep, Restart, Shut down, plus Lock and Log out.

use super::{pill, popup_settings};
use crate::sys;
use crate::theme::{Config, Palette};
use iced::widget::{button, column, container, text};
use iced::{Element, Length, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;

struct Power {
    p: Palette,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Do(&'static str),
    Key(iced::keyboard::Event),
}

fn update(_: &mut Power, m: Msg) -> Task<Msg> {
    match m {
        Msg::Do(a) => {
            sys::power_action(a);
            sys::quit("power")
        }
        Msg::Key(e) if super::escape_closes(&e) => sys::quit("power"),
        _ => Task::none(),
    }
}

fn view(s: &Power) -> Element<'_, Msg> {
    let p = s.p;
    let item = |label: &'static str, action: &'static str, strong: bool| {
        button(text(label).size(15))
            .width(Length::Fill)
            .padding([12, 16])
            .style(pill(p, strong, p.s1, 22.0))
            .on_press(Msg::Do(action))
    };
    container(
        column![
            item("Lock", "lock", false),
            item("Log out", "logout", false),
            item("Sleep", "sleep", false),
            item("Restart", "restart", false),
            item("Shut down", "shutdown", true),
        ]
        .spacing(6),
    )
    .padding(10)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(super::panel_style(p, 28.0))
    .into()
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let p = Palette::from_config(&Config::load());
    iced_layershell::application(move || Power { p }, || "advina-power".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(|_| iced::keyboard::listen().map(Msg::Key))
        .settings(popup_settings(Anchor::Top | Anchor::Right, (220, 290), (12, 12, 0, 0), KeyboardInteractivity::OnDemand))
        .run()
}
