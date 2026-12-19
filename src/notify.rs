//! Desktop notifications: the `org.freedesktop.Notifications` D-Bus service
//! (what `notify-send`, browsers and chat apps talk to) and the list of past
//! notifications kept in `~/.cache/advina/notifications.json`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedValue;

pub const PATH: &str = "/org/freedesktop/Notifications";
pub const IFACE: &str = "org.freedesktop.Notifications";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: u32,
    pub app: String,
    /// Icon name, file path, or empty.
    pub icon: String,
    /// The sending app's .desktop name, if it said.
    #[serde(default)]
    pub desktop_entry: String,
    pub summary: String,
    pub body: String,
    /// (key, label); "default" is the action of clicking the notification.
    pub actions: Vec<(String, String)>,
    /// 0 low, 1 normal, 2 critical.
    pub urgency: u8,
    /// Milliseconds; -1 the server decides, 0 never expires.
    pub timeout: i32,
    /// Unix time in seconds.
    pub time: i64,
}

impl Note {
    /// How long the popup stays, `None` for until closed.
    pub fn lifetime_ms(&self) -> Option<u64> {
        if self.urgency >= 2 {
            return None;
        }
        match self.timeout {
            0 => None,
            t if t < 0 => Some(if self.actions.iter().any(|(k, _)| k != "default") { 10_000 } else { 6_000 }),
            t => Some(t as u64),
        }
    }

    pub fn has_default(&self) -> bool {
        self.actions.iter().any(|(k, _)| k == "default")
    }

    /// Buttons to show (the default action is the click on the card).
    pub fn buttons(&self) -> Vec<(String, String)> {
        self.actions.iter().filter(|(k, _)| k != "default").cloned().collect()
    }
}

/// What the service hears, for the popups to show.
#[derive(Debug, Clone)]
pub enum Event {
    Notify(Note),
    Close(u32),
}

/// ["key1", "Label 1", "key2", "Label 2"] → pairs.
pub fn pair_actions(flat: &[String]) -> Vec<(String, String)> {
    flat.chunks(2)
        .filter(|c| c.len() == 2)
        .map(|c| (c[0].clone(), if c[1].is_empty() { c[0].clone() } else { c[1].clone() }))
        .collect()
}

/// Bodies may hold a little markup (<b>, <i>, <a href>, &amp;…): keep the text.
pub fn strip_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&").trim().to_string()
}

struct Server {
    tx: iced::futures::channel::mpsc::UnboundedSender<Event>,
    next: Arc<AtomicU32>,
}

fn hint_string(hints: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    hints.get(key).and_then(|v| String::try_from(v.try_clone().ok()?).ok())
}

fn hint_u8(hints: &HashMap<String, OwnedValue>, key: &str) -> Option<u8> {
    let v = hints.get(key)?.try_clone().ok()?;
    u8::try_from(v.try_clone().ok()?).ok().or_else(|| u32::try_from(v).ok().map(|n| n.min(2) as u8))
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id > 0 { replaces_id } else { self.next.fetch_add(1, Ordering::Relaxed) };
        let icon = if !app_icon.is_empty() {
            app_icon
        } else {
            hint_string(&hints, "image-path").or_else(|| hint_string(&hints, "image_path")).unwrap_or_default()
        };
        let note = Note {
            id,
            app: app_name,
            icon,
            desktop_entry: hint_string(&hints, "desktop-entry").unwrap_or_default(),
            summary: strip_markup(&summary),
            body: strip_markup(&body),
            actions: pair_actions(&actions),
            urgency: hint_u8(&hints, "urgency").unwrap_or(1),
            timeout: expire_timeout,
            time: chrono::Local::now().timestamp(),
        };
        let _ = self.tx.unbounded_send(Event::Notify(note));
        id
    }

    async fn close_notification(&self, id: u32) {
        let _ = self.tx.unbounded_send(Event::Close(id));
    }

    async fn get_capabilities(&self) -> Vec<String> {
        ["actions", "body", "body-markup", "icon-static", "persistence"].iter().map(|s| s.to_string()).collect()
    }

    async fn get_server_information(&self) -> (String, String, String, String) {
        ("advina".into(), "advina".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }

    #[zbus(signal)]
    async fn notification_closed(emitter: &SignalEmitter<'_>, id: u32, reason: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(emitter: &SignalEmitter<'_>, id: u32, action_key: String) -> zbus::Result<()>;
}

