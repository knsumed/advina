//! The screen settings, shared by Settings > Display and the welcome:
//! the screens drawn side by side (drag them to arrange), and for the
//! chosen one: on/off, main screen, resolution, refresh rate, scale and
//! rotation. Applying asks "Keep these settings?" and goes back by itself
//! after 15 seconds, like KDE, in case the screen shows nothing.

use super::pill;
use super::settings::{segmented, switch};
use crate::displays::{self, DisplayConfig, Output};
use crate::theme::Palette;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{button, column, container, pick_list, row, text, Space};
use iced::{mouse, Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, Vector};
use std::time::{Duration, Instant};

pub const KEEP_SECONDS: u64 = 15;

pub struct Screens {
    pub outputs: Vec<Output>,
    pub edit: Vec<DisplayConfig>,
    applied: Vec<DisplayConfig>,
    pub selected: usize,
    /// After Apply: when, and the file as it was before.
    confirm: Option<(Instant, Option<String>)>,
}

#[derive(Debug, Clone)]
pub enum DMsg {
    Select(usize),
    Moved(usize, i32, i32),
    Enabled(bool),
    Primary(bool),
    Size(String),
    Rate(String),
    Scale(&'static str),
    Rotation(&'static str),
    Apply,
    Keep,
    Revert,
    Tick,
}

const SCALES: [(&str, &str); 6] = [("1", "100%"), ("1.25", "125%"), ("1.5", "150%"), ("1.75", "175%"), ("2", "200%"), ("3", "300%")];
/// A screen turned on its side is "vertical": turned to the right (its top
/// edge on the right) or to the left.
const ROTATIONS: [(&str, &str); 4] = [("0", "Landscape"), ("90", "Vertical, right"), ("270", "Vertical, left"), ("180", "Upside down")];

impl Screens {
    pub fn load() -> Self {
        let outputs = displays::outputs();
        let edit: Vec<DisplayConfig> = outputs.iter().map(DisplayConfig::of).collect();
        let selected = outputs.iter().position(|o| o.primary).unwrap_or(0);
        Screens { outputs, applied: edit.clone(), edit, selected, confirm: None }
    }

    pub fn changed(&self) -> bool {
        self.edit != self.applied
    }

    /// Waiting for "Keep" (the host should send Tick every second).
    pub fn confirming(&self) -> bool {
        self.confirm.is_some()
    }

    fn seconds_left(&self) -> u64 {
        self.confirm.as_ref().map(|(t, _)| KEEP_SECONDS.saturating_sub(t.elapsed().as_secs())).unwrap_or(0)
    }

    fn reload(&mut self) {
        let selected = self.edit.get(self.selected).cloned();
        *self = Screens { confirm: self.confirm.take(), ..Screens::load() };
        if let Some(s) = selected {
            self.selected = self.edit.iter().position(|e| e.id == s.id && e.name == s.name).unwrap_or(0);
        }
    }

    pub fn update(&mut self, m: DMsg) {
        let i = self.selected.min(self.edit.len().saturating_sub(1));
        match m {
            DMsg::Select(n) => self.selected = n,
            DMsg::Moved(n, x, y) => {
                if let Some(e) = self.edit.get_mut(n) {
                    e.x = Some(x);
                    e.y = Some(y);
                }
                self.tidy(Some(n));
            }
            DMsg::Enabled(on) => {
                let lit = self.edit.iter().filter(|e| e.enabled).count();
                if let Some(e) = self.edit.get_mut(i) {
                    // The last lit screen cannot be turned off.
                    if on || lit > 1 {
                        e.enabled = on;
                    }
                }
                if !on && self.edit[i].primary {
                    self.edit[i].primary = false;
                    if let Some(other) = self.edit.iter_mut().find(|e| e.enabled) {
                        other.primary = true;
                    }
                }
                self.tidy(None);
            }
            DMsg::Primary(on) => {
                if on {
                    for (n, e) in self.edit.iter_mut().enumerate() {
                        e.primary = n == i;
                    }
                }
            }
            DMsg::Size(size) => {
                // Same size, fastest refresh.
                let best = self.outputs.get(i).and_then(|o| {
                    o.modes.iter().filter(|m| format!("{}x{}", m.width, m.height) == size).max_by_key(|m| m.refresh).copied()
                });
                if let Some(m) = best {
                    self.edit[i].mode = m.key();
                }
                self.tidy(Some(i));
            }
            DMsg::Rate(rate) => {
                if let Some((w, h)) = self.edit[i].size() {
                    let hz = rate.trim_end_matches(" Hz");
                    self.edit[i].mode = format!("{w}x{h}@{hz}");
                }
            }
            DMsg::Scale(v) => {
                self.edit[i].scale = v.parse().unwrap_or(1.0);
                self.tidy(Some(i));
            }
            DMsg::Rotation(v) => {
                self.edit[i].rotation = v.parse().unwrap_or(0);
                self.tidy(Some(i));
            }
            DMsg::Apply => {
                let before = displays::snapshot();
                displays::save(&self.edit);
                self.applied = self.edit.clone();
                self.confirm = Some((Instant::now(), before));
            }
            DMsg::Keep => {
                self.confirm = None;
                self.reload();
            }
            DMsg::Revert => {
                if let Some((_, before)) = self.confirm.take() {
                    displays::restore(before);
                }
                // Give the compositor a moment, then show what it did.
                std::thread::sleep(Duration::from_millis(300));
                self.reload();
            }
            DMsg::Tick => {
                if self.confirming() && self.seconds_left() == 0 {
                    self.update(DMsg::Revert);
                } else if !self.changed() && !self.confirming() {
                    // A screen plugged or unplugged meanwhile.
                    let now = displays::outputs();
                    if now.iter().map(|o| (&o.name, o.enabled)).ne(self.outputs.iter().map(|o| (&o.name, o.enabled))) {
                        self.reload();
                    }
                }
            }
        }
    }

    /// Put lit screens edge to edge again (after one moved or changed size).
    fn tidy(&mut self, moved: Option<usize>) {
        let mut order: Vec<usize> = (0..self.edit.len()).filter(|&n| self.edit[n].enabled).collect();
        // The moved screen is placed last, against the others.
        order.sort_by_key(|&n| (Some(n) == moved, self.edit[n].x.unwrap_or(0), self.edit[n].y.unwrap_or(0)));
        let mut placed: Vec<((i32, i32), (i32, i32))> = Vec::new();
        for n in order {
            let size = self.edit[n].logical_size();
            let at = (self.edit[n].x.unwrap_or(0), self.edit[n].y.unwrap_or(0));
            let pos = if placed.is_empty() { at } else { displays::snap(size, at, &placed) };
            self.edit[n].x = Some(pos.0);
            self.edit[n].y = Some(pos.1);
            placed.push((pos, size));
        }
    }

    pub fn view(&self, p: Palette) -> Element<'_, DMsg> {
        if self.edit.is_empty() {
            return text("No screen found (is advina-compositor running?)").size(14).color(p.muted).into();
        }
        let i = self.selected.min(self.edit.len() - 1);
        let e = &self.edit[i];
        let o = &self.outputs[i];

        let boxes = self
            .edit
            .iter()
            .enumerate()
            .filter(|(_, e)| e.enabled)
            .map(|(n, e)| Box {
                index: n,
                pos: (e.x.unwrap_or(0), e.y.unwrap_or(0)),
                size: e.logical_size(),
                label: self.outputs[n].label.clone(),
                primary: e.primary,
            })
            .collect();
        let map = container(canvas::Canvas::new(Arrangement { boxes, selected: i, p }).width(Length::Fill).height(210))
            .padding(6)
            .style(super::card(p.s0, 18.0));

        // Screen chips (also reach screens that are off).
        let chips = row(self.outputs.iter().enumerate().map(|(n, out)| {
            let name = if self.edit[n].enabled { out.label.clone() } else { format!("{} (off)", out.label) };
            button(text(name).size(13)).padding([7, 14]).style(pill(p, n == i, p.s2, 16.0)).on_press(DMsg::Select(n)).into()
        }))
        .spacing(6);

        let lbl = |t: &'static str| text(t).size(14).color(p.text).width(Length::Fill);
        let line = |t: &'static str, control: Element<'static, DMsg>| -> Element<'static, DMsg> {
            row![lbl(t), control].align_y(Alignment::Center).padding([6, 0]).into()
        };
        let mut rows: Vec<Element<'_, DMsg>> = Vec::new();
        let lit = self.edit.iter().filter(|e| e.enabled).count();
        if self.edit.len() > 1 {
            let can_toggle = !e.enabled || lit > 1;
            rows.push(line("Use this screen", if can_toggle { switch(p, e.enabled, DMsg::Enabled) } else { text("Only screen").size(13).color(p.muted).into() }));
        }
        if e.enabled {
            if self.edit.len() > 1 {
                rows.push(line("Main screen (bar and new windows)", switch(p, e.primary, DMsg::Primary)));
            }
            if o.can_change_mode {
                let mut sizes: Vec<String> = Vec::new();
                for m in &o.modes {
                    let s = format!("{}x{}", m.width, m.height);
                    if !sizes.contains(&s) {
                        sizes.push(s);
                    }
                }
                let (w, h) = e.size().unwrap_or((0, 0));
                let size = format!("{w}x{h}");
                let rates: Vec<String> = o.modes.iter().filter(|m| m.width == w && m.height == h).map(|m| format!("{} Hz", m.hz())).collect();
                let rate = e.mode.split('@').nth(1).map(|r| format!("{r} Hz"));
                let preferred = o.modes.iter().find(|m| m.preferred).map(|m| format!("{}x{}", m.width, m.height));
                let hint = if preferred.as_deref() == Some(&size[..]) { " (recommended)" } else { "" };
                rows.push(
                    row![
                        column![lbl("Resolution"), text(format!("{size}{hint}")).size(12).color(p.muted)].width(Length::Fill),
                        styled(p, pick_list(sizes, Some(size), DMsg::Size)),
                    ]
                    .align_y(Alignment::Center)
                    .padding([6, 0])
                    .into(),
                );
                rows.push(line("Refresh rate", styled(p, pick_list(rates, rate, DMsg::Rate)).into()));
            }
            let scale = SCALES.iter().map(|(v, _)| *v).min_by(|a, b| {
                let d = |v: &str| (v.parse::<f64>().unwrap_or(1.0) - e.scale).abs();
                d(a).total_cmp(&d(b))
            });
            rows.push(line("Scale", segmented(p, &SCALES, scale.unwrap_or("1"), DMsg::Scale)));
            if o.can_change_mode {
                let rot = e.rotation.to_string();
                rows.push(line("Orientation", segmented(p, &ROTATIONS, &rot, DMsg::Rotation)));
            }
        }
        let details = container(column(rows).spacing(2)).padding([8, 18]).width(Length::Fill).style(super::card(p.s1, 22.0));

        let footer: Element<'_, DMsg> = if self.confirming() {
            container(
                row![
                    text(format!("Keep these settings? Going back in {} s", self.seconds_left())).size(14).color(p.text).width(Length::Fill),
                    button(text("Go back").size(13)).padding([8, 16]).style(pill(p, false, p.s2, 16.0)).on_press(DMsg::Revert),
                    button(text("Keep").size(13)).padding([8, 18]).style(pill(p, true, p.s2, 16.0)).on_press(DMsg::Keep),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([10, 16])
            .style(super::card(p.s2, 20.0))
            .into()
        } else {
            row![
                Space::new().width(Length::Fill),
                button(text("Apply").size(13)).padding([8, 20]).style(pill(p, self.changed(), p.s2, 16.0)).on_press_maybe(self.changed().then_some(DMsg::Apply)),
            ]
            .into()
        };

        column![map, chips, details, footer].spacing(12).into()
    }
}

/// Drop-down lists in the desktop's colours.
fn styled<'a>(p: Palette, list: iced::widget::PickList<'a, String, Vec<String>, String, DMsg>) -> iced::widget::PickList<'a, String, Vec<String>, String, DMsg> {
    use iced::widget::{overlay::menu, pick_list as pl};
    use iced::{Background, Border};
    list.text_size(13)
        .padding([7, 14])
        .style(move |_, status| pl::Style {
            text_color: p.text,
            placeholder_color: p.muted,
            handle_color: p.muted,
            background: Background::Color(if matches!(status, pl::Status::Hovered | pl::Status::Opened { .. }) { p.s3 } else { p.s2 }),
            border: Border { radius: 16.0.into(), ..Border::default() },
        })
        .menu_style(move |_| menu::Style {
            background: Background::Color(p.s1),
            border: Border { radius: 12.0.into(), width: 1.0, color: p.s3 },
            text_color: p.text,
            selected_text_color: p.s1,
            selected_background: Background::Color(p.accent),
            shadow: iced::Shadow::default(),
        })
}

