//! System settings that belong to the whole computer (login, firewall, time,
//! language, accounts). Reading them needs no password; changing them goes
//! through `advina-admin` in a terminal, which asks for it (sudo).

use std::process::{Command, Stdio};

fn read(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Run `advina-admin ARGS…` in a terminal, so its password question and
/// messages show. Arguments are passed as they are, never through a shell line.
pub fn admin(args: &[&str]) {
    let mut all = vec!["-c", "exec ${ADVINA_TERMINAL:-advina terminal} -e \"$@\"", "sh", "advina-admin"];
    all.extend_from_slice(args);
    crate::sys::spawn("sh", &all);
}

/// The user for whom greetd logs in by itself, from its config.
pub fn greetd_autologin(conf: &str) -> Option<String> {
    let mut inside = false;
    for line in conf.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            inside = l == "[initial_session]";
            continue;
        }
        if inside {
            if let Some(v) = l.strip_prefix("user").map(str::trim_start).and_then(|r| r.strip_prefix('=')) {
                return Some(v.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

/// Automatic login: `None` when no known login screen is installed.
pub fn autologin() -> Option<bool> {
    let mut found = false;
    if let Ok(c) = std::fs::read_to_string("/etc/greetd/config.toml") {
        found = true;
        if greetd_autologin(&c).is_some() {
            return Some(true);
        }
    }
    if std::path::Path::new("/etc/sddm.conf.d/advina-autologin.conf").exists() {
        return Some(true);
    }
    if crate::sys::has("sddm") {
        found = true;
    }
    if let Ok(c) = std::fs::read_to_string("/etc/lightdm/lightdm.conf") {
        found = true;
        if c.lines().any(|l| l.trim().starts_with("autologin-user=") && l.trim().len() > "autologin-user=".len()) {
            return Some(true);
        }
    }
    for f in ["/etc/gdm3/custom.conf", "/etc/gdm/custom.conf"] {
        if let Ok(c) = std::fs::read_to_string(f) {
            found = true;
            if c.lines().any(|l| l.replace(' ', "").eq_ignore_ascii_case("AutomaticLoginEnable=true")) {
                return Some(true);
            }
        }
    }
    found.then_some(false)
}

/// The firewall: `None` when neither ufw nor firewalld is installed.
pub fn firewall() -> Option<bool> {
    if crate::sys::has("ufw") || std::path::Path::new("/usr/sbin/ufw").exists() {
        let conf = std::fs::read_to_string("/etc/ufw/ufw.conf").unwrap_or_default();
        return Some(conf.lines().any(|l| l.trim() == "ENABLED=yes"));
    }
    if crate::sys::has("firewall-cmd") {
        return Some(read("systemctl", &["is-active", "firewalld"]).as_deref() == Some("active"));
    }
    None
}

/// Time set from the internet: `None` when timedatectl cannot tell.
pub fn ntp() -> Option<bool> {
    read("timedatectl", &["show", "-p", "NTP", "--value"]).map(|v| v == "yes")
}

pub fn timezone() -> String {
    read("timedatectl", &["show", "-p", "Timezone", "--value"])
        .filter(|z| !z.is_empty())
        .or_else(|| std::fs::read_link("/etc/localtime").ok().and_then(|p| p.to_string_lossy().split("zoneinfo/").nth(1).map(str::to_string)))
        .unwrap_or_else(|| "UTC".into())
}

pub fn timezones() -> Vec<String> {
    read("timedatectl", &["list-timezones"]).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default()
}

/// The system language, e.g. "fr_FR.UTF-8".
pub fn locale() -> String {
    read("localectl", &["status"])
        .and_then(|s| s.lines().find_map(|l| l.trim().strip_prefix("System Locale: LANG=").map(str::to_string)))
        .or_else(|| std::env::var("LANG").ok())
        .unwrap_or_else(|| "C.UTF-8".into())
}

/// UTF-8 languages the system can use (installed ones, or the ones listed in
/// /etc/locale.gen that advina-admin can generate).
pub fn locales() -> Vec<String> {
    let mut v: Vec<String> = read("localectl", &["list-locales"]).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default();
    if let Ok(gen) = std::fs::read_to_string("/etc/locale.gen") {
        v.extend(gen.lines().filter_map(|l| l.trim_start_matches('#').split_whitespace().next()).filter(|l| l.contains('_')).map(str::to_string));
    }
    let mut v: Vec<String> = v.into_iter().filter(|l| l.to_lowercase().replace('-', "").ends_with(".utf8")).collect();
    v.sort();
    v.dedup();
    v
}

/// People who can log in: (login, full name), from passwd lines.
pub fn parse_users(passwd: &str) -> Vec<(String, String)> {
    passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            if f.len() < 7 {
                return None;
            }
            let uid: u32 = f[2].parse().ok()?;
            let shell = f[6];
            if !(1000..60000).contains(&uid) || shell.ends_with("nologin") || shell.ends_with("false") {
                return None;
            }
            let full = f[4].split(',').next().unwrap_or("").to_string();
            Some((f[0].to_string(), full))
        })
        .collect()
}

pub fn users() -> Vec<(String, String)> {
    parse_users(&read("getent", &["passwd"]).or_else(|| std::fs::read_to_string("/etc/passwd").ok()).unwrap_or_default())
}

/// A login name advina-admin accepts.
pub fn valid_login(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit() || c == '-')
}

/// Mute the microphones and stop Flatpak apps from using the camera, or let
/// them ask again. Runs in the background.
pub fn set_camera_mic(on: bool) {
    let script = if on {
        "wpctl set-mute @DEFAULT_AUDIO_SOURCE@ 0; command -v flatpak >/dev/null && flatpak permission-remove devices camera"
    } else {
        "wpctl set-mute @DEFAULT_AUDIO_SOURCE@ 1; command -v flatpak >/dev/null && for a in $(flatpak list --app --columns=application); do flatpak permission-set devices camera \"$a\" no; done"
    };
    crate::sys::spawn("sh", &["-c", script]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greetd_autologin_is_read() {
        let conf = "[terminal]\nvt = 1\n\n[default_session]\ncommand = \"x\"\nuser = \"greeter\"\n\n[initial_session]\ncommand = \"advina-session\"\nuser = \"ana\"\n";
        assert_eq!(greetd_autologin(conf), Some("ana".into()));
        assert_eq!(greetd_autologin("[default_session]\nuser = \"greeter\"\n"), None);
    }

    #[test]
    fn only_people_are_users() {
        let p = "root:x:0:0:root:/root:/bin/bash\nana:x:1000:1000:Ana Lopez,,,:/home/ana:/bin/bash\nnobody:x:65534:65534::/:/usr/sbin/nologin\nsvc:x:1001:1001::/:/bin/false\n";
        assert_eq!(parse_users(p), vec![("ana".to_string(), "Ana Lopez".to_string())]);
    }

    #[test]
    fn login_names() {
        assert!(valid_login("ana"));
        assert!(valid_login("ana_b-2"));
        assert!(!valid_login("Ana"));
        assert!(!valid_login("2ana"));
        assert!(!valid_login("a b"));
        assert!(!valid_login(""));
    }
}
