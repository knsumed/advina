//! What the desktop widgets show: system usage, the weather (Open-Meteo, no
//! account needed) and synced lyrics (LRCLIB). Network calls go through
//! `curl` and are only made off the UI thread.

use std::path::PathBuf;
use std::process::{Command, Stdio};

// ---------------------------------------------------------------- usage

/// Busy and total CPU time from the first line of /proc/stat.
pub fn parse_cpu(stat: &str) -> Option<(u64, u64)> {
    let line = stat.lines().find(|l| l.starts_with("cpu "))?;
    let v: Vec<u64> = line.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    let total: u64 = v.iter().take(8).sum();
    // idle + iowait
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    Some((total - idle, total))
}

/// CPU use in percent between two samples.
pub fn cpu_percent(before: (u64, u64), now: (u64, u64)) -> u8 {
    let busy = now.0.saturating_sub(before.0) as f64;
    let total = now.1.saturating_sub(before.1) as f64;
    if total <= 0.0 {
        return 0;
    }
    (busy / total * 100.0).round().clamp(0.0, 100.0) as u8
}

pub fn cpu_sample() -> Option<(u64, u64)> {
    parse_cpu(&std::fs::read_to_string("/proc/stat").ok()?)
}

/// Memory in use, in percent, from /proc/meminfo.
pub fn parse_mem(meminfo: &str) -> Option<u8> {
    let field = |name: &str| -> Option<f64> {
        meminfo.lines().find(|l| l.starts_with(name))?.split_whitespace().nth(1)?.parse().ok()
    };
    let total = field("MemTotal:")?;
    let avail = field("MemAvailable:")?;
    if total <= 0.0 {
        return None;
    }
    Some(((1.0 - avail / total) * 100.0).round().clamp(0.0, 100.0) as u8)
}

pub fn mem_percent() -> Option<u8> {
    parse_mem(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// GPU use where the driver tells it: AMD and Intel (Xe) in sysfs, NVIDIA
/// through nvidia-smi.
pub fn gpu_percent() -> Option<u8> {
    if let Ok(dir) = std::fs::read_dir("/sys/class/drm") {
        for card in dir.flatten() {
            let name = card.file_name().to_string_lossy().to_string();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            if let Ok(v) = std::fs::read_to_string(card.path().join("device/gpu_busy_percent")) {
                if let Ok(n) = v.trim().parse::<u8>() {
                    return Some(n.min(100));
                }
            }
        }
    }
    let out = Command::new("nvidia-smi")
        .args(["--query-gpu=utilization.gpu", "--format=csv,noheader,nounits"])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).lines().next()?.trim().parse::<u8>().ok().map(|n| n.min(100))
}

/// Disk in use for the home folder, when there is no GPU number.
pub fn disk_percent() -> Option<u8> {
    let (free, total) = crate::files::disk_space(&crate::files::home())?;
    (total > 0).then(|| ((1.0 - free as f64 / total as f64) * 100.0).round() as u8)
}

// ---------------------------------------------------------------- network

fn fetch(url: &str) -> Option<String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "12", "-A", "advina-desktop", url])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::files::home().join(".cache"))
        .join("advina")
}

// ---------------------------------------------------------------- weather

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Day {
    /// "Today", "Sat"…
    pub name: String,
    pub code: u8,
    pub hi: f32,
    pub lo: f32,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Weather {
    pub place: String,
    pub temp: f32,
    pub code: u8,
    pub days: Vec<Day>,
    /// Unix seconds when it was fetched.
    pub at: i64,
    /// What the place setting was, to fetch again when it changes.
    pub asked: String,
    /// Daytime where the forecast is (a moon is drawn at night).
    #[serde(default = "daytime")]
    pub day: bool,
}

fn daytime() -> bool {
    true
}

/// Words for a WMO weather code.
pub fn describe(code: u8) -> &'static str {
    match code {
        0 => "Clear sky",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 => "Cloudy",
        45 | 48 => "Fog",
        51..=55 => "Drizzle",
        56 | 57 | 66 | 67 => "Freezing rain",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        71 | 73 | 75 | 77 => "Snow",
        80..=82 => "Showers",
        85 | 86 => "Snow showers",
        95..=99 => "Thunderstorm",
        _ => "—",
    }
}

