//! Building blocks shared by every surface: the wavy badge shape, icons and
//! widget styles.

pub mod bar;
pub mod connect;
pub mod dock;
pub mod editor;
pub mod files;
pub mod greeter;
pub mod lock;
pub mod menu;
pub mod music;
pub mod notifications;
pub mod panel;
pub mod power;
pub mod screens;
pub mod search;
pub mod settings;
pub mod store;
pub mod sysmon;
pub mod terminal;
pub mod sharepicker;
pub mod traymenu;
pub mod viewer;
pub mod emoji;
pub mod welcome;
pub mod widgets;
pub mod wallpapers;

use crate::theme::Palette;
use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::widget::{button, container, svg, Svg};
use iced::{mouse, Background, Border, Color, Element, Point, Rectangle, Renderer, Shadow, Theme};

// ---------- wavy (scalloped) badge, the signature shape of the desktop

/// Points of a scalloped circle: `n` waves, `amp` depth (0.0–0.3), turned by
/// `angle` radians (a growing angle makes the edge turn).
pub fn scallop_points_turned(cx: f32, cy: f32, r: f32, n: u32, amp: f32, angle: f32) -> Vec<Point> {
    let steps = 240;
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32 * std::f32::consts::TAU;
            let rr = r - amp * r * (1.0 - (n as f32 * (t - angle)).cos()) / 2.0;
            Point::new(cx + rr * t.cos(), cy + rr * t.sin())
        })
        .collect()
}

pub struct Wavy {
    pub color: Color,
    pub n: u32,
    pub amp: f32,
    /// Rotation of the waves, in radians.
    pub angle: f32,
}

impl<Message> canvas::Program<Message> for Wavy {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let r = bounds.width.min(bounds.height) / 2.0;
        let pts = scallop_points_turned(bounds.width / 2.0, bounds.height / 2.0, r, self.n, self.amp, self.angle);
        let path = Path::new(|b| {
            b.move_to(pts[0]);
            for p in &pts[1..] {
                b.line_to(*p);
            }
            b.close();
        });
        frame.fill(&path, self.color);
        vec![frame.into_geometry()]
    }
}

/// A wavy badge of `size` pixels with `content` drawn on top of it.
pub fn badge<'a, M: 'a>(size: f32, color: Color, n: u32, amp: f32, content: Element<'a, M>) -> Element<'a, M> {
    turning_badge(size, color, n, amp, 0.0, content)
}

/// Soft pastel pairs (badge, letter) for app icons.
const PASTELS: [(u32, u32); 8] = [
    (0xF6C6D0, 0x8A3D55), // pink
    (0xF8D3B5, 0x8A4A22), // peach
    (0xF5E6A8, 0x7A6216), // butter
    (0xC6E8D2, 0x2F6B47), // mint
    (0xC4DDF2, 0x2D5578), // sky
    (0xDCCDF2, 0x5A3F8A), // lavender
    (0xEBC8E6, 0x7A3A70), // lilac
    (0xBFE6E4, 0x24685F), // aqua
];

fn rgb(v: u32) -> Color {
    Color::from_rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The pastel colours of an app: always the same for the same name.
pub fn pastel(name: &str) -> (Color, Color) {
    let mut h: u32 = 0x811C9DC5;
    for b in name.trim().to_lowercase().bytes() {
        h = (h ^ b as u32).wrapping_mul(0x01000193);
    }
    let (bg, fg) = PASTELS[(h % PASTELS.len() as u32) as usize];
    (rgb(bg), rgb(fg))
}

/// A cute pastel wavy badge with the first letter of `name`.
pub fn app_badge<'a, M: 'a>(name: &str, size: f32) -> Element<'a, M> {
    let (bg, fg) = pastel(name);
    let letter = name.trim().chars().next().unwrap_or('?').to_uppercase().to_string();
    badge(size, bg, 9, 0.12, iced::widget::text(letter).size(size * 0.45).font(iced::Font { weight: iced::font::Weight::Bold, ..iced::Font::default() }).color(fg).into())
}

/// The logo of an app from the icon theme (Mignon pastel by default), or a
/// pastel badge with its first letter when the theme has none.
pub fn app_icon<'a, M: 'a>(app: &crate::apps::App, size: f32) -> Element<'a, M> {
    if let Some(h) = themed_icon(&app.id) {
        return svg(h).width(size).height(size).into();
    }
    match crate::icons::for_app(app) {
        Some(path) => icon_file(&path, size),
        None => app_badge(&app.name, size),
    }
}

