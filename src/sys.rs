//! Talking to the system through the usual Linux command-line tools.
//!
//! Every function here degrades quietly: if a tool is missing, the value is
//! `None` and the shell shows a neutral state instead of crashing.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Run a command and return its output, giving up after two seconds: a
/// service that does not answer (bluetoothctl without bluetoothd waits
/// forever) must never freeze a popup.
fn run(cmd: &str, args: &[&str]) -> Option<String> {
    run_for(cmd, args, Duration::from_secs(2))
}

fn run_for(cmd: &str, args: &[&str], limit: Duration) -> Option<String> {
    use std::io::Read;
    let mut child = Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    // Read in a thread so a chatty command cannot fill the pipe and stall.
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                log_line(&format!("{cmd} {} did not answer in {}s", args.join(" "), limit.as_secs()));
                return None;
            }
        }
    };
    let out = reader.join().ok()?;
    if !status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out).trim().to_string())
}

/// Start a program and forget about it. What it prints goes to apps.log,
/// never to a pipe of ours: the program often outlives us (search, the
/// Store and the dock's menu close at once), and writing to a pipe nobody
/// reads any more kills it (Discord: "write EPIPE"). If it is missing or
/// fails, popups.log says so (advina-report gathers both).
pub fn spawn(cmd: &str, args: &[&str]) {
    let (stdout, stderr) = match app_log().and_then(|f| Some((f.try_clone().ok()?, f))) {
        Some((a, b)) => (Stdio::from(a), Stdio::from(b)),
        None => (Stdio::null(), Stdio::null()),
    };
    let child = Command::new(cmd).args(args).stdin(Stdio::null()).stdout(stdout).stderr(stderr).spawn();
    let line = format!("{cmd} {}", args.join(" "));
    match child {
        Err(e) => log_line(&format!("could not start {line}: {e}")),
        Ok(mut child) => {
            std::thread::spawn(move || match child.wait() {
                Ok(st) if st.success() => {}
                Ok(st) => log_line(&format!("{line} failed ({st}); its output is in apps.log")),
                Err(e) => log_line(&format!("{line}: {e}")),
            });
        }
    }
}

/// apps.log, for what started programs print (a new one past 1 MiB).
fn app_log() -> Option<std::fs::File> {
    let dir = popup_log()?.parent()?.to_path_buf();
    let path = dir.join("apps.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1024 * 1024) {
        let _ = std::fs::rename(&path, dir.join("apps.old.log"));
    }
    std::fs::OpenOptions::new().create(true).append(true).open(path).ok()
}

/// One timestamped line in popups.log.
pub fn log_line(msg: &str) {
    if let Some(mut f) = popup_log().and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()) {
        use std::io::Write;
        let _ = writeln!(f, "[{}] {msg}", chrono::Local::now().format("%H:%M:%S"));
    }
}

/// Start a shell command line (used for desktop-file Exec lines).
pub fn spawn_shell(line: &str) {
    spawn("sh", &["-c", &format!("{line} &")]);
}

// ---------- battery

pub fn battery() -> Option<u8> {
    let dir = std::fs::read_dir("/sys/class/power_supply").ok()?;
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with("BAT") {
            let v = std::fs::read_to_string(e.path().join("capacity")).ok()?;
            return v.trim().parse().ok();
        }
    }
    None
}

// ---------- volume (PipeWire / WirePlumber)

/// Parses `wpctl get-volume` output such as `Volume: 0.45 [MUTED]`.
pub fn parse_wpctl(s: &str) -> Option<(u8, bool)> {
    let v: f32 = s.split_whitespace().nth(1)?.parse().ok()?;
    Some(((v * 100.0).round().clamp(0.0, 150.0) as u8, s.contains("MUTED")))
}

pub fn volume() -> Option<(u8, bool)> {
    parse_wpctl(&run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?)
}

pub fn set_volume(pct: u8) {
    spawn("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{pct}%")]);
    spawn("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "0"]);
}

/// Audio outputs as (id, name, is_default), from `wpctl status`.
pub fn sinks() -> Vec<(u32, String, bool)> {
    run("wpctl", &["status"]).map(|s| parse_sinks(&s)).unwrap_or_default()
}

