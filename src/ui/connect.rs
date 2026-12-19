//! The small windows that join a Wi-Fi network or a Bluetooth device:
//! `advina connect-wifi NAME [open|secure] [known]` and
//! `advina connect-bt ADDRESS NAME [paired]`, opened from Settings.

use super::{icon, pill, popup_settings};
use crate::net;
use crate::theme::{Config, Palette};
use iced::widget::{button, column, container, row, text, text_input, Id, Space};
use iced::{Alignment, Background, Border, Element, Length, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;

#[derive(Debug, Clone, PartialEq)]
enum Step {
    /// Waiting for the password.
    Ask,
    Busy(&'static str),
    Done(&'static str),
    Failed(String),
}

#[derive(Debug, Clone)]
enum What {
    Wifi { ssid: String, secure: bool, known: bool },
    Bt { mac: String, name: String, paired: bool },
}

struct Connect {
    p: Palette,
    what: What,
    password: String,
    show: bool,
    /// Showing the password field.
    ask: bool,
    step: Step,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Password(String),
    Show,
    Go,
    Paired(Result<(), String>),
    Finished(Result<(), String>),
    Close,
    Key(iced::keyboard::Event),
}

fn password_id() -> Id {
    Id::new("password")
}

/// Run blocking work on a thread and come back with its message.
fn work(f: impl FnOnce() -> Msg + Send + 'static) -> Task<Msg> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    Task::perform(async move { rx.await.unwrap_or(Msg::Close) }, |m| m)
}

fn start(s: &mut Connect) -> Task<Msg> {
    match s.what.clone() {
        What::Wifi { ssid, .. } => {
            s.step = Step::Busy("Connecting…");
            let pw = (!s.password.is_empty()).then(|| s.password.clone());
            work(move || {
                let r = net::connect(&ssid, pw.as_deref());
                if r.is_err() && pw.is_some() {
                    net::forget_failed(&ssid);
                }
                Msg::Finished(r)
            })
        }
        What::Bt { mac, paired: false, .. } => {
            s.step = Step::Busy("Pairing…");
            work(move || Msg::Paired(net::pair(&mac)))
        }
        What::Bt { mac, paired: true, .. } => {
            s.step = Step::Busy("Connecting…");
            work(move || Msg::Finished(net::connect_device(&mac)))
        }
    }
}

fn update(s: &mut Connect, m: Msg) -> Task<Msg> {
    match m {
        Msg::Password(p) => s.password = p,
        Msg::Show => s.show = !s.show,
        Msg::Go => {
            if matches!(s.step, Step::Busy(_) | Step::Done(_)) {
                return Task::none();
            }
            if s.ask && s.password.is_empty() {
                s.step = Step::Failed("Enter the password".into());
                return Task::none();
            }
            return start(s);
        }
        Msg::Paired(Ok(())) => {
            if let What::Bt { mac, paired, .. } = &mut s.what {
                *paired = true;
                let mac = mac.clone();
                s.step = Step::Busy("Connecting…");
                return work(move || Msg::Finished(net::connect_device(&mac)));
            }
        }
        Msg::Paired(Err(e)) | Msg::Finished(Err(e)) => {
            // Saved or "open" but it wants a password after all: ask.
            let wifi = matches!(s.what, What::Wifi { .. });
            if wifi && (e == net::NEEDS_PASSWORD || e == "Wrong password") {
                s.ask = true;
                if let What::Wifi { secure, known, .. } = &mut s.what {
                    *secure = true;
                    *known = false;
                }
            }
            s.step = Step::Failed(e);
            if s.ask {
                s.password.clear();
                return iced::widget::operation::focus(password_id());
            }
        }
        Msg::Finished(Ok(())) => {
            s.step = Step::Done("Connected");
            return work(|| {
                std::thread::sleep(std::time::Duration::from_millis(900));
                Msg::Close
            });
        }
        Msg::Close => std::process::exit(0),
        Msg::Key(e) if super::escape_closes(&e) => std::process::exit(0),
        _ => {}
    }
    Task::none()
}

fn view(s: &Connect) -> Element<'_, Msg> {
    let p = s.p;
    let (glyph, name, kind) = match &s.what {
        What::Wifi { ssid, secure, known } => (
            super::icon::WIFI,
            ssid.clone(),
            match (*known, *secure) {
                (true, _) => "Wi-Fi · saved",
                (false, true) => "Wi-Fi · secured",
                (false, false) => "Wi-Fi · open",
            },
        ),
        What::Bt { name, paired, .. } => (super::icon::BT, name.clone(), if *paired { "Bluetooth" } else { "Bluetooth · new device" }),
    };
    let head = row![
        container(icon(glyph, p.s1, 20.0)).center(40).style(super::card(p.accent, 20.0)),
        column![text(name).size(16).color(p.text), text(kind).size(12).color(p.muted)].spacing(2),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let mut body = column![head].spacing(14);
    let asking = s.ask && !matches!(s.step, Step::Busy(_) | Step::Done(_));
    if asking {
        let input = text_input("Password", &s.password)
            .id(password_id())
            .secure(!s.show)
            .on_input(Msg::Password)
            .on_submit(Msg::Go)
            .size(14)
            .padding(0)
            .style(move |_, _| text_input::Style {
                background: Background::Color(iced::Color::TRANSPARENT),
                border: Border::default(),
                icon: p.muted,
                placeholder: p.muted,
                value: p.text,
                selection: p.accent,
            });
        let eye = button(text(if s.show { "Hide" } else { "Show" }).size(12).color(p.muted)).padding([4, 8]).style(pill(p, false, p.s1, 10.0)).on_press(Msg::Show);
        body = body.push(container(row![icon(super::icon::LOCK, p.muted, 16.0), input, eye].spacing(10).align_y(Alignment::Center)).padding([8, 12]).style(super::card(p.s1, 16.0)));
    }
    let status: Element<Msg> = match &s.step {
        Step::Ask => Space::new().height(16).into(),
        Step::Busy(t) => text(*t).size(13).color(p.muted).into(),
        Step::Done(t) => text(*t).size(13).color(p.accent).into(),
        Step::Failed(e) => text(e.clone()).size(13).color(iced::Color::from_rgb8(0xE8, 0x8A, 0x7A)).into(),
    };
    body = body.push(status);
    let busy = matches!(s.step, Step::Busy(_) | Step::Done(_));
    let again = matches!(s.step, Step::Failed(_)) && !asking;
    let go_label = if again { "Try again" } else { "Connect" };
    let mut go = button(text(go_label).size(14)).padding([8, 18]).style(pill(p, true, p.s2, 16.0));
    if !busy {
        go = go.on_press(Msg::Go);
    }
    let cancel = button(text("Cancel").size(14)).padding([8, 18]).style(pill(p, false, p.s2, 16.0)).on_press(Msg::Close);
    let mut buttons = row![Space::new().width(Length::Fill), cancel].spacing(8);
    if !busy {
        buttons = buttons.push(go);
    }
    body = body.push(buttons);

    container(body).padding(20).width(Length::Fill).height(Length::Fill).style(super::panel_style(p, 26.0)).into()
}

pub fn run(args: &[String]) -> Result<(), iced_layershell::Error> {
    let p = Palette::from_config(&Config::load());
    let arg = |i: usize| args.get(i).cloned().unwrap_or_default();
    let what = if arg(0) == "connect-wifi" {
        // Old form: `NAME known` (saved, secured).
        let known = args.iter().skip(2).any(|a| a == "known");
        What::Wifi { ssid: arg(1), secure: arg(2) == "secure" || arg(2) == "known", known }
    } else {
        What::Bt { mac: arg(1), name: if arg(2).is_empty() { arg(1) } else { arg(2) }, paired: arg(3) == "paired" }
    };
    let asks = matches!(what, What::Wifi { secure: true, known: false, .. });
    // Wi-Fi keeps room for the password: a saved one may turn out wrong.
    let height = if matches!(what, What::Wifi { .. }) { 236 } else { 186 };
    iced_layershell::application(
        move || {
            let mut s = Connect { p, what: what.clone(), password: String::new(), show: false, ask: asks, step: Step::Ask };
            // Nothing to type: start at once.
            let first = if asks { iced::widget::operation::focus(password_id()) } else { start(&mut s) };
            (s, first)
        },
        || "advina-connect".to_string(),
        update,
        view,
    )
    .style(super::transparent_bg)
    // Escape closes even while the password field has the keys.
    .subscription(|_| {
        iced::event::listen_with(|e, _, _| match e {
            iced::Event::Keyboard(k) => Some(Msg::Key(k)),
            _ => None,
        })
    })
    .settings(popup_settings(Anchor::empty(), (360, height), (0, 0, 0, 0), KeyboardInteractivity::Exclusive))
    .run()
}
