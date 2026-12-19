#!/usr/bin/env bash
# advina installer (builds from source).
#
#   curl -fsSL https://raw.githubusercontent.com/knsumed/advina/main/install.sh | bash
# or
#   git clone https://github.com/knsumed/advina && cd advina && ./install.sh
#
# Options (environment variables):
#   ADVINA_NO_PACKAGES=1   skip the package manager step
#   ADVINA_BRANCH=main     branch to install from
#   ADVINA_PREFIX=/usr/local
set -euo pipefail

REPO_URL="https://github.com/knsumed/advina"
BRANCH="${ADVINA_BRANCH:-main}"
SRC_DIR="$HOME/.local/src/advina"
PREFIX="${ADVINA_PREFIX:-/usr/local}"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}"
MIN_RUST="1.88"

bold() { printf '\033[1m%s\033[0m\n' "$*"; }
step() { printf '\n\033[38;2;233;184;150m==>\033[0m \033[1m%s\033[0m\n' "$*"; }
warn() { printf '\033[33mwarning:\033[0m %s\n' "$*" >&2; }
die() { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

if [ "$(id -u)" -eq 0 ] && [ "${ADVINA_ALLOW_ROOT:-0}" != "1" ]; then
    die "run this as your normal user, not root (it asks for sudo when needed)"
fi
SUDO="sudo"
[ "$(id -u)" -eq 0 ] && SUDO=""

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

# What it takes to build advina, then what the desktop uses at run time
# (those are tried one by one, a missing one only gives a warning).
RUNTIME_ARCH="fastfetch wtype noto-fonts-emoji libpulse xdg-user-dirs polkit-gnome wf-recorder gnome-keyring pipewire pipewire-audio pipewire-pulse wireplumber brightnessctl networkmanager bluez bluez-utils playerctl power-profiles-daemon cliphist wl-clipboard foot xdg-utils adwaita-cursors xdg-desktop-portal-gtk xdg-desktop-portal-wlr xorg-xwayland libnotify flatpak pciutils"
RUNTIME_FEDORA="fastfetch wtype google-noto-color-emoji-fonts pulseaudio-utils xdg-user-dirs mate-polkit wf-recorder gnome-keyring pipewire pipewire-pulseaudio wireplumber brightnessctl NetworkManager bluez playerctl power-profiles-daemon cliphist wl-clipboard foot xdg-utils adwaita-cursor-theme xdg-desktop-portal-gtk xdg-desktop-portal-wlr xorg-x11-server-Xwayland libnotify flatpak pciutils"
RUNTIME_DEBIAN="fastfetch wtype fonts-noto-color-emoji pulseaudio-utils xdg-user-dirs libglib2.0-bin rfkill pkexec mate-polkit wf-recorder gnome-keyring libpam-gnome-keyring pipewire pipewire-pulse libspa-0.2-bluetooth wireplumber brightnessctl network-manager bluez playerctl power-profiles-daemon cliphist wl-clipboard foot xdg-utils adwaita-icon-theme dbus-user-session xdg-desktop-portal-gtk xdg-desktop-portal-wlr xwayland libnotify-bin flatpak pciutils"

install_packages() {
    case "$1" in
        arch)
            $SUDO pacman -S --needed --noconfirm base-devel git curl pkgconf wayland libxkbcommon libinput mesa seatd libdrm systemd-libs
            for p in $RUNTIME_ARCH; do $SUDO pacman -S --needed --noconfirm "$p" >/dev/null || warn "could not install $p"; done
            ;;
        fedora)
            $SUDO dnf install -y gcc make git curl pkgconf-pkg-config wayland-devel libxkbcommon-devel systemd-devel \
                libinput-devel mesa-libgbm-devel libseat-devel libdrm-devel mesa-libEGL-devel
            for p in $RUNTIME_FEDORA; do $SUDO dnf install -y "$p" >/dev/null || warn "could not install $p"; done
            ;;
        debian)
            $SUDO apt-get update
            $SUDO apt-get install -y build-essential git curl pkg-config libwayland-dev libxkbcommon-dev libudev-dev \
                libinput-dev libgbm-dev libseat-dev libdrm-dev libegl-dev libgles-dev
            for p in $RUNTIME_DEBIAN; do $SUDO apt-get install -y "$p" >/dev/null || warn "could not install $p"; done
            ;;
        *)
            warn "unknown distribution: install Rust and the development files for wayland, xkbcommon,"
            warn "libinput, gbm, libseat, libdrm, libudev and EGL yourself."
            ;;
    esac
}

