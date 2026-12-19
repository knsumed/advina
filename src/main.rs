//! advina: a minimalist Wayland desktop shell.
//!
//! One binary, one subcommand per surface:
//!   advina bar      top bar (started by the compositor)
//!   advina panel    quick panel (Wi-Fi, Bluetooth, sound, brightness, battery)
//!   advina search   app search (Super key)
//!   advina music    music player
//!   advina power    sleep / restart / shut down
//!   advina wallpapers wallpaper picker
//!   advina menu X Y  desktop right-click menu
//!   advina settings the Settings app
//!   advina greeter  the login screen (run by greetd)
//!   advina store    the Store (Flatpak apps from Flathub)
//!   advina files [folder]  the Files app
//!   advina widgets  desktop widgets (started by the compositor)
//!   advina welcome  first-start setup (--first-run: only until finished once)
//!   advina settings-file open config.toml in an editor

mod apps;
mod displays;
mod files;
mod widgetdata;
mod flatpak;
mod greetd;
mod icons;
mod misc;
mod net;
mod notify;
mod pam;
mod sys;
mod sysmon;
mod sysadmin;
mod theme;
mod ui;

fn usage() {
    eprintln!("usage: advina <bar|panel|search|music|power|wallpapers|menu|settings|store|files|widgets|welcome|lock|greeter>");
}

/// What opens on a click draws on the CPU: starting the GPU renderer
/// (wgpu probes every Vulkan/GL driver) costs one to three seconds, the CPU
/// one a few milliseconds. The bar, the widgets and the full-screen
/// wallpaper carousel animate large areas,
/// so they keep the GPU. ICED_BACKEND (wgpu or tiny-skia) overrides this.
fn pick_renderer(cmd: &str) {
    if std::env::var_os("ICED_BACKEND").is_some() {
        return;
    }
    let gpu = matches!(cmd, "bar" | "widgets" | "lock" | "greeter" | "wallpapers");
    std::env::set_var("ICED_BACKEND", if gpu { "wgpu" } else { "tiny-skia" });
}

fn main() {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "bar".into());
    pick_renderer(&cmd);
    let popup = matches!(cmd.as_str(), "panel" | "search" | "music" | "power" | "wallpapers" | "menu");
    if popup {
        // Pressing the same button again closes the popup.
        if sys::toggle_instance(&cmd) {
            return;
        }
        sys::close_popups_except(&cmd);
    }
    let result = match cmd.as_str() {
        "bar" => ui::bar::run(),
        "autostart" => {
            misc::run_startup_apps();
            net::restore();
            return;
        }
        "notifications" => {
            // One notification service per session.
            if sys::already_running("notifications") {
                return;
            }
            ui::notifications::run()
        }
        "widgets" => {
            if sys::already_running("widgets") {
                return;
            }
            let r = ui::widgets::run();
            sys::release_instance("widgets");
            r
        }
        "dock" => {
            if sys::already_running("dock") {
                return;
            }
            let r = ui::dock::run();
            sys::release_instance("dock");
            r
        }
        "panel" => ui::panel::run(),
        "search" => ui::search::run(),
        "music" => ui::music::run(),
        "power" => ui::power::run(),
        "wallpapers" => ui::wallpapers::run(),
        "add-wallpaper" => {
            // From the picker's +: choose, then show the picker again with it.
            if sys::add_wallpaper().is_some() {
                sys::open_popup("wallpapers");
            }
            Ok(())
        }
        "connect-wifi" | "connect-bt" => {
            let args: Vec<String> = std::env::args().skip(1).collect();
            ui::connect::run(&args)
        }
        "menu" => {
            let arg = |n: usize| std::env::args().nth(n).and_then(|v| v.parse::<f32>().ok()).unwrap_or(40.0);
            ui::menu::run(arg(2), arg(3))
        }
        "settings" => {
            // One Settings window at a time.
            if sys::already_running("settings") {
                return;
            }
            let r = ui::settings::run();
            sys::release_instance("settings");
            if let Err(e) = r {
                eprintln!("advina settings: {e}");
                std::process::exit(1);
            }
            Ok(())
        }
        "greeter" => {
            if let Err(e) = ui::greeter::run() {
                eprintln!("advina greeter: {e}");
                std::process::exit(1);
            }
            Ok(())
        }
        "files" => {
            // Several Files windows may be open at once.
            let arg = std::env::args().nth(2);
            let r = if arg.as_deref() == Some("--pick-image") { ui::files::run_pick() } else { ui::files::run(arg) };
            if let Err(e) = r {
                eprintln!("advina files: {e}");
                std::process::exit(1);
            }
            Ok(())
        }
        "terminal" => {
            // Several terminal windows may be open at once.
            let args: Vec<String> = std::env::args().skip(2).collect();
            if let Err(e) = ui::terminal::run(args) {
                eprintln!("advina terminal: {e}");
                std::process::exit(1);
            }
            Ok(())
        }
        "sys-monitor" => {
            if sys::already_running("sys-monitor") {
                return;
            }
            let r = ui::sysmon::run();
            sys::release_instance("sys-monitor");
            if let Err(e) = r {
                eprintln!("advina sys-monitor: {e}");
                std::process::exit(1);
            }
            Ok(())
        }
        "store" => {
            if sys::already_running("store") {
                return;
            }
            let r = ui::store::run();
            sys::release_instance("store");
            if let Err(e) = r {
                eprintln!("advina store: {e}");
                std::process::exit(1);
            }
            Ok(())
        }
        "welcome" => {
            if sys::already_running("welcome") {
                return;
            }
            let first_run = std::env::args().any(|a| a == "--first-run");
            let r = ui::welcome::run(first_run);
            sys::release_instance("welcome");
            r
        }
        "lock" => {
            // One lock screen at a time; the compositor keeps the session
            // locked until it says the password was right.
            if sys::already_running("lock") {
                return;
            }
            let r = ui::lock::run();
            sys::release_instance("lock");
            if let Err(e) = r {
                eprintln!("advina lock: {e}");
                std::process::exit(1);
            }
            Ok(())
        }
        "settings-file" => {
            theme::Config::open_in_editor();
            Ok(())
        }
        "-h" | "--help" | "help" => {
            usage();
            Ok(())
        }
        "--version" => {
            println!("advina {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            usage();
            std::process::exit(2);
        }
    };
    if popup {
        sys::release_instance(&cmd);
    }
    if let Err(e) = result {
        eprintln!("advina {cmd}: {e}");
        std::process::exit(1);
    }
}
