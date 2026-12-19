//! Screenshots: an area (Ctrl+Shift+S), the screen (Print) or the focused
//! window (Alt+Print). Saved as PNG in Pictures/Screenshots and put on the
//! clipboard.

use std::{
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker, gles::GlesTexture, Bind, ExportMem, ImportAll, ImportMem, Offscreen, Renderer,
            Texture, TextureMapping,
        },
    },
    desktop::Window,
    output::Output,
    reexports::calloop::{channel, LoopHandle},
    utils::{Logical, Physical, Point, Rectangle, Size, Transform},
};

use crate::{overlay::{fade, Canvas}, state::Wm, CalloopData};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Area,
    Screen,
    Window,
}

/// What the clipboard holds when the compositor itself owns it.
#[derive(Debug, Clone)]
pub enum Clip {
    /// Copied in an X11 app; Xwayland serves it.
    X11,
    /// A screenshot, as PNG.
    Image(Arc<Vec<u8>>),
}

pub struct Select {
    pub output: Output,
    pub start: Option<Point<f64, Logical>>,
    pub now: Point<f64, Logical>,
}

pub struct Request {
    pub output: Output,
    /// Global, logical.
    pub rect: Rectangle<i32, Logical>,
}

pub enum Done {
    Saved { path: PathBuf, png: Arc<Vec<u8>> },
    Failed(String),
}

#[derive(Default)]
pub struct Shots {
    pub select: Option<Select>,
    pub pending: Option<Request>,
    pub toast: Option<(String, Instant)>,
    pub flash: Option<(Output, Instant)>,
    pub tx: Option<channel::Sender<Done>>,
    /// The last screenshot, while it is the clipboard (for X11 apps).
    pub clip_image: Option<Arc<Vec<u8>>>,
}

thread_local! {
    /// Set while drawing a screenshot, so the selection and toasts stay out.
    pub static CAPTURING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Results from the saving thread come back to the event loop here.
pub fn init(handle: &LoopHandle<'static, CalloopData>) -> Option<channel::Sender<Done>> {
    let (tx, rx) = channel::channel::<Done>();
    handle
        .insert_source(rx, |event, _, data| {
            if let channel::Event::Msg(done) = event {
                data.state.shot_done(done);
            }
        })
        .ok()?;
    Some(tx)
}

/// The rectangle between two corners, clipped to `bounds`.
pub fn drag_rect(a: Point<f64, Logical>, b: Point<f64, Logical>, bounds: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
    let x0 = a.x.min(b.x).round() as i32;
    let y0 = a.y.min(b.y).round() as i32;
    let x1 = a.x.max(b.x).round() as i32;
    let y1 = a.y.max(b.y).round() as i32;
    Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into()).intersection(bounds).unwrap_or_default()
}

