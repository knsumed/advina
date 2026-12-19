//! What one screen shows, front to back: cursor, overlay popups, the bar,
//! windows with their title bars, then the desktop layers.

use smithay::{
    backend::renderer::{
        element::{
            memory::MemoryRenderBufferRenderElement,
            solid::SolidColorRenderElement,
            surface::WaylandSurfaceRenderElement,
            utils::{CropRenderElement, Relocate, RelocateRenderElement, RescaleRenderElement},
            AsRenderElements, Kind,
        },
        ImportAll, ImportMem, Renderer, Texture,
    },
    desktop::{layer_map_for_output, Window},
    output::Output,
    reexports::wayland_protocols::xdg::shell::server::xdg_toplevel,
    utils::{Physical, Point, Scale},
    wayland::shell::wlr_layer::Layer,
};

use crate::{deco, state::Wm};

smithay::backend::renderer::element::render_elements! {
    pub WmElement<R> where R: ImportAll + ImportMem;
    Surface=WaylandSurfaceRenderElement<R>,
    Memory=MemoryRenderBufferRenderElement<R>,
    Scaled=RescaleRenderElement<WaylandSurfaceRenderElement<R>>,
    Solid=SolidColorRenderElement,
    ZoomedMem=RescaleRenderElement<MemoryRenderBufferRenderElement<R>>,
    Lamp=RelocateRenderElement<RescaleRenderElement<CropRenderElement<WaylandSurfaceRenderElement<R>>>>,
    LampMem=RelocateRenderElement<RescaleRenderElement<CropRenderElement<MemoryRenderBufferRenderElement<R>>>>,
}

impl<R: Renderer> std::fmt::Debug for WmElement<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Surface(e) => f.debug_tuple("Surface").field(e).finish(),
            Self::Memory(e) => f.debug_tuple("Memory").field(e).finish(),
            Self::Scaled(e) => f.debug_tuple("Scaled").field(e).finish(),
            Self::Solid(e) => f.debug_tuple("Solid").field(e).finish(),
            Self::ZoomedMem(e) => f.debug_tuple("ZoomedMem").field(e).finish(),
            Self::Lamp(e) => f.debug_tuple("Lamp").field(e).finish(),
            Self::LampMem(e) => f.debug_tuple("LampMem").field(e).finish(),
            Self::_GenericCatcher(_) => f.write_str("_GenericCatcher"),
        }
    }
}

thread_local! {
    /// Set while a window is still fading in, so backends keep drawing.
    pub static ANIMATING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// True (once) if something is animating and another frame is needed.
pub fn take_animating() -> bool {
    ANIMATING.with(|a| a.replace(false))
}

pub fn is_maximized(w: &Window) -> bool {
    if let Some(x) = w.x11_surface() {
        return x.is_maximized();
    }
    w.toplevel().map(|t| t.current_state().states.contains(xdg_toplevel::State::Maximized)).unwrap_or(false)
}

pub fn is_fullscreen(w: &Window) -> bool {
    if let Some(x) = w.x11_surface() {
        return x.is_fullscreen();
    }
    w.toplevel().map(|t| t.current_state().states.contains(xdg_toplevel::State::Fullscreen)).unwrap_or(false)
}

/// All elements for `output`, front first. `front` (the cursor) goes on top.
pub fn output_elements<R>(wm: &Wm, renderer: &mut R, output: &Output, front: Vec<WmElement<R>>) -> Vec<WmElement<R>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    let mut out = if wm.locked {
        crate::lock::locked_elements(wm, renderer, output, front)
    } else {
        let mut out = screen_elements(wm, renderer, output, front);
        // Just unlocked: the desktop comes up out of the dark.
        if let Some(t) = crate::lock::progress(wm.lock_changed, wm.theme.animations) {
            if let Some(veil) = solid(output, [0.0, 0.0, 0.0, 1.0 - t], &UNLOCK_ID) {
                out.insert(0, WmElement::Solid(veil));
            }
            ANIMATING.with(|a| a.set(true));
        }
        out
    };
    if wm.theme.night && !crate::screenshot::CAPTURING.with(|c| c.get()) {
        if let Some(tint) = night_tint(output) {
            out.insert(0, WmElement::Solid(tint));
        }
    }
    out
}

