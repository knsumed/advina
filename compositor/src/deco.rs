//! Title bars drawn by the compositor: close, minimize and fullscreen on the
//! left, the title in the middle, in the desktop's colours.
//!
//! Apps that accept it (most Qt, Electron, terminal and Firefox windows) get
//! this bar; GTK apps keep their own header bar.

use std::cell::RefCell;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::element::memory::MemoryRenderBuffer,
    },
    desktop::Window,
    reexports::wayland_protocols::xdg::{
        decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode,
        shell::server::xdg_toplevel,
    },
    utils::{Logical, Point, Rectangle, Transform},
    wayland::{compositor::with_states, shell::xdg::XdgToplevelSurfaceData},
};

use crate::{grabs::resize_grab::ResizeEdge, theme::Theme};

/// Height of the title bar.
pub const TITLE_H: i32 = 38;
/// Invisible margin around a window that resizes it.
pub const EDGE: i32 = 14;
/// Near a corner, a side edge counts as the corner, so corners are easy to catch.
const CORNER: f64 = 24.0;
const RADIUS: f32 = WINDOW_RADIUS;
const BUTTON_R: f32 = 8.0;
const BUTTON_GAP: f32 = 24.0;
const BUTTON_X0: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Close,
    Minimize,
    Fullscreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Button(Button),
    Title,
    Edge(ResizeEdge),
}

/// Does this window use our title bar?
pub fn has_titlebar(window: &Window) -> bool {
    if let Some(x) = window.x11_surface() {
        // X11 apps that draw their own header say so; the rest get ours.
        return !x.is_decorated() && !x.is_fullscreen();
    }
    let Some(t) = window.toplevel() else { return false };
    let state = t.current_state();
    state.decoration_mode == Some(DecorationMode::ServerSide) && !state.states.contains(xdg_toplevel::State::Fullscreen)
}

/// Windows made of frosted glass: the wallpaper shows through them, blurred.
pub fn is_glass(window: &Window) -> bool {
    window.toplevel().is_some() && GLASS_APPS.contains(&crate::appicon::app_id(window).as_str())
}

const GLASS_APPS: [&str; 1] = ["advina-terminal"];

/// How much a glass window's title bar lets through (0-255).
const GLASS_ALPHA: u8 = 150;

pub fn title_of(window: &Window) -> String {
    if let Some(x) = window.x11_surface() {
        return x.title();
    }
    let Some(t) = window.toplevel() else { return String::new() };
    with_states(t.wl_surface(), |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .and_then(|d| d.lock().ok().and_then(|d| d.title.clone()))
            .unwrap_or_default()
    })
}

/// The title bar rectangle, given where the window's content starts.
pub fn titlebar_rect(loc: Point<i32, Logical>, width: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((loc.x, loc.y - TITLE_H).into(), (width, TITLE_H).into())
}

/// What a point hits on this window's title bar or edges, if it has ours.
pub fn decorated_hit(window: &Window, pos: Point<f64, Logical>) -> Option<Hit> {
    if !has_titlebar(window) {
        return None;
    }
    let size = window.geometry().size;
    let maximized = crate::render::is_maximized(window);
    match hit(pos, size.w, size.h, true) {
        Some(Hit::Edge(_)) if maximized => None,
        other => other,
    }
}

/// The cursor-theme name of the arrow for resizing from `edge`.
pub fn edge_cursor(edge: ResizeEdge) -> &'static str {
    match edge {
        e if e == ResizeEdge::TOP_LEFT => "nw-resize",
        e if e == ResizeEdge::TOP_RIGHT => "ne-resize",
        e if e == ResizeEdge::BOTTOM_LEFT => "sw-resize",
        e if e == ResizeEdge::BOTTOM_RIGHT => "se-resize",
        e if e == ResizeEdge::TOP => "n-resize",
        e if e == ResizeEdge::BOTTOM => "s-resize",
        e if e == ResizeEdge::LEFT => "w-resize",
        _ => "e-resize",
    }
}

