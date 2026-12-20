# S6F0M — a small language and workbench for the Seeed Studio XIAO RP2040

![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust)
![Target](https://img.shields.io/badge/target-XIAO%20RP2040%20%C2%B7%20RP2040-1f6feb)
![Bytecode](https://img.shields.io/badge/bytecode-S6F1-93C5FD)
![Version](https://img.shields.io/badge/version-0.1.0-E2E8F0)
![Tests](https://img.shields.io/badge/tests-20%20passing-2ea043)
![License](https://img.shields.io/badge/license-MIT-blue)

S6F0M is a complete, self-contained toolchain for the **Seeed Studio XIAO RP2040**:

- a small language with one-word functions, `State { }` / `Pool { }` entry blocks and `Fog` libraries;
- a Rust compiler that emits its **own bytecode (S6F1)** — no C++, Arduino, Python or PlatformIO output;
- a shared bytecode VM used by the Linux simulator, the RP2040 runtime and the Android app;
- a direct-register RP2040 runtime and UF2 builder (no Arduino SDK);
- an Arduino/C++ → Fog converter for a practical subset;
- a desktop **S6F0M Workbench** (Rust + WebView, Stitch design) and an **Android APK** (Rust JNI core + Java/WebView shell, Stitch phone design).

Everything in `dist/` is far below 370 MB total.

| File | Size | Purpose |
|---|---:|---|
| `dist/S6F0M-Workbench.apk` | 6.3 MB | Phone app (debug-signed, sideload with “Install unknown apps”) |
| `dist/s6f0m-workbench` | 14.0 MB | Linux x86-64 desktop Workbench |
| `dist/s6f0m` | 0.64 MB | CLI: check, run, build UF2, convert, inspect pins/bytecode |
| `dist/*.uf2` | 257 KB each | Prebuilt example firmware: blink, rgb, halo, halo8, adc |

## Screenshots

Desktop Workbench (X11, 1920×1000, captured from the running app):

![S6F0M desktop Workbench](docs/screenshots/desktop-workbench-small.png)

Phone UI (Stitch phone layout, 430×920, captured with the phone preview mode of the desktop WebView; APK uses the same HTML/CSS/JS):

![S6F0M phone Workbench](docs/screenshots/phone.png)

## Quick start

```bash
# Run an example on the built-in simulator (no board needed)
dist/s6f0m run examples/rgb.s6 --pool 1

# Compile and simulate with the desktop Workbench
dist/s6f0m-workbench

# Build firmware for a real board
dist/s6f0m build examples/blink.s6 -o blink.uf2
# Hold BOOT, plug the XIAO RP2040 into USB, copy blink.uf2 to the RPI-RP2 drive.
```

> The S6F0M v0.1.0 firmware console is **UART0 on D6/TX + D7/RX at 115200 8N1**. USB CDC is not implemented in the S6F0M firmware. Use a USB-UART adapter on D6/D7 to read `yell` output from S6F0M firmware. USB serial in the apps works with other firmware that exposes CDC (Arduino, MicroPython, CircuitPython).

## S6F0M Workbench (desktop)

The desktop app is a Rust binary (`crates/s6f0m-workbench`) that shows the Stitch desktop design in a native WebView (wry + tao + WebKitGTK on Linux, WebView2 on Windows). Tailwind, fonts, icons and the emblem are embedded, so it works offline.

- **Header:** emblem, S6F0M · XIAO RP2040 · SWD, transport (Flash & Run, Halt, Step, Reset), live USB badge, **Miles** menu.
- **Editor:** real textarea with line numbers, click-a-line breakpoints, error line highlight, Ctrl+S save, Ctrl+O open, Ctrl+Enter run, Ctrl+B build UF2.
- **Flash & Run:** compiles the editor source with the Rust compiler and runs two `Pool` passes in the Rust simulator. Logs, Memory tab, XMAO pin table and the Watch/PIO0 tabs update from real results. **It does not flash the board from this button**; use **Miles → Build UF2** for real firmware.
- **Runner Console:** UART log, CH0/CH1 waveform header and `s6f>` REPL. When a serial device is connected, the REPL sends text to the port.
- **3D XIAO RP2040:** drag to orbit, presets 3D/Top/SWD, pad selection and the pin function configurator from the design.
- **Inspector:** **Memory** (live RAM/Flash usage bars and region table), **Watch** (function budget and bytecode stats), **PIO0** (WS2812 program details when a NeoPixel strip is active), **XMAO** (live pin mode, level/PWM and activity for D0–D10 and configured LED/NeoPixel entries).
- **Miles menu:** Open, Save, Save As, Convert Library, Save Logs, Boards & USB, Serial Monitor, Wipe / BOOTSEL, Build UF2, Functions, Docs. Items that are not on the main window live here and open animated pop-ups (subcategories for Functions and Boards).
- **Files:** `.mfbs` save/open with native file dialogs. Every edit is auto-saved to `~/.config/s6f0m/last.mfbs` with `state.json`; on launch the last edited code is opened automatically.
- **Popup animations:** 160 ms cubic-bezier(.2,0,0,1) opacity/translate transitions; `prefers-reduced-motion` removes transforms and loops. The connection badge dot pulse is the only loop and is disabled for reduced motion.

Rust host commands: `autosave`, `open`, `save`, `save_logs`, `convert`, `save_fog`, `build`, `run`, `list_boards`, `serial_connect`, `serial_poll`, `serial_write`, `serial_disconnect`, `wipe`, `bootsel_flash`.

### Boards, serial and wipe on desktop

- Every 5 seconds the Rust host scans `/sys/bus/usb/devices` and `/sys/class/tty` for all connected USB devices. XIAO candidates are Raspberry Pi VID `0x2e8a`, Seeed VID `0x2886`, or names containing XIAO / RP2040 / Seeed.
- **Miles → Boards & USB** lists XIAO devices first, then every connected USB device. The header badge shows `XIAO · /dev/ttyACM0`, `BOOTSEL · RPI-RP2`, or `No XIAO found`.
- **Serial Monitor** opens the selected `/dev/ttyACM*` (or `ttyUSB*`) port at 115200 8N1 and streams lines into the UART log.
- **Wipe / BOOTSEL:** selected CDC port gets a 1200-baud touch to enter BOOTSEL. Then **Copy UF2 to RPI-RP2** lets you pick a `.uf2`; the host copies it to the detected `RPI-RP2` mount, which erases and reprograms the board. Manual fallback: hold BOOT while plugging USB.

To launch on a desktop where X11 and Wayland coexist, use `GDK_BACKEND=x11` if the window does not appear on the expected display.

## S6F0M Workbench (Android APK)

`dist/S6F0M-Workbench.apk` (6.3 MB, minSdk 24, targetSdk 34, ABIs `arm64-v8a`, `armeabi-v7a`, `x86_64`) is signed with the standard Android debug key — install it by enabling “Install unknown apps” for your file manager.

- **UI:** the Stitch phone design (header, Run/Halt/Step/Reset transport, S6F0M / Runner / 3D XIAO / XMAO / Memory tabs, 3D board, pin selector) with a new **Miles** button. Phone-only additions: live USB badge, editor in the S6F0M tab, animated bottom-sheet pop-ups, reduced-motion support.
- **Miles pop-ups:** Open, Save, Save As, Convert Library, Save Logs, Boards & USB, Serial Monitor, Wipe, Build UF2, Functions (category chips), Docs.
- **Rust core:** `libs6f0m_android.so` (crate `crates/s6f0m-android`, JNI) runs the real compiler, VM, simulator, UF2 builder and C++ converter on the phone. `Run` executes two Pool passes and updates Memory, XMAO and the UART log. `Build UF2` compiles and saves a `.uf2` through Android’s document picker.
- **Files:** `.mfbs` open/save uses the Storage Access Framework (`ACTION_OPEN_DOCUMENT` / `ACTION_CREATE_DOCUMENT`); current content is auto-saved to `filesDir/last.mfbs` and reopens on launch.
- **Automatic USB recognition:** `UsbManager.getDeviceList()` is scanned every 4 seconds; every connected USB device is listed in Boards & USB, with XIAO RP2040 devices highlighted and marked `SERIAL` or `BOOTSEL`.
- **Serial Monitor:** custom CDC-ACM USB host implementation (bulk endpoints, line coding 115200 8N1, DTR/RTS) for CDC firmware. **Not** S6F0M v0.1.0 UF2 firmware (UART0 on D6/D7 only).
- **Wipe:** if the board is on CDC, the app sends the 1200-baud touch; it then finds the BOOTSEL device (`2e8a:0003`), claims the PICOBOOT interface (`0xff/0/0`), sends `EXCLUSIVE_ACCESS` and `FLASH_ERASE` for 512 × 4 KB sectors from `0x10000000`, and leaves the board in BOOTSEL. Android has no mass-storage driver for RPI-RP2, so flashing a UF2 after the wipe needs a computer or another tool.

Build details are in [docs/ANDROID.md](docs/ANDROID.md). **The APK has not been run on a physical phone or emulator** (no device attached during the build). UI logic was checked with a jsdom smoke test against the real HTML, and the phone layout was captured through the desktop WebView preview at 430×920. USB, serial and PICOBOOT erase paths are untested on hardware.

## The S6F0M language

```s6
# Mix the onboard red, green and blue LEDs with hardware PWM.
State {
  yell("S6F0M tint: onboard RGB PWM")
}

Pool {
  ring 3 as step {
    hold phase = step * 120
    hold r = whole(50 + 50 * sine(phase))
    hold g = whole(50 + 50 * sine(phase + 120))
    hold b = whole(50 + 50 * sine(phase + 240))
    tint(r, g, b)
    yell("tint", r, g, b)
    rest(600ms)
  }
}
```

- `State { }` runs once at startup. `Pool { }` loops after State.
- Numbers are `f32`; booleans are `1` / `0`. Unit suffixes: `ms`, `k`, `kohm`, `hz`.
- `hold x = value` declares a variable; assignment is `x = value`.
- `when cond { } ... otherwise { }` — conditional.
- `while cond { }` — loop.
- `ring count as i { }` — repeat from 0.
- `craft name(a, b) { ... give value }` — one-word helper function. `give` returns.
- `Fog Name { craft fn(...) { ... } }` + `use Name` — library.
- Comments start with `#`.

Detailed notes: [docs/LANGUAGE.md](docs/LANGUAGE.md).

### Fogs

Built in:

```s6
use Halo
State { neoset(NEOPIX, 1) neobright(NEOPIX, 40) }
Pool {
  tick()                       # advances the phase clock
  halo(NEOPIX, 1, tick() * 0.2)
  neoshow(NEOPIX)
  rest(40)
}
```

- `halo(pin, count, phase)` — rainbow painter for a WS2812 strip.
- `beacon(pin, times, on_ms, off_ms)` — blink helper.

Project Fog: `fogs/Thermo.fog` (generated from `examples/arduino/Thermo.cpp` by `s6f0m convert`):

```s6
use Thermo
Pool {
  hold t = readtempc()   # craft names are lowercase
  yell("temperature C:", t)
  rest(1000)
}
```

Run `s6f0m convert <file.cpp|folder|sketch.ino> --name Thermo -o fogs/Thermo.fog`. Supported subset: Wire register I2C, `Serial.print/println`, `pinMode`/`digitalWrite`/`delay`/`analogRead`, local declarations, assignments, if/else, while, return. Class fields, pointers, arrays, templates, interrupts and arbitrary C++ are skipped with warnings. Unsupported names are reported, never silently guessed.

### Built-in functions (46) + 2 Fog helpers = 48 API functions

A normal program with State + Pool uses **50 / 200** functions. Every name is a single new word, chosen not to collide with common built-ins.

| Group | Functions |
|---|---|
| GPIO | `knot(pin, mode)`, `lume(pin, on)`, `grab(pin)`, `flip(pin)`, `blink(pin, times, on_ms, off_ms)` |
| PWM / RGB | `glow(pin, percent)`, `dim(pin)`, `fade(pin, from, to, ms)`, `tint(r, g, b)` |
| Analog / timing | `sense(pin)`, `volt(pin)`, `fever()`, `rest(ms)`, `tick()`, `mote()`, `reboot()` |
| Console / UART | `yell(value, ...)`, `uartopen(tx, rx, baud)`, `uartput(byte)`, `uartget()`, `uarttext(text)` |
| I2C | `wire(sda, scl, hz)`, `tell(addr, byte, ...)`, `fetch(addr, reg, count)`, `hear(addr, count)`, `ping(addr)`, `sniff()` |
| SPI | `spinew(sck, miso, mosi, hz)`, `spixfer(byte)` |
| NeoPixel (PIO0) | `neoset(pin, count)`, `neopaint(pin, index, r, g, b)`, `neoshow(pin)`, `neoclear(pin)`, `neobright(pin, percent)` |
| Lists / numbers / math | `count(value)`, `push(list, value)`, `whole(value)`, `real(value)`, `text(value)`, `bind(value, low, high)`, `mix(a, b, t)`, `roll(n)`, `sow(seed)`, `root(x)`, `sine(degrees)`, `cosine(degrees)` |
| Built-in Fog helpers | `halo(pin, count, phase)`, `beacon(pin, times, on_ms, off_ms)` |

Pin modes: `look`, `drive`, `rise` (pull-up input), `fall` (pull-down input).

### XIAO RP2040 pin map

| Board label | GPIO | Notes |
|---|---:|---|
| D0 / A0 | 26 | ADC0, PWM5A |
| D1 / A1 | 27 | ADC1, PWM5B |
| D2 / A2 | 28 | ADC2, PWM6A, UART0 TX (alt), I2C0 SDA (alt) |
| D3 / A3 | 29 | ADC3, PWM6B, UART0 RX (alt), I2C0 SCL (alt) |
| D4 / SDA | 6 | software I2C SDA default, PWM3A, I2C1 SDA |
| D5 / SCL | 7 | software I2C SCL default, PWM3B, I2C1 SCL |
| D6 / TX | 0 | UART0 TX console 115200 8N1 |
| D7 / RX | 1 | UART0 RX console |
| D8 / SCK | 2 | SPI0 SCK |
| D9 / MISO | 4 | SPI0 RX (MISO) |
| D10 / MOSI | 3 | SPI0 TX (MOSI) |
| NEOPWR | 11 | active-HIGH power for onboard WS2812 |
| NEOPIX | 12 | onboard WS2812 data (PIO0) |
| LEDR | 17 | onboard red LED, active-LOW, PWM0B |
| LEDG | 16 | onboard green LED, active-LOW, PWM0A |
| LEDB | 25 | onboard blue LED, active-LOW, PWM4B |

All GPIO are 3.3 V only. PWM is fixed at 1 kHz in v0.1.0. Software I2C uses open-drain pads + internal pull-ups. NeoPixel timing uses PIO0 SM0: 4 instructions, 8 MHz side-set clock (CLKDIV 15.625, 10 cycles/bit, 800 kHz WS2812).

## What is implemented where

### Rust workspace

| Crate / folder | Role |
|---|---|
| `crates/s6vm` | `#![no_std]` VM, opcodes 0–36, `Board` trait, pin map, 46 built-ins, math/format helpers, unit tests |
| `crates/s6f0m` | lexer, parser, compiler (S6F1 with relocation fixups), Fog loader, Linux simulator (`MockBoard`), UF2 packer, Arduino converter, CLI (`check`, `run`, `build`, `convert`, `bytecode`, `pins`, `elfbin`) |
| `firmware/rp2040` | `#![no_std]` direct-register RP2040 runtime: boot2, vector table, `.data`/`.bss` init, XOSC→PLL_SYS 125 MHz, UART0, SIO GPIO, PWM, ADC/temp, software I2C, SPI0, PIO0 WS2812, LEDs, reboot |
| `crates/s6f0m-workbench` | Desktop Workbench: Rust host + embedded Stitch desktop UI (`wry`/`tao`/GTK), file dialogs, simulation, multi-ABI-free Linux x86-64 build |
| `crates/s6f0m-android` | `cdylib` JNI bridge (`nativeRun`, `nativeBuildUf2`, `nativeConvert`) linking the same compiler/VM |
| `android/` | Java `MainActivity` (WebView, SAF files, USB detection, CDC serial, 1200-baud touch, PICOBOOT flash erase), manifest, resources, assets |
| `fogs/` | `Halo.fog`, `Beacon.fog`, generated `Thermo.fog` |
| `examples/` | `blink`, `rgb`, `halo`, `halo8`, `adc`, `thermo`, Arduino fixtures and generated `Blink.s6` |
| `design/stitch/` | Original Stitch designs and design system used as the UI source |
| `scripts/build_apk.sh` | aapt2 + javac + d8 + zipalign + apksigner build without Gradle |
| `dist/` | Built APK, desktop app, CLI and example UF2 files |

### Bytecode and limits

- Format `S6F1`: 24-byte header, 16-byte function records, code bytes, string bytes. Jump targets are absolute code addresses after function layout.
- Limits: 200 functions in the budget (callable table up to 256), 48 globals, 12 lists × 32 items, 128 value stack, 192 locals, 16 frames, 768 B static strings + 8×32 B scratch, 32 locals per function.
- Firmware: runtime is placed at flash offset `0x20000` (128 KiB slot); program module follows at `0x10020000`; UF2 family `0xE48BFF56`.

## CLI

```text
s6f0m check <file.s6>                         # compile and print function/bytecode stats
s6f0m run <file.s6> [--pool N] [--no-trace]   # simulate with MockBoard
      [--adc D0=2048] [--input D1=1] [--temp C]
      [--i2c-device 0x18] [--reg 0x18:0x05=0x01] [--uart TEXT]
s6f0m build <file.s6> [-o out.uf2]            # compile + embed RP2040 runtime -> UF2
s6f0m convert <file|dir> [--name Fog] [-o fogs/Fog.fog]
s6f0m bytecode <file.s6> [-o out.s6b]
s6f0m pins
s6f0m elfbin <firmware.elf> runtime/rp2040_runtime.bin
```

`/tmp` build helpers used during development: `s6f0m` CLI `build` embeds `runtime/rp2040_runtime.bin` at compile time. Run `make runtime` after changing firmware sources.

## Building from source

Requirements: Rust (stable, edition 2021), `rustup target add thumbv6m-none-eabi` for firmware, Linux WebKitGTK 4.1 + GTK 3 development packages for the desktop app, and for the APK: Android SDK platform 34 + build-tools 34.0.0, NDK 28.2.13676358, Rust Android targets and JDK 17.

```bash
make test        # cargo test -p s6vm -p s6f0m (20 tests)
make runtime     # firmware ELF -> runtime/rp2040_runtime.bin, rebuild CLI
make dist        # release CLI + desktop app + example UF2 files in dist/
make apk         # Rust JNI for 3 ABIs + Java shell -> dist/S6F0M-Workbench.apk
```

Notes:

- On this machine `/usr/bin/cargo` is the Fedora Rust 1.100 package without the `thumbv6m` target; `~/.cargo/bin/cargo` (rustup) has the target. The Makefile uses `RUSTUP_CARGO` for firmware builds.
- Android build-tools 34’s `d8` (R8 8.2.2) crashes under JDK 25. `scripts/build_apk.sh` needs **JDK 17** on `PATH` (`JAVA_HOME=/tmp/jdk17` in this workspace). The APK is debug-signed; create your own release keystore for distribution.
- No Gradle is used. `scripts/build_apk.sh` runs `aapt2 compile/link`, `javac --release 8`, `d8`, adds `classes.dex` and uncompressed `.so` files to the APK, `zipalign -p 4`, and `apksigner sign`.

## Verified evidence

Checked during this build:

- `cargo test -p s6vm -p s6f0m`: **20 passed, 0 failed** (15 VM tests + 5 toolchain tests).
- Interpreter examples: `rgb.s6` (3 tints logged), `halo.s6` (correct `neopaint (127,237,17)` and `#325e06` frame), `halo8.s6`, `adc.s6` (`duty 50.0122%` at raw 2048), `blink.s6`.
- Converter: `examples/arduino/Thermo.cpp` → `fogs/Thermo.fog` (2 crafts, 0 skipped); `examples/thermo.s6` prints **25.5 °C** for virtual registers `0x01 0x98` and **-10 °C** for `0x1F 0x60`; `Blink.ino` → `examples/generated/Blink.s6` runs with `[hw] knot LEDR drive`, `lume`, `rest`.
- Firmware: `cargo build --release` for `thumbv6m-none-eabi` succeeds; ELF has ARM entry at `0x100001a9`, 256-byte `.boot2` at `0x10000000`, 168-byte vector table at `0x10000100` (initial SP `0x20042000`), 36,004-byte runtime image; `s6f0m build` creates 512–514-block UF2 files with family `0xE48BFF56`.
- Desktop Workbench: `cargo build --release` succeeds (14.0 MB); launched on X11 and captured the screenshot above; `s6f0m-workbench --self-test` reports `run_ok=true log_lines=31 pins=3 functions=50 ram_kb=11.8 uf2_bytes=263168`; jsdom smoke test drove the real HTML with a mock host (editor, Miles, Functions modal, run, XMAO, Memory) with zero page errors.
- Phone UI: same jsdom smoke test passed for `android/assets/index.html`; 430×920 screenshot captured through the desktop WebView preview. `node --check` passes on both app scripts.
- APK: built and signed; `apksigner verify --verbose` reports **Verifies**, with APK Signature Scheme v2 and v3 true (v1/v3.1 false); `aapt dump badging` shows package `com.s6f0m.workbench`, versionName `0.1.0`, minSdk 24, targetSdk 34, label “S6F0M Workbench”; APK contains `classes.dex`, `assets/index.html`, `assets/default.s6` and the three `lib/*/libs6f0m_android.so` libraries.

### Not verified (needs hardware / device)

- **No physical XIAO RP2040 was available.** Firmware clock/peripheral behaviour, UF2 flashing, UART console, PWM, ADC, I2C, SPI, NeoPixel timing, and `reboot` are compiled and structurally checked but not observed on a board.
- **No Android device or emulator was available** (`adb devices` was empty). The APK was not installed or driven on a phone. USB permission flow, USB CDC read/write, 1200-baud touch, PICOBOOT exclusive access/erase and SAF pickers are untested on Android. Use Wipe with caution — it erases the whole 2 MB flash and leaves the board in BOOTSEL.
- Desktop native file dialogs, serial ports, Wipe/BOOTSEL and RPI-RP2 copy were not exercised against hardware. Desktop serial requires a `/dev/ttyACM*` CDC device; S6F0M UF2 firmware itself does not provide CDC.
- The Stitch **phone preview** in the screenshot uses the desktop WebView at 430×920 with a mock phone bridge; the real Android WebView may differ slightly in font rendering and insets.
- Converter coverage is a subset of C++; class fields and arbitrary C++ are intentionally skipped.

## License and credits

MIT — see [LICENSE](LICENSE). RP2040 second-stage bootloader via `rp2040-boot2` (BSD-3-Clause). UI based on the supplied Stitch design system in `design/stitch/`. Built with Rust, `wry`, `tao`, `gtk`, `rfd`, `serialport`, `serde_json`, `jni`; Android build uses SDK build-tools and JDK 17.
