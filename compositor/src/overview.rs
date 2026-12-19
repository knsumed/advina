//! Alt+Tab window switcher and the Super+A overview (every window of the
//! workspace side by side, workspaces on top to switch or drop windows on).

use std::time::Instant;

use smithay::{
    backend::renderer::{
        element::{surface::WaylandSurfaceRenderElement, utils::RescaleRenderElement, AsRenderElements},
        ImportAll, ImportMem, Renderer, Texture,
    },
    desktop::Window,
    output::Output,
    utils::{IsAlive, Logical, Point, Rectangle, Scale, Size},
};

use crate::{
    deco,
    overlay::{fade, Canvas},
    render::WmElement,
    state::{Wm, WORKSPACES},
};

/// Alt+Tab: the list stays fixed while it is open.
pub struct Switcher {
    pub items: Vec<Window>,
    pub index: usize,
    pub output: Output,
}

pub struct Overview {
    pub opened: Instant,
    pub output: Output,
    /// Item under the pointer or chosen with the arrows.
    pub selected: Option<usize>,
    /// Pressed on an item at this place (to tell a click from a drag).
    pub press: Option<(usize, Point<f64, Logical>)>,
    pub dragging: bool,
    pub pointer: Point<f64, Logical>,
}

// ---------- layout (pure, shared by drawing and clicking) ----------

pub const TILE_W: i32 = 128;
pub const TILE_H: i32 = 124;
const GAP: i32 = 12;
const PAD: i32 = 18;
/// Room under each overview window for its icon and title.
const OV_LABEL_H: i32 = 46;

/// Scale `size` down (never up) to fit in `into`, centred.
pub fn fit(size: Size<i32, Logical>, into: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
    if size.w <= 0 || size.h <= 0 || into.size.w <= 0 || into.size.h <= 0 {
        return Rectangle::new(into.loc, (0, 0).into());
    }
    let s = (into.size.w as f64 / size.w as f64).min(into.size.h as f64 / size.h as f64).min(1.0);
    let (w, h) = ((size.w as f64 * s).round() as i32, (size.h as f64 * s).round() as i32);
    Rectangle::new((into.loc.x + (into.size.w - w) / 2, into.loc.y + (into.size.h - h) / 2).into(), (w, h).into())
}

/// The switcher panel and its tiles, centred on a screen of `screen` size.
pub fn switcher_layout(screen: Size<i32, Logical>, n: usize) -> (Rectangle<i32, Logical>, Vec<Rectangle<i32, Logical>>) {
    let n = n.max(1) as i32;
    let max_w = (screen.w - 80).max(200);
    let mut tw = TILE_W;
    let need = n * TILE_W + (n - 1) * GAP + 2 * PAD;
    if need > max_w {
        tw = ((max_w - 2 * PAD - (n - 1) * GAP) / n).max(24);
    }
    let th = (TILE_H * tw / TILE_W).max(24);
    let pw = n * tw + (n - 1) * GAP + 2 * PAD;
    let ph = th + 2 * PAD;
    let panel = Rectangle::new(((screen.w - pw) / 2, (screen.h - ph) / 2).into(), (pw, ph).into());
    let tiles = (0..n)
        .map(|i| Rectangle::new((panel.loc.x + PAD + i * (tw + GAP), panel.loc.y + PAD).into(), (tw, th).into()))
        .collect();
    (panel, tiles)
}

pub struct OverviewLayout {
    pub pills: Vec<Rectangle<i32, Logical>>,
    pub windows: Vec<Rectangle<i32, Logical>>,
}

pub const PILL_W: i32 = 132;
pub const PILL_H: i32 = 78;