pub fn parse_sinks(status: &str) -> Vec<(u32, String, bool)> {
    let mut out = Vec::new();
    let mut in_audio = false;
    let mut in_sinks = false;
    for line in status.lines() {
        if !line.starts_with(' ') && !line.starts_with('\u{2502}') && !line.trim().is_empty() {
            in_audio = line.trim() == "Audio";
            in_sinks = false;
            continue;
        }
        let body = line.trim_start_matches([' ', '\u{2502}', '\u{251c}', '\u{2514}', '\u{2500}']).trim_end();
        if body.ends_with(':') {
            in_sinks = in_audio && body == "Sinks:";
            continue;
        }
        if !in_sinks || body.is_empty() {
            continue;
        }
        let default = body.starts_with('*');
        let body = body.trim_start_matches('*').trim();
        let Some((id, rest)) = body.split_once('.') else { continue };
        let Ok(id) = id.trim().parse::<u32>() else { continue };
        let name = rest.split(" [").next().unwrap_or(rest).trim().to_string();
        out.push((id, name, default));
    }
    out
}

pub fn set_default_sink(id: u32) {
    spawn("wpctl", &["set-default", &id.to_string()]);
}

/// One app playing sound: all its streams, as one slider.
#[derive(Debug, Clone, PartialEq)]
pub struct AppSound {
    pub name: String,
    /// PipeWire node ids of its streams.
    pub ids: Vec<u32>,
    /// 0-150, as wpctl shows it.
    pub volume: u8,
    pub muted: bool,
}

/// Apps playing sound right now, from `pw-dump`.
pub fn app_sounds() -> Vec<AppSound> {
    run("pw-dump", &[]).map(|s| parse_app_sounds(&s)).unwrap_or_default()
}

pub fn parse_app_sounds(dump: &str) -> Vec<AppSound> {
    let Ok(serde_json::Value::Array(objects)) = serde_json::from_str::<serde_json::Value>(dump) else { return vec![] };
    let mut out: Vec<AppSound> = Vec::new();
    for o in &objects {
        if o["type"] != "PipeWire:Interface:Node" {
            continue;
        }
        let info = &o["info"];
        let props = &info["props"];
        if props["media.class"] != "Stream/Output/Audio" {
            continue;
        }
        let Some(id) = o["id"].as_u64() else { continue };
        let name = ["application.name", "application.process.binary", "node.description", "node.name"]
            .iter()
            .find_map(|k| props[*k].as_str().filter(|v| !v.trim().is_empty()))
            .unwrap_or("App")
            .trim()
            .to_string();
        // Volumes are linear; wpctl (and so the sliders) show their cube root.
        let p = &info["params"]["Props"][0];
        // Like wpctl: the channel volumes, else the main one.
        let chan = p["channelVolumes"].as_array().and_then(|v| v.iter().filter_map(|x| x.as_f64()).reduce(f64::max));
        let linear = chan.or_else(|| p["volume"].as_f64()).unwrap_or(1.0);
        let volume = (linear.max(0.0).cbrt() * 100.0).round().clamp(0.0, 150.0) as u8;
        let muted = p["mute"].as_bool().unwrap_or(false);
        match out.iter_mut().find(|a| a.name.eq_ignore_ascii_case(&name)) {
            Some(a) => a.ids.push(id as u32),
            None => out.push(AppSound { name, ids: vec![id as u32], volume, muted }),
        }
    }
    out
}

pub fn set_app_volume(ids: &[u32], pct: u8) {
    for id in ids {
        spawn("wpctl", &["set-volume", &id.to_string(), &format!("{pct}%")]);
        spawn("wpctl", &["set-mute", &id.to_string(), "0"]);
    }
}

pub fn set_app_mute(ids: &[u32], mute: bool) {
    for id in ids {
        spawn("wpctl", &["set-mute", &id.to_string(), if mute { "1" } else { "0" }]);
    }
}

