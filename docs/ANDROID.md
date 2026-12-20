# Android APK build and behaviour

## Layout

```
android/
  AndroidManifest.xml
  res/xml/device_filter.xml        USB attach filter (0x2e8a, 0x2886)
  res/mipmap-*/ic_launcher.png     S6F0M app icon (dark rounded square with chrome emblem)
  assets/index.html                Stitch phone UI + offline Tailwind/fonts + phone.js
  assets/default.s6                first-run source
  src/com/s6f0m/workbench/MainActivity.java
crates/s6f0m-android/              Rust cdylib (JNI): nativeRun, nativeBuildUf2, nativeLastError, nativeConvert
crates/s6f0m-workbench/web/        shared UI sources (app.css, phone.css, phone.js, emblem, vendored Tailwind/fonts)
```

The phone HTML is generated from the supplied Stitch phone design by `python3 crates/s6f0m-workbench/gen_web.py`. It keeps the Stitch layout, tokens, 3D XIAO board, tabs (`S6F0M`, `Runner`, `3D XIAO`, `XMAO`, `Memory`) and typography. Our additions are injected at the end of `<head>` and `<body>`.

## Build

```bash
export ANDROID_NDK_HOME=/home/kairo/.build-tools/android-sdk/ndk/28.2.13676358
~/.cargo/bin/cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -o /tmp/s6jni build --release -p s6f0m-android
export JAVA_HOME=/tmp/jdk17 PATH=/tmp/jdk17/bin:$PATH
bash scripts/build_apk.sh
# -> dist/S6F0M-Workbench.apk (+ .idsig next to it)
```

`scripts/build_apk.sh`:

1. `aapt2 compile --dir android/res` then `aapt2 link` with `android-34/android.jar`, manifest, assets and generated `R.java`.
2. `javac --release 8` against `android.jar`.
3. `d8 --release --lib android.jar --min-api 24` produces `classes.dex`.
4. Python `zipfile` adds `classes.dex` (deflated) and `lib/<abi>/libs6f0m_android.so` (stored) to the linked APK.
5. `zipalign -f -p 4`, then `apksigner sign` with `~/.android/debug.keystore`.

JDK 17 is required for build-tools 34's `d8` (R8 8.2.2 crashes on JDK 25). The APK is debug-signed; for a store release, generate your own keystore and pass it to `apksigner`.

## Host bridge

`MainActivity` registers `S6Host` with `addJavascriptInterface`. JS sends `JSON.stringify({id, cmd, data})`; Java replies on the UI thread with `window.__hostReply(id, object)`.

| Command | Behaviour |
|---|---|
| `boot` | Returns last `.mfbs` content from `filesDir/last.mfbs` (or asset `default.s6`), saved name/path, version, Fog names |
| `autosave` | Writes `last.mfbs`, updates saved name |
| `open` | SAF `ACTION_OPEN_DOCUMENT`; reads UTF-8, saves last file, stores persisted URI |
| `save` / `save as` | Writes existing `content://` URI or opens `ACTION_CREATE_DOCUMENT` with `.mfbs` name |
| `save_logs` | `ACTION_CREATE_DOCUMENT` text/log |
| `convert` | SAF picker → cache copy → `nativeConvert(path, stem)` |
| `save_fog` | Writes `filesDir/fogs/<Name>.fog` |
| `build` | `nativeBuildUf2` → `ACTION_CREATE_DOCUMENT` `.uf2`; compile errors come back as diagnostics |
| `run` | `nativeRun(content, name, filesDir/fogs)` returns same JSON shape as desktop (log, pins, memory, stats, errors) |
| `list_boards` | All `UsbManager` devices; XIAO marked `cdc` / `bootsel` / `usb` |
| `serial_connect/poll/write/disconnect` | USB host CDC-ACM bulk transfer implementation |
| `wipe` | 1200-baud touch + PICOBOOT erase, on a worker thread |

### USB detection

All attached USB devices are listed (`all`); `xiao` is a filtered subset. Detection: VID `0x2e8a` (Raspberry Pi) or `0x2886` (Seeed), or product/manufacturer containing `xiao`, `rp2040` or `seeed`. The scan runs on boot and every 4 seconds while no modal is open; the header badge shows XIAO / BOOTSEL / none.

### CDC serial

`CdcPort.open` claims the CDC communication interface (class 2) and data interface (class 10), finds bulk IN/OUT endpoints, sends `SET_LINE_CODING` (115200 8N1) and `SET_CONTROL_LINE_STATE` (DTR+RTS), then `serial_poll` performs 15 ms bulk reads and splits CR/LF lines. `serial_write` sends bulk OUT data. Supported firmware: any XIAO CDC sketch (Arduino `Serial`, MicroPython, CircuitPython) and S6F0M v0.2 UF2 firmware, which exposes USB CDC as `Seeed Studio XIAO RP2040` (VID `0x2e8a`, PID `0x000a`). The v0.2 firmware also accepts the 1200-baud touch and reboots into BOOTSEL by itself.

### Wipe

1. For a CDC device: request USB permission, open, send `SET_LINE_CODING` at 1200 baud, pulse DTR, release and close. This is the standard 1200-baud touch to enter BOOTSEL.
2. Poll `UsbManager` for up to 5 s for `0x2e8a:0x0003`.
3. Request permission, open, claim PICOBOOT interface (class `0xff`, subclass `0`, protocol `0`), find bulk endpoints.
4. Control `0x41/0x41` reset, then 32-byte little-endian commands (magic `0x431fd10b`, incrementing token, ID, size, reserved, transfer length, 4 args) with a 1-byte IN acknowledgement after each:
   - `EXCLUSIVE_ACCESS` ID 1, size 1, arg 1;
   - `FLASH_ERASE` ID 3, size 8, args `(0x10000000 + sector*4096, 4096)` for 512 sectors.
5. Leave the board in BOOTSEL and report that a UF2 must be copied from a computer.

This erases the whole 2 MB flash. **Untested on hardware.** If the 1200-baud touch does not work, hold BOOT while plugging USB and wipe the BOOTSEL device directly.

## Artifacts

- `dist/S6F0M-Workbench.apk` — signed debug APK (~6.3 MB).
- `dist/S6F0M-Workbench.apk.idsig` — v4 signature file from apksigner (optional for install).

## Known gaps

- No physical device or emulator was available for install testing.
- Android cannot mount the RPI-RP2 BOOTSEL mass-storage drive, so UF2 programming after a wipe is not done inside the APK.
- Only single-file C++ conversion is offered in the phone UI (no folder picker).
- The Rust core runs on phone; serial, USB permission and PICOBOOT code is Java (allowed lightweight shell), while all compiling, simulation, converting and UF2 packing is Rust.