/// Workspace pills on top, windows in a grid below, inside `area`.
/// `sizes` include the title bar.
pub fn overview_layout(area: Rectangle<i32, Logical>, sizes: &[Size<i32, Logical>]) -> OverviewLayout {
    let k = WORKSPACES as i32;
    let total = k * PILL_W + (k - 1) * 16;
    let pills = (0..k)
        .map(|i| Rectangle::new((area.loc.x + (area.size.w - total) / 2 + i * (PILL_W + 16), area.loc.y + 22).into(), (PILL_W, PILL_H).into()))
        .collect();
    let top = area.loc.y + 22 + PILL_H + 34;
    let region = Rectangle::<i32, Logical>::new((area.loc.x + 56, top).into(), ((area.size.w - 112).max(1), (area.loc.y + area.size.h - 36 - top).max(1)).into());
    let n = sizes.len() as i32;
    let mut windows = Vec::new();
    if n > 0 {
        // Prefer more columns on wide screens.
        let aspect = region.size.w as f64 / region.size.h as f64;
        let mut cols = ((n as f64 * aspect / 1.4).sqrt().ceil() as i32).clamp(1, n);
        let mut rows = (n + cols - 1) / cols;
        while cols > 1 && (rows * cols - n) >= cols {
            cols -= 1;
            rows = (n + cols - 1) / cols;
        }
        let (cw, ch) = (region.size.w / cols, region.size.h / rows);
        for (i, size) in sizes.iter().enumerate() {
            let (r, c) = (i as i32 / cols, i as i32 % cols);
            let in_row = if r == rows - 1 { n - r * cols } else { cols };
            let shift = (cols - in_row) * cw / 2;
            let cell = Rectangle::new((region.loc.x + shift + c * cw + 14, region.loc.y + r * ch + 14).into(), ((cw - 28).max(1), (ch - 28 - OV_LABEL_H).max(1)).into());
            windows.push(fit(*size, cell));
        }
    }
    OverviewLayout { pills, windows }
}

/// Window size including our title bar.
pub fn full_size(w: &Window) -> Size<i32, Logical> {
    let s = w.geometry().size;
    let t = if deco::has_titlebar(w) { deco::TITLE_H } else { 0 };
    (s.w.max(1), (s.h + t).max(1)).into()
}

/// The close button drawn on the corner of a selected overview thumbnail.
pub fn close_button(r: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
    Rectangle::new((r.loc.x + r.size.w - 14, r.loc.y - 14).into(), (28, 28).into())
}

// ---------- state changes ----------

impl Wm {
    /// A compositor screen is open that takes the mouse and keyboard.
    pub fn modal(&self) -> bool {
        self.switcher.is_some() || self.overview.is_some() || self.shot.select.is_some()
    }

    /// Alt+Tab: top window first, then the minimized ones.
    pub fn switcher_start(&mut self, back: bool) {
        if self.switcher.is_none() {
            let mut items: Vec<Window> = self.space.elements().rev().cloned().collect();
            items.extend(self.minimized.iter().rev().filter(|(_, _, ws)| *ws == self.workspace).map(|(w, _, _)| w.clone()));
            if items.is_empty() {
                return;
            }
            let Some(output) = self.output() else { return };
            let n = items.len();
            let index = if n == 1 { 0 } else if back { n - 1 } else { 1 };
            self.overview = None;
            self.switcher = Some(Switcher { items, index, output });
        } else {
            self.switcher_step(if back { -1 } else { 1 });
        }
        self.redraw();
    }

    pub fn switcher_step(&mut self, by: i32) {
        if let Some(s) = self.switcher.as_mut() {
            let n = s.items.len() as i32;
            s.index = ((s.index as i32 + by).rem_euclid(n)) as usize;
        }
        self.redraw();
    }

    pub fn switcher_commit(&mut self) {
        let Some(s) = self.switcher.take() else { return };
        if let Some(w) = s.items.get(s.index).cloned() {
            self.activate(w);
        }
        self.redraw();
    }

    pub fn switcher_cancel(&mut self) {
        self.switcher = None;
        self.redraw();
    }

