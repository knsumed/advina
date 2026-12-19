//! The System Monitor (`advina sys-monitor`): CPU, memory, network and disk
//! as live graphs, and this user's processes with a way to end them. Every
//! colour comes from the theme, and changes with it.

use super::{icon, pill};
use crate::sysmon::{self, Memory, Process, Sampler};
use crate::theme::{Config, Palette};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{mouse, Alignment, Color, Element, Font, Length, Rectangle, Renderer, Subscription, Task, Theme};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Seconds of history in the graphs.
const HISTORY: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Processes,
}

const PAGES: [(Page, &str, &str); 2] = [
    (Page::Overview, "Overview", "M3 12h4l3-7 4 14 3-7h4"),
    (Page::Processes, "Processes", "M4 6h16M4 12h16M4 18h10"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Cpu,
    Memory,
    Name,
}

/// One look at the machine, taken off the UI thread.
#[derive(Debug, Clone)]
pub struct Sample {
    cpu: Option<(u64, u64)>,
    memory: Option<Memory>,
    net: (u64, u64),
    temp: Option<f32>,
    gpu: Option<u8>,
    disk: Option<(u64, u64)>,
    processes: Option<Vec<Process>>,
    at: Instant,
}

struct Monitor {
    p: Palette,
    modified: Option<std::time::SystemTime>,
    page: Page,
    model: String,
    cores: usize,
    cpu_last: Option<(u64, u64)>,
    net_last: Option<((u64, u64), Instant)>,
    cpu: VecDeque<f32>,
    mem: VecDeque<f32>,
    rx: VecDeque<f32>,
    tx: VecDeque<f32>,
    memory: Option<Memory>,
    rate: (f64, f64),
    temp: Option<f32>,
    gpu: Option<u8>,
    disk: Option<(u64, u64)>,
    sampler: Arc<Mutex<Sampler>>,
    processes: Vec<Process>,
    sort: Sort,
    query: String,
    selected: Option<u32>,
    error: Option<String>,
    busy: bool,
}

#[derive(Debug, Clone)]
enum Msg {
    Tick,
    Sampled(Box<Sample>),
    Page(Page),
    Sort(Sort),
    Query(String),
    Select(u32),
    End(bool),
}

impl Monitor {
    fn new() -> (Self, Task<Msg>) {
        let cfg = Config::load();
        let s = Monitor {
            p: Palette::from_config(&cfg),
            modified: Config::modified(),
            page: Page::Overview,
            model: sysmon::cpu_model(),
            cores: sysmon::cpu_count(),
            cpu_last: None,
            net_last: None,
            cpu: VecDeque::new(),
            mem: VecDeque::new(),
            rx: VecDeque::new(),
            tx: VecDeque::new(),
            memory: None,
            rate: (0.0, 0.0),
            temp: None,
            gpu: None,
            disk: None,
            sampler: Arc::new(Mutex::new(Sampler::default())),
            processes: Vec::new(),
            sort: Sort::Cpu,
            query: String::new(),
            selected: None,
            error: None,
            busy: false,
        };
        let first = sample(s.sampler.clone(), true);
        (s, first)
    }
}

fn sample(sampler: Arc<Mutex<Sampler>>, processes: bool) -> Task<Msg> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let disk = crate::files::disk_space(&crate::files::home()).map(|(free, total)| (total.saturating_sub(free), total));
        let s = Sample {
            cpu: crate::widgetdata::cpu_sample(),
            memory: sysmon::memory(),
            net: sysmon::net_bytes(),
            temp: sysmon::cpu_temp(),
            gpu: crate::widgetdata::gpu_percent(),
            disk,
            processes: processes.then(|| sampler.lock().map(|mut s| s.processes(false)).unwrap_or_default()),
            at: Instant::now(),
        };
        let _ = tx.send(s);
    });
    Task::perform(async move { rx.await.ok() }, |s| match s {
        Some(s) => Msg::Sampled(Box::new(s)),
        None => Msg::Tick,
    })
}

