//! Wi-Fi (NetworkManager, through nmcli) and Bluetooth (BlueZ, through
//! bluetoothctl) for Settings > Connections and the small connect windows.
//!
//! Everything here blocks: call it from a thread, never from `update`.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Run a command for at most `limit`; (succeeded, stdout + stderr).
fn run_all(cmd: &str, args: &[&str], limit: Duration) -> (bool, String) {
    let Ok(mut child) = Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() else {
        return (false, format!("{cmd} is not installed"));
    };
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let o = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = out.as_mut() {
            let _ = o.read_to_string(&mut s);
        }
        s
    });
    let e = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = err.as_mut() {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let start = Instant::now();
    let ok = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st.success(),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let text = format!("{}{}", o.join().unwrap_or_default(), e.join().unwrap_or_default());
    (ok, text)
}

fn out(cmd: &str, args: &[&str]) -> Option<String> {
    let (ok, s) = run_all(cmd, args, Duration::from_secs(4));
    ok.then_some(s)
}

// ------------------------------------------------------------------ Wi-Fi

#[derive(Debug, Clone, PartialEq)]
pub struct Network {
    pub ssid: String,
    /// 0–100.
    pub signal: u8,
    pub secure: bool,
    pub active: bool,
    /// Saved before: connects without asking for the password.
    pub known: bool,
}

/// Split one line of `nmcli -t` output (':' separates, '\:' is a colon).
pub fn nm_fields(line: &str) -> Vec<String> {
    let mut v = vec![String::new()];
    let mut esc = false;
    for c in line.chars() {
        match (esc, c) {
            (true, c) => {
                v.last_mut().unwrap().push(c);
                esc = false;
            }
            (false, '\\') => esc = true,
            (false, ':') => v.push(String::new()),
            (false, c) => v.last_mut().unwrap().push(c),
        }
    }
    v
}

/// Networks in reach, strongest first, one line per name.
pub fn parse_networks(list: &str, saved: &[String]) -> Vec<Network> {
    let mut v: Vec<Network> = Vec::new();
    for l in list.lines() {
        let f = nm_fields(l);
        if f.len() < 4 || f[1].trim().is_empty() {
            continue;
        }
        let n = Network {
            active: f[0].trim() == "*",
            ssid: f[1].clone(),
            signal: f[2].trim().parse().unwrap_or(0),
            secure: !f[3].trim().is_empty() && f[3].trim() != "--",
            known: saved.iter().any(|s| s == &f[1]),
        };
        match v.iter_mut().find(|x| x.ssid == n.ssid) {
            Some(x) => {
                x.active |= n.active;
                x.signal = x.signal.max(n.signal);
            }
            None => v.push(n),
        }
    }
    v.sort_by(|a, b| b.active.cmp(&a.active).then(b.signal.cmp(&a.signal)));
    v
}

/// Saved Wi-Fi connections (their names, usually the network names).
fn saved_wifi() -> Vec<String> {
    out("nmcli", &["-t", "-f", "NAME,TYPE", "connection", "show"])
        .unwrap_or_default()
        .lines()
        .map(nm_fields)
        .filter(|f| f.len() >= 2 && f[1].contains("wireless"))
        .map(|f| f[0].clone())
        .collect()
}

