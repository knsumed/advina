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
//!   advina viewer [FILE|FOLDER]  the Image Viewer
//!   advina emoji             the emoji picker (Super+.)
//!   advina tray-menu ITEM MENU X Y  right-click menu of a tray icon
//!   advina share-picker         "share what?" for screen sharing (choices on stdin)
//!   advina update   update the system in a terminal
//!   advina fetch    fastfetch in the theme colours

mod apps;
mod displays;
mod fetch;
mod files;
mod widgetdata;
mod flatpak;
mod greetd;
mod icons;
mod misc;
mod net;
mod notify;
mod pam;
mod record;
mod sys;
mod sysmon;
mod sysadmin;
mod theme;
mod tray;
mod ui;
mod update;

fn usage() {
    eprintln!("usage: advina <bar|panel|search|music|power|wallpapers|menu|settings|store|files|widgets|welcome|lock|greeter>");
}

/// What opens on a click draws on the CPU: starting the GPU renderer
/// (wgpu probes every Vulkan/GL driver) costs one to three seconds, the CPU
/// one a few milliseconds. The bar, the lock screen, the login screen and
/// the full-screen wallpaper carousel animate large areas, so they keep the
/// GPU. The widgets are small and must never vanish: they draw on the CPU,
/// out of reach of GPU driver trouble (Vulkan failing on NVIDIA).
/// ADVINA_RENDERER (wgpu or tiny-skia) overrides this. ICED_BACKEND is set
/// every time, so a popup started by the bar does not inherit the bar's.
fn pick_renderer(cmd: &str) {
    let gpu = matches!(cmd, "bar" | "lock" | "greeter" | "wallpapers");
    let backend = std::env::var("ADVINA_RENDERER").ok().filter(|b| b == "wgpu" || b == "tiny-skia");
    std::env::set_var("ICED_BACKEND", backend.as_deref().unwrap_or(if gpu { "wgpu" } else { "tiny-skia" }));
}

fn main() {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "bar".into());
    pick_renderer(&cmd);
    let popup = matches!(cmd.as_str(), "panel" | "search" | "music" | "power" | "wallpapers" | "menu" | "emoji" | "tray-menu");
    if popup {
        // Pressing the same button again closes the popup.
        if sys::toggle_instance(&cmd) {
            return;
        }
        sys::close_popups_except(&cmd);
    }
    let result = match cmd.as_str() {
        "bar" => ui::bar::run(),
        "update" => {
            update::run();
            return;
        }
        "fetch" => {
            fetch::run(&std::env::args().skip(2).collect::<Vec<_>>());
            return;
        }
        "record" => {
            record::toggle();
            return;
        }
        "autostart" => {
            fetch::write();
            misc::run_startup_apps();
            net::restore();
            net::watch();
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
        "emoji" => ui::emoji::run(),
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
        "share-picker" => ui::sharepicker::run(),
        "tray-menu" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            ui::traymenu::run(&args)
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
        "viewer" => {
            // Several viewer windows may be open at once.
            let args: Vec<String> = std::env::args().skip(2).collect();
            if let Err(e) = ui::viewer::run(args) {
                eprintln!("advina viewer: {e}");
                std::process::exit(1);
            }
            Ok(())
        }
        "editor" => {
            // Several editor windows may be open at once.
            let args: Vec<String> = std::env::args().skip(2).collect();
            if let Err(e) = ui::editor::run(args) {
                eprintln!("advina editor: {e}");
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
        "set-cursor" => {
            // Used by the installer: choose a cursor theme and apply it.
            let Some(name) = std::env::args().nth(2) else { return };
            theme::Config::set("cursor_theme", name.as_str());
            let cfg = theme::Config::load();
            misc::apply_look(&cfg.icon_theme, &cfg.cursor_theme, cfg.cursor_size);
            return;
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
