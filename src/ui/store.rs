//! The Store: find, install, update and remove apps from Flathub, with the
//! advina look (same colours, rounded cards and pills as Settings).

use super::{icon, pill};
use crate::flatpak::{self, App, Job, Step};
use crate::theme::{Config, Palette};
use iced::widget::{button, column, container, image, row, scrollable, svg, text, text_input, Space};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Font, Length, Subscription, Task, Theme};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Discover,
    Installed,
    Updates,
}

const PAGES: [(Page, &str, &str); 3] = [
    (Page::Discover, "Discover", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18zM15.5 8.5l-2 5-5 2 2-5z"),
    (Page::Installed, "Installed", "M5 4h14v16H5zM9 9h6M9 13h6"),
    (Page::Updates, "Updates", "M20 11a8 8 0 1 0-2.3 5.7M20 4v7h-7"),
];

/// Picks shown before searching: (shelf, [(id, name, summary)]).
const SHELVES: [(&str, [(&str, &str, &str); 6]); 4] = [
    ("Popular", [
        ("org.mozilla.firefox", "Firefox", "Fast, private web browser"),
        ("org.videolan.VLC", "VLC", "Plays every video and music file"),
        ("com.spotify.Client", "Spotify", "Music and podcasts"),
        ("com.discordapp.Discord", "Discord", "Chat, voice and video with friends"),
        ("org.telegram.desktop", "Telegram", "Fast and secure messaging"),
        ("com.github.tchx84.Flatseal", "Flatseal", "Review what each app may access"),
    ]),
    ("Create", [
        ("org.gimp.GIMP", "GIMP", "Edit photos and images"),
        ("org.inkscape.Inkscape", "Inkscape", "Vector drawing"),
        ("org.kde.krita", "Krita", "Digital painting"),
        ("org.blender.Blender", "Blender", "3D modelling and animation"),
        ("com.obsproject.Studio", "OBS Studio", "Record and stream your screen"),
        ("org.kde.kdenlive", "Kdenlive", "Edit videos"),
    ]),
    ("Work", [
        ("org.libreoffice.LibreOffice", "LibreOffice", "Documents, spreadsheets, slides"),
        ("org.mozilla.Thunderbird", "Thunderbird", "Email and calendar"),
        ("com.visualstudio.code", "Visual Studio Code", "Code editor"),
        ("md.obsidian.Obsidian", "Obsidian", "Notes that link together"),
        ("org.gnome.Calculator", "Calculator", "Everyday and scientific sums"),
        ("org.onlyoffice.desktopeditors", "ONLYOFFICE", "Office suite"),
    ]),
    ("Play", [
        ("com.valvesoftware.Steam", "Steam", "Your game library"),
        ("net.lutris.Lutris", "Lutris", "All your games in one place"),
        ("com.heroicgameslauncher.hgl", "Heroic", "Epic, GOG and Amazon games"),
        ("org.prismlauncher.PrismLauncher", "Prism Launcher", "Minecraft instances"),
        ("org.libretro.RetroArch", "RetroArch", "Retro game consoles"),
        ("com.usebottles.bottles", "Bottles", "Run Windows software"),
    ]),
];

/// Icons, loaded once per app.
#[derive(Clone)]
enum Pic {
    Raster(image::Handle),
    Vector(svg::Handle),
}

struct Store {
    p: Palette,
    page: Page,
    query: String,
    /// Bumped on every keystroke so old search results are dropped.
    generation: u64,
    searching: bool,
    results: Vec<App>,
    installed: Vec<App>,
    updates: Vec<App>,
    flatpak: bool,
    flathub: bool,
    /// The running job: which app (empty id = update all) and what it is doing.
    busy: Option<(String, Job, String)>,
    error: Option<String>,
    notice: Option<String>,
    pics: HashMap<String, Option<Pic>>,
}

#[derive(Debug, Clone)]
enum Msg {
    Page(Page),
    Query(String),
    Found(u64, Result<Vec<App>, String>),
    Run(Job, App),
    Step(Step),
    Open(String),
    AddFlathub,
    FlathubAdded(Result<(), String>),
    Refreshed(Vec<App>, Vec<App>),
    Dismiss,
    Tick,
}

fn load_pic(id: &str) -> Option<Pic> {
    let path = flatpak::icon_path(id)?;
    if path.extension().is_some_and(|e| e == "svg") {
        Some(Pic::Vector(svg::Handle::from_path(path)))
    } else {
        Some(Pic::Raster(image::Handle::from_path(path)))
    }
}

/// Run slow work (the flatpak command) on its own thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.ok()
}