/// An icon file (SVG or PNG) drawn at `size`.
pub fn icon_file<'a, M: 'a>(path: &std::path::Path, size: f32) -> Element<'a, M> {
    if path.extension().is_some_and(|e| e == "svg") {
        svg(svg::Handle::from_path(path)).width(size).height(size).into()
    } else {
        iced::widget::image(iced::widget::image::Handle::from_path(path)).width(size).height(size).into()
    }
}

/// A wavy badge whose waves are turned by `angle` radians; the content stays
/// still. Redraw it with a growing angle to make the edge turn slowly (the
/// clock on the lock screen does this).
pub fn turning_badge<'a, M: 'a>(size: f32, color: Color, n: u32, amp: f32, angle: f32, content: Element<'a, M>) -> Element<'a, M> {
    iced::widget::stack![
        canvas::Canvas::new(Wavy { color, n, amp, angle }).width(size).height(size),
        container(content).center(size),
    ]
    .into()
}

// ---------- icons (inline SVG, coloured at build time)

pub mod icon {
    pub const WIFI: &str = "M2 9a15 15 0 0 1 20 0M5 12.5a10 10 0 0 1 14 0M8.5 16a5 5 0 0 1 7 0M12 19.5h.01";
    pub const BT: &str = "M7 7l10 10-5 4V3l5 4L7 17";
    pub const UPDATE: &str = "M12 4v11M7 10l5 5 5-5M5 20h14";
    pub const RECORD: &str = "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 8.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7z";
    pub const MOON: &str = "M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z";
    pub const SOUND: &str = "M11 5L6 9H3v6h3l5 4zM15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13";
    pub const SUN: &str = "M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8zM12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4";
    pub const MUSIC: &str = "M9 18V6l11-2v12M9 18a3 3 0 1 1-6 0a3 3 0 0 1 6 0zM20 16a3 3 0 1 1-6 0a3 3 0 0 1 6 0z";
    pub const POWER: &str = "M12 3v8M6.3 6.8a8 8 0 1 0 11.4 0";
    pub const LOCK: &str = "M6 11h12v10H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3";
    pub const SETTINGS: &str = "M4 7h10M18 7h2M4 17h4M12 17h8M16 5v4M10 15v4";
    pub const SEARCH: &str = "M11 4.5a6.5 6.5 0 1 0 0 13a6.5 6.5 0 1 0 0-13zM16 16l4 4";
    pub const PLAY: &str = "M7 5l12 7-12 7z";
    pub const PAUSE: &str = "M7 5h3v14H7zM14 5h3v14h-3z";
    pub const PREV: &str = "M6 5v14M19 5v14L8 12z";
    pub const NEXT: &str = "M18 5v14M5 5v14l11-7z";
    pub const BATTERY: &str = "M3 7h15a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H3zM22 10v4M6 10h8v4H6z";
    pub const BELL: &str = "M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 20.5a2 2 0 0 0 4 0";
    pub const BELL_OFF: &str = "M6 16V11a6 6 0 0 1 9.5-4.9M18 11v5l2 2H4M10 20.5a2 2 0 0 0 4 0M3 3l18 18";
    pub const CLOSE: &str = "M6 6l12 12M18 6L6 18";
    pub const GAME: &str = "M6 8h12a4 4 0 0 1 4 4v2a3 3 0 0 1-5.4 1.8L15 14H9l-1.6 1.8A3 3 0 0 1 2 14v-2a4 4 0 0 1 4-4zM7.5 10v3M6 11.5h3M15.5 11h.01M17.5 12.5h.01";
    pub const CLIP: &str = "M9 4h6v3H9zM7 5.5H5v15h14v-15h-2";
}

/// The advina logo: three rounded stars in shades of the accent colour
/// (dark, medium, light), so it follows the theme.
pub fn logo<'a>(size: f32, accent: Color) -> Svg<'a> {
    svg(svg::Handle::from_memory(logo_svg(accent).into_bytes())).width(size).height(size)
}

/// The logo's SVG with its three shades taken from `accent`.
pub fn logo_svg(accent: Color) -> String {
    // The file's own browns are replaced: keep them in step with assets/logo.svg.
    let shade = |k: f32| Palette::hex_of(Color { r: accent.r * k, g: accent.g * k, b: accent.b * k, a: 1.0 });
    include_str!("../../assets/logo.svg").replace("#704C3B", &shade(0.62)).replace("#8E6651", &shade(0.80)).replace("#C9A189", &shade(1.0))
}

/// advina's own apps whose icons take their colours from the theme (the
/// Store and the Terminal), drawn again when the settings change.
pub fn themed_icon(id: &str) -> Option<svg::Handle> {
    type Cache = Option<(Option<std::time::SystemTime>, [svg::Handle; 5])>;
    thread_local! {
        static CACHE: std::cell::RefCell<Cache> = const { std::cell::RefCell::new(None) };
    }
    let i = match id {
        "advina-store" => 0,
        "advina-terminal" => 1,
        "advina-sys-monitor" => 2,
        "advina-editor" => 3,
        "advina-viewer" => 4,
        _ => return None,
    };
    let now = crate::theme::Config::modified();
    CACHE.with_borrow_mut(|c| {
        if !c.as_ref().is_some_and(|(when, _)| *when == now) {
            let p = Palette::from_config(&crate::theme::Config::load());
            let handle = |text: String| svg::Handle::from_memory(text.into_bytes());
            *c = Some((now, [handle(store_svg(&p)), handle(terminal_svg(&p)), handle(sys_monitor_svg(&p)), handle(editor_svg(&p)), handle(viewer_svg(&p))]));
        }
        c.as_ref().map(|(_, h)| h[i].clone())
    })
}

/// The System Monitor icon's SVG, styled like the Terminal: the pulse line
/// in the accent, the base line a darker tint.
pub fn sys_monitor_svg(p: &Palette) -> String {
    let a = p.accent;
    let shade = |k: f32| Palette::hex_of(Color { r: a.r * k, g: a.g * k, b: a.b * k, a: 1.0 });
    // Keep in step with assets/advina-sys-monitor.svg.
    include_str!("../../assets/advina-sys-monitor.svg")
        .replace("#8A6A55", &shade(0.6))
        .replace("#C08C70", &shade(0.8))
        .replace("#E9B896", &Palette::hex_of(a))
        .replace("#24252F", &Palette::hex_of(p.s0))
}

/// The Text Editor icon's SVG, styled like the System Monitor.
pub fn editor_svg(p: &Palette) -> String {
    let a = p.accent;
    let shade = |k: f32| Palette::hex_of(Color { r: a.r * k, g: a.g * k, b: a.b * k, a: 1.0 });
    // Keep in step with assets/advina-editor.svg.
    include_str!("../../assets/advina-editor.svg")
        .replace("#8A6A55", &shade(0.6))
        .replace("#C08C70", &shade(0.8))
        .replace("#E9B896", &Palette::hex_of(a))
        .replace("#24252F", &Palette::hex_of(p.s0))
}

/// The Image Viewer icon's SVG, styled like the Text Editor.
pub fn viewer_svg(p: &Palette) -> String {
    let a = p.accent;
    let shade = |k: f32| Palette::hex_of(Color { r: a.r * k, g: a.g * k, b: a.b * k, a: 1.0 });
    // Keep in step with assets/advina-viewer.svg.
    include_str!("../../assets/advina-viewer.svg")
        .replace("#8A6A55", &shade(0.6))
        .replace("#C08C70", &shade(0.8))
        .replace("#E9B896", &Palette::hex_of(a))
        .replace("#24252F", &Palette::hex_of(p.s0))
}

/// The Terminal icon's SVG: the prompt in the accent, its frame a darker
/// shade of it, on the theme's darkest surface.
pub fn terminal_svg(p: &Palette) -> String {
    let a = p.accent;
    let frame = Palette::hex_of(Color { r: a.r * 0.6, g: a.g * 0.6, b: a.b * 0.6, a: 1.0 });
    // Keep in step with assets/advina-terminal.svg.
    include_str!("../../assets/advina-terminal.svg")
        .replace("#8A6A55", &frame)
        .replace("#E9B896", &Palette::hex_of(a))
        .replace("#24252F", &Palette::hex_of(p.s0))
}

/// The Store icon's SVG, styled like the Terminal: a frame in a darker
/// shade of the accent, the theme's darkest surface, and a bag striped in
/// the accent with a lighter and a darker tint of it.
pub fn store_svg(p: &Palette) -> String {
    let a = p.accent;
    let shade = |k: f32| Palette::hex_of(Color { r: (a.r * k).min(1.0), g: (a.g * k).min(1.0), b: (a.b * k).min(1.0), a: 1.0 });
    let light = Palette::hex_of(Color { r: a.r + (1.0 - a.r) * 0.45, g: a.g + (1.0 - a.g) * 0.45, b: a.b + (1.0 - a.b) * 0.45, a: 1.0 });
    // Keep in step with assets/advina-store.svg.
    include_str!("../../assets/advina-store.svg")
        .replace("#8A6A55", &shade(0.6))
        .replace("#F4D8C4", &light)
        .replace("#C08C70", &shade(0.8))
        .replace("#E9B896", &Palette::hex_of(a))
        .replace("#24252F", &Palette::hex_of(p.s0))
}

pub fn icon<'a>(path: &str, color: Color, size: f32) -> Svg<'a> {
    let svg_text = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="{}"/></svg>"#,
        Palette::hex_of(color),
        path
    );
    svg(svg::Handle::from_memory(svg_text.into_bytes())).width(size).height(size)
}

