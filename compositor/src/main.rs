//! advina-compositor: the compositor of the advina desktop.
//!
//! It shows windows (floating, like a classic desktop), gives them rounded
//! corners and shadows later on, runs the workspaces and shortcuts, and
//! starts the advina shell (bar and popups).
//!
//! Started from the login screen it drives the screen directly; started
//! inside another desktop it opens as a window, which is handy for testing.

mod actions;
mod appicon;
mod deco;
mod grabs;
mod handlers;
mod input;
mod displays;
mod dock;
mod ipc;
mod lamp;
mod imagecopy;
mod lock;
mod overlay;
mod overview;
mod screenshot;
mod screencopy;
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
            println!("usage: advina-compositor [--nested | --tty] [--greeter]\n\nWithout an option, it opens as a window inside another desktop if one is running, otherwise it takes over the screen.\n--greeter shows only the advina login screen and quits when it is done (for greetd).");
            return Ok(());
        }
        _ => {}
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    let greeter = has("--greeter");
    let nested = if has("--nested") {
        true
    } else if has("--tty") {
        false
    } else {
        std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some()
    };

    let mut event_loop: EventLoop<'static, CalloopData> = EventLoop::try_new()?;
    let display: Display<Wm> = Display::new()?;
    let seat = if nested { "winit".to_string() } else { "seat0".to_string() };
    let state = Wm::new(&mut event_loop, display, &seat);
    // The pointer picture chosen in Settings, for us and for every app
    // started from here (a change shows at the next login).
    if !state.theme.cursor_theme.is_empty() {
        std::env::set_var("XCURSOR_THEME", &state.theme.cursor_theme);
    }
    std::env::set_var("XCURSOR_SIZE", state.theme.cursor_size.to_string());
    state.theme.export_terminal();
    let mut data = CalloopData { state, udev: None };

    if nested {
        winit::init_winit(&mut event_loop, &mut data)?;
    } else {
        udev::init_udev(&mut event_loop, &mut data)?;
    }

    wallpaper::watch_config(&data.state.loop_handle);
    wallpaper::watch_game_mode(&data.state.loop_handle);
    appicon::set_theme(&data.state.theme.icon_theme);
    if !greeter {
        // The login screen never sleeps or locks on its own.
        wallpaper::watch_idle(&data.state.loop_handle);
    }
    if let Err(e) = ipc::init(&data.state.loop_handle) {
        tracing::warn!("advina-compositor socket: {e}");
    }

    // Everything started from here talks to us.
    std::env::set_var("WAYLAND_DISPLAY", &data.state.socket_name);
    std::env::set_var("XDG_CURRENT_DESKTOP", "advina");
    std::env::set_var("XDG_SESSION_TYPE", "wayland");
    if greeter {
        start_greeter(&data.state)?;
    } else {
        import_environment();
        xwayland::start(&mut data);
        startup(&data.state);
    }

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
    // Portals left running by an earlier session (KDE, say) still point at
    // its screen and its settings: start them again for this one, so screen
    // sharing goes through us. Nothing happens when they are not running.
    let _ = std::process::Command::new("systemctl")
        .args(["--user", "--no-block", "try-restart", "xdg-desktop-portal-wlr.service", "xdg-desktop-portal.service"])
        .status();
}

/// Login screen mode: run only `advina greeter`, and stop when it exits
/// (greetd then starts the chosen session).
fn start_greeter(wm: &Wm) -> Result<(), Box<dyn std::error::Error>> {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    let exe = std::env::var("ADVINA_GREETER").unwrap_or_else(|_| "advina".into());
    let mut child = std::process::Command::new(&exe)
        .arg("greeter")
        .env("WAYLAND_DISPLAY", &wm.socket_name)
        .spawn()
        .map_err(|e| format!("cannot start the login screen ({exe} greeter): {e}"))?;
    let signal = wm.loop_signal.clone();
    wm.loop_handle
        .insert_source(Timer::from_duration(std::time::Duration::from_millis(250)), move |_, _, _| {
            match child.try_wait() {
                Ok(None) => TimeoutAction::ToDuration(std::time::Duration::from_millis(250)),
                status => {
                    if let Ok(Some(s)) = status {
                        if !s.success() {
                            tracing::warn!("the login screen stopped: {s}");
                        }
                    }
                    signal.stop();
                    TimeoutAction::Drop
                }
            }
        })
        .map_err(|e| format!("greeter watch: {e}"))?;
    Ok(())
}

const POLKIT_AGENT: &str = "for a in /usr/lib/polkit-kde-authentication-agent-1 /usr/libexec/polkit-kde-authentication-agent-1 \
    /usr/lib/x86_64-linux-gnu/libexec/polkit-kde-authentication-agent-1 /usr/lib/polkit-gnome/polkit-gnome-authentication-agent-1 \
    /usr/libexec/polkit-gnome-authentication-agent-1 /usr/lib/mate-polkit/polkit-mate-authentication-agent-1 \
    /usr/libexec/polkit-mate-authentication-agent-1 /usr/bin/lxqt-policykit-agent; do [ -x \"$a\" ] && exec \"$a\"; done";

/// The shell and the little helpers that come with the session.
fn startup(wm: &Wm) {
    let run = |cmd: &str| actions::spawn(&["sh".into(), "-c".into(), cmd.into()], &wm.socket_name);
    run("advina bar");
    run("advina notifications");
    run("advina widgets");
    // Exits at once when the dock is off.
    run("advina dock");
    // The welcome shows only until it has been finished once.
    run("advina welcome --first-run");
    // Apps set to start with the session (~/.config/autostart and the
    // system's, the XDG way).
    run("advina autostart");
    run("command -v cliphist >/dev/null && wl-paste --watch cliphist store");
    // The password window apps use to ask for admin rights (saving a
    // system file, installing for all users...): the first one installed.
    run(POLKIT_AGENT);
    if let Ok(extra) = std::env::var("ADVINA_WM_STARTUP") {
        run(&extra);
    }
}