/// Networks around; `rescan` asks the card to look again (a few seconds).
pub fn networks(rescan: bool) -> Vec<Network> {
    let saved = saved_wifi();
    let list = run_all(
        "nmcli",
        &["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "device", "wifi", "list", "--rescan", if rescan { "yes" } else { "auto" }],
        Duration::from_secs(if rescan { 15 } else { 6 }),
    );
    if !list.0 {
        return vec![];
    }
    parse_networks(&list.1, &saved)
}

/// What `connect` says when the network wants a password it was not given.
pub const NEEDS_PASSWORD: &str = "This network needs a password";

/// Connect, with a password for a secured network (or none to use the saved
/// one). Err: why not, in words a person understands.
pub fn connect(ssid: &str, password: Option<&str>) -> Result<(), String> {
    let password = password.filter(|p| !p.is_empty());
    let saved = saved_wifi().iter().any(|s| s == ssid);
    let (ok, text) = match password {
        None if saved => run_all("nmcli", &["connection", "up", "id", ssid], Duration::from_secs(45)),
        None => run_all("nmcli", &["device", "wifi", "connect", ssid], Duration::from_secs(45)),
        Some(p) => {
            // An old profile would keep the old (maybe wrong) password.
            if saved {
                forget_failed(ssid);
            }
            run_all("nmcli", &["device", "wifi", "connect", ssid, "password", p], Duration::from_secs(45))
        }
    };
    if ok {
        return Ok(());
    }
    crate::sys::log_line(&format!("wifi {ssid}: {}", text.trim()));
    let low = text.to_lowercase();
    let secrets = ["secrets were required", "no secrets", "802-11-wireless-security", "psk", "password", "key-mgmt"].iter().any(|k| low.contains(k));
    Err(if secrets {
        // A failed try without password leaves a useless profile behind:
        // it would make the network look "saved" next time.
        if password.is_some() || !saved {
            forget_failed(ssid);
        }
        if password.is_some() { "Wrong password".into() } else { NEEDS_PASSWORD.into() }
    } else if low.contains("not authorized") || low.contains("insufficient privileges") || low.contains("permission denied") {
        "Not allowed to change the network (polkit)".into()
    } else if low.contains("no network with ssid") {
        "This network is out of reach".into()
    } else if low.contains("not installed") {
        "NetworkManager (nmcli) is not installed".into()
    } else if low.contains("timeout") || text.is_empty() {
        "No answer from the network".into()
    } else {
        text.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("Could not connect").trim().trim_start_matches("Error: ").to_string()
    })
}

/// A wrong password must not stay saved: the next try would reuse it.
pub fn forget_failed(ssid: &str) {
    let _ = run_all("nmcli", &["connection", "delete", "id", ssid], Duration::from_secs(5));
}

pub fn disconnect(ssid: &str) {
    let _ = run_all("nmcli", &["connection", "down", "id", ssid], Duration::from_secs(10));
}

pub fn forget(ssid: &str) {
    let _ = run_all("nmcli", &["connection", "delete", "id", ssid], Duration::from_secs(10));
}

// -------------------------------------------------------------- Bluetooth

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub mac: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
}

/// `Device AA:BB:CC:DD:EE:FF Name` lines as (mac, name).
pub fn parse_devices(s: &str) -> Vec<(String, String)> {
    s.lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("Device ")?;
            let (mac, name) = rest.split_once(' ').unwrap_or((rest, rest));
            (mac.len() == 17).then(|| (mac.to_string(), name.trim().to_string()))
        })
        .collect()
}

/// Is the BlueZ service running? (Many distributions leave it off.)
pub fn service_running() -> bool {
    run_all("systemctl", &["is-active", "--quiet", "bluetooth.service"], Duration::from_secs(3)).0
}

/// Start the service (asks for the password) and unblock the radio.
pub fn start_service() -> Result<(), String> {
    let (ok, text) = run_all("pkexec", &["systemctl", "enable", "--now", "bluetooth.service"], Duration::from_secs(120));
    let _ = run_all("rfkill", &["unblock", "bluetooth"], Duration::from_secs(3));
    if ok {
        let _ = run_all("bluetoothctl", &["power", "on"], Duration::from_secs(5));
        Ok(())
    } else if text.contains("not installed") {
        Err("pkexec is not installed".into())
    } else {
        Err("Bluetooth could not be started".into())
    }
}

fn list(filter: Option<&str>) -> Vec<(String, String)> {
    try_list(filter).unwrap_or_default()
}

/// None when bluetoothctl did not answer (not the same as "no devices").
fn try_list(filter: Option<&str>) -> Option<Vec<(String, String)>> {
    let args: Vec<&str> = match filter {
        Some(f) => vec!["devices", f],
        None => vec!["devices"],
    };
    out("bluetoothctl", &args).map(|s| parse_devices(&s))
}

/// Known and nearby devices: paired ones first.
pub fn devices() -> Vec<Device> {
    let paired = list(Some("Paired"));
    let connected = list(Some("Connected"));
    let mut v: Vec<Device> = list(None)
        .into_iter()
        // Unnamed devices show their address as name: not useful.
        .filter(|(mac, name)| name.replace('-', ":") != *mac)
        .map(|(mac, name)| Device { paired: paired.iter().any(|p| p.0 == mac), connected: connected.iter().any(|c| c.0 == mac), mac, name })
        .collect();
    v.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.paired.cmp(&a.paired)).then(a.name.cmp(&b.name)));
    v
}

