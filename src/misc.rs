//! What Settings > Misc changes outside advina's own config: apps started
//! with the session (XDG autostart), the default app for each kind of file
//! (mimeapps.list), the terminal list, and the icon and pointer themes
//! handed to GTK and Qt apps.

use crate::apps::App;
use std::path::{Path, PathBuf};

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"))
}

// ---------------------------------------------------------------- autostart

/// One app that starts with the session.
#[derive(Debug, Clone, PartialEq)]
pub struct Startup {
    /// The file name, e.g. `org.kde.kdeconnect.daemon.desktop`.
    pub file: String,
    pub name: String,
    pub exec: String,
    pub enabled: bool,
    /// Only in ~/.config/autostart (taking it out deletes the file); the
    /// system's own can only be turned off.
    pub user_only: bool,
}

fn user_autostart() -> PathBuf {
    config_home().join("autostart")
}

fn system_autostart() -> Vec<PathBuf> {
    let dirs = std::env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".into());
    dirs.split(':').filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("autostart")).collect()
}

/// Reads an autostart file. None when it is not meant for advina.
fn parse_startup(text: &str) -> Option<(String, String, bool, Option<String>)> {
    let mut in_entry = false;
    let (mut name, mut exec, mut enabled, mut try_exec) = (None, None, true, None);
    let mut for_us = true;
    let ours = |list: &str| list.split(';').any(|d| d.trim().eq_ignore_ascii_case("advina"));
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        let Some((k, v)) = line.split_once('=').filter(|_| in_entry) else { continue };
        let v = v.trim();
        match k.trim() {
            "Name" => name = Some(v.to_string()),
            "Exec" => exec = Some(crate::apps::clean_exec(v)),
            "TryExec" => try_exec = Some(v.to_string()),
            "Hidden" if v == "true" => enabled = false,
            "X-GNOME-Autostart-enabled" if v == "false" => enabled = false,
            "OnlyShowIn" => for_us &= ours(v),
            "NotShowIn" => for_us &= !ours(v),
            "Type" if v != "Application" => for_us = false,
            _ => {}
        }
    }
    let exec = exec?;
    for_us.then(|| (name.unwrap_or_else(|| exec.clone()), exec, enabled, try_exec))
}

fn on_path(cmd: &str) -> bool {
    if cmd.contains('/') {
        return Path::new(cmd).exists();
    }
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file()))
}

/// Every app set to start with advina, the user's files first in place of
/// the system's of the same name.
pub fn startup_apps() -> Vec<Startup> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut dirs = vec![(user_autostart(), true)];
    dirs.extend(system_autostart().into_iter().map(|d| (d, false)));
    let system_has = |file: &str| system_autostart().iter().any(|d| d.join(file).exists());
    for (dir, user) in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "desktop")).collect();
        files.sort();
        for path in files {
            let file = path.file_name().unwrap_or_default().to_string_lossy().to_string();
            if !seen.insert(file.clone()) {
                continue;
            }
            let Some((name, exec, enabled, try_exec)) = std::fs::read_to_string(&path).ok().and_then(|t| parse_startup(&t)) else { continue };
            if try_exec.is_some_and(|t| !on_path(&t)) {
                continue;
            }
            out.push(Startup { user_only: user && !system_has(&file), file, name, exec, enabled });
        }
    }
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

/// Starts them (once, when the session begins).
pub fn run_startup_apps() {
    for app in startup_apps().into_iter().filter(|a| a.enabled) {
        crate::sys::spawn_shell(&app.exec);
    }
}

/// Where the .desktop file of an installed app is.
fn desktop_file(id: &str) -> Option<PathBuf> {
    crate::apps::data_dirs().into_iter().map(|d| d.join("applications").join(format!("{id}.desktop"))).find(|p| p.is_file())
}

/// Starts `app` with the session from now on.
pub fn add_startup(app: &App) -> std::io::Result<()> {
    let src = desktop_file(&app.id).ok_or_else(|| std::io::Error::other("no .desktop file"))?;
    let dir = user_autostart();
    std::fs::create_dir_all(&dir)?;
    let text = std::fs::read_to_string(src)?;
    std::fs::write(dir.join(format!("{}.desktop", app.id)), set_hidden(&text, false))
}

/// The text of an autostart file with `Hidden=` (and GNOME's own switch)
/// saying whether it starts.
fn set_hidden(text: &str, hidden: bool) -> String {
    let mut out = String::new();
    let mut in_entry = false;
    let mut written = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_entry && !written {
                out.push_str(&format!("Hidden={hidden}\n"));
                written = true;
            }
            in_entry = t == "[Desktop Entry]";
        } else if in_entry && (t.starts_with("Hidden=") || t.starts_with("X-GNOME-Autostart-enabled=")) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if in_entry && !written {
        out.push_str(&format!("Hidden={hidden}\n"));
    }
    out
}