thread_local! {
    static NIGHT_ID: smithay::backend::renderer::element::Id = smithay::backend::renderer::element::Id::new();
    static UNLOCK_ID: smithay::backend::renderer::element::Id = smithay::backend::renderer::element::Id::new();
    static LAMP_ID: smithay::backend::renderer::element::Id = smithay::backend::renderer::element::Id::new();
    static LAMP_FRAME: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static LOCK_VEIL_ID: smithay::backend::renderer::element::Id = smithay::backend::renderer::element::Id::new();
}

/// A colour (premultiplied RGBA) over the whole screen.
pub fn solid(output: &Output, color: [f32; 4], id: &'static std::thread::LocalKey<smithay::backend::renderer::element::Id>) -> Option<SolidColorRenderElement> {
    let mode = output.current_mode()?;
    let size = output.current_transform().transform_size(mode.size);
    let a = color[3];
    let color = [color[0] * a, color[1] * a, color[2] * a, a];
    // A new commit for every shade, so the damage tracker redraws it.
    let commit = (a * 10_000.0) as usize;
    Some(SolidColorRenderElement::new(id.with(|i| i.clone()), smithay::utils::Rectangle::from_size(size), commit, color, Kind::Unspecified))
}

/// Night light: a warm veil over the whole screen (orange at 18 %,
/// premultiplied), which cuts blue light the way wlsunset would.
fn night_tint(output: &Output) -> Option<SolidColorRenderElement> {
    let mode = output.current_mode()?;
    let size = output.current_transform().transform_size(mode.size);
    let geo = smithay::utils::Rectangle::from_size(size);
    let a = 0.18f32;
    let color = [1.0 * a, 0.52 * a, 0.12 * a, a];
    Some(SolidColorRenderElement::new(NIGHT_ID.with(|i| i.clone()), geo, 0usize, color, Kind::Unspecified))
}

