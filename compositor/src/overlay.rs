//! Small drawing kit for the compositor's own screens (window switcher,
//! overview, screenshot selection, toasts): solid boxes, rounded panels,
//! rings and text labels, painted on the CPU and kept in a cache.

use std::{cell::RefCell, collections::HashMap};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement}, Kind},
            ImportAll, ImportMem, Renderer, Texture,
        },
    },
    utils::{Logical, Physical, Point, Rectangle, Scale, Transform},
};

use crate::{deco, render::WmElement};

thread_local! {
    static CACHE: RefCell<HashMap<String, MemoryRenderBuffer>> = RefCell::new(HashMap::new());
}

fn cached(key: String, make: impl FnOnce() -> (Vec<u8>, i32, i32)) -> MemoryRenderBuffer {
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(b) = c.get(&key) {
            return b.clone();
        }
        if c.len() > 300 {
            c.clear();
        }
        let (px, w, h) = make();
        let b = MemoryRenderBuffer::from_slice(&px, Fourcc::Abgr8888, (w.max(1), h.max(1)), 1, Transform::Normal, None);
        c.insert(key, b.clone());
        b
    })
}

/// Premultiplied RGBA with an extra opacity.
pub fn fade(c: [u8; 4], a: f32) -> [u8; 4] {
    let a = (c[3] as f32 / 255.0 * a).clamp(0.0, 1.0);
    [c[0], c[1], c[2], (a * 255.0).round() as u8]
}

/// Builds the elements of one overlay on one screen. Coordinates are logical,
/// relative to the screen's top-left corner. Push from back to front.
pub struct Canvas<'a, R: Renderer> {
    pub renderer: &'a mut R,
    pub scale: Scale<f64>,
    /// Groups pushed back to front; each group is front first.
    groups: Vec<Vec<WmElement<R>>>,
}

impl<'a, R> Canvas<'a, R>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    pub fn new(renderer: &'a mut R, scale: Scale<f64>) -> Self {
        Self { renderer, scale, groups: Vec::new() }
    }

    pub fn phys(&self, p: Point<i32, Logical>) -> Point<f64, Physical> {
        p.to_f64().to_physical(self.scale)
    }

    /// `stretch`: (whole picture size, size on screen) to scale it.
    fn put(&mut self, buffer: &MemoryRenderBuffer, at: Point<i32, Logical>, stretch: Option<((i32, i32), (i32, i32))>, alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        let pos = self.phys(at);
        let src = stretch.map(|((w, h), _)| Rectangle::from_size((w as f64, h as f64).into()));
        let size = stretch.map(|(_, (w, h))| (w.max(1), h.max(1)).into());
        if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(self.renderer, pos, buffer, Some(alpha.min(1.0)), src, size, Kind::Unspecified) {
            self.groups.push(vec![WmElement::Memory(e)]);
        }
    }

    /// A plain filled rectangle (no rounding), e.g. dimming.
    pub fn solid(&mut self, rect: Rectangle<i32, Logical>, color: [u8; 4]) {
        if rect.size.w <= 0 || rect.size.h <= 0 || color[3] == 0 {
            return;
        }
        let rgb = [color[0], color[1], color[2], 255];
        let b = cached(format!("solid{rgb:?}"), || (rgb.to_vec(), 1, 1));
        self.put(&b, rect.loc, Some(((1, 1), (rect.size.w, rect.size.h))), color[3] as f32 / 255.0);
    }

    /// A rounded box with an optional border.
    pub fn panel(&mut self, rect: Rectangle<i32, Logical>, radius: f32, fill: [u8; 4], border: Option<([u8; 4], f32)>, alpha: f32) {
        let (w, h) = (rect.size.w, rect.size.h);
        if w <= 0 || h <= 0 {
            return;
        }
        let key = format!("panel{w}x{h}r{radius}{fill:?}{border:?}");
        let b = cached(key, || (paint_panel(w, h, radius, fill, border), w, h));
        self.put(&b, rect.loc, None, alpha);
    }

    /// A rounded outline around `rect` (drawn outside it).
    pub fn ring(&mut self, rect: Rectangle<i32, Logical>, radius: f32, color: [u8; 4], width: f32, alpha: f32) {
        let pad = width.ceil() as i32;
        let outer = Rectangle::new(rect.loc - Point::from((pad, pad)), (rect.size.w + 2 * pad, rect.size.h + 2 * pad).into());
        self.panel(outer, radius + width, [0, 0, 0, 0], Some((color, width)), alpha);
    }

    /// One line of text; returns its size. `center` places it centred on that x.
    pub fn label(&mut self, font: Option<&fontdue::Font>, s: &str, size: f32, color: [u8; 4], at: Point<i32, Logical>, max_w: i32, alpha: f32) -> (i32, i32) {
        let Some(font) = font else { return (0, 0) };
        let (w, h) = text_size(font, s, size, max_w);
        let key = format!("label{s}|{size}|{color:?}|{w}");
        let b = cached(key, || {
            let mut px = vec![0u8; (w * h * 4) as usize];
            deco::text(&mut px, w as usize, h as usize, s, font, size, color, 0);
            (px, w, h)
        });
        self.put(&b, at, None, alpha);
        (w, h)
    }

    /// Text centred on `cx`.
    pub fn label_centered(&mut self, font: Option<&fontdue::Font>, s: &str, size: f32, color: [u8; 4], cx: i32, y: i32, max_w: i32, alpha: f32) {
        let Some(f) = font else { return };
        let (w, _) = text_size(f, s, size, max_w);
        self.label(font, s, size, color, (cx - w / 2, y).into(), max_w, alpha);
    }

    /// A picture stretched to `rect`.
    pub fn image(&mut self, buffer: &MemoryRenderBuffer, full: (i32, i32), rect: Rectangle<i32, Logical>, alpha: f32) {
        self.put(buffer, rect.loc, Some((full, (rect.size.w, rect.size.h))), alpha);
    }

    /// The app's icon, or its first letter on a coloured disc.
    pub fn app_icon(&mut self, info: &crate::appicon::AppInfo, rect: Rectangle<i32, Logical>, accent: [u8; 4], ink: [u8; 4], font: Option<&fontdue::Font>, alpha: f32) {
        match &info.icon {
            Some(b) => {
                let n = crate::appicon::ICON_PX as i32;
                self.image(b, (n, n), rect, alpha)
            }
            None => {
                let r = rect.size.w as f32 / 2.0;
                self.panel(rect, r, accent, None, alpha);
                let letter: String = info.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                let size = rect.size.h as f32 * 0.5;
                self.label_centered(font, &letter, size, ink, rect.loc.x + rect.size.w / 2, rect.loc.y + (rect.size.h as f32 - size * 1.5) as i32 / 2, rect.size.w, alpha);
            }
        }
    }

    /// Elements produced elsewhere (window thumbnails), already front first.
    pub fn extend(&mut self, group: Vec<WmElement<R>>) {
        self.groups.push(group);
    }

    /// All elements, front first.
    pub fn finish(self) -> Vec<WmElement<R>> {
        self.groups.into_iter().rev().flatten().collect()
    }
}

