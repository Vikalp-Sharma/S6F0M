//! JNI bridge for the S6F0M Android workbench.
//!
//! Exposes the same Rust compiler / VM / converter / UF2 builder that the
//! desktop toolchain uses. Java only handles Android UI, files and USB.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jbyteArray, jstring};
use jni::JNIEnv;
use serde_json::{json, Value};
use s6f0m::{build_firmware, compile_source, converter, MockBoard, RUNTIME_RP2040};
use s6vm::vm::fmt_num;
use s6vm::{Module, Vm};

static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

const THERMO_FOG: &str = include_str!("../../../fogs/Thermo.fog");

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

fn run_impl(content: &str, name: &str, fog_dir: &str) -> Value {
    let compiled = match compile_android(content, name, fog_dir) {
        Ok(c) => c,
        Err(err) => return err,
    };
    let module = match Module::parse(&compiled.module) {
        Ok(m) => m,
        Err(e) => return json!({ "error": e }),
    };
    let mut board = MockBoard::new(true);
    let mut vm = match Vm::new(&compiled.module) {
        Ok(v) => v,
        Err(e) => return json!({ "error": e }),
    };
    let mut runtime_error: Option<String> = None;
    let mut error_line = 0u32;
    let init_idx = vm.init_idx;
    let mut run = |v: &mut Vm, b: &mut MockBoard, idx: u16| -> Result<(), s6vm::S6Error> {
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
            for _ in 0..2 {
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
    let (pins, neo_active) = pins_json(&board);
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
    let result = run_impl(&content, &name, &fogs);
    jstring(&mut env, result.to_string())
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