/// The connect window is pairing, connecting or searching: the watcher
/// leaves the radio alone for a moment.
fn busy_file() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("advina-bt-busy")
}

fn mark_busy() {
    let _ = std::fs::write(busy_file(), "");
}

fn busy() -> bool {
    std::fs::metadata(busy_file()).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age < Duration::from_secs(45))
}

/// Look for devices for `secs` seconds (blocking), then list them.
pub fn scan(secs: u64) -> Vec<Device> {
    mark_busy();
    let _ = run_all("rfkill", &["unblock", "bluetooth"], Duration::from_secs(3));
    let _ = run_all("bluetoothctl", &["power", "on"], Duration::from_secs(5));
    let _ = run_all("bluetoothctl", &["--timeout", &secs.to_string(), "scan", "on"], Duration::from_secs(secs + 5));
    devices()
}

/// Make sure the radio is on and BlueZ still knows the device (it forgets
/// devices seen in a search after a while): search a few seconds if not.
fn ready(mac: &str) {
    let _ = run_all("rfkill", &["unblock", "bluetooth"], Duration::from_secs(3));
    let _ = run_all("bluetoothctl", &["power", "on"], Duration::from_secs(5));
    if !list(None).iter().any(|(m, _)| m == mac) {
        // Search until it shows up (at most 8 s), not the whole time.
        let child = Command::new("bluetoothctl").args(["--timeout", "8", "scan", "on"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        if let Ok(mut child) = child {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(9) {
                std::thread::sleep(Duration::from_millis(400));
                if list(None).iter().any(|(m, _)| m == mac) || matches!(child.try_wait(), Ok(Some(_))) {
                    break;
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

// Note: `bluetoothctl --timeout N` always runs the full N seconds, even
// when the command is done at once: only searches use it.

/// One step of connecting, for the connect window.
pub fn pair(mac: &str) -> Result<(), String> {
    mark_busy();
    ready(mac);
    // No agent to answer questions here: "just works" pairing (the other
    // device, a phone say, may show a code to accept).
    let (ok, text) = run_all("bluetoothctl", &["--agent", "NoInputNoOutput", "pair", mac], Duration::from_secs(35));
    if ok || text.contains("Pairing successful") || text.contains("AlreadyExists") {
        let _ = run_all("bluetoothctl", &["trust", mac], Duration::from_secs(5));
        return Ok(());
    }
    crate::sys::log_line(&format!("bluetooth pair {mac}: {}", text.trim()));
    if text.contains("not available") {
        Err("The device is not in reach: put it in pairing mode".into())
    } else if text.contains("AuthenticationFailed") || text.contains("AuthenticationCanceled") || text.contains("AuthenticationRejected") {
        Err("The device refused the pairing".into())
    } else if text.contains("No default controller") || text.contains("org.bluez.Error.NotReady") {
        Err("Bluetooth is off".into())
    } else {
        Err("Pairing failed: is the device in pairing mode?".into())
    }
}

pub fn connect_device(mac: &str) -> Result<(), String> {
    mark_busy();
    pause(mac, false);
    // Headphones often connect by themselves right after pairing.
    if connected(mac) {
        let _ = run_all("bluetoothctl", &["trust", mac], Duration::from_secs(5));
        remember(mac, true);
        return audio_check(mac);
    }
    ready(mac);
    let mut last = String::new();
    for attempt in 0..3 {
        let (ok, text) = run_all("bluetoothctl", &["connect", mac], Duration::from_secs(25));
        if ok || text.contains("Connection successful") || connected(mac) {
            let _ = run_all("bluetoothctl", &["trust", mac], Duration::from_secs(5));
            remember(mac, true);
            return audio_check(mac);
        }
        last = text;
        if last.contains("profile-unavailable") || last.contains("No default controller") || last.contains("NotReady") {
            break;
        }
        // BlueZ lost sight of it (sleeping or low-energy devices): look
        // for it until it shows up; otherwise just try again.
        if attempt < 2 {
            if last.contains("not available") || last.contains("DoesNotExist") {
                ready(mac);
            } else {
                std::thread::sleep(Duration::from_millis(800));
            }
        }
    }
    crate::sys::log_line(&format!("bluetooth connect {mac}: {}", last.trim()));
    connect_error(&last)
}

/// Headphones and speakers: "connected" means nothing until the sound
/// system made an output of them. Wait for it and make it the one in use;
/// if it does not come, repair what usually stops it and try once more.
fn audio_check(mac: &str) -> Result<(), String> {
    let info = out("bluetoothctl", &["info", mac]).unwrap_or_default();
    if !is_audio(&info) {
        return Ok(());
    }
    if let Some(id) = wait_audio(mac, 8) {
        let _ = run_all("wpctl", &["set-default", &id.to_string()], Duration::from_secs(3));
        return Ok(());
    }
    if !bt_audio_installed() {
        crate::sys::log_line("bluetooth: PipeWire has no Bluetooth module (libspa bluez5)");
        return Err("Bluetooth audio is not installed: run advina-update".into());
    }
    crate::sys::log_line(&format!("bluetooth {mac}: connected but no sound output, restarting WirePlumber"));
    let _ = wireplumber_without_seat_check();
    let _ = run_all("systemctl", &["--user", "restart", "wireplumber.service"], Duration::from_secs(10));
    std::thread::sleep(Duration::from_secs(2));
    let _ = run_all("bluetoothctl", &["disconnect", mac], Duration::from_secs(10));
    std::thread::sleep(Duration::from_secs(1));
    let _ = run_all("bluetoothctl", &["connect", mac], Duration::from_secs(25));
    if let Some(id) = wait_audio(mac, 10) {
        let _ = run_all("wpctl", &["set-default", &id.to_string()], Duration::from_secs(3));
        return Ok(());
    }
    let (_, log) = run_all("journalctl", &["--user", "-u", "wireplumber", "-n", "15", "--no-pager"], Duration::from_secs(5));
    crate::sys::log_line(&format!("bluetooth {mac}: still no sound output. WirePlumber says:\n{log}"));
    Err("Connected, but it gives no sound output (details in advina-report)".into())
}

/// Does `bluetoothctl info` describe something that plays sound?
pub fn is_audio(info: &str) -> bool {
    info.lines().any(|l| {
        let l = l.trim();
        l.starts_with("UUID: Audio Sink") || l.starts_with("UUID: Headset") || l.starts_with("UUID: Handsfree") || l.starts_with("Icon: audio")
    })
}

/// Wait up to `secs` for the sound output of a Bluetooth device.
fn wait_audio(mac: &str, secs: u64) -> Option<u32> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        if let Some(id) = out("pw-dump", &[]).and_then(|j| audio_node(&j, mac)) {
            return Some(id);
        }
        std::thread::sleep(Duration::from_millis(700));
    }
    None
}

/// The id of the PipeWire output made for the device `mac`, from pw-dump.
pub fn audio_node(dump: &str, mac: &str) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_str(dump).ok()?;
    v.as_array()?.iter().find_map(|o| {
        let props = o.get("info")?.get("props")?;
        let addr = props.get("api.bluez5.address")?.as_str()?;
        let class = props.get("media.class")?.as_str()?;
        (addr.eq_ignore_ascii_case(mac) && class == "Audio/Sink").then(|| o.get("id")?.as_u64().map(|i| i as u32))?
    })
}

fn bt_audio_installed() -> bool {
    ["/usr/lib/spa-0.2/bluez5", "/usr/lib64/spa-0.2/bluez5", "/usr/lib/x86_64-linux-gnu/spa-0.2/bluez5", "/usr/lib/aarch64-linux-gnu/spa-0.2/bluez5"]
        .iter()
        .any(|d| std::path::Path::new(d).is_dir())
}

/// WirePlumber only lets Bluetooth audio work for a login it sees as
/// active; some logins are not seen that way. Turn that check off for this
/// user. True when the file was written now.
pub fn wireplumber_without_seat_check() -> bool {
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| crate::files::home().join(".config"))
        .join("wireplumber/wireplumber.conf.d");
    let path = dir.join("50-advina-bluetooth.conf");
    if path.exists() {
        return false;
    }
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(
        &path,
        "# Written by advina: Bluetooth audio whether or not the login looks active.\n\
         wireplumber.profiles = {\n  main = {\n    monitor.bluez.seat-monitoring = disabled\n  }\n}\n",
    )
    .is_ok()
}

fn connect_error(text: &str) -> Result<(), String> {
    if text.contains("No default controller") || text.contains("NotReady") {
        Err("Bluetooth is off".into())
    } else if text.contains("profile-unavailable") {
        Err("No Bluetooth audio support: run advina-update".into())
    } else if text.contains("not available") || text.contains("DoesNotExist") {
        Err("The device is not in reach: turn it on and bring it closer".into())
    } else {
        Err("Could not connect: is the device on and near?".into())
    }
}

fn connected(mac: &str) -> bool {
    out("bluetoothctl", &["info", mac]).map(|i| i.lines().any(|l| l.trim() == "Connected: yes")).unwrap_or(false)
}

// ---------- remembered state (Bluetooth on or off, devices to reconnect)

fn state_file() -> std::path::PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| crate::files::home().join(".local/state"))
        .join("advina/bluetooth")
}

/// `off` on a line of its own turns Bluetooth off at login; other lines
/// are devices to connect again.
#[derive(Debug, Default, PartialEq)]
pub struct BtState {
    pub off: bool,
    pub devices: Vec<String>,
}

pub fn parse_state(s: &str) -> BtState {
    let mut st = BtState::default();
    for l in s.lines().map(str::trim) {
        if l == "off" {
            st.off = true;
        } else if l.len() == 17 && !st.devices.iter().any(|d| d == l) {
            st.devices.push(l.to_string());
        }
    }
    st
}

fn write_state(st: &BtState) {
    let mut text = String::new();
    if st.off {
        text.push_str("off\n");
    }
    for d in &st.devices {
        text.push_str(d);
        text.push('\n');
    }
    let path = state_file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

pub fn load_state() -> BtState {
    parse_state(&std::fs::read_to_string(state_file()).unwrap_or_default())
}

/// Remember (or forget) a device to connect again at login.
fn remember(mac: &str, keep: bool) {
    let mut st = load_state();
    st.devices.retain(|d| d != mac);
    if keep {
        st.devices.push(mac.to_string());
    }
    write_state(&st);
}

/// Bluetooth switched on or off by the user: kept for the next login.
pub fn set_power(on: bool) {
    let mut st = load_state();
    st.off = !on;
    write_state(&st);
    if on {
        let _ = run_all("rfkill", &["unblock", "bluetooth"], Duration::from_secs(3));
    }
    let _ = run_all("bluetoothctl", &["power", if on { "on" } else { "off" }], Duration::from_secs(8));
}

/// At login: put Bluetooth back the way the user left it (on unless they
/// turned it off), waiting for the service and the radio after a boot.
pub fn restore() {
    let st = load_state();
    if st.off {
        let _ = run_all("bluetoothctl", &["power", "off"], Duration::from_secs(8));
        return;
    }
    let start = Instant::now();
    let mut on = false;
    while start.elapsed() < Duration::from_secs(30) {
        let _ = run_all("rfkill", &["unblock", "bluetooth"], Duration::from_secs(3));
        let (_, show) = run_all("bluetoothctl", &["show"], Duration::from_secs(5));
        if show.lines().any(|l| l.trim() == "Powered: yes") {
            on = true;
            break;
        }
        if show.contains("Controller") {
            let _ = run_all("bluetoothctl", &["power", "on"], Duration::from_secs(8));
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    if !on {
        crate::sys::log_line("bluetooth: no radio came up at login");
        return;
    }
    // The devices themselves are connected by watch(), right after.
}

/// Disconnected by hand: no reconnecting until the next login (it stays
/// remembered, so it comes back by itself after a reboot).
pub fn disconnect_device(mac: &str) {
    pause(mac, true);
    let _ = run_all("bluetoothctl", &["disconnect", mac], Duration::from_secs(10));
}

pub fn forget_device(mac: &str) {
    remember(mac, false);
    pause(mac, false);
    let _ = run_all("bluetoothctl", &["remove", mac], Duration::from_secs(10));
}

fn paused_file() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("advina-bt-paused")
}

fn paused() -> Vec<String> {
    std::fs::read_to_string(paused_file()).unwrap_or_default().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

fn pause(mac: &str, on: bool) {
    let mut v = paused();
    v.retain(|m| m != mac);
    if on {
        v.push(mac.to_string());
    }
    let _ = std::fs::write(paused_file(), v.join("\n"));
}

/// How long to wait before calling a remembered device again, `since` it
/// went away: often at first (headphones switched off and on again), then
/// less and less, so a device left off all day costs next to nothing.
/// (A call to a device that is off takes about 5 s to give up.)
pub fn retry_gap(since: Duration) -> Duration {
    Duration::from_secs(match since.as_secs() {
        0..=119 => 4,
        120..=599 => 10,
        _ => 20,
    })
}

/// A remembered device just connected (by itself, or because we called
/// it): headphones get their sound output, and it becomes the one in use.
fn on_connected(mac: String) {
    std::thread::spawn(move || {
        let info = out("bluetoothctl", &["info", &mac]).unwrap_or_default();
        if !is_audio(&info) {
            return;
        }
        match wait_audio(&mac, 12) {
            Some(id) => {
                let _ = run_all("wpctl", &["set-default", &id.to_string()], Duration::from_secs(3));
            }
            None => crate::sys::log_line(&format!("bluetooth: {mac} connected but no sound output yet")),
        }
    });
}

/// For the whole session: any device that gets connected is remembered,
/// and remembered ones are connected again as soon as they are switched on
/// (headphones turned off and on, after a reboot, back in range...).
/// Looks every 2 seconds; a device that went away is called again every
/// couple of seconds at first.
pub fn watch() {
    if crate::sys::already_running("bt-watch") {
        return;
    }
    crate::sys::log_line("bluetooth: watching for remembered devices");
    let display = std::env::var_os("XDG_RUNTIME_DIR").zip(std::env::var_os("WAYLAND_DISPLAY")).map(|(d, w)| std::path::PathBuf::from(d).join(w));
    let start = Instant::now();
    // When each device went away (or when watching began), and when to call it next.
    let mut lost: std::collections::HashMap<String, Instant> = std::collections::HashMap::new();
    let mut next: std::collections::HashMap<String, Instant> = std::collections::HashMap::new();
    let mut misses: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut was: Vec<String> = list(Some("Connected")).into_iter().map(|d| d.0).collect();
    let mut trusted: Vec<String> = Vec::new();
    let mut paired: Vec<String> = Vec::new();
    let mut tick: u64 = 0;
    loop {
        if tick > 0 {
            std::thread::sleep(Duration::from_secs(2));
        }
        tick += 1;
        // The session is over.
        if display.as_ref().is_some_and(|d| !d.exists()) {
            break;
        }
        let st = load_state();
        if st.off {
            continue;
        }
        let Some(show) = out("bluetoothctl", &["show"]) else { continue };
        // Off (airplane mode, a key, another tool): leave it off.
        if !show.lines().any(|l| l.trim() == "Powered: yes") {
            continue;
        }
        // Pairing or searching in the connect window: keep the radio free.
        if busy() {
            continue;
        }
        // No answer this time: look again later rather than think all went away.
        let Some(now) = try_list(Some("Connected")) else { continue };
        let now: Vec<String> = now.into_iter().map(|d| d.0).collect();
        for mac in now.iter().filter(|m| !was.contains(m)) {
            lost.remove(mac);
            next.remove(mac);
            misses.remove(mac);
            if !st.devices.contains(mac) {
                remember(mac, true);
            }
            crate::sys::log_line(&format!("bluetooth: {mac} connected"));
            on_connected(mac.clone());
        }
        for mac in was.iter().filter(|m| !now.contains(m)) {
            crate::sys::log_line(&format!("bluetooth: {mac} went away"));
            lost.insert(mac.clone(), Instant::now());
            // BlueZ and the device try by themselves first.
            next.insert(mac.clone(), Instant::now() + Duration::from_secs(3));
        }
        was = now;
        if paired.is_empty() || tick % 15 == 1 {
            paired = list(Some("Paired")).into_iter().map(|d| d.0).collect();
        }
        let held = paused();
        for mac in &st.devices {
            if !paired.contains(mac) || was.contains(mac) || held.contains(mac) {
                continue;
            }
            // Trusted devices may connect to us by themselves.
            if !trusted.contains(mac) {
                let _ = run_all("bluetoothctl", &["trust", mac], Duration::from_secs(5));
                trusted.push(mac.clone());
            }
            if next.get(mac).is_some_and(|t| Instant::now() < *t) {
                continue;
            }
            let (ok, text) = run_all("bluetoothctl", &["connect", mac], Duration::from_secs(20));
            if ok || text.contains("Connection successful") || connected(mac) {
                // The next look sees it connected and sets up its sound.
                next.remove(mac);
                break;
            }
            let n = misses.entry(mac.clone()).or_insert(0);
            *n += 1;
            if *n <= 2 {
                let why = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no answer").trim().to_string();
                crate::sys::log_line(&format!("bluetooth: {mac} not reachable yet ({why})"));
            }
            let since = lost.get(mac).copied().unwrap_or(start).elapsed();
            next.insert(mac.clone(), Instant::now() + retry_gap(since));
            // One call per look: with several devices off, each call taking
            // ~5 s, the others connecting by themselves are still seen soon.
            break;
        }
    }
    crate::sys::release_instance("bt-watch");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_slow_down() {
        let g = |s| retry_gap(Duration::from_secs(s));
        assert!(g(0) <= Duration::from_secs(5));
        assert!(g(30) < g(300) && g(300) < g(3600));
        assert_eq!(g(3600), g(86400));
    }

    #[test]
    fn bluetooth_audio_is_found() {
        assert!(is_audio("Device AA\n\tIcon: audio-headset\n"));
        assert!(is_audio("\tUUID: Audio Sink                (0000110b-0000-1000-8000-00805f9b34fb)\n"));
        assert!(!is_audio("\tIcon: input-mouse\n\tUUID: Human Interface Device\n"));
        let dump = r#"[{"id":31,"info":{"props":{"media.class":"Audio/Sink","node.name":"alsa"}}},
            {"id":77,"info":{"props":{"media.class":"Audio/Source","api.bluez5.address":"AA:BB:CC:DD:EE:FF"}}},
            {"id":78,"info":{"props":{"media.class":"Audio/Sink","api.bluez5.address":"AA:BB:CC:DD:EE:FF"}}},
            {"id":5,"type":"PipeWire:Interface:Client"}]"#;
        assert_eq!(audio_node(dump, "aa:bb:cc:dd:ee:ff"), Some(78));
        assert_eq!(audio_node(dump, "11:22:33:44:55:66"), None);
    }

    #[test]
    fn bluetooth_state_is_read() {
        let st = parse_state("off\nAA:BB:CC:DD:EE:FF\nAA:BB:CC:DD:EE:FF\njunk\n");
        assert!(st.off);
        assert_eq!(st.devices, vec!["AA:BB:CC:DD:EE:FF"]);
        assert_eq!(parse_state(""), BtState::default());
    }

    #[test]
    fn nmcli_lines_are_read() {
        assert_eq!(nm_fields(r"*:My\:Box:80:WPA2"), vec!["*", "My:Box", "80", "WPA2"]);
        let list = "*:Home:70:WPA2\n:Cafe:40:\n:Home:90:WPA2\n::20:WPA2\n:Neighbour:55:WPA1 WPA2\n";
        let n = parse_networks(list, &["Cafe".into()]);
        assert_eq!(n.len(), 3);
        assert_eq!(n[0], Network { ssid: "Home".into(), signal: 90, secure: true, active: true, known: false });
        assert_eq!(n[1].ssid, "Neighbour");
        assert!(!n[2].secure && n[2].known);
    }

    #[test]
    fn bluetoothctl_lines_are_read() {
        let d = parse_devices("Device 11:22:33:44:55:66 WH-1000XM4\nDevice AA:BB:CC:DD:EE:FF AA-BB-CC-DD-EE-FF\n[CHG] Controller x\n");
        assert_eq!(d[0], ("11:22:33:44:55:66".into(), "WH-1000XM4".into()));
        assert_eq!(d.len(), 2);
    }
}