    /// Bring a window back if minimized, raise and focus it.
    pub fn activate(&mut self, w: Window) {
        if !w.alive() {
            return;
        }
        if let Some(i) = self.minimized.iter().position(|(m, _, _)| *m == w) {
            let (w, loc, _) = self.minimized.remove(i);
            if self.theme.animations {
                crate::deco::start_restoring(&w);
            }
            self.space.map_element(w, loc, true);
        } else if crate::deco::is_minimizing(&w) {
            crate::deco::start_restoring(&w);
        }
        self.show_desktop.clear();
        self.focus_window(Some(w));
    }

    /// Windows shown by the overview: the workspace's, then its minimized ones.
    pub fn overview_items(&self) -> Vec<(Window, bool)> {
        let mut v: Vec<(Window, bool)> = self.space.elements().map(|w| (w.clone(), false)).collect();
        v.extend(self.minimized.iter().filter(|(_, _, ws)| *ws == self.workspace).map(|(w, _, _)| (w.clone(), true)));
        v.retain(|(w, _)| w.alive());
        v
    }

    pub fn toggle_overview(&mut self) {
        if self.overview.take().is_some() {
            self.redraw();
            return;
        }
        let Some(output) = self.output() else { return };
        self.switcher = None;
        let pointer = self.seat.get_pointer().map(|p| p.current_location()).unwrap_or_default();
        let selected = if self.overview_items().is_empty() { None } else { Some(0) };
        self.overview = Some(Overview { opened: Instant::now(), output, selected, press: None, dragging: false, pointer });
        self.redraw();
    }

    /// The overview's layout in global coordinates.
    pub fn overview_geometry(&self) -> Option<(OverviewLayout, Vec<(Window, bool)>)> {
        let ov = self.overview.as_ref()?;
        let geo = self.space.output_geometry(&ov.output)?;
        let zone = smithay::desktop::layer_map_for_output(&ov.output).non_exclusive_zone();
        let area = Rectangle::new(geo.loc + zone.loc, zone.size);
        let items = self.overview_items();
        let sizes: Vec<_> = items.iter().map(|(w, _)| full_size(w)).collect();
        Some((overview_layout(area, &sizes), items))
    }

    /// Thumbnail and pill under a global point.
    pub fn overview_hit(&self, pos: Point<f64, Logical>) -> (Option<usize>, Option<usize>, bool) {
        let Some((layout, _)) = self.overview_geometry() else { return (None, None, false) };
        let p = pos.to_i32_round();
        let selected = self.overview.as_ref().and_then(|o| o.selected);
        let on_close = selected.and_then(|i| layout.windows.get(i)).map(|r| close_button(*r).contains(p)).unwrap_or(false);
        let item = layout.windows.iter().position(|r| r.contains(p));
        let pill = layout.pills.iter().position(|r| r.contains(p));
        (item, pill, on_close)
    }

    pub fn overview_motion(&mut self, pos: Point<f64, Logical>) {
        let (item, _, on_close) = self.overview_hit(pos);
        let Some(ov) = self.overview.as_mut() else { return };
        ov.pointer = pos;
        if let Some((_, at)) = ov.press {
            if (at.x - pos.x).abs() + (at.y - pos.y).abs() > 8.0 {
                ov.dragging = true;
            }
        } else if item.is_some() && !on_close {
            ov.selected = item;
        }
        self.redraw();
    }

    pub fn overview_button(&mut self, pressed: bool, left: bool) {
        let Some(pos) = self.overview.as_ref().map(|o| o.pointer) else { return };
        let (item, pill, on_close) = self.overview_hit(pos);
        if pressed {
            if !left {
                return;
            }
            if on_close {
                let items = self.overview_items();
                if let Some((w, _)) = self.overview.as_ref().and_then(|o| o.selected).and_then(|i| items.get(i)) {
                    close(w);
                }
                return;
            }
            if let Some(i) = item {
                if let Some(ov) = self.overview.as_mut() {
                    ov.press = Some((i, pos));
                    ov.selected = Some(i);
                }
            } else if let Some(k) = pill {
                self.switch_workspace(k);
                if let Some(ov) = self.overview.as_mut() {
                    ov.selected = None;
                }
            } else {
                self.overview = None;
            }
            self.redraw();
            return;
        }
        // Released.
        let Some(ov) = self.overview.as_mut() else { return };
        let press = ov.press.take();
        let dragging = std::mem::replace(&mut ov.dragging, false);
        let items = self.overview_items();
        if let Some((i, _)) = press {
            let Some((w, _)) = items.get(i).cloned() else { return };
            if dragging {
                if let Some(k) = pill {
                    self.move_window_to(&w, k);
                }
            } else if item == Some(i) {
                self.overview = None;
                self.activate(w);
            }
        }
        self.redraw();
    }

