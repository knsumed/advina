#!/usr/bin/env bash
# advina installer.
#
#   curl -fsSL https://raw.githubusercontent.com/knsumed/advina/main/install.sh | bash
# or
#   git clone https://github.com/knsumed/advina && cd advina && ./install.sh
#
# Options (environment variables):
#   ADVINA_KEYD=1          tap Super alone to open search (installs keyd, system-wide)
#   ADVINA_KEEP_NIRI=1     do not touch ~/.config/niri/config.kdl
#   ADVINA_NO_PACKAGES=1   skip the package manager step
#   ADVINA_BRANCH=main     branch to install from
set -euo pipefail

REPO_URL="https://github.com/knsumed/advina"
BRANCH="${ADVINA_BRANCH:-main}"
SRC_DIR="$HOME/.local/src/advina"
BIN_DIR="$HOME/.local/bin"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}"
FONT_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/fonts"
MIN_RUST="1.88"

bold() { printf '\033[1m%s\033[0m\n' "$*"; }
step() { printf '\n\033[38;2;233;184;150m==>\033[0m \033[1m%s\033[0m\n' "$*"; }
warn() { printf '\033[33mwarning:\033[0m %s\n' "$*" >&2; }
die() { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

if [ "$(id -u)" -eq 0 ] && [ "${ADVINA_ALLOW_ROOT:-0}" != "1" ]; then
    die "run this as your normal user, not root (it asks for sudo when needed)"
fi
SUDO="sudo"

# ---------------------------------------------------------------- packages

detect_distro() {
    [ -r /etc/os-release ] || { echo unknown; return; }
    . /etc/os-release
    case " ${ID:-} ${ID_LIKE:-} " in
        *" arch "*) echo arch ;;
        *" fedora "*) echo fedora ;;
        *" debian "* | *" ubuntu "*) echo debian ;;
        *) echo unknown ;;
    esac
}

# Install what is required; try optional packages one by one and only warn.
install_packages() {
    local distro="$1"
    case "$distro" in
        arch)
            $SUDO pacman -S --needed --noconfirm base-devel git curl pkgconf wayland libxkbcommon
            for p in niri pipewire wireplumber brightnessctl networkmanager bluez bluez-utils playerctl \
                     power-profiles-daemon wlsunset cliphist wl-clipboard swaylock swayidle foot xdg-utils; do
                $SUDO pacman -S --needed --noconfirm "$p" || warn "could not install $p"
            done
            ;;
        fedora)
            $SUDO dnf install -y gcc git curl pkgconf-pkg-config wayland-devel libxkbcommon-devel
            for p in niri pipewire wireplumber brightnessctl NetworkManager bluez playerctl \
                     power-profiles-daemon wlsunset cliphist wl-clipboard swaylock swayidle foot xdg-utils; do
                $SUDO dnf install -y "$p" || warn "could not install $p"
            done
            ;;
        debian)
            $SUDO apt-get update
            $SUDO apt-get install -y build-essential git curl pkg-config libwayland-dev libxkbcommon-dev
            for p in niri pipewire wireplumber brightnessctl network-manager bluez playerctl \
                     power-profiles-daemon wlsunset cliphist wl-clipboard swaylock swayidle foot xdg-utils; do
                $SUDO apt-get install -y "$p" || warn "could not install $p"
            done
            ;;
        *)
            warn "unknown distribution: install niri, rust, pipewire, brightnessctl, NetworkManager,"
            warn "bluez, playerctl, power-profiles-daemon, wlsunset, cliphist, wl-clipboard yourself."
            ;;
    esac
}

