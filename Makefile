SHELL := bash
APP := apps/desktop
NATIVE := $(APP)/ext/syncplay-native/Cargo.toml
VERSION_FILES := $(APP)/nsh.json $(APP)/nsh.lock $(NATIVE) $(dir $(NATIVE))Cargo.lock crates/server/Cargo.toml Cargo.lock
PLATFORM := $(shell uname -s | sed -e 's/Darwin/macos/' -e 's/Linux/linux/' -e 's/^MINGW.*/windows/')

.PHONY: run build format lint lint-core test test-core test-native
run:
	cd $(APP) && nsh run

build:
	cd $(APP) && nsh package --target $(PLATFORM) --icon assets/syncplay.svg $(if $(filter macos,$(PLATFORM)),--sign -)

format:
	cargo fmt --all
	cargo fmt --manifest-path $(NATIVE)

lint-core:
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets -- -D warnings

# All workspaces share the root target/ directory via .cargo/config.toml, so
# artifacts built here are reused by `nsh test` / `nsh package`.
lint:
	$(MAKE) lint-core
	cargo fmt --manifest-path $(NATIVE) -- --check
	cargo clippy --manifest-path $(NATIVE) --all-targets -- -D warnings
	cd $(APP) && nsh check

test-core:
	cargo nextest run --workspace

# Rust unit tests of the native extension only: skips building NSH's headless
# runner (~10-14 min) that `nsh test` needs for App.test.tsx.
test-native:
	cargo nextest run --manifest-path $(NATIVE)

test:
	$(MAKE) test-core
	cd $(APP) && SYNCPLAY_EPHEMERAL=1 nsh test

.PHONY: bump-major bump-minor bump-patch
bump-major bump-minor bump-patch:
	python3 packaging/version.py $(@:bump-%=%)
	version=$$(grep -m1 '^version' $(NATIVE) | cut -d'"' -f2) && \
		git commit -m "chore: bump version to $$version" -- $(VERSION_FILES)
