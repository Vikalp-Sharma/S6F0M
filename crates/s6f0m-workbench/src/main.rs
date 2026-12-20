//! S6F0M Workbench: desktop shell for the S6F0M toolchain.
//!
//! The window shows the Stitch desktop workbench design in a native Rust
//! WebView. All file, build, converter, board, serial and wipe work runs in
//! this Rust host. The page talks to it with a small JSON IPC bridge.

use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::fs;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use s6f0m::{build_firmware, compile_source, converter, Compiled, MockBoard, RUNTIME_RP2040};
use s6vm::vm::fmt_num;
use s6vm::{Module, Vm};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::http::Request;
#[cfg(target_os = "linux")]
use tao::platform::unix::WindowExtUnix;
#[cfg(target_os = "linux")]
use wry::{WebViewBuilderExtUnix, WebViewExtUnix};
#[cfg(target_os = "linux")]
use gtk::prelude::*;
use wry::WebViewBuilder;

const INDEX_HTML: &str = include_str!("../web/index.html");
const PHONE_HTML: &str = include_str!("../web/phone.html");
const DEFAULT_SOURCE: &str = include_str!("../../../examples/rgb.s6");
const THERMO_FOG: &str = include_str!("../../../fogs/Thermo.fog");

enum HostEvent {
    Reply(u64, String),
    Raise,
    Key(String),
}

const EXAMPLES: &[(&str, &str, &str, &str, &str)] = &[
    ("rgb.s6", "RGB PWM Mix", "Smooth 3-channel active-LOW PWM rainbow on onboard LEDR/LEDG/LEDB.", "PWM", include_str!("../../../examples/rgb.s6")),
    ("npxlm.s6", "NPXLM Suite", "Onboard NeoPixel + PWM RGB named colours & hue rainbows using Npxlm Fog.", "FOG", include_str!("../../../examples/npxlm.s6")),
    ("blink.s6", "LED Blink", "Toggle onboard blue LEDB (GPIO25) with logical active-LOW handling.", "GPIO", include_str!("../../../examples/blink.s6")),
    ("easy.s6", "Easy Syntax", "Beginner aliases: Setup, Forever, let, on(), off(), print(), sleep().", "EASY", include_str!("../../../examples/easy.s6")),
    ("adc.s6", "ADC Voltage", "Read 12-bit analog input on A0/D0, compute mV, and drive LEDB PWM.", "ADC", include_str!("../../../examples/adc.s6")),
    ("halo.s6", "Halo NeoPixel", "Rotating rainbow on onboard WS2812 (NEOPIX/GPIO12 + NEOPWR/GPIO11).", "PIO", include_str!("../../../examples/halo.s6")),
    ("halo8.s6", "8-LED Strip", "Drive 8 external WS2812 pixels on D0 with Halo Fog at 35% brightness.", "PIO", include_str!("../../../examples/halo8.s6")),
    ("thermo.s6", "I2C Thermo", "Read MCP9808-style temperature sensor at 0x18 via Thermo Fog.", "I2C", include_str!("../../../examples/thermo.s6")),
];

struct HostState {
    config_dir: PathBuf,
    current_path: Option<PathBuf>,
    current_name: String,
    serial: Option<Box<dyn serialport::SerialPort>>,
    serial_buf: Vec<u8>,
    serial_last_cr: bool,
    serial_extra: Vec<String>,
    last_pin_cmd: HashMap<String, Instant>,
    pin_cmd_times: VecDeque<Instant>,
    last_i2s_cmd: Option<Instant>,
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

fn fnum(x: f32) -> String {
    let mut buf = [0u8; 32];
    let n = fmt_num(x, &mut buf);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

fn home_dir() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

fn config_dir() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("s6f0m");
        }
    }
    home_dir().join(".config").join("s6f0m")
}

#[cfg(unix)]
fn instance_socket() -> PathBuf {
    if let Some(dir) = env::var_os("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("s6f0m-workbench.sock");
        }
    }
    let user = env::var("USER").unwrap_or_else(|_| "user".to_string());
    env::temp_dir().join(format!("s6f0m-workbench-{user}.sock"))
}

fn ensure_builtin_project_fogs(dir: &Path) {
    let fogs = dir.join("fogs");
    let _ = fs::create_dir_all(&fogs);
    let thermo = fogs.join("Thermo.fog");
    if !thermo.exists() {
        let _ = fs::write(&thermo, THERMO_FOG);
    }
}

fn with_s6_ext(name: &str) -> String {
    let trimmed = name.trim();
    let base = if trimmed.is_empty() { "untitled" } else { trimmed };
    let lower = base.to_ascii_lowercase();
    if lower.ends_with(".mfbs") || lower.ends_with(".s6") {
        base.to_string()
    } else {
        let stem = Path::new(base)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("untitled");
        format!("{stem}.mfbs")
    }
}

fn with_mfbs(name: &str) -> String {
    with_s6_ext(name)
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("untitled.mfbs")
        .to_string()
}

fn read_trim(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn exe_dir() -> Option<PathBuf> {
    env::current_exe().ok().and_then(|p| p.parent().map(|x| x.to_path_buf()))
}

/// Directories searched for `use Name` Fog files.
fn fog_dirs(base_dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |p: PathBuf| {
        let key = p.to_string_lossy().to_string();
        if seen.insert(key) && p.is_dir() {
            dirs.push(p);
        }
    };
    push(base_dir.join("fogs"));
    if let Ok(cwd) = env::current_dir() {
        push(cwd.join("fogs"));
    }
    if let Some(exe) = exe_dir() {
        push(exe.join("fogs"));
        if let Some(parent) = exe.parent() {
            push(parent.join("fogs"));
        }
    }
    push(config_dir().join("fogs"));
    dirs
}

fn fog_names() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for f in s6f0m::fogdata::BUILTIN_FOGS {
        if seen.insert(f.name.to_ascii_lowercase()) {
            names.push(f.name.to_string());
        }
    }
    let mut dirs = vec![config_dir().join("fogs")];
    if let Ok(cwd) = env::current_dir() {
        dirs.push(cwd.join("fogs"));
    }
    if let Some(exe) = exe_dir() {
        dirs.push(exe.join("fogs"));
        if let Some(parent) = exe.parent() {
            dirs.push(parent.join("fogs"));
        }
    }
    for dir in dirs {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("fog")).unwrap_or(false) {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        if seen.insert(stem.to_ascii_lowercase()) {
                            names.push(stem.to_string());
                        }
                    }
                }
            }
        }
    }
    names.sort();
    names
}

fn cmd_list_examples() -> Value {
    let items: Vec<Value> = EXAMPLES
        .iter()
        .map(|(file, title, desc, tag, src)| {
            json!({
                "file": file,
                "title": title,
                "desc": desc,
                "tag": tag,
                "content": src,
            })
        })
        .collect();
    json!({ "examples": items })
}

fn cmd_list_fogs(st: &HostState) -> Value {
    let mut items: Vec<Value> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for f in s6f0m::fogdata::BUILTIN_FOGS {
        seen.insert(f.name.to_ascii_lowercase());
        items.push(json!({
            "name": f.name,
            "desc": f.description,
            "crafts": f.crafts,
            "builtin": true,
            "source": f.source,
        }));
    }
    let dirs = fog_dirs(&st.config_dir);
    for dir in dirs {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("fog")).unwrap_or(false) {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        if seen.insert(stem.to_ascii_lowercase()) {
                            let src = fs::read_to_string(&path).unwrap_or_default();
                            let desc = if stem.eq_ignore_ascii_case("Thermo") {
                                "MCP9808-style I2C temperature sensor helper converted from Arduino C++."
                            } else {
                                "Project Fog loaded from fogs/ directory."
                            };
                            items.push(json!({
                                "name": stem,
                                "desc": desc,
                                "crafts": src.lines().filter(|l| l.trim_start().starts_with("craft ")).count(),
                                "builtin": false,
                                "source": src,
                                "path": path.to_string_lossy(),
                            }));
                        }
                    }
                }
            }
        }
    }
    json!({ "fogs": items })
}

fn remove_stale_draft(config: &Path) {
    let draft = config.join("last.mfbs");
    if draft.exists() {
        let _ = fs::remove_file(draft);
    }
}

fn write_saved_project(config: &Path, name: &str, path: &Path) -> Result<(), String> {
    fs::create_dir_all(config).map_err(|e| format!("cannot create config dir: {e}"))?;
    remove_stale_draft(config);
    let state = json!({
        "name": name,
        "path": path.to_string_lossy().to_string(),
        "saved": true,
    });
    fs::write(config.join("state.json"), state.to_string())
        .map_err(|e| format!("cannot write state: {e}"))
}

/// Only restore an explicitly saved project that still exists on disk.
/// Unsaved edits and legacy `last.mfbs` drafts are ignored and cleaned up.
fn load_saved_project(config: &Path) -> (String, Option<PathBuf>, String) {
    remove_stale_draft(config);
    let state_file = config.join("state.json");
    if let Ok(text) = fs::read_to_string(&state_file) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            if let Some(p_str) = v.get("path").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                let p = PathBuf::from(p_str);
                if p.is_file() {
                    if let Ok(content) = fs::read_to_string(&p) {
                        let name = v
                            .get("name")
                            .and_then(|x| x.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| file_name_of(&p));
                        return (name, Some(p), content);
                    }
                }
            }
        }
        // Clear stale state that points to an unsaved or deleted project.
        let _ = fs::write(
            &state_file,
            json!({ "name": "rgb.mfbs", "path": Value::Null, "saved": false }).to_string(),
        );
    }
    ("rgb.mfbs".to_string(), None, DEFAULT_SOURCE.to_string())
}

// ---------------------------------------------------------------------------
// Compile and simulate
// ---------------------------------------------------------------------------

fn compile_in_dir(content: &str, name: &str, base_dir: &Path) -> Result<Compiled, Value> {
    let dirs = fog_dirs(base_dir);
    compile_source(content, Some(name), base_dir, &dirs).map_err(|diags| {
        let errors: Vec<Value> = diags
            .iter()
            .map(|d| {
                json!({
                    "file": d.file,
                    "line": d.line,
                    "col": d.col,
                    "msg": d.msg,
                })
            })
            .collect();
        json!({ "errors": errors })
    })
}