    /// Arrow keys in the overview move the choice in the grid.
    pub fn overview_arrow(&mut self, dx: i32, dy: i32) {
        let Some((layout, _)) = self.overview_geometry() else { return };
        let Some(ov) = self.overview.as_mut() else { return };
        let n = layout.windows.len();
        if n == 0 {
            return;
        }
        let cur = ov.selected.unwrap_or(0).min(n - 1);
        let c = mid(layout.windows[cur]);
        // The nearest thumbnail in that direction.
        let mut best: Option<(i64, usize)> = None;
        for (i, r) in layout.windows.iter().enumerate() {
            let p = mid(*r);
            let (ddx, ddy) = ((p.x - c.x) as i64, (p.y - c.y) as i64);
            let ahead = if dx != 0 { ddx * dx as i64 > 0 } else { ddy * dy as i64 > 0 };
            if i == cur || !ahead {
                continue;
            }
            let (along, across) = if dx != 0 { (ddx.abs(), ddy.abs()) } else { (ddy.abs(), ddx.abs()) };
            let score = along + across * 3;
            if best.map(|(s, _)| score < s).unwrap_or(true) {
                best = Some((score, i));
            }
        }
        if let Some((_, i)) = best {
            ov.selected = Some(i);
        } else if ov.selected.is_none() {
            ov.selected = Some(0);
        }
        self.redraw();
    }

    pub fn overview_enter(&mut self) {
        let items = self.overview_items();
        let chosen = self.overview.as_ref().and_then(|o| o.selected).and_then(|i| items.get(i)).map(|(w, _)| w.clone());
        self.overview = None;
        if let Some(w) = chosen {
            self.activate(w);
        }
        self.redraw();
    }

    /// Send any window (not only the focused one) to workspace `n`.
    pub fn move_window_to(&mut self, w: &Window, n: usize) {
        if n == self.workspace || n >= WORKSPACES {
            return;
        }
        if let Some(i) = self.minimized.iter().position(|(m, _, _)| m == w) {
            self.minimized[i].2 = n;
        } else {
            let loc = self.space.element_location(w).unwrap_or_default();
            self.space.unmap_elem(w);
            self.hidden[n].windows.push((w.clone(), loc));
            let top = self.top_window();
            self.focus_window(top);
        }
        self.redraw();
    }
}

fn mid(r: Rectangle<i32, Logical>) -> Point<i32, Logical> {
    Point::from((r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2))
}

pub fn close(w: &Window) {
    if let Some(t) = w.toplevel() {
        t.send_close();
    } else if let Some(x) = w.x11_surface() {
        let _ = x.close();
    }
}

// ---------- drawing ----------

