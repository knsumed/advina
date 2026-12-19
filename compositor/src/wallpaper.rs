//! The desktop picture, drawn by the compositor under everything else.
//!
//! Pictures are rendered on a worker thread (a large photo takes a moment to
//! decode) and handed back through a calloop channel. A new wallpaper fades
//! in over the previous one.

use std::{cell::RefCell, collections::HashMap, time::Instant};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::element::memory::MemoryRenderBuffer,
    },
    output::Output,
    reexports::calloop::channel::{self, Sender},
    utils::{Buffer, Rectangle, Size, Transform},
};

use crate::{state::Wm, CalloopData};

/// How long a new wallpaper takes to fade in.
const FADE: f32 = 0.9;

/// What a screen shows: which picture, at which pixel size and scale.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Key {
    pub id: String,
    pub width: i32,
    pub height: i32,
    pub scale: i32,
}

pub struct Shown {
    pub key: Key,
    pub buffer: MemoryRenderBuffer,
    /// The same picture, frosted: drawn behind glass windows.
    pub frosted: MemoryRenderBuffer,
    pub since: Instant,
}

#[derive(Default)]
pub struct Screen {
    pub current: Option<Shown>,
    /// The picture being faded out.
    pub previous: Option<Shown>,
    /// A render already on its way.
    pending: Option<Key>,
}

pub struct Rendered {
    output: String,
    key: Key,
    rgba: Vec<u8>,
    frosted: Vec<u8>,
}

pub struct Wallpapers {
    pub screens: RefCell<HashMap<String, Screen>>,
    tx: Sender<Rendered>,
}

impl Wallpapers {
    pub fn new(handle: &smithay::reexports::calloop::LoopHandle<'static, CalloopData>) -> Wallpapers {
        let (tx, rx) = channel::channel::<Rendered>();
        handle
            .insert_source(rx, |event, _, data| {
                if let channel::Event::Msg(r) = event {
                    data.state.wallpapers.done(r);
                    data.state.needs_redraw = true;
                }
            })
            .expect("wallpaper channel");
        Wallpapers { screens: RefCell::new(HashMap::new()), tx }
    }

    fn done(&self, r: Rendered) {
        let mut screens = self.screens.borrow_mut();
        let screen = screens.entry(r.output).or_default();
        if screen.pending.as_ref() == Some(&r.key) {
            screen.pending = None;
        }
        let (w, h) = (r.key.width, r.key.height);
        let opaque = vec![Rectangle::<i32, Buffer>::from_size(Size::from((w, h)))];
        let buffer = MemoryRenderBuffer::from_slice(&r.rgba, Fourcc::Abgr8888, (w, h), r.key.scale, Transform::Normal, Some(opaque.clone()));
        let frosted = MemoryRenderBuffer::from_slice(&r.frosted, Fourcc::Abgr8888, (w, h), r.key.scale, Transform::Normal, Some(opaque));
        // Only one picture fades out at a time.
        screen.previous = screen.current.take();
        screen.current = Some(Shown { key: r.key, buffer, frosted, since: Instant::now() });
    }

    /// Make sure `output` gets the picture it should show (called every frame).
    pub fn ensure(&self, output: &Output, id: &str) {
        let Some(mode) = output.current_mode() else { return };
        let scale = output.current_scale().integer_scale().max(1);
        let logical = output.current_transform().transform_size(mode.size).to_f64().to_logical(output.current_scale().fractional_scale());
        let key = Key { id: id.to_string(), width: logical.w.round() as i32 * scale, height: logical.h.round() as i32 * scale, scale };
        let mut screens = self.screens.borrow_mut();
        let screen = screens.entry(output.name()).or_default();
        if screen.current.as_ref().map(|s| &s.key) == Some(&key) || screen.pending.as_ref() == Some(&key) {
            return;
        }
        tracing::debug!("wallpaper {} for {}: {}x{} (scale {})", key.id, output.name(), key.width, key.height, key.scale);
        screen.pending = Some(key.clone());
        let tx = self.tx.clone();
        let name = output.name();
        std::thread::spawn(move || {
            let wp = advina_wallpaper::find(&key.id);
            let pic = advina_wallpaper::render(&wp, key.width as u32, key.height as u32)
                .or_else(|| advina_wallpaper::render(&advina_wallpaper::find(advina_wallpaper::DEFAULT), key.width as u32, key.height as u32));
            if let Some(pic) = pic {
                let frosted = frost(&pic.rgba, pic.width as usize, pic.height as usize);
                let _ = tx.send(Rendered { output: name, key, rgba: pic.rgba, frosted });
            }
        });
    }

