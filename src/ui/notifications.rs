//! Notification popups: the session's notification service. Each new
//! notification shows as a card in the top-left corner under the bar, with the app's
//! icon, a close button and the app's action buttons; it goes away by itself
//! (not while the pointer is on it). "Do not disturb" keeps them in the list
//! of the quick panel without showing them.

use super::{icon, pill};
use crate::notify::{self, Event, Note, Reason};
use crate::theme::{Config, Palette};
use iced::futures::{SinkExt, StreamExt};
use iced::widget::{button, column, container, image, mouse_area, row, svg, text, Space};
use iced::{Alignment, Element, Length, Subscription, Task};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::to_layer_message;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const WIDTH: u32 = 380;
const GAP: u32 = 10;
/// Cards on screen at once; more wait their turn.
const MAX_SHOWN: usize = 4;

struct Shown {
    note: Note,
    icon: Option<PathBuf>,
    /// Time left before it closes by itself (paused under the pointer).
    left: Option<Duration>,
}

struct Popups {
    p: Palette,
    cfg: Config,
    shown: Vec<Shown>,
    conn: Option<zbus::Connection>,
    hover: Option<u32>,
    last_tick: Instant,
    height: u32,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Msg {
    Ready(zbus::Connection),
    Failed(String),
    Event(Event),
    Tick,
    Click(u32),
    Action(u32, String),
    Dismiss(u32),
    Hover(Option<u32>),
}

/// Rough height of a card, to size the surface.
pub fn card_height(n: &Note) -> u32 {
    let chars_per_line = 44usize;
    let lines: usize = if n.body.is_empty() {
        0
    } else {
        n.body.lines().map(|l| l.chars().count().div_ceil(chars_per_line).max(1)).sum::<usize>().min(4)
    };
    let summary_lines = n.summary.chars().count().div_ceil(38).clamp(1, 2) as u32;
    let mut h = 28 + 18 + 6 + 20 * summary_lines + 19 * lines as u32;
    if !n.buttons().is_empty() {
        h += 44;
    }
    h.max(76)
}

/// Body text cut to about four lines.
fn short_body(s: &str) -> String {
    let lines: Vec<&str> = s.lines().take(4).collect();
    let joined = lines.join("\n");
    if joined.chars().count() > 176 {
        let cut: String = joined.chars().take(175).collect();
        format!("{}…", cut.trim_end())
    } else {
        joined
    }
}

impl Popups {
    fn resize(&mut self) -> Task<Msg> {
        let visible = self.shown.iter().take(MAX_SHOWN);
        let h: u32 = visible.map(|s| card_height(&s.note) + GAP).sum();
        // An empty surface stays 1 px: nothing to see or click.
        let h = if h == 0 { 1 } else { h + 24 };
        let w = if h == 1 { 1 } else { WIDTH + 30 };
        if h == self.height {
            return Task::none();
        }
        self.height = h;
        Task::done(Msg::SizeChange((w, h)))
    }