fn compile_for(st: &HostState, content: &str, name: &str) -> Result<Compiled, Value> {
    let base_dir = st
        .current_path
        .as_ref()
        .and_then(|p| p.parent().map(|x| x.to_path_buf()))
        .unwrap_or_else(|| st.config_dir.clone());
    compile_in_dir(content, name, &base_dir)
}

fn pin_short_name(pin: u8) -> String {
    match pin {
        0 => "D6".into(),
        1 => "D7".into(),
        2 => "D8".into(),
        3 => "D10".into(),
        4 => "D9".into(),
        6 => "D4".into(),
        7 => "D5".into(),
        11 => "NEOPWR".into(),
        12 => "NEOPIX".into(),
        16 => "LEDG".into(),
        17 => "LEDR".into(),
        25 => "LEDB".into(),
        26 => "D0".into(),
        27 => "D1".into(),
        28 => "D2".into(),
        29 => "D3".into(),
        _ => format!("GPIO{pin}"),
    }
}

fn pins_json(board: &MockBoard) -> (Vec<Value>, bool) {
    let mut pins: Vec<Value> = Vec::new();
    for (pin, mode, level, pwm) in board.pin_snapshot() {
        let name = pin_short_name(pin);
        let gpio = format!("GPIO{pin}");
        let (dir, value, activity) = if pwm > 0.0 {
            (
                "OUT · PWM".to_string(),
                format!("{}%", fnum(pwm)),
                format!("PWM 1 kHz · duty {}%", fnum(pwm)),
            )
        } else {
            let lvl = if level { "HIGH" } else { "LOW" };
            match mode {
                0 => ("IN · GPIO".to_string(), lvl.to_string(), "Reading digital input".to_string()),
                1 => (
                    "OUT · GPIO".to_string(),
                    lvl.to_string(),
                    format!("Driving {}", if level { "3.3 V HIGH" } else { "0.0 V LOW" }),
                ),
                2 => ("IN · PULL-UP".to_string(), lvl.to_string(), "Reading pull-up input".to_string()),
                3 => ("IN · PULL-DOWN".to_string(), lvl.to_string(), "Reading pull-down input".to_string()),
                _ => ("HI-Z".to_string(), "LOW".to_string(), "Floating / Unused".to_string()),
            }
        };
        pins.push(json!({
            "name": name, "gpio": gpio, "mode": mode, "level": level, "pwm": pwm,
            "dir": dir, "value": value, "activity": activity,
        }));
    }
    let mut neo_active = false;
    if let Some((pin, count, bright)) = board.neo_snapshot() {
        neo_active = true;
        pins.push(json!({
            "name": "NEOPIX",
            "gpio": format!("GPIO{pin} · PIO0"),
            "mode": 0,
            "level": false,
            "pwm": 0.0,
            "dir": "PIO0 · WS2812",
            "value": format!("{count} px"),
            "activity": format!("GRB · {bright}% bright"),
        }));
    }
    (pins, neo_active)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r + m, g + m, b + m)
}

fn lights_json(board: &MockBoard) -> Value {
    let rgb = board.rgb_snapshot();
    let neo = board.onboard_neo_snapshot();
    let strip = board.neo_snapshot().map(|(pin, count, bright)| {
        let pixels: Vec<Value> = board
            .neo_pixels_snapshot()
            .into_iter()
            .map(|px| json!({ "r": px[0], "g": px[1], "b": px[2] }))
            .collect();
        json!({
            "active": true,
            "pin": pin_short_name(pin),
            "count": count,
            "bright": bright,
            "pixels": pixels,
        })
    });
    json!({
        "rgb": { "r": rgb[0], "g": rgb[1], "b": rgb[2] },
        "neo": { "r": neo[0], "g": neo[1], "b": neo[2] },
        "strip": strip,
    })
}

fn apply_light_override(board: &mut MockBoard, light: &Value) {
    let hue = light.get("hue").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let sat = light.get("sat").and_then(|v| v.as_f64()).unwrap_or(100.0) as f32 / 100.0;
    let bright = light.get("bright").and_then(|v| v.as_f64()).unwrap_or(100.0) as f32 / 100.0;
    let (r, g, b) = hsv_to_rgb(hue, sat, bright);
    let target = light.get("target").and_then(|v| v.as_str()).unwrap_or("rgb");
    let rgb8 = [
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    ];
    if target == "pixel" {
        let index = light.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        board.set_neo_pixel_rgb(index, rgb8);
    } else if target == "neo" {
        board.set_onboard_neo_rgb(rgb8);
    } else {
        board.set_rgb_percent(r * 100.0, g * 100.0, b * 100.0);
    }
}

fn apply_sim_inputs(board: &mut MockBoard, sim: &Value) {
    if let Some(adc) = sim.get("adc").and_then(|v| v.as_object()) {
        for (k, v) in adc {
            if let Some(pin) = s6vm::pin_lookup(&k.to_ascii_lowercase()) {
                if let Some(raw) = v.as_f64() {
                    board.set_adc(pin, raw as f32);
                }
            }
        }
    }
    if let Some(inputs) = sim.get("inputs").and_then(|v| v.as_object()) {
        for (k, v) in inputs {
            if let Some(pin) = s6vm::pin_lookup(&k.to_ascii_lowercase()) {
                let high = v.as_bool().unwrap_or_else(|| v.as_f64().unwrap_or(0.0) != 0.0);
                board.set_input(pin, high);
            }
        }
    }
    if let Some(temp) = sim.get("temp").and_then(|v| v.as_f64()) {
        board.set_temp(temp as f32);
    }
    if let Some(uart) = sim.get("uart").and_then(|v| v.as_str()) {
        if !uart.is_empty() {
            board.push_uart_input(uart);
        }
    }
    if let Some(mc) = sim.get("mcp9808").and_then(|v| v.as_object()) {
        if mc.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false) {
            let temp_c = mc.get("temp").and_then(|v| v.as_f64()).unwrap_or(25.5);
            let mut raw = (temp_c * 16.0).round() as i32;
            let neg = raw < 0;
            if neg {
                raw = (raw + 0x2000).clamp(0, 0x1fff);
            } else {
                raw = raw.clamp(0, 0x0fff);
            }
            let hi = ((raw >> 8) & 0x0f) as u8 | if neg { 0x10 } else { 0x00 };
            let lo = (raw & 0xff) as u8;
            board.add_i2c_device(0x18);
            board.set_reg(0x18, 0x05, hi);
            board.set_reg(0x18, 0x06, lo);
        }
    }
}

fn cmd_run(st: &HostState, data: &Value) -> Value {
    let content = data.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let name = data.get("name").and_then(|v| v.as_str()).unwrap_or("untitled.mfbs");
    let cycles = data
        .get("cycles")
        .and_then(|v| v.as_u64())
        .unwrap_or(2)
        .clamp(1, 1000) as u32;

    let compiled = match compile_for(st, content, name) {
        Ok(c) => c,
        Err(err) => return err,
    };
    let module = match Module::parse(&compiled.module) {
        Ok(m) => m,
        Err(e) => return json!({ "error": e }),
    };
    let mut board = MockBoard::new(true);
    if let Some(sim) = data.get("sim") {
        apply_sim_inputs(&mut board, sim);
    }
    let mut vm = match Vm::new(&compiled.module) {
        Ok(v) => v,
        Err(e) => return json!({ "error": e }),
    };
    let mut runtime_error: Option<String> = None;
    let mut error_line = 0u32;
    let run = |v: &mut Vm, b: &mut MockBoard, idx: u16| -> Result<(), s6vm::S6Error> {
        v.run(b, idx, &[]).map(|_| ())
    };
    let init_idx = vm.init_idx;
    if let Err(e) = run(&mut vm, &mut board, init_idx) {
        runtime_error = Some(format!("runtime error in {} at line {}: {}", vm.func_name(e.func), e.line, e.msg));
        error_line = e.line;
    } else if let Some(state_idx) = vm.state_idx {
        if let Err(e) = run(&mut vm, &mut board, state_idx) {
            runtime_error = Some(format!("runtime error in {} at line {}: {}", vm.func_name(e.func), e.line, e.msg));
            error_line = e.line;
        }
    }
    let mut executed = 0u32;
    if runtime_error.is_none() {
        let pool_idx = vm.pool_idx;
        if let Some(pool) = pool_idx {
            for _ in 0..cycles {
                if let Err(e) = run(&mut vm, &mut board, pool) {
                    runtime_error = Some(format!("runtime error in {} at line {}: {}", vm.func_name(e.func), e.line, e.msg));
                    error_line = e.line;
                    break;
                }
                executed += 1;
                if board.rebooted {
                    break;
                }
            }
        }
    }
    let log = board.take_output();
    if let Some(light) = data.get("light") {
        apply_light_override(&mut board, light);
    }
    let (pins, neo_active) = pins_json(&board);
    let lights = lights_json(&board);

    let module_len = compiled.module.len();
    let vm_ram = std::mem::size_of_val(&vm) + 2048;
    let runtime_bytes = RUNTIME_RP2040.len();
    let flash_bytes = runtime_bytes + module_len + 512;
    let ram_kb = vm_ram as f32 / 1024.0;
    let flash_kb = flash_bytes as f32 / 1024.0;
    let mem = json!({
        "ram_used_kb": ram_kb,
        "ram_total_kb": 264,
        "flash_used_kb": flash_kb,
        "flash_total_kb": 2048,
        "rows": [
            { "region": "SRAM", "range": "0x20000000..0x20042000", "used": format!("{:.1} KB / 264 KB", ram_kb), "accent": "ice" },
            { "region": "Flash ROM", "range": "0x10000000..0x10200000", "used": format!("{:.1} KB / 2048 KB", flash_kb) },
            { "region": "Runtime image", "range": "0x10000000..0x10020000", "used": format!("{:.1} KB / 128 KB slot", runtime_bytes as f32 / 1024.0) },
            { "region": "Program module", "range": format!("0x10020000..0x{:08X}", 0x1002_0000u32 + module_len as u32), "used": format!("{:.2} KB · {} B code+data", module_len as f32 / 1024.0, compiled.stats.code_bytes + compiled.stats.data_bytes) },
            { "region": "VM heap", "range": "lists, globals, stacks", "used": "12 lists × 32 f32 = 1.5 KB" },
            { "region": "Strings", "range": "static + scratch", "used": format!("{} B static · 768 B max", compiled.stats.data_bytes) },
            { "region": "BootROM", "range": "0x00000000..0x00004000", "used": "16 KB (Read-Only)" },
            { "region": "SIO / GPIO", "range": "0xD0000000..0xD0000180", "used": "Core0 IO Bus", "accent": "amber" }
        ]
    });
    let s = &compiled.stats;
    let stats = json!({
        "api_functions": s.api_functions,
        "fog_functions_used": s.fog_functions_used,
        "program_crafts": s.program_crafts,
        "entries": s.entries,
        "total_functions": s.total_functions,
        "budget": s.budget,
        "globals": s.globals,
        "vm_functions": s.vm_functions,
        "code_bytes": s.code_bytes,
        "data_bytes": s.data_bytes,
        "uses": compiled.uses,
    });
    json!({
        "ok": runtime_error.is_none(),
        "log": log,
        "cycles": executed,
        "runtime_error": runtime_error,
        "error_line": error_line,
        "module_bytes": module_len,
        "globals": module.n_globals,
        "pins": pins,
        "neo_active": neo_active,
        "lights": lights,
        "memory": mem,
        "stats": stats,
    })
}