/// Filled variant, for play/pause style glyphs.
pub fn icon_filled<'a>(path: &str, color: Color, size: f32) -> Svg<'a> {
    let svg_text = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="{}"><path d="{}"/></svg>"#,
        Palette::hex_of(color),
        path
    );
    svg(svg::Handle::from_memory(svg_text.into_bytes())).width(size).height(size)
}

// ---------- styles

pub fn card(bg: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border { radius: radius.into(), ..Border::default() },
        ..container::Style::default()
    }
}

/// Popups (quick panel, music, power, menu…) follow the bar's
/// transparency setting, never below 25 % so the text stays readable.
/// Read again at most every 2 s, so the notifications (always running)
/// follow the slider too.
pub fn popup_alpha() -> f32 {
    use std::time::{Duration, Instant};
    static ALPHA: std::sync::Mutex<Option<(Instant, f32)>> = std::sync::Mutex::new(None);
    let mut a = ALPHA.lock().unwrap_or_else(|e| e.into_inner());
    match *a {
        Some((at, v)) if at.elapsed() < Duration::from_secs(2) => v,
        _ => {
            let v = (crate::theme::Config::load().panel_opacity.min(100) as f32 / 100.0).max(0.25);
            *a = Some((Instant::now(), v));
            v
        }
    }
}