pub fn toggle_mute() {
    spawn("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]);
}

// ---------- brightness

/// Parses `brightnessctl -m` output: `name,class,current,pct%,max`.
pub fn parse_brightnessctl(s: &str) -> Option<u8> {
    s.split(',').nth(3)?.trim_end_matches('%').parse().ok()
}

pub fn brightness() -> Option<u8> {
    parse_brightnessctl(&run("brightnessctl", &["-m"])?)
}

pub fn set_brightness(pct: u8) {
    spawn("brightnessctl", &["-q", "set", &format!("{}%", pct.max(1))]);
}

// ---------- network & bluetooth

pub fn wifi_on() -> Option<bool> {
    Some(run("nmcli", &["-t", "-f", "WIFI", "radio"])? == "enabled")
}

pub fn wifi_ssid() -> Option<String> {
    let out = run("nmcli", &["-t", "-f", "ACTIVE,SSID", "dev", "wifi"])?;
    out.lines().find_map(|l| l.strip_prefix("yes:").map(|s| s.to_string()))
}

#[allow(dead_code)] // for the upcoming Wi-Fi list
pub fn wifi_networks() -> Vec<String> {
    let Some(out) = run("nmcli", &["-t", "-f", "SSID", "dev", "wifi", "list"]) else {
        return vec![];
    };
    let mut v: Vec<String> = Vec::new();
    for l in out.lines() {
        let l = l.trim();
        if !l.is_empty() && !v.iter().any(|x| x == l) {
            v.push(l.to_string());
        }
    }
    v.truncate(5);
    v
}

pub fn set_wifi(on: bool) {
    spawn("nmcli", &["radio", "wifi", if on { "on" } else { "off" }]);
}

#[allow(dead_code)] // for the upcoming Wi-Fi list
pub fn connect_wifi(ssid: &str) {
    spawn("nmcli", &["dev", "wifi", "connect", ssid]);
}

pub fn bluetooth_on() -> Option<bool> {
    let out = run("bluetoothctl", &["show"])?;
    Some(out.lines().any(|l| l.trim() == "Powered: yes"))
}

/// Switch Bluetooth and remember it for the next login (in the background).
pub fn set_bluetooth(on: bool) {
    std::thread::spawn(move || crate::net::set_power(on));
}

// ---------- night mode (drawn by advina-compositor)

pub fn night_on() -> bool {
    crate::theme::Config::load().night_light
}

pub fn set_night(on: bool) {
    // The compositor tints every screen itself (wlsunset needs a protocol
    // advina does not have). An old wlsunset left running is stopped.
    crate::theme::Config::set("night_light", on);
    if !on && run("pgrep", &["-x", "wlsunset"]).is_some() {
        spawn("pkill", &["-x", "wlsunset"]);
    }
}

// ---------- power profiles

pub fn power_profile() -> Option<String> {
    run("powerprofilesctl", &["get"])
}

pub fn set_power_profile(p: &str) {
    spawn("powerprofilesctl", &["set", p]);
}

pub fn power_action(a: &str) {
    match a {
        // Lock before sleeping (does nothing if already locked), so waking
        // up never shows the desktop.
        "sleep" => spawn_shell(&format!("'{}' lock & sleep 1; systemctl suspend", self_exe())),
        "restart" => spawn("systemctl", &["reboot"]),
        "shutdown" => spawn("systemctl", &["poweroff"]),
        "lock" => spawn(&self_exe(), &["lock"]),
        "logout" => {
            let _ = wm("quit");
        }
        _ => {}
    }
}

// ---------- music (MPRIS through playerctl)

#[derive(Debug, Clone, Default)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub position: f32,
    pub length: f32,
}

pub fn track() -> Option<Track> {
    let meta = run(
        "playerctl",
        &["metadata", "--format", "{{title}}\t{{artist}}\t{{status}}\t{{position}}\t{{mpris:length}}"],
    )?;
    let p: Vec<&str> = meta.split('\t').collect();
    if p.len() < 5 {
        return None;
    }
    Some(Track {
        title: p[0].to_string(),
        artist: p[1].to_string(),
        playing: p[2] == "Playing",
        position: p[3].parse::<f32>().unwrap_or(0.0) / 1e6,
        length: p[4].parse::<f32>().unwrap_or(0.0) / 1e6,
    })
}

pub fn player(cmd: &str) {
    spawn("playerctl", &[cmd]);
}

// ---------- workspaces (advina-compositor socket)

