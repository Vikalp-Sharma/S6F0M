//! JNI bridge for the S6F0M Android workbench.
//!
//! Exposes the same Rust compiler / VM / converter / UF2 builder that the
//! desktop toolchain uses. Java only handles Android UI, files and USB.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use jni::objects::{JClass, JString};
use jni::sys::{jbyteArray, jstring};
use jni::JNIEnv;
use serde_json::{json, Value};
use s6f0m::{build_firmware, compile_source, converter, MockBoard, RUNTIME_RP2040};
use s6vm::vm::fmt_num;
use s6vm::{Module, Vm};

static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

const THERMO_FOG: &str = include_str!("../../../fogs/Thermo.fog");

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

fn set_error(msg: Option<String>) {
    if let Ok(mut g) = LAST_ERROR.lock() {
        *g = msg;
    }
}

fn jstring(env: &mut JNIEnv, s: String) -> jstring {
    env.new_string(s).map(|x| x.into_raw()).unwrap_or(std::ptr::null_mut())
}

fn get_string(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(|x| x.into()).unwrap_or_default()
}

fn fnum(x: f32) -> String {
    let mut buf = [0u8; 32];
    let n = fmt_num(x, &mut buf);
    String::from_utf8_lossy(&buf[..n]).into_owned()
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
            "mode": 0, "level": false, "pwm": 0.0,
            "dir": "PIO0 · WS2812",
            "value": format!("{count} px"),
            "activity": format!("GRB · {bright}% bright"),
        }));
    }
    (pins, neo_active)
}

fn ensure_fogs(fog_dir: &str) -> PathBuf {
    let dir = if fog_dir.trim().is_empty() {
        std::env::temp_dir().join("s6f0m_fogs")
    } else {
        PathBuf::from(fog_dir)
    };
    let _ = fs::create_dir_all(&dir);
    let thermo = dir.join("Thermo.fog");
    if !thermo.exists() {
        let _ = fs::write(&thermo, THERMO_FOG);
    }
    dir
}

fn compile_android(content: &str, name: &str, fog_dir: &str) -> Result<s6f0m::Compiled, Value> {
    let dir = ensure_fogs(fog_dir);
    let base = dir.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| dir.clone());
    let dirs = vec![dir];
    compile_source(content, Some(name), &base, &dirs).map_err(|diags| {
        let errors: Vec<Value> = diags
            .iter()
            .map(|d| json!({ "file": d.file, "line": d.line, "col": d.col, "msg": d.msg }))
            .collect();
        json!({ "errors": errors })
    })
}

