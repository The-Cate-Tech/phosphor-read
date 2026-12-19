# Native build/install.
#   make deps       install build dependencies (asks first; enables CRB on Rocky)
#   make            build the release binary
#   make test       unit tests + --selftest
#   make icons      regenerate the icon (needs fonttools, Inter Bold, rsvg-convert)
#   sudo make install            -> /usr/local
#   make install PREFIX=~/.local -> just for you, no sudo
#   sudo make uninstall
#   make dist       source + vendored tarballs and SHA256SUMS in dist/

PREFIX ?= /usr/local
ID     := io.github.the_cate_tech.PhosphorRead
NAME   := phosphor-read
VERSION := $(shell grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
BIN    := target/release/$(NAME)
ICON_SIZES := 16 24 32 48 64 128 256 512
CARGO_FLAGS ?= --locked

.PHONY: all deps test icons licenses install uninstall appimage flatpak dist clean

all: $(BIN)

$(BIN):
	cargo build --release $(CARGO_FLAGS)

deps:
	bash build-aux/setup-build-deps.sh

test:
	cargo test $(CARGO_FLAGS)
	cargo run $(CARGO_FLAGS) --quiet -- --selftest

icons:
	python3 tools/make-icon.py

licenses:
	bash build-aux/gen-third-party.sh

install: $(BIN)
	install -Dm755 $(BIN) $(DESTDIR)$(PREFIX)/bin/$(NAME)
	install -Dm644 data/$(ID).desktop $(DESTDIR)$(PREFIX)/share/applications/$(ID).desktop
	install -Dm644 data/$(ID).metainfo.xml $(DESTDIR)$(PREFIX)/share/metainfo/$(ID).metainfo.xml
	install -Dm644 data/icons/hicolor/scalable/apps/$(ID).svg \
		$(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/$(ID).svg
	for z in $(ICON_SIZES); do \
		install -Dm644 data/icons/hicolor/$${z}x$${z}/apps/$(ID).png \
			$(DESTDIR)$(PREFIX)/share/icons/hicolor/$${z}x$${z}/apps/$(ID).png; \
	done
	install -Dm644 -t $(DESTDIR)$(PREFIX)/share/licenses/$(NAME)/ LICENSE THIRD-PARTY.md TRADEMARKS.md
	-[ -z "$(DESTDIR)" ] && gtk-update-icon-cache -qtf $(PREFIX)/share/icons/hicolor 2>/dev/null
	-[ -z "$(DESTDIR)" ] && update-desktop-database -q $(PREFIX)/share/applications 2>/dev/null

uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/$(NAME) \
	      $(DESTDIR)$(PREFIX)/share/applications/$(ID).desktop \
	      $(DESTDIR)$(PREFIX)/share/metainfo/$(ID).metainfo.xml \
	      $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/$(ID).svg
	for z in $(ICON_SIZES); do rm -f $(DESTDIR)$(PREFIX)/share/icons/hicolor/$${z}x$${z}/apps/$(ID).png; done
	rm -rf $(DESTDIR)$(PREFIX)/share/licenses/$(NAME)

appimage:
	bash build-aux/appimage/build-appimage.sh

flatpak:
	flatpak-builder --user --install --force-clean flatpak-build build-aux/flatpak/$(ID).yml

dist:
	bash build-aux/make-dist.sh

clean:
	cargo clean
	rm -rf dist