/// Which picture goes with a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sky {
    Sun,
    PartSun,
    Cloud,
    Fog,
    Rain,
    Snow,
    Storm,
}

pub fn sky(code: u8) -> Sky {
    match code {
        0 | 1 => Sky::Sun,
        2 => Sky::PartSun,
        3 => Sky::Cloud,
        45 | 48 => Sky::Fog,
        51..=67 | 80..=82 => Sky::Rain,
        71..=77 | 85 | 86 => Sky::Snow,
        95..=99 => Sky::Storm,
        _ => Sky::Cloud,
    }
}

/// The forecast from Open-Meteo's answer.
pub fn parse_forecast(json: &str, place: &str, now: chrono::NaiveDate) -> Option<Weather> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let cur = v.get("current")?;
    let daily = v.get("daily")?;
    let arr = |k: &str| daily.get(k).and_then(|a| a.as_array()).cloned().unwrap_or_default();
    // "Today" is the day where the forecast is, not where the clock is.
    let now = cur
        .get("time")
        .and_then(|t| t.as_str())
        .and_then(|t| chrono::NaiveDate::parse_from_str(t.get(..10)?, "%Y-%m-%d").ok())
        .unwrap_or(now);
    let (times, codes, his, los) = (arr("time"), arr("weather_code"), arr("temperature_2m_max"), arr("temperature_2m_min"));
    let mut days = Vec::new();
    for i in 0..times.len().min(codes.len()).min(his.len()).min(los.len()).min(3) {
        let date = chrono::NaiveDate::parse_from_str(times[i].as_str().unwrap_or(""), "%Y-%m-%d").ok();
        let name = match date {
            Some(d) if d == now => "Today".to_string(),
            Some(d) => d.format("%a").to_string(),
            None => String::new(),
        };
        days.push(Day {
            name,
            code: codes[i].as_u64().unwrap_or(3) as u8,
            hi: his[i].as_f64().unwrap_or(0.0) as f32,
            lo: los[i].as_f64().unwrap_or(0.0) as f32,
        });
    }
    Some(Weather {
        place: place.to_string(),
        temp: cur.get("temperature_2m")?.as_f64()? as f32,
        code: cur.get("weather_code").and_then(|c| c.as_u64()).unwrap_or(3) as u8,
        days,
        at: chrono::Utc::now().timestamp(),
        asked: String::new(),
        day: cur.get("is_day").and_then(|d| d.as_u64()).map(|d| d != 0).unwrap_or(true),
    })
}

/// (latitude, longitude, name) of a place typed in Settings, or of this
/// computer's internet connection when it is empty.
fn locate(place: &str) -> Option<(f64, f64, String)> {
    if !place.trim().is_empty() {
        let json = fetch(&format!("https://geocoding-api.open-meteo.com/v1/search?count=1&name={}", url_encode(place.trim())))?;
        let v: serde_json::Value = serde_json::from_str(&json).ok()?;
        let r = v.get("results")?.get(0)?;
        return Some((r.get("latitude")?.as_f64()?, r.get("longitude")?.as_f64()?, r.get("name")?.as_str()?.to_string()));
    }
    let json = fetch("https://ipwho.is/")?;
    let v: serde_json::Value = serde_json::from_str(&json).ok()?;
    Some((v.get("latitude")?.as_f64()?, v.get("longitude")?.as_f64()?, v.get("city").and_then(|c| c.as_str()).unwrap_or("").to_string()))
}

fn weather_cache() -> PathBuf {
    cache_dir().join("weather.json")
}

/// The last forecast saved, shown at once while a new one is fetched.
pub fn cached_weather() -> Option<Weather> {
    serde_json::from_str(&std::fs::read_to_string(weather_cache()).ok()?).ok()
}