fn push(v: &mut VecDeque<f32>, x: f32) {
    v.push_back(x);
    while v.len() > HISTORY {
        v.pop_front();
    }
}

fn update(s: &mut Monitor, msg: Msg) -> Task<Msg> {
    match msg {
        Msg::Tick => {
            // Colours follow the theme set in Settings.
            let now = Config::modified();
            if now != s.modified {
                s.modified = now;
                s.p = Palette::from_config(&Config::load());
            }
            if s.busy {
                return Task::none();
            }
            s.busy = true;
            // Processes are always counted, so their CPU share is right the
            // moment the page opens.
            return sample(s.sampler.clone(), true);
        }
        Msg::Sampled(x) => {
            s.busy = false;
            if let (Some(before), Some(now)) = (s.cpu_last, x.cpu) {
                push(&mut s.cpu, crate::widgetdata::cpu_percent(before, now) as f32 / 100.0);
            }
            s.cpu_last = x.cpu.or(s.cpu_last);
            if let Some(m) = x.memory {
                push(&mut s.mem, m.used as f32 / m.total.max(1) as f32);
                s.memory = Some(m);
            }
            if let Some(((rx0, tx0), at)) = s.net_last {
                let dt = x.at.duration_since(at).as_secs_f64().max(0.1);
                s.rate = (x.net.0.saturating_sub(rx0) as f64 / dt, x.net.1.saturating_sub(tx0) as f64 / dt);
                push(&mut s.rx, s.rate.0 as f32);
                push(&mut s.tx, s.rate.1 as f32);
            }
            s.net_last = Some((x.net, x.at));
            s.temp = x.temp;
            s.gpu = x.gpu;
            s.disk = x.disk;
            if let Some(ps) = x.processes {
                s.processes = ps;
                if s.selected.is_some_and(|pid| !s.processes.iter().any(|p| p.pid == pid)) {
                    s.selected = None;
                }
            }
        }
        Msg::Page(p) => s.page = p,
        Msg::Sort(o) => s.sort = o,
        Msg::Query(q) => s.query = q,
        Msg::Select(pid) => {
            s.selected = if s.selected == Some(pid) { None } else { Some(pid) };
            s.error = None;
        }
        Msg::End(force) => {
            if let Some(pid) = s.selected {
                match sysmon::end(pid, force) {
                    Ok(()) => s.error = None,
                    Err(e) => s.error = Some(format!("Could not end it: {e}")),
                }
            }
        }
    }
    Task::none()
}

// ---------------------------------------------------------------- colours

/// `c` mixed toward white by `t` (0..1).
fn light(c: Color, t: f32) -> Color {
    Color { r: c.r + (1.0 - c.r) * t, g: c.g + (1.0 - c.g) * t, b: c.b + (1.0 - c.b) * t, a: 1.0 }
}

fn dark(c: Color, k: f32) -> Color {
    Color { r: c.r * k, g: c.g * k, b: c.b * k, a: 1.0 }
}

fn bold() -> Font {
    Font { weight: iced::font::Weight::Bold, ..Font::default() }
}

// ---------------------------------------------------------------- graph

/// Lines of values over time, each scaled to `max` (None: to the largest
/// value shown), with a soft fill under the first.
struct Graph {
    lines: Vec<(Vec<f32>, Color)>,
    max: Option<f32>,
    grid: Color,
}