version_ge() { [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n1)" = "$2" ]; }

ensure_rust() {
    [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
    if command -v cargo >/dev/null; then
        local v
        v="$(rustc --version | awk '{print $2}')"
        version_ge "$v" "$MIN_RUST" && return
        if command -v rustup >/dev/null; then rustup update stable; return; fi
        warn "Rust $v is too old (need $MIN_RUST); installing a newer one with rustup in ~/.cargo"
    fi
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    . "$HOME/.cargo/env"
}

# ---------------------------------------------------------------- source

find_source() {
    local here
    here="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd || true)"
    if [ -n "$here" ] && [ -f "$here/Cargo.toml" ] && grep -q '^name = "advina"' "$here/Cargo.toml"; then
        SRC_DIR="$here"
        return
    fi
    if [ -d "$SRC_DIR/.git" ]; then
        git -C "$SRC_DIR" fetch --depth 1 origin "$BRANCH"
        git -C "$SRC_DIR" checkout -q "$BRANCH"
        git -C "$SRC_DIR" reset -q --hard "origin/$BRANCH"
    else
        mkdir -p "$(dirname "$SRC_DIR")"
        git clone --depth 1 --branch "$BRANCH" "$REPO_URL" "$SRC_DIR"
    fi
}

# ---------------------------------------------------------------- main

main() {
    bold "advina installer"
    local distro
    distro="$(detect_distro)"
    echo "Distribution: $distro"

    if [ "${ADVINA_NO_PACKAGES:-0}" != "1" ]; then
        if [ -n "$SUDO" ] && ! command -v sudo >/dev/null; then
            die "sudo is needed (or set ADVINA_NO_PACKAGES=1)"
        fi
        step "Installing packages"
        install_packages "$distro"
    fi

    step "Checking Rust"
    ensure_rust

    step "Getting the source"
    command -v git >/dev/null || die "git is missing"
    find_source
    echo "Source: $SRC_DIR"

    step "Building (a few minutes the first time)"
    make -C "$SRC_DIR" all

    step "Installing to $PREFIX"
    # The session file goes where every login screen looks.
    $SUDO make -C "$SRC_DIR" install PREFIX="$PREFIX" SESSIONDIR=/usr/share/wayland-sessions

    mkdir -p "$CONFIG_DIR/advina"
    [ -f "$CONFIG_DIR/advina/config.toml" ] || cp "$SRC_DIR/assets/config.toml" "$CONFIG_DIR/advina/config.toml"

    step "Icons (Mignon pastel)"
    install_icons
    install_cursors

    # The Store installs apps for this user: it needs Flathub for this user.
    if command -v flatpak >/dev/null; then
        flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo ||
            warn "could not add Flathub (the Store adds it when it opens)"
    fi

    # The Text Editor opens text files: set once, so a later choice stays.
    if [ ! -e "$CONFIG_DIR/advina/editor-default" ] && command -v xdg-mime >/dev/null; then
        for m in text/plain text/markdown text/x-log text/x-csrc text/x-c++src text/x-python text/x-rust \
            text/x-shellscript application/x-shellscript application/json application/toml application/x-yaml; do
            xdg-mime default advina-editor.desktop "$m" 2>/dev/null || true
        done
        touch "$CONFIG_DIR/advina/editor-default"
    fi
    # Pictures open in the Image Viewer, set once the same way.
    if [ ! -e "$CONFIG_DIR/advina/viewer-default" ] && command -v xdg-mime >/dev/null; then
        for m in image/png image/jpeg image/gif image/webp image/bmp image/tiff image/x-icon image/vnd.microsoft.icon image/x-tga image/qoi; do
            xdg-mime default advina-viewer.desktop "$m" 2>/dev/null || true
        done
        touch "$CONFIG_DIR/advina/viewer-default"
    fi

    # Where it was built from and installed to, for advina-update.
    printf 'SRC_DIR=%s\nPREFIX=%s\n' "$SRC_DIR" "$PREFIX" >"$CONFIG_DIR/advina/install"

    check_nvidia
    sober_opengl

    enable_services

    use_advina_login "$distro"
    keyring_at_login

    if [ "${ADVINA_UPDATING:-0}" = "1" ]; then
        return
    fi
    step "Done"
    echo "Later, advina-update brings it up to date."
    echo "Log out, choose \"advina\" on the login screen, and log in."
    echo "Tap Super: search   Super+Q: close   Super+1..4: workspaces   Alt+Tab: switch"
    echo "If something goes wrong: Ctrl+Alt+F3 for a text console, log in, run"
    echo "advina-report and send the file ~/advina-report.txt it writes."
}

# The Fossa cursors (pling.com/p/1377483, based on Breeze), for this user,
# chosen once as the cursor (a later choice in Settings stays). Never fatal.
install_cursors() {
    local dest="${XDG_DATA_HOME:-$HOME/.local/share}/icons" tmp url
    if [ ! -f "$dest/FossaCursors/index.theme" ]; then
        tmp="$(mktemp -d)"
        url="$(curl -fsSL "https://api.pling.com/ocs/v1/content/data/1377483?format=json" |
            sed -n 's/.*"downloadlink1":"\([^"]*\)".*/\1/p' | sed 's|\\/|/|g')"
        # Only take an archive whose files all sit in FossaCursors/.
        if [ -n "$url" ] && curl -fsSL -o "$tmp/fossa.tar.gz" "$url" &&
            ! tar -tzf "$tmp/fossa.tar.gz" | grep -qvE '^FossaCursors/[^.][^/]*(/[^/]+)*/?$|^FossaCursors/$' &&
            tar -xzf "$tmp/fossa.tar.gz" -C "$tmp" && [ -f "$tmp/FossaCursors/index.theme" ]; then
            mkdir -p "$dest"
            rm -rf "$dest/FossaCursors"
            mv "$tmp/FossaCursors" "$dest/"
        else
            warn "could not download the Fossa cursors"
        fi
        rm -rf "$tmp"
    fi
    if [ -f "$dest/FossaCursors/index.theme" ] && [ ! -e "$CONFIG_DIR/advina/cursor-default" ]; then
        "$PREFIX/bin/advina" set-cursor FossaCursors 2>/dev/null &&
            touch "$CONFIG_DIR/advina/cursor-default" || warn "could not choose the Fossa cursors"
    fi
}

# The Mignon pastel icon theme (github.com/igorfmoraes/Mignon-icon-theme),
# for this user. Kept up to date at every advina-update; never fatal.
install_icons() {
    local src="${XDG_DATA_HOME:-$HOME/.local/share}/advina/mignon-icon-theme"
    if [ -d "$src/.git" ]; then
        git -C "$src" pull --quiet --ff-only || warn "could not update the icons"
    else
        mkdir -p "$(dirname "$src")"
        git clone --quiet --depth 1 https://github.com/igorfmoraes/Mignon-icon-theme "$src" ||
            { warn "could not download the icons (advina uses its own badges meanwhile)"; return 0; }
    fi
    # Its installer asks about updates on a terminal: no terminal, no question.
    (cd "$src" && bash ./install.sh </dev/null >/dev/null) || warn "could not install the icons"
}

# Services some distributions (Arch) install but leave off: Bluetooth, and
# the power modes (unless TLP or tuned already handle power). Never fatal.
enable_services() {
    has_unit() { systemctl cat "$1" >/dev/null 2>&1; }
    if has_unit bluetooth.service && ! systemctl is-enabled --quiet bluetooth.service 2>/dev/null; then
        step "Turning on the Bluetooth service"
        $SUDO systemctl enable --now bluetooth.service || warn "could not start Bluetooth"
        command -v rfkill >/dev/null && { rfkill unblock bluetooth 2>/dev/null || true; }
    fi
    # Radio on at boot, and quicker to reach for devices that reconnect.
    conf=/etc/bluetooth/main.conf
    bt_fix() { sed -e 's/^#* *AutoEnable *=.*/AutoEnable=true/' -e 's/^#* *FastConnectable *=.*/FastConnectable=true/' "$conf"; }
    if [ -f "$conf" ] && { ! bt_fix | cmp -s - "$conf" || ! grep -q '^AutoEnable=true' "$conf"; }; then
        step "Bluetooth: on at boot, fast reconnect"
        [ -f "$conf.before-advina" ] || $SUDO cp "$conf" "$conf.before-advina"
        $SUDO sed -i -e 's/^#* *AutoEnable *=.*/AutoEnable=true/' -e 's/^#* *FastConnectable *=.*/FastConnectable=true/' "$conf" || true
        grep -q '^AutoEnable=true' "$conf" ||
            $SUDO sh -c "printf '\n[Policy]\nAutoEnable=true\n' >>'$conf'" || true
        systemctl is-active --quiet bluetooth.service 2>/dev/null && { $SUDO systemctl restart bluetooth.service || true; }
    fi
    if has_unit power-profiles-daemon.service && ! systemctl is-enabled --quiet power-profiles-daemon.service 2>/dev/null &&
        ! systemctl is-active --quiet tlp.service 2>/dev/null && ! systemctl is-active --quiet tuned.service 2>/dev/null; then
        step "Turning on power modes"
        $SUDO systemctl enable --now power-profiles-daemon.service || warn "could not start power-profiles-daemon"
    fi
    return 0
}

# The advina login screen unlocks GNOME Keyring with the password typed
# there, so apps that keep logins in it never ask (like GNOME does).
keyring_at_login() {
    local pam=/etc/pam.d/greetd
    [ -f "$pam" ] || return 0
    ls /usr/lib*/security/pam_gnome_keyring.so /usr/lib/*/security/pam_gnome_keyring.so /lib/*/security/pam_gnome_keyring.so >/dev/null 2>&1 || return 0
    grep -q pam_gnome_keyring "$pam" && return 0
    step "Unlocking the keyring at login"
    $SUDO cp "$pam" "$pam.before-advina-keyring" 2>/dev/null || true
    printf '%s\n' "auth       optional     pam_gnome_keyring.so" "session    optional     pam_gnome_keyring.so auto_start" | $SUDO tee -a "$pam" >/dev/null ||
        warn "could not set up the keyring unlock"
}

# On a KDE machine that starts on SDDM or the Plasma Login Manager, the advina login screen takes over
# (through greetd), once: it stays installed, and KDE can still be chosen
# on the advina login screen. advina-use-greeter --undo goes back,
# and is then left alone at later updates. ADVINA_KEEP_LOGIN=1 skips it.
use_advina_login() {
    local done_file=/var/lib/advina/login-switched dm
    [ "${ADVINA_KEEP_LOGIN:-0}" = "1" ] && return 0
    [ -e "$done_file" ] && return 0
    dm="$(systemctl show -p Id --value display-manager.service 2>/dev/null || true)"
    case "$dm" in
        # KDE's login screens: SDDM, and the newer Plasma Login Manager.
        sddm.service | plasmalogin.service | plasma-login*.service | plasmalogin*.service) ;;
        greetd.service | "") return 0 ;;
        *)
            echo "Login screen: keeping ${dm%.service} (run advina-use-greeter to switch)"
            return 0
            ;;
    esac
    if ! command -v plasmashell >/dev/null 2>&1 && ! command -v startplasma-wayland >/dev/null 2>&1 &&
        ! ls /usr/share/wayland-sessions/plasma*.desktop /usr/share/xsessions/plasma*.desktop >/dev/null 2>&1; then
        echo "Login screen: keeping ${dm%.service} (run advina-use-greeter to switch)"
        return 0
    fi
    step "Login screen: KDE's (${dm%.service}) found, switching to the advina login screen"
    case "$1" in
        arch) $SUDO pacman -S --needed --noconfirm greetd >/dev/null ;;
        fedora) $SUDO dnf install -y greetd >/dev/null ;;
        debian) $SUDO apt-get install -y greetd >/dev/null ;;
        *) false ;;
    esac || { warn "could not install greetd: keeping SDDM"; return 0; }
    if $SUDO "$PREFIX/bin/advina-use-greeter" --yes; then
        $SUDO mkdir -p /var/lib/advina
        $SUDO touch "$done_file"
        echo "  SDDM is only turned off. To go back: advina-use-greeter --undo"
    else
        warn "could not switch the login screen: keeping SDDM"
    fi
}