    fn remove(&mut self, id: u32, reason: Reason) -> Task<Msg> {
        let before = self.shown.len();
        self.shown.retain(|s| s.note.id != id);
        let mut tasks = vec![self.resize()];
        if before != self.shown.len() || matches!(reason, Reason::Closed) {
            if let Some(c) = self.conn.clone() {
                tasks.push(Task::perform(notify::emit_closed(c, id, reason), |_| Msg::Tick));
            }
        }
        Task::batch(tasks)
    }
}

fn update(s: &mut Popups, m: Msg) -> Task<Msg> {
    match m {
        Msg::Ready(c) => s.conn = Some(c),
        Msg::Failed(e) => {
            eprintln!("advina notifications: {e}");
            crate::sys::quit("notifications");
        }
        Msg::Event(Event::Notify(note)) => {
            notify::remember(&note);
            s.cfg = Config::load();
            if (s.cfg.do_not_disturb || !s.cfg.notifications || crate::sys::game_quiet()) && note.urgency < 2 {
                return Task::none();
            }
            if s.shown.is_empty() {
                // The countdown clock was asleep while nothing showed.
                s.last_tick = Instant::now();
            }
            let shown = Shown { icon: notify::note_icon(&note), left: note.lifetime_ms().map(Duration::from_millis), note };
            match s.shown.iter_mut().find(|x| x.note.id == shown.note.id) {
                Some(old) => *old = shown,
                None => s.shown.insert(0, shown),
            }
            return s.resize();
        }
        Msg::Event(Event::Close(id)) => return s.remove(id, Reason::Closed),
        Msg::Tick => {
            let now = Instant::now();
            let dt = now - s.last_tick;
            s.last_tick = now;
            let mut expired = vec![];
            for (i, x) in s.shown.iter_mut().enumerate() {
                // Only cards on screen count down, and not under the pointer.
                if i >= MAX_SHOWN || s.hover == Some(x.note.id) {
                    continue;
                }
                if let Some(left) = x.left.as_mut() {
                    *left = left.saturating_sub(dt);
                    if left.is_zero() {
                        expired.push(x.note.id);
                    }
                }
            }
            return Task::batch(expired.into_iter().map(|id| s.remove(id, Reason::Expired)).collect::<Vec<_>>());
        }
        Msg::Click(id) => {
            let has_default = s.shown.iter().any(|x| x.note.id == id && x.note.has_default());
            let mut tasks = vec![];
            if has_default {
                if let Some(c) = s.conn.clone() {
                    tasks.push(Task::perform(notify::emit_action(c, id, "default".into()), |_| Msg::Tick));
                }
            }
            tasks.push(s.remove(id, Reason::Dismissed));
            return Task::batch(tasks);
        }
        Msg::Action(id, key) => {
            let mut tasks = vec![];
            if let Some(c) = s.conn.clone() {
                tasks.push(Task::perform(notify::emit_action(c, id, key), |_| Msg::Tick));
            }
            tasks.push(s.remove(id, Reason::Dismissed));
            return Task::batch(tasks);
        }
        Msg::Dismiss(id) => return s.remove(id, Reason::Dismissed),
        Msg::Hover(h) => s.hover = h,
        _ => {}
    }
    Task::none()
}

/// An icon file shown at `size`: SVG or bitmap.
pub fn picture<'a, M: 'a>(path: &PathBuf, size: f32) -> Element<'a, M> {
    if path.extension().is_some_and(|e| e == "svg") {
        svg(svg::Handle::from_path(path)).width(size).height(size).into()
    } else {
        image(image::Handle::from_path(path)).width(size).height(size).into()
    }
}

/// The app's icon, or a bell on an accent circle.
pub fn note_badge<'a, M: 'a>(p: Palette, path: Option<&PathBuf>, size: f32) -> Element<'a, M> {
    match path {
        Some(path) => picture(path, size),
        None => container(icon(super::icon::BELL, p.s1, size * 0.55))
            .center(size)
            .style(super::card(p.accent, size / 2.0))
            .into(),
    }
}

fn card<'a>(s: &'a Popups, x: &'a Shown) -> Element<'a, Msg> {
    let p = s.p;
    let n = &x.note;
    let id = n.id;
    let app = if n.app.is_empty() { "Notification".to_string() } else { n.app.clone() };
    let close = button(container(icon(super::icon::CLOSE, p.muted, 12.0)).center(22.0))
        .padding(0)
        .style(pill(p, false, p.s1, 11.0))
        .on_press(Msg::Dismiss(id));
    let head = row![
        text(app).size(12).color(p.muted),
        text("·").size(12).color(p.muted),
        text(notify::when(n.time, chrono::Local::now().timestamp(), s.cfg.clock_24h)).size(12).color(p.muted),
        Space::new().width(Length::Fill),
        close,
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut words = column![text(n.summary.clone()).size(15)].spacing(3);
    if !n.body.is_empty() {
        words = words.push(text(short_body(&n.body)).size(13).color(p.muted));
    }
    let mut body = column![
        head,
        row![note_badge(p, x.icon.as_ref(), 40.0), words.width(Length::Fill)].spacing(12).align_y(Alignment::Start),
    ]
    .spacing(6);
    let buttons = n.buttons();
    if !buttons.is_empty() {
        let row_ = row(buttons.into_iter().map(|(key, label)| {
            button(container(text(label).size(13)).center_x(Length::Fill))
                .padding([7, 12])
                .width(Length::Fill)
                .style(pill(p, false, p.s2, 12.0))
                .on_press(Msg::Action(id, key))
                .into()
        }))
        .spacing(8);
        body = body.push(row_);
    }
    let critical = n.urgency >= 2;
    let style = move |t: &iced::Theme| {
        let mut st = super::panel_style(p, 20.0)(t);
        st.shadow.offset = iced::Vector::new(0.0, 6.0);
        st.shadow.blur_radius = 14.0;
        if critical {
            st.border = iced::Border { color: p.accent, width: 2.0, radius: 20.0.into() };
        }
        st
    };
    let card = container(body).padding([12, 16]).width(WIDTH).height(card_height(n) as f32).style(style);
    mouse_area(card)
        .on_press(Msg::Click(id))
        .on_enter(Msg::Hover(Some(id)))
        .on_exit(Msg::Hover(None))
        .interaction(iced::mouse::Interaction::Pointer)
        .into()
}

fn view(s: &Popups) -> Element<'_, Msg> {
    let cards = column(s.shown.iter().take(MAX_SHOWN).map(|x| card(s, x))).spacing(GAP as f32);
    container(cards).padding(iced::Padding { top: 4.0, right: 16.0, bottom: 16.0, left: 14.0 }).into()
}