/// Lists of installed apps and updates, read off the UI thread.
fn refresh() -> Task<Msg> {
    Task::perform(blocking(|| (flatpak::installed(), flatpak::updates())), |r| {
        let (i, u) = r.unwrap_or_default();
        Msg::Refreshed(i, u)
    })
}

impl Store {
    fn new() -> (Self, Task<Msg>) {
        let cfg = Config::load();
        let flatpak = flatpak::available();
        let s = Store {
            p: Palette::from_config(&cfg),
            page: Page::Discover,
            query: String::new(),
            generation: 0,
            searching: false,
            results: Vec::new(),
            installed: Vec::new(),
            updates: Vec::new(),
            flatpak,
            flathub: flatpak && flatpak::has_flathub(),
            busy: None,
            error: None,
            notice: None,
            pics: HashMap::new(),
        };
        let task = match (flatpak, s.flathub) {
            (false, _) => Task::none(),
            (true, true) => refresh(),
            // Added at once: there is nothing to install from without it.
            (true, false) => Task::batch([refresh(), Task::done(Msg::AddFlathub)]),
        };
        (s, task)
    }

    fn pic(&mut self, id: &str) {
        if !self.pics.contains_key(id) {
            self.pics.insert(id.to_string(), load_pic(id));
        }
    }

    fn is_installed(&self, id: &str) -> Option<&App> {
        self.installed.iter().find(|a| a.id == id)
    }
}

fn update(s: &mut Store, m: Msg) -> Task<Msg> {
    match m {
        Msg::Page(p) => {
            s.page = p;
            if p != Page::Discover {
                return refresh();
            }
        }
        Msg::Query(q) => {
            s.query = q.clone();
            s.generation += 1;
            let generation = s.generation;
            if q.trim().len() < 2 {
                s.results.clear();
                s.searching = false;
                return Task::none();
            }
            s.searching = true;
            return Task::perform(
                blocking(move || {
                    // Wait for a pause in typing before asking Flathub.
                    std::thread::sleep(Duration::from_millis(300));
                    flatpak::search(&q)
                }),
                move |r| Msg::Found(generation, r.unwrap_or_else(|| Err("search stopped".into()))),
            );
        }
        Msg::Found(generation, r) => {
            if generation == s.generation {
                s.searching = false;
                match r {
                    Ok(apps) => s.results = apps,
                    Err(e) => s.error = Some(e),
                }
            }
        }
        Msg::Run(job, app) => {
            if s.busy.is_some() {
                return Task::none();
            }
            s.error = None;
            s.notice = None;
            let label = match job {
                Job::Install => "Getting ready…",
                Job::Remove => "Removing…",
                Job::UpdateAll => "Checking…",
            };
            s.busy = Some((app.id.clone(), job, label.into()));
            let (tx, rx) = iced::futures::channel::mpsc::unbounded();
            flatpak::start(job, app, tx);
            return Task::run(rx, Msg::Step);
        }
        Msg::Step(Step::Doing(what)) => {
            if let Some(b) = s.busy.as_mut() {
                b.2 = what;
            }
        }
        Msg::Step(Step::Done(r)) => {
            let done = s.busy.take();
            match r {
                Ok(()) => {
                    if let Some((id, job, _)) = done {
                        let name = s.installed.iter().chain(s.results.iter()).find(|a| a.id == id).map(|a| a.name.clone()).unwrap_or(id.clone());
                        s.notice = Some(match job {
                            Job::Install => format!("{name} is installed. Find it in the app search."),
                            Job::Remove => format!("{name} was removed."),
                            Job::UpdateAll => "Everything is up to date.".into(),
                        });
                        s.pics.remove(&id);
                    }
                }
                Err(e) => s.error = Some(e),
            }
            return refresh();
        }
        Msg::Open(id) => flatpak::launch(&id),
        Msg::AddFlathub => {
            s.busy = Some((String::new(), Job::Install, "Adding Flathub…".into()));
            return Task::perform(blocking(flatpak::add_flathub), |r| Msg::FlathubAdded(r.unwrap_or_else(|| Err("stopped".into()))));
        }
        Msg::FlathubAdded(r) => {
            s.busy = None;
            match r {
                Ok(()) => {
                    s.flathub = true;
                    s.pics.clear();
                }
                Err(e) => s.error = Some(e),
            }
        }
        Msg::Refreshed(i, u) => {
            s.installed = i;
            s.updates = u;
        }
        Msg::Dismiss => {
            s.error = None;
            s.notice = None;
        }
        Msg::Tick => {
            let cfg = Config::load();
            s.p = Palette::from_config(&cfg);
        }
    }
    // Icons for whatever is about to show.
    let ids: Vec<String> = match s.page {
        Page::Discover if s.query.trim().len() >= 2 => s.results.iter().map(|a| a.id.clone()).collect(),
        Page::Discover => SHELVES.iter().flat_map(|(_, apps)| apps.iter().map(|a| a.0.to_string())).collect(),
        Page::Installed => s.installed.iter().map(|a| a.id.clone()).collect(),
        Page::Updates => s.updates.iter().map(|a| a.id.clone()).collect(),
    };
    for id in ids {
        s.pic(&id);
    }
    Task::none()
}

