//! "Share what?" picker for screen sharing (Discord, browsers, OBS).
//! xdg-desktop-portal-wlr runs `advina share-picker` with one choice per
//! line on stdin ("Monitor: NAME DESC" or "Window: TITLE (ID)"); we print
//! the chosen line back. Closing without a choice cancels the share.

use super::{icon, popup_settings};
use crate::theme::{Config, Palette};
use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;
use std::io::{BufRead, Write};

const WIDTH: u32 = 460;
const SCREEN: &str = "M3 4h18v12H3zM8 20h8M12 16v4";
const WINDOW: &str = "M3 5h18v14H3zM3 9h18";

/// What a line offers: (is a whole screen, main text, small text).
fn describe(line: &str) -> (bool, String, String) {
    if let Some(rest) = line.strip_prefix("Monitor: ") {
        let (name, desc) = rest.split_once(' ').unwrap_or((rest, ""));
        return (true, "Whole screen".into(), if desc.is_empty() { name.into() } else { format!("{name} · {desc}") });
    }
    let rest = line.strip_prefix("Window: ").unwrap_or(line);
    // "TITLE (ID)": the id is meaningless to people.
    let title = match rest.rsplit_once(" (") {
        Some((t, id)) if id.ends_with(')') => t,
        _ => rest,
    };
    (false, if title.is_empty() { "Untitled window".into() } else { title.into() }, "Window".into())
}

struct Picker {
    p: Palette,
    lines: Vec<String>,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Pick(usize),
    Key(iced::keyboard::Event),
}

fn update(s: &mut Picker, m: Msg) -> Task<Msg> {
    match m {
        Msg::Pick(i) => {
            let mut out = std::io::stdout();
            let _ = writeln!(out, "{}", s.lines[i]);
            let _ = out.flush();
            std::process::exit(0)
        }
        // No choice: the portal cancels the share.
        Msg::Key(e) if super::escape_closes(&e) => std::process::exit(1),
        _ => Task::none(),
    }
}

fn view(s: &Picker) -> Element<'_, Msg> {
    let p = s.p;
    let items = s.lines.iter().enumerate().map(|(i, l)| -> Element<Msg> {
        let (screen, main, small) = describe(l);
        let label = row![
            icon(if screen { SCREEN } else { WINDOW }, p.accent, 20.0),
            column![text(main).size(14).color(p.text), text(small).size(12).color(p.muted)].spacing(2),
        ]
        .spacing(14)
        .align_y(Alignment::Center);
        button(label)
            .width(Length::Fill)
            .padding([10, 14])
            .on_press(Msg::Pick(i))
            .style(move |_, status| button::Style {
                background: Some(Background::Color(if status == button::Status::Hovered { p.s1 } else { Color::TRANSPARENT })),
                text_color: p.text,
                border: Border { radius: 18.0.into(), ..Border::default() },
                ..button::Style::default()
            })
            .into()
    });
    let body = column![
        text("Share your screen").size(18).color(p.text),
        text("Pick what the app will see · Esc to cancel").size(12).color(p.muted),
        scrollable(column(items).spacing(2)).height(Length::Fill),
    ]
    .spacing(10);
    container(body).padding(18).width(Length::Fill).height(Length::Fill).style(super::styled_panel(p, 28.0, super::popup_alpha().max(0.94), false)).into()
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let lines: Vec<String> = std::io::stdin().lock().lines().map_while(Result::ok).filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        std::process::exit(1);
    }
    let p = Palette::from_config(&Config::load());
    let height = (100 + lines.len() as u32 * 62).min(520);
    iced_layershell::application(move || Picker { p, lines: lines.clone() }, || "advina-share-picker".to_string(), update, view)
        .style(super::transparent_bg)
        .subscription(|_| iced::keyboard::listen().map(Msg::Key))
        .settings(popup_settings(Anchor::empty(), (WIDTH, height), (0, 0, 0, 0), KeyboardInteractivity::Exclusive))
        .run()
}

#[cfg(test)]
mod tests {
    use super::describe;

    #[test]
    fn lines_described() {
        assert_eq!(describe("Monitor: eDP-1 BOE 0x0BCA"), (true, "Whole screen".into(), "eDP-1 · BOE 0x0BCA".into()));
        assert_eq!(describe("Window: Discord (a1B2)"), (false, "Discord".into(), "Window".into()));
        assert_eq!(describe("Window: f (x) (zz)"), (false, "f (x)".into(), "Window".into()));
    }
}