pub fn screen_elements<R>(wm: &Wm, renderer: &mut R, output: &Output, front: Vec<WmElement<R>>) -> Vec<WmElement<R>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    let Some(output_geo) = wm.space.output_geometry(output) else { return front };
    let scale = Scale::from(output.current_scale().fractional_scale());
    let mut out = front;
    if !crate::screenshot::CAPTURING.with(|c| c.get()) {
        out.extend(crate::overview::front_elements(wm, renderer, output));
    }
    let to_phys = |p: Point<i32, smithay::utils::Logical>| -> Point<i32, Physical> { (p - output_geo.loc).to_physical_precise_round(scale) };

    // Built before the layer map is locked below (the overview reads it too).
    let overview = crate::overview::overview_elements(wm, renderer, output);
    // Where Magic Lamp pours windows (reads the layer map, so before it is held below).
    let lamp_to = lamp_target(output, output_geo, scale);
    let layers = layer_map_for_output(output);
    let push_layer = |out: &mut Vec<WmElement<R>>, renderer: &mut R, which: Layer| {
        for l in layers.layers_on(which).rev() {
            let Some(geo) = layers.layer_geometry(l) else { continue };
            let loc = to_phys(geo.loc + output_geo.loc);
            out.extend(AsRenderElements::<R>::render_elements::<WmElement<R>>(l, renderer, loc, scale, 1.0));
        }
    };

    let top_fullscreen = wm.space.elements().last().map(is_fullscreen).unwrap_or(false);
    push_layer(&mut out, renderer, Layer::Overlay);
    // X11 menus and tooltips, above every window.
    for x in wm.x11_overlays.iter().rev() {
        let loc = to_phys(x.geometry().loc);
        out.extend(AsRenderElements::<R>::render_elements::<WmElement<R>>(x, renderer, loc, scale, 1.0));
    }
    if !top_fullscreen {
        push_layer(&mut out, renderer, Layer::Top);
    }

    // The overview replaces the windows on its screen.
    let show_windows = overview.is_none();
    if let Some(ov) = overview {
        out.extend(ov);
    }
    let focused = wm.focused_window();
    let mut animating = false;
    let mut lamping = false;
    for w in wm.space.elements().rev().filter(|_| show_windows) {
        let Some(loc) = wm.space.element_location(w) else { continue };
        let lamp = if wm.theme.animations && wm.theme.minimize_animation == "lamp" { deco::lamp_progress(w, wm.theme.minimize_secs) } else { None };
        let (alpha, zoom, dy) = if wm.theme.animations { deco::window_anim(w, &wm.theme) } else { (1.0, 1.0, 0) };
        animating |= alpha < 1.0 || deco::is_hiding(w);
        let loc = loc + Point::from((0, dy));
        if alpha <= 0.001 {
            continue;
        }
        let zoomed = (zoom - 1.0).abs() > 0.0005;
        let is_focused = focused.as_ref() == Some(w);
        let size = w.geometry().size;
        let plain = is_fullscreen(w) || is_maximized(w);
        let title = if deco::has_titlebar(w) { deco::TITLE_H } else { 0 };
        // The whole window rectangle, title bar included.
        let rect_loc = loc - Point::from((0, title));
        let (rw, rh) = (size.w, size.h + title);
        // Opening and closing grow/shrink around the window's middle.
        let center = to_phys(rect_loc + Point::from((rw / 2, rh / 2)));
        let mem = |e: MemoryRenderBufferRenderElement<R>| if zoomed { WmElement::ZoomedMem(RescaleRenderElement::from_element(e, center, zoom)) } else { WmElement::Memory(e) };
        let mut frame_and_shadow = None;
        if !plain && rw > 0 && rh > 0 {
            frame_and_shadow = Some(deco::frame_buffers(w, rw, rh, is_focused, &wm.theme));
        }
        // Magic Lamp: the window in strips, pouring into the lamp.
        if let Some(e) = lamp {
            animating = true;
            lamping = true;
            if e >= 0.999 {
                continue;
            }
            let b = if is_focused { deco::BORDER_ACTIVE } else { deco::BORDER_IDLE };
            let tl = to_phys(rect_loc - Point::from((b, b)));
            let br = to_phys(rect_loc + Point::from((rw + b, rh + b)));
            let (x0, y0, pw, ph) = (tl.x as f64, tl.y as f64, (br.x - tl.x) as f64, (br.y - tl.y) as f64);
            let cx = x0 + pw / 2.0;
            for st in crate::lamp::strips(x0, y0, pw, ph, lamp_to, 48.0 * scale.x, e) {
                let crop = smithay::utils::Rectangle::<i32, Physical>::new((-100_000, st.src_y0).into(), (200_000, st.src_y1 - st.src_y0).into());
                // A pixel of overlap so rounding never opens a seam between strips.
                let stretch = Scale::from((st.dst_w / pw, (st.dst_y1 - st.dst_y0 + 1.0) / (st.src_y1 - st.src_y0) as f64));
                let origin = Point::<i32, Physical>::from((cx.round() as i32, st.src_y0));
                let shift = Point::<i32, Physical>::from(((st.dst_cx - cx).round() as i32, (st.dst_y0 - st.src_y0 as f64).round() as i32));
                let lamp_mem = |el: MemoryRenderBufferRenderElement<R>| {
                    CropRenderElement::from_element(el, scale, crop).map(|c| WmElement::LampMem(RelocateRenderElement::from_element(RescaleRenderElement::from_element(c, origin, stretch), shift, Relocate::Relative)))
                };
                if let Some((frame, _)) = &frame_and_shadow {
                    let pos = to_phys(rect_loc - Point::from((b, b))).to_f64();
                    if let Ok(el) = MemoryRenderBufferRenderElement::from_buffer(renderer, pos, frame, None, None, None, Kind::Unspecified) {
                        out.extend(lamp_mem(el));
                    }
                }
                let render_loc = to_phys(loc - w.geometry().loc);
                let surfaces = AsRenderElements::<R>::render_elements::<WaylandSurfaceRenderElement<R>>(w, renderer, render_loc, scale, 1.0);
                out.extend(surfaces.into_iter().filter_map(|el| {
                    CropRenderElement::from_element(el, scale, crop).map(|c| WmElement::Lamp(RelocateRenderElement::from_element(RescaleRenderElement::from_element(c, origin, stretch), shift, Relocate::Relative)))
                }));
                if let Some(buffer) = deco::titlebar_buffer(w, is_focused, None, &wm.theme, wm.font.as_ref()) {
                    let pos = to_phys(deco::titlebar_rect(loc, size.w).loc).to_f64();
                    if let Ok(el) = MemoryRenderBufferRenderElement::from_buffer(renderer, pos, &buffer, None, None, None, Kind::Unspecified) {
                        out.extend(lamp_mem(el));
                    }
                }
            }
            continue;
        }
        // Front first: border (it also rounds the corners), then the app.
        if let Some((frame, _)) = &frame_and_shadow {
            let b = if is_focused { deco::BORDER_ACTIVE } else { deco::BORDER_IDLE };
            let pos = to_phys(rect_loc - Point::from((b, b))).to_f64();
            if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, pos, frame, Some(alpha), None, None, Kind::Unspecified) {
                out.push(mem(e));
            }
        }
        let render_loc = to_phys(loc - w.geometry().loc);
        let surfaces = AsRenderElements::<R>::render_elements::<WaylandSurfaceRenderElement<R>>(w, renderer, render_loc, scale, alpha);
        out.extend(surfaces.into_iter().map(|e| if zoomed { WmElement::Scaled(RescaleRenderElement::from_element(e, center, zoom)) } else { WmElement::Surface(e) }));
        let hover = wm.hover.as_ref().filter(|(hw, _)| hw == w).map(|(_, b)| *b);
        if let Some(buffer) = deco::titlebar_buffer(w, is_focused, hover, &wm.theme, wm.font.as_ref()) {
            let pos = to_phys(deco::titlebar_rect(loc, size.w).loc).to_f64();
            if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, pos, &buffer, Some(alpha), None, None, Kind::Unspecified) {
                out.push(mem(e));
            }
        }
        // Frosted glass: the blurred wallpaper right behind the window.
        if deco::is_glass(w) && rw > 0 && rh > 0 {
            if let Some((frosted, _)) = wm.wallpapers.frosted(output) {
                let rel = rect_loc - output_geo.loc;
                let src = smithay::utils::Rectangle::<f64, smithay::utils::Logical>::new((rel.x as f64, rel.y as f64).into(), (rw as f64, rh as f64).into());
                let pos = to_phys(rect_loc).to_f64();
                if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, pos, &frosted, Some(alpha), Some(src), Some((rw, rh).into()), Kind::Unspecified) {
                    out.push(mem(e));
                }
            }
        }
        if let Some((_, shadow)) = &frame_and_shadow {
            let s = deco::SHADOW;
            let pos = to_phys(rect_loc - Point::from((s, s - 8))).to_f64();
            if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, pos, shadow, Some(alpha), None, None, Kind::Unspecified) {
                out.push(mem(e));
            }
        }
    }
    if animating {
        ANIMATING.with(|a| a.set(true));
    }
    // The lamp's strips share their window's ids, which the damage tracker
    // cannot follow: redraw the whole screen while it plays.
    if lamping {
        let n = LAMP_FRAME.with(|f| {
            f.set(f.get().wrapping_add(1));
            f.get()
        });
        let size = output_geo.size.to_physical_precise_round(scale);
        out.insert(0, WmElement::Solid(SolidColorRenderElement::new(LAMP_ID.with(|i| i.clone()), smithay::utils::Rectangle::from_size(size), n, [0.0; 4], Kind::Unspecified)));
    }

    push_layer(&mut out, renderer, Layer::Bottom);
    push_layer(&mut out, renderer, Layer::Background);

    // The desktop picture, under everything.
    wm.wallpapers.ensure(output, &wm.theme.wallpaper);
    let (walls, fading) = wm.wallpapers.layers(output, wm.theme.animations);
    let center = output.current_mode().map(|m| output.current_transform().transform_size(m.size)).map(|s| Point::<i32, Physical>::from((s.w / 2, s.h / 2))).unwrap_or_default();
    for (buffer, alpha, zoom) in walls {
        if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, (0.0, 0.0), &buffer, Some(alpha), None, None, Kind::Unspecified) {
            if (zoom - 1.0).abs() < 0.0005 {
                out.push(WmElement::Memory(e));
            } else {
                out.push(WmElement::ZoomedMem(RescaleRenderElement::from_element(e, center, zoom)));
            }
        }
    }
    if fading {
        ANIMATING.with(|a| a.set(true));
    }
    out
}

/// Where a minimized window pours into (physical, on `output`): the dock
/// when it is shown, else the middle of the screen's bottom edge.
fn lamp_target(output: &Output, output_geo: smithay::utils::Rectangle<i32, smithay::utils::Logical>, scale: Scale<f64>) -> (f64, f64) {
    let layers = layer_map_for_output(output);
    let dock = layers.layers().find(|l| l.namespace() == "advina-dock").and_then(|l| layers.layer_geometry(l));
    let size = output_geo.size.to_f64();
    let (x, y) = match dock {
        Some(g) => {
            let c = g.loc.to_f64() + g.size.to_f64().downscale(2.0);
            (c.x, c.y)
        }
        None => (size.w / 2.0, size.h),
    };
    (x * scale.x, y * scale.y)
}