// ---------------------------------------------------------------- widgets

fn bold() -> Font {
    Font { weight: iced::font::Weight::Bold, ..Font::default() }
}

fn title<'a>(p: Palette, t: &'a str) -> Element<'a, Msg> {
    text(t).size(26).font(bold()).color(p.text).into()
}

fn app_icon<'a>(s: &Store, id: &str, name: &str, size: f32) -> Element<'a, Msg> {
    // The pastel logo from the icon theme when it has one for this app.
    if let Some(path) = crate::icons::lookup(id) {
        return super::icon_file(&path, size);
    }
    match s.pics.get(id).cloned().flatten() {
        Some(Pic::Raster(h)) => image(h).width(size).height(size).content_fit(ContentFit::Contain).into(),
        Some(Pic::Vector(h)) => svg(h).width(size).height(size).into(),
        None => super::app_badge(name, size),
    }
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

/// The action under an app card: Install, or Open and Remove.
fn actions<'a>(s: &Store, app: &App) -> Element<'a, Msg> {
    let p = s.p;
    if let Some((id, _, what)) = &s.busy {
        if *id == app.id {
            return row![
                container(Space::new().width(10).height(10)).style(super::card(p.accent, 5.0)),
                text(short(what, 30)).size(12).color(p.muted),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into();
        }
    }
    let idle = s.busy.is_none();
    let with = |b: iced::widget::Button<'a, Msg>, m: Msg| if idle { b.on_press(m) } else { b };
    match s.is_installed(&app.id) {
        Some(inst) => row![
            with(button(text("Open").size(13)).padding([7, 16]).style(pill(p, true, p.s2, 16.0)), Msg::Open(app.id.clone())),
            with(button(text("Remove").size(13)).padding([7, 14]).style(pill(p, false, p.s2, 16.0)), Msg::Run(Job::Remove, inst.clone())),
        ]
        .spacing(6)
        .into(),
        None => with(button(text("Install").size(13)).padding([7, 18]).style(pill(p, true, p.s2, 16.0)), Msg::Run(Job::Install, app.clone())).into(),
    }
}

fn card<'a>(s: &Store, app: &App) -> Element<'a, Msg> {
    let p = s.p;
    let head = row![
        app_icon(s, &app.id, &app.name, 52.0),
        column![text(short(&app.name, 30)).size(16).font(bold()).color(p.text), text(short(&app.summary, 60)).size(12).color(p.muted)].spacing(3),
    ]
    .spacing(14)
    .align_y(Alignment::Center);
    container(column![head, Space::new().height(Length::Fill), row![Space::new().width(Length::Fill), actions(s, app)]].spacing(12))
        .padding(16)
        .width(Length::Fill)
        .height(172)
        .style(super::card(p.s1, 22.0))
        .into()
}

/// Cards three per row.
fn grid<'a>(s: &Store, apps: &[App]) -> Element<'a, Msg> {
    let rows = apps.chunks(3).map(|chunk| {
        let mut r = row(chunk.iter().map(|a| card(s, a))).spacing(14);
        for _ in chunk.len()..3 {
            r = r.push(Space::new().width(Length::Fill));
        }
        r.into()
    });
    column(rows).spacing(14).into()
}

/// A wide row for the Installed and Updates lists.
fn line<'a>(s: &Store, app: &App, right: Element<'a, Msg>) -> Element<'a, Msg> {
    let p = s.p;
    let mut info = column![text(app.name.clone()).size(15).font(bold()).color(p.text), text(short(&app.summary, 80)).size(12).color(p.muted)].spacing(2);
    if !app.version.is_empty() {
        info = info.push(text(format!("Version {}", app.version)).size(11).color(p.muted));
    }
    container(row![app_icon(s, &app.id, &app.name, 44.0), info.width(Length::Fill), right].spacing(14).align_y(Alignment::Center))
        .padding([12, 16])
        .width(Length::Fill)
        .style(super::card(p.s1, 20.0))
        .into()
}

