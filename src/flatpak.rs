//! Talking to Flatpak for the Store: search Flathub, list what is installed
//! and what can be updated, install, remove, update. Everything goes through
//! the `flatpak` command, installing for the current user so no password is
//! needed.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const FLATHUB_URL: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub version: String,
    /// "user" or "system" for installed apps, empty otherwise.
    pub installation: String,
}

pub fn available() -> bool {
    Command::new("flatpak").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
}

fn run(args: &[&str]) -> Result<String, String> {
    let out = Command::new("flatpak").args(args).stdin(Stdio::null()).output().map_err(|e| format!("flatpak: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { "flatpak failed".into() } else { last_line(&err) })
    }
}

fn last_line(s: &str) -> String {
    s.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or(s).trim().trim_start_matches("error: ").to_string()
}

/// Plugins, extensions, locales and debug data are not apps people look for.
fn is_app(id: &str) -> bool {
    !(id.contains(".Plugin.") || id.contains(".Extension.") || id.ends_with(".Locale") || id.ends_with(".Debug") || id.ends_with(".Sources"))
}

/// Tab-separated rows: name, description, id, version, then anything.
pub fn parse_rows(out: &str) -> Vec<App> {
    let mut apps: Vec<App> = Vec::new();
    for line in out.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 3 {
            continue;
        }
        let id = cols[2].trim();
        if id.is_empty() || !is_app(id) || apps.iter().any(|a| a.id == id) {
            continue;
        }
        apps.push(App {
            id: id.into(),
            name: cols[0].trim().into(),
            summary: cols[1].trim().into(),
            version: cols.get(3).map(|v| v.trim().to_string()).unwrap_or_default(),
            installation: cols.get(4).map(|v| v.trim().to_string()).unwrap_or_default(),
        });
    }
    apps
}

/// Flathub for this user: apps are installed with --user, and a Flathub
/// the system has (CachyOS, Fedora…) is not one the user can install from
/// that way ("No remote refs found for 'flathub'").
pub fn has_flathub() -> bool {
    run(&["remotes", "--user", "--columns=name"]).map(|o| o.lines().any(|l| l.trim() == "flathub")).unwrap_or(false)
}

/// Add Flathub for this user, and fetch its catalogue (names, icons).
pub fn add_flathub() -> Result<(), String> {
    run(&["remote-add", "--user", "--if-not-exists", "flathub", FLATHUB_URL])?;
    run(&["update", "--appstream", "--user", "flathub"]).map(|_| ())
}

pub fn search(query: &str) -> Result<Vec<App>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let out = run(&["search", "--columns=name,description,application,version", q])?;
    if out.trim() == "No matches found" {
        return Ok(Vec::new());
    }
    Ok(parse_rows(&out))
}

pub fn installed() -> Vec<App> {
    run(&["list", "--app", "--columns=name,description,application,version,installation"]).map(|o| parse_rows(&o)).unwrap_or_default()
}

/// Apps with a newer version on Flathub.
pub fn updates() -> Vec<App> {
    run(&["remote-ls", "--updates", "--app", "--columns=name,description,application,version"]).map(|o| parse_rows(&o)).unwrap_or_default()
}

