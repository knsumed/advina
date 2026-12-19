Name:           advina
Version:        0.1.0
Release:        1%{?dist}
Summary:        Minimalist rounded desktop environment
License:        MIT AND OFL-1.1
URL:            https://github.com/knsumed/advina
Source0:        %{name}-%{version}.tar.gz

# Built with network access (cargo fetches crates, make fetches the font).
BuildRequires:  cargo >= 1.88
BuildRequires:  rust >= 1.88
BuildRequires:  gcc
BuildRequires:  make
BuildRequires:  curl
BuildRequires:  pkgconf-pkg-config
BuildRequires:  wayland-devel
BuildRequires:  libxkbcommon-devel
BuildRequires:  systemd-devel
BuildRequires:  libinput-devel
BuildRequires:  mesa-libgbm-devel
BuildRequires:  libseat-devel
BuildRequires:  libdrm-devel
BuildRequires:  mesa-libEGL-devel

Requires:       libwayland-client
Requires:       libwayland-egl
Requires:       libxkbcommon
Requires:       mesa-libEGL
Requires:       mesa-libgbm
Requires:       libinput
Requires:       libseat
Requires:       libdrm
Requires:       pam
Recommends:     xorg-x11-server-Xwayland
Recommends:     curl
Recommends:     flatpak
Recommends:     libnotify
Recommends:     greetd
Recommends:     pipewire
Recommends:     wireplumber
Recommends:     brightnessctl
Recommends:     NetworkManager
Recommends:     bluez
Recommends:     playerctl
Recommends:     power-profiles-daemon
Recommends:     cliphist
Recommends:     wl-clipboard
Recommends:     wtype
Recommends:     google-noto-color-emoji-fonts
Recommends:     foot
Recommends:     xdg-utils
Recommends:     adwaita-cursor-theme
Recommends:     xdg-desktop-portal-gtk
Recommends:     xdg-desktop-portal-wlr
Recommends:     wf-recorder
Recommends:     pulseaudio-utils
Recommends:     xdg-user-dirs
Recommends:     mate-polkit
Recommends:     fastfetch

%global debug_package %{nil}

%description
advina is a desktop environment written in Rust: its own Wayland compositor
(advina-compositor) with a top bar, quick panel, app search, music popup and power
menu. Pick "advina" on the login screen after installing.

%prep
%autosetup

%build
make all

%install
make install DESTDIR=%{buildroot} PREFIX=%{_prefix}
rm -rf %{buildroot}%{_datadir}/licenses %{buildroot}%{_docdir}
# The font download is best-effort; keep the directory either way.
mkdir -p %{buildroot}%{_datadir}/fonts/advina

%files
%license LICENSE
%doc README.md
%{_bindir}/advina
%{_bindir}/advina-compositor
%{_bindir}/advina-session
%{_bindir}/advina-use-greeter
%{_bindir}/advina-admin
%{_bindir}/advina-report
%{_bindir}/advina-update
%{_datadir}/wayland-sessions/advina.desktop
%{_datadir}/advina/
%{_datadir}/icons/hicolor/scalable/apps/advina.svg
%{_datadir}/icons/hicolor/scalable/apps/advina-store.svg
%{_datadir}/icons/hicolor/scalable/apps/advina-terminal.svg
%{_datadir}/icons/hicolor/scalable/apps/advina-sys-monitor.svg
%{_datadir}/applications/advina-sys-monitor.desktop
%{_datadir}/icons/hicolor/scalable/apps/advina-editor.svg
%{_datadir}/applications/advina-editor.desktop
%{_datadir}/icons/hicolor/scalable/apps/advina-viewer.svg
%{_datadir}/applications/advina-viewer.desktop
%{_datadir}/applications/advina-settings.desktop
%{_datadir}/applications/advina-store.desktop
%{_datadir}/applications/advina-files.desktop
%{_datadir}/applications/advina-terminal.desktop
%{_datadir}/fonts/advina/
%{_datadir}/xdg-desktop-portal/advina-portals.conf
%config(noreplace) %{_sysconfdir}/xdg/xdg-desktop-portal-wlr/advina
%config(noreplace) %{_sysconfdir}/pam.d/advina-lock
