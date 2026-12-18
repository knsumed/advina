Name:           advina
Version:        0.1.0
Release:        1%{?dist}
Summary:        Minimalist rounded desktop shell for niri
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

Requires:       niri
Requires:       libwayland-client
Requires:       libwayland-egl
Requires:       libxkbcommon
Requires:       (mesa-libEGL or vulkan-loader)
Recommends:     pipewire
Recommends:     wireplumber
Recommends:     brightnessctl
Recommends:     NetworkManager
Recommends:     bluez
Recommends:     playerctl
Recommends:     power-profiles-daemon
Recommends:     wlsunset
Recommends:     cliphist
Recommends:     wl-clipboard
Recommends:     swaylock
Recommends:     swayidle
Recommends:     foot
Recommends:     xdg-utils

%global debug_package %{nil}

%description
advina is a Wayland desktop shell written in Rust: top bar, quick panel,
app search, music popup and power menu, on top of the niri compositor.
Pick "advina" on the login screen after installing.

%prep
%autosetup

%build
make all

%install
make install DESTDIR=%{buildroot} PREFIX=%{_prefix}
rm -rf %{buildroot}%{_datadir}/licenses %{buildroot}%{_docdir}

%files
%license LICENSE
%doc README.md
%{_bindir}/advina
%{_bindir}/advina-session
%{_datadir}/wayland-sessions/advina.desktop
%{_datadir}/advina/
%{_datadir}/fonts/advina/