/// Fetch the forecast (blocking: call it on a thread).
/// With `may_locate` false, nothing is looked up from the connection: a town
/// typed in Settings is needed.
pub fn fetch_weather(place: &str, may_locate: bool) -> Option<Weather> {
    if place.trim().is_empty() && !may_locate {
        return None;
    }
    let (lat, lon, name) = locate(place)?;
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.3}&longitude={lon:.3}&current=temperature_2m,weather_code,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=3"
    );
    let mut w = parse_forecast(&fetch(&url)?, &name, chrono::Local::now().date_naive())?;
    w.asked = place.to_string();
    let _ = std::fs::create_dir_all(cache_dir());
    let _ = std::fs::write(weather_cache(), serde_json::to_string(&w).unwrap_or_default());
    Some(w)
}

// ---------------------------------------------------------------- lyrics

/// Lines of an LRC file: (seconds, text), in order.
pub fn parse_lrc(lrc: &str) -> Vec<(f32, String)> {
    let mut out = Vec::new();
    for line in lrc.lines() {
        let mut rest = line.trim();
        let mut stamps = Vec::new();
        while let Some(r) = rest.strip_prefix('[') {
            let Some(end) = r.find(']') else { break };
            let tag = &r[..end];
            if let Some((m, s)) = tag.split_once(':') {
                if let (Ok(m), Ok(s)) = (m.parse::<f32>(), s.parse::<f32>()) {
                    stamps.push(m * 60.0 + s);
                }
            }
            rest = r[end + 1..].trim_start();
        }
        for t in stamps {
            out.push((t, rest.trim().to_string()));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The line being sung at `pos` seconds.
pub fn current_line(lines: &[(f32, String)], pos: f32) -> Option<usize> {
    let i = lines.partition_point(|(t, _)| *t <= pos + 0.2);
    i.checked_sub(1)
}

/// What LRCLIB answers for a URL: Err if it could not be reached (try again
/// later), Ok(None) if it has nothing.
fn ask_lrclib(url: &str) -> Result<Option<serde_json::Value>, ()> {
    let out = Command::new("curl")
        .args(["-sSL", "--max-time", "12", "-A", "advina-desktop (https://github.com/knsumed/advina)", "-w", "\n%{http_code}", url])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| ())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, code) = text.rsplit_once('\n').ok_or(())?;
    match code.trim() {
        "200" => Ok(serde_json::from_str(body).ok()),
        "404" | "400" => Ok(None),
        _ => Err(()),
    }
}

/// Words in brackets that are not part of a song's name: video labels,
/// re-upload effects (bass boosted, slowed, nightcore...) and "lyrics" in
/// several languages.
const NOISE: &[&str] = &[
    "official", "video", "audio", "lyric", "lyrics", "paroles", "clip", "visualizer", "visualiser", "remaster", "hd", "4k", "hq", "mv", "m/v",
    "explicit", "music video", "color coded", "prod", "officiel", "version", "edit", "live", "bass", "boosted", "slowed", "reverb", "sped",
    "speed up", "nightcore", "daycore", "8d", "remix", "tiktok", "extended", "karaoke", "instrumental", "cover", "loop", "hour", "letra",
    "testo", "lirik", "legendado", "tradução", "traducción", "subtitulado", "vietsub", "engsub", "eng sub", "romanized", "가사", "歌詞",
    "歌词", "lyric video", "full song", "audio only", "visual", "performance",
];

fn has_noise(low: &str) -> bool {
    NOISE.iter().any(|w| if w.contains(' ') { low.contains(w) } else { low.split(|c: char| !c.is_alphanumeric() && c != '/').any(|t| t.starts_with(w)) })
}

/// Every word is a label ("Slowed + Reverb", "Official Music Video"), so
/// "Video Killed the Radio Star" stays.
fn only_noise(low: &str) -> bool {
    let words: Vec<&str> = low.split(|c: char| c.is_whitespace() || "+&,()[]".contains(c)).filter(|w| !w.is_empty()).collect();
    !words.is_empty()
        && words.iter().all(|w| w.chars().all(|c| c.is_ascii_digit()) || ["and", "x", "with", "the", "song", "music", "full", "ultra", "extra", "super", "version"].contains(w) || has_noise(w))
}

/// A title without "(Official Video)", "[Lyrics]", "ft. …" and the like.
pub fn clean_title(title: &str) -> String {
    // Emoji and decorations (♪, 🔥, ★) are never part of the name.
    let title: String = title.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace() || "'’&-–.,!?:/()[]{}【】「」『』|+#$%\"".contains(*c)).collect();
    let mut out = String::new();
    let mut rest = title.as_str();
    // Drop bracketed parts that are noise (or a featuring).
    while let Some(i) = rest.find(['(', '[', '{', '【']) {
        out.push_str(&rest[..i]);
        let close = match rest[i..].chars().next() {
            Some('(') => ')',
            Some('[') => ']',
            Some('{') => '}',
            _ => '】',
        };
        let inner_start = i + rest[i..].chars().next().map(char::len_utf8).unwrap_or(1);
        match rest[inner_start..].find(close) {
            Some(j) => {
                let inner = &rest[inner_start..inner_start + j];
                let low = inner.to_lowercase();
                let noise = low.starts_with("feat") || low.starts_with("ft") || low.starts_with("with ") || has_noise(&low);
                if !noise {
                    out.push_str(&rest[i..inner_start + j + close.len_utf8()]);
                }
                rest = &rest[inner_start + j + close.len_utf8()..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    // "Song | Official Video", "Song - Slowed + Reverb": drop parts that
    // are only noise (never the first one).
    for sep in [" | ", " - ", " – ", " // ", " ~ "] {
        let parts: Vec<&str> = out.split(sep).collect();
        if parts.len() > 1 {
            let mut kept = vec![parts[0]];
            kept.extend(parts[1..].iter().filter(|p| !only_noise(&p.to_lowercase())));
            out = kept.join(sep);
        }
    }
    // "Song ft. Someone", "Song feat. Someone".
    let low = out.to_lowercase();
    for cut in [" feat. ", " feat ", " ft. ", " ft ", " featuring "] {
        if let Some(i) = low.find(cut) {
            out.truncate(i);
            break;
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(|c: char| c == '-' || c == '|' || c.is_whitespace()).to_string()
}

/// The main artist: the first of several, without "VEVO" or " - Topic".
pub fn main_artist(artist: &str) -> String {
    let mut a = artist.trim().to_string();
    for suffix in [" - Topic", "VEVO", " Official", " official"] {
        if let Some(x) = a.strip_suffix(suffix) {
            a = x.trim().to_string();
        }
    }
    let low = a.to_lowercase();
    let mut cut = a.len();
    for sep in [", ", " & ", " x ", " feat. ", " feat ", " ft. ", " ft ", "; ", " / ", " and "] {
        if let Some(i) = low.find(sep) {
            cut = cut.min(i);
        }
    }
    a[..cut].trim().to_string()
}

/// (title, artist) pairs to look for, best guess first.
pub fn lyric_guesses(title: &str, artist: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |t: String, a: String| {
        if !t.is_empty() && !out.iter().any(|(t2, a2)| t2.to_lowercase() == t.to_lowercase() && a2.to_lowercase() == a.to_lowercase()) {
            out.push((t, a));
        }
    };
    let clean = clean_title(title);
    let artist_main = main_artist(artist);
    // Asian videos: YOASOBI「アイドル」, IVE 'I AM' MV.
    for (open, close) in [("「", "」"), ("『", "』"), ("【", "】"), ("'", "'"), ("‘", "’"), ("\"", "\""), ("“", "”")] {
        if let Some((left, rest)) = clean.split_once(open) {
            if let Some((inner, _)) = rest.split_once(close) {
                let left = left.trim();
                let inner = inner.trim();
                if !inner.is_empty() && !left.is_empty() {
                    let who = main_artist(left.split_whitespace().next().unwrap_or(left));
                    // "晴天 Sunny Day": the name in its own script, then the translation.
                    let first = inner.split_whitespace().next().unwrap_or(inner);
                    let mixed = !first.is_ascii() && inner.chars().any(|c| c.is_ascii_alphabetic());
                    if mixed {
                        add(first.to_string(), who.clone());
                    }
                    add(inner.to_string(), who);
                    add(inner.to_string(), artist_main.clone());
                }
            }
        }
    }
    // Videos are often called "Artist - Song", with a channel as artist
    // ("ChillParadies Records"): that reading comes first.
    if let Some((left, right)) = clean.split_once(" - ").or_else(|| clean.split_once(" – ")).or_else(|| clean.split_once(" | ")) {
        let (left, right) = (left.trim(), clean_title(right));
        add(right.clone(), main_artist(left));
        add(clean.clone(), artist_main.clone());
        add(right, artist_main.clone());
    } else {
        add(clean.clone(), artist_main.clone());
    }
    add(title.trim().to_string(), artist.trim().to_string());
    out
}

/// Re-uploads played faster or slower than the record (the lyrics are
/// stretched to match).
pub fn is_speed_variant(title: &str) -> bool {
    let low = title.to_lowercase();
    ["slowed", "sped up", "speed up", "sped-up", "nightcore", "daycore"].iter().any(|w| low.contains(w))
}

/// Lyrics found somewhere, with the length of the recording they follow.
struct Found {
    lines: Vec<(f32, String)>,
    duration: f32,
}

impl Found {
    fn synced(&self) -> bool {
        self.lines.iter().any(|(t, _)| *t > 0.0)
    }
}

fn pick_lyrics(v: &serde_json::Value) -> Option<Found> {
    let duration = v.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0) as f32;
    if let Some(s) = v.get("syncedLyrics").and_then(|s| s.as_str()).filter(|s| !s.trim().is_empty()) {
        let l = parse_lrc(s);
        if !l.is_empty() {
            return Some(Found { lines: l, duration });
        }
    }
    let plain = v.get("plainLyrics").and_then(|s| s.as_str()).filter(|s| !s.trim().is_empty())?;
    Some(Found { lines: plain.lines().map(|l| (0.0, l.to_string())).collect(), duration })
}

/// The best of LRCLIB's search results: synced first, then the closest
/// length (`length` 0: any length).
fn best_result(results: &serde_json::Value, length: f32) -> Option<Found> {
    let list = results.as_array()?;
    let score = |v: &serde_json::Value| {
        let synced = v.get("syncedLyrics").and_then(|s| s.as_str()).is_some_and(|s| !s.trim().is_empty());
        let has = synced || v.get("plainLyrics").and_then(|s| s.as_str()).is_some_and(|s| !s.trim().is_empty());
        let d = v.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0) as f32;
        let off = if length > 0.0 && d > 0.0 { (d - length).abs() } else { 0.0 };
        // Wrong length by more than 20 s: probably another recording.
        (has, synced && off < 20.0, -(off.min(600.0) as i32))
    };
    list.iter().filter(|v| score(v).0).max_by_key(|v| score(v)).and_then(pick_lyrics)
}

/// GET a URL as JSON: Err if it could not be reached.
fn get_json(url: &str) -> Result<Option<serde_json::Value>, ()> {
    let out = Command::new("curl")
        .args(["-sSL", "--max-time", "12", "-A", "Mozilla/5.0 (X11; Linux x86_64) advina-desktop", url])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| ())?;
    if !out.status.success() {
        return Err(());
    }
    Ok(serde_json::from_slice(&out.stdout).ok())
}

/// Lowercase letters and digits only, to compare names across scripts.
fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Credits that some sources put in the lyrics (作词 : ..., Composer : ...).
fn is_credit(line: &str) -> bool {
    let low = line.to_lowercase();
    (low.contains(':') || low.contains('：'))
        && ["作词", "作曲", "编曲", "制作", "混音", "母带", "和声", "吉他", "贝斯", "鼓", "录音", "监制", "出品", "lyricist", "lyrics by", "composer", "composed", "arrange", "producer", "produced", "mix", "master", "written by", "vocal"]
            .iter()
            .any(|w| low.contains(w))
}

/// NetEase Cloud Music: many Asian, Latin and remixed songs LRCLIB lacks.
fn ask_netease(title: &str, artist: &str, length: f32) -> Result<Option<Found>, ()> {
    let q = format!("{artist} {title}");
    let url = format!("https://music.163.com/api/search/get?s={}&type=1&limit=8", url_encode(q.trim()));
    let Some(v) = get_json(&url)? else { return Ok(None) };
    let Some(songs) = v.pointer("/result/songs").and_then(|s| s.as_array()) else { return Ok(None) };
    let (want_t, want_a) = (squash(title), squash(artist));
    let mut best: Option<(i32, u64, f32)> = None;
    for s in songs {
        let Some(id) = s.get("id").and_then(|i| i.as_u64()) else { continue };
        let name = squash(s.get("name").and_then(|n| n.as_str()).unwrap_or(""));
        let artists: Vec<String> = s.get("artists").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.get("name")?.as_str().map(squash)).collect()).unwrap_or_default();
        let d = s.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0) as f32 / 1000.0;
        let title_ok = !name.is_empty() && (name == want_t || name.contains(&want_t) || want_t.contains(&name));
        if !title_ok {
            continue;
        }
        let artist_ok = want_a.is_empty() || artists.iter().any(|a| !a.is_empty() && (want_a.contains(a.as_str()) || a.contains(&want_a)));
        let off = if length > 0.0 && d > 0.0 { (d - length).abs() } else { 0.0 };
        let score = (artist_ok as i32) * 1000 + (name == want_t) as i32 * 100 - off.min(99.0) as i32;
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, id, d));
        }
    }
    let Some((score, id, duration)) = best else { return Ok(None) };
    // Neither the artist nor a close length: too likely another song.
    if score < 1000 && !(length > 0.0 && score > 100 - 10) {
        return Ok(None);
    }
    let Some(v) = get_json(&format!("https://music.163.com/api/song/lyric?id={id}&lv=1&kv=1&tv=-1"))? else { return Ok(None) };
    let lrc = v.pointer("/lrc/lyric").and_then(|l| l.as_str()).unwrap_or("");
    let lines: Vec<(f32, String)> = parse_lrc(lrc).into_iter().filter(|(_, l)| !l.trim().is_empty() && !is_credit(l)).collect();
    if lines.len() < 3 || lines.iter().all(|(_, l)| l.contains("纯音乐")) {
        return Ok(None);
    }
    Ok(Some(Found { lines, duration }))
}