/// What a point hits on a decorated window (`pos` relative to the window's content).
pub fn hit(pos: Point<f64, Logical>, width: i32, height: i32, titlebar: bool) -> Option<Hit> {
    let (x, y) = (pos.x, pos.y);
    let top = if titlebar { -(TITLE_H as f64) } else { 0.0 };
    let (w, h, e) = (width as f64, height as f64, EDGE as f64);
    if x < -e || x > w + e || y < top - e || y > h + e {
        return None;
    }
    let mut edge = ResizeEdge::empty();
    if x < 0.0 {
        edge |= ResizeEdge::LEFT;
    }
    if x > w {
        edge |= ResizeEdge::RIGHT;
    }
    if y < top {
        edge |= ResizeEdge::TOP;
    }
    if y > h {
        edge |= ResizeEdge::BOTTOM;
    }
    let side = edge.intersects(ResizeEdge::LEFT | ResizeEdge::RIGHT);
    let flat = edge.intersects(ResizeEdge::TOP | ResizeEdge::BOTTOM);
    if side && !flat {
        if y < top + CORNER {
            edge |= ResizeEdge::TOP;
        } else if y > h - CORNER {
            edge |= ResizeEdge::BOTTOM;
        }
    } else if flat && !side {
        if x < CORNER {
            edge |= ResizeEdge::LEFT;
        } else if x > w - CORNER {
            edge |= ResizeEdge::RIGHT;
        }
    }
    if !edge.is_empty() {
        return Some(Hit::Edge(edge));
    }
    if titlebar && y < 0.0 {
        let cy = -(TITLE_H as f64) / 2.0;
        for (i, b) in [Button::Close, Button::Minimize, Button::Fullscreen].into_iter().enumerate() {
            let cx = (BUTTON_X0 + i as f32 * BUTTON_GAP) as f64;
            if (x - cx).powi(2) + (y - cy).powi(2) <= ((BUTTON_R + 3.0) as f64).powi(2) {
                return Some(Hit::Button(b));
            }
        }
        return Some(Hit::Title);
    }
    None
}

/// Cached title bar picture for one window.
#[derive(Default)]
pub struct DecoCache {
    key: Option<(i32, String, bool, Option<Button>, u64, bool)>,
    pub buffer: Option<MemoryRenderBuffer>,
}

pub type DecoState = RefCell<DecoCache>;

/// The title bar picture for this window (redrawn only when something changed).
pub fn titlebar_buffer(window: &Window, focused: bool, hover: Option<Button>, theme: &Theme, font: Option<&fontdue::Font>) -> Option<MemoryRenderBuffer> {
    if !has_titlebar(window) {
        return None;
    }
    let width = window.geometry().size.w.max(1);
    let title = title_of(window);
    let cache = window.user_data().get_or_insert(DecoState::default);
    let mut cache = cache.borrow_mut();
    let glass = is_glass(window);
    let key = (width, title.clone(), focused, hover, theme.generation, glass);
    if cache.key.as_ref() != Some(&key) {
        let mut themed;
        let theme = if glass {
            themed = theme.clone();
            themed.s1[3] = GLASS_ALPHA;
            &themed
        } else {
            theme
        };
        let pixels = paint(width, &title, focused, hover, theme, font);
        cache.buffer = Some(MemoryRenderBuffer::from_slice(&pixels, Fourcc::Abgr8888, (width, TITLE_H), 1, Transform::Normal, None));
        cache.key = Some(key);
    }
    cache.buffer.clone()
}

