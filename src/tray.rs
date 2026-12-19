//! The system tray: apps such as Discord, Steam or Nextcloud show an icon
//! through the StatusNotifierItem protocol (KDE's, also used by
//! libappindicator). The bar keeps the `org.kde.StatusNotifierWatcher` name
//! (apps register with it), reads each item's icon and title, and forwards
//! clicks. Right-click menus come over `com.canonical.dbusmenu`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";

/// "bus/path" of each registered item.
type Items = Arc<Mutex<Vec<String>>>;

struct Watcher {
    items: Items,
}

/// Split "bus/path" (the spec's own format).
pub fn split(key: &str) -> (String, String) {
    match key.find('/') {
        Some(i) => (key[..i].to_string(), key[i..].to_string()),
        None => (key.to_string(), "/StatusNotifierItem".to_string()),
    }
}

/// What an app passes to RegisterStatusNotifierItem: a bus name, or only an
/// object path (libappindicator) when the sender's own name is meant.
pub fn item_key(service: &str, sender: &str) -> String {
    if service.starts_with('/') {
        format!("{sender}{service}")
    } else if service.contains('/') {
        service.to_string()
    } else {
        format!("{service}/StatusNotifierItem")
    }
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(&self, service: &str, #[zbus(header)] hdr: Header<'_>, #[zbus(signal_emitter)] em: SignalEmitter<'_>) {
        let sender = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        let key = item_key(service, &sender);
        let added = {
            let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
            if items.contains(&key) {
                false
            } else {
                items.push(key.clone());
                true
            }
        };
        if added {
            let _ = Self::status_notifier_item_registered(&em, &key).await;
        }
    }

    async fn register_status_notifier_host(&self, _service: &str) {}

    #[zbus(property)]
    async fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    #[zbus(property)]
    async fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    async fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(em: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_item_unregistered(em: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_host_registered(em: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// The bar's link to the tray.
#[derive(Clone)]
pub struct Tray {
    pub conn: zbus::Connection,
    items: Items,
    /// Whether this process is the watcher (else another one runs, e.g. KDE's).
    own: bool,
}

impl std::fmt::Debug for Tray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tray {{ own: {} }}", self.own)
    }
}

/// Start the watcher (or use the one already running).
pub async fn start() -> Option<Tray> {
    let items: Items = Arc::default();
    let conn = zbus::connection::Builder::session()
        .ok()?
        .serve_at(WATCHER_PATH, Watcher { items: items.clone() })
        .ok()?
        .build()
        .await
        .ok()?;
    let own = conn.request_name_with_flags(WATCHER, zbus::fdo::RequestNameFlags::DoNotQueue.into()).await.is_ok();
    if own {
        // Apps that started first wait for the watcher to appear, then register.
        if let Ok(iface) = conn.object_server().interface::<_, Watcher>(WATCHER_PATH).await {
            let _ = Watcher::status_notifier_host_registered(iface.signal_emitter()).await;
        }
    } else {
        let me = format!("org.kde.StatusNotifierHost-{}", std::process::id());
        let _ = conn.request_name(me.as_str()).await;
        let _ = conn.call_method(Some(WATCHER), WATCHER_PATH, Some(WATCHER), "RegisterStatusNotifierHost", &(me.as_str(),)).await;
    }
    Some(Tray { conn, items, own })
}

#[derive(Debug, Clone, PartialEq)]
pub enum Icon {
    File(PathBuf),
    /// Width, height, RGBA.
    Pixels(u32, u32, Vec<u8>),
    None,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub key: String,
    pub title: String,
    pub icon: Icon,
    /// dbusmenu object path, if the item has a menu.
    pub menu: Option<String>,
    /// The item only has a menu: a left click opens it too.
    pub is_menu: bool,
}

async fn has_owner(conn: &zbus::Connection, bus: &str) -> bool {
    let Ok(dbus) = zbus::fdo::DBusProxy::new(conn).await else { return true };
    let Ok(name) = zbus::names::BusName::try_from(bus) else { return false };
    dbus.name_has_owner(name).await.unwrap_or(true)
}

/// Read every item (call every few seconds).
pub async fn poll(t: Tray) -> Vec<Item> {
    let keys: Vec<String> = if t.own {
        let keys = t.items.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // Forget the apps that quit.
        let mut alive = Vec::new();
        for k in keys {
            if has_owner(&t.conn, &split(&k).0).await {
                alive.push(k);
            } else if let Ok(iface) = t.conn.object_server().interface::<_, Watcher>(WATCHER_PATH).await {
                let _ = Watcher::status_notifier_item_unregistered(iface.signal_emitter(), &k).await;
            }
        }
        *t.items.lock().unwrap_or_else(|e| e.into_inner()) = alive.clone();
        alive
    } else {
        match zbus::fdo::PropertiesProxy::builder(&t.conn).destination(WATCHER).and_then(|b| b.path(WATCHER_PATH)) {
            Ok(b) => match b.build().await {
                Ok(props) => match props.get(zbus::names::InterfaceName::from_static_str_unchecked(WATCHER), "RegisteredStatusNotifierItems").await {
                    Ok(v) => Vec::<String>::try_from(v).unwrap_or_default(),
                    Err(_) => vec![],
                },
                Err(_) => vec![],
            },
            Err(_) => vec![],
        }
    };
    let mut out = Vec::new();
    for key in keys {
        if let Some(item) = read_item(&t.conn, &key).await {
            out.push(item);
        }
    }
    out
}

fn string(m: &HashMap<String, OwnedValue>, k: &str) -> String {
    m.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| String::try_from(v).ok()).unwrap_or_default()
}

async fn read_item(conn: &zbus::Connection, key: &str) -> Option<Item> {
    let (bus, path) = split(key);
    let props = zbus::fdo::PropertiesProxy::builder(conn).destination(bus.as_str()).ok()?.path(path.as_str()).ok()?.build().await.ok()?;
    let read = props.get_all(zbus::names::InterfaceName::from_static_str_unchecked(ITEM));
    let m = match iced::futures::future::select(Box::pin(read), Box::pin(sleep_ms(1500))).await {
        iced::futures::future::Either::Left((Ok(m), _)) => m,
        _ => return None,
    };
    if string(&m, "Status") == "Passive" {
        return None;
    }
    let mut title = string(&m, "Title");
    if title.is_empty() {
        title = m
            .get("ToolTip")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| <(String, Vec<(i32, i32, Vec<u8>)>, String, String)>::try_from(v).ok())
            .map(|t| t.2)
            .unwrap_or_default();
    }
    if title.is_empty() {
        title = string(&m, "Id");
    }
    let name = string(&m, "IconName");
    let theme_path = string(&m, "IconThemePath");
    let mut icon = resolve(&name, &theme_path);
    if icon == Icon::None {
        let pixmaps = m.get("IconPixmap").and_then(|v| v.try_clone().ok()).and_then(|v| Vec::<(i32, i32, Vec<u8>)>::try_from(v).ok()).unwrap_or_default();
        icon = pick_pixmap(pixmaps);
    }
    let menu = m
        .get("Menu")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| zbus::zvariant::OwnedObjectPath::try_from(v).ok())
        .map(|p| p.to_string())
        .filter(|p| p != "/");
    let is_menu = m.get("ItemIsMenu").and_then(|v| v.try_clone().ok()).and_then(|v| bool::try_from(v).ok()).unwrap_or(false);
    Some(Item { key: key.to_string(), title, icon, menu, is_menu })
}

