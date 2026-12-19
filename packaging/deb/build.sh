#!/usr/bin/env bash
# Build advina_<version>_<arch>.deb into the given directory (default: dist).
set -euo pipefail
cd "$(dirname "$0")/../.."
OUT="${1:-dist}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
ARCH="$(dpkg --print-architecture)"
ROOT="$(mktemp -d)"
chmod 755 "$ROOT"

make all
make install DESTDIR="$ROOT" PREFIX=/usr
# Debian keeps the license in the doc folder.
mkdir -p "$ROOT/usr/share/doc/advina"
mv "$ROOT/usr/share/licenses/advina/LICENSE" "$ROOT/usr/share/doc/advina/copyright"
rm -rf "$ROOT/usr/share/licenses"

mkdir -p "$ROOT/DEBIAN"
cat >"$ROOT/DEBIAN/control" <<CONTROL
Package: advina
Version: $VERSION
Architecture: $ARCH
Maintainer: advina contributors <noreply@github.com>
Homepage: https://github.com/knsumed/advina
Section: x11
Priority: optional
Installed-Size: $(du -sk "$ROOT/usr" | cut -f1)
Depends: libc6 (>= 2.36), libgcc-s1, libwayland-client0, libwayland-egl1, libxkbcommon0, libegl1, libgles2, libgbm1, libdrm2, libinput10, libseat1, libudev1, libpam0g
Recommends: xwayland, curl, flatpak, greetd, libnotify-bin, pipewire, wireplumber, brightnessctl, network-manager, bluez, playerctl, power-profiles-daemon, libspa-0.2-bluetooth, pulseaudio-utils, xdg-user-dirs, mate-polkit, cliphist, wl-clipboard, wtype, fonts-noto-color-emoji, foot, xdg-utils, adwaita-icon-theme, dbus-user-session, xdg-desktop-portal-gtk, xdg-desktop-portal-wlr, wf-recorder
Description: minimalist rounded desktop environment
 advina is a Wayland desktop environment written in Rust: its own window
 manager (advina-compositor) with floating windows and workspaces, a top bar, quick
 panel, app search, music popup and power menu.
 Pick "advina" on the login screen after installing.
CONTROL

printf "%s\n" /etc/pam.d/advina-lock /etc/xdg/xdg-desktop-portal-wlr/advina >"$ROOT/DEBIAN/conffiles"

mkdir -p "$OUT"
dpkg-deb --root-owner-group --build "$ROOT" "$OUT/advina_${VERSION}_${ARCH}.deb"
rm -rf "$ROOT"