/// Lyrics for a song, synced when a source has them (blocking). Plain
/// lyrics come back with every line at time 0. `Some(empty)`: none to be
/// found; `None`: no source could be reached, try again later.
///
/// Sources: LRCLIB (exact length, then search), then NetEase. Slowed,
/// sped-up and nightcore uploads match by name and get their timing
/// stretched to the upload's length.
pub fn fetch_lyrics(title: &str, artist: &str, length: f32) -> Option<Vec<(f32, String)>> {
    let variant = is_speed_variant(title);
    // A slowed upload is longer than the record: don't match on length.
    let want = if variant { 0.0 } else { length };
    let finish = |f: Found| -> Vec<(f32, String)> {
        let k = if variant && length > 0.0 && f.duration > 0.0 { length / f.duration } else { 1.0 };
        if (0.5..2.0).contains(&k) && (k - 1.0).abs() > 0.02 {
            f.lines.into_iter().map(|(t, l)| (t * k, l)).collect()
        } else {
            f.lines
        }
    };
    let guesses = lyric_guesses(title, artist);
    let mut reached = false;
    let mut found_plain: Option<Found> = None;
    let mut keep = |r: Result<Option<Found>, ()>| -> Option<Found> {
        let f = r.ok()?;
        reached = true;
        let f = f?;
        if f.synced() {
            return Some(f);
        }
        found_plain.get_or_insert(f);
        None
    };
    let lrclib = |url: String, length: f32, exact: bool| -> Result<Option<Found>, ()> {
        ask_lrclib(&url).map(|v| v.and_then(|v| if exact { pick_lyrics(&v) } else { best_result(&v, length) }))
    };
    for (t, a) in guesses.iter().take(3) {
        // The exact song (LRCLIB allows a couple of seconds off).
        if want > 0.0 && !a.is_empty() {
            let url = format!("https://lrclib.net/api/get?track_name={}&artist_name={}&duration={}", url_encode(t), url_encode(a), want.round() as u32);
            if let Some(f) = keep(lrclib(url, want, true)) {
                return Some(finish(f));
            }
        }
        // Any recording of it.
        let url = if a.is_empty() {
            format!("https://lrclib.net/api/search?track_name={}", url_encode(t))
        } else {
            format!("https://lrclib.net/api/search?track_name={}&artist_name={}", url_encode(t), url_encode(a))
        };
        if let Some(f) = keep(lrclib(url, want, false)) {
            return Some(finish(f));
        }
    }
    // Free words, as typed in a search box.
    for (t, a) in guesses.iter().take(2) {
        let url = format!("https://lrclib.net/api/search?q={}", url_encode(format!("{a} {t}").trim()));
        if let Some(f) = keep(lrclib(url, want, false)) {
            return Some(finish(f));
        }
    }
    // NetEase: other languages, remixes, re-uploads.
    for (t, a) in guesses.iter().take(3) {
        if let Some(f) = keep(ask_netease(t, a, want)) {
            return Some(finish(f));
        }
    }
    if let Some(f) = found_plain {
        return Some(f.lines);
    }
    reached.then(Vec::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_and_memory() {
        let a = parse_cpu("cpu  100 0 100 800 0 0 0 0 0 0\ncpu0 1 2 3 4").unwrap();
        let b = parse_cpu("cpu  150 0 150 900 0 0 0 0 0 0\n").unwrap();
        assert_eq!(a, (200, 1000));
        assert_eq!(cpu_percent(a, b), 50);
        let mem = "MemTotal:       16000000 kB\nMemFree:  1 kB\nMemAvailable:   12000000 kB\n";
        assert_eq!(parse_mem(mem), Some(25));
    }

    #[test]
    fn song_names_are_cleaned() {
        assert_eq!(clean_title("Alors on danse (Official Video)"), "Alors on danse");
        assert_eq!(clean_title("Blinding Lights [Lyrics] (feat. X)"), "Blinding Lights");
        assert_eq!(clean_title("Song ft. Someone"), "Song");
        assert_eq!(clean_title("Love Story (Taylor's Version)"), "Love Story");
        assert_eq!(clean_title("Hello (Remastered 2011) | HD"), "Hello");
        assert_eq!(clean_title("Ma chanson (Clip officiel)"), "Ma chanson");
        assert_eq!(main_artist("StromaeVEVO"), "Stromae");
        assert_eq!(main_artist("Daft Punk - Topic"), "Daft Punk");
        assert_eq!(main_artist("Dua Lipa, DaBaby"), "Dua Lipa");
        let g = lyric_guesses("Stromae - Alors on danse (Official Video)", "StromaeVEVO");
        assert_eq!(g[0], ("Alors on danse".to_string(), "Stromae".to_string()));
        let g = lyric_guesses("Bohemian Rhapsody", "Queen");
        assert_eq!(g[0], ("Bohemian Rhapsody".to_string(), "Queen".to_string()));
    }

    #[test]
    fn hard_titles_are_cleaned() {
        assert_eq!(clean_title("Song (Bass Boosted)"), "Song");
        assert_eq!(clean_title("Song - Slowed + Reverb"), "Song");
        assert_eq!(clean_title("Song [Sped Up] 🔥"), "Song");
        assert_eq!(clean_title("♪ Song (Nightcore) ♪"), "Song");
        assert_eq!(clean_title("Canción (Letra/Lyrics)"), "Canción");
        assert_eq!(clean_title("The Buggles - Video Killed the Radio Star"), "The Buggles - Video Killed the Radio Star");
        let g = lyric_guesses("Lost Frequencies - Are You With Me (Lyrics)", "ChillParadies Records");
        assert_eq!(g[0], ("Are You With Me".to_string(), "Lost Frequencies".to_string()));
        let g = lyric_guesses("YOASOBI「アイドル」Official Music Video", "Ayase / YOASOBI");
        assert_eq!(g[0], ("アイドル".to_string(), "YOASOBI".to_string()));
        assert!(is_speed_variant("Song (slowed + reverb)"));
        assert!(!is_speed_variant("Song (Bass Boosted)"));
        assert!(is_credit("作词 : 某人"));
        assert!(!is_credit("I wanna dance by the water"));
    }

    #[test]
    fn lrc_lines_in_order() {
        let l = parse_lrc("[ar:Someone]\n[00:12.50]Second\n[00:01.00][00:30.00]First and again\n\n[00:20.00]");
        assert_eq!(l[0], (1.0, "First and again".into()));
        assert_eq!(l[1], (12.5, "Second".into()));
        assert_eq!(l.len(), 4);
        assert_eq!(current_line(&l, 0.5), None);
        assert_eq!(current_line(&l, 13.0), Some(1));
        assert_eq!(current_line(&l, 99.0), Some(3));
    }

    #[test]
    fn forecast_is_read() {
        let json = r#"{"current":{"time":"2026-12-19T10:00","temperature_2m":18.6,"weather_code":61},
            "daily":{"time":["2026-12-19","2026-12-20","2026-12-21"],"weather_code":[61,0,3],
            "temperature_2m_max":[21.0,23.2,22.9],"temperature_2m_min":[13.0,9.4,10.0]}}"#;
        let w = parse_forecast(json, "Lyon", chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap()).unwrap();
        assert_eq!(w.temp, 18.6);
        assert_eq!(w.days.len(), 3);
        assert_eq!(w.days[0].name, "Today");
        assert_eq!(w.days[1].name, "Sun");
        assert_eq!(describe(w.code), "Light rain");
        assert_eq!(sky(w.days[1].code), Sky::Sun);
    }

    #[test]
    fn urls_are_encoded() {
        assert_eq!(url_encode("Saint-Étienne & co"), "Saint-%C3%89tienne%20%26%20co");
    }
}