/// Turns a startup app on or off (a system one gets a copy of its own in
/// ~/.config/autostart that says so).
pub fn set_startup_enabled(file: &str, on: bool) -> std::io::Result<()> {
    let user = user_autostart().join(file);
    let src = if user.exists() { user.clone() } else { system_autostart().into_iter().map(|d| d.join(file)).find(|p| p.exists()).ok_or_else(|| std::io::Error::other("not found"))? };
    let text = std::fs::read_to_string(src)?;
    std::fs::create_dir_all(user_autostart())?;
    std::fs::write(user, set_hidden(&text, !on))
}

/// Takes out an app the user added.
pub fn remove_startup(file: &str) -> std::io::Result<()> {
    std::fs::remove_file(user_autostart().join(file))
}

// ---------------------------------------------------------------- default apps

/// The kinds of file Settings offers a default app for: a label and the
/// MIME types it sets (the first one decides which apps are offered).
pub const KINDS: [(&str, &[&str]); 8] = [
    ("Web browser", &["x-scheme-handler/http", "x-scheme-handler/https", "text/html"]),
    ("Mail", &["x-scheme-handler/mailto"]),
    ("Files", &["inode/directory"]),
    ("Text", &["text/plain"]),
    ("Images", &["image/png", "image/jpeg", "image/gif", "image/webp"]),
    ("Music", &["audio/mpeg", "audio/flac", "audio/ogg", "audio/x-wav"]),
    ("Video", &["video/mp4", "video/x-matroska", "video/webm"]),
    ("PDF", &["application/pdf"]),
];

fn mimeapps() -> PathBuf {
    config_home().join("mimeapps.list")
}

/// The app ids (without `.desktop`) that open kind `k`.
pub fn candidates(apps: &[App], k: usize) -> Vec<&App> {
    let mimes = KINDS[k].1;
    apps.iter().filter(|a| a.mime.iter().any(|m| mimes.contains(&m.as_str()))).collect()
}

/// The default app id for each kind, from the user's mimeapps.list or else
/// what xdg-mime says.
pub fn defaults() -> Vec<Option<String>> {
    let text = std::fs::read_to_string(mimeapps()).unwrap_or_default();
    KINDS
        .iter()
        .map(|(_, mimes)| {
            ini_default(&text, mimes[0]).or_else(|| {
                let out = std::process::Command::new("xdg-mime").args(["query", "default", mimes[0]]).output().ok()?;
                let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
                (!id.is_empty()).then_some(id)
            })
        })
        .map(|id| id.map(|i| i.trim_end_matches(".desktop").to_string()))
        .collect()
}

/// `[Default Applications]` entry for `mime` (its first app).
fn ini_default(text: &str, mime: &str) -> Option<String> {
    let mut in_group = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_group = t == "[Default Applications]";
        } else if in_group {
            if let Some((k, v)) = t.split_once('=') {
                if k.trim() == mime {
                    return v.split(';').map(str::trim).find(|x| !x.is_empty()).map(String::from);
                }
            }
        }
    }
    None
}

/// mimeapps.list's text with `id` as the default for every MIME type of kind
/// `mimes`; the rest of the file is kept.
fn ini_set_default(text: &str, mimes: &[&str], id: &str) -> String {
    let entry = |m: &str| format!("{m}={id}.desktop;\n");
    let mut out = String::new();
    let mut in_group = false;
    let mut found = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_group {
                mimes.iter().for_each(|m| out.push_str(&entry(m)));
            }
            in_group = t == "[Default Applications]";
            found |= in_group;
        } else if in_group && t.split_once('=').is_some_and(|(k, _)| mimes.contains(&k.trim())) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if in_group {
        mimes.iter().for_each(|m| out.push_str(&entry(m)));
    }
    if !found {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str("[Default Applications]\n");
        mimes.iter().for_each(|m| out.push_str(&entry(m)));
    }
    out
}

/// Makes `id` the app that opens kind `k`.
pub fn set_default(k: usize, id: &str) -> std::io::Result<()> {
    let path = mimeapps();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, ini_set_default(&text, KINDS[k].1, id))
}

// ---------------------------------------------------------------- terminal

/// Terminals found on this computer, as the command that opens one (advina's
/// own always first, as "").
pub fn terminals() -> Vec<String> {
    let known = ["foot", "kitty", "alacritty", "wezterm", "ghostty", "konsole", "gnome-terminal", "ptyxis", "kgx", "xfce4-terminal", "tilix", "xterm"];
    let mut v = vec![String::new()];
    v.extend(known.iter().filter(|t| on_path(t)).map(|t| t.to_string()));
    v
}

// ---------------------------------------------------------------- look

