# S6F0M — a small language and workbench for the Seeed Studio XIAO RP2040

![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust)
![Target](https://img.shields.io/badge/target-XIAO%20RP2040%20%C2%B7%20RP2040-1f6feb)
![Bytecode](https://img.shields.io/badge/bytecode-S6F1-93C5FD)
![Version](https://img.shields.io/badge/version-0.5.0-E2E8F0)
![Tests](https://img.shields.io/badge/tests-31%20passing-2ea043)
![License](https://img.shields.io/badge/license-MIT-blue)

S6F0M is a complete, self-contained toolchain for the **Seeed Studio XIAO RP2040**. All source code lives in the core Rust workspace, `firmware/`, `fogs/` and `examples/`. Built files (APK, desktop app, CLI and UF2 files) are attached to the GitHub release, not committed to git.

- a small language with one-word functions, easy beginner words (`Setup`/`Forever`, `let`, `fn`, `if`/`elif`/`otherwise`, `say`, `print`, `sleep`), `State { }` / `Pool { }` entry blocks and `Fog` libraries;
- a Rust compiler that emits its **own bytecode (S6F1)** — no C++, Arduino, Python or PlatformIO output;
- a shared bytecode VM used by the Linux simulator, the RP2040 runtime and the Android app;
- a direct-register RP2040 runtime with **USB CDC** (`2e8a:000a`), auto BOOTSEL on a 1200-baud touch, and a startup serial telemetry line;
- an Arduino/C++ → Fog converter for a practical subset;
- the **Npxlm Fog**: the NPXLM NeoPixel + PWM RGB library converted to S6F0M;
- a **100% pure-Rust desktop S6F0M Workbench** (`eframe` + `egui` + `glow` OpenGL — **zero HTML, zero CSS, zero JS, zero WebView**) with a solid-depth hardware-z-buffered 3D XIAO RP2040, **live editor autocomplete with learned preference ranking**, saved-only project reload, **Stats** tab, interactive **Lights** tab, **Pins** deck, and **PIO1 I2S** tone studio;
- an **Android APK** (Rust JNI core `libs6f0m_android.so` + local gitignored Java `MainActivity.java`/WebView shell).

Release files (also built locally into `dist/`, which is ignored by git):

| File | Size | Purpose |
|---|---:|---|
| `S6F0M-Workbench.apk` | ~2.1 MB | Phone app (v0.2.4 debug-signed, sideload with “Install unknown apps”) |
| `s6f0m-workbench` | ~5.9 MB | Linux x86-64 desktop Workbench (v0.5.0 **100% pure Rust**, live-streaming `@s6 servo`, API/aliases browser, upgraded emblem/window icon, GLSL 3D XIAO) |
| `s6f0m` | ~0.64 MB | CLI: check, run, build UF2, convert, inspect pins/bytecode |
| `*.uf2` | 257–269 KB each | Prebuilt example firmware: blink, rgb, halo, halo8, adc, easy, npxlm, thermo, servo |

## Screenshots

Desktop Workbench (X11, 1920×1000, captured from the running app with the new icon, Stats/Lights tabs and detailed 3D XIAO):

![S6F0M desktop Workbench](docs/screenshots/desktop-workbench-small.png)

Phone UI (430×920, captured with the phone preview mode of the desktop WebView; APK uses the same HTML/CSS/JS):

![S6F0M phone Workbench](docs/screenshots/phone-workbench-small.png)

## Quick start

```bash
# Run an example on the built-in simulator (no board needed)
dist/s6f0m run examples/rgb.s6 --pool 1
dist/s6f0m run examples/npxlm.s6 --pool 1 --no-trace

# Compile and simulate with the desktop Workbench
dist/s6f0m-workbench

# Build firmware for a real board
dist/s6f0m build examples/npxlm.s6 -o npxlm.uf2
# Plug in the XIAO. Press Flash & Run in the Workbench, or hold BOOT and copy the UF2 to RPI-RP2.
```

> S6F0M v0.2 firmware exposes **USB CDC** as `Seeed Studio XIAO RP2040` (VID `0x2e8a`, PID `0x000a`). It sends `yell`/`print` text over USB and mirrors it to UART0 on D6/TX + D7/RX. Opening the USB port at **1200 baud** makes the board reboot into BOOTSEL (`RPI-RP2`) by itself. At startup it prints a banner and a hidden telemetry line with RAM, module size and function count.

## S6F0M Workbench (desktop — 100% Pure Rust)

The desktop app (`crates/s6f0m-workbench`) is built entirely in **pure Rust** using `eframe` 0.29 + `egui` 0.29 + `glow` 0.14 (OpenGL) + `image` 0.25. There is **zero HTML, zero CSS, zero JavaScript, and zero WebView (`wry`/`tao`/`gtk`)** anywhere in the crate or repository. Fonts (`JetBrains Mono`, `Plus Jakarta Sans`, `Space Grotesk`), icons, emblem, 9 examples, and 5 Fogs are embedded straight into the binary for offline use.

- **Header:** emblem, `S6F0M v0.5.0`, live pulsing USB badge, centered machined vector-icon transport (**Flash & Run** with live error gate, soft glow, and triangle → spinner animation, **Simulate**, **UF2**, **Serial**), **API** reference modal (searchable functions, keywords, aliases & Fog crafts), **Keys**, and **Miles** menu (outside-click dismiss).
- **Editor & Live Autocomplete:** custom syntax highlighter, clickable line-number breakpoint gutter, error-line highlighting, formatter, `#` comment toggle, Find, Go to Line, and **live inline ghost text + floating suggestion popup** (`EASY`/`KW`/`FN`/`PIN`/`FOG`/`VAR` badges, `Tab`/`Enter` accept, `↑↓` pick, `Esc` dismiss, click accept). The toolbar **`Auto: Smart | Easy | Classic | Funcs`** menu changes completion ranking preference and learns your accepted frequency in `~/.config/s6f0m/autocomplete.json` (with **Reset learned**).
- **Saved-only project reload:** only explicitly saved files reload on launch (`state.json` `path`). Unsaved drafts and stale `last.mfbs` files are discarded on startup, and starting a new/example file never overwrites a previously saved file.
- **Solid-Depth OpenGL 3D XIAO RP2040 (`src/xiao3d.rs`):** true hardware-z-buffered (`depth_buffer: 24`) procedural 3D triangle mesh with a chamfered matte-obsidian PCB slab, brushed-aluminum USB-C shell with real recessed hollow port cavity + inner tongue, raised NeoPixel bezel + 3D glowing hemispherical dome, raised metallic BOOT/RST buttons, matte RP2040 silicon block, glowing RGB LED bar, 14 wraparound gold castellations covering top+edge+bottom, and extruded back-face SWD/BAT pads. Shaded with Blinn-Phong + rim + Fresnel GLSL, inertia drag-to-orbit, scroll zoom, `3D`/`Front`/`Back`/`Side` presets, clickable 3D pads/LEDs, and 360° perspective-projected labels that fade smoothly edge-on.
- **Inspector tabs:** **Lights** (segmented Onboard RGB/NeoPixel toggle, smooth gradient Hue/Sat/Light sliders, 8 jewel presets, live `@s6 light`), **Pins** (rate-limited `100 ms/pin`, `8 cmds/s` Input/Output deck with strict mutual exclusion; Output has **Voltage** `0.00–3.30 V`, **PWM** `0–100%` duty, and **Servo** `0°–180°` angle gauge + live-streaming `@s6 servo` slider bar sub-tabs with pin-aware status), **I2S** (PIO1 stereo tone studio with live waveform preview and pin locking), **Memory**, **Stats**, and **Sim I/O**.
- **Console & REPL:** filter chips (`All`/`Out`/`HW`/`USB/Sys`/`Err`), log search, timestamps, export, and `s6f>` REPL with serial passthrough and safe recursive-descent math evaluation.
- **Keyboard shortcuts:** `Ctrl+Enter` / `F5` run, `Shift+F5` halt, `F10` step, `Ctrl+R` reset & run, `Ctrl+S` save, `Ctrl+Shift+S` save as, `Ctrl+O` open, `Ctrl+N` new, `Ctrl+B` build UF2, `Ctrl+F` find, `Ctrl+G` go to line, `Ctrl+E` toggle explorer, `Ctrl+/` toggle `#` comment, `F1` shortcuts, `Esc` dismiss autocomplete/modal.
- **Single instance:** Unix socket (`$XDG_RUNTIME_DIR/s6f0m-workbench.sock`, or `/tmp/s6f0m-workbench-$USER.sock`); set `S6F0M_MULTI=1` for multiple windows.

Debug flags & env vars: `s6f0m-workbench --self-test`, `--boards`, `--touch [port]`, `--flash <uf2>`, `--serial-listen <port> [ms]`, `S6F0M_TAB=lights|pins|i2s|memory|stats|sim`, `S6F0M_VIEW=tilt|front|back|side`.

### Boards, serial and wipe on desktop

- Every 5 seconds the Rust host scans `/sys/bus/usb/devices` and `/sys/class/tty` for all connected USB devices. XIAO candidates are Raspberry Pi VID `0x2e8a`, Seeed VID `0x2886`, or names containing XIAO / RP2040 / Seeed.
- **Miles → Boards & USB** lists XIAO devices first, then every connected USB device. The header badge shows `XIAO · /dev/ttyACM0`, `BOOTSEL · RPI-RP2`, or `No XIAO found`.
- **Serial Monitor** opens the selected `/dev/ttyACM*` (or `ttyUSB*`) port at 115200 8N1 and streams lines into the UART log.
- **Wipe / BOOTSEL:** selected CDC port gets a 1200-baud touch to enter BOOTSEL. Then **Copy UF2 to RPI-RP2** lets you pick a `.uf2`; the host copies it to the detected `RPI-RP2` mount, which erases and reprograms the board. **Miles → Flash to XIAO** (and the header **Flash & Run** button) do the full path: build UF2, touch at 1200 baud if the board is on CDC, wait for `RPI-RP2`, copy. Manual fallback: hold BOOT while plugging USB.

Linux startup: when `DISPLAY` is set, the app selects `GDK_BACKEND=x11` (XWayland) unless you set `GDK_BACKEND` yourself. It also sets `WEBKIT_DISABLE_COMPOSITING_MODE=1` and `WEBKIT_DISABLE_DMABUF_RENDERER=1` when unset. These defaults avoid the missing or blank WebKit window seen with the native Wayland/compositing path in this VM. Set `GDK_BACKEND=wayland` explicitly to force native Wayland.

## S6F0M Workbench (Android APK)

The release APK (about 6.6 MB, minSdk 24, targetSdk 34, ABIs `arm64-v8a`, `armeabi-v7a`, `x86_64`) is signed with the standard Android debug key — install it by enabling “Install unknown apps” for your file manager. Android build files are local-only and not tracked in git; the APK is attached to the release.

- **UI:** the phone design (header, Run/Halt/Step/Reset transport, S6F0M / Runner / 3D XIAO / XMAO / Memory tabs, 3D board, pin selector) with a **Miles** button and the new app icon. Phone-only additions: live USB badge, editor in the S6F0M tab, animated bottom-sheet pop-ups, reduced-motion support.
- **Miles pop-ups:** Open, Save, Save As, Convert Library, Save Logs, Boards & USB, Serial Monitor, Wipe, Build UF2, Functions (category chips), Docs.
- **Rust core:** `libs6f0m_android.so` (crate `crates/s6f0m-android`, JNI) runs the real compiler, VM, simulator, UF2 builder and C++ converter on the phone. `Run` executes two Pool passes and updates Memory, XMAO and the UART log. `Build UF2` compiles and saves a `.uf2` through Android’s document picker.
- **Files:** `.mfbs` open/save uses the Storage Access Framework (`ACTION_OPEN_DOCUMENT` / `ACTION_CREATE_DOCUMENT`); current content is auto-saved to `filesDir/last.mfbs` and reopens on launch.
- **Automatic USB recognition:** `UsbManager.getDeviceList()` is scanned every 4 seconds; every connected USB device is listed in Boards & USB, with XIAO RP2040 devices highlighted and marked `SERIAL` or `BOOTSEL`.
- **Serial Monitor:** custom CDC-ACM USB host implementation (bulk endpoints, line coding 115200 8N1, DTR/RTS) for CDC firmware, including S6F0M v0.2 UF2 firmware (`Seeed Studio XIAO RP2040`, `2e8a:000a`).
- **Wipe:** if the board is on CDC, the app sends the 1200-baud touch; S6F0M v0.2 firmware reboots into BOOTSEL by itself. The app then finds the BOOTSEL device (`2e8a:0003`), claims the PICOBOOT interface (`0xff/0/0`), sends `EXCLUSIVE_ACCESS` and `FLASH_ERASE` for 512 × 4 KB sectors from `0x10000000`, and leaves the board in BOOTSEL. Android has no mass-storage driver for RPI-RP2, so flashing a UF2 after the wipe needs a computer or another tool.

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

- `State { }` runs once at startup. `Pool { }` loops after State. Easy words also work: `Setup`/`Start`, `Forever`, `let`, `fn`, `if`/`when`/`elif`/`otherwise`, `repeat`, `until`, `loop`, `break`, `continue`, `return`, `say`/`print`, `sleep`/`wait`/`delay`, `mode(pin, output)`, `on`/`off`, `&&`/`||`/`!`, `x++`/`x--`.
- Numbers are `f32`; booleans are `1` / `0`. Unit suffixes: `ms` (milliseconds), `s` (seconds × 1000), `k` (× 1000).
- `hold x = value` declares a variable; assignment is `x = value`.
- `when cond { } ... otherwise { }` — conditional.
- `while cond { }` — loop.
- `ring count as i { }` — repeat from 0.
- `craft name(a, b) { ... give value }` — one-word helper function. `give` returns.
- `Fog Name { craft fn(...) { ... } }` + `use Name` — library.
- Comments start with `#`.

Detailed notes: [docs/LANGUAGE.md](docs/LANGUAGE.md).

### Npxlm Fog (NPXLM for S6F0M)

The **NPXLM** library is converted to S6F0M as the built-in Fog `Npxlm` (`fogs/Npxlm.fog`). It gives the same easy named colours and hue rainbows for **both** onboard LEDs:

```s6
use Npxlm

Setup {
  pxlcolor("cyan")        # onboard NeoPixel: red green blue white yellow purple cyan orange
  pwmwrite(80, 10, 50)    # onboard PWM RGB LED, each channel 0..100
}

Pool {
  pxlrgb(5, 2)            # NeoPixel hue rainbow: speed 5, 2 seconds
  pwmrgb(5, 2)            # PWM RGB hue rainbow: speed 5, 2 seconds
  pxlcolor("green")
  pwmcolor("orange")
  rest(1000)
}
```

| NPXLM class | S6F0M crafts (use `Npxlm`) |
|---|---|
| `pxl` NeoPixel | `pxlpin(power, data)`, `pxlraw(r, g, b)`, `pxlwrite(r, g, b)`, `pxlshow(pin, r, g, b)`, `pxlcolor(name)`, `pxloff()`, `pxlrgb(speed, seconds)` |
| `pxlp` PWM RGB | `pwmwrite(r, g, b)`, `pwmcolor(name)`, `pwmoff()`, `pwmrgb(speed, seconds)`, `pwmcustom(rpin, gpin, bpin, r, g, b)` |

`pxlwrite`/`pxlcolor` drive the onboard WS2812 through PIO0 at 800 kHz, GRB order, with NEOPWR (GPIO11) powered. `pwm*` drive the common-anode onboard RGB LED through hardware PWM; `tint()` applies the active-LOW polarity. Colour names are lowercase. See `examples/npxlm.s6`. The full reference is in [docs/LANGUAGE.md](docs/LANGUAGE.md#npxlm-fog-converted-from-npxlm).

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

### Built-in functions (48) + 21 Fog helpers = 69 API functions

A normal program with State + Pool uses **71 / 200** functions. With `use Servo` (5 crafts) it uses **76 / 200**; with `use Thermo` (2 crafts) it uses **73 / 200**; with `use Npxlm` (12 crafts) it uses **83 / 200**. Every native name is a single new word, chosen not to collide with common built-ins.

| Group | Functions |
|---|---|
| GPIO | `knot(pin, mode)`, `lume(pin, on)`, `grab(pin)`, `flip(pin)`, `blink(pin, times, on_ms, off_ms)` |
| PWM / Servo / RGB | `glow(pin, percent)`, `dim(pin)`, `fade(pin, from, to, ms)`, `tint(r, g, b)`, `servo(pin, angle)`, `servooff(pin)` |
| Analog / timing | `sense(pin)`, `volt(pin)`, `fever()`, `rest(ms)`, `tick()`, `mote()`, `reboot()` |
| Console / UART | `yell(value, ...)`, `uartopen(tx, rx, baud)`, `uartput(byte)`, `uartget()`, `uarttext(text)` |
| I2C | `wire(sda, scl, hz)`, `tell(addr, byte, ...)`, `fetch(addr, reg, count)`, `hear(addr, count)`, `ping(addr)`, `sniff()` |
| SPI | `spinew(sck, miso, mosi, hz)`, `spixfer(byte)` |
| NeoPixel | `neoset(pin, count)`, `neopaint(pin, index, r, g, b)`, `neoshow(pin)`, `neoclear(pin)`, `neobright(pin, percent)` |
| Lists / numbers / math | `count(value)`, `push(list, value)`, `whole(value)`, `real(value)`, `text(value)`, `bind(value, low, high)`, `mix(a, b, t)`, `roll(n)`, `sow(seed)`, `root(x)`, `sine(degrees)`, `cosine(degrees)` |
| Built-in Fogs (all 5 pure S6F0M) | `Halo` (`halo`), `Beacon` (`beacon`), `Thermo` (`begin`, `readtempc`), `Servo` (`attach`, `center`, `steer`, `sweep`, `detach`), `Npxlm` (12 crafts — see [Npxlm Fog](#npxlm-fog-npxlm-for-s6f0m)) |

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

All GPIO are 3.3 V only. PWM defaults to 1 kHz (`PWM_BASE + 0x14 * slice`, DIV 125, TOP 999, global enable `PWM_BASE + 0xA0`) and automatically switches a slice to **50 Hz (`TOP 19999`, `500..2400 µs` pulse)** when `servo(pin, angle)` is active — restoring 1 kHz once `servooff(pin)` detaches all servos on that slice. Software I2C uses true open-drain pads (`OD=0`, `PUE=1`, OE toggled) + internal pull-ups. NeoPixel timing uses PIO0 SM0 with a 12-cycle/bit WS2812 program (`0x6321, 0x1223, 0x1400, 0xa442`) at 9.6 MHz (`CLKDIV = (13 << 16) | (5 << 8)` → 800 kHz, `T0H = 312.5 ns`, `T0L = 937.5 ns`, `T1H = 833.3 ns`, `T1L = 416.7 ns`), strong drive (`DRIVE=3`, 12 mA) on `NEOPWR` (GPIO11, 5 ms POR settle) and `NEOPIX` (GPIO12), and `SM0_PINCTRL` configured with both `SIDESET_COUNT=1`/`SIDESET_BASE=pin` and **`SET_COUNT=1`/`SET_BASE=pin`** so `SET PINDIRS, 1` drives the data line properly. `ADC_CS` uses `START_ONCE` (`1 << 2`) and `TS_EN` (`1 << 1`).

Easy zero-budget aliases and shortcuts compiled straight to existing VM natives (keeping the 69 API function budget unchanged): `neo(r, g, b)`, `neooff()`, `rgb(r, g, b)`, `rgboff()`, `blinkled(n, on, off)`, `on(pin)`, `off(pin)`, `println`/`log`, `millis`/`ms`, `micros`/`us`, `reset`/`restart`, `pwm`, `servowrite`/`servoangle`/`turn`, `servodetach`/`servostop`, `adc`/`analog`, `mv`/`voltage`, `temp`/`celsius`, `len`/`size`, `append`/`add`, `int`/`trunc`, `float`/`num`, `str`/`string`, `clamp`/`limit`, `lerp`, `i2cinit`/`i2cwrite`/`i2cread`/`i2craw`/`i2cping`/`i2cscan`, `spiinit`/`spisend`, and `pixinit`/`pixset`/`pixshow`/`pixclear`/`pixbright`.

Workbench v0.5.0 is a **100% pure-Rust native desktop application** (`eframe` + `egui` + `glow` OpenGL, zero HTML/CSS/JS/WebView) integrating all **9 examples** (including `servo.s6`), all **5 pure-S6F0M Fogs** (`Halo`, `Beacon`, `Npxlm`, `Thermo`, `Servo`), full **Functions, Keywords & Aliases** reference modal (covering `State`/`Setup`, `Pool`/`Forever`, `ring`/`repeat`, `during`/`while`/`until`/`loop`, `when`/`if`/`elif`/`otherwise`, operators, pin/mode aliases, Servo, and all Fog crafts), embedded TTF fonts offline with a subtle skeuomorphic Titanium & Obsidian UI, live error-gated **Flash & Run** (vector triangle → circling spinner), onboard RGB + NeoPixel **Lights** controls, a **true solid-depth hardware-z-buffered OpenGL 3D XIAO RP2040** (`src/xiao3d.rs`), **live editor autocomplete with learned preference ranking**, **saved-only project reload**, a rate-limited **Pins** deck with **`Voltage | PWM | Servo`** (`0°–180°` angle gauge + live-streaming `@s6 servo` slider bar) sub-tabs, and a **PIO1** 16-bit stereo **I2S** tone studio.

USB CDC live protocol (`115200 8N1`):
- `@s6 light rgb|neo R G B` · `@s6 run` · `@s6 info`
- `@s6 pin in|out|off D0..D10 [0..3300 mV]` · `@s6 pin off all` · `@s6 pin poll` (rate limit: `100 ms/pin`, max `8 cmds/s`, poll `180 ms`)
- `@s6 servo D0..D10 <0..180>` · `@s6 servo off D0..D10` (50 Hz PWM, `500..2400 µs` pulse, rate-limited with mutual exclusion vs Input & I2S)
- `@s6 i2s start <preset> <rate> <freq> <vol> <sine|square|saw>` · `@s6 i2s stop` (rate limit: `150 ms`; locks preset pins from Input/Output while active)

## What is implemented where

### Rust workspace

| Crate / folder | Role |
|---|---|
| `crates/s6vm` | `#![no_std]` VM, opcodes 0–36, `Board` trait, pin map, 48 built-ins (incl. `servo`/`servooff`), math/format helpers, unit tests |
| `crates/s6f0m` | lexer, parser, compiler (S6F1 with relocation fixups), Fog loader (5 built-in Fogs), Linux simulator (`MockBoard`), UF2 packer, Arduino converter, CLI (`check`, `run`, `build`, `convert`, `bytecode`, `pins`, `elfbin`) |
| `firmware/rp2040` | `#![no_std]` direct-register RP2040 runtime: boot2, vector table, `.data`/`.bss` init, XOSC→PLL_SYS 125 MHz, UART0, SIO GPIO, 1 kHz PWM + 50 Hz servo PWM, ADC/temp, software I2C, SPI0, PIO0 WS2812, PIO1 I2S, LEDs, reboot |
| `crates/s6f0m-workbench` | **100% pure-Rust** Desktop Workbench (`eframe` + `egui` + `glow` OpenGL 3D, embedded TTF fonts & assets, live autocomplete, zero HTML/CSS/JS/WebView) |
| `crates/s6f0m-android` | `cdylib` JNI bridge (`nativeRun`, `nativeBuildUf2`, `nativeConvert`) linking the same compiler/VM |
| `android/` | Local gitignored Java `MainActivity` (WebView, SAF files, USB detection, CDC serial, 1200-baud touch, PICOBOOT flash erase), manifest, resources, assets |
| `fogs/` | `Halo.fog`, `Beacon.fog`, `Npxlm.fog` (NPXLM conversion), `Thermo.fog`, `Servo.fog` (all built-in S6F0M Fogs) |
| `examples/` | `blink`, `rgb`, `halo`, `halo8`, `adc`, `easy`, `npxlm`, `thermo`, `servo`, Arduino fixtures and generated `Blink.s6` |
| `scripts/build_apk.sh` | aapt2 + javac + d8 + zipalign + apksigner build without Gradle |

Local-only build folders (ignored by git, not in the repository): `design/` (Stitch UI source), `android/` (Java shell, manifest, resources and local pre-generated assets) and `dist/` (built APK, desktop app, CLI and UF2 files). The repository itself contains zero HTML, CSS, or JavaScript files.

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

Workbench debug flags: `s6f0m-workbench --self-test`, `--boards`, `--touch [port]`, `--flash <uf2>`, `--serial-listen <port> [ms]`. Set `S6F0M_TAB=lights|pins|i2s|memory|stats|sim` and `S6F0M_VIEW=tilt|front|back|side` to open a tab/camera angle at startup.

`/tmp` build helpers used during development: `s6f0m` CLI `build` embeds `runtime/rp2040_runtime.bin` at compile time. Run `make runtime` after changing firmware sources.

## Building from source

Requirements: Rust (stable, edition 2021), `rustup target add thumbv6m-none-eabi` for firmware, Linux WebKitGTK 4.1 + GTK 3 development packages for the desktop app, and for the APK: Android SDK platform 34 + build-tools 34.0.0, NDK 28.2.13676358, Rust Android targets and JDK 17.

```bash
make test        # cargo test -p s6vm -p s6f0m (21 tests)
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

- `cargo test -p s6vm -p s6f0m`: **21 passed, 0 failed** (16 VM tests + 5 toolchain tests).
- Interpreter examples: `rgb.s6` (3 tints logged), `easy.s6` (prints ticks, `halfway`, `done counting`), `halo.s6`, `halo8.s6`, `adc.s6` (`duty 50.0122%` at raw 2048), `blink.s6`.
- Npxlm Fog: `s6f0m check examples/npxlm.s6` reports **74/200 functions**, 15 VM functions, 1 global, 3,083 code bytes; `s6f0m run examples/npxlm.s6 --pool 1 --no-trace` prints the banner and ends with no error. Direct checks: `pxlcolor("red")` → `neopaint NEOPIX[0] = (255, 0, 0)`, `pxlraw(0, 255, 0)` → `(0, 255, 0)`, `pxlwrite(100, 50, 0)` → `(255, 127, 0)`, `pwmcolor("blue")` → `LEDB 100%`, `pwmwrite(100, 0, 0)` → `LEDR 100%`.
- Converter: `examples/arduino/Thermo.cpp` → `fogs/Thermo.fog` (2 crafts, 0 skipped); `examples/thermo.s6` prints **25.5 °C** for virtual registers `0x01 0x98` and **-10 °C** for `0x1F 0x60`; `Blink.ino` → `examples/generated/Blink.s6` runs with `[hw] knot LEDR drive`, `lume`, `rest`.
- Firmware: `cargo build --release` for `thumbv6m-none-eabi` succeeds; runtime image is **47,664 bytes** including USB CDC, auto BOOTSEL, live LED commands, startup telemetry and PIO safety timeouts. `s6f0m build` creates UF2 files with family `0xE48BFF56`.
- Hardware XIAO RP2040: detected on USB as `2e8a:000a Seeed Studio XIAO RP2040` at `/dev/ttyACM0`. Flashed `easy.uf2` by copying to the `RPI-RP2` drive. USB serial read returned the banner `S6F0M RP2040 runtime v0.2 · USB CDC 2e8a:000a` and the hidden line `[s6f0m] auto serial: USB CDC 115200 · 1200-baud touch = BOOTSEL · RAM 11.6 KB / 264 KB · module 0.4 KB · functions 3/200`, followed by `S6F0M easy syntax is alive`, `tick 1`, `still blinking`, `halfway`, `done counting` and more ticks. On the fixed runtime the boot line shows `RAM 11.6 KB / 264 KB · module 3.4 KB · functions 15/200` and the Npxlm banner `NPXLM on S6F0M: NeoPixel + PWM RGB`.
- Firmware hang found and fixed: the first Npxlm UF2 froze the board in `neo_show` because the PIO wait loops never called `usb_poll` and the PIO `EXECCTRL` value had `SIDE_EN` set for a mandatory 1-bit side-set. `EXECCTRL` is now `0x0000_3000` (matching `sm_config_sideset(&c, 1, false, false)` / NPXLM), and the TX-full / frame-done waits poll USB and time out with an error instead of wedging. After the fix, a 20-second continuous Npxlm run produced no error and still answered live USB commands.
- Automatic BOOTSEL and repeat flashing: `s6f0m-workbench --touch /dev/ttyACM0` on running v0.2 firmware makes the board appear as `2e8a:0003 Raspberry Pi RP2 Boot` with `/run/media/kairo/RPI-RP2` mounted, without pressing BOOT. `s6f0m-workbench --flash` now retries a slow to mount / briefly read-only RPI-RP2 volume, retries the touch, and waits longer for the FAT mount. Three back-to-back touch → flash cycles (`269,312` bytes each) all succeeded and returned the board to `2e8a:000a`.
- Live LED commands: sent `@s6 light rgb 255 0 0`, `@s6 light neo 0 255 0`, `@s6 light rgb 12 34 210`, `@s6 light neo 20 40 200` and `@s6 run` over `/dev/ttyACM0` (both with an open non-blocking port and with the host's open/write/close pattern). Serial replies were `[s6f0m] live rgb 255 0 0`, `[s6f0m] live neo 0 255 0`, `[s6f0m] live rgb 12 34 210`, `[s6f0m] live neo 20 40 200` and `[s6f0m] live off, program resumed`, with no PIO stall or runtime error.
- Hardware LEDs: the NeoPixel PIO program (`0x6221, 0x1123, 0x1400, 0xa442`), `PINCTRL`, clock divider and `EXECCTRL` now match NPXLM / pico-examples, PWM slice registers use `PWM_BASE + 0x14 * slice` plus global `PWM_EN` at `0xA0`, and `neo_show` completes without timeout on hardware. **The assistant did not see the LEDs or measure colour, brightness or PWM timing with an instrument**; confirm the live colours, cyan/purple start, rainbows and steady red/green/blue/white on the physical board.
- Desktop Workbench: release build succeeds; launched on X11 and captured screenshots (new icon, badge `XIAO · /dev/ttyACM0`, Stats and Lights tabs, thick 3D XIAO with extruded USB-C/RP2040/flash/crystal). The first 3D screenshot showed the back face because WebKitGTK did not cull it; face visibility is now switched at 90° by camera angle and the re-captured screenshot shows the front correctly. `s6f0m-workbench --self-test` passes (`run_ok=true`, `lights_ok=true`).
- Phone UI: 430×920 screenshot captured through the desktop WebView preview; `node --check` passes on both app scripts.
- APK: rebuilt and signed; `apksigner verify --verbose` reports **Verifies**, with v2 and v3 true; `aapt dump badging` shows package `com.s6f0m.workbench`, versionName `0.1.0`, minSdk 24, targetSdk 34, label “S6F0M Workbench”. The APK contains the new launcher icon, `classes.dex`, `assets/index.html`, `assets/default.s6` and the three `lib/*/libs6f0m_android.so` libraries.

### Not verified (needs hardware / device)

- **Visual LED output:** the assistant did not see the onboard NeoPixel or RGB LED with its own eyes or measure them with a meter. Colour, brightness and 800 kHz / 1 kHz timing are checked against NPXLM and pico-sdk register values, not measured.
- Other firmware peripherals (ADC, I2C, SPI, UART mirror, `reboot`) and the hardware Flash & Run button click were not exercised end to end. Host `--touch` and `--flash` were exercised directly.
- **No Android device or emulator was available** (`adb devices` was empty). The APK was not installed or driven on a phone. USB permission flow, Android USB CDC read/write, 1200-baud touch, PICOBOOT exclusive access/erase and SAF pickers are untested on Android. Use Wipe with caution — it erases the whole 2 MB flash and leaves the board in BOOTSEL.
- Desktop native file dialogs and GTK shortcut key injection were not exercised. The single-instance socket was verified earlier (second launch raises the first window and exits).
- The **phone preview** in the screenshot uses the desktop WebView at 430×920 with a mock phone bridge; the real Android WebView may differ slightly in font rendering and insets.
- Converter coverage is a subset of C++; class fields and arbitrary C++ are intentionally skipped.

## License and credits

MIT — see [LICENSE](LICENSE). RP2040 second-stage bootloader via `rp2040-boot2` (BSD-3-Clause). UI based on the supplied Stitch design system. `fogs/Npxlm.fog` is a conversion of [Vikalp-Sharma/NPXLM](https://github.com/Vikalp-Sharma/NPXLM) (NeoPixel + PWM RGB library by Vikalp Sharma; see that repository for its license). App icon from the supplied image. Built with Rust, `wry`, `tao`, `gtk`, `rfd`, `serialport`, `serde_json`, `jni`; Android build uses SDK build-tools and JDK 17.

---

# The S6F0M Book: a beginner manual

This book teaches S6F0M from zero. Read it in order. Each chapter is short. Type the examples and run them. You do not need to know C++ or Arduino.

## Chapter 1. What you need

- A computer with Linux (the desktop Workbench is a Linux x86-64 app).
- A Seeed Studio XIAO RP2040 board.
- A USB-C data cable. Some cables only charge. Use a cable that sends data.
- Optional: an Android phone for the APK.

Install these from the GitHub release: `s6f0m` (command line), `s6f0m-workbench` (desktop app), `S6F0M-Workbench.apk` (phone app), and the `.uf2` example files.

The source code has these main parts:

- `crates/s6vm`: the virtual machine. It runs S6F0M bytecode.
- `crates/s6f0m`: the lexer, parser, compiler, simulator, UF2 builder, converter and CLI.
- `crates/s6f0m-workbench`: the desktop Workbench.
- `firmware/rp2040`: the runtime that runs on the XIAO RP2040.
- `fogs/`: ready-made libraries. `Npxlm.fog` is the NPXLM LED library.
- `examples/`: small programs you can run and copy.

## Chapter 2. Your first program

Open a terminal in the project folder. Run the simulator:

```bash
dist/s6f0m run examples/blink.s6 --pool 1
```

The simulator prints `[hw]` lines. They show what the board will do. No board is needed.

Every program has two parts:

```s6
State {
  yell("Hello from the XIAO")
}

Pool {
  rest(1000ms)
}
```

`State` runs one time at power-up. `Pool` repeats forever after `State`. `yell` prints text to the console. `rest(1000ms)` waits one second.

Now start the desktop app:

```bash
dist/s6f0m-workbench
```

The editor opens with a demo program. Press **Flash & Run** (top button) or `Ctrl+Enter`. The app simulates the program. If a board is connected, it also builds a UF2 file, puts the board into boot mode, copies the file, and restarts the board.

## Chapter 3. Easy words

S6F0M has friendly words for beginners. They compile to the same bytecode, so they cost no extra functions.

| Easy word | Same as | What it does |
|---|---|---|
| `Setup { }` | `State { }` | Runs once at start |
| `Forever { }` | `Pool { }` | Repeats forever |
| `let x = 0` | `hold x = 0` | Makes a variable |
| `fn name(a) { }` | `craft name(a) { }` | Makes a function |
| `if` / `elif` / `otherwise` | `when` | Chooses a branch |
| `repeat 4 { }` | `ring 4 { }` | Repeats a block |
| `until x > 5 { }` | `while not` | Repeats until true |
| `loop { }` | `while 1 { }` | Repeats forever |
| `break` / `continue` | `halt` / `skip` | Leaves or skips a loop |
| `return` | `give` | Returns from a function |
| `say(...)` / `print(...)` | `yell(...)` | Prints a line |
| `sleep(ms)` / `wait(ms)` | `rest(ms)` | Waits |
| `mode(pin, output)` | `knot(pin, drive)` | Sets the pin mode |
| `x++` / `x--` | `x += 1` / `x -= 1` | Adds or subtracts one |
| `&&`, `||`, `!` | `and`, `or`, `not` | Logic operators |

Pin short names: `LED` means `LEDR` (the red channel of the onboard RGB LED). `NEOPIXEL` means `NEOPIX`. Mode words: `input`, `output`, `pullup`, `pulldown`. Boolean words: `on`/`off`, `true`/`false`, `yes`/`no`, `high`/`low`.

Here is a full easy program (`examples/easy.s6`):

```s6
let ticks = 0

Setup {
  say("S6F0M easy syntax is alive")
  mode(LED, output)
}

Forever {
  ticks++
  on(LED)
  print("tick", ticks)
  sleep(500ms)
  off(LED)
  if ticks > 3 && ticks < 6 {
    print("halfway")
  } elif ticks == 6 {
    print("done counting")
  } otherwise {
    print("still blinking")
  }
  sleep(500ms)
}
```

## Chapter 4. Variables, numbers and text

Use `let` (or `hold`) to make a variable:

```s6
let count = 0
let name = "XIAO"
let half = 50 / 2
count = count + 1
```

Numbers are 32-bit decimal numbers. You can write `1`, `2.5`, `0x1F`, `100k`, `600ms`, `2s` (`2s` becomes 2000, so it works with `rest(2s)`). Truth is `1` or `0`. Non-zero numbers are true.

Math operators: `+ - * / %`. Compare with `== != < <= > >=`. Logic: `and`, `or`, `not`, or `&&`, `||`, `!`.

Text sits inside double quotes. Text has a small limit: 768 bytes of fixed strings for one program. Use short messages.

A list holds numbers:

```s6
let data = [10, 20, 30]
push(data, 40)
yell(count(data))
yell(data[0])
```

There are 12 lists. Each list holds up to 32 numbers.

## Chapter 5. Decisions and loops

```s6
let x = 0
repeat 5 {
  x++
  if x == 2 {
    continue
  }
  if x == 5 {
    break
  }
  yell("x is", x)
}

while x < 8 {
  x++
}

until x == 10 {
  x++
}
```

`repeat N { }` runs N times from 0. Add `as i` to see the counter: `repeat 4 as i { yell(i) }`.

`while cond { }` runs while the condition is true. `until cond { }` runs while the condition is false. `loop { }` runs forever. Use `break` to leave a loop and `continue` to jump to the next pass.

## Chapter 6. Functions and Fogs

A `craft` (or `fn`) is a small helper function:

```s6
craft blinkfast(pin, times) {
  blink(pin, times, 40, 40)
}

Setup {
  blinkfast(LEDB, 3)
}
```

Names are single lowercase words. Parameters and local variables share a limit of 32 per function. Use `give` (or `return`) to send a value back:

```s6
craft double(n) {
  give n * 2
}
```

A **Fog** is a library of functions. Use a built-in Fog with `use Name`:

- `Halo`: `halo(pin, count, phase)` paints a rainbow into a NeoPixel strip buffer.
- `Beacon`: `beacon(pin, times, on_ms, off_ms)` blinks a pin.
- `Npxlm`: the NPXLM LED library converted to S6F0M. See Chapters 8 and 9.
- `Thermo`: MCP9808-style I2C temperature sensor helper (`begin`, `readtempc`).
- `Servo`: 50 Hz hobby servo library (`attach`, `center`, `steer`, `sweep`, `detach`).

You can also make your own Fog file `fogs/MyFog.fog`:

```s6
Fog MyFog {
  craft twice(n) {
    give n * 2
  }
}
```

Then write `use MyFog` at the top of your program. Every helper counts toward the 200-function budget. A plain program with State and Pool uses 71 functions. With `use Servo` it uses 76; with `use Npxlm` it uses 83.

## Chapter 7. The pins on the XIAO RP2040

The board has small pins with labels. S6F0M uses the same names:

| Label | GPIO | Use |
|---|---:|---|
| D0 / A0 | 26 | Analog input, digital I/O, PWM, I2C1 SDA (alt) |
| D1 / A1 | 27 | Analog input, digital I/O, PWM, I2C1 SCL (alt) |
| D2 / A2 | 28 | Analog input, digital I/O, PWM, UART TX (alt) |
| D3 / A3 | 29 | Analog input, digital I/O, PWM, UART RX (alt) |
| D4 / SDA | 6 | Software I2C data (default), PWM |
| D5 / SCL | 7 | Software I2C clock (default), PWM |
| D6 / TX | 0 | UART0 transmit |
| D7 / RX | 1 | UART0 receive |
| D8 / SCK | 2 | SPI clock |
| D9 / MISO | 4 | SPI data in |
| D10 / MOSI | 3 | SPI data out |
| NEOPWR | 11 | Power for the onboard NeoPixel (HIGH = on) |
| NEOPIX | 12 | Data for the onboard NeoPixel |
| LEDR | 17 | Red channel of the onboard RGB LED (low = on) |
| LEDG | 16 | Green channel of the onboard RGB LED (low = on) |
| LEDB | 25 | Blue channel of the onboard RGB LED (low = on) |

All pins are 3.3 V. Do not put 5 V on a pin. The board has **two** onboard LEDs: a three-colour PWM LED (`LEDR`, `LEDG`, `LEDB`) and a smart WS2812 NeoPixel (`NEOPWR` + `NEOPIX`).

Digital output with easy words:

```s6
Setup {
  mode(D0, output)
}
Forever {
  on(D0)
  sleep(500ms)
  off(D0)
  sleep(500ms)
}
```

The classic form uses `knot`, `lume`, `grab`, `flip`, `blink`. `grab(D0)` reads a pin. For a button use `knot(D0, rise)` (pull-up input) and check `grab(D0) == 0`.

## Chapter 8. The onboard PWM RGB LED

The onboard three-colour LED uses three PWM pins: red on `LEDR`, green on `LEDG`, blue on `LEDB`. The LED is common-anode: a LOW pin turns a colour ON. S6F0M hides this wiring, so bigger numbers mean brighter light.

The direct way:

```s6
Setup {
  tint(100, 0, 0)     # red
}
Pool {
  rest(1000)
  tint(0, 100, 0)     # green
  rest(1000)
  tint(0, 0, 100)     # blue
  rest(1000)
}
```

Each value is 0 to 100 percent. `tint(r, g, b)` uses 1 kHz hardware PWM. `glow(LEDR, 50)` sets one channel directly.

The NPXLM way (`use Npxlm`):

```s6
use Npxlm
Setup {
  pwmcolor("red")        # red green blue white yellow purple cyan orange
  pwmwrite(80, 10, 50)   # 80% red, 10% green, 50% blue
}
Pool {
  pwmrgb(5, 2)           # hue rainbow for 2 seconds
  pwmwrite(100, 0, 0)    # steady full red
  rest(2000)
}
```

Why did the red LED blink before? The old firmware wrote PWM settings to the wrong register address. It also overwrote the enable byte of slice 0 (the slice that holds green and red). Version 0.2 writes each slice at `PWM_BASE + 0x14 * slice` and enables slices in the global `PWM_EN` register at `0xA0`. Red is now steady when you ask for steady red.

If you connect an external common-anode RGB LED to other pins, use `pwmcustom(rpin, gpin, bpin, r, g, b)` from Npxlm. Do not pass the onboard LED pins to `pwmcustom`.

## Chapter 9. The onboard NeoPixel

The onboard NeoPixel is a WS2812 smart LED. It needs two pins: `NEOPWR` must be HIGH to give it power, and `NEOPIX` sends the colour data. The data is fast and must be exact. The RP2040 has a small helper engine called **PIO** for this job. S6F0M uses PIO0 state machine 0 with the same 4-instruction 800 kHz WS2812 program as NPXLM and the Pico examples.

The direct way:

```s6
Setup {
  neoset(NEOPIX, 1)          # 1 pixel, also turns NEOPWR on
  neobright(NEOPIX, 40)      # optional 0..100 brightness
}
Pool {
  neopaint(NEOPIX, 0, 255, 0, 0)   # red, green, blue 0..255
  neoshow(NEOPIX)
  rest(1000)
}
```

`neoset(pin, count)` sets up a strip of 1 to 64 pixels. `neopaint(pin, index, r, g, b)` changes one pixel in memory. `neoshow(pin)` sends the memory to the strip. `neoclear(pin)` turns all pixels off.

The NPXLM way (`use Npxlm`):

```s6
use Npxlm
Setup {
  pxlcolor("cyan")
}
Pool {
  pxlwrite(100, 0, 0)      # percent, like pxl.write()
  rest(500)
  pxlraw(255, 128, 0)      # raw 0..255 frame
  rest(500)
  pxlrgb(8, 2)             # fast hue rainbow for 2 seconds
  pxlcolor("green")
  rest(1000)
  pxloff()
  rest(500)
}
```

For an external NeoPixel strip use `neoset(D0, 8)` and `neopaint(D0, i, r, g, b)` plus `neoshow(D0)`. If you want NPXLM style on a custom pin, call `pxlpin(power_pin, data_pin)`, then `pxlshow(data_pin, r, g, b)`.

The full NPXLM C++ library has two classes: `pxl` (NeoPixel) and `pxlp` (PWM RGB). Both are converted in `fogs/Npxlm.fog`. The colour names are lowercase: red, green, blue, white, yellow, purple, cyan, orange. An unknown name turns the LED off. `pxlrgb` and `pwmrgb` take a speed from 1 (slow: 80 ms per step, 1 degree) to 10 (fast: 8 ms per step, 5 degrees) and a time in seconds.

## Chapter 10. Analog input and temperature

`D0` to `D3` can read analog voltage:

```s6
Pool {
  let raw = sense(D0)        # 0..4095
  let mv = volt(D0)          # 0..3300 mV
  let c = fever()            # chip temperature in Celsius
  yell("raw", raw, "mv", mv, "C", c)
  rest(1000)
}
```

For a light sensor or a potentiometer: connect the outer legs to 3V3 and GND, and the middle leg to D0. `sense(D0)` goes up with voltage.

## Chapter 11. I2C, SPI and UART

I2C uses `D4` (SDA) and `D5` (SCL) by default. S6F0M uses a software I2C driver, so it works on those pins without extra setup:

```s6
Setup {
  wire(D4, D5, 100k)
}
Pool {
  hold who = sniff()          # list of answering addresses
  tell(0x3C, 0x00, 0xAF)      # write bytes to an address
  hold data = fetch(0x3C, 0x00, 2)   # read 2 bytes from a register
  rest(500)
}
```

`ping(addr)` checks one address. `hear(addr, count)` reads bytes with no register.

SPI uses fixed pins: `D8` = clock, `D9` = MISO, `D10` = MOSI:

```s6
Setup {
  spinew(D8, D9, D10, 1k)    # 1 kHz for learning; use 1000k (1 MHz) or more for real parts
}
Pool {
  hold b = spixfer(0xA5)
  yell(b)
  rest(100)
}
```

UART0 uses `D6` = TX and `D7` = RX at 115200 8N1. Your printed text goes there and to USB. `uartopen(D6, D7, 115200)`, `uartput(byte)`, `uartget()`, `uarttext("...")` are also available.

## Chapter 12. USB serial, BOOTSEL and the hidden data line

S6F0M v0.2 firmware shows up on your computer as a USB serial port named `Seeed Studio XIAO RP2040` (USB ID `2e8a:000a`, Linux device `/dev/ttyACM0`). You can read it at 115200 baud. Every `yell` or `print` line comes out there.

Two things happen automatically in every S6F0M program. You do not write code for them:

1. **1200-baud touch = BOOTSEL.** When a computer opens the serial port at 1200 baud, the firmware calls the RP2040 ROM function `reset_usb_boot(0, 0)`. The board restarts as `RPI-RP2` (USB ID `2e8a:0003`). In the Workbench, press **Flash & Run** or **Miles → Flash to XIAO**. The app builds a UF2, sends the 1200-baud touch when the board is on CDC, waits for the `RPI-RP2` drive, copies the UF2, and the board starts your new program.
2. **Hidden startup telemetry.** Before your `State` code runs, the firmware sends a banner and this line on USB serial:

```text
S6F0M RP2040 runtime v0.2 · USB CDC 2e8a:000a
[s6f0m] auto serial: USB CDC 115200 · 1200-baud touch = BOOTSEL · RAM 11.6 KB / 264 KB · module 0.4 KB · functions 3/200
```

The numbers are real: RAM is the VM size plus data, module is the size of your compiled program, and functions is the number of VM functions in your program out of 200. This line is in every program, including your own. The board also keeps servicing USB and the 1200-baud touch after an error: it prints the error and stays on USB instead of going silent.

To read the port on Linux without the app, first know that only one program can hold the port at a time. Close other serial monitors. Then use `screen /dev/ttyACM0 115200` or `picocom -b 115200 /dev/ttyACM0`. To leave `screen`, press `Ctrl+A` then `K`. To return to normal mode without a cable: run `dist/s6f0m-workbench --touch /dev/ttyACM0`. If you have no computer at hand, hold the BOOT button while you plug in USB.

## Chapter 13. The desktop Workbench

The desktop app has five main areas:

- **Top bar:** the new app icon and title, the live USB badge (`XIAO · /dev/ttyACM0` or `BOOTSEL · RPI-RP2`), the transport buttons **Flash & Run**, **Halt**, **Step**, **Reset**, and the **Miles** menu.
- **Editor:** write your program here. Click a line number to add a breakpoint. Errors show the line. The current file is saved to `~/.config/s6f0m/last.mfbs` while you edit.
- **3D XIAO:** a detailed front and back drawing of the board. Drag to turn it. Use the **3D**, **Top** and **SWD** buttons for fixed views. Click pads or LED parts to inspect them. The back shows the battery and SWD pads.
- **Runner Console:** shows the UART log, CH0/CH1 waveform bars and a `s6f>` command line. With a board connected, text you type goes to the serial port.
- **Inspector tabs:** **Memory**, **Stats**, **Lights**, **XMAO**. Memory shows RAM and flash used. Stats shows the function budget and bytecode size. XMAO shows each pin mode, level and PWM. Lights is explained next.

Keyboard shortcuts: `Ctrl+Enter` or `F5` run, `Shift+F5` halt, `F10` step, `Ctrl+R` reset and run, `Ctrl+S` save, `Ctrl+Shift+S` save as, `Ctrl+O` open, `Ctrl+N` new file, `Ctrl+B` build UF2, `Ctrl+/` toggle a `#` comment, `F1` show the shortcut list, `Esc` close a pop-up or menu. A Rust/GTK key handler catches these keys before the web view, so browser shortcuts cannot replace them.

If the app is already open and you start it again, the second start sends a message on a local socket. The first window comes to the front. The second copy exits. Set `S6F0M_MULTI=1` only for testing if you want two windows.

The **Miles** menu holds: Open, Save, Save As, Convert Library, Save Logs, Boards & USB, Serial Monitor, Wipe / BOOTSEL, Flash to XIAO, Build UF2, Functions, Shortcuts and Docs. The Functions window lists all built-ins, easy words and Fogs, including every Npxlm craft. Click a row to insert it into the editor.

## Chapter 14. The Lights tab

The **Lights** tab is an interactive test panel. It always shows the two real onboard LEDs:

- **Onboard RGB**: `LEDR`, `LEDG`, `LEDB` mixed by PWM.
- **Onboard NeoPixel**: `NEOPIX` with `NEOPWR`.

If your program calls `neoset` for a strip, its pixels also appear in the list. Select a light in the list, a colour circle, or on the 3D board. Move the **Hue** slider. The preview changes at once and the app sends a new simulation run with the chosen hue, saturation 100 and brightness. For the PWM RGB light it sets the three channels to that colour; for the NeoPixel it sets the pixel's red, green and blue bytes. The **Light** slider sets brightness.

When a XIAO RP2040 is connected on its USB CDC port, every slider move also goes to the real board. The host sends one text line to `/dev/ttyACM0` (or the detected CDC port):

```text
@s6 light rgb 255 0 0     # onboard PWM RGB, values 0..255
@s6 light neo 0 255 255   # onboard NeoPixel, values 0..255
@s6 run                   # leave live mode and continue the program
```

The firmware prints `[s6f0m] live rgb ...` or `[s6f0m] live neo ...` when it applies a colour. Live mode pauses your program in its delay (`rest`) or between Pool passes, so a rainbow in your program cannot fight your slider. Press **Follow program** in the Lights tab (or send `@s6 run`) to print `[s6f0m] live off, program resumed` and continue the program. Flashing a new program also leaves live mode. The status line under the sliders says `Live on XIAO · /dev/ttyACM0` when the command was sent, and `Preview only` when no CDC port is found. Strip pixels (`neoset` with a non-onboard pin) are simulation previews only; RGB and NeoPixel are live.

## Chapter 15. The phone app

The APK is on the release page. Copy it to the phone, allow “Install unknown apps” for your file manager, and open it. It has these tabs: **S6F0M** (editor), **Runner** (log), **3D XIAO**, **XMAO** and **Memory**. The **Miles** button opens Open, Save, Save As, Convert Library, Save Logs, Boards & USB, Serial Monitor, Wipe, Build UF2, Functions and Docs.

The phone app runs the real Rust compiler and VM through JNI. It scans USB devices every 4 seconds and marks XIAO devices as serial or BOOTSEL. It can read and write the board's USB CDC port and can send the 1200-baud touch to enter BOOTSEL. Android cannot mount the `RPI-RP2` drive, so after **Wipe** you still need a computer to copy a UF2. The APK was built and signed here, but it was not tested on a phone because no Android device was attached.

## Chapter 16. Building and flashing without the app

Use the command line:

```bash
dist/s6f0m check examples/npxlm.s6      # compile only, show functions and size
dist/s6f0m build examples/npxlm.s6 -o npxlm.uf2
```

`check` should print 83/200 functions for `examples/npxlm.s6` (76/200 for `examples/servo.s6`). `build` writes a UF2 file of about 270 KB. Use **Flash & Run** in the Workbench, or:

```bash
dist/s6f0m-workbench --flash npxlm.uf2
```

When the board is already in BOOTSEL, this copies the file to `RPI-RP2`. When the board is on CDC, use `--touch /dev/ttyACM0` first, or hold BOOT while you plug in USB.

The build needs the RP2040 runtime file `runtime/rp2040_runtime.bin`. It is embedded in the `s6f0m` CLI. After a firmware change run `make runtime`; after changes to a Fog or example run `make dist`.

## Chapter 17. Troubleshooting

**The app does not open.** Run it from a terminal with `dist/s6f0m-workbench` and read the message. On Linux the app uses X11 through XWayland by default and turns off two WebKit render modes that cause a blank window on some systems. If you forced `GDK_BACKEND=wayland`, unset it and try again.

**A second click does nothing.** This is by design. The first window is raised. Look for it behind other windows or on another workspace.

**The board is not found.** Check the cable. A charge-only cable has no data wires. Run `lsusb | grep 2e8a`. You should see `2e8a:000a` for a running S6F0M board or `2e8a:0003` in BOOTSEL. On Linux your user must be in the `dialout` group to open `/dev/ttyACM0`. Log out and back in after adding the group.

**The serial port is busy.** Only one program can open `/dev/ttyACM0`. Close the Serial Monitor, `screen`, `picocom` and other terminals before you use `--flash`.

**The board does not enter BOOTSEL from touch.** Older firmware does not support automatic touch. Flash v0.2 firmware once by holding BOOT while plugging USB. After that, the 1200-baud touch works by itself.

**The onboard RGB LED is dark or blinks.** Flash the newest UF2. The v0.2 firmware fixed the PWM register addresses, and the newer runtime fixed the NeoPixel PIO setup that could freeze the program before PWM ran. On a steady `tint(100, 0, 0)` or `pwmcolor("red")` the red LED must stay on. If it still blinks, the board is running an old UF2: build again with the new runtime and flash again.

**The NeoPixel is dark or the board stops answering USB.** Flash the newest UF2. Older Npxlm UF2s could freeze in `neo_show` (wrong PIO `EXECCTRL` side-set mode plus wait loops without USB polling). The fixed firmware uses `EXECCTRL = 0x0000_3000`, keeps USB alive inside the wait, and prints `NeoPixel PIO stalled` instead of hanging. If your board is stuck on old firmware, unplug it, hold **BOOT**, plug USB and flash once by copy to `RPI-RP2`.

**Lights sliders show "Preview only".** The XIAO CDC port was not found. Check the header badge; close the Serial Monitor and any other serial terminal so the host can open the port. On Linux you need the `dialout` group. If the board is in BOOTSEL, flash it and wait for `XIAO · /dev/ttyACM0`.

**The board runs its own rainbow instead of my Lights colour.** The old program was still running. Drag a slider once (this enters live mode and pauses the program), or press **Follow program** to resume the program on purpose. Re-flashing always exits live mode.

**A second upload fails or the app closes.** The new host runs flashing on a background thread, catches panics and retries a slow RPI-RP2 mount or a temporary "Permission denied" copy for several seconds. Rebuild and use the new Workbench. In the terminal, `s6f0m-workbench --touch /dev/ttyACM0` then `s6f0m-workbench --flash file.uf2` uses the same retry path.

**A colour name does nothing on Npxlm.** Names are lowercase: `"red"`, not `"Red"`. An unknown name turns the LED off, like NPXLM.

**Compile error: function budget exceeded.** The limit is 200. Built-ins and Fog helpers count, your crafts count, and `State`/`Pool` count. Remove unused Fogs and helpers.

**Compile error: text data exceeds 768 bytes.** Your program has too many or too long string literals. Shorten the messages.

**Runtime error: pin is not connected.** Only pins from the pin map exist on the XIAO RP2040. Do not use Arduino numbers such as 18 or 19.

**`s6f0m` or firmware build error on this machine.** Use `~/.cargo/bin/cargo` for the `thumbv6m` target. The Makefile already does this.

## Chapter 18. Quick reference and rules

- First run `dist/s6f0m check file.s6`, then `run`, then `build`.
- Use `Setup`/`Forever` and `say`/`sleep` while learning. The classic words `State`/`Pool`, `yell`/`rest` are the same thing.
- Use `tint`, `neopaint`, `pxlcolor`, `pwmcolor` for light. Numbers 0..100 mean brightness percent. `neopaint` and `pxlraw` use 0..255.
- Keep `State` short. Put repeating work in `Pool`.
- Wait with `rest(ms)` or `sleep(ms)` so the board can service USB.
- All pins are 3.3 V. Never connect 5 V or a motor directly.
- Limits: 200 functions, 48 globals, 32 locals per function, 12 lists × 32 items, 128 value stack, 16 call frames, 768 bytes fixed text, 264 KB RAM, 2 MB flash. The firmware runtime takes a 128 KB flash slot and the program sits after it at `0x10020000`.
- Bytecode format: `S6F1`, 24-byte header, 16-byte function records, code, text. Opcodes 0–36.
- UF2 family: `0xE48BFF56`.
- Files: `.s6` or `.mfbs` source; `.uf2` flash image; `.fog` Fog library.

Glossary:

- **GPIO**: a pin you can switch on or off.
- **PWM**: fast switching that makes an LED look dim or bright.
- **ADC**: analog-to-digital converter. It reads a voltage.
- **CDC**: the USB serial port class.
- **BOOTSEL**: the board's built-in mode for copying a UF2 file.
- **UF2**: a file format the RP2040 boot ROM accepts over USB storage.
- **PIO**: two small programmable I/O engines inside the RP2040. NeoPixel timing uses PIO0.
- **Fog**: an S6F0M library made of crafts.
- **Simulator**: the desktop/CLI copy of the board used to test programs without hardware.

End of the S6F0M Book.
