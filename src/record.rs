//! Screen recording (`advina record`, Alt+Super+C): the first press starts
//! recording the screen with the computer's sound into Videos/Screen
//! recordings, the next one stops and saves it. wf-recorder does the work;
//! the bar shows a red dot while it runs.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

fn run_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

fn pid_file() -> PathBuf {
    run_dir().join("advina-record.pid")
}

/// The file being written now (next to the pid).
fn path_file() -> PathBuf {
    run_dir().join("advina-record.path")
}

/// The running recorder's process id, if one is running.
fn running() -> Option<u32> {
    let pid: u32 = std::fs::read_to_string(pid_file()).ok()?.trim().parse().ok()?;
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    (comm.trim() == "wf-recorder").then_some(pid)
}

/// Since when the screen is being recorded (for the bar's timer).
pub fn recording_since() -> Option<SystemTime> {
    let meta = std::fs::metadata(pid_file()).ok()?;
    running()?;
    meta.modified().ok()
}

/// "1:05", "12:40", "1:02:03".
pub fn elapsed_label(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Where a recording started now goes.
pub fn new_path(videos: &std::path::Path, now: chrono::DateTime<chrono::Local>) -> PathBuf {
    videos.join("Screen recordings").join(format!("Recording {}.mp4", now.format("%Y-%m-%d %H-%M-%S")))
}

fn notify(title: &str, body: &str) {
    let _ = std::process::Command::new("notify-send")
        .args(["-a", "Screen recorder", "-i", "media-record", title, body])
        .stdin(std::process::Stdio::null())
        .spawn()
        .map(|mut c| std::thread::spawn(move || c.wait()));
}

/// What the computer plays (the default output's monitor), for the sound.
fn sound_source() -> Option<String> {
    let out = std::process::Command::new("pactl").arg("get-default-sink").output().ok()?;
    let sink = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !sink.is_empty()).then(|| format!("{sink}.monitor"))
}

/// Which screen: the main one when there are several (wf-recorder would
/// otherwise ask on a terminal nobody sees).
fn screen() -> Option<String> {
    let outs: Vec<_> = crate::displays::outputs().into_iter().filter(|o| o.enabled).collect();
    if outs.len() < 2 {
        return None;
    }
    outs.iter().find(|o| o.primary).or(outs.first()).map(|o| o.name.clone())
}

fn stop(pid: u32) {
    unsafe {
        libc::kill(pid as i32, libc::SIGINT);
    }
    // wf-recorder finishes writing the file, then quits.
    for _ in 0..100 {
        if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let path = std::fs::read_to_string(path_file()).unwrap_or_default();
    let _ = std::fs::remove_file(pid_file());
    let _ = std::fs::remove_file(path_file());
    let home = crate::files::home();
    let shown = path.strip_prefix(&*home.to_string_lossy()).map(|r| format!("~{r}")).unwrap_or(path.clone());
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 0) {
        notify("Screen recording saved", &shown);
    } else {
        notify("Screen recording failed", "Nothing was recorded. Run advina-report for details.");
    }
}

fn start() {
    let videos = crate::files::places().into_iter().find(|(n, _)| *n == "Videos").map(|(_, p)| p).unwrap_or_else(|| crate::files::home().join("Videos"));
    let path = new_path(&videos, chrono::Local::now());
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut cmd = std::process::Command::new("wf-recorder");
    cmd.arg("-f").arg(&path);
    // H.264 in yuv420p plays everywhere (Discord, browsers, phones).
    cmd.args(["-c", "libx264", "-p", "preset=veryfast", "-p", "crf=23", "-x", "yuv420p"]);
    if let Some(src) = sound_source() {
        cmd.arg(format!("--audio={src}"));
    }
    if let Some(o) = screen() {
        cmd.args(["-o", &o]);
    }
    let log = std::fs::File::create(run_dir().join("advina-record.log")).ok();
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
    match log {
        Some(f) => cmd.stderr(f),
        None => cmd.stderr(std::process::Stdio::null()),
    };
    match cmd.spawn() {
        Ok(child) => {
            let _ = std::fs::write(path_file(), path.to_string_lossy().as_bytes());
            let _ = std::fs::write(pid_file(), child.id().to_string());
            notify("Recording the screen", "Press Alt+Super+C again, or the red dot in the bar, to stop.");
            // Wait here so it is not left a zombie when it ends by itself.
            let mut child = child;
            let status = child.wait();
            // Ended without being stopped (an error, or the session closed).
            if pid_file().exists() && running().is_none() {
                let _ = std::fs::remove_file(pid_file());
                if !status.is_ok_and(|s| s.success()) {
                    notify("Screen recording stopped", "The recorder stopped by itself; see $XDG_RUNTIME_DIR/advina-record.log.");
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            notify("Screen recorder missing", "Install wf-recorder, or run advina-update.");
        }
        Err(e) => notify("Could not record the screen", &e.to_string()),
    }
}

/// Start, or stop and save.
pub fn toggle() {
    match running() {
        Some(pid) => stop(pid),
        None => start(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_names() {
        assert_eq!(elapsed_label(5), "0:05");
        assert_eq!(elapsed_label(65), "1:05");
        assert_eq!(elapsed_label(3723), "1:02:03");
        let t = chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 12, 19, 15, 4, 9).unwrap();
        assert_eq!(new_path(std::path::Path::new("/v"), t), PathBuf::from("/v/Screen recordings/Recording 2026-12-19 15-04-09.mp4"));
    }
}
