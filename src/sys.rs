//! Talking to the system through the usual Linux command-line tools.
//!
//! Every function here degrades quietly: if a tool is missing, the value is
//! `None` and the shell shows a neutral state instead of crashing.

use std::path::PathBuf;
use std::process::{Command, Stdio};

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Start a program and forget about it.
pub fn spawn(cmd: &str, args: &[&str]) {
    let _ = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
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

pub fn set_bluetooth(on: bool) {
    spawn("bluetoothctl", &["power", if on { "on" } else { "off" }]);
}

// ---------- night mode (wlsunset)

pub fn night_on() -> bool {
    run("pgrep", &["-x", "wlsunset"]).is_some()
}

pub fn set_night(on: bool) {
    if on {
        spawn("wlsunset", &["-t", "4000", "-T", "4001"]);
    } else {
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
        "sleep" => spawn("systemctl", &["suspend"]),
        "restart" => spawn("systemctl", &["reboot"]),
        "shutdown" => spawn("systemctl", &["poweroff"]),
        "lock" => spawn("loginctl", &["lock-session"]),
        "logout" => spawn("niri", &["msg", "action", "quit", "--skip-confirmation"]),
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

// ---------- workspaces (niri IPC)

/// Returns (index, is_active) for each workspace on the focused output.
pub fn workspaces() -> Vec<(u8, bool)> {
    let Some(out) = run("niri", &["msg", "--json", "workspaces"]) else {
        return vec![(1, true), (2, false), (3, false), (4, false)];
    };
    parse_workspaces(&out)
}

/// Very small parser for `niri msg --json workspaces`, so we do not need a JSON crate.
pub fn parse_workspaces(json: &str) -> Vec<(u8, bool)> {
    let mut v = Vec::new();
    for obj in json.split('}') {
        let idx = field(obj, "\"idx\":").and_then(|s| s.parse::<u8>().ok());
        let active = field(obj, "\"is_active\":").map(|s| s == "true");
        if let (Some(i), Some(a)) = (idx, active) {
            v.push((i, a));
        }
    }
    v.sort_by_key(|x| x.0);
    v.dedup_by_key(|x| x.0);
    v
}

fn field<'a>(obj: &'a str, key: &str) -> Option<&'a str> {
    let rest = &obj[obj.find(key)? + key.len()..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    Some(rest[..end].trim())
}

pub fn focus_workspace(i: u8) {
    spawn("niri", &["msg", "action", "focus-workspace", &i.to_string()]);
}

// ---------- one instance per popup

fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// If a popup with this name is already open, close it and return `true`
/// (so pressing the same button twice toggles it). Otherwise record our pid.
pub fn toggle_instance(name: &str) -> bool {
    let pidfile = runtime_dir().join(format!("advina-{name}.pid"));
    if let Ok(s) = std::fs::read_to_string(&pidfile) {
        if let Ok(pid) = s.trim().parse::<u32>() {
            let alive = std::fs::read_to_string(format!("/proc/{pid}/cmdline"))
                .map(|c| c.contains("advina"))
                .unwrap_or(false);
            if alive && pid != std::process::id() {
                spawn("kill", &[&pid.to_string()]);
                let _ = std::fs::remove_file(&pidfile);
                return true;
            }
        }
    }
    let _ = std::fs::write(&pidfile, std::process::id().to_string());
    false
}

/// Close every other popup, so only one is open at a time.
pub fn close_popups_except(keep: &str) {
    for name in ["panel", "music", "power", "search"] {
        if name == keep {
            continue;
        }
        let pidfile = runtime_dir().join(format!("advina-{name}.pid"));
        if let Ok(s) = std::fs::read_to_string(&pidfile) {
            if let Ok(pid) = s.trim().parse::<u32>() {
                if pid != std::process::id() {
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
    std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "advina".into())
}

pub fn open_popup(name: &str) {
    spawn(&self_exe(), &[name]);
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
    use super::*;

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
    fn niri_workspaces() {
        let j = r#"[{"id":3,"idx":2,"name":null,"output":"eDP-1","is_active":false,"is_focused":false,"active_window_id":null},{"id":1,"idx":1,"name":null,"output":"eDP-1","is_active":true,"is_focused":true,"active_window_id":7}]"#;
        assert_eq!(parse_workspaces(j), vec![(1, true), (2, false)]);
    }
}
