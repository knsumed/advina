//! The right-click menu of a tray icon. The bar starts it as
//! `advina tray-menu BUS/PATH MENU_PATH X Y`; the entries come from the app
//! over dbusmenu. It covers the screen invisibly, so a click anywhere else
//! closes it.

use super::panel_style;
use crate::sys;
use crate::theme::{Config, Palette};
use crate::tray::{self, Entry};
use iced::futures::executor::block_on;
use iced::widget::{button, column, container, row, scrollable, text, Space};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;

const NAME: &str = "tray-menu";
const WIDTH: f32 = 250.0;
const CHECK: &str = "M5 12l5 5 9-10";

/// An entry to draw, with how deep it sits in submenus.
#[derive(Debug, Clone)]
struct Row {
    e: Entry,
    depth: u16,
}

fn flatten(list: &[Entry], depth: u16, out: &mut Vec<Row>) {
    for e in list {
        // A submenu's own line is a heading: its entries follow, indented.
        let heading = !e.children.is_empty();
        out.push(Row { e: Entry { children: vec![], enabled: e.enabled && !heading, check: if heading { None } else { e.check }, ..e.clone() }, depth });
        if !e.children.is_empty() {
            flatten(&e.children, depth + 1, out);
        }
    }
}

/// Section titles of the network applet's wired part (nm-applet), in the
/// languages advina is used in. That part is left out of its menu.
const WIRED: [&str; 7] = ["Ethernet Network", "Ethernet Networks", "Wired Network", "Wired Networks", "Réseau filaire", "Réseaux filaires", "Réseau Ethernet"];

/// Drop each wired section: its title and the entries up to the next separator.
fn without_wired(rows: Vec<Row>) -> Vec<Row> {
    let mut out = Vec::with_capacity(rows.len());
    let mut skipping = false;
    for r in rows {
        if r.depth == 0 && WIRED.contains(&r.e.label.trim()) {
            skipping = true;
            continue;
        }
        if skipping {
            if r.e.separator && r.depth == 0 {
                skipping = false;
            }
            continue;
        }
        out.push(r);
    }
    out
}

struct Menu {
    p: Palette,
    at: (f32, f32),
    rows: Vec<Row>,
    conn: Option<zbus::Connection>,
    bus: String,
    path: String,
}

impl Menu {
    fn height(&self) -> f32 {
        let h: f32 = self.rows.iter().map(|r| if r.e.separator { 9.0 } else { 38.0 }).sum();
        (h + 16.0).max(54.0)
    }
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Pick(i32),
    Close,
    Key(iced::keyboard::Event),
}

fn update(s: &mut Menu, m: Msg) -> Task<Msg> {
    match m {
        Msg::Pick(id) => {
            if let Some(c) = &s.conn {
                block_on(tray::click(c, &s.bus, &s.path, id));
            }
            sys::quit(NAME)
        }
        Msg::Close => sys::quit(NAME),
        Msg::Key(e) if super::escape_closes(&e) => sys::quit(NAME),
        _ => Task::none(),
    }
}

fn menu(s: &Menu) -> Element<'_, Msg> {
    let p = s.p;
    let items = s.rows.iter().map(|r| -> Element<Msg> {
        if r.e.separator {
            let line = container(Space::new().width(Length::Fill).height(1))
                .style(move |_| container::Style { background: Some(Background::Color(p.s3)), ..container::Style::default() });
            return container(line).padding([4, 14]).into();
        }
        let header = !r.e.enabled && r.e.check.is_none();
        let color = if r.e.enabled { p.text } else { p.muted };
        let mark: Element<Msg> = match r.e.check {
            Some(true) => super::icon(CHECK, p.accent, 15.0).into(),
            Some(false) => Space::new().width(15).into(),
            None => Space::new().width(0).into(),
        };
        let label = row![mark, text(r.e.label.clone()).size(14).color(color)].spacing(10).align_y(Alignment::Center);
        let mut b = button(label)
            .width(Length::Fill)
            .padding(Padding { top: 9.0, bottom: 9.0, left: 14.0 + r.depth as f32 * 14.0, right: 14.0 })
            .style(move |_, status| button::Style {
                background: Some(Background::Color(if status == button::Status::Hovered && !header { p.s1 } else { Color::TRANSPARENT })),
                text_color: color,
                border: Border { radius: 19.0.into(), ..Border::default() },
                ..button::Style::default()
            });
        if r.e.enabled {
            b = b.on_press(Msg::Pick(r.e.id));
        }
        b.into()
    });
    let list: Element<Msg> = if s.rows.is_empty() {
        container(text("No menu").size(14).color(p.muted)).padding([10, 14]).into()
    } else {
        scrollable(column(items).spacing(0)).into()
    };
    container(list).padding(8).width(WIDTH).max_height(600).style(panel_style(p, 24.0)).into()
}

fn view(s: &Menu) -> Element<'_, Msg> {
    let (at, h) = (s.at, s.height().min(600.0));
    let placed = iced::widget::responsive(move |size| {
        // Next to the click, on screen.
        let x = (at.0 - WIDTH / 2.0).min(size.width - WIDTH - 8.0).max(8.0);
        let y = at.1.min(size.height - h - 8.0).max(8.0);
        container(menu(s)).padding(Padding { top: y, left: x, right: 0.0, bottom: 0.0 }).into()
    });
    let backdrop = button(Space::new().width(Length::Fill).height(Length::Fill))
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(Msg::Close);
    iced::widget::stack![backdrop, placed].into()
}

pub fn run(args: &[String]) -> Result<(), iced_layershell::Error> {
    let p = Palette::from_config(&Config::load());
    let key = args.first().cloned().unwrap_or_default();
    let path = args.get(1).cloned().unwrap_or_default();
    let num = |i: usize| args.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(40.0);
    let at = (num(2), num(3));
    let (bus, _) = tray::split(&key);
    let conn = block_on(zbus::Connection::session()).ok();
    let mut rows = Vec::new();
    if let Some(c) = &conn {
        flatten(&block_on(tray::menu(c, &bus, &path)), 0, &mut rows);
    }
    let mut rows = without_wired(rows);
    // Drop separators at the ends and doubled ones.
    rows.dedup_by(|a, b| a.e.separator && b.e.separator);
    while rows.first().is_some_and(|r| r.e.separator) {
        rows.remove(0);
    }
    while rows.last().is_some_and(|r| r.e.separator) {
        rows.pop();
    }
    let mut settings = super::popup_settings(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 0), (0, 0, 0, 0), KeyboardInteractivity::OnDemand);
    settings.layer_settings.size = None;
    iced_layershell::application(
        move || Menu { p, at, rows: rows.clone(), conn: conn.clone(), bus: bus.clone(), path: path.clone() },
        || "advina-tray-menu".to_string(),
        update,
        view,
    )
    .style(super::transparent_bg)
    .subscription(|_| iced::keyboard::listen().map(Msg::Key))
    .settings(settings)
    .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(label: &str, sep: bool) -> Row {
        Row { e: Entry { id: 0, label: label.into(), enabled: true, separator: sep, check: None, children: vec![] }, depth: 0 }
    }

    #[test]
    fn wired_section_dropped() {
        let rows = vec![
            row("Ethernet Network", false),
            row("Wired connection 1", false),
            row("Disconnect", false),
            row("", true),
            row("Wi-Fi Networks", false),
            row("Livebox-5DD6", false),
        ];
        let labels: Vec<String> = without_wired(rows).into_iter().map(|r| r.e.label).collect();
        assert_eq!(labels, vec!["Wi-Fi Networks", "Livebox-5DD6"]);
    }
}
