# Standard build and install, used by the deb, rpm and Arch packages.
#   make && sudo make install            (installs to /usr/local)
#   make install DESTDIR=pkg PREFIX=/usr (for packaging)

PREFIX ?= /usr/local
# Login screens look for sessions here; install.sh points it at /usr/share.
SESSIONDIR ?= $(PREFIX)/share/wayland-sessions
# xdg-desktop-portal reads which backend serves which portal from its own
# data folder and /etc/xdg, not from /usr/local.
PORTALDIR ?= /usr/share/xdg-desktop-portal
XDGCONFDIR ?= /etc/xdg
DESTDIR ?=
# The lock screen's PAM service; Debian-style files are picked when the
# build machine has /etc/pam.d/common-auth.
PAMDIR ?= /etc/pam.d
PAMFILE ?= $(if $(wildcard /etc/pam.d/common-auth),assets/pam/advina-lock.debian,assets/pam/advina-lock)
CARGO ?= cargo
BIN = target/release/advina
COMPOSITOR = target/release/advina-compositor
FONT = assets/fonts/Outfit.ttf
FONT_URL = https://github.com/google/fonts/raw/main/ofl/outfit/Outfit%5Bwght%5D.ttf

.PHONY: all build font install uninstall clean

all: build font

build:
	$(CARGO) build --release --locked --workspace

# The Outfit font (SIL Open Font License). Optional: skipped if offline.
font:
	@mkdir -p assets/fonts
	@test -s $(FONT) || curl -fsSL -o $(FONT) "$(FONT_URL)" || { rm -f $(FONT); echo "font download failed, continuing without it"; }

install:
	install -Dm755 $(BIN) $(DESTDIR)$(PREFIX)/bin/advina
	install -Dm755 $(COMPOSITOR) $(DESTDIR)$(PREFIX)/bin/advina-compositor
	install -Dm755 assets/advina-session $(DESTDIR)$(PREFIX)/bin/advina-session
	install -Dm755 assets/advina-use-greeter $(DESTDIR)$(PREFIX)/bin/advina-use-greeter
	install -Dm755 assets/advina-admin $(DESTDIR)$(PREFIX)/bin/advina-admin
	install -Dm755 assets/advina-report $(DESTDIR)$(PREFIX)/bin/advina-report
	install -Dm755 assets/advina-update $(DESTDIR)$(PREFIX)/bin/advina-update
	sed -i 's|advina-compositor$$|$(PREFIX)/bin/advina-compositor|' $(DESTDIR)$(PREFIX)/bin/advina-session
	install -d $(DESTDIR)$(SESSIONDIR)
	sed 's|^Exec=.*|Exec=$(PREFIX)/bin/advina-session|' assets/advina.desktop >$(DESTDIR)$(SESSIONDIR)/advina.desktop
	chmod 644 $(DESTDIR)$(SESSIONDIR)/advina.desktop
	install -Dm644 assets/config.toml $(DESTDIR)$(PREFIX)/share/advina/config.toml
	install -Dm644 -t $(DESTDIR)$(PREFIX)/share/advina/wallpapers assets/wallpapers/*
	install -Dm644 assets/logo.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina.svg
	install -Dm644 assets/advina-store.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina-store.svg
	install -Dm644 assets/advina-terminal.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina-terminal.svg
	install -Dm644 assets/advina-sys-monitor.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina-sys-monitor.svg
	install -Dm644 assets/advina-editor.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina-editor.svg
	install -Dm644 assets/advina-viewer.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina-viewer.svg
	install -Dm644 assets/advina-settings.desktop $(DESTDIR)$(PREFIX)/share/applications/advina-settings.desktop
	install -Dm644 assets/advina-store.desktop $(DESTDIR)$(PREFIX)/share/applications/advina-store.desktop
	install -Dm644 assets/advina-files.desktop $(DESTDIR)$(PREFIX)/share/applications/advina-files.desktop
	install -Dm644 assets/advina-terminal.desktop $(DESTDIR)$(PREFIX)/share/applications/advina-terminal.desktop
	install -Dm644 assets/advina-sys-monitor.desktop $(DESTDIR)$(PREFIX)/share/applications/advina-sys-monitor.desktop
	install -Dm644 assets/advina-editor.desktop $(DESTDIR)$(PREFIX)/share/applications/advina-editor.desktop
	install -Dm644 assets/advina-viewer.desktop $(DESTDIR)$(PREFIX)/share/applications/advina-viewer.desktop
	install -Dm644 $(PAMFILE) $(DESTDIR)$(PAMDIR)/advina-lock
	install -Dm644 assets/portals/advina-portals.conf $(DESTDIR)$(PORTALDIR)/advina-portals.conf
	install -Dm644 assets/portals/xdpw-advina $(DESTDIR)$(XDGCONFDIR)/xdg-desktop-portal-wlr/advina
	install -Dm644 README.md $(DESTDIR)$(PREFIX)/share/doc/advina/README.md
	install -Dm644 LICENSE $(DESTDIR)$(PREFIX)/share/licenses/advina/LICENSE
	if [ -s $(FONT) ]; then install -Dm644 $(FONT) $(DESTDIR)$(PREFIX)/share/fonts/advina/Outfit.ttf; fi

uninstall:
	# advina-wm is the old name of advina-compositor.
	rm -f $(DESTDIR)$(PREFIX)/bin/advina $(DESTDIR)$(PREFIX)/bin/advina-compositor $(DESTDIR)$(PREFIX)/bin/advina-wm $(DESTDIR)$(PREFIX)/bin/advina-session $(DESTDIR)$(PREFIX)/bin/advina-use-greeter $(DESTDIR)$(PREFIX)/bin/advina-admin $(DESTDIR)$(PREFIX)/bin/advina-report $(DESTDIR)$(PREFIX)/bin/advina-update
	rm -f $(DESTDIR)$(SESSIONDIR)/advina.desktop $(DESTDIR)$(PAMDIR)/advina-lock
	rm -f $(DESTDIR)$(PORTALDIR)/advina-portals.conf $(DESTDIR)$(XDGCONFDIR)/xdg-desktop-portal-wlr/advina
	rm -f $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina-store.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina-terminal.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina-sys-monitor.svg $(DESTDIR)$(PREFIX)/share/applications/advina-sys-monitor.desktop $(DESTDIR)$(PREFIX)/share/applications/advina-editor.desktop $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina-editor.svg $(DESTDIR)$(PREFIX)/share/applications/advina-viewer.desktop $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/advina-viewer.svg $(DESTDIR)$(PREFIX)/share/applications/advina-settings.desktop $(DESTDIR)$(PREFIX)/share/applications/advina-store.desktop $(DESTDIR)$(PREFIX)/share/applications/advina-files.desktop $(DESTDIR)$(PREFIX)/share/applications/advina-terminal.desktop
	rm -rf $(DESTDIR)$(PREFIX)/share/advina $(DESTDIR)$(PREFIX)/share/doc/advina
	rm -rf $(DESTDIR)$(PREFIX)/share/licenses/advina $(DESTDIR)$(PREFIX)/share/fonts/advina

clean:
	$(CARGO) clean