version_ge() { [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n1)" = "$2" ]; }

ensure_rust() {
    [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
    if command -v cargo >/dev/null; then
        local v
        v="$(rustc --version | awk '{print $2}')"
        if version_ge "$v" "$MIN_RUST"; then
            return
        fi
        if command -v rustup >/dev/null; then
            rustup update stable
            return
        fi
        warn "Rust $v is too old (need $MIN_RUST); installing a newer one with rustup in ~/.cargo"
    fi
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    . "$HOME/.cargo/env"
}

# ---------------------------------------------------------------- source

find_source() {
    # Running from a checkout? Use it as is.
    local here
    here="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd || true)"
    if [ -n "$here" ] && [ -f "$here/Cargo.toml" ] && grep -q '^name = "advina"' "$here/Cargo.toml"; then
        SRC_DIR="$here"
        return
    fi
    # Otherwise (curl | bash) clone or update ~/.local/src/advina.
    if [ -d "$SRC_DIR/.git" ]; then
        git -C "$SRC_DIR" fetch --depth 1 origin "$BRANCH"
        git -C "$SRC_DIR" checkout -q "$BRANCH"
        git -C "$SRC_DIR" reset -q --hard "origin/$BRANCH"
    else
        mkdir -p "$(dirname "$SRC_DIR")"
        git clone --depth 1 --branch "$BRANCH" "$REPO_URL" "$SRC_DIR"
    fi
}

# ---------------------------------------------------------------- config

install_font() {
    if fc-list 2>/dev/null | grep -qi "Outfit"; then
        return
    fi
    mkdir -p "$FONT_DIR"
    if curl -fsSL -o "$FONT_DIR/Outfit.ttf" \
        "https://github.com/google/fonts/raw/main/ofl/outfit/Outfit%5Bwght%5D.ttf"; then
        fc-cache -f "$FONT_DIR" >/dev/null 2>&1 || true
    else
        warn "could not download the Outfit font; the default font will be used"
    fi
}

install_niri_config() {
    local dest="$CONFIG_DIR/niri/config.kdl"
    mkdir -p "$CONFIG_DIR/niri"
    if [ "${ADVINA_KEEP_NIRI:-0}" = "1" ]; then
        bold "Keeping your niri config. Add this line to it to start the shell:"
        echo '    spawn-at-startup "advina" "bar"'
        return
    fi
    # Login managers often start the session without ~/.local/bin in PATH,
    # so point niri at the binary directly.
    local tmp
    tmp="$(mktemp)"
    sed "s|\"advina\"|\"$BIN_DIR/advina\"|g" "$SRC_DIR/assets/niri/config.kdl" >"$tmp"
    if [ -f "$dest" ] && ! cmp -s "$dest" "$tmp"; then
        local backup
        backup="$dest.bak-$(date +%Y%m%d-%H%M%S)"
        cp "$dest" "$backup"
        echo "Saved your old niri config to $backup"
    fi
    mv "$tmp" "$dest"
    if command -v niri >/dev/null; then
        niri validate -c "$dest" || warn "niri says the config has a problem (see above)"
    fi
}

install_advina_config() {
    local dest="$CONFIG_DIR/advina/config.toml"
    mkdir -p "$CONFIG_DIR/advina"
    [ -f "$dest" ] && return
    cat >"$dest" <<'EOF'
# advina settings. Changes apply the next time a panel opens
# (restart the bar with: pkill -f "advina bar"; advina bar &).

# peach, sky, mint, lilac, rose or butter
accent = "peach"
# brown, slate, forest, plum, wine or graphite
background = "brown"
font = "Outfit"
clock_24h = true
EOF
}

install_keyd() {
    [ "${ADVINA_KEYD:-0}" = "1" ] || return 0
    if ! command -v keyd >/dev/null; then
        case "$1" in
            arch) $SUDO pacman -S --needed --noconfirm keyd || true ;;
            debian) $SUDO apt-get install -y keyd || true ;;
        esac
    fi
    if ! command -v keyd >/dev/null; then
        warn "keyd is not available here; Super+Space still opens the search bar"
        return
    fi
    $SUDO mkdir -p /etc/keyd
    $SUDO cp "$SRC_DIR/assets/keyd.conf" /etc/keyd/default.conf
    $SUDO systemctl enable --now keyd || true
    $SUDO keyd reload 2>/dev/null || true
}

# ---------------------------------------------------------------- main

main() {
    bold "advina installer"
    local distro
    distro="$(detect_distro)"
    echo "Distribution: $distro"

    if [ "${ADVINA_NO_PACKAGES:-0}" != "1" ]; then
        command -v sudo >/dev/null || die "sudo is needed to install packages (or set ADVINA_NO_PACKAGES=1)"
        step "Installing packages"
        install_packages "$distro"
    fi

    step "Checking Rust"
    ensure_rust

    step "Getting the source"
    command -v git >/dev/null || die "git is missing"
    find_source
    echo "Source: $SRC_DIR"

    step "Building (this takes a few minutes the first time)"
    (cd "$SRC_DIR" && cargo build --release --locked)
    mkdir -p "$BIN_DIR"
    install -m 755 "$SRC_DIR/target/release/advina" "$BIN_DIR/advina"
    echo "Installed $BIN_DIR/advina"

    step "Font, settings and niri config"
    install_font
    install_advina_config
    install_niri_config
    install_keyd "$distro"

    if ! command -v niri >/dev/null; then
        warn "niri is not installed. advina needs it: see https://github.com/YaLTeR/niri/wiki/Getting-Started"
    fi
    case ":$PATH:" in
        *":$BIN_DIR:"*) ;;
        *) warn "$BIN_DIR is not in your PATH; add it in ~/.profile so niri finds advina" ;;
    esac

    step "Done"
    echo "Log out, choose \"niri\" on the login screen, and log in."
    echo "Super+Space: search   Super+A: overview   Super+Q: close   Super+1..4: workspaces"
}

main "$@"