// ---------- the arrangement: screens as rounded boxes, drag to move

#[derive(Debug, Clone)]
struct Box {
    index: usize,
    pos: (i32, i32),
    size: (i32, i32),
    label: String,
    primary: bool,
}

struct Arrangement {
    boxes: Vec<Box>,
    selected: usize,
    p: Palette,
}

#[derive(Default)]
struct Drag {
    /// Screen being dragged, and where in it the pointer grabbed it.
    held: Option<(usize, Vector)>,
    start: Point,
    at: Point,
}

impl Arrangement {
    /// Logical desktop -> canvas pixels: (origin in canvas, desktop min corner, factor).
    fn fit(&self, bounds: Size) -> (Point, (i32, i32), f32) {
        let min_x = self.boxes.iter().map(|b| b.pos.0).min().unwrap_or(0);
        let min_y = self.boxes.iter().map(|b| b.pos.1).min().unwrap_or(0);
        let max_x = self.boxes.iter().map(|b| b.pos.0 + b.size.0).max().unwrap_or(1920);
        let max_y = self.boxes.iter().map(|b| b.pos.1 + b.size.1).max().unwrap_or(1080);
        let (w, h) = ((max_x - min_x).max(1) as f32, (max_y - min_y).max(1) as f32);
        // Room around, so a screen can be dragged to any side.
        let pad = 40.0;
        let k = ((bounds.width - 2.0 * pad) / w).min((bounds.height - 2.0 * pad) / h).min(0.2);
        let origin = Point::new((bounds.width - w * k) / 2.0, (bounds.height - h * k) / 2.0);
        (origin, (min_x, min_y), k)
    }