/// Send one command to the compositor and return its answer.
pub fn wm(cmd: &str) -> Option<String> {
    use std::io::{Read, Write};
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut s = std::os::unix::net::UnixStream::connect(dir.join("advina-compositor.sock")).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(300))).ok()?;
    s.write_all(format!("{cmd}\n").as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

/// Returns (number, is_current) for each workspace.
pub fn workspaces() -> Vec<(u8, bool)> {
    match wm("workspaces") {
        Some(out) => parse_workspaces(&out),
        None => vec![(1, true), (2, false), (3, false), (4, false)],
    }
}

/// Parses the "<n> <current> <busy>" lines from advina-compositor.
pub fn parse_workspaces(text: &str) -> Vec<(u8, bool)> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let n = it.next()?.parse::<u8>().ok()?;
            let current = it.next()? == "1";
            Some((n, current))
        })
        .collect()
}

pub fn focus_workspace(i: u8) {
    let _ = wm(&format!("workspace {i}"));
}

// ---------- game mode

/// The file the compositor keeps while game mode is on (its content says
/// "quiet" when notifications should wait).
pub fn game_flag() -> PathBuf {
    runtime_dir().join("advina-game")
}

/// Is game mode on right now (by hand, or a full-screen game)?
pub fn game_on() -> bool {
    game_flag().exists()
}

/// Should notifications wait because a game is on?
pub fn game_quiet() -> bool {
    std::fs::read_to_string(game_flag()).is_ok_and(|c| c.contains("quiet"))
}

// ---------- one instance per popup

fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// Is `pid` still the `advina <name>` that wrote the pid file? (A pid left
/// behind may since have gone to another program, even another part of
/// advina: never close or wait for that one.)
fn instance_alive(pid: u32, name: &str) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline")).map(|c| cmdline_is(&c, name)).unwrap_or(false)
}

fn cmdline_is(cmdline: &[u8], name: &str) -> bool {
    let mut args = cmdline.split(|b| *b == 0).map(String::from_utf8_lossy);
    let prog = args.next().unwrap_or_default();
    prog.rsplit('/').next().is_some_and(|p| p.starts_with("advina")) && args.next().is_some_and(|a| a == name)
}

/// If a popup with this name is already open, close it and return `true`
/// (so pressing the same button twice toggles it). Otherwise record our pid.
pub fn toggle_instance(name: &str) -> bool {
    let pidfile = runtime_dir().join(format!("advina-{name}.pid"));
    if let Ok(s) = std::fs::read_to_string(&pidfile) {
        if let Ok(pid) = s.trim().parse::<u32>() {
            if instance_alive(pid, name) && pid != std::process::id() {
                spawn("kill", &[&pid.to_string()]);
                let _ = std::fs::remove_file(&pidfile);
                return true;
            }
        }
    }
    let _ = std::fs::write(&pidfile, std::process::id().to_string());
    false
}

/// For apps: true if another instance runs; otherwise record this one.
pub fn already_running(name: &str) -> bool {
    let pidfile = runtime_dir().join(format!("advina-{name}.pid"));
    if let Ok(s) = std::fs::read_to_string(&pidfile) {
        if let Ok(pid) = s.trim().parse::<u32>() {
            if instance_alive(pid, name) && pid != std::process::id() {
                return true;
            }
        }
    }
    let _ = std::fs::write(&pidfile, std::process::id().to_string());
    false
}

/// Close every other popup, so only one is open at a time.
pub fn close_popups_except(keep: &str) {
    for name in ["panel", "music", "power", "search", "wallpapers", "menu", "tray-menu"] {
        if name == keep {
            continue;
        }
        let pidfile = runtime_dir().join(format!("advina-{name}.pid"));
        if let Ok(s) = std::fs::read_to_string(&pidfile) {
            if let Ok(pid) = s.trim().parse::<u32>() {
                if pid != std::process::id() && instance_alive(pid, name) {
                    spawn("kill", &[&pid.to_string()]);
                }
            }
            let _ = std::fs::remove_file(&pidfile);
        }
    }
}

pub fn release_instance(name: &str) {
    let _ = std::fs::remove_file(runtime_dir().join(format!("advina-{name}.pid")));
}