fn message<'a>(p: Palette, head: &'a str, body: String) -> Element<'a, Msg> {
    container(column![text(head).size(18).font(bold()).color(p.text), text(body).size(13).color(p.muted)].spacing(6))
        .padding(22)
        .width(Length::Fill)
        .style(super::card(p.s1, 22.0))
        .into()
}

// ---------------------------------------------------------------- pages

fn discover(s: &Store) -> Element<'_, Msg> {
    let p = s.p;
    let input = text_input("Search Flathub", &s.query).on_input(Msg::Query).size(16).padding(0).style(move |_, _| text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        icon: p.muted,
        placeholder: p.muted,
        value: p.text,
        selection: p.accent,
    });
    let search = container(row![icon(super::icon::SEARCH, p.muted, 18.0), input].spacing(12).align_y(Alignment::Center))
        .padding([12, 18])
        .style(super::card(p.s1, 24.0));

    let mut page = column![title(p, "Discover"), search].spacing(22);
    if s.query.trim().len() >= 2 {
        if s.searching && s.results.is_empty() {
            page = page.push(text("Searching…").size(14).color(p.muted));
        } else if s.results.is_empty() {
            page = page.push(message(p, "Nothing found", format!("No app on Flathub matches “{}”.", s.query.trim())));
        } else {
            page = page.push(text(format!("{} apps", s.results.len())).size(12).color(p.muted));
            page = page.push(grid(s, &s.results));
        }
        return page.into();
    }
    for (shelf, apps) in SHELVES.iter() {
        let apps: Vec<App> = apps
            .iter()
            .map(|&(id, name, summary)| App { id: id.into(), name: name.into(), summary: summary.into(), version: String::new(), installation: String::new() })
            .collect();
        page = page.push(column![text(shelf.to_uppercase()).size(12).color(p.muted), grid(s, &apps)].spacing(10));
    }
    page.into()
}

fn installed(s: &Store) -> Element<'_, Msg> {
    let p = s.p;
    let mut page = column![title(p, "Installed")].spacing(14);
    if s.installed.is_empty() {
        return page.push(message(p, "No apps yet", "Apps you install from Discover show up here.".into())).into();
    }
    for app in &s.installed {
        page = page.push(line(s, app, actions(s, app)));
    }
    page.into()
}

fn updates(s: &Store) -> Element<'_, Msg> {
    let p = s.p;
    let all = App { id: String::new(), name: "All apps".into(), summary: String::new(), version: String::new(), installation: String::new() };
    let busy_all = matches!(&s.busy, Some((id, Job::UpdateAll, _)) if id.is_empty());
    let button_or_state: Element<Msg> = if busy_all {
        text(s.busy.as_ref().map(|b| short(&b.2, 40)).unwrap_or_default()).size(13).color(p.muted).into()
    } else {
        let b = button(text(if s.updates.is_empty() { "Check again" } else { "Update all" }).size(13)).padding([8, 18]).style(pill(p, true, p.s2, 18.0));
        if s.busy.is_none() { b.on_press(Msg::Run(Job::UpdateAll, all)).into() } else { b.into() }
    };
    let mut page = column![row![title(p, "Updates"), Space::new().width(Length::Fill), button_or_state].align_y(Alignment::Center)].spacing(14);
    if s.updates.is_empty() {
        return page.push(message(p, "All up to date", "Your apps have the latest versions.".into())).into();
    }
    for app in &s.updates {
        let v = text(if app.version.is_empty() { "New version".to_string() } else { format!("→ {}", app.version) }).size(13).color(p.accent);
        page = page.push(line(s, app, v.into()));
    }
    page.into()
}