// ---------------------------------------------------------------------------
// Boards, serial and wipe
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct UsbDevice {
    vid: String,
    pid: String,
    product: String,
    manufacturer: String,
    port: Option<String>,
    sysfs_path: Option<PathBuf>,
}

fn vid_pid_from_hex(s: &str) -> String {
    let clean = s.trim().trim_start_matches("0x").trim_start_matches("0X");
    format!("0x{:0>4}", clean.to_ascii_lowercase())
}

fn is_xiao(vid_raw: &str, _pid_raw: &str, product: &str, manufacturer: &str) -> bool {
    let vid = vid_raw.trim().trim_start_matches("0x").trim_start_matches("0X").to_ascii_lowercase();
    let text = format!("{} {}", product, manufacturer).to_ascii_lowercase();
    matches!(vid.as_str(), "2e8a" | "2886")
        || text.contains("xiao")
        || text.contains("rp2040")
        || text.contains("seeed")
}

fn scan_ttys() -> Vec<UsbDevice> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/tty") else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !(name.starts_with("ttyACM") || name.starts_with("ttyUSB")) {
            continue;
        }
        let dev_path = format!("/dev/{name}");
        if !Path::new(&dev_path).exists() {
            continue;
        }
        let mut cur = fs::canonicalize(format!("/sys/class/tty/{name}/device")).ok();
        let mut vid = None;
        let mut pid = None;
        let mut product = String::new();
        let mut manufacturer = String::new();
        let mut sysfs_path = None;
        for _ in 0..6 {
            let Some(dir) = cur.clone() else { break };
            if vid.is_none() {
                if let Some(v) = read_trim(&dir.join("idVendor")) {
                    vid = Some(v);
                    pid = read_trim(&dir.join("idProduct"));
                    product = read_trim(&dir.join("product")).unwrap_or_default();
                    manufacturer = read_trim(&dir.join("manufacturer")).unwrap_or_default();
                    sysfs_path = Some(dir);
                    break;
                }
            }
            cur = dir.parent().map(|p| p.to_path_buf());
        }
        if let (Some(vid), Some(pid)) = (vid, pid) {
            out.push(UsbDevice {
                vid: vid_pid_from_hex(&vid),
                pid: vid_pid_from_hex(&pid),
                product,
                manufacturer,
                port: Some(dev_path),
                sysfs_path,
            });
        }
    }
    out.sort_by(|a, b| a.port.cmp(&b.port));
    out
}

fn scan_usb() -> Vec<UsbDevice> {
    let mut usb: Vec<UsbDevice> = Vec::new();
    let ttys = scan_ttys();
    let mut matched_ttys: HashSet<String> = HashSet::new();
    if let Ok(entries) = fs::read_dir("/sys/bus/usb/devices") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.contains(':') {
                continue;
            }
            let dir = entry.path();
            let (Some(vid), Some(pid)) = (read_trim(&dir.join("idVendor")), read_trim(&dir.join("idProduct"))) else {
                continue;
            };
            let vid = vid_pid_from_hex(&vid);
            let pid = vid_pid_from_hex(&pid);
            let canon = fs::canonicalize(&dir).ok();
            let product = read_trim(&dir.join("product")).unwrap_or_else(|| "USB device".to_string());
            let manufacturer = read_trim(&dir.join("manufacturer")).unwrap_or_default();
            let port = ttys
                .iter()
                .find(|t| {
                    let same_sys = canon.is_some() && t.sysfs_path == canon;
                    same_sys
                        || (canon.is_none() && t.vid == vid && t.pid == pid && t.port.as_deref().map(|p| !matched_ttys.contains(p)).unwrap_or(false))
                })
                .and_then(|t| t.port.clone());
            if let Some(ref p) = port {
                matched_ttys.insert(p.clone());
            }
            usb.push(UsbDevice { vid, pid, product, manufacturer, port, sysfs_path: canon });
        }
    }
    // Include serial ports not yet paired to a USB device node.
    for t in ttys {
        let already = t.port.as_deref().map(|p| matched_ttys.contains(p)).unwrap_or(false);
        if !already {
            usb.push(t);
        }
    }
    usb
}

fn mount_rpi() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let user = env::var("USER").unwrap_or_else(|_| "user".to_string());
    candidates.push(PathBuf::from(format!("/media/{user}/RPI-RP2")));
    candidates.push(PathBuf::from(format!("/run/media/{user}/RPI-RP2")));
    candidates.push(PathBuf::from("/mnt/RPI-RP2"));
    candidates.push(PathBuf::from("/Volumes/RPI-RP2"));
    for base in ["/run/media", "/media", "/mnt", "/Volumes"] {
        if let Ok(entries) = fs::read_dir(base) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.file_name().and_then(|n| n.to_str()) == Some("RPI-RP2") {
                    candidates.push(p.clone());
                }
                if let Ok(sub) = fs::read_dir(&p) {
                    for child in sub.flatten() {
                        if child.file_name().to_string_lossy() == "RPI-RP2" {
                            candidates.push(child.path());
                        }
                    }
                }
            }
        }
    }
    candidates.into_iter().find(|p| p.is_dir())
}

/// Find the mounted RPI-RP2 drive, trying udisksctl when it is plugged in but
/// not mounted yet (common on desktops without automatic removable mounting).
fn ensure_rpi_mount() -> Option<PathBuf> {
    if let Some(path) = mount_rpi() {
        return Some(path);
    }
    let label = Path::new("/dev/disk/by-label/RPI-RP2");
    if label.exists() {
        let _ = std::process::Command::new("udisksctl")
            .arg("mount")
            .arg("-b")
            .arg(label)
            .output();
        std::thread::sleep(Duration::from_millis(800));
    }
    mount_rpi()
}

/// Copy a UF2 to the BOOTSEL drive. Right after BOOTSEL the fresh FAT mount is
/// sometimes still read-only for a moment, so retry for a few seconds and
/// re-check the mount point each time.
fn copy_uf2_to_rpi(file: &Path) -> Result<(u64, PathBuf, PathBuf), String> {
    let name = file_name_of(file);
    let mut last = "RPI-RP2 drive not found".to_string();
    let mut mount: Option<PathBuf> = None;
    for attempt in 0..32 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(250));
        }
        if mount.is_none() || !mount.as_ref().map(|m| m.exists()).unwrap_or(false) {
            mount = ensure_rpi_mount();
        }
        let Some(m) = &mount else {
            last = "RPI-RP2 drive did not appear".to_string();
            continue;
        };
        let dest = m.join(&name);
        match fs::copy(file, &dest) {
            Ok(bytes) => return Ok((bytes, m.clone(), dest)),
            Err(e) => {
                last = format!("copy failed: {e}");
                // Force a fresh mount lookup next round.
                mount = None;
            }
        }
    }
    Err(last)
}

fn flash_uf2_file(file: &Path) -> Value {
    match copy_uf2_to_rpi(file) {
        Ok((bytes, mount, _dest)) => json!({
            "file": file.to_string_lossy(),
            "mount": mount.to_string_lossy(),
            "bytes": bytes,
        }),
        Err(e) => json!({ "error": format!("{e}. Hold BOOT while plugging USB, wait for the drive, then try again.") }),
    }
}

fn board_lists() -> (Vec<Value>, Vec<Value>) {
    let usb = scan_usb();
    let mut all: Vec<Value> = Vec::new();
    let mut xiao_cdc: Vec<Value> = Vec::new();
    let mut xiao_boot: Vec<Value> = Vec::new();
    let mut xiao_usb: Vec<Value> = Vec::new();
    let mut seen_ports: HashSet<String> = HashSet::new();
    for d in &usb {
        let xiao = is_xiao(&d.vid, &d.pid, &d.product, &d.manufacturer);
        let is_boot = d.vid == "0x2e8a" && d.pid == "0x0003";
        let kind = if xiao && is_boot {
            "bootsel"
        } else if xiao && d.port.is_some() {
            "cdc"
        } else {
            "usb"
        };
        let name = if is_boot {
            "RPI-RP2 BOOTSEL".to_string()
        } else if let Some(port) = &d.port {
            format!("{} · {port}", if d.product.is_empty() { "XIAO serial" } else { d.product.as_str() })
        } else {
            d.product.clone()
        };
        let entry = json!({
            "name": name,
            "path": d.port,
            "vid": d.vid,
            "pid": d.pid,
            "product": d.product,
            "manufacturer": d.manufacturer,
            "xiao": xiao,
            "kind": kind,
        });
        if let Some(port) = &d.port {
            seen_ports.insert(port.clone());
        }
        if xiao {
            match kind {
                "bootsel" => xiao_boot.push(entry.clone()),
                "cdc" => xiao_cdc.push(entry.clone()),
                _ => xiao_usb.push(entry.clone()),
            }
        }
        all.push(entry);
    }
    let mut xiao = Vec::new();
    xiao.extend(xiao_cdc);
    xiao.extend(xiao_boot);
    xiao.extend(xiao_usb);
    let _ = seen_ports;
    (xiao, all)
}

fn cmd_list_boards() -> Value {
    let (xiao, all) = board_lists();
    json!({ "xiao": xiao, "all": all, "rpi_mount": mount_rpi().map(|p| p.to_string_lossy().to_string()) })
}