# NVIDIA's own driver needs kernel modesetting for any Wayland desktop,
# its Vulkan/EGL user parts for games, and a module for every installed
# kernel (linux, linux-zen, linux-lts, linux-cachyos...) or booting another
# kernel leaves the desktop without a GPU.
check_nvidia() {
    has_nvidia || return 0
    local version="unknown" modeset
    [ -r /sys/module/nvidia/version ] && version="$(cat /sys/module/nvidia/version)"
    modeset="$(cat /sys/module/nvidia_drm/parameters/modeset 2>/dev/null || echo N)"
    step "NVIDIA driver $version"
    if [ "${version%%.*}" -lt 555 ] 2>/dev/null; then
        echo "  This driver is old: Vulkan games under Wayland need 555 or newer."
    fi
    nvidia_userspace "$(detect_distro)"
    nvidia_kernels "$(detect_distro)"
    for s in nvidia-suspend nvidia-resume nvidia-hibernate; do
        systemctl list-unit-files "$s.service" >/dev/null 2>&1 &&
            $SUDO systemctl enable "$s.service" >/dev/null 2>&1 || true
    done
    nvidia_flatpak
    if [ ! -r /sys/module/nvidia/version ]; then
        echo "  The NVIDIA driver is not loaded: restart once it is installed."
    elif [ "$modeset" != "Y" ]; then
        echo "  Modesetting is off. Add  nvidia-drm.modeset=1  to the kernel parameters"
        echo "  (GRUB: GRUB_CMDLINE_LINUX in /etc/default/grub, then update-grub or"
        echo "  grub2-mkconfig -o /boot/grub2/grub.cfg; Limine: KERNEL_CMDLINE in"
        echo "  /etc/default/limine; systemd-boot: LINUX_OPTIONS in /etc/sdboot-manage.conf)"
        echo "  and restart."
    else
        echo "  Modesetting: OK."
    fi
}