/// A window drawn small: title bar and content, fitted into `rect`
/// (logical, relative to the screen).
fn thumbnail<R>(c: &mut Canvas<'_, R>, wm: &Wm, w: &Window, rect: Rectangle<i32, Logical>, alpha: f32)
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    let full = full_size(w);
    if rect.size.w <= 0 {
        return;
    }
    let s = rect.size.w as f64 / full.w as f64;
    let title = if deco::has_titlebar(w) { deco::TITLE_H } else { 0 };
    let t = (title as f64 * s).round() as i32;
    // Shadow-ish backing so light windows stand out from the wallpaper.
    c.panel(Rectangle::new(rect.loc - Point::from((4, 4)), (rect.size.w + 8, rect.size.h + 8).into()), 10.0, [0, 0, 0, 70], None, alpha);
    let content = rect.loc + Point::from((0, t));
    // Draw at full size with the content's corner at `origin`, then shrink around it.
    let origin = c.phys(content).to_i32_round();
    let loc = origin - w.geometry().loc.to_physical_precise_round(c.scale);
    let scale = c.scale;
    let elems = AsRenderElements::<R>::render_elements::<WaylandSurfaceRenderElement<R>>(w, c.renderer, loc, scale, alpha);
    c.extend(elems.into_iter().map(|e| WmElement::Scaled(RescaleRenderElement::from_element(e, origin, s))).collect());
    if title > 0 {
        if let Some(buf) = deco::titlebar_buffer(w, false, None, &wm.theme, wm.font.as_ref()) {
            let width = w.geometry().size.w.max(1);
            c.image(&buf, (width, title), Rectangle::new(rect.loc, (rect.size.w.max(1), t.max(1)).into()), alpha);
        }
    }
}

fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// The switcher, screenshot selection, toast and flash: above everything.
pub fn front_elements<R>(wm: &Wm, renderer: &mut R, output: &Output) -> Vec<WmElement<R>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    let Some(geo) = wm.space.output_geometry(output) else { return Vec::new() };
    let scale = Scale::from(output.current_scale().fractional_scale());
    let mut c = Canvas::new(renderer, scale);
    let th = &wm.theme;
    let font = wm.font.as_ref();

    crate::screenshot::draw_select(&mut c, wm, output, geo);

    if let Some(sw) = wm.switcher.as_ref().filter(|s| &s.output == output) {
        let (panel, tiles) = switcher_layout(geo.size, sw.items.len());
        c.panel(Rectangle::new(panel.loc + Point::from((0, 10)), panel.size), 22.0, [0, 0, 0, 90], None, 1.0);
        c.panel(panel, 18.0, fade(th.s1, 0.94), Some((th.s2, 1.5)), 1.0);
        for (i, (w, tile)) in sw.items.iter().zip(&tiles).enumerate() {
            let chosen = i == sw.index;
            if chosen {
                c.panel(*tile, 12.0, fade(th.s2, 0.9), Some((th.accent, 2.5)), 1.0);
            }
            // Only the app's icon and its name.
            let name_h = (tile.size.h / 5).max(16);
            let icon = (tile.size.w * 9 / 16).min(tile.size.h - name_h - 24).max(16);
            let ir = Rectangle::new((tile.loc.x + (tile.size.w - icon) / 2, tile.loc.y + 14).into(), (icon, icon).into());
            let minimized = wm.minimized.iter().any(|(m, _, _)| m == w);
            let app = crate::appicon::info(w);
            c.app_icon(&app, ir, th.accent, th.s1, font, if minimized { 0.55 } else { 1.0 });
            let color = if chosen { th.text } else { th.muted };
            let size = (name_h as f32 * 0.55).clamp(10.0, 14.0);
            c.label_centered(font, &app.name, size, color, tile.loc.x + tile.size.w / 2, tile.loc.y + tile.size.h - name_h - 6, tile.size.w - 8, 1.0);
        }
    }

    // Toast at the bottom of the main screen.
    if let Some((msg, at)) = wm.shot.toast.as_ref() {
        let t = at.elapsed().as_secs_f32();
        if t < 2.8 && wm.output().as_ref() == Some(output) {
            let a = if t < 0.2 { ease(t / 0.2) } else if t > 2.4 { 1.0 - (t - 2.4) / 0.4 } else { 1.0 };
            if let Some(f) = font {
                let (tw, _) = crate::overlay::text_size(f, msg, 15.0, geo.size.w - 80);
                let (w, h) = (tw + 56, 44);
                let rise = ((1.0 - a) * 12.0) as i32;
                let r = Rectangle::new(((geo.size.w - w) / 2, geo.size.h - h - 56 + rise).into(), (w, h).into());
                c.panel(r, 22.0, fade(th.s1, 0.96), Some((th.accent, 1.5)), a);
                c.label_centered(font, msg, 15.0, th.text, r.loc.x + w / 2 + 8, r.loc.y + (h - 22) / 2, w - 30, a);
                c.panel(Rectangle::new((r.loc.x + 18, r.loc.y + h / 2 - 5).into(), (10, 10).into()), 5.0, th.accent, None, a);
            }
            crate::render::ANIMATING.with(|x| x.set(true));
        }
    }
    // White flash on the screen that was captured.
    if let Some((o, at)) = wm.shot.flash.as_ref() {
        let t = at.elapsed().as_secs_f32();
        if t < 0.35 && o == output {
            c.solid(Rectangle::from_size(geo.size), [255, 255, 255, ((1.0 - t / 0.35) * 150.0) as u8]);
            crate::render::ANIMATING.with(|x| x.set(true));
        }
    }
    c.finish()
}