async fn sleep_ms(ms: u64) {
    let (tx, rx) = iced::futures::channel::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        let _ = tx.send(());
    });
    let _ = rx.await;
}

/// An icon name: a file, a file in the app's own theme folder, or the theme.
fn resolve(name: &str, theme_path: &str) -> Icon {
    if name.is_empty() {
        return Icon::None;
    }
    let p = PathBuf::from(name);
    if p.is_absolute() && p.is_file() {
        return Icon::File(p);
    }
    if !theme_path.is_empty() {
        let dir = PathBuf::from(theme_path);
        for ext in ["svg", "png"] {
            let f = dir.join(format!("{name}.{ext}"));
            if f.is_file() {
                return Icon::File(f);
            }
        }
        // A small hicolor tree inside the app's folder.
        if let Ok(walk) = find_in(&dir, name, 4) {
            return Icon::File(walk);
        }
    }
    crate::icons::lookup(name).map(Icon::File).unwrap_or(Icon::None)
}

fn find_in(dir: &std::path::Path, name: &str, depth: u32) -> Result<PathBuf, ()> {
    if depth == 0 {
        return Err(());
    }
    let mut subdirs = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|_| ())?.flatten() {
        let p = e.path();
        if p.is_dir() {
            subdirs.push(p);
        } else if p.file_stem().is_some_and(|s| s == name) && p.extension().is_some_and(|x| x == "png" || x == "svg") {
            return Ok(p);
        }
    }
    subdirs.sort();
    // Bigger sizes sort later ("64x64" after "16x16"): try them first.
    for d in subdirs.iter().rev() {
        if let Ok(f) = find_in(d, name, depth - 1) {
            return Ok(f);
        }
    }
    Err(())
}

/// The best pixmap for a ~20 px icon, from ARGB (network order) to RGBA.
pub fn pick_pixmap(mut list: Vec<(i32, i32, Vec<u8>)>) -> Icon {
    list.retain(|(w, h, d)| *w > 0 && *h > 0 && d.len() >= (*w * *h * 4) as usize);
    list.sort_by_key(|(w, _, _)| *w);
    let Some((w, h, data)) = list.iter().find(|(w, _, _)| *w >= 32).or(list.last()).cloned() else {
        return Icon::None;
    };
    let mut rgba = Vec::with_capacity(data.len());
    for px in data.chunks_exact(4).take((w * h) as usize) {
        rgba.extend_from_slice(&[px[1], px[2], px[3], px[0]]);
    }
    Icon::Pixels(w as u32, h as u32, rgba)
}