fn cmd_serial_connect(st: &mut HostState, data: &Value) -> Value {
    let path = data.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let baud = data.get("baud").and_then(|v| v.as_u64()).unwrap_or(115200) as u32;
    if path.is_empty() {
        return json!({ "ok": false, "error": "serial port path is empty" });
    }
    let mut port = match serialport::new(path, baud).timeout(Duration::from_millis(5)).open() {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": format!("cannot open {path}: {e}") }),
    };
    let _ = port.write_data_terminal_ready(true);
    st.serial = Some(port);
    st.serial_buf.clear();
    st.serial_last_cr = false;
    json!({ "ok": true, "path": path, "baud": baud })
}

fn cmd_serial_poll(st: &mut HostState) -> Value {
    let Some(port) = st.serial.as_mut() else {
        return json!({ "connected": false, "lines": [] });
    };
    let mut buf = [0u8; 4096];
    let mut closed = false;
    match port.read(&mut buf) {
        Ok(n) if n > 0 => st.serial_buf.extend_from_slice(&buf[..n]),
        Ok(_) => {}
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::Interrupted
            ) => {}
        Err(_) => closed = true,
    }
    let mut lines: Vec<String> = std::mem::take(&mut st.serial_extra);
    let mut drained = 0usize;
    let mut i = 0usize;
    while i < st.serial_buf.len() {
        let b = st.serial_buf[i];
        if st.serial_last_cr && b == b'\n' {
            st.serial_last_cr = false;
            drained = i + 1;
            i += 1;
            continue;
        }
        st.serial_last_cr = false;
        if b == b'\r' || b == b'\n' {
            let line = &st.serial_buf[drained..i];
            if !line.is_empty() {
                lines.push(String::from_utf8_lossy(line).to_string());
            }
            if b == b'\r' {
                st.serial_last_cr = true;
            }
            drained = i + 1;
        }
        i += 1;
    }
    if drained > 0 {
        st.serial_buf.drain(..drained);
    }
    if st.serial_buf.len() > 4096 {
        lines.push(String::from_utf8_lossy(&st.serial_buf).to_string());
        st.serial_buf.clear();
        st.serial_last_cr = false;
    }
    if closed {
        st.serial = None;
        st.serial_buf.clear();
        st.serial_last_cr = false;
        st.serial_extra.clear();
    }
    json!({ "connected": !closed, "lines": lines })
}

fn cmd_serial_write(st: &mut HostState, data: &Value) -> Value {
    let text = data.get("data").and_then(|v| v.as_str()).unwrap_or("");
    let Some(port) = st.serial.as_mut() else {
        return json!({ "ok": false, "error": "serial port is not connected" });
    };
    match port.write_all(text.as_bytes()).and_then(|_| port.flush()) {
        Ok(()) => json!({ "ok": true }),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

fn cmd_serial_disconnect(st: &mut HostState) -> Value {
    st.serial = None;
    st.serial_buf.clear();
    st.serial_last_cr = false;
    json!({ "ok": true })
}

fn bootsel_active() -> bool {
    mount_rpi().is_some()
        || Path::new("/dev/disk/by-label/RPI-RP2").exists()
        || board_lists()
            .0
            .iter()
            .any(|d| d.get("kind").and_then(|k| k.as_str()) == Some("bootsel"))
}

/// Send a 1200-baud touch and wait for BOOTSEL. A board that just rebooted can
/// miss the first touch while its USB stack is still starting, so retry.
fn send_touch_wait(path: &str, per_try_ms: u64) -> (Result<(), String>, bool) {
    let mut touched = false;
    let mut first_err: Option<String> = None;
    for _ in 0..3 {
        if bootsel_active() {
            return (Ok(()), true);
        }
        match serialport::new(path, 1200).timeout(Duration::from_millis(150)).open() {
            Ok(port) => {
                drop(port);
                touched = true;
            }
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e.to_string());
                }
            }
        }
        let started = std::time::Instant::now();
        while started.elapsed().as_millis() < per_try_ms as u128 {
            if bootsel_active() {
                return (Ok(()), true);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    if touched {
        (Ok(()), false)
    } else {
        (Err(first_err.unwrap_or_else(|| "serial open failed".to_string())), false)
    }
}

fn cmd_wipe(_st: &mut HostState, data: &Value) -> Value {
    let path = data.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let path = if path.is_empty() {
        board_lists().0.into_iter().find_map(|v| v.get("path").and_then(|p| p.as_str()).map(|s| s.to_string())).unwrap_or_default()
    } else {
        path
    };
    if path.is_empty() {
        return json!({ "ok": false, "message": "No XIAO serial port found. Hold BOOT while plugging USB, then use Copy UF2 to RPI-RP2." });
    }
    let (res, boot) = send_touch_wait(&path, 1000);
    match res {
        Ok(()) => {
            let _ = ensure_rpi_mount();
            if boot || bootsel_active() {
                json!({ "ok": true, "message": format!("1200-baud touch sent to {path}. BOOTSEL is active. Use Copy UF2 to RPI-RP2 to erase and flash.") })
            } else {
                json!({ "ok": true, "message": format!("1200-baud touch sent to {path}. If the board does not enter BOOTSEL, hold BOOT while plugging USB. Then use Copy UF2 to RPI-RP2.") })
            }
        }
        Err(e) => json!({ "ok": false, "message": format!("Cannot open {path} at 1200 baud: {e}. Hold BOOT while plugging USB instead.") }),
    }
}

fn cmd_bootsel_flash() -> Value {
    let Some(file) = rfd::FileDialog::new()
        .set_title("Choose a UF2 image to write")
        .add_filter("UF2 firmware", &["uf2"])
        .pick_file()
    else {
        return json!({ "canceled": true });
    };
    flash_uf2_file(&file)
}

// ---------------------------------------------------------------------------
// File commands
// ---------------------------------------------------------------------------

fn cmd_autosave(_st: &mut HostState, _data: &Value) -> Value {
    // Unsaved edits are intentionally not persisted across restarts; only saved files reload.
    json!({ "ok": true })
}

fn cmd_reset_file(st: &mut HostState, data: &Value) -> Value {
    st.current_path = None;
    if let Some(name) = data.get("name").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        st.current_name = name.to_string();
    } else {
        st.current_name = "untitled.mfbs".to_string();
    }
    json!({ "ok": true })
}

fn cmd_open(st: &mut HostState) -> Value {
    let Some(path) = rfd::FileDialog::new()
        .set_title("Open S6F0M file")
        .add_filter("S6F0M (.mfbs, .s6)", &["mfbs", "s6"])
        .add_filter("All files", &["*"])
        .pick_file()
    else {
        return json!({ "canceled": true });
    };
    match fs::read_to_string(&path) {
        Ok(content) => {
            let name = file_name_of(&path);
            st.current_path = Some(path.clone());
            st.current_name = name.clone();
            let _ = write_saved_project(&st.config_dir, &name, &path);
            json!({ "name": name, "path": path.to_string_lossy(), "content": content })
        }
        Err(e) => json!({ "error": format!("cannot read {}: {e}", path.display()) }),
    }
}

fn cmd_save(st: &mut HostState, data: &Value) -> Value {
    let content = data.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let save_as = data.get("saveAs").and_then(|v| v.as_bool()).unwrap_or(false);
    let has_path = data.get("hasPath").and_then(|v| v.as_bool()).unwrap_or(true);
    if let Some(name) = data.get("name").and_then(|v| v.as_str()) {
        if !name.trim().is_empty() {
            st.current_name = with_mfbs(name);
        }
    }
    let target: PathBuf = if save_as || !has_path || st.current_path.is_none() {
        let Some(p) = rfd::FileDialog::new()
            .set_title(if save_as { "Save S6F0M file as" } else { "Save S6F0M file" })
            .add_filter("S6F0M (.mfbs, .s6)", &["mfbs", "s6"])
            .set_file_name(with_mfbs(&st.current_name))
            .save_file()
        else {
            return json!({ "canceled": true });
        };
        if p.extension().is_none() {
            p.with_extension("mfbs")
        } else {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext == "mfbs" || ext == "s6" {
                p
            } else if save_as {
                p.with_extension("mfbs")
            } else {
                p
            }
        }
    } else {
        st.current_path.clone().unwrap()
    };
    if let Some(parent) = target.parent() {
        let _ = fs::create_dir_all(parent);
    }
    match fs::write(&target, content) {
        Ok(()) => {
            st.current_path = Some(target.clone());
            st.current_name = file_name_of(&target);
            let _ = write_saved_project(&st.config_dir, &st.current_name, &target);
            json!({ "path": target.to_string_lossy(), "name": st.current_name })
        }
        Err(e) => json!({ "error": format!("cannot write {}: {e}", target.display()) }),
    }
}

fn cmd_save_logs(data: &Value) -> Value {
    let content = data.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let name = data.get("name").and_then(|v| v.as_str()).unwrap_or("s6f0m.log");
    let Some(mut path) = rfd::FileDialog::new()
        .set_title("Save UART logs")
        .add_filter("Log files", &["log", "txt"])
        .set_file_name(name)
        .save_file()
    else {
        return json!({ "canceled": true });
    };
    if path.extension().is_none() {
        path.set_extension("log");
    }
    match fs::write(&path, content) {
        Ok(()) => json!({ "path": path.to_string_lossy() }),
        Err(e) => json!({ "error": format!("cannot write {}: {e}", path.display()) }),
    }
}

fn cmd_convert(data: &Value) -> Value {
    let mode = data.get("mode").and_then(|v| v.as_str()).unwrap_or("file");
    let picked = if mode == "folder" {
        rfd::FileDialog::new().set_title("Choose an Arduino library or sketch folder").pick_folder()
    } else {
        rfd::FileDialog::new()
            .set_title("Choose an Arduino / C++ file")
            .add_filter("Arduino / C++", &["cpp", "h", "hpp", "ino", "c"])
            .pick_file()
    };
    let Some(path) = picked else {
        return json!({ "canceled": true });
    };
    let name = if mode == "file" {
        path.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string())
    } else {
        path.file_name().and_then(|s| s.to_str()).map(|s| s.to_string())
    };
    match converter::convert_path(&path, name.as_deref()) {
        Ok(r) => json!({
            "fog_name": r.fog_name,
            "source": r.source,
            "warnings": r.warnings,
            "converted": r.converted,
            "skipped": r.skipped,
            "is_sketch": r.is_sketch,
        }),
        Err(e) => json!({ "error": e }),
    }
}