    /// The frosted wallpaper of `output` (for glass windows), with its scale.
    pub fn frosted(&self, output: &Output) -> Option<(MemoryRenderBuffer, i32)> {
        let screens = self.screens.borrow();
        screens.get(&output.name())?.current.as_ref().map(|c| (c.frosted.clone(), c.key.scale))
    }

    /// The pictures to draw for `output`, front first, with their opacity
    /// and zoom (the new one settles from 6 % larger while it fades in, the
    /// old one drifts a little closer). Returns true while a fade is running.
    pub fn layers(&self, output: &Output, animate: bool) -> (Vec<(MemoryRenderBuffer, f32, f64)>, bool) {
        let mut screens = self.screens.borrow_mut();
        let Some(screen) = screens.get_mut(&output.name()) else { return (Vec::new(), false) };
        let Some(cur) = &screen.current else { return (Vec::new(), false) };
        let t = if animate { (cur.since.elapsed().as_secs_f32() / FADE).clamp(0.0, 1.0) } else { 1.0 };
        let ease = 1.0 - (1.0 - t).powi(3);
        if t >= 1.0 {
            screen.previous = None;
        }
        let mut out = vec![(cur.buffer.clone(), ease, 1.0 + 0.06 * (1.0 - ease as f64))];
        if let Some(prev) = &screen.previous {
            out.push((prev.buffer.clone(), 1.0, 1.0 + 0.03 * ease as f64));
        }
        (out, t < 1.0)
    }
}