async fn call(conn: &zbus::Connection, key: &str, method: &str, x: i32, y: i32) -> bool {
    let (bus, path) = split(key);
    conn.call_method(Some(bus.as_str()), path.as_str(), Some(ITEM), method, &(x, y)).await.is_ok()
}

/// Left click.
pub async fn activate(conn: zbus::Connection, key: String, x: i32, y: i32) {
    call(&conn, &key, "Activate", x, y).await;
}

/// Middle click.
pub async fn secondary(conn: zbus::Connection, key: String, x: i32, y: i32) {
    call(&conn, &key, "SecondaryActivate", x, y).await;
}

/// Right click on an item without a dbusmenu: the app draws its own menu.
pub async fn context_menu(conn: zbus::Connection, key: String, x: i32, y: i32) {
    call(&conn, &key, "ContextMenu", x, y).await;
}

// ---------- menus (com.canonical.dbusmenu)

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub separator: bool,
    /// Some(on) for check marks and radio buttons.
    pub check: Option<bool>,
    pub children: Vec<Entry>,
}

/// "_Open" → "Open", "Save __as" → "Save _as".
pub fn clean_label(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                out.push('_');
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn prop<'a>(props: &'a HashMap<String, OwnedValue>, k: &str) -> Option<&'a Value<'static>> {
    props.get(k).map(|v| &**v)
}

fn parse_entry(v: &Value) -> Option<Entry> {
    let v = match v {
        Value::Value(inner) => inner.as_ref(),
        o => o,
    };
    let Value::Structure(s) = v else { return None };
    let f = s.fields();
    let id = match f.first()? {
        Value::I32(i) => *i,
        _ => return None,
    };
    let props: HashMap<String, OwnedValue> = match f.get(1)? {
        Value::Dict(d) => HashMap::try_from(d.try_clone().ok()?).ok()?,
        _ => HashMap::new(),
    };
    let kids = match f.get(2) {
        Some(Value::Array(a)) => a.iter().filter_map(parse_entry).collect(),
        _ => vec![],
    };
    entry(id, &props, kids)
}

fn entry(id: i32, props: &HashMap<String, OwnedValue>, children: Vec<Entry>) -> Option<Entry> {
    let s = |k: &str| match prop(props, k) {
        Some(Value::Str(v)) => Some(v.to_string()),
        _ => None,
    };
    let b = |k: &str| match prop(props, k) {
        Some(Value::Bool(v)) => Some(*v),
        _ => None,
    };
    if b("visible") == Some(false) {
        return None;
    }
    let check = match s("toggle-type").as_deref() {
        Some("checkmark") | Some("radio") => Some(matches!(prop(props, "toggle-state"), Some(Value::I32(1)))),
        _ => None,
    };
    Some(Entry {
        id,
        label: clean_label(&s("label").unwrap_or_default()),
        enabled: b("enabled").unwrap_or(true),
        separator: s("type").as_deref() == Some("separator"),
        check,
        children,
    })
}

type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

/// The whole menu of an item.
pub async fn menu(conn: &zbus::Connection, bus: &str, path: &str) -> Vec<Entry> {
    let _ = conn.call_method(Some(bus), path, Some(MENU), "AboutToShow", &(0i32,)).await;
    let Ok(reply) = conn.call_method(Some(bus), path, Some(MENU), "GetLayout", &(0i32, -1i32, Vec::<String>::new())).await else {
        return vec![];
    };
    let Ok((_, (_, _, kids))) = reply.body().deserialize::<(u32, Layout)>() else {
        return vec![];
    };
    kids.iter().filter_map(|k| parse_entry(k)).collect()
}

/// A menu entry was clicked.
pub async fn click(conn: &zbus::Connection, bus: &str, path: &str, id: i32) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(0);
    let _ = conn.call_method(Some(bus), path, Some(MENU), "Event", &(id, "clicked", Value::I32(0), now)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(item_key("/org/ayatana/NotificationItem/x", ":1.5"), ":1.5/org/ayatana/NotificationItem/x");
        assert_eq!(item_key("org.kde.StatusNotifierItem-12-1", ":1.5"), "org.kde.StatusNotifierItem-12-1/StatusNotifierItem");
        assert_eq!(item_key(":1.9/StatusNotifierItem", ":1.5"), ":1.9/StatusNotifierItem");
        assert_eq!(split(":1.5/org/x"), (":1.5".to_string(), "/org/x".to_string()));
    }

    #[test]
    fn labels() {
        assert_eq!(clean_label("_Quit"), "Quit");
        assert_eq!(clean_label("Save __as"), "Save _as");
    }

    #[test]
    fn pixmap() {
        // One 1x1 opaque red pixel in ARGB, plus a broken entry.
        let icon = pick_pixmap(vec![(1, 1, vec![255, 255, 0, 0]), (4, 4, vec![0; 3])]);
        assert_eq!(icon, Icon::Pixels(1, 1, vec![255, 0, 0, 255]));
    }
}
