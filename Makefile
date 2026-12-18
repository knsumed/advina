# Standard build and install, used by the deb, rpm and Arch packages.
#   make && sudo make install            (installs to /usr/local)
#   make install DESTDIR=pkg PREFIX=/usr (for packaging)

PREFIX ?= /usr/local
DESTDIR ?=
CARGO ?= cargo
BIN = target/release/advina
FONT = assets/fonts/Outfit.ttf
FONT_URL = https://github.com/google/fonts/raw/main/ofl/outfit/Outfit%5Bwght%5D.ttf

.PHONY: all build font install uninstall clean

all: build font

build:
	$(CARGO) build --release --locked

# The Outfit font (SIL Open Font License). Optional: skipped if offline.
font:
	@mkdir -p assets/fonts
	@test -s $(FONT) || curl -fsSL -o $(FONT) "$(FONT_URL)" || { rm -f $(FONT); echo "font download failed, continuing without it"; }

install:
	install -Dm755 $(BIN) $(DESTDIR)$(PREFIX)/bin/advina
	install -Dm755 assets/advina-session $(DESTDIR)$(PREFIX)/bin/advina-session
	install -Dm644 assets/advina.desktop $(DESTDIR)$(PREFIX)/share/wayland-sessions/advina.desktop
	install -Dm644 assets/niri/config.kdl $(DESTDIR)$(PREFIX)/share/advina/niri/config.kdl
	install -Dm644 assets/keyd.conf $(DESTDIR)$(PREFIX)/share/advina/keyd.conf
	install -Dm644 assets/config.toml $(DESTDIR)$(PREFIX)/share/advina/config.toml
	install -Dm644 README.md $(DESTDIR)$(PREFIX)/share/doc/advina/README.md
	install -Dm644 LICENSE $(DESTDIR)$(PREFIX)/share/licenses/advina/LICENSE
	if [ -s $(FONT) ]; then install -Dm644 $(FONT) $(DESTDIR)$(PREFIX)/share/fonts/advina/Outfit.ttf; fi

uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/advina $(DESTDIR)$(PREFIX)/bin/advina-session
	rm -f $(DESTDIR)$(PREFIX)/share/wayland-sessions/advina.desktop
	rm -rf $(DESTDIR)$(PREFIX)/share/advina $(DESTDIR)$(PREFIX)/share/doc/advina
	rm -rf $(DESTDIR)$(PREFIX)/share/licenses/advina $(DESTDIR)$(PREFIX)/share/fonts/advina

clean:
	$(CARGO) clean
