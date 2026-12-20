//! Screen sharing: the wlr-screencopy protocol, which xdg-desktop-portal-wlr
//! uses to feed PipeWire (Discord, OBS, browsers sharing the screen).
//!
//! A client asks for a frame of a screen (or part of it), we say what buffer
//! we fill (shared memory, XRGB8888), it hands one over, and the next time
//! that screen is drawn we copy the picture in and say it is ready. With
//! `copy_with_damage` we wait for something to change; a still screen still
//! gets a frame now and then so the stream never stalls.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use smithay::{
    backend::allocator::{dmabuf::Dmabuf, Buffer},
    backend::renderer::{gles::GlesTexture, Bind, ExportMem, ImportAll, ImportMem, Offscreen, Renderer, Texture},
    output::Output,
    reexports::{
        calloop::{
            timer::{TimeoutAction, Timer},
            LoopHandle,
        },
        wayland_protocols_wlr::screencopy::v1::server::{
            zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
            zwlr_screencopy_manager_v1::{self, ZwlrScreencopyManagerV1},
        },
        wayland_server::{
            protocol::{wl_buffer::WlBuffer, wl_shm},
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
        },
    },
    utils::{Physical, Rectangle, Size},
};

use crate::{state::Wm, CalloopData};

/// A still screen is sent again after this long.
pub(crate) const KEEPALIVE: Duration = Duration::from_millis(250);

/// What a frame object will capture (None: it already failed).
pub struct FrameData(Mutex<Option<Target>>);

#[derive(Clone)]
struct Target {
    output: Output,
    /// Inside the screen, in pixels.
    region: Rectangle<i32, Physical>,
}

/// A frame with its buffer, waiting for the screen to be drawn.
pub struct Pending {
    frame: ZwlrScreencopyFrameV1,
    buffer: WlBuffer,
    /// A GPU buffer: the screen is drawn straight into it.
    gpu: Option<Dmabuf>,
    target: Target,
    damage: bool,
    since: Instant,
}

pub fn init(dh: &DisplayHandle, handle: &LoopHandle<'static, CalloopData>) {
    dh.create_global::<Wm, ZwlrScreencopyManagerV1, _>(3, ());
    // Waiting for damage on a still screen: send a frame anyway now and then.
    let _ = handle.insert_source(Timer::from_duration(KEEPALIVE), |_, _, data| {
        let st = &data.state;
        if st.screencopy.iter().any(|p| p.since.elapsed() >= KEEPALIVE) || st.capture_frames.iter().any(|p| p.waited(KEEPALIVE)) {
            data.state.redraw();
        }
        TimeoutAction::ToDuration(KEEPALIVE / 2)
    });
}

/// The screen's size in pixels, upright.
fn screen_size(wm: &Wm, output: &Output) -> Option<Size<i32, Physical>> {
    let geo = wm.space.output_geometry(output)?;
    Some(geo.size.to_f64().to_physical(output.current_scale().fractional_scale()).to_i32_round())
}