impl<M> canvas::Program<M> for Graph {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        for i in 1..4 {
            let y = h * i as f32 / 4.0;
            frame.stroke(&Path::line([0.0, y].into(), [w, y].into()), Stroke::default().with_width(1.0).with_color(self.grid));
        }
        let max = self.max.unwrap_or_else(|| self.lines.iter().flat_map(|(v, _)| v.iter().copied()).fold(1.0, f32::max)).max(f32::EPSILON);
        let step = w / (HISTORY - 1) as f32;
        for (n, (values, color)) in self.lines.iter().enumerate() {
            if values.len() < 2 {
                continue;
            }
            // The newest value is at the right edge.
            let x0 = w - step * (values.len() - 1) as f32;
            let pt = |i: usize, v: f32| iced::Point::new(x0 + step * i as f32, h - (v / max).clamp(0.0, 1.0) * (h - 4.0) - 2.0);
            let line = Path::new(|b| {
                b.move_to(pt(0, values[0]));
                for (i, v) in values.iter().enumerate().skip(1) {
                    b.line_to(pt(i, *v));
                }
            });
            if n == 0 {
                let area = Path::new(|b| {
                    b.move_to([x0, h].into());
                    for (i, v) in values.iter().enumerate() {
                        b.line_to(pt(i, *v));
                    }
                    b.line_to([w, h].into());
                    b.close();
                });
                frame.fill(&area, Color { a: 0.22, ..*color });
            }
            frame.stroke(&line, Stroke::default().with_width(2.2).with_color(*color));
        }
        vec![frame.into_geometry()]
    }
}

fn graph<'a>(p: Palette, lines: Vec<(&VecDeque<f32>, Color)>, max: Option<f32>) -> Element<'a, Msg> {
    let lines = lines.into_iter().map(|(v, c)| (v.iter().copied().collect(), c)).collect();
    container(canvas::Canvas::new(Graph { lines, max, grid: p.s2 }).width(Length::Fill).height(120))
        .padding(6)
        .style(super::card(p.s0, 14.0))
        .into()
}

// ---------------------------------------------------------------- views

fn stat_card<'a>(p: Palette, title: &'a str, big: String, sub: String, body: Element<'a, Msg>) -> Element<'a, Msg> {
    container(
        column![
            row![text(title).size(14).color(p.muted), Space::new().width(Length::Fill), text(big).size(22).font(bold()).color(p.text)].align_y(Alignment::Center),
            text(sub).size(12).color(p.muted),
            body,
        ]
        .spacing(8),
    )
    .padding(18)
    .width(Length::Fill)
    .style(super::card(p.s1, 22.0))
    .into()
}

/// A bar filled to `frac`, in `color`.
fn bar<'a>(p: Palette, frac: f32, color: Color) -> Element<'a, Msg> {
    let frac = frac.clamp(0.0, 1.0);
    let fill = (frac * 1000.0).round() as u16;
    let mut r = row![].height(10);
    if fill > 0 {
        r = r.push(container(Space::new()).width(Length::FillPortion(fill)).height(10).style(super::card(color, 5.0)));
    }
    if fill < 1000 {
        r = r.push(Space::new().width(Length::FillPortion(1000 - fill)));
    }
    container(r).width(Length::Fill).style(super::card(p.s2, 5.0)).into()
}

fn meter<'a>(p: Palette, label: &'a str, value: String, frac: f32, color: Color) -> Element<'a, Msg> {
    column![row![text(label).size(13).color(p.text), Space::new().width(Length::Fill), text(value).size(13).color(p.muted)], bar(p, frac, color)].spacing(6).into()
}