/// Frosted glass: the picture shrunk, blurred, grown back smoothly and
/// lightened a touch. Opaque RGBA in, opaque RGBA out.
pub fn frost(rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    const DOWN: usize = 8;
    if w == 0 || h == 0 {
        return rgba.to_vec();
    }
    let (sw, sh) = (w.div_ceil(DOWN).max(1), h.div_ceil(DOWN).max(1));
    // Shrink: average of each DOWN×DOWN block.
    let mut small = vec![[0f32; 3]; sw * sh];
    for sy in 0..sh {
        for sx in 0..sw {
            let (mut acc, mut n) = ([0f32; 3], 0f32);
            for y in sy * DOWN..((sy + 1) * DOWN).min(h) {
                for x in sx * DOWN..((sx + 1) * DOWN).min(w) {
                    let i = (y * w + x) * 4;
                    for c in 0..3 {
                        acc[c] += rgba[i + c] as f32;
                    }
                    n += 1.0;
                }
            }
            small[sy * sw + sx] = acc.map(|v| v / n.max(1.0));
        }
    }
    // Three box blurs, across then down (close to a gaussian).
    let r = 3isize;
    for _ in 0..3 {
        let mut tmp = small.clone();
        for y in 0..sh {
            for x in 0..sw {
                let mut acc = [0f32; 3];
                for d in -r..=r {
                    let xx = (x as isize + d).clamp(0, sw as isize - 1) as usize;
                    for c in 0..3 {
                        acc[c] += small[y * sw + xx][c];
                    }
                }
                tmp[y * sw + x] = acc.map(|v| v / (2 * r + 1) as f32);
            }
        }
        for y in 0..sh {
            for x in 0..sw {
                let mut acc = [0f32; 3];
                for d in -r..=r {
                    let yy = (y as isize + d).clamp(0, sh as isize - 1) as usize;
                    for c in 0..3 {
                        acc[c] += tmp[yy * sw + x][c];
                    }
                }
                small[y * sw + x] = acc.map(|v| v / (2 * r + 1) as f32);
            }
        }
    }
    // Grow back with bilinear filtering, lightened by 8 %.
    let mut out = vec![255u8; w * h * 4];
    for y in 0..h {
        let fy = ((y as f32 + 0.5) / DOWN as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
        let (y0, ty) = (fy.floor() as usize, fy.fract());
        let y1 = (y0 + 1).min(sh - 1);
        for x in 0..w {
            let fx = ((x as f32 + 0.5) / DOWN as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
            let (x0, tx) = (fx.floor() as usize, fx.fract());
            let x1 = (x0 + 1).min(sw - 1);
            let i = (y * w + x) * 4;
            for c in 0..3 {
                let top = small[y0 * sw + x0][c] * (1.0 - tx) + small[y0 * sw + x1][c] * tx;
                let bottom = small[y1 * sw + x0][c] * (1.0 - tx) + small[y1 * sw + x1][c] * tx;
                let v = top * (1.0 - ty) + bottom * ty;
                out[i + c] = (v * 0.92 + 255.0 * 0.08).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod frost_tests {
    #[test]
    fn frost_smooths_a_hard_edge() {
        let (w, h) = (512, 16);
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let v = if x < w / 2 { 0 } else { 255 };
                let i = (y * w + x) * 4;
                px[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let f = super::frost(&px, w, h);
        assert_eq!(f.len(), px.len());
        let at = |x: usize| f[(8 * w + x) * 4];
        // Far from the edge: about the original, lightened.
        assert!(at(0) < 60 && at(511) > 230, "{} {}", at(0), at(511));
        // Near the edge: in between, and rising across it.
        assert!(at(250) > 40 && at(262) < 220 && at(250) < at(262), "{} {}", at(250), at(262));
        assert!(f.chunks(4).all(|p| p[3] == 255));
    }
}

impl Wm {
    /// Re-read the settings file: colours, font and wallpaper apply at once.
    pub fn reload_config(&mut self) {
        let generation = self.theme.generation + 1;
        let theme = crate::theme::Theme::load();
        if theme.font != self.theme.font {
            self.font = crate::deco::load_font(&theme.font).or_else(|| crate::deco::load_font("sans"));
        }
        let layout_changed = theme.keyboard_layout != self.theme.keyboard_layout;
        let scale_changed = theme.scale != self.theme.scale;
        self.theme = crate::theme::Theme { generation, ..theme };
        if layout_changed {
            self.apply_keyboard_layout();
        }
        for device in self.input_devices.clone() {
            crate::input::configure_device(device, &self.theme);
        }
        let displays = crate::displays::load();
        if scale_changed || displays != self.display_config {
            self.display_config = displays;
            self.displays_dirty = true;
        }
        crate::appicon::set_theme(&self.theme.icon_theme);
        self.theme.export_terminal();
        // Game mode settings may have changed (and `animations` with them).
        self.update_game_mode();
        self.needs_redraw = true;
    }

    pub fn apply_keyboard_layout(&mut self) {
        let layout = self.theme.keyboard_layout.clone();
        let keyboard = self.seat.get_keyboard().unwrap();
        let config = smithay::input::keyboard::XkbConfig { layout: &layout, ..Default::default() };
        if let Err(e) = keyboard.set_xkb_config(self, config) {
            tracing::warn!("keyboard layout {layout:?}: {e:?}");
        }
    }
}

/// Game mode follows fullscreen windows: look twice a second.
pub fn watch_game_mode(handle: &smithay::reexports::calloop::LoopHandle<'static, CalloopData>) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    let _ = std::fs::remove_file(crate::dock::game_flag());
    let _ = handle.insert_source(Timer::from_duration(std::time::Duration::from_millis(500)), |_, _, data| {
        data.state.update_game_mode();
        TimeoutAction::ToDuration(std::time::Duration::from_millis(500))
    });
}

/// Watch the settings file and reload when it changes (checked every second).
pub fn watch_config(handle: &smithay::reexports::calloop::LoopHandle<'static, CalloopData>) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    // config.toml and displays.toml.
    let modified = || {
        let m = |p: std::path::PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        (m(crate::theme::config_path()), m(crate::displays::path()))
    };
    let mut last = modified();
    handle
        .insert_source(Timer::from_duration(std::time::Duration::from_secs(1)), move |_, _, data| {
            let now = modified();
            if now != last {
                last = now;
                data.state.reload_config();
            }
            TimeoutAction::ToDuration(std::time::Duration::from_secs(1))
        })
        .expect("config watcher");
}

/// Lock the screen after `lock_after` idle minutes and put the computer to
/// sleep after `sleep_after` (checked every 30 seconds). A fullscreen window
/// on top (a video, a game) keeps it awake and unlocked.
pub fn watch_idle(handle: &smithay::reexports::calloop::LoopHandle<'static, CalloopData>) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    let every = std::time::Duration::from_secs(30);
    handle
        .insert_source(Timer::from_duration(every), move |_, _, data| {
            let wm = &mut data.state;
            let minutes = wm.theme.sleep_after;
            let fullscreen = wm.space.elements().last().map(crate::render::is_fullscreen).unwrap_or(false);
            let lock = wm.theme.lock_after;
            if lock > 0 && !wm.locked && !fullscreen && wm.last_input.elapsed() >= std::time::Duration::from_secs(lock as u64 * 60) {
                tracing::info!("idle for {lock} min: locking");
                crate::actions::spawn(&["advina".into(), "lock".into()], &wm.socket_name);
            }
            if minutes > 0 && !fullscreen && wm.last_input.elapsed() >= std::time::Duration::from_secs(minutes as u64 * 60) {
                tracing::info!("idle for {minutes} min: going to sleep");
                // Count from now, so waking up does not send it back to sleep.
                wm.last_input = Instant::now();
                // Lock first and give the lock screen a moment to draw, so
                // waking up never shows the desktop.
                let line = if wm.locked { "systemctl suspend" } else { "advina lock & sleep 1; systemctl suspend" };
                crate::actions::spawn(&["sh".into(), "-c".into(), line.into()], &wm.socket_name);
            }
            TimeoutAction::ToDuration(every)
        })
        .expect("idle watcher");
}