/// Menus and dialogs drawn over a window's content: nearly opaque.
pub fn dialog_style(p: Palette, radius: f32) -> impl Fn(&Theme) -> container::Style {
    styled_panel(p, radius, 0.96, true)
}

pub fn panel_style(p: Palette, radius: f32) -> impl Fn(&Theme) -> container::Style {
    // No shadow: a popup fills its surface, so the shadow could only darken
    // the rounded corners into a square.
    styled_panel(p, radius, popup_alpha(), false)
}

pub fn styled_panel(p: Palette, radius: f32, alpha: f32, shadow: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.panel_alpha(alpha))),
        text_color: Some(p.text),
        border: Border { radius: radius.into(), ..Border::default() },
        shadow: if shadow { Shadow { color: Color { a: 0.4, ..Color::BLACK }, offset: iced::Vector::new(0.0, 12.0), blur_radius: 30.0 } } else { Shadow::default() },
        ..container::Style::default()
    }
}

/// A pill button: `on` uses the accent colour, otherwise `idle`.
pub fn pill(p: Palette, on: bool, idle: Color, radius: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let base = if on { p.accent } else { idle };
        let bg = match status {
            button::Status::Hovered if !on => p.s2,
            _ => base,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if on { p.s1 } else { p.text },
            border: Border { radius: radius.into(), ..Border::default() },
            ..button::Style::default()
        }
    }
}