fn cmd_save_fog(st: &HostState, data: &Value) -> Value {
    let name = data.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let source = data.get("source").and_then(|v| v.as_str()).unwrap_or("");
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return json!({ "error": "Fog name must be one word (letters, digits, underscore)" });
    }
    let dir = st.config_dir.join("fogs");
    if let Err(e) = fs::create_dir_all(&dir) {
        return json!({ "error": format!("cannot create {}: {e}", dir.display()) });
    }
    let path = dir.join(format!("{name}.fog"));
    match fs::write(&path, source) {
        Ok(()) => json!({ "path": path.to_string_lossy() }),
        Err(e) => json!({ "error": format!("cannot write {}: {e}", path.display()) }),
    }
}

fn cmd_build(st: &HostState, data: &Value) -> Value {
    let content = data.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let name = data.get("name").and_then(|v| v.as_str()).unwrap_or("untitled.mfbs");
    let compiled = match compile_for(st, content, name) {
        Ok(c) => c,
        Err(err) => return err,
    };
    let uf2 = match build_firmware(&compiled.module) {
        Ok(u) => u,
        Err(e) => return json!({ "error": e }),
    };
    let default_name = format!(
        "{}.uf2",
        Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or("program")
    );
    let Some(mut path) = rfd::FileDialog::new()
        .set_title("Save S6F0M UF2 firmware")
        .add_filter("UF2 firmware", &["uf2"])
        .set_file_name(&default_name)
        .save_file()
    else {
        return json!({ "canceled": true });
    };
    if path.extension().is_none() {
        path.set_extension("uf2");
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    match fs::write(&path, &uf2) {
        Ok(()) => json!({
            "path": path.to_string_lossy(),
            "bytes": uf2.len(),
            "blocks": uf2.len() / 512,
        }),
        Err(e) => json!({ "error": format!("cannot write {}: {e}", path.display()) }),
    }
}

/// Build a UF2, send a 1200-baud touch to the XIAO, wait for RPI-RP2 and copy
/// the image. This is the same flow as Arduino IDE / picotool upload.
fn cmd_flash(base_dir: &Path, config_dir: &Path, data: &Value) -> Value {
    let content = data.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let name = data.get("name").and_then(|v| v.as_str()).unwrap_or("untitled.mfbs");
    let compiled = match compile_in_dir(content, name, base_dir) {
        Ok(c) => c,
        Err(err) => return err,
    };
    let uf2 = match build_firmware(&compiled.module) {
        Ok(u) => u,
        Err(e) => return json!({ "error": e }),
    };
    let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or("program");
    let dir = config_dir.join("flash");
    let _ = fs::create_dir_all(&dir);
    let file = dir.join(format!("{stem}.uf2"));
    if let Err(e) = fs::write(&file, &uf2) {
        return json!({ "error": format!("cannot write {}: {e}", file.display()) });
    }
    let built = file.to_string_lossy().to_string();

    let (xiao, _) = board_lists();
    let cdc_path = xiao
        .iter()
        .find(|d| d.get("kind").and_then(|k| k.as_str()) == Some("cdc"))
        .and_then(|d| d.get("path").and_then(|p| p.as_str()))
        .map(|s| s.to_string());
    let mut touched: Option<String> = None;

    if ensure_rpi_mount().is_none() {
        if let Some(path) = &cdc_path {
            let (res, _boot) = send_touch_wait(path, 1500);
            match res {
                Ok(()) => touched = Some(path.clone()),
                Err(e) => {
                    return json!({ "ok": false, "flashed": false, "built": built, "error": format!("cannot open {path} at 1200 baud: {e}. Close Serial Monitor and try again.") });
                }
            }
        }
    }
    let mut mount = None;
    for attempt in 0..40 {
        let found = if attempt % 4 == 0 { ensure_rpi_mount() } else { mount_rpi() };
        if let Some(m) = found {
            mount = Some(m);
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let Some(_mount) = mount else {
        let msg = if cdc_path.is_some() || touched.is_some() {
            "RPI-RP2 drive did not appear. The board may need a manual BOOT press: unplug, hold BOOT, plug USB, then click Flash & Run."
        } else {
            "No XIAO serial port or RPI-RP2 drive found. Hold BOOT while plugging USB, then click Flash & Run."
        };
        return json!({ "ok": false, "flashed": false, "built": built, "touched": touched, "error": msg });
    };
    match copy_uf2_to_rpi(&file) {
        Ok((bytes, mount, dest)) => json!({
            "ok": true,
            "flashed": true,
            "built": built,
            "touched": touched,
            "mount": mount.to_string_lossy(),
            "dest": dest.to_string_lossy(),
            "bytes": bytes,
            "message": "BOOTSEL via 1200-baud touch. UF2 copied; the XIAO reboots into the new S6F0M program.",
        }),
        Err(e) => json!({ "ok": false, "flashed": false, "built": built, "touched": touched, "error": e }),
    }
}

// ---------------------------------------------------------------------------
// IPC dispatcher
// ---------------------------------------------------------------------------

fn xiao_cdc_path() -> Option<String> {
    let (xiao, _) = board_lists();
    xiao.iter()
        .find(|d| d.get("kind").and_then(|k| k.as_str()) == Some("cdc"))
        .and_then(|d| d.get("path").and_then(|p| p.as_str()))
        .map(|s| s.to_string())
}

/// Send one short command line to the XIAO USB CDC port (115200 8N1).
/// Reuses `st.serial` when already open so Serial Monitor and live LEDs never collide.
fn write_cdc_line(st: &mut HostState, line: &str) -> Result<String, String> {
    if let Some(port) = st.serial.as_mut() {
        let name = port.name().unwrap_or_else(|| "serial".to_string());
        port.write_all(line.as_bytes()).map_err(|e| format!("write failed: {e}"))?;
        let _ = port.flush();
        return Ok(name);
    }
    let path = xiao_cdc_path().ok_or_else(|| "No XIAO CDC serial port found".to_string())?;
    let mut port = serialport::new(&path, 115_200)
        .timeout(Duration::from_millis(80))
        .open()
        .map_err(|e| format!("cannot open {path}: {e}"))?;
    let _ = port.write_data_terminal_ready(true);
    port.write_all(line.as_bytes()).map_err(|e| format!("write failed: {e}"))?;
    let _ = port.flush();
    Ok(path)
}

fn cmd_light_live(st: &mut HostState, data: &Value) -> Value {
    let target = if data.get("target").and_then(|v| v.as_str()) == Some("neo") { "neo" } else { "rgb" };
    let channel = |k: &str| data.get(k).and_then(|v| v.as_u64()).unwrap_or(0).min(255);
    let line = format!("@s6 light {target} {} {} {}\n", channel("r"), channel("g"), channel("b"));
    match write_cdc_line(st, &line) {
        Ok(path) => json!({ "ok": true, "live": true, "path": path }),
        Err(e) => json!({ "ok": false, "live": false, "error": e }),
    }
}

fn cmd_light_resume(st: &mut HostState) -> Value {
    match write_cdc_line(st, "@s6 run\n") {
        Ok(path) => json!({ "ok": true, "resumed": true, "path": path }),
        Err(e) => json!({ "ok": false, "resumed": false, "error": e }),
    }
}

fn cmd_light_info(st: &mut HostState) -> Value {
    match write_cdc_line(st, "@s6 info\n") {
        Ok(path) => json!({ "ok": true, "path": path }),
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

fn is_valid_d_pin(pin: &str) -> bool {
    matches!(pin, "D0" | "D1" | "D2" | "D3" | "D4" | "D5" | "D6" | "D7" | "D8" | "D9" | "D10")
}

fn check_pin_rate_limit(st: &mut HostState, key: &str) -> Result<(), String> {
    let now = Instant::now();
    if let Some(prev) = st.last_pin_cmd.get(key) {
        let elapsed = now.duration_since(*prev);
        if elapsed < Duration::from_millis(100) {
            let wait = 100 - elapsed.as_millis();
            return Err(format!("Rate limit on {key}: wait {wait} ms"));
        }
    }
    while let Some(front) = st.pin_cmd_times.front() {
        if now.duration_since(*front) >= Duration::from_secs(1) {
            st.pin_cmd_times.pop_front();
        } else {
            break;
        }
    }
    if st.pin_cmd_times.len() >= 8 {
        return Err("Rate limit: max 8 pin commands/sec".to_string());
    }
    st.last_pin_cmd.insert(key.to_string(), now);
    st.pin_cmd_times.push_back(now);
    Ok(())
}

fn drain_lines_into(buf: &mut Vec<u8>, last_cr: &mut bool, out: &mut Vec<String>) {
    let mut drained = 0usize;
    let mut i = 0usize;
    while i < buf.len() {
        let b = buf[i];
        if *last_cr && b == b'\n' {
            *last_cr = false;
            drained = i + 1;
            i += 1;
            continue;
        }
        *last_cr = false;
        if b == b'\r' || b == b'\n' {
            let slice = &buf[drained..i];
            if !slice.is_empty() {
                out.push(String::from_utf8_lossy(slice).to_string());
            }
            if b == b'\r' {
                *last_cr = true;
            }
            drained = i + 1;
        }
        i += 1;
    }
    if drained > 0 {
        buf.drain(..drained);
    }
    if buf.len() > 4096 {
        out.push(String::from_utf8_lossy(buf).to_string());
        buf.clear();
        *last_cr = false;
    }
}

fn cdc_transact(st: &mut HostState, line: &str, expect_prefix: &str, timeout_ms: u64) -> Result<(String, String), String> {
    let started = Instant::now();
    if st.serial.is_some() {
        let path = st.serial.as_ref().and_then(|p| p.name()).unwrap_or_else(|| "serial".to_string());
        let port = st.serial.as_mut().unwrap();
        port.write_all(line.as_bytes()).map_err(|e| format!("write failed: {e}"))?;
        let _ = port.flush();
        let mut buf = [0u8; 512];
        while started.elapsed().as_millis() < timeout_ms as u128 {
            match port.read(&mut buf) {
                Ok(n) if n > 0 => st.serial_buf.extend_from_slice(&buf[..n]),
                Ok(_) => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
                Err(e) => return Err(format!("read failed: {e}")),
            }
            let mut lines = Vec::new();
            drain_lines_into(&mut st.serial_buf, &mut st.serial_last_cr, &mut lines);
            let mut matched: Option<String> = None;
            for l in lines {
                if matched.is_none() && (l.starts_with(expect_prefix) || l.starts_with("[s6f0m] err:")) {
                    matched = Some(l);
                } else {
                    st.serial_extra.push(l);
                }
            }
            if let Some(m) = matched {
                return Ok((path, m));
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        return Err("timeout waiting for XIAO reply".to_string());
    }
    let path = xiao_cdc_path().ok_or_else(|| "No XIAO CDC serial port found".to_string())?;
    // Also tighten sleep interval inside cdc_transact from 8ms -> 3ms for crisp low-latency replies
    let mut port = serialport::new(&path, 115_200)
        .timeout(Duration::from_millis(15))
        .open()
        .map_err(|e| format!("cannot open {path}: {e}"))?;
    let _ = port.write_data_terminal_ready(true);
    port.write_all(line.as_bytes()).map_err(|e| format!("write failed: {e}"))?;
    let _ = port.flush();
    let mut raw_buf = Vec::new();
    let mut last_cr = false;
    let mut chunk = [0u8; 512];
    while started.elapsed().as_millis() < timeout_ms as u128 {
        match port.read(&mut chunk) {
            Ok(n) if n > 0 => raw_buf.extend_from_slice(&chunk[..n]),
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
            Err(e) => return Err(format!("read failed: {e}")),
        }
        let mut lines = Vec::new();
        drain_lines_into(&mut raw_buf, &mut last_cr, &mut lines);
        for l in lines {
            if l.starts_with(expect_prefix) || l.starts_with("[s6f0m] err:") {
                return Ok((path, l));
            }
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    Err("timeout waiting for XIAO reply".to_string())
}

fn parse_pin_kv(reply: &str) -> Value {
    let mut obj = serde_json::Map::new();
    for tok in reply.split_whitespace() {
        if let Some((k, v)) = tok.split_once('=') {
            if let Ok(n) = v.parse::<i64>() {
                obj.insert(k.to_string(), json!(n));
            } else {
                obj.insert(k.to_string(), json!(v));
            }
        }
    }
    Value::Object(obj)
}

fn cmd_pin_cmd(st: &mut HostState, data: &Value) -> Value {
    let action = data.get("action").and_then(|v| v.as_str()).unwrap_or("");
    let pin = data.get("pin").and_then(|v| v.as_str()).unwrap_or("D0").to_ascii_uppercase();
    if action == "poll" {
        if st.serial.is_none() && xiao_cdc_path().is_none() {
            return json!({ "ok": false, "offline": true, "pins": {} });
        }
        return match cdc_transact(st, "@s6 pin poll\n", "[s6f0m] pinpoll", 260) {
            Ok((path, reply)) => {
                if reply.starts_with("[s6f0m] err:") {
                    return json!({ "ok": false, "path": path, "error": reply.trim_start_matches("[s6f0m] err:").trim() });
                }
                let mut pins = serde_json::Map::new();
                for tok in reply.trim_start_matches("[s6f0m] pinpoll").split_whitespace() {
                    if tok == "none" { continue; }
                    let parts: Vec<&str> = tok.split(':').collect();
                    if parts.len() >= 3 && is_valid_d_pin(parts[0]) {
                        match parts[1] {
                            "in" if parts.len() >= 4 => {
                                pins.insert(parts[0].to_string(), json!({
                                    "mode": "in",
                                    "val": parts[2].parse::<i32>().unwrap_or(0),
                                    "mv": parts[3].parse::<i32>().unwrap_or(-1),
                                }));
                            }
                            "out" => {
                                pins.insert(parts[0].to_string(), json!({
                                    "mode": "out",
                                    "mv": parts[2].parse::<i32>().unwrap_or(0),
                                }));
                            }
                            "i2s" => {
                                pins.insert(parts[0].to_string(), json!({ "mode": "i2s" }));
                            }
                            _ => {}
                        }
                    }
                }
                json!({ "ok": true, "path": path, "reply": reply, "pins": pins })
            }
            Err(e) => json!({ "ok": false, "error": e }),
        };
    }

    let is_all_off = action == "off" && pin.eq_ignore_ascii_case("ALL");
    if !is_all_off && !is_valid_d_pin(&pin) {
        return json!({ "ok": false, "error": format!("Invalid pin '{pin}' (use D0..D10)") });
    }
    let key = if is_all_off { "ALL".to_string() } else { pin.clone() };
    if let Err(msg) = check_pin_rate_limit(st, &key) {
        return json!({ "ok": false, "rate_limited": true, "error": msg });
    }
    if st.serial.is_none() && xiao_cdc_path().is_none() {
        return json!({ "ok": false, "offline": true, "error": "No XIAO CDC port connected" });
    }
    let line = match action {
        "in" => format!("@s6 pin in {pin}\n"),
        "out" => {
            let mv = data.get("mv").and_then(|v| v.as_u64()).unwrap_or(0).min(3300);
            format!("@s6 pin out {pin} {mv}\n")
        }
        "off" => {
            if is_all_off { "@s6 pin off all\n".to_string() } else { format!("@s6 pin off {pin}\n") }
        }
        _ => return json!({ "ok": false, "error": format!("unknown pin action '{action}'") }),
    };
    match cdc_transact(st, &line, "[s6f0m] pin ", 400) {
        Ok((path, reply)) => {
            if reply.starts_with("[s6f0m] err:") {
                let err = reply.trim_start_matches("[s6f0m] err:").trim();
                let rl = err.to_ascii_lowercase().contains("rate limit");
                return json!({ "ok": false, "path": path, "rate_limited": rl, "error": err, "reply": reply });
            }
            let kv = parse_pin_kv(&reply);
            json!({ "ok": true, "path": path, "pin": pin, "action": action, "reply": reply, "data": kv })
        }
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

fn cmd_i2s_cmd(st: &mut HostState, data: &Value) -> Value {
    let action = data.get("action").and_then(|v| v.as_str()).unwrap_or("");
    let now = Instant::now();
    if let Some(prev) = st.last_i2s_cmd {
        let elapsed = now.duration_since(prev);
        if elapsed < Duration::from_millis(150) {
            return json!({ "ok": false, "rate_limited": true, "error": format!("I2S rate limit: wait {} ms", 150 - elapsed.as_millis()) });
        }
    }
    st.last_i2s_cmd = Some(now);
    if st.serial.is_none() && xiao_cdc_path().is_none() {
        return json!({ "ok": false, "offline": true, "error": "No XIAO CDC port connected" });
    }
    let line = match action {
        "stop" => "@s6 i2s stop\n".to_string(),
        "start" => {
            let preset = data.get("preset").and_then(|v| v.as_u64()).unwrap_or(0).min(2);
            let rate = data.get("rate").and_then(|v| v.as_u64()).unwrap_or(44100).clamp(8000, 48000);
            let freq = data.get("freq").and_then(|v| v.as_u64()).unwrap_or(440).clamp(50, 8000);
            let vol = data.get("vol").and_then(|v| v.as_u64()).unwrap_or(40).min(100);
            let wave = match data.get("wave").and_then(|v| v.as_str()).unwrap_or("sine") {
                "square" | "1" => "square",
                "saw" | "2" => "saw",
                _ => "sine",
            };
            format!("@s6 i2s start {preset} {rate} {freq} {vol} {wave}\n")
        }
        _ => return json!({ "ok": false, "error": format!("unknown i2s action '{action}'") }),
    };
    match cdc_transact(st, &line, "[s6f0m] i2s ", 500) {
        Ok((path, reply)) => {
            if reply.starts_with("[s6f0m] err:") {
                return json!({ "ok": false, "path": path, "error": reply.trim_start_matches("[s6f0m] err:").trim(), "reply": reply });
            }
            json!({ "ok": true, "active": action == "start", "path": path, "reply": reply, "data": parse_pin_kv(&reply) })
        }
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

fn handle_command(state: &Arc<Mutex<HostState>>, cmd: &str, data: &Value) -> Value {
    // Flash builds and copies a UF2 for several seconds. Do not hold the state
    // mutex while doing it, so serial polls and the UI stay responsive.
    if cmd == "flash" {
        let (base_dir, config_dir) = match state.lock() {
            Ok(mut guard) => {
                guard.serial = None;
                guard.serial_buf.clear();
                guard.serial_last_cr = false;
                let base = guard
                    .current_path
                    .as_ref()
                    .and_then(|p| p.parent().map(|x| x.to_path_buf()))
                    .unwrap_or_else(|| guard.config_dir.clone());
                (base, guard.config_dir.clone())
            }
            Err(poisoned) => {
                let mut guard = poisoned.into_inner();
                guard.serial = None;
                guard.serial_buf.clear();
                guard.serial_last_cr = false;
                let base = guard
                    .current_path
                    .as_ref()
                    .and_then(|p| p.parent().map(|x| x.to_path_buf()))
                    .unwrap_or_else(|| guard.config_dir.clone());
                (base, guard.config_dir.clone())
            }
        };
        return cmd_flash(&base_dir, &config_dir, data);
    }
    let mut st = match state.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if cmd == "list_boards" {
        return cmd_list_boards();
    }
    if cmd == "bootsel_flash" {
        return cmd_bootsel_flash();
    }
    match cmd {
        "autosave" => cmd_autosave(&mut st, data),
        "reset_file" => cmd_reset_file(&mut st, data),
        "open" => cmd_open(&mut st),
        "save" => cmd_save(&mut st, data),
        "save_logs" => cmd_save_logs(data),
        "convert" => cmd_convert(data),
        "save_fog" => cmd_save_fog(&st, data),
        "list_examples" => cmd_list_examples(),
        "list_fogs" => cmd_list_fogs(&st),
        "build" => cmd_build(&st, data),
        "run" => cmd_run(&st, data),
        "light_live" => cmd_light_live(&mut st, data),
        "light_resume" => cmd_light_resume(&mut st),
        "light_info" => cmd_light_info(&mut st),
        "pin_cmd" => cmd_pin_cmd(&mut st, data),
        "i2s_cmd" => cmd_i2s_cmd(&mut st, data),
        "serial_connect" => cmd_serial_connect(&mut st, data),
        "serial_poll" => cmd_serial_poll(&mut st),
        "serial_write" => cmd_serial_write(&mut st, data),
        "serial_disconnect" => cmd_serial_disconnect(&mut st),
        "wipe" => cmd_wipe(&mut st, data),
        other => json!({ "error": format!("unknown host command '{other}'") }),
    }
}

// ---------------------------------------------------------------------------
// Program entry
// ---------------------------------------------------------------------------

fn self_test() -> i32 {
    let dir = env::temp_dir().join(format!("s6f0m-selftest-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    ensure_builtin_project_fogs(&dir);
    let mut st = HostState {
        config_dir: dir.clone(),
        current_path: None,
        current_name: "rgb.mfbs".to_string(),
        serial: None,
        serial_buf: Vec::new(),
        serial_last_cr: false,
        serial_extra: Vec::new(),
        last_pin_cmd: HashMap::new(),
        pin_cmd_times: VecDeque::new(),
        last_i2s_cmd: None,
    };
    let mut all_ok = true;
    for (file, _, _, _, src) in EXAMPLES {
        let sim = if *file == "thermo.s6" {
            json!({ "mcp9808": { "enabled": true, "temp": 25.5 } })
        } else if *file == "adc.s6" {
            json!({ "adc": { "D0": 2048 } })
        } else {
            json!({})
        };
        let r = cmd_run(&st, &json!({ "content": src, "name": file, "cycles": 1, "sim": sim }));
        let ex_ok = r.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        if !ex_ok {
            eprintln!("self-test example failed: {file}: {r}");
            all_ok = false;
        }
        if *file == "thermo.s6" {
            let log = r.get("log").and_then(|v| v.as_str()).unwrap_or("");
            if !log.contains("25.5") {
                eprintln!("self-test thermo.s6 did not print 25.5: {log}");
                all_ok = false;
            }
        }
    }
    let run = cmd_run(&st, &json!({ "content": DEFAULT_SOURCE, "name": "rgb.mfbs", "cycles": 2 }));
    let ok = run.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    let log = run.get("log").and_then(|v| v.as_str()).unwrap_or("");
    let pins = run.get("pins").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
    let total = run.pointer("/stats/total_functions").and_then(|v| v.as_u64()).unwrap_or(0);
    let ram = run.pointer("/memory/ram_used_kb").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let light_rgb = cmd_run(&st, &json!({ "content": DEFAULT_SOURCE, "name": "rgb.mfbs", "cycles": 1, "light": { "target": "rgb", "hue": 120, "sat": 100, "bright": 100 } }));
    let g_ok = light_rgb.pointer("/lights/rgb/g").and_then(|v| v.as_f64()).unwrap_or(0.0) > 95.0;
    let r_ok = light_rgb.pointer("/lights/rgb/r").and_then(|v| v.as_f64()).unwrap_or(100.0) < 5.0;
    let light_neo = cmd_run(&st, &json!({ "content": DEFAULT_SOURCE, "name": "rgb.mfbs", "cycles": 1, "light": { "target": "neo", "hue": 240, "sat": 100, "bright": 100 } }));
    let b_ok = light_neo.pointer("/lights/neo/b").and_then(|v| v.as_u64()).unwrap_or(0) > 245;
    let rl_ok = check_pin_rate_limit(&mut st, "D0").is_ok() && check_pin_rate_limit(&mut st, "D0").is_err();
    let kv = parse_pin_kv("[s6f0m] pin D0 in val=1 raw=2048 mv=1650");
    let kv_ok = kv.get("val").and_then(|v| v.as_i64()) == Some(1) && kv.get("mv").and_then(|v| v.as_i64()) == Some(1650);
    let lights_ok = g_ok && r_ok && b_ok;
    let compiled = compile_for(&st, DEFAULT_SOURCE, "rgb.mfbs");
    let uf2 = compiled.ok().and_then(|c| build_firmware(&c.module).ok()).map(|u| u.len()).unwrap_or(0);
    let css = INDEX_HTML.len();
    println!("self-test: run_ok={ok} examples_ok={all_ok} examples={} log_lines={} pins={pins} functions={total} ram_kb={ram:.1} uf2_bytes={uf2} lights_ok={lights_ok} rl_ok={rl_ok} kv_ok={kv_ok} desktop_html_bytes={css}", EXAMPLES.len(), log.lines().count());
    let _ = fs::remove_dir_all(&dir);
    if ok && all_ok && total > 0 && pins > 0 && uf2 > 0 && lights_ok && rl_ok && kv_ok { 0 } else { 1 }
}

#[cfg(target_os = "linux")]
fn install_shortcut_handler<W: gtk::prelude::IsA<gtk::Widget>>(
    widget: &W,
    proxy: tao::event_loop::EventLoopProxy<HostEvent>,
) {
    widget.connect_key_press_event(move |_, ev| {
        use gtk::gdk::keys::constants as K;
        let key = ev.keyval();
        let state = ev.state();
        let ctrl = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
        let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
        let mut action: Option<&'static str> = None;
        if key == K::F5 {
            action = Some(if shift { "halt" } else { "run" });
        } else if key == K::F10 {
            action = Some("step");
        } else if key == K::F1 {
            action = Some("shortcuts");
        } else if ctrl {
            if key == K::Return || key == K::KP_Enter {
                action = Some("run");
            } else if let Some(ch) = key.to_unicode() {
                action = match ch.to_ascii_lowercase() {
                    's' => Some(if shift { "save_as" } else { "save" }),
                    'o' => Some("open"),
                    'n' => Some("new"),
                    'b' => Some("build"),
                    'r' => Some("reset"),
                    '/' => Some("comment"),
                    _ => None,
                };
            }
        }
        if let Some(a) = action {
            let _ = proxy.send_event(HostEvent::Key(a.to_string()));
            gtk::glib::Propagation::Stop
        } else {
            gtk::glib::Propagation::Proceed
        }
    });
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        std::process::exit(self_test());
    }
    if args.iter().any(|a| a == "--boards") {
        let out = serde_json::to_string_pretty(&cmd_list_boards()).unwrap_or_else(|_| "{}".to_string());
        println!("{out}");
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--flash") {
        let Some(file) = args.get(pos + 1).map(PathBuf::from) else {
            eprintln!("usage: s6f0m-workbench --flash <file.uf2>");
            std::process::exit(2);
        };
        let out = flash_uf2_file(&file);
        println!("{out}");
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--touch") {
        let path = args.get(pos + 1).cloned().unwrap_or_else(|| "/dev/ttyACM0".to_string());
        let dir = env::temp_dir().join(format!("s6f0m-touch-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let mut st = HostState {
            config_dir: dir.clone(),
            current_path: None,
            current_name: "touch".to_string(),
            serial: None,
            serial_buf: Vec::new(),
            serial_last_cr: false,
            serial_extra: Vec::new(),
            last_pin_cmd: HashMap::new(),
            pin_cmd_times: VecDeque::new(),
            last_i2s_cmd: None,
        };
        let out = cmd_wipe(&mut st, &json!({ "path": path }));
        println!("{out}");
        let _ = fs::remove_dir_all(&dir);
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--serial-listen") {
        let port = args.get(pos + 1).cloned().unwrap_or_else(|| "/dev/ttyACM0".to_string());
        let ms: u64 = args.get(pos + 2).and_then(|s| s.parse().ok()).unwrap_or(2000);
        let dir = env::temp_dir().join(format!("s6f0m-serial-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let mut st = HostState {
            config_dir: dir.clone(),
            current_path: None,
            current_name: "serial".to_string(),
            serial: None,
            serial_buf: Vec::new(),
            serial_last_cr: false,
            serial_extra: Vec::new(),
            last_pin_cmd: HashMap::new(),
            pin_cmd_times: VecDeque::new(),
            last_i2s_cmd: None,
        };
        let c = cmd_serial_connect(&mut st, &json!({ "path": port, "baud": 115200 }));
        println!("serial_connect: {c}");
        let started = std::time::Instant::now();
        let mut connected = c.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        while connected && started.elapsed().as_millis() < ms as u128 {
            let r = cmd_serial_poll(&mut st);
            if let Some(lines) = r.get("lines").and_then(|v| v.as_array()) {
                for line in lines {
                    if let Some(s) = line.as_str() {
                        println!("{s}");
                    }
                }
            }
            connected = r.get("connected").and_then(|v| v.as_bool()).unwrap_or(false);
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = cmd_serial_disconnect(&mut st);
        let _ = fs::remove_dir_all(&dir);
        return;
    }
    let preview_phone = env::var("S6F0M_PREVIEW_PHONE").is_ok();

    // Linux: prefer XWayland when DISPLAY is present. GTK's Wayland path can
    // start without showing a usable WebKit surface on some desktops. Also
    // disable WebKit's compositing/DMABUF paths, which are a common source of
    // blank or missing windows in VMs and on NVIDIA/Wayland systems.
    #[cfg(target_os = "linux")]
    {
        if env::var_os("GDK_BACKEND").is_none() && env::var_os("DISPLAY").is_some() {
            env::set_var("GDK_BACKEND", "x11");
        }
        if env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE").is_none() {
            env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
        }
        if env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
            env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }

    // Single instance: a second launch wakes and focuses the existing window
    // instead of opening a duplicate window.
    #[cfg(unix)]
    let instance = if preview_phone || env::var_os("S6F0M_MULTI").is_some() {
        None
    } else {
        let path = instance_socket();
        if let Ok(mut stream) = UnixStream::connect(&path) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
            let _ = stream.write_all(b"raise\n");
            let _ = stream.flush();
            println!("S6F0M Workbench is already open; raised the existing window.");
            std::process::exit(0);
        }
        let _ = fs::remove_file(&path);
        match UnixListener::bind(&path) {
            Ok(listener) => Some((listener, path)),
            Err(e) => {
                eprintln!("warning: single-instance socket unavailable: {e}");
                None
            }
        }
    };

    let config = config_dir();
    let _ = fs::create_dir_all(&config);
    ensure_builtin_project_fogs(&config);

    // Only reload explicitly saved projects from disk; ignore unsaved drafts.
    let (saved_name, saved_path, saved_content) = load_saved_project(&config);

    let state = Arc::new(Mutex::new(HostState {
        config_dir: config,
        current_path: saved_path.clone(),
        current_name: saved_name.clone(),
        serial: None,
        serial_buf: Vec::new(),
        serial_last_cr: false,
        serial_extra: Vec::new(),
        last_pin_cmd: HashMap::new(),
        pin_cmd_times: VecDeque::new(),
        last_i2s_cmd: None,
    }));

    let boot = json!({
        "content": saved_content,
        "name": saved_name,
        "path": saved_path.as_ref().map(|p| p.to_string_lossy().to_string()),
        "version": env!("CARGO_PKG_VERSION"),
        "fogs": fog_names(),
    });
    let mut init_script = format!("window.__BOOT = {};", boot);
    if let Ok(tab) = std::env::var("S6F0M_TAB") {
        if matches!(tab.as_str(), "memory" | "stats" | "lights" | "xmao" | "sim") {
            init_script.push_str(&format!("\nwindow.__BOOT.tab = {tab:?};"));
        }
    }
    // Development helper: load the phone UI in a narrow window with a mock host.
    let phone_mock = format!(
        r#"window.S6Host = {{ postMessage: function (raw) {{
        var req = JSON.parse(raw); var d = req.data || {{}};
        function reply(o) {{ setTimeout(function () {{ window.__hostReply(req.id, o); }}, 10); }}
        if (req.cmd === 'boot') {{ reply({{ content: window.__PREVIEW_SRC || '', name: 'rgb.mfbs', path: null, version: '0.2.0', fogs: ['Beacon', 'Halo', 'Npxlm', 'Thermo'] }}); }}
        else if (req.cmd === 'list_boards') {{ reply({{ xiao: [], all: [] }}); }}
        else if (req.cmd === 'autosave') {{ reply({{ ok: true }}); }}
        else if (req.cmd === 'run') {{ reply({{ ok: true, log: 'S6F0M tint: onboard RGB PWM\ntint 50 50 50', cycles: 2, error_line: 0, module_bytes: 348, neo_active: false, lights: {{ rgb: {{ r: 50, g: 50, b: 50 }}, neo: {{ r: 0, g: 0, b: 0 }}, strip: null }},
            stats: {{ total_functions: 62, budget: 200, api_functions: 60, fog_functions_used: 0, program_crafts: 0, entries: 2, vm_functions: 3, globals: 0, code_bytes: 287, data_bytes: 61 }},
            memory: {{ ram_used_kb: 11.8, ram_total_kb: 264, flash_used_kb: {:.1}, flash_total_kb: 2048, rows: [
              {{ region: 'SRAM', range: '0x20000000..0x20042000', used: '11.8 KB / 264 KB', accent: 'ice' }},
              {{ region: 'Flash ROM', range: '0x10000000..0x10200000', used: '{:.1} KB / 2048 KB' }},
              {{ region: 'Runtime image', range: '0x10000000..0x10020000', used: '{:.1} KB / 128 KB slot' }},
              {{ region: 'Program module', range: '0x10020000..0x1002015C', used: '0.34 KB · 348 B code+data' }},
              {{ region: 'BootROM', range: '0x00000000..0x00004000', used: '16 KB (Read-Only)' }}
            ] }},
            pins: [ {{ name: 'LEDR', dir: 'OUT · PWM', value: '50%', activity: 'PWM 1 kHz · duty 50%' }}, {{ name: 'LEDG', dir: 'OUT · PWM', value: '50%', activity: 'PWM 1 kHz · duty 50%' }}, {{ name: 'LEDB', dir: 'OUT · PWM', value: '50%', activity: 'PWM 1 kHz · duty 50%' }} ] }}); }}
        else {{ reply({{}}); }}
    }} }};"#,
        (RUNTIME_RP2040.len() + 860) as f32 / 1024.0,
        (RUNTIME_RP2040.len() + 860) as f32 / 1024.0,
        RUNTIME_RP2040.len() as f32 / 1024.0,
    );
    let (page_html, page_script, win_w, win_h, title) = if preview_phone {
        let src = serde_json::to_string(DEFAULT_SOURCE).unwrap_or_else(|_| "\"\"".to_string());
        (PHONE_HTML, format!("window.__PREVIEW_SRC = {src};\n{phone_mock}"), 430.0, 920.0, "S6F0M Workbench (phone preview)")
    } else {
        (INDEX_HTML, init_script, 1480.0, 1040.0, "S6F0M Workbench · XIAO RP2040")
    };

    let event_loop = EventLoopBuilder::<HostEvent>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(win_w, win_h))
        .with_min_inner_size(LogicalSize::new(360.0, 600.0))
        .build(&event_loop)
        .expect("cannot create window");

    let proxy = event_loop.create_proxy();
    let handler_state = state.clone();
    let handler = move |req: Request<String>| {
        let raw = req.body().to_string();
        let parsed: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("warning: ignored bad IPC message: {e}");
                return;
            }
        };
        let id = parsed.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        let cmd = parsed.get("cmd").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let data = parsed.get("data").cloned().unwrap_or(Value::Null);
        // Flash waits for BOOTSEL and copies a UF2, so run it off the WebKit
        // callback thread. A panic in any host command becomes an error reply
        // instead of taking down the whole application.
        if cmd == "flash" {
            let thread_state = handler_state.clone();
            let thread_proxy = proxy.clone();
            std::thread::spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    handle_command(&thread_state, &cmd, &data)
                }))
                .unwrap_or_else(|_| json!({ "ok": false, "error": "flash command failed; reconnect the XIAO and try again" }));
                let text = serde_json::to_string(&result).unwrap_or_else(|_| "{\"error\":\"serialize failed\"}".to_string());
                let _ = thread_proxy.send_event(HostEvent::Reply(id, text));
            });
            return;
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            handle_command(&handler_state, &cmd, &data)
        }))
        .unwrap_or_else(|_| json!({ "error": format!("host command '{cmd}' failed unexpectedly") }));
        let json_text = serde_json::to_string(&result).unwrap_or_else(|_| "{\"error\":\"serialize failed\"}".to_string());
        let _ = proxy.send_event(HostEvent::Reply(id, json_text));
    };

    let builder = WebViewBuilder::new()
        .with_html(page_html)
        .with_initialization_script(page_script)
        .with_ipc_handler(handler)
        .with_devtools(false);

    // Linux: embed the WebKitGTK webview in tao's default GTK box so the app
    // works on both X11 and Wayland. Other platforms use the normal builder.
    #[cfg(target_os = "linux")]
    let webview = {
        let vbox = window.default_vbox().expect("tao default vbox is missing");
        // For a GTK Box, wry packs the webview with expand + fill.
        builder.build_gtk(vbox).expect("cannot create webview")
    };
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window).expect("cannot create webview");

    // Wake up the existing window when a second copy of the app is started.
    #[cfg(unix)]
    let instance_path = instance.as_ref().map(|(_, p)| p.clone());
    #[cfg(unix)]
    if let Some((listener, _)) = instance {
        let proxy_raise = event_loop.create_proxy();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(mut stream) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                        let mut buf = [0u8; 32];
                        let _ = stream.read(&mut buf);
                        let _ = proxy_raise.send_event(HostEvent::Raise);
                    }
                    Err(_) => break,
                }
            }
        });
    }

    // Let the Rust/GTK side receive IDE shortcuts first, so WebKit never eats
    // Ctrl+S / Ctrl+O / Ctrl+R / F5 for its own browser actions.
    #[cfg(target_os = "linux")]
    {
        install_shortcut_handler(&webview.webview(), event_loop.create_proxy());
        install_shortcut_handler(window.gtk_window(), event_loop.create_proxy());
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                #[cfg(unix)]
                if let Some(ref p) = instance_path {
                    let _ = fs::remove_file(p);
                }
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(HostEvent::Reply(id, json_text)) => {
                let script = format!("window.__hostReply({id}, {json_text});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(HostEvent::Raise) => {
                #[cfg(target_os = "linux")]
                {
                    let gwin = window.gtk_window();
                    gwin.set_visible(true);
                    gwin.deiconify();
                    gwin.present();
                }
                window.set_minimized(false);
                window.set_visible(true);
                window.set_focus();
                let _ = webview.evaluate_script("window.__hostRaised && window.__hostRaised();");
            }
            Event::UserEvent(HostEvent::Key(name)) => {
                let safe: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let script = format!("window.__s6Shortcut && window.__s6Shortcut('{safe}');");
                let _ = webview.evaluate_script(&script);
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("s6f0m_wb_test_{}_{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unsaved_draft_is_ignored_and_removed_on_boot() {
        let cfg = temp_dir("unsaved");
        fs::write(cfg.join("last.mfbs"), "unsaved scratch code").unwrap();
        fs::write(
            cfg.join("state.json"),
            r#"{"name":"untitled.mfbs","path":null}"#,
        )
        .unwrap();
        let (name, path, content) = load_saved_project(&cfg);
        assert_eq!(name, "rgb.mfbs");
        assert!(path.is_none());
        assert_eq!(content, DEFAULT_SOURCE);
        assert!(!cfg.join("last.mfbs").exists());
        let _ = fs::remove_dir_all(&cfg);
    }

    #[test]
    fn saved_project_reloads_disk_file_not_stale_draft() {
        let cfg = temp_dir("saved");
        let proj = cfg.join("robot.mfbs");
        fs::write(&proj, "Setup { println(\"saved\") }\n").unwrap();
        fs::write(cfg.join("last.mfbs"), "unsaved edits").unwrap();
        write_saved_project(&cfg, "robot.mfbs", &proj).unwrap();
        // Simulate a leftover draft file created before v0.2.4.
        fs::write(cfg.join("last.mfbs"), "stale draft").unwrap();
        let (name, path, content) = load_saved_project(&cfg);
        assert_eq!(name, "robot.mfbs");
        assert_eq!(path, Some(proj));
        assert_eq!(content, "Setup { println(\"saved\") }\n");
        assert!(!cfg.join("last.mfbs").exists());
        let _ = fs::remove_dir_all(&cfg);
    }

    #[test]
    fn deleted_saved_project_falls_back_to_default() {
        let cfg = temp_dir("deleted");
        let missing = cfg.join("gone.mfbs");
        write_saved_project(&cfg, "gone.mfbs", &missing).unwrap();
        let (name, path, content) = load_saved_project(&cfg);
        assert_eq!(name, "rgb.mfbs");
        assert!(path.is_none());
        assert_eq!(content, DEFAULT_SOURCE);
        let _ = fs::remove_dir_all(&cfg);
    }
}