/// Screenshots/Screenshot_2026-12-19_14-03-22.png in the Pictures folder.
pub fn target_path(now: chrono::DateTime<chrono::Local>) -> PathBuf {
    let pictures = std::process::Command::new("xdg-user-dir")
        .arg("PICTURES")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| p.is_absolute() && p != &home());
    let dir = pictures.unwrap_or_else(|| home().join("Pictures")).join("Screenshots");
    let name = now.format("Screenshot_%Y-%m-%d_%H-%M-%S").to_string();
    let mut path = dir.join(format!("{name}.png"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{name}_{n}.png"));
        n += 1;
    }
    path
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// RGBA rows → PNG bytes.
pub fn encode_png(rgba: &[u8], w: u32, h: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Cut `rect` out of a `w`-wide RGBA picture, turning it upright if needed,
/// with every pixel made opaque.
pub fn crop(data: &[u8], w: usize, h: usize, rect: Rectangle<i32, Physical>, flipped: bool) -> Vec<u8> {
    let x0 = rect.loc.x.clamp(0, w as i32) as usize;
    let y0 = rect.loc.y.clamp(0, h as i32) as usize;
    let x1 = (rect.loc.x + rect.size.w).clamp(0, w as i32) as usize;
    let y1 = (rect.loc.y + rect.size.h).clamp(0, h as i32) as usize;
    let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
    for y in y0..y1 {
        let src_y = if flipped { h - 1 - y } else { y };
        let row = &data[(src_y * w + x0) * 4..(src_y * w + x1) * 4];
        out.extend_from_slice(row);
    }
    for px in out.chunks_exact_mut(4) {
        px[3] = 255;
    }
    out
}

/// Draw the whole screen off-screen and cut out the requested part.
/// Called by the backends after a frame, with the renderer of that screen.
pub fn capture_if_requested<R>(renderer: &mut R, wm: &mut Wm, output: &Output)
where
    R: Renderer + ImportAll + ImportMem + Offscreen<GlesTexture> + Bind<GlesTexture> + ExportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    if wm.shot.pending.as_ref().map(|r| &r.output != output).unwrap_or(true) {
        return;
    }
    let req = wm.shot.pending.take().unwrap();
    match capture(renderer, wm, output, req.rect) {
        Ok((rgba, w, h)) => {
            wm.shot.flash = Some((output.clone(), Instant::now()));
            let tx = wm.shot.tx.clone();
            std::thread::spawn(move || {
                let done = save(&rgba, w, h);
                if let Some(tx) = tx {
                    let _ = tx.send(done);
                }
            });
        }
        Err(e) => {
            tracing::warn!("screenshot: {e}");
            wm.shot_done(Done::Failed(e));
        }
    }
    wm.redraw();
}

fn capture<R>(renderer: &mut R, wm: &Wm, output: &Output, rect: Rectangle<i32, Logical>) -> Result<(Vec<u8>, u32, u32), String>
where
    R: Renderer + ImportAll + ImportMem + Offscreen<GlesTexture> + Bind<GlesTexture> + ExportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    let geo = wm.space.output_geometry(output).ok_or("screen is gone")?;
    let scale = output.current_scale().fractional_scale();
    let (data, size, flipped) = render_rgba(renderer, wm, output, Transform::Normal)?;
    let local = Rectangle::new(rect.loc - geo.loc, rect.size);
    let phys = local.to_f64().to_physical(scale).to_i32_round();
    let phys = phys.intersection(Rectangle::from_size(size)).ok_or("nothing to capture")?;
    let rgba = crop(&data, size.w as usize, size.h as usize, phys, flipped);
    Ok((rgba, phys.size.w as u32, phys.size.h as u32))
}

/// Draw the whole screen off-screen (without the pointer): RGBA rows, the
/// size in pixels, and whether the rows are bottom first. `transform` turns
/// the picture the way the screen shows it (Normal: upright).
pub fn render_rgba<R>(renderer: &mut R, wm: &Wm, output: &Output, transform: Transform) -> Result<(Vec<u8>, Size<i32, Physical>, bool), String>
where
    R: Renderer + ImportAll + ImportMem + Offscreen<GlesTexture> + Bind<GlesTexture> + ExportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    let geo = wm.space.output_geometry(output).ok_or("screen is gone")?;
    let scale = output.current_scale().fractional_scale();
    let upright: Size<i32, Physical> = geo.size.to_f64().to_physical(scale).to_i32_round();
    let size = transform.transform_size(upright);
    let buffer_size = Size::from((size.w, size.h));
    let mut tex: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, buffer_size).map_err(|e| e.to_string())?;
    let mut fb = renderer.bind(&mut tex).map_err(|e| e.to_string())?;
    CAPTURING.with(|c| c.set(true));
    let elements = crate::render::output_elements(wm, renderer, output, Vec::new());
    CAPTURING.with(|c| c.set(false));
    let mut damage = OutputDamageTracker::new(upright, scale, transform);
    damage
        .render_output(renderer, &mut fb, 0, &elements, wm.theme.background_f32())
        .map_err(|e| format!("{e:?}"))?;
    let mapping = renderer
        .copy_framebuffer(&fb, Rectangle::from_size(buffer_size), Fourcc::Abgr8888)
        .map_err(|e| e.to_string())?;
    // OpenGL reads rows bottom first from an off-screen texture; `flipped`
    // says the rows are already upright.
    let flipped = !mapping.flipped();
    let data = renderer.map_texture(&mapping).map_err(|e| e.to_string())?.to_vec();
    Ok((data, size, flipped))
}

