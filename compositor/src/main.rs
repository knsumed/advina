//! advina-compositor: the compositor of the advina desktop.
//!
//! It shows windows (floating, like a classic desktop), gives them rounded
//! corners and shadows later on, runs the workspaces and shortcuts, and
//! starts the advina shell (bar and popups).
//!
//! Started from the login screen it drives the screen directly; started
//! inside another desktop it opens as a window, which is handy for testing.

mod actions;
mod deco;
mod grabs;
mod handlers;
mod input;
mod displays;
mod ipc;
mod lock;
mod render;
mod state;
mod theme;
mod udev;
mod wallpaper;
mod winit;
mod xwayland;

use smithay::reexports::{calloop::EventLoop, wayland_server::Display};
pub use state::Wm;

pub struct CalloopData {
    pub state: Wm,
    /// Screens, GPU and input devices when running on real hardware.
    pub udev: Option<udev::UdevData>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Ok(filter) = tracing_subscriber::EnvFilter::try_from_default_env() {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    } else {
        tracing_subscriber::fmt().with_env_filter("warn,advina_compositor=info").init();
    }

    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        Some("--version") => {
            println!("advina-compositor {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("-h" | "--help") => {
            println!("usage: advina-compositor [--nested | --tty]\n\nWithout an option, it opens as a window inside another desktop if one is running, otherwise it takes over the screen.");
            return Ok(());
        }
        _ => {}
    }
    let nested = match arg.as_deref() {
        Some("--nested") => true,
        Some("--tty") => false,
        _ => std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some(),
    };

    let mut event_loop: EventLoop<'static, CalloopData> = EventLoop::try_new()?;
    let display: Display<Wm> = Display::new()?;
    let seat = if nested { "winit".to_string() } else { "seat0".to_string() };
    let state = Wm::new(&mut event_loop, display, &seat);
    let mut data = CalloopData { state, udev: None };

    if nested {
        winit::init_winit(&mut event_loop, &mut data)?;
    } else {
        udev::init_udev(&mut event_loop, &mut data)?;
    }

    wallpaper::watch_config(&data.state.loop_handle);
    wallpaper::watch_idle(&data.state.loop_handle);
    if let Err(e) = ipc::init(&data.state.loop_handle) {
        tracing::warn!("advina-compositor socket: {e}");
    }

    // Everything started from here talks to us.
    std::env::set_var("WAYLAND_DISPLAY", &data.state.socket_name);
    std::env::set_var("XDG_CURRENT_DESKTOP", "advina");
    std::env::set_var("XDG_SESSION_TYPE", "wayland");
    import_environment();
    xwayland::start(&mut data);
    startup(&data.state);

    event_loop.run(None, &mut data, |data| {
        if data.state.displays_dirty {
            data.state.displays_dirty = false;
            if data.udev.is_some() {
                udev::apply_displays(data);
            } else {
                data.state.arrange_screens();
            }
        }
        data.state.sync_x11();
        udev::render_if_needed(data);
        data.state.space.refresh();
        data.state.popups.cleanup();
        let _ = data.state.display_handle.flush_clients();
    })?;
    let _ = std::fs::remove_file(ipc::socket_path());
    Ok(())
}

/// Tell systemd and D-Bus where the screen is, so portals and apps started
/// by them find us.
pub fn import_environment() {
    let mut vars = vec!["WAYLAND_DISPLAY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE"];
    if std::env::var_os("DISPLAY").is_some() {
        vars.push("DISPLAY");
    }
    let _ = std::process::Command::new("systemctl").arg("--user").arg("import-environment").args(&vars).status();
    let _ = std::process::Command::new("dbus-update-activation-environment").arg("--systemd").args(vars).status();
}

/// The shell and the little helpers that come with the session.
fn startup(wm: &Wm) {
    let run = |cmd: &str| actions::spawn(&["sh".into(), "-c".into(), cmd.into()], &wm.socket_name);
    run("advina bar");
    // The welcome shows only until it has been finished once.
    run("advina welcome --first-run");
    run("command -v cliphist >/dev/null && wl-paste --watch cliphist store");
    if let Ok(extra) = std::env::var("ADVINA_WM_STARTUP") {
        run(&extra);
    }
}