has_nvidia() {
    [ -r /sys/module/nvidia/version ] && return 0
    command -v lspci >/dev/null && lspci -d 10de: 2>/dev/null | grep -iE 'vga|3d|display' >/dev/null
}

# Vulkan and EGL for Wayland, 64 and 32 bit (Steam, Wine and Proton use 32).
nvidia_userspace() {
    case "$1" in
        arch)
            local p
            for p in nvidia-utils egl-wayland vulkan-icd-loader; do
                pacman -Q "$p" >/dev/null 2>&1 ||
                    $SUDO pacman -S --needed --noconfirm "$p" >/dev/null 2>&1 || warn "could not install $p"
            done
            if grep -q '^\[multilib\]' /etc/pacman.conf 2>/dev/null; then
                for p in lib32-nvidia-utils lib32-vulkan-icd-loader; do
                    pacman -Q "$p" >/dev/null 2>&1 ||
                        $SUDO pacman -S --needed --noconfirm "$p" >/dev/null 2>&1 || warn "could not install $p"
                done
            fi
            ;;
    esac
    if ls /usr/share/vulkan/icd.d/nvidia_icd*.json /etc/vulkan/icd.d/nvidia_icd*.json >/dev/null 2>&1; then
        echo "  Vulkan: OK."
    else
        warn "the NVIDIA Vulkan driver is missing (nvidia_icd.json): games will not start"
    fi
}