/// Draw the bar: rounded top corners, three round buttons, centred title.
/// Pixels are premultiplied RGBA.
pub fn paint(width: i32, title: &str, focused: bool, hover: Option<Button>, theme: &Theme, font: Option<&fontdue::Font>) -> Vec<u8> {
    let (w, h) = (width as usize, TITLE_H as usize);
    let mut px = vec![0u8; w * h * 4];
    let bg = theme.s1;
    // Background with rounded top corners.
    for y in 0..h {
        for x in 0..w {
            let cov = corner_coverage(x as f32 + 0.5, y as f32 + 0.5, w as f32);
            blend(&mut px, w, x, y, bg, cov);
        }
    }
    // Buttons.
    let cy = h as f32 / 2.0;
    for (i, b) in [Button::Close, Button::Minimize, Button::Fullscreen].into_iter().enumerate() {
        let cx = BUTTON_X0 + i as f32 * BUTTON_GAP;
        let hovered = hover == Some(b);
        let fill = match (b, focused, hovered) {
            (_, _, true) => theme.accent,
            (Button::Close, true, _) => theme.accent,
            _ => theme.s2,
        };
        circle(&mut px, w, h, cx, cy, BUTTON_R, fill);
        // Small glyph inside, visible on hover (like the mockup).
        if hovered {
            let ink = theme.s1;
            match b {
                Button::Close => {
                    line(&mut px, w, h, (cx - 3.0, cy - 3.0), (cx + 3.0, cy + 3.0), 1.6, ink);
                    line(&mut px, w, h, (cx - 3.0, cy + 3.0), (cx + 3.0, cy - 3.0), 1.6, ink);
                }
                Button::Minimize => line(&mut px, w, h, (cx - 3.5, cy), (cx + 3.5, cy), 1.6, ink),
                Button::Fullscreen => {
                    line(&mut px, w, h, (cx - 3.0, cy + 3.0), (cx + 3.0, cy - 3.0), 1.6, ink);
                    line(&mut px, w, h, (cx + 0.5, cy - 3.0), (cx + 3.0, cy - 3.0), 1.6, ink);
                    line(&mut px, w, h, (cx + 3.0, cy - 3.0), (cx + 3.0, cy - 0.5), 1.6, ink);
                    line(&mut px, w, h, (cx - 3.0, cy + 0.5), (cx - 3.0, cy + 3.0), 1.6, ink);
                    line(&mut px, w, h, (cx - 3.0, cy + 3.0), (cx - 0.5, cy + 3.0), 1.6, ink);
                }
            }
        }
    }
    // Title.
    if let Some(font) = font {
        let color = if focused { theme.text } else { theme.muted };
        let left = (BUTTON_X0 + 3.0 * BUTTON_GAP) as usize;
        text(&mut px, w, h, title, font, 14.0, color, left);
    }
    px
}

fn corner_coverage(x: f32, y: f32, w: f32) -> f32 {
    let r = RADIUS;
    let cx = if x < r { r } else if x > w - r { w - r } else { return 1.0 };
    if y > r {
        return 1.0;
    }
    let d = ((x - cx).powi(2) + (y - r).powi(2)).sqrt();
    (r - d + 0.5).clamp(0.0, 1.0)
}

pub fn blend(px: &mut [u8], w: usize, x: usize, y: usize, c: [u8; 4], cov: f32) {
    if cov <= 0.0 {
        return;
    }
    let i = (y * w + x) * 4;
    let a = cov * c[3] as f32 / 255.0;
    for k in 0..3 {
        px[i + k] = (c[k] as f32 * a + px[i + k] as f32 * (1.0 - a)).round() as u8;
    }
    px[i + 3] = (255.0 * a + px[i + 3] as f32 * (1.0 - a)).round() as u8;
}

pub fn circle(px: &mut [u8], w: usize, h: usize, cx: f32, cy: f32, r: f32, c: [u8; 4]) {
    let (x0, x1) = (((cx - r - 1.0).max(0.0)) as usize, ((cx + r + 1.0) as usize).min(w - 1));
    let (y0, y1) = (((cy - r - 1.0).max(0.0)) as usize, ((cy + r + 1.0) as usize).min(h - 1));
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            blend(px, w, x, y, c, (r - d + 0.5).clamp(0.0, 1.0));
        }
    }
}

