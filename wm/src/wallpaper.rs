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
const FADE: f32 = 0.45;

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
        let buffer = MemoryRenderBuffer::from_slice(&r.rgba, Fourcc::Abgr8888, (w, h), r.key.scale, Transform::Normal, Some(opaque));
        // Only one picture fades out at a time.
        screen.previous = screen.current.take();
        screen.current = Some(Shown { key: r.key, buffer, since: Instant::now() });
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
                let _ = tx.send(Rendered { output: name, key, rgba: pic.rgba });
            }
        });
    }

    /// The pictures to draw for `output`, front first, with their opacity.
    /// Returns true while a fade is running.
    pub fn layers(&self, output: &Output, animate: bool) -> (Vec<(MemoryRenderBuffer, f32)>, bool) {
        let mut screens = self.screens.borrow_mut();
        let Some(screen) = screens.get_mut(&output.name()) else { return (Vec::new(), false) };
        let Some(cur) = &screen.current else { return (Vec::new(), false) };
        let t = if animate { (cur.since.elapsed().as_secs_f32() / FADE).clamp(0.0, 1.0) } else { 1.0 };
        let alpha = 1.0 - (1.0 - t).powi(3);
        if t >= 1.0 {
            screen.previous = None;
        }
        let mut out = vec![(cur.buffer.clone(), alpha)];
        if let Some(prev) = &screen.previous {
            out.push((prev.buffer.clone(), 1.0));
        }
        (out, t < 1.0)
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
        if scale_changed && self.theme.scale > 0.0 {
            self.apply_scale(self.theme.scale);
        }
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

    /// Change the scale of every screen and lay the desktop out again.
    pub fn apply_scale(&mut self, scale: f64) {
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        for output in &outputs {
            output.change_current_state(None, None, Some(smithay::output::Scale::Fractional(scale)), None);
            smithay::desktop::layer_map_for_output(output).arrange();
        }
        // Keep outputs side by side with their new logical widths.
        let mut x = 0;
        for output in &outputs {
            self.space.map_output(output, (x, 0));
            x += self.space.output_geometry(output).map(|g| g.size.w).unwrap_or(0);
        }
    }
}

/// Watch the settings file and reload when it changes (checked every second).
pub fn watch_config(handle: &smithay::reexports::calloop::LoopHandle<'static, CalloopData>) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    let modified = || std::fs::metadata(crate::theme::config_path()).and_then(|m| m.modified()).ok();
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

/// Put the computer to sleep after `sleep_after` idle minutes (checked every
/// 30 seconds). A fullscreen window on top (a video, a game) keeps it awake.
pub fn watch_idle(handle: &smithay::reexports::calloop::LoopHandle<'static, CalloopData>) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    let every = std::time::Duration::from_secs(30);
    handle
        .insert_source(Timer::from_duration(every), move |_, _, data| {
            let wm = &mut data.state;
            let minutes = wm.theme.sleep_after;
            let fullscreen = wm.space.elements().last().map(crate::render::is_fullscreen).unwrap_or(false);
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