# Every installed kernel needs the NVIDIA module, built for it.
nvidia_kernels() {
    [ "$1" = arch ] || return 0
    local dkms=0 dir ver pkg missing="" flavor="-open"
    # Keep the kind the running kernel uses: the open modules do not
    # drive the older cards (Maxwell, Pascal, Volta).
    case "$(modinfo -F license nvidia 2>/dev/null)" in
        NVIDIA) flavor="" ;;
    esac
    local d
    for d in nvidia-dkms nvidia-open-dkms nvidia-beta-dkms nvidia-open-beta-dkms; do
        pacman -Q "$d" >/dev/null 2>&1 && dkms=1
    done
    for dir in /usr/lib/modules/*/; do
        dir="${dir%/}"
        ver="${dir##*/}"
        [ -f "$dir/vmlinuz" ] || continue
        pkg="$(pacman -Qqo "$dir/vmlinuz" 2>/dev/null)" || continue
        if find -L "$dir" -name 'nvidia.ko*' -print -quit 2>/dev/null | grep -q .; then
            echo "  $pkg ($ver): NVIDIA module OK."
            continue
        fi
        if [ "$dkms" = 1 ]; then
            # dkms builds the module on its own once the headers are there.
            if $SUDO pacman -S --needed --noconfirm "$pkg-headers" >/dev/null 2>&1; then
                command -v dkms >/dev/null && $SUDO dkms autoinstall -k "$ver" >/dev/null 2>&1 || true
                echo "  $pkg ($ver): NVIDIA module built with dkms."
            else
                missing="$missing $pkg"
            fi
            continue
        fi
        # A prebuilt module made for this kernel (linux-zen-nvidia-open,
        # linux-cachyos-lts-nvidia...), else dkms.
        local found="$pkg-nvidia$flavor"
        if pacman -Si "$found" >/dev/null 2>&1 &&
            $SUDO pacman -S --needed --noconfirm "$found" >/dev/null 2>&1; then
            echo "  $pkg ($ver): installed $found."
        elif $SUDO pacman -S --needed --noconfirm "$pkg-headers" "nvidia$flavor-dkms" >/dev/null 2>&1; then
            echo "  $pkg ($ver): NVIDIA module built with dkms."
            dkms=1
        else
            missing="$missing $pkg"
        fi
    done
    [ -z "$missing" ] ||
        warn "no NVIDIA module for:$missing (that kernel will start without the GPU)"
}