pub fn line(px: &mut [u8], w: usize, h: usize, a: (f32, f32), b: (f32, f32), width: f32, c: [u8; 4]) {
    let (x0, x1) = (a.0.min(b.0) - width, a.0.max(b.0) + width);
    let (y0, y1) = (a.1.min(b.1) - width, a.1.max(b.1) + width);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    for y in (y0.max(0.0) as usize)..=((y1 as usize).min(h - 1)) {
        for x in (x0.max(0.0) as usize)..=((x1 as usize).min(w - 1)) {
            let (px_, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let t = (((px_ - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0);
            let d = ((px_ - a.0 - t * dx).powi(2) + (py - a.1 - t * dy).powi(2)).sqrt();
            blend(px, w, x, y, c, (width / 2.0 - d + 0.5).clamp(0.0, 1.0));
        }
    }
}

/// Centred text, cut with "…" when it does not fit between the buttons.
#[allow(clippy::too_many_arguments)]
pub fn text(px: &mut [u8], w: usize, h: usize, s: &str, font: &fontdue::Font, size: f32, color: [u8; 4], left: usize) {
    let space = w.saturating_sub(left * 2);
    let mut chars: Vec<char> = s.chars().collect();
    let width_of = |cs: &[char]| cs.iter().map(|c| font.metrics(*c, size).advance_width).sum::<f32>();
    while !chars.is_empty() && width_of(&chars) > space as f32 {
        chars.pop();
        if let Some(last) = chars.last_mut() {
            *last = '…';
        }
    }
    let total = width_of(&chars);
    let mut pen = (w as f32 - total) / 2.0;
    let baseline = h as f32 / 2.0 + size * 0.36;
    for c in chars {
        let (m, bitmap) = font.rasterize(c, size);
        let gx = (pen + m.xmin as f32).round() as i32;
        let gy = (baseline - m.height as f32 - m.ymin as f32).round() as i32;
        for row in 0..m.height {
            for col in 0..m.width {
                let (x, y) = (gx + col as i32, gy + row as i32);
                if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                    blend(px, w, x as usize, y as usize, color, bitmap[row * m.width + col] as f32 / 255.0);
                }
            }
        }
        pen += m.advance_width;
    }
}

/// Load the desktop font (Outfit by default) through fontconfig.
pub fn load_font(family: &str) -> Option<fontdue::Font> {
    let path = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", &format!("{family}:weight=500")])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())?;
    let data = std::fs::read(path.trim()).ok()?;
    fontdue::Font::from_bytes(data, fontdue::FontSettings::default()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_are_on_the_left() {
        let y = -(TITLE_H as f64) / 2.0;
        assert_eq!(hit((BUTTON_X0 as f64, y).into(), 400, 300, true), Some(Hit::Button(Button::Close)));
        assert_eq!(hit(((BUTTON_X0 + BUTTON_GAP) as f64, y).into(), 400, 300, true), Some(Hit::Button(Button::Minimize)));
        assert_eq!(hit(((BUTTON_X0 + 2.0 * BUTTON_GAP) as f64, y).into(), 400, 300, true), Some(Hit::Button(Button::Fullscreen)));
        assert_eq!(hit((200.0, y).into(), 400, 300, true), Some(Hit::Title));
    }

    #[test]
    fn edges_resize() {
        assert_eq!(hit((-3.0, 100.0).into(), 400, 300, true), Some(Hit::Edge(ResizeEdge::LEFT)));
        assert_eq!(hit((403.0, 303.0).into(), 400, 300, true), Some(Hit::Edge(ResizeEdge::BOTTOM_RIGHT)));
        assert_eq!(hit((200.0, 100.0).into(), 400, 300, true), None);
    }

    #[test]
    fn paints_rounded_corner() {
        let t = Theme::load();
        let px = paint(200, "Files", true, None, &t, None);
        assert_eq!(px[3], 0, "top-left pixel is transparent");
        assert_eq!(px[(20 * 200 + 100) * 4 + 3], 255, "middle is opaque");
    }
}

// ---------- border, rounded corners and shadow around every window

/// Border width of the active window (accent colour) and of the others.
pub const BORDER_ACTIVE: i32 = 3;
pub const BORDER_IDLE: i32 = 3;
/// Inner corner radius of whole windows. With a 3 px border the outside is
/// rounded at 10 px, the largest that still hides the app's own square
/// corner (outer radius × (1 − 1/√2) must stay under the border width).
pub const WINDOW_RADIUS: f32 = 7.0;
/// How far the shadow spreads.
pub const SHADOW: i32 = 28;

/// The frame drawn on top of a window: a rounded border whose inside curve
/// also hides the square corners of the app, so the window looks rounded.
/// `size` is the window rectangle (title bar included); the picture is
/// `size + 2*border` and goes at `-border`.
pub fn paint_frame(w: i32, h: i32, border: i32, color: [u8; 4]) -> Vec<u8> {
    let (bw, fw, fh) = (border as f32, (w + 2 * border) as usize, (h + 2 * border) as usize);
    let mut px = vec![0u8; fw * fh * 4];
    let r_in = WINDOW_RADIUS;
    let r_out = WINDOW_RADIUS + bw;
    let reach = (r_out.ceil() as usize + 1).min(fw / 2).min(fh / 2);
    let mut visit = |x: usize, y: usize| {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        // Distance outside the outer rounded rect, and inside the inner one.
        let outer = rounded_rect_sdf(fx, fy, 0.0, 0.0, fw as f32, fh as f32, r_out);
        let inner = rounded_rect_sdf(fx, fy, bw, bw, fw as f32 - bw, fh as f32 - bw, r_in);
        let cov = (0.5 - outer).clamp(0.0, 1.0) * (0.5 + inner).clamp(0.0, 1.0);
        blend(&mut px, fw, x, y, color, cov);
    };
    // Only the border band and the corners need work.
    for y in 0..fh {
        let near_edge_y = y < reach || y >= fh - reach;
        if near_edge_y {
            for x in 0..fw {
                visit(x, y);
            }
        } else {
            for x in (0..reach).chain(fw - reach..fw) {
                visit(x, y);
            }
        }
    }
    px
}

/// Soft shadow under a window of `w`×`h`; the picture is `size + 2*SHADOW`
/// and goes at `-SHADOW` (a little lower, see render.rs).
pub fn paint_shadow(w: i32, h: i32, strength: f32) -> Vec<u8> {
    let s = SHADOW as f32;
    let (sw, sh) = ((w + 2 * SHADOW) as usize, (h + 2 * SHADOW) as usize);
    let mut px = vec![0u8; sw * sh * 4];
    let reach = (SHADOW as usize + WINDOW_RADIUS as usize + 2).min(sw / 2).min(sh / 2);
    let mut visit = |x: usize, y: usize| {
        let d = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, s, s, sw as f32 - s, sh as f32 - s, WINDOW_RADIUS);
        if d > 0.0 {
            let t = (1.0 - d / s).clamp(0.0, 1.0);
            let a = strength * t * t * t;
            let i = (y * sw + x) * 4;
            px[i + 3] = (a * 255.0) as u8; // black, premultiplied
        }
    };
    for y in 0..sh {
        if y < reach || y >= sh - reach {
            for x in 0..sw {
                visit(x, y);
            }
        } else {
            for x in (0..reach).chain(sw - reach..sw) {
                visit(x, y);
            }
        }
    }
    px
}

/// Signed distance to a rounded rectangle (negative inside).
pub fn rounded_rect_sdf(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let cx = (x0 + x1) / 2.0;
    let cy = (y0 + y1) / 2.0;
    let hx = (x1 - x0) / 2.0 - r;
    let hy = (y1 - y0) / 2.0 - r;
    let qx = (x - cx).abs() - hx;
    let qy = (y - cy).abs() - hy;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

#[derive(Default)]
pub struct FrameCache {
    frame_key: Option<(i32, i32, i32, [u8; 4])>,
    pub frame: Option<MemoryRenderBuffer>,
    shadow_key: Option<(i32, i32, bool)>,
    pub shadow: Option<MemoryRenderBuffer>,
}

pub type FrameState = RefCell<FrameCache>;

/// Border and shadow pictures for a window rectangle of `w`×`h`.
pub fn frame_buffers(window: &Window, w: i32, h: i32, focused: bool, theme: &Theme) -> (MemoryRenderBuffer, MemoryRenderBuffer) {
    let cache = window.user_data().get_or_insert(FrameState::default);
    let mut c = cache.borrow_mut();
    let border = if focused { BORDER_ACTIVE } else { BORDER_IDLE };
    let color = if focused { theme.accent } else { theme.s2 };
    let fk = (w, h, border, color);
    if c.frame_key != Some(fk) {
        let px = paint_frame(w, h, border, color);
        c.frame = Some(MemoryRenderBuffer::from_slice(&px, Fourcc::Abgr8888, (w + 2 * border, h + 2 * border), 1, Transform::Normal, None));
        c.frame_key = Some(fk);
    }
    let sk = (w, h, focused);
    if c.shadow_key != Some(sk) {
        let px = paint_shadow(w, h, if focused { 0.55 } else { 0.35 });
        c.shadow = Some(MemoryRenderBuffer::from_slice(&px, Fourcc::Abgr8888, (w + 2 * SHADOW, h + 2 * SHADOW), 1, Transform::Normal, None));
        c.shadow_key = Some(sk);
    }
    (c.frame.clone().unwrap(), c.shadow.clone().unwrap())
}

/// When the window appeared, for the fade-in.
pub struct OpenedAt(pub std::time::Instant);

/// Set when advina asks the window to close, for the fade-out.
#[derive(Default)]
pub struct ClosingAt(pub std::cell::Cell<Option<std::time::Instant>>);

pub const OPEN_ANIM: f32 = 0.24;
pub const CLOSE_ANIM: f32 = 0.16;

/// Start the closing animation. False if it is already running.
pub fn start_closing(window: &Window) -> bool {
    let c = window.user_data().get_or_insert(ClosingAt::default);
    if c.0.get().is_some_and(|at| at.elapsed().as_secs_f32() < 1.2) {
        return false;
    }
    c.0.set(Some(std::time::Instant::now()));
    true
}

/// Set when a window is minimized (true) or brought back (false).
#[derive(Default)]
pub struct MinimizeAnim(pub std::cell::Cell<Option<(std::time::Instant, bool)>>);

/// How long a minimized window may stay on screen going away (the
/// slowest Magic Lamp, with room to spare).
const MINIMIZE_MAX: f32 = 2.0;
/// How far (logical px) a minimized window drops while it goes away.
const MINIMIZE_DROP: f32 = 48.0;

pub fn start_minimizing(window: &Window) -> bool {
    let m = window.user_data().get_or_insert(MinimizeAnim::default);
    if m.0.get().is_some_and(|(at, away)| away && at.elapsed().as_secs_f32() < MINIMIZE_MAX) {
        return false;
    }
    m.0.set(Some((std::time::Instant::now(), true)));
    true
}

pub fn start_restoring(window: &Window) {
    window.user_data().get_or_insert(MinimizeAnim::default).0.set(Some((std::time::Instant::now(), false)));
}

/// Forget the minimize animation (the window is now really put away).
pub fn end_minimizing(window: &Window) {
    if let Some(m) = window.user_data().get::<MinimizeAnim>() {
        m.0.set(None);
    }
}

/// True while a minimized window is still on screen, fading out.
pub fn is_minimizing(window: &Window) -> bool {
    window.user_data().get::<MinimizeAnim>().and_then(|m| m.0.get()).is_some_and(|(at, away)| away && at.elapsed().as_secs_f32() < MINIMIZE_MAX)
}

/// Magic Lamp: how far into the lamp the window is (0: as it is, 1: gone),
/// while it is going away or coming back; `None` otherwise.
pub fn lamp_progress(window: &Window, secs: f32) -> Option<f64> {
    let m = window.user_data().get::<MinimizeAnim>()?;
    let (at, away) = m.0.get()?;
    let s = at.elapsed().as_secs_f32();
    let t = (s / secs.max(0.05)).clamp(0.0, 1.0) as f64;
    if away {
        return (s < MINIMIZE_MAX).then_some(t);
    }
    if t < 1.0 {
        return Some(1.0 - t);
    }
    m.0.set(None);
    None
}

/// Going away (closing or minimizing): not focusable or clickable.
pub fn is_hiding(window: &Window) -> bool {
    is_closing(window) || is_minimizing(window)
}

/// Opacity, size (1.0 = normal) and vertical offset of a window right now.
/// Opening: fades in while growing from 95 %. Closing: fades out while
/// shrinking to 95 %, then stays hidden until the app is gone (or shows
/// again after a second if the app decided not to close, e.g. to ask about
/// unsaved work). Minimizing: fades out, shrinks to 90 % and drops a little;
/// bringing it back does the opposite.
pub fn window_anim(window: &Window, theme: &crate::theme::Theme) -> (f32, f64, i32) {
    let ud = window.user_data();
    if let Some(c) = ud.get::<ClosingAt>() {
        if let Some(at) = c.0.get() {
            let s = at.elapsed().as_secs_f32();
            if s < 1.2 {
                let t = (s / CLOSE_ANIM).clamp(0.0, 1.0);
                let e = t * t;
                return (1.0 - e, 1.0 - 0.05 * e as f64, 0);
            }
            c.0.set(None);
        }
    }
    if let Some(m) = ud.get::<MinimizeAnim>() {
        match (m.0.get(), theme.minimize_animation.as_str()) {
            (Some((at, away)), "fade") => {
                let s = at.elapsed().as_secs_f32();
                let t = (s / theme.minimize_secs).clamp(0.0, 1.0);
                if away && s < MINIMIZE_MAX {
                    let e = t * t * (3.0 - 2.0 * t);
                    return (1.0 - e, 1.0 - 0.1 * e as f64, (MINIMIZE_DROP * e) as i32);
                }
                if !away && t < 1.0 {
                    let e = 1.0 - (1.0 - t).powi(3);
                    return (e, 0.9 + 0.1 * e as f64, (MINIMIZE_DROP * (1.0 - e)) as i32);
                }
                m.0.set(None);
            }
            // Magic Lamp is drawn by render.rs.
            (Some(_), "lamp") => return (1.0, 1.0, 0),
            (Some(_), _) => m.0.set(None),
            (None, _) => {}
        }
    }
    let at = ud.get_or_insert(|| OpenedAt(std::time::Instant::now())).0;
    let t = (at.elapsed().as_secs_f32() / OPEN_ANIM).clamp(0.0, 1.0);
    let e = 1.0 - (1.0 - t).powi(3);
    (e, 0.95 + 0.05 * e as f64, 0)
}

/// True while the window is (or is about to be) hidden by a close.
pub fn is_closing(window: &Window) -> bool {
    window.user_data().get::<ClosingAt>().and_then(|c| c.0.get()).is_some_and(|at| at.elapsed().as_secs_f32() < 1.2)
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    #[test]
    fn frame_is_rounded_and_hollow() {
        let (w, h, b) = (200, 120, 3);
        let px = paint_frame(w, h, b, [255, 0, 0, 255]);
        let fw = (w + 2 * b) as usize;
        let a = |x: usize, y: usize| px[(y * fw + x) * 4 + 3];
        assert_eq!(a(0, 0), 0, "outer corner is cut");
        assert_eq!(a(100, 1), 255, "top border is drawn");
        assert_eq!(a(100, 60), 0, "middle stays see-through");
        assert!(a(b as usize + 1, b as usize + 1) > 200, "inner corner hides the app's square corner");
    }
}