fn run_impl(content: &str, name: &str, fog_dir: &str, opts: &Value) -> Value {
    let compiled = match compile_android(content, name, fog_dir) {
        Ok(c) => c,
        Err(err) => return err,
    };
    let module = match Module::parse(&compiled.module) {
        Ok(m) => m,
        Err(e) => return json!({ "error": e }),
    };
    let cycles = opts
        .get("cycles")
        .and_then(|v| v.as_u64())
        .unwrap_or(2)
        .clamp(1, 1000) as u32;
    let mut board = MockBoard::new(true);
    if let Some(sim) = opts.get("sim") {
        apply_sim_inputs(&mut board, sim);
    }
    let mut vm = match Vm::new(&compiled.module) {
        Ok(v) => v,
        Err(e) => return json!({ "error": e }),
    };
    let mut runtime_error: Option<String> = None;
    let mut error_line = 0u32;
    let init_idx = vm.init_idx;
    let run = |v: &mut Vm, b: &mut MockBoard, idx: u16| -> Result<(), s6vm::S6Error> {
        v.run(b, idx, &[]).map(|_| ())
    };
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
    if let Some(light) = opts.get("light") {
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

#[no_mangle]
pub extern "system" fn Java_com_s6f0m_workbench_MainActivity_nativeRun(
    mut env: JNIEnv,
    _class: JClass,
    content: JString,
    name: JString,
    fogs_dir: JString,
) -> jstring {
    let content = get_string(&mut env, &content);
    let name = get_string(&mut env, &name);
    let fogs = get_string(&mut env, &fogs_dir);
    let result = run_impl(&content, &name, &fogs, &Value::Null);
    jstring(&mut env, result.to_string())
}

#[no_mangle]
pub extern "system" fn Java_com_s6f0m_workbench_MainActivity_nativeRunEx(
    mut env: JNIEnv,
    _class: JClass,
    content: JString,
    name: JString,
    fogs_dir: JString,
    opts_json: JString,
) -> jstring {
    let content = get_string(&mut env, &content);
    let name = get_string(&mut env, &name);
    let fogs = get_string(&mut env, &fogs_dir);
    let opts_raw = get_string(&mut env, &opts_json);
    let opts: Value = serde_json::from_str(&opts_raw).unwrap_or(Value::Null);
    let result = run_impl(&content, &name, &fogs, &opts);
    jstring(&mut env, result.to_string())
}

#[no_mangle]
pub extern "system" fn Java_com_s6f0m_workbench_MainActivity_nativeListExamples(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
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
    jstring(&mut env, json!({ "examples": items }).to_string())
}

#[no_mangle]
pub extern "system" fn Java_com_s6f0m_workbench_MainActivity_nativeListFogs(
    mut env: JNIEnv,
    _class: JClass,
    fogs_dir: JString,
) -> jstring {
    let fogs = get_string(&mut env, &fogs_dir);
    let dir = ensure_fogs(&fogs);
    let mut items: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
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
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("fog")).unwrap_or(false) {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    if seen.insert(stem.to_ascii_lowercase()) {
                        let src = fs::read_to_string(&path).unwrap_or_default();
                        let desc = if stem.eq_ignore_ascii_case("Thermo") {
                            "MCP9808-style I2C temperature sensor helper converted from Arduino C++."
                        } else {
                            "Project Fog stored on device."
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
    jstring(&mut env, json!({ "fogs": items }).to_string())
}

#[no_mangle]
pub extern "system" fn Java_com_s6f0m_workbench_MainActivity_nativeBuildUf2(
    mut env: JNIEnv,
    _class: JClass,
    content: JString,
    name: JString,
    fogs_dir: JString,
) -> jbyteArray {
    let content = get_string(&mut env, &content);
    let name = get_string(&mut env, &name);
    let fogs = get_string(&mut env, &fogs_dir);
    set_error(None);
    match compile_android(&content, &name, &fogs) {
        Ok(c) => match build_firmware(&c.module) {
            Ok(uf2) => match env.byte_array_from_slice(&uf2) {
                Ok(arr) => arr.into_raw(),
                Err(e) => {
                    set_error(Some(format!("JNI byte array failed: {e}")));
                    std::ptr::null_mut()
                }
            },
            Err(e) => {
                set_error(Some(e));
                std::ptr::null_mut()
            }
        },
        Err(err) => {
            set_error(Some(err.to_string()));
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_s6f0m_workbench_MainActivity_nativeLastError(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    let msg = LAST_ERROR.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    jstring(&mut env, msg)
}

#[no_mangle]
pub extern "system" fn Java_com_s6f0m_workbench_MainActivity_nativeConvert(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
    name: JString,
) -> jstring {
    let path = get_string(&mut env, &path);
    let name = get_string(&mut env, &name);
    let name_opt = if name.trim().is_empty() { None } else { Some(name.as_str()) };
    let out = match converter::convert_path(std::path::Path::new(&path), name_opt) {
        Ok(r) => json!({
            "fog_name": r.fog_name,
            "source": r.source,
            "warnings": r.warnings,
            "converted": r.converted,
            "skipped": r.skipped,
            "is_sketch": r.is_sketch,
        }),
        Err(e) => json!({ "error": e }),
    };
    jstring(&mut env, out.to_string())
}