/// Leave the process cleanly from a popup.
pub fn quit(name: &str) -> ! {
    release_instance(name);
    std::process::exit(0)
}

/// Path of the running `advina` binary, so popups start the same build.
pub fn self_exe() -> String {
    exe_path(std::env::current_exe().ok().map(|p| p.to_string_lossy().to_string()))
}

/// The program to start the other parts with. After an update while the
/// desktop runs, the running file has been replaced and Linux names it
/// "… (deleted)": start the new file at the same place, or `advina` from PATH.
fn exe_path(current: Option<String>) -> String {
    let Some(p) = current else { return "advina".into() };
    let p = p.strip_suffix(" (deleted)").map(str::to_string).unwrap_or(p);
    if std::path::Path::new(&p).is_file() {
        p
    } else {
        "advina".into()
    }
}

/// Let the user choose a picture (Files in pick mode), copy it to their
/// wallpapers and use it. Returns its id, or None if cancelled. Blocks until
/// the Files window closes.
pub fn add_wallpaper() -> Option<String> {
    let out = std::process::Command::new(self_exe()).args(["files", "--pick-image"]).stderr(std::process::Stdio::null()).output().ok()?;
    let chosen = String::from_utf8_lossy(&out.stdout).lines().last()?.trim().to_string();
    if chosen.is_empty() {
        return None;
    }
    let id = advina_wallpaper::import(std::path::Path::new(&chosen)).ok()?;
    crate::theme::Config::set("wallpaper", id.as_str());
    Some(id)
}

pub fn open_popup(name: &str) {
    // What a popup prints (an error, a crash) goes to popups.log, which
    // advina-report gathers.
    let log = popup_log();
    let exe = self_exe();
    let stamp = chrono::Local::now().format("%H:%M:%S");
    if let Some(mut f) = log.as_ref().and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()) {
        use std::io::Write;
        let _ = writeln!(f, "[{stamp}] open {name} ({exe})");
    }
    let err = log
        .as_ref()
        .and_then(|p| std::fs::OpenOptions::new().append(true).open(p).ok())
        .map(Stdio::from)
        .unwrap_or_else(Stdio::null);
    if let Err(e) = Command::new(&exe).arg(name).stdin(Stdio::null()).stdout(Stdio::null()).stderr(err).spawn() {
        if let Some(mut f) = log.and_then(|p| std::fs::OpenOptions::new().append(true).open(p).ok()) {
            use std::io::Write;
            let _ = writeln!(f, "[{stamp}] could not start {exe} {name}: {e}");
        }
    }
}

/// ~/.local/state/advina/popups.log, kept small.
fn popup_log() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| crate::files::home().join(".local/state")).join("advina");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("popups.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::rename(&path, dir.join("popups.old.log"));
    }
    Some(path)
}

// ---------- clipboard history (cliphist)

/// Recent clipboard entries as (id line, preview text), newest first.
pub fn clipboard(limit: usize) -> Vec<(String, String)> {
    run("cliphist", &["list"])
        .map(|s| parse_cliphist(&s, limit))
        .unwrap_or_default()
}

pub fn parse_cliphist(s: &str, limit: usize) -> Vec<(String, String)> {
    s.lines()
        .filter_map(|l| {
            let (_, text) = l.split_once('\t')?;
            let text = text.trim();
            (!text.is_empty() && !text.starts_with("[[ binary")).then(|| (l.to_string(), text.chars().take(60).collect()))
        })
        .take(limit)
        .collect()
}