/// Draw the whole screen (without the pointer) into an app's GPU buffer,
/// turned the way the screen shows it, and wait until it is done.
pub fn render_into<R, T>(renderer: &mut R, target: &mut T, wm: &Wm, output: &Output, transform: Transform) -> Result<(), String>
where
    R: Renderer + ImportAll + ImportMem + Bind<T>,
    R::TextureId: Texture + Clone + Send + 'static,
{
    let geo = wm.space.output_geometry(output).ok_or("screen is gone")?;
    let scale = output.current_scale().fractional_scale();
    let upright: Size<i32, Physical> = geo.size.to_f64().to_physical(scale).to_i32_round();
    let mut fb = renderer.bind(target).map_err(|e| e.to_string())?;
    CAPTURING.with(|c| c.set(true));
    let elements = crate::render::output_elements(wm, renderer, output, Vec::new());
    CAPTURING.with(|c| c.set(false));
    let mut damage = OutputDamageTracker::new(upright, scale, transform);
    let result = damage
        .render_output(renderer, &mut fb, 0, &elements, wm.theme.background_f32())
        .map_err(|e| format!("{e:?}"))?;
    let _ = result.sync.wait();
    Ok(())
}

fn save(rgba: &[u8], w: u32, h: u32) -> Done {
    let png = match encode_png(rgba, w, h) {
        Ok(p) => p,
        Err(e) => return Done::Failed(e),
    };
    let path = target_path(chrono::Local::now());
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match std::fs::write(&path, &png) {
        Ok(()) => Done::Saved { path, png: Arc::new(png) },
        Err(e) => Done::Failed(format!("{}: {e}", path.display())),
    }
}

impl Wm {
    pub fn screenshot(&mut self, kind: Kind) {
        self.switcher = None;
        let pos = self.seat.get_pointer().map(|p| p.current_location()).unwrap_or_default();
        let output = self.space.output_under(pos).next().cloned().or_else(|| self.output());
        let Some(output) = output else { return };
        match kind {
            Kind::Area => {
                self.overview = None;
                self.shot.select = Some(Select { output, start: None, now: pos });
            }
            Kind::Screen => {
                if let Some(rect) = self.space.output_geometry(&output) {
                    self.shot.pending = Some(Request { output, rect });
                }
            }
            Kind::Window => {
                let Some(w) = self.focused_window() else {
                    return self.screenshot(Kind::Screen);
                };
                let Some(rect) = self.window_rect(&w) else { return };
                let output = self.space.outputs_for_element(&w).into_iter().next().unwrap_or(output);
                self.shot.pending = Some(Request { output, rect });
            }
        }
        self.redraw();
    }

    /// The whole window on screen, title bar included.
    pub fn window_rect(&self, w: &Window) -> Option<Rectangle<i32, Logical>> {
        let loc = self.space.element_location(w)?;
        let size = w.geometry().size;
        let t = if crate::deco::has_titlebar(w) { crate::deco::TITLE_H } else { 0 };
        Some(Rectangle::new(loc - Point::from((0, t)), (size.w, size.h + t).into()))
    }

    /// The window under `pos` that a click would capture.
    fn window_at(&self, pos: Point<f64, Logical>) -> Option<Rectangle<i32, Logical>> {
        let p = pos.to_i32_round();
        self.space.elements().rev().filter_map(|w| self.window_rect(w)).find(|r| r.contains(p))
    }

    /// What the selection would capture right now.
    pub fn select_target(&self) -> Option<Rectangle<i32, Logical>> {
        let sel = self.shot.select.as_ref()?;
        let bounds = self.space.output_geometry(&sel.output)?;
        if let Some(start) = sel.start {
            let r = drag_rect(start, sel.now, bounds);
            if r.size.w >= 4 && r.size.h >= 4 {
                return Some(r);
            }
        }
        self.window_at(sel.now).and_then(|r| r.intersection(bounds))
    }

