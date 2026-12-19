//! A tiny text socket so the shell can talk to the compositor.
//!
//! `$XDG_RUNTIME_DIR/advina-compositor.sock`, one command per connection:
//!   workspaces      -> one line per workspace: "<n> <current 0|1> <busy 0|1>"
//!   workspace <n>   -> switch to workspace n (starting at 1)
//!   close           -> close the focused window
//!   quit            -> log out
//!   reload          -> re-read config.toml and displays.toml
//!   outputs         -> the screens, as one line of JSON (see displays.rs)
//!   screenshot [area|screen|window] -> take a screenshot
//!   overview        -> open or close the overview (Super+A)
//!   windows         -> every window, as one line of JSON
//!   dock <edge> <thickness> <length> -> JSON: is the dock covered, game mode, windows
//!   activate <id> [toggle] -> bring a window forward (toggle: put it away if in front)
//!   close <id>      -> close that window
//!   game            -> "1" while game mode is on

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;

use smithay::reexports::calloop::{generic::Generic, Interest, LoopHandle, Mode, PostAction};

use crate::{actions::Action, state::Wm, CalloopData};

pub fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join("advina-compositor.sock")
}

pub fn init(handle: &LoopHandle<'static, CalloopData>) -> std::io::Result<()> {
    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    listener.set_nonblocking(true)?;
    handle
        .insert_source(Generic::new(listener, Interest::READ, Mode::Level), |_, listener, data| {
            while let Ok((stream, _)) = listener.accept() {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(200)));
                let mut line = String::new();
                let mut reader = BufReader::new(&stream);
                if reader.read_line(&mut line).is_ok() {
                    let reply = handle_command(&mut data.state, line.trim());
                    let mut stream = &stream;
                    let _ = stream.write_all(reply.as_bytes());
                }
            }
            Ok(PostAction::Continue)
        })
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(())
}

pub fn handle_command(wm: &mut Wm, cmd: &str) -> String {
    let mut parts = cmd.split_whitespace();
    match parts.next() {
        Some("workspaces") => wm
            .workspace_summary()
            .into_iter()
            .map(|(n, cur, busy)| format!("{n} {} {}\n", cur as u8, busy as u8))
            .collect(),
        Some("workspace") => match parts.next().and_then(|n| n.parse::<usize>().ok()) {
            Some(n) if n >= 1 => {
                wm.run(Action::Workspace(n - 1));
                "ok\n".into()
            }
            _ => "error: workspace <n>\n".into(),
        },
        Some("quit") => {
            wm.run(Action::Quit);
            "ok\n".into()
        }
        Some("reload") => {
            wm.reload_config();
            "ok\n".into()
        }
        Some("outputs") => serde_json::to_string(&wm.outputs_info()).unwrap_or_default() + "\n",
        Some("screenshot") => {
            use crate::screenshot::Kind;
            let kind = match parts.next() {
                Some("area") | None => Kind::Area,
                Some("screen") => Kind::Screen,
                Some("window") => Kind::Window,
                _ => return "error: screenshot area|screen|window\n".into(),
            };
            wm.run(Action::Screenshot(kind));
            "ok\n".into()
        }
        Some("overview") => {
            wm.run(Action::Overview);
            "ok\n".into()
        }
        Some("close") => match parts.next().and_then(|n| n.parse::<u64>().ok()) {
            Some(id) => if wm.close_id(id) { "ok\n".into() } else { "error: no such window\n".into() },
            None => {
                wm.run(Action::Close);
                "ok\n".into()
            }
        },
        Some("windows") => serde_json::to_string(&wm.windows_info()).unwrap_or_default() + "\n",
        Some("dock") => {
            let edge = parts.next().unwrap_or("bottom").to_string();
            let thick = parts.next().and_then(|n| n.parse().ok()).unwrap_or(72);
            let len = parts.next().and_then(|n| n.parse().ok()).unwrap_or(400);
            serde_json::to_string(&wm.dock_state(&edge, thick, len)).unwrap_or_default() + "\n"
        }
        Some("activate") => match parts.next().and_then(|n| n.parse::<u64>().ok()) {
            Some(id) => {
                let toggle = parts.next() == Some("toggle");
                if wm.activate_id(id, toggle) { "ok\n".into() } else { "error: no such window\n".into() }
            }
            None => "error: activate <id>\n".into(),
        },
        Some("game") => format!("{}\n", wm.game as u8),
        _ => "error: unknown command\n".into(),
    }
}