pub fn transparent_bg<S>(_: &S, theme: &Theme) -> iced::theme::Style {
    iced::theme::Style { background_color: Color::TRANSPARENT, text_color: theme.palette().text }
}

// ---------- popup windows

use iced_layershell::reexport::{Anchor, KeyboardInteractivity};
use iced_layershell::settings::{LayerShellSettings, Settings};

/// Settings for a popup anchored to a screen edge. `margin` is (top, right, bottom, left).
pub fn popup_settings(mut anchor: Anchor, size: (u32, u32), mut margin: (i32, i32, i32, i32), keyboard: KeyboardInteractivity) -> Settings {
    let cfg = crate::theme::Config::load();
    // Corner popups open next to the bar, wherever it is.
    let corner = anchor.contains(Anchor::Top) && !anchor.contains(Anchor::Bottom) && (anchor.contains(Anchor::Left) || anchor.contains(Anchor::Right));
    if corner && cfg.bar_at_bottom() {
        anchor = (anchor - Anchor::Top) | Anchor::Bottom;
        margin = (margin.2, margin.1, margin.0, margin.3);
    }
    if corner && cfg.bar_position == "left" && anchor.contains(Anchor::Right) {
        anchor = (anchor - Anchor::Right) | Anchor::Left;
        margin = (margin.0, margin.3, margin.2, margin.1);
    }
    let font = cfg.font;
    Settings {
        default_font: iced::Font::with_name(Box::leak(font.into_boxed_str())),
        antialiasing: true,
        layer_settings: LayerShellSettings {
            anchor,
            size: Some(size),
            margin,
            exclusive_zone: 0,
            keyboard_interactivity: keyboard,
            layer: iced_layershell::reexport::Layer::Overlay,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Escape closes any popup.
pub fn escape_closes(event: &iced::keyboard::Event) -> bool {
    matches!(
        event,
        iced::keyboard::Event::KeyPressed { key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape), .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_keeps_the_shape() {
        // A full wave of turning (2π / n) gives back the same outline.
        let n = 12;
        let a = scallop_points_turned(0.0, 0.0, 100.0, n, 0.1, 0.0);
        let b = scallop_points_turned(0.0, 0.0, 100.0, n, 0.1, std::f32::consts::TAU / n as f32);
        for (p, q) in a.iter().zip(&b) {
            assert!((p.x - q.x).abs() < 1e-3 && (p.y - q.y).abs() < 1e-3);
        }
        // Half a wave moves the bumps.
        let c = scallop_points_turned(0.0, 0.0, 100.0, n, 0.1, std::f32::consts::PI / n as f32);
        assert!(a.iter().zip(&c).any(|(p, q)| (p.x - q.x).abs() > 1.0));
    }
}

#[cfg(test)]
mod logo_tests {
    #[test]
    fn themed_icons_take_the_accent() {
        let mut cfg = crate::theme::Config::default();
        cfg.accent = "#A6D9B5".into();
        let p = crate::theme::Palette::from_config(&cfg);
        let store = super::store_svg(&p);
        let term = super::terminal_svg(&p);
        assert!(!store.contains("#E9B896") && !store.contains("#24252F"));
        assert!(term.contains(&crate::theme::Palette::hex_of(p.accent)) && !term.contains("#E9B896"));
        std::fs::write(std::env::temp_dir().join("advina-store-test.svg"), store).unwrap();
        std::fs::write(std::env::temp_dir().join("advina-terminal-test.svg"), term).unwrap();
        let mon = super::sys_monitor_svg(&p);
        assert!(!mon.contains("#E9B896") && !mon.contains("#24252F"));
        std::fs::write(std::env::temp_dir().join("advina-sys-monitor-test.svg"), mon).unwrap();
    }

    #[test]
    fn logo_takes_the_accent() {
        let svg = super::logo_svg(crate::theme::hex("#A6D9B5"));
        assert!(svg.contains("#A6D9B5"), "light star is the accent");
        assert!(!svg.contains("#704C3B") && !svg.contains("#8E6651") && !svg.contains("#C9A189"), "no brown left");
    }
}