/// Take the notifications name on the session bus.
pub async fn serve(tx: iced::futures::channel::mpsc::UnboundedSender<Event>) -> zbus::Result<zbus::Connection> {
    // Ids continue after the ones in the list, so "replaces" never mixes them up.
    let first = history().iter().map(|n| n.id).max().unwrap_or(0) + 1;
    let server = Server { tx, next: Arc::new(AtomicU32::new(first)) };
    zbus::connection::Builder::session()?
        .name(IFACE)?
        .serve_at(PATH, server)?
        .build()
        .await
}

/// Why a notification went away (spec values).
#[derive(Debug, Clone, Copy)]
pub enum Reason {
    Expired = 1,
    Dismissed = 2,
    Closed = 3,
}

pub async fn emit_closed(conn: zbus::Connection, id: u32, reason: Reason) {
    let _ = conn.emit_signal(None::<&str>, PATH, IFACE, "NotificationClosed", &(id, reason as u32)).await;
}

pub async fn emit_action(conn: zbus::Connection, id: u32, key: String) {
    let _ = conn.emit_signal(None::<&str>, PATH, IFACE, "ActionInvoked", &(id, key)).await;
}

// ---------- the list of past notifications

fn history_path() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("advina/notifications.json")
}

pub const HISTORY_MAX: usize = 50;

