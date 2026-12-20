//! S6F0M Workbench: desktop shell for the S6F0M toolchain.
//!
//! The window shows the Stitch desktop workbench design in a native Rust
//! WebView. All file, build, converter, board, serial and wipe work runs in
//! this Rust host. The page talks to it with a small JSON IPC bridge.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
use wry::WebViewBuilderExtUnix;
#[cfg(target_os = "linux")]
use gtk::prelude::*;
use wry::WebViewBuilder;

const INDEX_HTML: &str = include_str!("../web/index.html");
const PHONE_HTML: &str = include_str!("../web/phone.html");
const DEFAULT_SOURCE: &str = include_str!("../../../examples/rgb.s6");

enum HostEvent {
    Reply(u64, String),
}

struct HostState {
    config_dir: PathBuf,
    current_path: Option<PathBuf>,
    current_name: String,
    serial: Option<Box<dyn serialport::SerialPort>>,
    serial_buf: Vec<u8>,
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

fn with_mfbs(name: &str) -> String {
    let trimmed = name.trim();
    let base = if trimmed.is_empty() { "untitled" } else { trimmed };
    if base.to_ascii_lowercase().ends_with(".mfbs") {
        base.to_string()
    } else {
        let stem = Path::new(base)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("untitled");
        format!("{stem}.mfbs")
    }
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
                        if seen.insert(stem.to_string()) {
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

fn write_saved_state(st: &HostState) -> Result<(), String> {
    fs::create_dir_all(&st.config_dir).map_err(|e| format!("cannot create config dir: {e}"))?;
    let state = json!({
        "name": st.current_name,
        "path": st.current_path.as_ref().map(|p| p.to_string_lossy().to_string()),
    });
    fs::write(st.config_dir.join("state.json"), state.to_string())
        .map_err(|e| format!("cannot write state: {e}"))
}

fn save_last_content(st: &HostState, content: &str) -> Result<(), String> {
    fs::create_dir_all(&st.config_dir).map_err(|e| format!("cannot create config dir: {e}"))?;
    fs::write(st.config_dir.join("last.mfbs"), content)
        .map_err(|e| format!("cannot write last.mfbs: {e}"))?;
    write_saved_state(st)
}

// ---------------------------------------------------------------------------
// Compile and simulate
// ---------------------------------------------------------------------------

fn compile_for(st: &HostState, content: &str, name: &str) -> Result<Compiled, Value> {
    let base_dir = st
        .current_path
        .as_ref()
        .and_then(|p| p.parent().map(|x| x.to_path_buf()))
        .unwrap_or_else(|| st.config_dir.clone());
    let dirs = fog_dirs(&base_dir);
    compile_source(content, Some(name), &base_dir, &dirs).map_err(|diags| {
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
    let mut vm = match Vm::new(&compiled.module) {
        Ok(v) => v,
        Err(e) => return json!({ "error": e }),
    };
    let mut runtime_error: Option<String> = None;
    let mut error_line = 0u32;
    let mut run = |v: &mut Vm, b: &mut MockBoard, idx: u16| -> Result<(), s6vm::S6Error> {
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
}

fn vid_pid_from_hex(s: &str) -> String {
    let clean = s.trim().trim_start_matches("0x").trim_start_matches("0X");
    format!("0x{:0>4}", clean.to_ascii_lowercase())
}

fn is_xiao(vid_raw: &str, pid_raw: &str, product: &str, manufacturer: &str) -> bool {
    let vid = vid_raw.trim().trim_start_matches("0x").trim_start_matches("0X").to_ascii_lowercase();
    let _ = pid_raw;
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
        for _ in 0..6 {
            let Some(dir) = cur.clone() else { break };
            if vid.is_none() {
                if let Some(v) = read_trim(&dir.join("idVendor")) {
                    vid = Some(v);
                    pid = read_trim(&dir.join("idProduct"));
                    product = read_trim(&dir.join("product")).unwrap_or_default();
                    manufacturer = read_trim(&dir.join("manufacturer")).unwrap_or_default();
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
            });
        }
    }
    out.sort_by(|a, b| a.port.cmp(&b.port));
    out
}

fn scan_usb() -> Vec<UsbDevice> {
    let mut usb: Vec<UsbDevice> = Vec::new();
    let ttys = scan_ttys();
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
            let product = read_trim(&dir.join("product")).unwrap_or_else(|| "USB device".to_string());
            let manufacturer = read_trim(&dir.join("manufacturer")).unwrap_or_default();
            let port = ttys
                .iter()
                .find(|t| t.vid == vid && t.pid == pid)
                .and_then(|t| t.port.clone());
            usb.push(UsbDevice { vid, pid, product, manufacturer, port });
        }
    }
    // Include serial ports whose USB parent was not found in the bus scan.
    for t in ttys {
        if !usb.iter().any(|u| u.vid == t.vid && u.pid == t.pid) {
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
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock => {}
        Err(_) => closed = true,
    }
    let mut lines: Vec<String> = Vec::new();
    loop {
        if let Some(pos) = st.serial_buf.iter().position(|&b| b == b'\n' || b == b'\r') {
            let mut line: Vec<u8> = st.serial_buf.drain(..=pos).collect();
            line.pop();
            // Collapse CRLF: drop a following LF after CR.
            if pos > 0 || st.serial_buf.first() == Some(&b'\n') {
                if st.serial_buf.first() == Some(&b'\n') {
                    st.serial_buf.remove(0);
                }
            }
            if !line.is_empty() {
                lines.push(String::from_utf8_lossy(&line).to_string());
            }
        } else {
            break;
        }
    }
    if st.serial_buf.len() > 4096 {
        lines.push(String::from_utf8_lossy(&st.serial_buf).to_string());
        st.serial_buf.clear();
    }
    if closed || lines.iter().any(|l| l.contains("disconnected")) {
        // Keep the port until the user disconnects; read timeouts are normal.
        closed = false;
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
    json!({ "ok": true })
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
    match serialport::new(&path, 1200).timeout(Duration::from_millis(100)).open() {
        Ok(port) => {
            drop(port);
            std::thread::sleep(Duration::from_millis(700));
            let mount = mount_rpi().is_some();
            let xiao = board_lists().0;
            let boot = xiao.iter().any(|v| v.get("kind").and_then(|k| k.as_str()) == Some("bootsel"));
            if boot || mount {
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
    let Some(mount) = mount_rpi() else {
        return json!({ "error": "RPI-RP2 drive not found. Hold BOOT while plugging USB, wait for the drive, then try again." });
    };
    let name = file_name_of(&file);
    let dest = mount.join(&name);
    match fs::copy(&file, &dest) {
        Ok(bytes) => json!({
            "file": file.to_string_lossy(),
            "mount": mount.to_string_lossy(),
            "bytes": bytes,
        }),
        Err(e) => json!({ "error": format!("copy failed: {e}") }),
    }
}

// ---------------------------------------------------------------------------
// File commands
// ---------------------------------------------------------------------------

fn cmd_autosave(st: &mut HostState, data: &Value) -> Value {
    let content = data.get("content").and_then(|v| v.as_str()).unwrap_or("");
    if let Some(name) = data.get("name").and_then(|v| v.as_str()) {
        if !name.trim().is_empty() {
            st.current_name = name.to_string();
        }
    }
    match save_last_content(st, content) {
        Ok(()) => json!({ "ok": true }),
        Err(e) => json!({ "ok": false, "error": e }),
    }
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
            let _ = save_last_content(st, &content);
            json!({ "name": name, "path": path.to_string_lossy(), "content": content })
        }
        Err(e) => json!({ "error": format!("cannot read {}: {e}", path.display()) }),
    }
}

fn cmd_save(st: &mut HostState, data: &Value) -> Value {
    let content = data.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let save_as = data.get("saveAs").and_then(|v| v.as_bool()).unwrap_or(false);
    if let Some(name) = data.get("name").and_then(|v| v.as_str()) {
        if !name.trim().is_empty() {
            st.current_name = with_mfbs(name);
        }
    }
    let target: PathBuf = if save_as || st.current_path.is_none() {
        let Some(p) = rfd::FileDialog::new()
            .set_title(if save_as { "Save S6F0M file as" } else { "Save S6F0M file" })
            .add_filter("S6F0M (.mfbs)", &["mfbs"])
            .set_file_name(with_mfbs(&st.current_name))
            .save_file()
        else {
            return json!({ "canceled": true });
        };
        if p.extension().is_none() {
            p.with_extension("mfbs")
        } else if save_as && !p.to_string_lossy().to_ascii_lowercase().ends_with(".mfbs") {
            p.with_extension("mfbs")
        } else {
            p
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
            let _ = save_last_content(st, content);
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

fn cmd_save_fog(data: &Value) -> Value {
    let name = data.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let source = data.get("source").and_then(|v| v.as_str()).unwrap_or("");
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return json!({ "error": "Fog name must be one word (letters, digits, underscore)" });
    }
    let dir = env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join("fogs");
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

// ---------------------------------------------------------------------------
// IPC dispatcher
// ---------------------------------------------------------------------------

fn handle_command(state: &Arc<Mutex<HostState>>, cmd: &str, data: &Value) -> Value {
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
        "open" => cmd_open(&mut st),
        "save" => cmd_save(&mut st, data),
        "save_logs" => cmd_save_logs(data),
        "convert" => cmd_convert(data),
        "save_fog" => cmd_save_fog(data),
        "build" => cmd_build(&st, data),
        "run" => cmd_run(&st, data),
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
    let st = HostState {
        config_dir: dir.clone(),
        current_path: None,
        current_name: "rgb.mfbs".to_string(),
        serial: None,
        serial_buf: Vec::new(),
    };
    let run = cmd_run(&st, &json!({ "content": DEFAULT_SOURCE, "name": "rgb.mfbs", "cycles": 2 }));
    let ok = run.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    let log = run.get("log").and_then(|v| v.as_str()).unwrap_or("");
    let pins = run.get("pins").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
    let total = run.pointer("/stats/total_functions").and_then(|v| v.as_u64()).unwrap_or(0);
    let ram = run.pointer("/memory/ram_used_kb").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let compiled = compile_for(&st, DEFAULT_SOURCE, "rgb.mfbs");
    let uf2 = compiled.ok().and_then(|c| build_firmware(&c.module).ok()).map(|u| u.len()).unwrap_or(0);
    let css = INDEX_HTML.len();
    println!("self-test: run_ok={ok} log_lines={} pins={pins} functions={total} ram_kb={ram:.1} uf2_bytes={uf2} desktop_html_bytes={css}", log.lines().count());
    let _ = fs::remove_dir_all(&dir);
    if ok && total > 0 && pins > 0 && uf2 > 0 { 0 } else { 1 }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        std::process::exit(self_test());
    }
    let preview_phone = env::var("S6F0M_PREVIEW_PHONE").is_ok();
    let config = config_dir();
    let _ = fs::create_dir_all(&config);

    // Load the last edited code automatically.
    let mut saved_name = "rgb.mfbs".to_string();
    let mut saved_path: Option<PathBuf> = None;
    if let Ok(text) = fs::read_to_string(config.join("state.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            if let Some(n) = v.get("name").and_then(|x| x.as_str()) {
                if !n.trim().is_empty() {
                    saved_name = n.to_string();
                }
            }
            if let Some(p) = v.get("path").and_then(|x| x.as_str()) {
                if !p.is_empty() {
                    saved_path = Some(PathBuf::from(p));
                }
            }
        }
    }
    let saved_content = fs::read_to_string(config.join("last.mfbs")).unwrap_or_else(|_| DEFAULT_SOURCE.to_string());

    let state = Arc::new(Mutex::new(HostState {
        config_dir: config,
        current_path: saved_path.clone(),
        current_name: saved_name.clone(),
        serial: None,
        serial_buf: Vec::new(),
    }));

    let boot = json!({
        "content": saved_content,
        "name": saved_name,
        "path": saved_path.as_ref().map(|p| p.to_string_lossy().to_string()),
        "version": env!("CARGO_PKG_VERSION"),
        "fogs": fog_names(),
    });
    let init_script = format!("window.__BOOT = {};", boot);
    // Development helper: load the phone UI in a narrow window with a mock host.
    let phone_mock = r#"window.S6Host = { postMessage: function (raw) {
        var req = JSON.parse(raw); var d = req.data || {};
        function reply(o) { setTimeout(function () { window.__hostReply(req.id, o); }, 10); }
        if (req.cmd === 'boot') { reply({ content: window.__PREVIEW_SRC || '', name: 'rgb.mfbs', path: null, version: '0.1.0', fogs: ['Thermo'] }); }
        else if (req.cmd === 'list_boards') { reply({ xiao: [], all: [] }); }
        else if (req.cmd === 'autosave') { reply({ ok: true }); }
        else { reply({}); }
    } };"#;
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
                let msg = json!({ "__error": format!("bad IPC message: {e}") }).to_string();
                let _ = proxy.send_event(HostEvent::Reply(0, msg));
                return;
            }
        };
        let id = parsed.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        let cmd = parsed.get("cmd").and_then(|v| v.as_str()).unwrap_or("");
        let data = parsed.get("data").cloned().unwrap_or(Value::Null);
        let result = handle_command(&handler_state, cmd, &data);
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

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(HostEvent::Reply(id, json_text)) => {
                let script = format!("window.__hostReply({id}, {json_text});");
                let _ = webview.evaluate_script(&script);
            }
            _ => {}
        }
    });
}