#[cfg(test)]
mod online {
    /// Needs the network: cargo test lyrics_online -- --ignored
    #[test]
    #[ignore]
    fn lyrics_online() {
        for (t, a, len) in [
            ("Stromae - Alors on danse (Official Video)", "StromaeVEVO", 208.0),
            ("Bohemian Rhapsody - Remastered 2011", "Queen", 355.0),
            ("Levitating (feat. DaBaby)", "Dua Lipa, DaBaby", 203.0),
            ("Angèle - Balance ton quoi [Clip Officiel]", "Angèle", 190.0),
            ("Get Lucky (Radio Edit) [feat. Pharrell Williams and Nile Rodgers]", "Daft Punk - Topic", 248.0),
            ("Lost Frequencies - Are You With Me (Lyrics)", "ChillParadies Records", 139.0),
            ("YOASOBI「アイドル」Official Music Video", "Ayase / YOASOBI", 213.0),
            ("Bad Bunny - Tití Me Preguntó (Letra/Lyrics)", "Latin Hits", 243.0),
            ("Sia - Unstoppable (Bass Boosted)", "Bass Nation", 217.0),
            ("Lana Del Rey - Summertime Sadness (slowed + reverb)", "slowed vibes", 320.0),
            ("NewJeans (뉴진스) 'Ditto' Official MV", "HYBE LABELS", 186.0),
            ("周杰伦 Jay Chou【晴天 Sunny Day】Official MV", "杰威尔音乐 JVR Music", 270.0),
        ] {
            let l = super::fetch_lyrics(t, a, len);
            let synced = l.as_ref().is_some_and(|l| l.iter().any(|(t, _)| *t > 0.0));
            println!("{t} / {a}: {:?} lines, synced {synced}", l.as_ref().map(|l| l.len()));
            assert!(l.is_some_and(|l| !l.is_empty()), "{t}");
        }
    }
}
