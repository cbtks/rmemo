PREFIX ?= $(HOME)/.local
APP_ID := io.github.cbtks.Rmemo
ICONDIR = $(PREFIX)/share/icons/hicolor
ICON_SIZES = 16 32 48 64 128 256

.PHONY: run test lint install uninstall

run:
	cargo run -p rmemo --

test:
	cargo test --workspace

lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings

install:
	cargo build --release -p rmemo
	install -Dm755 target/release/xmemo $(PREFIX)/bin/xmemo
	install -Dm644 data/$(APP_ID).desktop $(PREFIX)/share/applications/$(APP_ID).desktop
	for s in $(ICON_SIZES); do \
	  install -Dm644 crates/rmemo/assets/icons/xmemo-$$s.png $(ICONDIR)/$${s}x$${s}/apps/$(APP_ID).png || exit 1; \
	done
	install -Dm644 crates/rmemo/assets/icons/xmemo.svg $(ICONDIR)/scalable/apps/$(APP_ID).svg
	-update-desktop-database $(PREFIX)/share/applications
	-gtk-update-icon-cache -q -t $(ICONDIR)

uninstall:
	rm -f $(PREFIX)/bin/xmemo $(PREFIX)/bin/rmemo
	rm -f $(PREFIX)/share/applications/$(APP_ID).desktop
	for s in $(ICON_SIZES); do rm -f $(ICONDIR)/$${s}x$${s}/apps/$(APP_ID).png; done
	rm -f $(ICONDIR)/scalable/apps/$(APP_ID).svg
	-update-desktop-database $(PREFIX)/share/applications
	-gtk-update-icon-cache -q -t $(ICONDIR)