pub fn launch(id: &str) {
    let _ = Command::new("flatpak").args(["run", id]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

/// What a running install, removal or update is doing.
#[derive(Debug, Clone)]
pub enum Step {
    /// What flatpak is fetching or setting up right now ("GNOME Platform").
    Doing(String),
    Done(Result<(), String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Install,
    Remove,
    UpdateAll,
}

/// The flatpak command for a job.
pub fn job_args(job: Job, app: &App) -> Vec<String> {
    let mut a: Vec<String> = match job {
        Job::Install => vec!["install".into(), "--user".into(), "flathub".into(), app.id.clone()],
        Job::Remove => {
            let mut v = vec!["uninstall".into()];
            if app.installation != "system" {
                v.push("--user".into());
            }
            v.push(app.id.clone());
            v
        }
        Job::UpdateAll => vec!["update".into()],
    };
    a.extend(["-y".into(), "--noninteractive".into()]);
    a
}

/// "Installing runtime/org.gnome.Platform/x86_64/51" -> "Installing org.gnome.Platform"
pub fn step_label(line: &str) -> Option<String> {
    let line = line.trim();
    let (verb, rest) = line.split_once(' ')?;
    if !matches!(verb, "Installing" | "Updating" | "Uninstalling") {
        return None;
    }
    let name = rest.split('/').nth(1).unwrap_or(rest).trim_end_matches('…').trim();
    Some(format!("{verb} {name}"))
}

/// Run a job, sending what it is doing as it goes; the last step is Done.
pub fn start(job: Job, app: App, tx: iced::futures::channel::mpsc::UnboundedSender<Step>) {
    std::thread::spawn(move || {
        let args = job_args(job, &app);
        let child = Command::new("flatpak").args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.unbounded_send(Step::Done(Err(format!("flatpak: {e}"))));
                return;
            }
        };
        let mut err = String::new();
        // Errors are read on the side so neither pipe can fill up and block flatpak.
        let stderr = child.stderr.take().map(|mut stderr| {
            std::thread::spawn(move || {
                let mut s = String::new();
                let _ = stderr.read_to_string(&mut s);
                s
            })
        });
        // Read stdout in pieces: flatpak rewrites lines with \r.
        if let Some(mut out) = child.stdout.take() {
            let mut buf = [0u8; 4096];
            let mut pending = String::new();
            while let Ok(n) = out.read(&mut buf) {
                if n == 0 {
                    break;
                }
                pending.push_str(&String::from_utf8_lossy(&buf[..n]));
                while let Some(i) = pending.find(['\n', '\r']) {
                    let line: String = pending.drain(..=i).collect();
                    if let Some(label) = step_label(&line) {
                        let _ = tx.unbounded_send(Step::Doing(label));
                    } else if line.contains("error") {
                        err = last_line(&line);
                    }
                }
            }
        }
        let ok = child.wait().map(|s| s.success()).unwrap_or(false);
        if let Some(msg) = stderr.and_then(|h| h.join().ok()).filter(|s| !s.trim().is_empty()) {
            if err.is_empty() {
                err = last_line(&msg);
            }
        }
        let result = if ok { Ok(()) } else { Err(if err.is_empty() { "Flatpak could not finish. Check your connection and try again.".into() } else { err }) };
        let _ = tx.unbounded_send(Step::Done(result));
    });
}

/// The app's icon: from the installed app, else from Flathub's catalogue.
pub fn icon_path(id: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let roots = [home.join(".local/share/flatpak"), PathBuf::from("/var/lib/flatpak")];
    for root in &roots {
        for size in ["128x128", "256x256", "64x64"] {
            let p = root.join(format!("exports/share/icons/hicolor/{size}/apps/{id}.png"));
            if p.exists() {
                return Some(p);
            }
        }
        let p = root.join(format!("exports/share/icons/hicolor/scalable/apps/{id}.svg"));
        if p.exists() {
            return Some(p);
        }
        let Ok(arches) = std::fs::read_dir(root.join("appstream/flathub")) else { continue };
        for arch in arches.flatten() {
            for size in ["128x128", "64x64"] {
                let p = arch.path().join(format!("active/icons/{size}/{id}.png"));
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_skip_plugins_and_duplicates() {
        let out = "Pause Click plugin for VLC\tVLC plugin\torg.videolan.VLC.Plugin.pause_click\t2.2.0\tflathub\n\
                   VLC\tVLC media player\torg.videolan.VLC\t3.0.24\tflathub\n\
                   VLC\tVLC media player\torg.videolan.VLC\t3.0.24\tflathub\n";
        let apps = parse_rows(out);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].id, "org.videolan.VLC");
        assert_eq!(apps[0].version, "3.0.24");
    }

    #[test]
    fn installed_rows_keep_installation() {
        let apps = parse_rows("Calculator\tArithmetic\torg.gnome.Calculator\t51.1\tuser\n");
        assert_eq!(apps[0].installation, "user");
        assert_eq!(job_args(Job::Remove, &apps[0]), ["uninstall", "--user", "org.gnome.Calculator", "-y", "--noninteractive"]);
    }

    #[test]
    fn step_labels() {
        assert_eq!(step_label("Installing runtime/org.gnome.Platform/x86_64/51\n").as_deref(), Some("Installing org.gnome.Platform"));
        assert_eq!(step_label("Updating app/org.videolan.VLC/x86_64/stable").as_deref(), Some("Updating org.videolan.VLC"));
        assert_eq!(step_label("Looking for matches…"), None);
    }
}