impl GlobalDispatch<ZwlrScreencopyManagerV1, ()> for Wm {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, resource: New<ZwlrScreencopyManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwlrScreencopyManagerV1, ()> for Wm {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwlrScreencopyManagerV1,
        request: zwlr_screencopy_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let (frame, output, region) = match request {
            zwlr_screencopy_manager_v1::Request::CaptureOutput { frame, output, .. } => (frame, output, None),
            zwlr_screencopy_manager_v1::Request::CaptureOutputRegion { frame, output, x, y, width, height, .. } => {
                (frame, output, Some(Rectangle::<i32, smithay::utils::Logical>::new((x, y).into(), (width, height).into())))
            }
            _ => return,
        };
        let target = Output::from_resource(&output).and_then(|output| {
            let size = screen_size(state, &output)?;
            let whole = Rectangle::from_size(size);
            let region = match region {
                Some(r) => r.to_f64().to_physical(output.current_scale().fractional_scale()).to_i32_round().intersection(whole)?,
                None => whole,
            };
            // Frames are in the screen's own orientation; clients turn them
            // upright with the screen's transform.
            let region = output.current_transform().transform_rect_in(region, &size);
            (region.size.w > 0 && region.size.h > 0).then_some(Target { output, region })
        });
        let frame = data_init.init(frame, FrameData(Mutex::new(target.clone())));
        match target {
            Some(t) => {
                let (w, h) = (t.region.size.w as u32, t.region.size.h as u32);
                frame.buffer(wl_shm::Format::Xrgb8888, w, h, w * 4);
                if frame.version() >= 3 {
                    // The screen sharing portal will not share without this
                    // offer, but GPU buffers freeze on hybrid laptops (the
                    // viewer keeps its first import). A made-up format code
                    // (the portal rejects 0) matches none of our dmabuf
                    // formats, so it falls back to shared memory, filled
                    // on the CPU every frame.
                    if t.region.loc == (0, 0).into() && screen_size(state, &t.output).map(|s| t.output.current_transform().transform_size(s)) == Some(t.region.size) {
                        frame.linux_dmabuf(u32::from_le_bytes(*b"ADV0"), w, h);
                    }
                    frame.buffer_done();
                }
            }
            None => frame.failed(),
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, FrameData> for Wm {
    fn request(
        state: &mut Self,
        _: &Client,
        frame: &ZwlrScreencopyFrameV1,
        request: zwlr_screencopy_frame_v1::Request,
        data: &FrameData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let (buffer, damage) = match request {
            zwlr_screencopy_frame_v1::Request::Copy { buffer } => (buffer, false),
            zwlr_screencopy_frame_v1::Request::CopyWithDamage { buffer } => (buffer, true),
            _ => return,
        };
        // One copy per frame object.
        let Some(target) = data.0.lock().unwrap().take() else {
            frame.failed();
            return;
        };
        let (w, h) = (target.region.size.w, target.region.size.h);
        let whole = target.region.loc == (0, 0).into()
            && screen_size(state, &target.output).map(|s| target.output.current_transform().transform_size(s)) == Some(target.region.size);
        let gpu = smithay::wayland::dmabuf::get_dmabuf(&buffer).ok().cloned();
        let fits = match &gpu {
            Some(d) => whole && d.size() == (w, h).into(),
            None => smithay::wayland::shm::with_buffer_contents(&buffer, |_, len, b| {
                matches!(b.format, wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888)
                    && b.width == w
                    && b.height == h
                    && b.stride >= w * 4
                    && b.offset as usize + b.stride as usize * h as usize <= len
            })
            .unwrap_or(false),
        };
        if !fits {
            frame.failed();
            return;
        }
        state.screencopy.push(Pending { frame: frame.clone(), buffer, gpu, target, damage, since: Instant::now() });
        if !damage {
            state.redraw();
        }
    }

    fn destroyed(state: &mut Self, _: smithay::reexports::wayland_server::backend::ClientId, frame: &ZwlrScreencopyFrameV1, _: &FrameData) {
        state.screencopy.retain(|p| &p.frame != frame);
    }
}

/// After `output` was drawn: fill the buffers waiting for it. Frames that
/// wait for damage are served when the screen changed (it was just drawn
/// because something did) or when they have waited long enough.
pub fn serve<R>(renderer: &mut R, wm: &mut Wm, output: &Output, changed: bool)
where
    R: Renderer + ImportAll + ImportMem + Offscreen<GlesTexture> + Bind<GlesTexture> + Bind<Dmabuf> + ExportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    let due = |p: &Pending| &p.target.output == output && (!p.damage || changed || p.since.elapsed() >= KEEPALIVE);
    if !wm.screencopy.iter().any(|p| due(p)) {
        return;
    }
    let (ready, rest): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut wm.screencopy).into_iter().partition(|p| due(p));
    wm.screencopy = rest;
    let now = monotonic();
    let (gpu, cpu): (Vec<Pending>, Vec<Pending>) = ready.into_iter().partition(|p| p.gpu.is_some());
    for p in gpu {
        if !p.frame.is_alive() {
            continue;
        }
        let mut dmabuf = p.gpu.clone().unwrap();
        match crate::screenshot::render_into(renderer, &mut dmabuf, wm, output, output.current_transform()) {
            Ok(()) => send_ready(&p, now),
            Err(e) => {
                tracing::warn!("screen sharing: {e}");
                p.frame.failed();
            }
        }
    }
    if cpu.is_empty() {
        return;
    }
    let picture = crate::screenshot::render_rgba(renderer, wm, output, output.current_transform());
    for p in cpu {
        if !p.frame.is_alive() {
            continue;
        }
        let Ok((data, w, h, flipped)) = picture.as_ref().map(|(d, s, f)| (d, s.w as usize, s.h as usize, *f)) else {
            p.frame.failed();
            continue;
        };
        let rgba = crate::screenshot::crop(data, w, h, p.target.region, flipped);
        let written = fill_shm(&p.buffer, &rgba, p.target.region.size.w as usize, p.target.region.size.h as usize);
        if !written {
            p.frame.failed();
            continue;
        }
        send_ready(&p, now);
    }
}

/// Copy upright RGBA rows of `w`x`h` into a shared-memory XRGB8888 buffer
/// of that size; false if the buffer does not fit.
pub(crate) fn fill_shm(buffer: &WlBuffer, rgba: &[u8], w: usize, h: usize) -> bool {
    smithay::wayland::shm::with_buffer_contents_mut(buffer, |ptr, len, b| {
        let (bw, bh, stride, off) = (b.width as usize, b.height as usize, b.stride as usize, b.offset as usize);
        if bw != w || bh != h || stride < bw * 4 || off + stride * bh > len || rgba.len() < bw * bh * 4 {
            return false;
        }
        // SAFETY: the range was checked against the pool's size above.
        let out = unsafe { std::slice::from_raw_parts_mut(ptr.add(off), stride * bh) };
        for y in 0..bh {
            let src = &rgba[y * bw * 4..(y + 1) * bw * 4];
            let dst = &mut out[y * stride..y * stride + bw * 4];
            // RGBA bytes to XRGB8888 (B, G, R, X in memory).
            for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = 255;
            }
        }
        true
    })
    .unwrap_or(false)
}

fn send_ready(p: &Pending, now: Duration) {
    p.frame.flags(zwlr_screencopy_frame_v1::Flags::empty());
    if p.damage {
        p.frame.damage(0, 0, p.target.region.size.w as u32, p.target.region.size.h as u32);
    }
    let secs = now.as_secs();
    p.frame.ready((secs >> 32) as u32, secs as u32, now.subsec_nanos());
}

/// CLOCK_MONOTONIC, as screencopy timestamps are.
pub(crate) fn monotonic() -> Duration {
    smithay::utils::Clock::<smithay::utils::Monotonic>::new().now().into()
}