fn service() -> impl iced::futures::Stream<Item = Msg> {
    iced::stream::channel(64, |mut out: iced::futures::channel::mpsc::Sender<Msg>| async move {
        let (tx, mut rx) = iced::futures::channel::mpsc::unbounded();
        match notify::serve(tx).await {
            Ok(conn) => {
                let _ = out.send(Msg::Ready(conn)).await;
            }
            Err(e) => {
                let _ = out.send(Msg::Failed(format!("cannot take the notifications service: {e}"))).await;
                return;
            }
        }
        while let Some(ev) = rx.next().await {
            let _ = out.send(Msg::Event(ev)).await;
        }
    })
}

fn subscription(s: &Popups) -> Subscription<Msg> {
    let mut subs = vec![Subscription::run(service)];
    if !s.shown.is_empty() {
        subs.push(iced::time::every(Duration::from_millis(250)).map(|_| Msg::Tick));
    }
    Subscription::batch(subs)
}

pub fn run() -> Result<(), iced_layershell::Error> {
    let cfg = Config::load();
    let p = Palette::from_config(&cfg);
    // Top-left, just under the bar (popup_settings moves it to the bottom with the bar).
    let below_bar = if cfg.bar_vertical() { 8 } else { cfg.bar_thickness() as i32 + 4 };
    // Beside a bar on the left side.
    let left = if cfg.bar_position == "left" { cfg.bar_thickness() as i32 + 4 } else { 0 };
    let settings = super::popup_settings(Anchor::Top | Anchor::Left, (1, 1), (below_bar, 0, 0, left), KeyboardInteractivity::None);
    iced_layershell::application(
        move || Popups { p, cfg: cfg.clone(), shown: vec![], conn: None, hover: None, last_tick: Instant::now(), height: 1 },
        || "advina-notifications".to_string(),
        update,
        view,
    )
    .style(super::transparent_bg)
    .subscription(subscription)
    .settings(settings)
    .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(body: &str, actions: bool) -> Note {
        Note {
            id: 1,
            app: "App".into(),
            icon: String::new(),
            desktop_entry: String::new(),
            summary: "Hello".into(),
            body: body.into(),
            actions: if actions { vec![("ok".into(), "OK".into())] } else { vec![] },
            urgency: 1,
            timeout: -1,
            time: 0,
        }
    }

    #[test]
    fn taller_with_body_and_buttons() {
        let a = card_height(&note("", false));
        let b = card_height(&note("a line of text", false));
        let c = card_height(&note("a line of text", true));
        assert!(a < b && b < c, "{a} {b} {c}");
        let long = card_height(&note(&"word ".repeat(200), false));
        assert!(long < 200, "long bodies are cut: {long}");
    }

    #[test]
    fn long_bodies_are_shortened() {
        assert!(short_body(&"x".repeat(500)).chars().count() <= 176);
        assert_eq!(short_body("a\nb"), "a\nb");
    }
}