/// Hands the icon and pointer themes to GTK and Qt apps (GTK settings
/// files, GNOME's settings, Qt through the GTK ones). Apps pick them up the
/// next time they start; the pointer in advina itself at the next login.
pub fn apply_look(icon_theme: &str, cursor_theme: &str, cursor_size: u32) {
    for gtk in ["gtk-3.0", "gtk-4.0"] {
        let path = config_home().join(gtk).join("settings.ini");
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut text = ini_set(&text, "Settings", "gtk-icon-theme-name", icon_theme);
        if !cursor_theme.is_empty() {
            text = ini_set(&text, "Settings", "gtk-cursor-theme-name", cursor_theme);
        }
        text = ini_set(&text, "Settings", "gtk-cursor-theme-size", &cursor_size.to_string());
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, text);
    }
    let gs = |key: &str, val: &str| {
        let _ = std::process::Command::new("gsettings")
            .args(["set", "org.gnome.desktop.interface", key, val])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    };
    gs("icon-theme", icon_theme);
    if !cursor_theme.is_empty() {
        gs("cursor-theme", cursor_theme);
    }
    gs("cursor-size", &cursor_size.to_string());
}

/// Sets `key=value` in `[group]` of an ini text, adding either if missing.
fn ini_set(text: &str, group: &str, key: &str, value: &str) -> String {
    let header = format!("[{group}]");
    let mut out = String::new();
    let (mut in_group, mut found_group, mut done) = (false, false, false);
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_group && !done {
                out.push_str(&format!("{key}={value}\n"));
                done = true;
            }
            in_group = t == header;
            found_group |= in_group;
        } else if in_group && t.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            if !done {
                out.push_str(&format!("{key}={value}\n"));
                done = true;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !done {
        if !found_group {
            out.push_str(&format!("{header}\n"));
        }
        out.push_str(&format!("{key}={value}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_files_for_other_desktops_are_left_out() {
        assert!(parse_startup("[Desktop Entry]\nName=KDE thing\nExec=kthing\nOnlyShowIn=KDE;\n").is_none());
        assert!(parse_startup("[Desktop Entry]\nName=Not here\nExec=x\nNotShowIn=advina;GNOME;\n").is_none());
        let (name, exec, on, _) = parse_startup("[Desktop Entry]\nName=Discord\nExec=discord %U\nHidden=true\n").unwrap();
        assert_eq!((name.as_str(), exec.as_str(), on), ("Discord", "discord", false));
        assert!(parse_startup("[Desktop Entry]\nName=Ours\nExec=y\nOnlyShowIn=GNOME;advina;\n").unwrap().2);
    }

    #[test]
    fn hidden_is_written_once_in_the_entry() {
        let t = "[Desktop Entry]\nName=A\nExec=a\nX-GNOME-Autostart-enabled=false\n[Desktop Action new]\nName=New\n";
        let off = set_hidden(t, true);
        assert_eq!(off, "[Desktop Entry]\nName=A\nExec=a\nHidden=true\n[Desktop Action new]\nName=New\n");
        assert_eq!(set_hidden(&off, false).matches("Hidden=").count(), 1);
        assert!(set_hidden(&off, false).contains("Hidden=false"));
    }

    #[test]
    fn default_apps_are_set_and_read() {
        let t = "[Added Associations]\ntext/plain=gedit.desktop;\n\n[Default Applications]\ntext/html=old.desktop;\nimage/png=eog.desktop;\n";
        let n = ini_set_default(t, KINDS[0].1, "firefox");
        assert_eq!(ini_default(&n, "x-scheme-handler/http").as_deref(), Some("firefox.desktop"));
        assert_eq!(ini_default(&n, "text/html").as_deref(), Some("firefox.desktop"));
        assert_eq!(ini_default(&n, "image/png").as_deref(), Some("eog.desktop"));
        assert!(n.contains("[Added Associations]\ntext/plain=gedit.desktop;"));
        assert_eq!(n.matches("text/html=").count(), 1);
        let fresh = ini_set_default("", KINDS[3].1, "kate");
        assert_eq!(fresh, "[Default Applications]\ntext/plain=kate.desktop;\n");
    }

    #[test]
    fn ini_keys_are_replaced_or_added() {
        let t = "[Settings]\ngtk-theme-name=Adwaita\ngtk-icon-theme-name=Old\n";
        let n = ini_set(t, "Settings", "gtk-icon-theme-name", "Mignon-pastel");
        assert_eq!(n, "[Settings]\ngtk-theme-name=Adwaita\ngtk-icon-theme-name=Mignon-pastel\n");
        let n = ini_set(&n, "Settings", "gtk-cursor-theme-size", "32");
        assert!(n.ends_with("gtk-cursor-theme-size=32\n"));
        assert_eq!(ini_set("", "Settings", "a", "b"), "[Settings]\na=b\n");
    }
}