/// Put an entry back on the clipboard.
pub fn clipboard_copy(line: &str) {
    let quoted = line.replace('\'', "'\\''");
    spawn("sh", &["-c", &format!("printf '%s' '{quoted}' | cliphist decode | wl-copy")]);
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_sounds_from_pw_dump() {
        let dump = r#"[
          {"id": 40, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Sink", "node.name": "speakers"}}},
          {"id": 71, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Stream/Output/Audio", "application.name": "Firefox"},
             "params": {"Props": [{"volume": 0.3, "mute": false, "channelVolumes": [0.125, 0.125]}]}}},
          {"id": 72, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Stream/Output/Audio", "application.name": "Firefox"},
             "params": {"Props": [{"volume": 1.0, "mute": false, "channelVolumes": [1.0]}]}}},
          {"id": 80, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Stream/Output/Audio", "application.process.binary": "discord"},
             "params": {"Props": [{"mute": true, "channelVolumes": [1.0, 1.0]}]}}},
          {"id": 90, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Stream/Input/Audio", "application.name": "OBS"}}}
        ]"#;
        let apps = parse_app_sounds(dump);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0], AppSound { name: "Firefox".into(), ids: vec![71, 72], volume: 50, muted: false });
        assert_eq!(apps[1].name, "discord");
        assert!(apps[1].muted);
        assert_eq!(apps[1].volume, 100);
        assert!(parse_app_sounds("not json").is_empty());
    }

    use super::*;

    #[test]
    fn instance_is_matched_by_name() {
        assert!(cmdline_is(b"/usr/bin/advina\0panel\0", "panel"));
        assert!(cmdline_is(b"/usr/bin/advina (deleted)\0music\0", "music"));
        assert!(!cmdline_is(b"/usr/bin/advina\0bar\0", "panel"));
        assert!(!cmdline_is(b"/usr/bin/advina-compositor\0", "panel"));
        assert!(!cmdline_is(b"/usr/bin/vim\0panel\0", "panel"));
    }

    #[test]
    fn replaced_program_is_found_again() {
        assert_eq!(exe_path(Some("/bin/sh (deleted)".into())), "/bin/sh");
        assert_eq!(exe_path(Some("/no/such/advina (deleted)".into())), "advina");
        assert_eq!(exe_path(None), "advina");
    }

    #[test]
    fn cliphist_lines() {
        let v = parse_cliphist("3\thello world\n2\t[[ binary data 1 KiB png ]]\n1\t  \n", 5);
        assert_eq!(v, vec![("3\thello world".to_string(), "hello world".to_string())]);
    }

    #[test]
    fn wpctl() {
        assert_eq!(parse_wpctl("Volume: 0.45"), Some((45, false)));
        assert_eq!(parse_wpctl("Volume: 0.30 [MUTED]"), Some((30, true)));
        assert_eq!(parse_wpctl("garbage"), None);
    }

    #[test]
    fn brightnessctl() {
        assert_eq!(parse_brightnessctl("intel_backlight,backlight,48000,50%,96000"), Some(50));
    }

    #[test]
    fn wpctl_sinks() {
        let status = "PipeWire 'pipewire-0' [1.0.0]\n \u{2514}\u{2500} Clients:\n        31. wireplumber\n\nAudio\n \u{251c}\u{2500} Devices:\n \u{2502}      42. Built-in Audio                      [alsa]\n \u{2502}  \n \u{251c}\u{2500} Sinks:\n \u{2502}  *   46. Built-in Audio Analog Stereo        [vol: 0.40]\n \u{2502}      52. HDMI Output                         [vol: 1.00]\n \u{2502}  \n \u{251c}\u{2500} Sources:\n \u{2502}      47. Microphone                          [vol: 1.00]\n\nVideo\n \u{251c}\u{2500} Sinks:\n \u{2502}      60. Not audio\n";
        assert_eq!(parse_sinks(status), vec![(46, "Built-in Audio Analog Stereo".to_string(), true), (52, "HDMI Output".to_string(), false)]);
    }

    #[test]
    fn wm_workspaces() {
        assert_eq!(parse_workspaces("1 0 1\n2 1 0\nerror\n"), vec![(1, false), (2, true)]);
    }
}

// ---------- the user account

/// Login name and display name (the GECOS full name when set).
pub fn account() -> (String, String) {
    let login = std::env::var("USER").ok().filter(|u| !u.is_empty()).or_else(|| run("id", &["-un"])).unwrap_or_default();
    let full = run("getent", &["passwd", &login])
        .and_then(|l| l.split(':').nth(4).map(|g| g.split(',').next().unwrap_or("").to_string()))
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| login.clone());
    (login, full)
}

/// Whether a program is installed (found in PATH).
pub fn has(program: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|d| d.join(program).is_file()))
        .unwrap_or(false)
}

