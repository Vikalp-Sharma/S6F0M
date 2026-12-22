# S6F0M build helper. `make help` lists targets.
RUSTUP_CARGO ?= $(HOME)/.cargo/bin/cargo
CARGO ?= cargo
ANDROID_SDK ?= /home/kairo/.build-tools/android-sdk
ANDROID_NDK ?= $(ANDROID_SDK)/ndk/28.2.13676358
JAVA17_HOME ?= /tmp/jdk17

.PHONY: help test runtime cli desktop dist apk all clean

help:
	@echo "S6F0M targets:"
	@echo "  make test     Run Rust VM + toolchain tests"
	@echo "  make runtime  Build the RP2040 firmware ELF and convert it to runtime/rp2040_runtime.bin"
	@echo "  make dist     Build release CLI + desktop app and example UF2 files into dist/"
	@echo "  make apk      Build the Android APK into dist/S6F0M-Workbench.apk"
	@echo "  make all      runtime + dist + apk"
	@echo "  make clean    Remove target/, build/, generated APK intermediates"

test:
	$(CARGO) test --workspace

runtime:
	cd firmware/rp2040 && $(RUSTUP_CARGO) build --release
	$(CARGO) build -p s6f0m
	$(CARGO) run -q -p s6f0m -- elfbin target/thumbv6m-none-eabi/release/s6f0m-rp2040 runtime/rp2040_runtime.bin
	$(CARGO) build -p s6f0m

# Rebuild the CLI after runtime changes so the embedded runtime is current.
cli:
	$(CARGO) build --release -p s6f0m
	mkdir -p dist
	cp target/release/s6f0m dist/s6f0m

desktop: cli
	$(CARGO) build --release -p s6f0m-workbench
	cp --remove-destination target/release/s6f0m-workbench dist/s6f0m-workbench

dist: desktop
	@for n in blink rgb halo halo8 adc easy npxlm thermo servo; do dist/s6f0m build examples/$$n.s6 -o dist/$$n.uf2 >/dev/null; done
	@ls -lh dist

apk:
	@test -f android/assets/index.html || { echo "error: local android/assets/index.html missing (not tracked in git)"; exit 1; }
	ANDROID_NDK_HOME=$(ANDROID_NDK) $(RUSTUP_CARGO) ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -o /tmp/s6jni build --release -p s6f0m-android
	JAVA_HOME=$(JAVA17_HOME) PATH=$(JAVA17_HOME)/bin:$$PATH bash scripts/build_apk.sh

all: runtime dist apk

clean:
	rm -rf target build android/build
