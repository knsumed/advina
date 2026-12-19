//! The bar's update button: opens a terminal that updates the whole system
//! with the distro's own package manager, then the Flatpak apps.

/// The package managers we know, in the order they are tried, with the
/// line that updates everything.
const MANAGERS: [(&str, &str); 10] = [
    ("pacman", "sudo pacman -Syu"),
    ("apt", "sudo apt update && sudo apt full-upgrade"),
    ("dnf", "sudo dnf upgrade --refresh"),
    ("zypper", "sudo zypper refresh && sudo zypper dup"),
    ("emerge", "sudo emerge --sync && sudo emerge -avuDN @world"),
    ("xbps-install", "sudo xbps-install -Su"),
    ("apk", "sudo apk upgrade -U"),
    ("eopkg", "sudo eopkg upgrade"),
    ("swupd", "sudo swupd update"),
    ("nixos-rebuild", "sudo nixos-rebuild switch --upgrade"),
];

fn has(cmd: &str) -> bool {
    // Debian's "pacman" game is on PATH too: only Arch has pacman.conf.
    if cmd == "pacman" && !std::path::Path::new("/etc/pacman.conf").exists() {
        return false;
    }
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file()))
        .unwrap_or(false)
}

/// The shell script the terminal runs, for the commands found by `has`.
pub fn script(has: impl Fn(&str) -> bool) -> String {
    let mut s = String::from("set -o pipefail 2>/dev/null\n");
    match MANAGERS.iter().find(|(cmd, _)| has(cmd)) {
        Some((cmd, line)) => {
            s.push_str(&format!("printf '\\033[1m== System ({cmd}) ==\\033[0m\\n'\n{line}\n"));
        }
        None => s.push_str("echo 'No known package manager found.'\n"),
    }
    if has("flatpak") {
        s.push_str("printf '\\n\\033[1m== Flatpak apps ==\\033[0m\\n'\nflatpak update\n");
    }
    s.push_str("printf '\\n\\033[1mDone.\\033[0m Press Enter to close.'\nread -r _\n");
    s
}

/// `advina update`: the update script in a terminal.
pub fn run() {
    let script = script(has);
    crate::sys::spawn("sh", &["-c", "exec ${ADVINA_TERMINAL:-advina terminal} -e bash -c \"$1\"", "sh", &script]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_distro_manager_then_flatpak() {
        let s = script(|c| c == "pacman" || c == "flatpak");
        assert!(s.contains("sudo pacman -Syu"));
        assert!(s.contains("flatpak update"));
        assert!(!s.contains("apt"));
        let s = script(|c| c == "apt");
        assert!(s.contains("sudo apt update && sudo apt full-upgrade"));
        assert!(!s.contains("flatpak update"));
        let s = script(|c| c == "emerge");
        assert!(s.contains("@world"));
        assert!(script(|_| false).contains("No known package manager"));
    }
}