/// Width and height of a label (cut to `max_w`).
pub fn text_size(font: &fontdue::Font, s: &str, size: f32, max_w: i32) -> (i32, i32) {
    let w: f32 = s.chars().map(|c| font.metrics(c, size).advance_width).sum();
    ((w.ceil() as i32 + 2).min(max_w.max(8)), (size * 1.5).ceil() as i32)
}

/// Rounded rectangle, premultiplied RGBA.
pub fn paint_panel(w: i32, h: i32, radius: f32, fill: [u8; 4], border: Option<([u8; 4], f32)>) -> Vec<u8> {
    let (wu, hu) = (w as usize, h as usize);
    let mut px = vec![0u8; wu * hu * 4];
    let r = radius.min(w as f32 / 2.0).min(h as f32 / 2.0);
    for y in 0..hu {
        for x in 0..wu {
            let d = deco::rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, 0.0, 0.0, w as f32, h as f32, r);
            let inside = (0.5 - d).clamp(0.0, 1.0);
            if inside <= 0.0 {
                continue;
            }
            if fill[3] > 0 {
                deco::blend(&mut px, wu, x, y, fill, inside);
            }
            if let Some((c, bw)) = border {
                // Coverage of the band between the edge and bw inside it.
                let band = inside * (bw + d + 0.5).clamp(0.0, 1.0);
                deco::blend(&mut px, wu, x, y, c, band);
            }
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_is_rounded_and_bordered() {
        let px = paint_panel(40, 30, 8.0, [0, 0, 0, 0], Some(([255, 0, 0, 255], 2.0)));
        let a = |x: usize, y: usize| px[(y * 40 + x) * 4 + 3];
        assert_eq!(a(0, 0), 0, "corner is cut");
        assert_eq!(a(20, 0), 255, "top edge is the border");
        assert_eq!(a(20, 15), 0, "middle is empty");
    }

    #[test]
    fn fade_scales_alpha() {
        assert_eq!(fade([10, 20, 30, 200], 0.5)[3], 100);
    }
}