# Flatpak apps (Sober, Steam, Bottles...) bring their own copy of the NVIDIA
# driver, which must be the same version as the system one or Vulkan fails
# (VK_ERROR_UNKNOWN, "vkGetPhysicalDeviceSurface... failed").
nvidia_flatpak() {
    command -v flatpak >/dev/null || return 0
    [ -n "$(flatpak list --app --columns=application 2>/dev/null)" ] || return 0
    echo "  Updating Flatpak apps and their NVIDIA driver copy..."
    flatpak update --user -y --noninteractive >/dev/null 2>&1 || true
    $SUDO flatpak update -y --noninteractive >/dev/null 2>&1 || true
    # Sober (Roblox) picks a driver that cannot show on screen unless it is
    # told to use NVIDIA's (vinegarhq/sober#1332).
    if flatpak info org.vinegarhq.Sober >/dev/null 2>&1 || flatpak info --user org.vinegarhq.Sober >/dev/null 2>&1; then
        flatpak override --user --env=__NV_PRIME_RENDER_OFFLOAD=1 --env=__GLX_VENDOR_LIBRARY_NAME=nvidia \
            --env=__VK_LAYER_NV_optimus=NVIDIA_only \
            --env=VK_DRIVER_FILES=/usr/share/vulkan/icd.d/nvidia_icd.json org.vinegarhq.Sober 2>/dev/null &&
            echo "  Sober: set to use the NVIDIA driver."
    fi
}

# Sober's Vulkan renderer loses text boxes once its window is resized or
# fullscreen (the box gains and drops focus in a loop, so typing does
# nothing; vinegarhq/sober#1906). OpenGL does not have that problem.
sober_opengl() {
    command -v flatpak >/dev/null || return 0
    flatpak info org.vinegarhq.Sober >/dev/null 2>&1 || flatpak info --user org.vinegarhq.Sober >/dev/null 2>&1 || return 0
    conf="$HOME/.var/app/org.vinegarhq.Sober/config/sober/config.json"
    mkdir -p "$(dirname "$conf")"
    if [ ! -s "$conf" ]; then
        printf '{\n    "use_opengl": true\n}\n' > "$conf"
    elif command -v python3 >/dev/null; then
        # A file Sober left unreadable (cut short, or not an object) is kept
        # as config.json.broken and replaced, so Sober starts with OpenGL.
        python3 -I - "$conf" <<'PY' || { echo "  Sober: could not set OpenGL (config.json left as is)."; return 0; }
import json, os, shutil, sys
p = sys.argv[1]
try:
    with open(p) as f:
        d = json.load(f)
    if not isinstance(d, dict):
        raise ValueError("not an object")
except (ValueError, OSError):
    shutil.copyfile(p, p + ".broken")
    print("  Sober: its config.json could not be read; saved as config.json.broken, starting a new one.")
    d = {}
d["use_opengl"] = True
tmp = p + ".tmp"
with open(tmp, "w") as f:
    json.dump(d, f, indent=4)
os.replace(tmp, p)
PY
    elif command -v jq >/dev/null; then
        jq '.use_opengl = true' "$conf" > "$conf.tmp" && mv "$conf.tmp" "$conf" || { rm -f "$conf.tmp"; echo "  Sober: could not set OpenGL (config.json left as is)."; return 0; }
    else
        return 0
    fi
    echo "  Sober: OpenGL renderer (typing in text boxes works)."
}

main "$@"