fn overview(s: &Monitor) -> Element<'_, Msg> {
    let p = s.p;
    let a = p.accent;
    let cpu_now = s.cpu.back().copied().unwrap_or(0.0);
    let mut cpu_sub = format!("{} · {} threads", s.model, s.cores);
    if let Some(t) = s.temp {
        cpu_sub.push_str(&format!(" · {t:.0} °C"));
    }
    let cpu = stat_card(p, "CPU", format!("{:.0}%", cpu_now * 100.0), cpu_sub, graph(p, vec![(&s.cpu, a)], Some(1.0)));

    let (mem_big, mem_sub) = match s.memory {
        Some(m) => (
            format!("{:.0}%", m.used as f32 / m.total.max(1) as f32 * 100.0),
            format!("{} of {}", sysmon::size(m.used), sysmon::size(m.total)),
        ),
        None => ("—".into(), String::new()),
    };
    let mem_color = light(a, 0.35);
    let mut mem_body = column![graph(p, vec![(&s.mem, mem_color)], Some(1.0))].spacing(10);
    if let Some(m) = s.memory.filter(|m| m.swap_total > 0) {
        mem_body = mem_body.push(meter(p, "Swap", format!("{} of {}", sysmon::size(m.swap_used), sysmon::size(m.swap_total)), m.swap_used as f32 / m.swap_total as f32, dark(a, 0.8)));
    }
    let memory = stat_card(p, "Memory", mem_big, mem_sub, mem_body.into());

    let (down, up) = (a, light(a, 0.5));
    let legend = row![
        container(Space::new()).width(10).height(10).style(super::card(down, 5.0)),
        text(format!("Down {}", sysmon::rate(s.rate.0))).size(12).color(p.muted),
        Space::new().width(14),
        container(Space::new()).width(10).height(10).style(super::card(up, 5.0)),
        text(format!("Up {}", sysmon::rate(s.rate.1))).size(12).color(p.muted),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let net = stat_card(p, "Network", sysmon::rate(s.rate.0 + s.rate.1), String::new(), column![graph(p, vec![(&s.rx, down), (&s.tx, up)], None), legend].spacing(8).into());

    let mut other = column![].spacing(14);
    if let Some((used, total)) = s.disk {
        other = other.push(meter(p, "Home folder", format!("{} of {}", sysmon::size(used / 1024), sysmon::size(total / 1024)), used as f32 / total.max(1) as f32, dark(a, 0.85)));
    }
    if let Some(g) = s.gpu {
        other = other.push(meter(p, "Graphics", format!("{g}%"), g as f32 / 100.0, light(a, 0.2)));
    }
    if let Some(t) = s.temp {
        other = other.push(meter(p, "Processor heat", format!("{t:.0} °C"), (t - 30.0) / 70.0, if t >= 85.0 { Color::from_rgb8(0xE0, 0x6C, 0x6C) } else { a }));
    }
    let storage = stat_card(p, "Disk & more", String::new(), String::new(), other.into());

    column![
        text("Overview").size(26).font(bold()).color(p.text),
        row![cpu, memory].spacing(16),
        row![net, storage].spacing(16),
    ]
    .spacing(16)
    .into()
}

fn processes(s: &Monitor) -> Element<'_, Msg> {
    let p = s.p;
    let q = s.query.trim().to_lowercase();
    let mut list: Vec<&Process> = s.processes.iter().filter(|x| q.is_empty() || x.name.to_lowercase().contains(&q) || x.pid.to_string() == q).collect();
    match s.sort {
        Sort::Cpu => list.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.mem.cmp(&a.mem))),
        Sort::Memory => list.sort_by(|a, b| b.mem.cmp(&a.mem)),
        Sort::Name => list.sort_by_key(|x| x.name.to_lowercase()),
    }
    let head = |label: &'static str, sort: Sort, width: Length| {
        let on = s.sort == sort;
        button(text(label).size(12).color(if on { p.accent } else { p.muted }).font(if on { bold() } else { Font::default() }))
            .padding([4, 8])
            .width(width)
            .style(|_, _| button::Style::default())
            .on_press(Msg::Sort(sort))
    };
    let header = row![head("Name", Sort::Name, Length::Fill), head("CPU", Sort::Cpu, Length::Fixed(90.0)), head("Memory", Sort::Memory, Length::Fixed(110.0))].padding([0, 10]);
    let rows = column(list.iter().map(|x| {
        let on = s.selected == Some(x.pid);
        let fg = if on { p.s1 } else { p.text };
        let r = row![
            text(x.name.clone()).size(14).color(fg).width(Length::Fill),
            text(format!("{:.1}%", x.cpu)).size(13).color(fg).width(90),
            text(sysmon::size(x.mem)).size(13).color(fg).width(110),
        ]
        .align_y(Alignment::Center);
        button(r).width(Length::Fill).padding([7, 18]).style(pill(p, on, Color::TRANSPARENT, 12.0)).on_press(Msg::Select(x.pid)).into()
    }))
    .spacing(2);

    let search = text_input("Search processes", &s.query).on_input(Msg::Query).padding([9, 14]).size(14).style(move |_, _| text_input::Style {
        background: iced::Background::Color(p.s1),
        border: iced::Border { radius: 18.0.into(), width: 1.0, color: p.s2 },
        icon: p.muted,
        placeholder: p.muted,
        value: p.text,
        selection: Color { a: 0.4, ..p.accent },
    });
    let mut actions = row![text(format!("{} processes", list.len())).size(12).color(p.muted), Space::new().width(Length::Fill)].spacing(8).align_y(Alignment::Center);
    if let Some(e) = &s.error {
        actions = actions.push(text(e.clone()).size(12).color(Color::from_rgb8(0xE0, 0x6C, 0x6C)));
    }
    let enabled = s.selected.is_some();
    let act = |label: &'static str, force: bool| {
        let b = button(text(label).size(13)).padding([8, 16]).style(pill(p, !force && enabled, p.s2, 16.0));
        if enabled {
            b.on_press(Msg::End(force))
        } else {
            b
        }
    };
    actions = actions.push(act("Force quit", true)).push(act("End process", false));

    column![
        row![text("Processes").size(26).font(bold()).color(p.text), Space::new().width(Length::Fill), container(search).width(260)].align_y(Alignment::Center),
        container(column![header, scrollable(container(rows).padding(iced::Padding { right: 14.0, ..Default::default() })).height(Length::Fill)].spacing(4)).padding(10).height(Length::Fill).style(super::card(p.s1, 22.0)),
        actions,
    ]
    .spacing(14)
    .height(Length::Fill)
    .into()
}