/// The overview for `output`, drawn above the desktop layers and under the bar.
pub fn overview_elements<R>(wm: &Wm, renderer: &mut R, output: &Output) -> Option<Vec<WmElement<R>>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    let ov = wm.overview.as_ref().filter(|o| &o.output == output)?;
    let geo = wm.space.output_geometry(output)?;
    let (layout, items) = wm.overview_geometry()?;
    let scale = Scale::from(output.current_scale().fractional_scale());
    let mut c = Canvas::new(renderer, scale);
    let th = &wm.theme;
    let font = wm.font.as_ref();
    let t = ov.opened.elapsed().as_secs_f32() / 0.18;
    let a = if wm.theme.animations { ease(t) } else { 1.0 };
    if a < 1.0 {
        crate::render::ANIMATING.with(|x| x.set(true));
    }
    let rel = |r: Rectangle<i32, Logical>| Rectangle::new(r.loc - geo.loc, r.size);

    // Dim the wallpaper.
    c.solid(Rectangle::from_size(geo.size), [0, 0, 0, (120.0 * a) as u8]);

    // Workspaces.
    let pointer = ov.pointer.to_i32_round();
    for (i, pill) in layout.pills.iter().enumerate() {
        let r = rel(*pill);
        let current = i == wm.workspace;
        let count = if current { items.len() } else { wm.hidden[i].windows.len() + wm.minimized.iter().filter(|(_, _, ws)| *ws == i).count() };
        let target = ov.dragging && pill.contains(pointer) && !current;
        let fill = if target { fade(th.accent, 0.35) } else { fade(th.s1, 0.92) };
        let border = if current { (th.accent, 2.5) } else { (th.s2, 1.5) };
        c.panel(r, 14.0, fill, Some(border), a);
        c.label_centered(font, &format!("{}", i + 1), 24.0, if current { th.accent } else { th.text }, r.loc.x + r.size.w / 2, r.loc.y + 10, r.size.w, a);
        let sub = match count {
            0 => "Empty".to_string(),
            1 => "1 window".to_string(),
            n => format!("{n} windows"),
        };
        c.label_centered(font, &sub, 12.5, th.muted, r.loc.x + r.size.w / 2, r.loc.y + 46, r.size.w - 10, a);
    }

    if items.is_empty() {
        let mid = mid(Rectangle::from_size(geo.size));
        c.label_centered(font, "No windows on this workspace", 17.0, th.text, mid.x, mid.y - 12, geo.size.w, a);
        c.label_centered(font, "Esc to go back", 13.0, th.muted, mid.x, mid.y + 16, geo.size.w, a);
    }

    let dragged = ov.press.filter(|_| ov.dragging).map(|(i, _)| i);
    for (i, ((w, minimized), r)) in items.iter().zip(&layout.windows).enumerate() {
        let mut r = rel(*r);
        if dragged == Some(i) {
            continue;
        }
        let chosen = ov.selected == Some(i);
        // Grow in from a bit smaller as the overview opens.
        if a < 1.0 {
            let k = 0.92 + 0.08 * a;
            let (nw, nh) = ((r.size.w as f32 * k) as i32, (r.size.h as f32 * k) as i32);
            r = Rectangle::new(r.loc + Point::from(((r.size.w - nw) / 2, (r.size.h - nh) / 2)), (nw, nh).into());
        }
        if chosen {
            c.ring(r, 9.0, th.accent, 3.0, a);
        }
        thumbnail(&mut c, wm, w, r, a * if *minimized { 0.6 } else { 1.0 });
        let mut name = deco::title_of(w);
        if name.is_empty() {
            name = "Window".into();
        }
        if *minimized {
            name = format!("{name} (minimized)");
        }
        let app = crate::appicon::info(w);
        let icon = 40;
        let ir = Rectangle::new((r.loc.x + (r.size.w - icon) / 2, r.loc.y + r.size.h - icon / 2 - 4).into(), (icon, icon).into());
        c.app_icon(&app, ir, th.accent, th.s1, font, a);
        let color = if chosen { th.text } else { th.muted };
        c.label_centered(font, &name, 13.5, color, r.loc.x + r.size.w / 2, r.loc.y + r.size.h + 20, (r.size.w + 40).max(120), a);
        if chosen && ov.press.is_none() {
            let b = close_button(r);
            c.panel(b, 14.0, th.s1, Some((th.accent, 1.5)), a);
            c.label_centered(font, "×", 18.0, th.text, b.loc.x + 14, b.loc.y + 1, 28, a);
        }
    }
    // The dragged window follows the pointer, smaller.
    if let (Some(i), Some((_, start))) = (dragged, ov.press) {
        if let (Some((w, _)), Some(r)) = (items.get(i), layout.windows.get(i)) {
            let size = Size::from(((r.size.w as f64 * 0.6) as i32, (r.size.h as f64 * 0.6) as i32));
            let off = (start - r.loc.to_f64()).upscale(0.6);
            let loc = (ov.pointer - off).to_i32_round() - geo.loc;
            let r2 = Rectangle::new(loc, size);
            c.ring(r2, 9.0, th.accent, 2.0, 1.0);
            thumbnail(&mut c, wm, w, r2, 0.9);
        }
    }
    Some(c.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> Rectangle<i32, Logical> {
        Rectangle::new((0, 40).into(), (1280, 760).into())
    }

    #[test]
    fn fit_keeps_ratio_and_never_grows() {
        let r = fit((400, 200).into(), Rectangle::from_size((200, 200).into()));
        assert_eq!(r.size, (200, 100).into());
        assert_eq!(r.loc, (0, 50).into());
        let small = fit((50, 50).into(), Rectangle::from_size((200, 200).into()));
        assert_eq!(small.size, (50, 50).into());
    }

    #[test]
    fn switcher_is_centred_and_shrinks() {
        let (panel, tiles) = switcher_layout((1280, 800).into(), 3);
        assert_eq!(tiles.len(), 3);
        assert_eq!(panel.loc.x * 2 + panel.size.w, 1280);
        let (panel, tiles) = switcher_layout((800, 600).into(), 12);
        assert!(panel.size.w <= 800 - 80);
        assert!(tiles.iter().all(|t| panel.contains_rect(*t)));
    }

    #[test]
    fn overview_windows_do_not_overlap_and_stay_inside() {
        let sizes: Vec<Size<i32, Logical>> = (0..5).map(|i| Size::from((800 + i * 50, 600))).collect();
        let l = overview_layout(area(), &sizes);
        assert_eq!(l.pills.len(), WORKSPACES);
        assert_eq!(l.windows.len(), 5);
        for (i, a) in l.windows.iter().enumerate() {
            assert!(area().contains_rect(*a), "{a:?} inside");
            for b in &l.windows[i + 1..] {
                assert!(!a.overlaps(*b), "{a:?} vs {b:?}");
            }
            for p in &l.pills {
                assert!(!a.overlaps(*p));
            }
        }
    }

    #[test]
    fn one_window_is_centred() {
        let l = overview_layout(area(), &[Size::from((600, 400))]);
        let c = mid(l.windows[0]);
        assert!((c.x - 640).abs() <= 2, "{c:?}");
    }
}
