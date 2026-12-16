PREFIX ?= $(HOME)/.local
APP_ID := io.github.cbtks.Rmemo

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
	-update-desktop-database $(PREFIX)/share/applications

uninstall:
	rm -f $(PREFIX)/bin/xmemo $(PREFIX)/bin/rmemo
	rm -f $(PREFIX)/share/applications/$(APP_ID).desktop
	-update-desktop-database $(PREFIX)/share/applications