fn view(s: &Monitor) -> Element<'_, Msg> {
    let p = s.p;
    let logo = container(icon("M3 12h4l3-7 4 14 3-7h4", p.s1, 18.0)).center(30).style(super::card(p.accent, 10.0));
    let header = row![logo, text("System Monitor").size(15).font(bold()).color(p.text)].spacing(10).align_y(Alignment::Center);
    let nav = column(PAGES.iter().map(|&(pg, label, path)| {
        let on = s.page == pg;
        let fg = if on { p.s1 } else { p.text };
        button(row![icon(path, fg, 18.0), text(label).size(14).color(fg)].spacing(12).align_y(Alignment::Center))
            .width(Length::Fill)
            .padding([10, 14])
            .style(pill(p, on, Color::TRANSPARENT, 20.0))
            .on_press(Msg::Page(pg))
            .into()
    }))
    .spacing(2);
    let nav = container(column![container(header).padding([6, 10]), nav].spacing(18)).width(220).height(Length::Fill).padding([16, 12]);
    let body: Element<Msg> = match s.page {
        Page::Overview => scrollable(container(overview(s)).padding([24, 28])).height(Length::Fill).into(),
        Page::Processes => container(processes(s)).padding([24, 28]).height(Length::Fill).into(),
    };
    container(row![nav, container(body).width(Length::Fill)]).width(Length::Fill).height(Length::Fill).style(super::card(p.s0, 0.0)).into()
}

fn subscription(_: &Monitor) -> Subscription<Msg> {
    iced::time::every(Duration::from_secs(1)).map(|_| Msg::Tick)
}

pub fn run() -> iced::Result {
    let cfg = Config::load();
    let font = Font::with_name(Box::leak(cfg.font.clone().into_boxed_str()));
    let window = iced::window::Settings {
        size: iced::Size::new(1000.0, 680.0),
        min_size: Some(iced::Size::new(780.0, 520.0)),
        platform_specific: iced::window::settings::PlatformSpecific { application_id: "advina-sys-monitor".into(), ..Default::default() },
        ..Default::default()
    };
    iced::application(Monitor::new, update, view)
        .title("System Monitor")
        .theme(|_: &Monitor| Theme::Dark)
        .subscription(subscription)
        .default_font(font)
        .window(window)
        .antialiasing(true)
        .run()
}