fn view(s: &Store) -> Element<'_, Msg> {
    let p = s.p;
    let header = row![super::logo(30.0, p.accent), text("Store").size(18).font(bold()).color(p.text)].spacing(10).align_y(Alignment::Center);
    let nav = column(PAGES.iter().map(|&(pg, label, path)| {
        let on = s.page == pg;
        let fg = if on { p.s1 } else { p.text };
        let mut r = row![icon(path, fg, 18.0), text(label).size(14).color(fg)].spacing(12).align_y(Alignment::Center);
        if pg == Page::Updates && !s.updates.is_empty() {
            r = r.push(Space::new().width(Length::Fill)).push(
                container(text(s.updates.len().to_string()).size(11).color(if on { p.accent } else { p.s1 }))
                    .padding([1, 7])
                    .style(super::card(if on { p.s1 } else { p.accent }, 9.0)),
            );
        }
        button(r).width(Length::Fill).padding([10, 14]).style(pill(p, on, Color::TRANSPARENT, 20.0)).on_press(Msg::Page(pg)).into()
    }))
    .spacing(2);
    let nav = container(column![container(header).padding([6, 10]), nav].spacing(18)).width(220).height(Length::Fill).padding([16, 12]);

    let body: Element<Msg> = if !s.flatpak {
        column![
            title(p, "Store"),
            message(p, "Flatpak is not installed", "Install it with your package manager (sudo apt install flatpak, sudo dnf install flatpak or sudo pacman -S flatpak), then open the Store again.".into()),
        ]
        .spacing(22)
        .into()
    } else if !s.flathub {
        let add = button(text("Add Flathub").size(14)).padding([9, 20]).style(pill(p, true, p.s2, 18.0));
        let add = if s.busy.is_none() { add.on_press(Msg::AddFlathub) } else { add };
        column![
            title(p, "Store"),
            message(p, "One step first", "The Store gets its apps from Flathub. Add it once (for your account only, no password needed).".into()),
            row![Space::new().width(Length::Fill), add],
        ]
        .spacing(22)
        .into()
    } else {
        match s.page {
            Page::Discover => discover(s),
            Page::Installed => installed(s),
            Page::Updates => updates(s),
        }
    };
    let page = container(scrollable(container(body).padding([24, 32]).max_width(900)).height(Length::Fill)).width(Length::Fill).height(Length::Fill);

    // A note at the bottom after something finished or failed.
    let toast: Option<Element<Msg>> = s.error.as_ref().map(|e| (e.clone(), true)).or_else(|| s.notice.as_ref().map(|n| (n.clone(), false))).map(|(msg, bad)| {
        let dot = container(Space::new().width(8).height(8)).style(super::card(if bad { Color::from_rgb8(0xe0, 0x7a, 0x6f) } else { p.accent }, 4.0));
        container(
            row![dot, text(msg).size(13).color(p.text).width(Length::Fill), button(text("OK").size(12)).padding([5, 12]).style(pill(p, false, p.s2, 14.0)).on_press(Msg::Dismiss)]
                .spacing(12)
                .align_y(Alignment::Center),
        )
        .padding([10, 16])
        .style(super::card(p.s2, 20.0))
        .into()
    });
    let main = match toast {
        Some(t) => column![page, container(t).padding([0, 24]).padding(iced::Padding { bottom: 16.0, ..iced::Padding::ZERO })].into(),
        None => Element::from(page),
    };

    container(row![nav, main]).width(Length::Fill).height(Length::Fill).style(super::card(p.s0, 0.0)).into()
}

fn subscription(_: &Store) -> Subscription<Msg> {
    // Colours follow the Settings app.
    iced::time::every(Duration::from_secs(3)).map(|_| Msg::Tick)
}

pub fn run() -> iced::Result {
    let cfg = Config::load();
    let font = Font::with_name(Box::leak(cfg.font.clone().into_boxed_str()));
    let window = iced::window::Settings {
        size: iced::Size::new(1080.0, 720.0),
        min_size: Some(iced::Size::new(820.0, 520.0)),
        platform_specific: iced::window::settings::PlatformSpecific { application_id: "advina-store".into(), ..Default::default() },
        ..Default::default()
    };
    iced::application(Store::new, update, view)
        .title("Store")
        .theme(|_: &Store| Theme::Dark)
        .subscription(subscription)
        .default_font(font)
        .window(window)
        .antialiasing(true)
        .run()
}
