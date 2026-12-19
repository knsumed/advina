//! A small fastfetch look that follows the advina accent colour.
//!
//! `advina fetch` (and `fastfetch` itself, once the config is written) shows a
//! tiny logo and eight lines: distro, kernel, packages, desktop, CPU, GPU, RAM
//! and disk. The config is rewritten whenever the colours change, unless the
//! user replaced it with their own (it then lacks the advina marker).

use crate::theme::{accent_hex, Config};
use std::path::PathBuf;

const MARKER: &str = "// advina: written from the theme colours";

/// The logo: a small "a" in a rounded box. `$1` is the accent.
const LOGO: &str = "$1╭─────╮
$1│ ▄▀▀▄│
$1│ ▄▀▀█│
$1│ ▀▄▄█│
$1╰─────╯
";

fn dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    base.join("fastfetch")
}

/// "#E9B896" as an ANSI truecolour code fastfetch passes through: "38;2;233;184;150".
fn ansi(hex: &str) -> String {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xE9B896);
    format!("38;2;{};{};{}", (v >> 16) & 255, (v >> 8) & 255, v & 255)
}

fn config_text(accent: &str, logo: &str) -> String {
    let c = ansi(accent);
    format!(
        r#"{MARKER}
// Delete this line to keep your own changes.
{{
  "$schema": "https://github.com/fastfetch-cli/fastfetch/raw/dev/doc/json_schema.json",
  "logo": {{
    "type": "file",
    "source": "{logo}",
    "color": {{ "1": "{c}" }},
    "padding": {{ "top": 1, "left": 1, "right": 3 }}
  }},
  "display": {{
    "separator": "  ",
    "color": {{ "keys": "{c}", "title": "{c}" }},
    "key": {{ "width": 8 }}
  }},
  "modules": [
    "break",
    {{ "type": "os", "key": "distro", "format": "{{pretty-name}}" }},
    {{ "type": "kernel", "key": "kernel", "format": "{{release}}" }},
    {{ "type": "packages", "key": "pkg" }},
    {{ "type": "custom", "key": "de", "format": "advina" }},
    {{ "type": "cpu", "key": "cpu", "format": "{{name}}" }},
    {{ "type": "gpu", "key": "gpu", "format": "{{name}}" }},
    {{ "type": "memory", "key": "ram", "format": "{{used}} / {{total}}" }},
    {{ "type": "disk", "key": "disk", "folders": "/", "format": "{{size-used}} / {{size-total}}" }},
    "break"
  ]
}}
"#,
        logo = logo.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

/// Writes the config and logo for the current accent. Leaves a config the
/// user made themselves alone.
pub fn write() {
    let dir = dir();
    let conf = dir.join("config.jsonc");
    if let Ok(old) = std::fs::read_to_string(&conf) {
        if !old.starts_with(MARKER) {
            return;
        }
    }
    let _ = std::fs::create_dir_all(&dir);
    let logo = dir.join("advina-logo.txt");
    let _ = std::fs::write(&logo, LOGO);
    let text = config_text(&accent_hex(&Config::load().accent), &logo.to_string_lossy());
    if std::fs::read_to_string(&conf).ok().as_deref() != Some(text.as_str()) {
        let _ = std::fs::write(conf, text);
    }
}

/// `advina fetch`: refresh the colours, then run fastfetch.
pub fn run(args: &[String]) {
    write();
    let status = std::process::Command::new("fastfetch").args(args).status();
    if status.is_err() {
        eprintln!("fastfetch is not installed");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_from_hex() {
        assert_eq!(ansi("#E9B896"), "38;2;233;184;150");
        assert_eq!(ansi("9CC3E6"), "38;2;156;195;230");
    }

    #[test]
    fn config_has_marker_and_colour() {
        let t = config_text("#9CC3E6", "/x/logo.txt");
        assert!(t.starts_with(MARKER));
        assert!(t.contains(r#""keys": "38;2;156;195;230""#));
        assert!(t.contains(r#""source": "/x/logo.txt""#));
        for k in ["distro", "kernel", "pkg", "\"de\"", "cpu", "gpu", "ram", "disk"] {
            assert!(t.contains(k), "{k}");
        }
    }

    #[test]
    fn logo_lines_line_up() {
        let w: Vec<usize> = LOGO.lines().map(|l| l.trim_start_matches("$1").chars().count()).collect();
        assert!(w.iter().all(|&n| n == w[0]), "{w:?}");
    }
}