    pub fn select_motion(&mut self, pos: Point<f64, Logical>) {
        if let Some(sel) = self.shot.select.as_mut() {
            sel.now = pos;
            self.redraw();
        }
    }

    pub fn select_button(&mut self, pressed: bool, left: bool) {
        let Some(sel) = self.shot.select.as_mut() else { return };
        if !left {
            if pressed {
                self.select_cancel();
            }
            return;
        }
        if pressed {
            sel.start = Some(sel.now);
            self.redraw();
            return;
        }
        let target = self.select_target();
        let sel = self.shot.select.take().unwrap();
        let rect = target.or_else(|| self.space.output_geometry(&sel.output));
        if let Some(rect) = rect {
            self.shot.pending = Some(Request { output: sel.output, rect });
        }
        self.redraw();
    }

    /// Enter during the selection: the whole screen.
    pub fn select_whole(&mut self) {
        let Some(sel) = self.shot.select.take() else { return };
        if let Some(rect) = self.space.output_geometry(&sel.output) {
            self.shot.pending = Some(Request { output: sel.output, rect });
        }
        self.redraw();
    }

    pub fn select_cancel(&mut self) {
        self.shot.select = None;
        self.redraw();
    }

    pub fn shot_done(&mut self, done: Done) {
        match done {
            Done::Saved { path, png } => {
                crate::screenshot::set_clipboard(self, png);
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                tracing::info!("screenshot saved to {}", path.display());
                // A notification (kept in the list) says where it went; without
                // notify-send the compositor shows a toast itself.
                let has_notify = std::env::var_os("PATH")
                    .map(|p| std::env::split_paths(&p).any(|d| d.join("notify-send").is_file()))
                    .unwrap_or(false);
                if has_notify {
                    let argv: Vec<String> = vec![
                        "notify-send".into(),
                        "-a".into(),
                        "Screenshot".into(),
                        "-i".into(),
                        path.display().to_string(),
                        "Screenshot saved".into(),
                        format!("Copied to the clipboard · {name}"),
                    ];
                    crate::actions::spawn(&argv, &self.socket_name);
                } else {
                    self.shot.toast = Some(("Screenshot copied and saved to Pictures/Screenshots".into(), Instant::now()));
                }
            }
            Done::Failed(e) => {
                tracing::warn!("screenshot not saved: {e}");
                self.shot.toast = Some(("Screenshot failed".into(), Instant::now()));
            }
        }
        self.redraw();
    }
}

/// Put a PNG on the clipboard, for Wayland and X11 apps.
pub fn set_clipboard(wm: &mut Wm, png: Arc<Vec<u8>>) {
    let mimes = vec!["image/png".to_string()];
    smithay::wayland::selection::data_device::set_data_device_selection(&wm.display_handle, &wm.seat, mimes.clone(), Clip::Image(png.clone()));
    wm.shot.clip_image = Some(png);
    if let Some(xwm) = wm.xwm.as_mut() {
        let _ = xwm.new_selection(smithay::wayland::selection::SelectionTarget::Clipboard, Some(mimes));
    }
}

/// Hand the PNG to an app that pastes it.
pub fn write_clip(png: Arc<Vec<u8>>, fd: std::os::fd::OwnedFd) {
    std::thread::spawn(move || {
        use std::io::Write;
        let mut f = std::fs::File::from(fd);
        let _ = f.write_all(&png);
    });
}