/// Newest first.
pub fn history() -> Vec<Note> {
    std::fs::read_to_string(history_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save(list: &[Note]) {
    let path = history_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(s) = serde_json::to_string(list) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

/// Add (or replace, same id) a notification at the top of the list.
pub fn remember(note: &Note) {
    let mut list = history();
    insert(&mut list, note.clone());
    save(&list);
}

pub fn insert(list: &mut Vec<Note>, note: Note) {
    list.retain(|n| n.id != note.id);
    list.insert(0, note);
    list.truncate(HISTORY_MAX);
}

pub fn forget(id: u32) {
    let mut list = history();
    list.retain(|n| n.id != id);
    save(&list);
}

pub fn clear_history() {
    save(&[]);
}

/// "now", "5 min", "14:03", "Mon 14:03".
pub fn when(time: i64, now: i64, clock_24h: bool) -> String {
    use chrono::{Local, TimeZone};
    let ago = now - time;
    if ago < 60 {
        return "now".into();
    }
    if ago < 3600 {
        return format!("{} min", ago / 60);
    }
    let Some(t) = Local.timestamp_opt(time, 0).single() else { return String::new() };
    let fmt = if clock_24h { "%H:%M" } else { "%-I:%M %p" };
    if ago < 20 * 3600 {
        t.format(fmt).to_string()
    } else {
        t.format(&format!("%a {fmt}")).to_string()
    }
}

// ---------- icons

fn data_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(h) = std::env::var_os("XDG_DATA_HOME") {
        v.push(PathBuf::from(h));
    } else if let Some(h) = &home {
        v.push(h.join(".local/share"));
    }
    if let Some(h) = &home {
        v.push(h.join(".local/share/flatpak/exports/share"));
    }
    let sys = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    v.extend(sys.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    for extra in ["/var/lib/flatpak/exports/share", "/usr/share"] {
        let p = PathBuf::from(extra);
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

/// A picture file for an icon name (or path, or file:// URI).
pub fn icon_file(name: &str) -> Option<PathBuf> {
    let name = name.strip_prefix("file://").unwrap_or(name);
    if name.is_empty() {
        return None;
    }
    let p = std::path::Path::new(name);
    if p.is_absolute() {
        return p.exists().then(|| p.to_path_buf());
    }
    let sizes = ["scalable", "256x256", "128x128", "96x96", "64x64", "48x48", "512x512", "32x32"];
    for dir in data_dirs() {
        for theme in ["hicolor", "Adwaita", "breeze", "Papirus"] {
            for size in sizes {
                for kind in ["apps", "status", "devices", "categories", "mimetypes", "places"] {
                    for ext in ["svg", "png"] {
                        let f = dir.join(format!("icons/{theme}/{size}/{kind}/{name}.{ext}"));
                        if f.exists() {
                            return Some(f);
                        }
                    }
                }
            }
        }
        for ext in ["svg", "png"] {
            let f = dir.join(format!("pixmaps/{name}.{ext}"));
            if f.exists() {
                return Some(f);
            }
        }
    }
    None
}

/// The icon of an app from its .desktop file (by file name or app name).
fn desktop_icon(entry: &str, app: &str) -> Option<String> {
    let (entry, app) = (entry.to_lowercase(), app.to_lowercase());
    for dir in data_dirs() {
        let Ok(rd) = std::fs::read_dir(dir.join("applications")) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let field = |k: &str| text.lines().find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_string()));
            let name = field("Name=").unwrap_or_default().to_lowercase();
            let hit = (!entry.is_empty() && stem == entry) || (!app.is_empty() && (name == app || stem == app || stem.ends_with(&format!(".{app}"))));
            if hit {
                if let Some(icon) = field("Icon=") {
                    return Some(icon);
                }
            }
        }
    }
    None
}

/// The best picture for a notification, if any.
pub fn note_icon(n: &Note) -> Option<PathBuf> {
    icon_file(&n.icon)
        .or_else(|| desktop_icon(&n.desktop_entry, &n.app).and_then(|i| icon_file(&i)))
        .or_else(|| icon_file(&n.app.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32) -> Note {
        Note { id, app: "x".into(), icon: String::new(), desktop_entry: String::new(), summary: "s".into(), body: String::new(), actions: vec![], urgency: 1, timeout: -1, time: 0 }
    }

    #[test]
    fn markup_is_removed() {
        assert_eq!(strip_markup("<b>Hi</b> &amp; <a href=\"x\">bye</a>"), "Hi & bye");
        assert_eq!(strip_markup("Tom &lt;3"), "Tom <3");
    }

    #[test]
    fn actions_pair_up() {
        let flat: Vec<String> = ["default", "", "reply", "Reply"].iter().map(|s| s.to_string()).collect();
        let a = pair_actions(&flat);
        assert_eq!(a, vec![("default".into(), "default".into()), ("reply".into(), "Reply".into())]);
        let mut n = note(1);
        n.actions = a;
        assert!(n.has_default());
        assert_eq!(n.buttons().len(), 1);
    }

    #[test]
    fn lifetimes() {
        let mut n = note(1);
        assert_eq!(n.lifetime_ms(), Some(6000));
        n.timeout = 0;
        assert_eq!(n.lifetime_ms(), None);
        n.timeout = 2500;
        assert_eq!(n.lifetime_ms(), Some(2500));
        n.urgency = 2;
        assert_eq!(n.lifetime_ms(), None);
    }

    #[test]
    fn history_replaces_and_caps() {
        let mut list = vec![];
        for i in 0..60 {
            insert(&mut list, note(i));
        }
        assert_eq!(list.len(), HISTORY_MAX);
        assert_eq!(list[0].id, 59);
        insert(&mut list, note(55));
        assert_eq!(list[0].id, 55);
        assert_eq!(list.iter().filter(|n| n.id == 55).count(), 1);
    }

    #[test]
    fn relative_times() {
        assert_eq!(when(1000, 1030, true), "now");
        assert_eq!(when(1000, 1000 + 300, true), "5 min");
    }
}
