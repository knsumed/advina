use std::time::Duration;

use smithay::{
    backend::{
        renderer::{
            damage::OutputDamageTracker, gles::GlesRenderer,
        },
        winit::{self, WinitEvent},
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::calloop::EventLoop,
    utils::{Rectangle, Transform},
};

use crate::{CalloopData, Wm};
use smithay::desktop::layer_map_for_output;

pub fn init_winit(
    event_loop: &mut EventLoop<CalloopData>,
    data: &mut CalloopData,
) -> Result<(), Box<dyn std::error::Error>> {
    let state = &mut data.state;
    let display_handle = &mut state.display_handle.clone();

    let (mut backend, winit) = winit::init()?;

    let mode = Mode {
        size: backend.window_size(),
        refresh: 60_000,
    };

    let output = Output::new(
        "winit".to_string(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Smithay".into(),
            model: "Winit".into(),
        },
    );
    let _global = output.create_global::<Wm>(display_handle);
    output.change_current_state(Some(mode), Some(Transform::Flipped180), None, Some((0, 0).into()));
    output.set_preferred(mode);

    state.space.map_output(&output, (0, 0));
    state.screens.push(crate::displays::Known {
        name: "winit".into(),
        id: String::new(),
        width_mm: 0,
        height_mm: 0,
        modes: vec![window_mode(mode)],
        can_change_mode: false,
        output: Some(output.clone()),
    });
    state.arrange_screens();

    let mut damage_tracker = OutputDamageTracker::from_output(&output);


    event_loop.handle().insert_source(winit, move |event, _, data| {
        let state = &mut data.state;

        match event {
            WinitEvent::Resized { size, .. } => {
                output.change_current_state(
                    Some(Mode {
                        size,
                        refresh: 60_000,
                    }),
                    None,
                    None,
                    None,
                );
                for k in state.screens.iter_mut().filter(|k| k.name == "winit") {
                    k.modes = vec![window_mode(Mode { size, refresh: 60_000 })];
                }
                state.arrange_screens();
                layer_map_for_output(&output).arrange();
            }
            WinitEvent::Input(event) => {
                state.process_input_event(event);
            }
            WinitEvent::Redraw => {
                let size = backend.window_size();
                let damage = Rectangle::from_size(size);

                {
                    let (renderer, mut framebuffer) = backend.bind().unwrap();
                    let elements = crate::render::output_elements::<GlesRenderer>(state, renderer, &output, Vec::new());
                    let clear = state.theme.background_f32();
                    let _ = damage_tracker.render_output(renderer, &mut framebuffer, 0, &elements, clear);
                }
                backend.submit(Some(&[damage])).unwrap();
                crate::screenshot::capture_if_requested(backend.renderer(), state, &output);
                crate::screencopy::serve(backend.renderer(), state, &output, true);
                crate::imagecopy::serve(backend.renderer(), state, &output, true);

                state.space.elements().for_each(|window| {
                    window.send_frame(
                        &output,
                        state.start_time.elapsed(),
                        Some(Duration::ZERO),
                        |_, _| Some(output.clone()),
                    )
                });

                let map = layer_map_for_output(&output);
                for layer in map.layers() {
                    layer.send_frame(&output, state.start_time.elapsed(), Some(Duration::ZERO), |_, _| Some(output.clone()));
                }
                drop(map);
                crate::lock::send_frames(state, &output);
                state.send_x11_frames(&output, state.start_time.elapsed());
                state.space.refresh();
                state.popups.cleanup();
                let _ = state.display_handle.flush_clients();

                // Show the same pointer shape on the host window.
                let name = match (&state.edge_cursor, &state.cursor_status) {
                    (Some(n), _) => *n,
                    (None, smithay::input::pointer::CursorImageStatus::Named(icon)) => icon.name(),
                    _ => "default",
                };
                if let Ok(icon) = name.parse::<smithay::reexports::winit::window::CursorIcon>() {
                    backend.window().set_cursor(icon);
                }

                // Ask for redraw to schedule new frame.
                backend.window().request_redraw();
            }
            WinitEvent::CloseRequested => {
                state.loop_signal.stop();
            }
            _ => (),
        };
    })?;

    Ok(())
}

/// The nested window's one "mode": its size.
fn window_mode(mode: Mode) -> crate::displays::ModeInfo {
    crate::displays::ModeInfo { width: mode.size.w as u32, height: mode.size.h as u32, refresh: mode.refresh as u32, preferred: true }
}