/// The selection screen: dim around the chosen part, border, size, hint.
pub fn draw_select<R>(c: &mut Canvas<'_, R>, wm: &Wm, output: &Output, geo: Rectangle<i32, Logical>)
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    let Some(sel) = wm.shot.select.as_ref() else { return };
    let th = &wm.theme;
    let font = wm.font.as_ref();
    let dim = [0, 0, 0, 115];
    let full = Rectangle::from_size(geo.size);
    if &sel.output != output {
        c.solid(full, dim);
        return;
    }
    let target = wm.select_target().map(|r| Rectangle::new(r.loc - geo.loc, r.size));
    match target {
        Some(r) => {
            // Four boxes around the hole.
            c.solid(Rectangle::new((0, 0).into(), (geo.size.w, r.loc.y).into()), dim);
            c.solid(Rectangle::new((0, r.loc.y + r.size.h).into(), (geo.size.w, geo.size.h - r.loc.y - r.size.h).into()), dim);
            c.solid(Rectangle::new((0, r.loc.y).into(), (r.loc.x, r.size.h).into()), dim);
            c.solid(Rectangle::new((r.loc.x + r.size.w, r.loc.y).into(), (geo.size.w - r.loc.x - r.size.w, r.size.h).into()), dim);
            let b = 2;
            c.solid(Rectangle::new(r.loc - Point::from((b, b)), (r.size.w + 2 * b, b).into()), th.accent);
            c.solid(Rectangle::new((r.loc.x - b, r.loc.y + r.size.h).into(), (r.size.w + 2 * b, b).into()), th.accent);
            c.solid(Rectangle::new((r.loc.x - b, r.loc.y).into(), (b, r.size.h).into()), th.accent);
            c.solid(Rectangle::new((r.loc.x + r.size.w, r.loc.y).into(), (b, r.size.h).into()), th.accent);
            // Size, under the bottom-right corner (or inside when there is no room).
            let s = format!("{} × {}", r.size.w, r.size.h);
            if let Some(f) = font {
                let (tw, _) = crate::overlay::text_size(f, &s, 13.0, 200);
                let (w, h) = (tw + 20, 26);
                let mut x = r.loc.x + r.size.w - w;
                let mut y = r.loc.y + r.size.h + 8;
                if y + h > geo.size.h {
                    y = r.loc.y + r.size.h - h - 8;
                }
                x = x.max(4);
                c.panel(Rectangle::new((x, y).into(), (w, h).into()), 8.0, fade(th.s1, 0.95), None, 1.0);
                c.label_centered(font, &s, 13.0, th.text, x + w / 2, y + 3, w, 1.0);
            }
        }
        None => c.solid(full, dim),
    }
    // Hint pill at the top.
    let hint = "Drag to capture an area  ·  Click a window  ·  Enter for the whole screen  ·  Esc to cancel";
    if let Some(f) = font {
        let (tw, _) = crate::overlay::text_size(f, hint, 14.0, geo.size.w - 60);
        let (w, h) = (tw + 36, 40);
        let r = Rectangle::new(((geo.size.w - w) / 2, 64).into(), (w, h).into());
        c.panel(r, 20.0, fade(th.s1, 0.95), Some((th.s2, 1.0)), 1.0);
        c.label_centered(font, hint, 14.0, th.text, r.loc.x + w / 2, r.loc.y + 9, w - 20, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_rect_any_direction_and_clipped() {
        let b = Rectangle::from_size((100, 100).into());
        let r = drag_rect((80.0, 90.0).into(), (20.0, 10.0).into(), b);
        assert_eq!(r, Rectangle::new((20, 10).into(), (60, 80).into()));
        let r = drag_rect((50.0, 50.0).into(), (150.0, 150.0).into(), b);
        assert_eq!(r.size, (50, 50).into());
    }

    #[test]
    fn crop_cuts_flips_and_makes_opaque() {
        // 2×2 picture: rows [A B] [C D].
        let data = [1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0];
        let r = Rectangle::new((1, 0).into(), (1, 2).into());
        assert_eq!(crop(&data, 2, 2, r, false), vec![2, 0, 0, 255, 4, 0, 0, 255]);
        assert_eq!(crop(&data, 2, 2, r, true), vec![4, 0, 0, 255, 2, 0, 0, 255]);
    }

    #[test]
    fn png_round_trip() {
        let px = vec![255u8; 3 * 2 * 4];
        let png = encode_png(&px, 3, 2).unwrap();
        let dec = png::Decoder::new(std::io::Cursor::new(png));
        let reader = dec.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (3, 2));
    }

    #[test]
    fn file_name_has_date_and_time() {
        let t = chrono::Local::now();
        let p = target_path(t);
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("Screenshot_") && name.ends_with(".png"), "{name}");
        assert!(p.parent().unwrap().ends_with("Screenshots"));
    }
}