    fn rect(&self, b: &Box, bounds: Size) -> Rectangle {
        let (origin, (mx, my), k) = self.fit(bounds);
        Rectangle::new(
            Point::new(origin.x + (b.pos.0 - mx) as f32 * k, origin.y + (b.pos.1 - my) as f32 * k),
            Size::new(b.size.0 as f32 * k, b.size.1 as f32 * k),
        )
    }
}

impl canvas::Program<DMsg> for Arrangement {
    type State = Drag;

    fn update(&self, state: &mut Drag, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<DMsg>> {
        let pos = cursor.position_in(bounds);
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = pos?;
                let b = self.boxes.iter().rev().find(|b| self.rect(b, bounds.size()).contains(pos))?;
                let r = self.rect(b, bounds.size());
                state.held = Some((b.index, pos - r.position()));
                state.at = pos;
                state.start = pos;
                Some(canvas::Action::publish(DMsg::Select(b.index)).and_capture())
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) if state.held.is_some() => {
                if let Some(p) = cursor.position_from(bounds.position()) {
                    state.at = p;
                }
                Some(canvas::Action::request_redraw().and_capture())
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let (index, grab) = state.held.take()?;
                let at = state.at;
                if at.distance(state.start) < 4.0 {
                    return None; // a click, not a drag
                }
                let (origin, (mx, my), k) = self.fit(bounds.size());
                let top_left = at - grab;
                let x = ((top_left.x - origin.x) / k).round() as i32 + mx;
                let y = ((top_left.y - origin.y) / k).round() as i32 + my;
                Some(canvas::Action::publish(DMsg::Moved(index, x, y)))
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Drag, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let p = self.p;
        let mut frame = Frame::new(renderer, bounds.size());
        let mut boxes: Vec<&Box> = self.boxes.iter().collect();
        // The selected one is drawn on top.
        boxes.sort_by_key(|b| b.index == self.selected);
        for b in boxes {
            let mut r = self.rect(b, bounds.size());
            if let Some((i, grab)) = state.held {
                if i == b.index {
                    r = Rectangle::new(state.at - grab, r.size());
                }
            }
            let on = b.index == self.selected;
            let shape = Path::rounded_rectangle(r.position() + Vector::new(2.0, 2.0), Size::new(r.width - 4.0, r.height - 4.0), 10.0.into());
            frame.fill(&shape, if on { Color { a: 0.95, ..p.s2 } } else { p.s1 });
            frame.stroke(&shape, Stroke::default().with_width(if on { 2.5 } else { 1.0 }).with_color(if on { p.accent } else { p.s3 }));
            let center = r.center();
            frame.fill_text(canvas::Text {
                content: b.label.clone(),
                position: Point::new(center.x, center.y - 9.0),
                color: p.text,
                size: 13.0.into(),
                align_x: iced::widget::text::Alignment::Center,
                align_y: iced::alignment::Vertical::Center,
                max_width: r.width - 12.0,
                ..canvas::Text::default()
            });
            frame.fill_text(canvas::Text {
                content: if b.primary { format!("{}×{} · main", b.size.0, b.size.1) } else { format!("{}×{}", b.size.0, b.size.1) },
                position: Point::new(center.x, center.y + 10.0),
                color: p.muted,
                size: 11.0.into(),
                align_x: iced::widget::text::Alignment::Center,
                align_y: iced::alignment::Vertical::Center,
                max_width: r.width - 12.0,
                ..canvas::Text::default()
            });
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Drag, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.held.is_some() {
            return mouse::Interaction::Grabbing;
        }
        match cursor.position_in(bounds) {
            Some(pos) if self.boxes.iter().any(|b| self.rect(b, bounds.size()).contains(pos)) => mouse::Interaction::Grab,
            _ => mouse::Interaction::default(),
        }
    }
}
