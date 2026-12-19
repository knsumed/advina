//! Installed applications (from `.desktop` files) and the search used by
//! the Super-key launcher.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct App {
    pub name: String,
    pub exec: String,
    pub terminal: bool,
    /// `Icon=`: a name in the icon theme, or a file.
    pub icon: String,
    /// The .desktop file name without `.desktop` (e.g. `org.gnome.Nautilus`).
    pub id: String,
    /// `StartupWMClass=`: how its windows call themselves, when not `id`.
    pub wm_class: String,
    /// `MimeType=`: kinds of files it opens.
    pub mime: Vec<String>,
}

/// Parses the `[Desktop Entry]` group of a `.desktop` file.
pub fn parse_desktop(text: &str) -> Option<App> {
    let mut in_entry = false;
    let (mut name, mut exec, mut terminal, mut hidden) = (None, None, false, false);
    let (mut icon, mut wm_class, mut mime) = (String::new(), String::new(), Vec::new());
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "Name" => name = Some(v.trim().to_string()),
                "Exec" => exec = Some(clean_exec(v.trim())),
                "Terminal" => terminal = v.trim() == "true",
                "Icon" => icon = v.trim().to_string(),
                "StartupWMClass" => wm_class = v.trim().to_string(),
                "MimeType" => mime = v.split(';').map(str::trim).filter(|m| !m.is_empty()).map(String::from).collect(),
                "NoDisplay" | "Hidden" => hidden |= v.trim() == "true",
                "Type" if v.trim() != "Application" => hidden = true,
                _ => {}
            }
        }
    }
    if hidden {
        return None;
    }
    Some(App { name: name?, exec: exec?, terminal, icon, wm_class, mime, id: String::new() })
}

/// Removes the `%f %U …` field codes from an Exec line.
pub fn clean_exec(exec: &str) -> String {
    exec.split_whitespace()
        .filter(|w| !(w.len() == 2 && w.starts_with('%')))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn data_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(h) = std::env::var_os("XDG_DATA_HOME") {
        v.push(PathBuf::from(h));
    } else if let Some(h) = std::env::var_os("HOME") {
        v.push(PathBuf::from(h).join(".local/share"));
    }
    // Apps installed from the Store (Flatpak, for this user).
    if let Some(h) = std::env::var_os("HOME") {
        v.push(PathBuf::from(h).join(".local/share/flatpak/exports/share"));
    }
    let sys = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    v.extend(sys.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    v.push(PathBuf::from("/var/lib/flatpak/exports/share"));
    v
}

pub fn installed() -> Vec<App> {
    let mut apps: Vec<App> = Vec::new();
    for dir in data_dirs() {
        let Ok(rd) = std::fs::read_dir(dir.join("applications")) else { continue };
        for e in rd.flatten() {
            if e.path().extension().is_some_and(|x| x == "desktop") {
                if let Some(mut a) = std::fs::read_to_string(e.path()).ok().and_then(|t| parse_desktop(&t)) {
                    a.id = e.path().file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    if !apps.iter().any(|b| b.name == a.name) {
                        apps.push(a);
                    }
                }
            }
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

/// Lower is better; `None` means no match. Prefix beats substring beats
/// "letters in order" (so "so" finds Sober and also Spotify).
pub fn score(name: &str, query: &str) -> Option<u8> {
    let n = name.to_lowercase();
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    if n.starts_with(&q) {
        return Some(0);
    }
    if n.split_whitespace().any(|w| w.starts_with(&q)) {
        return Some(1);
    }
    if n.contains(&q) {
        return Some(2);
    }
    let mut it = q.chars().peekable();
    for c in n.chars() {
        if it.peek() == Some(&c) {
            it.next();
        }
    }
    it.peek().is_none().then_some(3)
}

pub fn search<'a>(apps: &'a [App], query: &str, limit: usize) -> Vec<&'a App> {
    let mut v: Vec<(u8, &App)> = apps.iter().filter_map(|a| score(&a.name, query).map(|s| (s, a))).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.len().cmp(&b.1.name.len())));
    v.into_iter().take(limit).map(|x| x.1).collect()
}

pub fn launch(app: &App) {
    if app.terminal {
        crate::sys::spawn_shell(&format!("${{ADVINA_TERMINAL:-advina terminal}} -e {}", app.exec));
    } else {
        crate::sys::spawn_shell(&app.exec);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(n: &str) -> App {
        App { name: n.into(), exec: n.to_lowercase(), ..Default::default() }
    }

    #[test]
    fn desktop_file() {
        let t = "[Desktop Entry]\nType=Application\nName=Spotify\nExec=spotify %U\nIcon=spotify-client\nMimeType=x-scheme-handler/spotify;\n[Desktop Action new]\nName=Other\n";
        let want = App { name: "Spotify".into(), exec: "spotify".into(), icon: "spotify-client".into(), mime: vec!["x-scheme-handler/spotify".into()], ..Default::default() };
        assert_eq!(parse_desktop(t), Some(want));
        assert_eq!(parse_desktop("[Desktop Entry]\nName=X\nExec=x\nNoDisplay=true"), None);
    }

    #[test]
    fn so_finds_sober_then_spotify() {
        let apps = vec![app("Spotify"), app("Settings"), app("Sober"), app("Files")];
        let r: Vec<&str> = search(&apps, "so", 5).iter().map(|a| a.name.as_str()).collect();
        assert_eq!(r, vec!["Sober", "Spotify"]);
    }

    #[test]
    fn empty_query_shows_nothing() {
        assert!(search(&[app("Files")], "  ", 5).is_empty());
    }
}
