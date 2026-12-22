//! Pure-Rust host backend: compiler, simulator, saved-only file persistence,
//! USB device scanning, UF2 flashing, CDC serial, live LEDs, Pin I/O, and PIO1 I2S.

use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use s6f0m::{build_firmware, compile_source, converter, Compiled, MockBoard, RUNTIME_RP2040};
use s6vm::vm::fmt_num;
use s6vm::{Module, Vm};
use serde_json::{json, Value};

use crate::data::DEFAULT_SOURCE;
use crate::theme::hsv_to_rgb;

#[derive(Clone, Debug)]
pub struct FogEntry {
    pub name: String,
    pub desc: String,
    pub crafts: usize,
    #[allow(dead_code)]
    pub builtin: bool,
    pub source: String,
}

#[derive(Clone, Debug)]
pub struct DiagEntry {
    #[allow(dead_code)]
    pub file: Option<String>,
    pub line: u32,
    pub col: u32,
    pub msg: String,
}

#[derive(Clone, Debug)]
pub struct PinSimRow {
    pub name: String,
    #[allow(dead_code)]
    pub gpio: String,
    pub dir: String,
    pub value: String,
    pub level: bool,
    pub pwm: f32,
    pub servo_angle: Option<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct LightsSnapshot {
    pub rgb_pct: [f32; 3],
    pub neo_rgb: [u8; 3],
}

#[derive(Clone, Debug)]
pub struct MemoryRow {
    pub region: String,
    pub range: String,
    pub used: String,
    pub accent: u8, // 0=normal, 1=ice, 2=amber
}

#[derive(Clone, Debug)]
pub struct MemoryReport {
    pub ram_used_kb: f32,
    pub ram_total_kb: f32,
    pub flash_used_kb: f32,
    pub flash_total_kb: f32,
    pub rows: Vec<MemoryRow>,
}

#[derive(Clone, Debug)]
pub struct StatsReport {
    pub api_functions: usize,
    pub fog_functions_used: usize,
    pub program_crafts: usize,
    pub entries: usize,
    pub total_functions: usize,
    pub budget: usize,
    pub globals: usize,
    pub vm_functions: usize,
    pub code_bytes: usize,
    pub data_bytes: usize,
    pub uses: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SimConfig {
    pub adc: [u16; 4], // D0..D3
    pub inputs: [bool; 6], // D0..D5
    pub temp: f32,
    pub mcp9808_enabled: bool,
    pub mcp9808_temp: f32,
    pub uart: String,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            adc: [2048, 0, 0, 0],
            inputs: [false; 6],
            temp: 27.0,
            mcp9808_enabled: true,
            mcp9808_temp: 25.5,
            uart: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LightOverride {
    pub target_neo: bool,
    pub hue: f32,
    pub sat: f32,
    pub bright: f32,
}

#[derive(Clone, Debug)]
pub struct RunResult {
    pub ok: bool,
    pub errors: Vec<DiagEntry>,
    pub fatal_error: Option<String>,
    pub runtime_error: Option<String>,
    pub error_line: u32,
    pub log: String,
    pub cycles: u32,
    pub module_bytes: usize,
    pub pins: Vec<PinSimRow>,
    pub lights: LightsSnapshot,
    pub memory: Option<MemoryReport>,
    pub stats: Option<StatsReport>,
}

#[derive(Clone, Debug)]
pub struct BoardEntry {
    pub name: String,
    pub path: Option<String>,
    pub vid: String,
    pub pid: String,
    pub product: String,
    pub manufacturer: String,
    pub xiao: bool,
    pub kind: String, // "cdc", "bootsel", "usb"
}

#[derive(Clone, Debug, Default)]
pub struct BoardsSnapshot {
    pub xiao: Vec<BoardEntry>,
    pub all: Vec<BoardEntry>,
    pub rpi_mount: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ConvertOutcome {
    pub fog_name: String,
    pub source: String,
    pub warnings: Vec<String>,
    pub converted: usize,
    pub is_sketch: bool,
}

#[derive(Clone, Debug)]
pub enum PinPollValue {
    In { val: bool, mv: i32 },
    #[allow(dead_code)]
    Out { mv: i32 },
    #[allow(dead_code)]
    Servo { angle: u16 },
    I2s,
}

pub struct HostState {
    pub config_dir: PathBuf,
    pub current_path: Option<PathBuf>,
    pub current_name: String,
    pub serial: Option<Box<dyn serialport::SerialPort>>,
    pub serial_buf: Vec<u8>,
    pub serial_last_cr: bool,
    pub serial_extra: Vec<String>,
    pub last_pin_cmd: HashMap<String, Instant>,
    pub pin_cmd_times: VecDeque<Instant>,
    pub last_i2s_cmd: Option<Instant>,
}

impl HostState {
    pub fn new(config_dir: PathBuf, current_path: Option<PathBuf>, current_name: String) -> Self {
        Self {
            config_dir,
            current_path,
            current_name,
            serial: None,
            serial_buf: Vec::new(),
            serial_last_cr: false,
            serial_extra: Vec::new(),
            last_pin_cmd: HashMap::new(),
            pin_cmd_times: VecDeque::new(),
            last_i2s_cmd: None,
        }
    }

    pub fn base_dir(&self) -> PathBuf {
        self.current_path
            .as_ref()
            .and_then(|p| p.parent().map(|x| x.to_path_buf()))
            .unwrap_or_else(|| self.config_dir.clone())
    }
}

pub fn fnum(x: f32) -> String {
    let mut buf = [0u8; 32];
    let n = fmt_num(x, &mut buf);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

pub fn home_dir() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_dir() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("s6f0m");
        }
    }
    home_dir().join(".config").join("s6f0m")
}

#[cfg(unix)]
pub fn instance_socket() -> PathBuf {
    if let Some(dir) = env::var_os("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("s6f0m-workbench.sock");
        }
    }
    let user = env::var("USER").unwrap_or_else(|_| "user".to_string());
    env::temp_dir().join(format!("s6f0m-workbench-{user}.sock"))
}

pub fn ensure_builtin_project_fogs(dir: &Path) {
    let fogs = dir.join("fogs");
    let _ = fs::create_dir_all(&fogs);
}

pub fn with_mfbs(name: &str) -> String {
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

pub fn file_name_of(path: &Path) -> String {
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

pub fn fog_dirs(base_dir: &Path) -> Vec<PathBuf> {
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

pub fn list_fogs(cfg_dir: &Path) -> Vec<FogEntry> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    for f in s6f0m::fogdata::BUILTIN_FOGS {
        seen.insert(f.name.to_ascii_lowercase());
        items.push(FogEntry {
            name: f.name.to_string(),
            desc: f.description.to_string(),
            crafts: f.crafts,
            builtin: true,
            source: f.source.to_string(),
        });
    }
    for dir in fog_dirs(cfg_dir) {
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
                            items.push(FogEntry {
                                name: stem.to_string(),
                                desc: desc.to_string(),
                                crafts: src.lines().filter(|l| l.trim_start().starts_with("craft ")).count(),
                                builtin: false,
                                source: src,
                            });
                        }
                    }
                }
            }
        }
    }
    items
}

pub fn remove_stale_draft(config: &Path) {
    let draft = config.join("last.mfbs");
    if draft.exists() {
        let _ = fs::remove_file(draft);
    }
}

pub fn write_saved_project(config: &Path, name: &str, path: &Path) -> Result<(), String> {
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
pub fn load_saved_project(config: &Path) -> (String, Option<PathBuf>, String) {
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
        let _ = fs::write(
            &state_file,
            json!({ "name": "rgb.mfbs", "path": Value::Null, "saved": false }).to_string(),
        );
    }
    ("rgb.mfbs".to_string(), None, DEFAULT_SOURCE.to_string())
}

pub fn compile_in_dir(content: &str, name: &str, base_dir: &Path) -> Result<Compiled, Vec<DiagEntry>> {
    let dirs = fog_dirs(base_dir);
    compile_source(content, Some(name), base_dir, &dirs).map_err(|diags| {
        diags
            .iter()
            .map(|d| DiagEntry {
                file: d.file.clone(),
                line: d.line,
                col: d.col,
                msg: d.msg.clone(),
            })
            .collect()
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

fn collect_pins(board: &MockBoard) -> Vec<PinSimRow> {
    let mut pins = Vec::new();
    let servo_map: HashMap<u8, f32> = board.servo_snapshot().into_iter().collect();
    for (pin, mode, level, pwm) in board.pin_snapshot() {
        let servo_angle = servo_map.get(&pin).copied();
        let (dir, value) = if let Some(ang) = servo_angle {
            ("OUT · SERVO".to_string(), format!("{}°", fnum(ang)))
        } else if pwm > 0.0 {
            ("OUT · PWM".to_string(), format!("{}%", fnum(pwm)))
        } else {
            let lvl = if level { "HIGH" } else { "LOW" };
            match mode {
                0 => ("IN · GPIO".to_string(), lvl.to_string()),
                1 => ("OUT · GPIO".to_string(), lvl.to_string()),
                2 => ("IN · PULL-UP".to_string(), lvl.to_string()),
                3 => ("IN · PULL-DOWN".to_string(), lvl.to_string()),
                _ => ("HI-Z".to_string(), "LOW".to_string()),
            }
        };
        pins.push(PinSimRow {
            name: pin_short_name(pin),
            gpio: format!("GPIO{pin}"),
            dir,
            value,
            level,
            pwm,
            servo_angle,
        });
    }
    if let Some((pin, count, _bright)) = board.neo_snapshot() {
        pins.push(PinSimRow {
            name: "NEOPIX".into(),
            gpio: format!("GPIO{pin} · PIO0"),
            dir: "PIO0 · WS2812".into(),
            value: format!("{count} px"),
            level: false,
            pwm: 0.0,
            servo_angle: None,
        });
    }
    pins
}

fn apply_sim_inputs(board: &mut MockBoard, sim: &SimConfig) {
    for (idx, pin_name) in ["d0", "d1", "d2", "d3"].iter().enumerate() {
        if let Some(pin) = s6vm::pin_lookup(pin_name) {
            board.set_adc(pin, sim.adc[idx] as f32);
        }
    }
    for (idx, pin_name) in ["d0", "d1", "d2", "d3", "d4", "d5"].iter().enumerate() {
        if let Some(pin) = s6vm::pin_lookup(pin_name) {
            board.set_input(pin, sim.inputs[idx]);
        }
    }
    board.set_temp(sim.temp);
    if !sim.uart.is_empty() {
        board.push_uart_input(&sim.uart);
    }
    if sim.mcp9808_enabled {
        let mut raw = (sim.mcp9808_temp * 16.0).round() as i32;
        let neg = raw < 0;
        raw = if neg { (raw + 0x2000).clamp(0, 0x1fff) } else { raw.clamp(0, 0x0fff) };
        let hi = ((raw >> 8) & 0x0f) as u8 | if neg { 0x10 } else { 0x00 };
        let lo = (raw & 0xff) as u8;
        board.add_i2c_device(0x18);
        board.set_reg(0x18, 0x05, hi);
        board.set_reg(0x18, 0x06, lo);
    }
}

pub fn run_sim(
    base_dir: &Path,
    content: &str,
    name: &str,
    cycles: u32,
    sim: &SimConfig,
    light_override: Option<&LightOverride>,
) -> RunResult {
    let compiled = match compile_in_dir(content, name, base_dir) {
        Ok(c) => c,
        Err(errors) => {
            return RunResult {
                ok: false,
                errors,
                fatal_error: None,
                runtime_error: None,
                error_line: 0,
                log: String::new(),
                cycles: 0,
                module_bytes: 0,
                pins: Vec::new(),
                lights: LightsSnapshot::default(),
                memory: None,
                stats: None,
            };
        }
    };
    if let Err(e) = Module::parse(&compiled.module) {
        return RunResult {
            ok: false,
            errors: Vec::new(),
            fatal_error: Some(e.to_string()),
            runtime_error: None,
            error_line: 0,
            log: String::new(),
            cycles: 0,
            module_bytes: 0,
            pins: Vec::new(),
            lights: LightsSnapshot::default(),
            memory: None,
            stats: None,
        };
    }
    let mut board = MockBoard::new(true);
    apply_sim_inputs(&mut board, sim);
    let mut vm = match Vm::new(&compiled.module) {
        Ok(v) => v,
        Err(e) => {
            return RunResult {
                ok: false,
                errors: Vec::new(),
                fatal_error: Some(e.to_string()),
                runtime_error: None,
                error_line: 0,
                log: String::new(),
                cycles: 0,
                module_bytes: 0,
                pins: Vec::new(),
                lights: LightsSnapshot::default(),
                memory: None,
                stats: None,
            };
        }
    };
    let mut runtime_error = None;
    let mut error_line = 0u32;
    let init_idx = vm.init_idx;
    if let Err(e) = vm.run(&mut board, init_idx, &[]) {
        runtime_error = Some(format!("runtime error in {} at line {}: {}", vm.func_name(e.func), e.line, e.msg));
        error_line = e.line;
    } else if let Some(state_idx) = vm.state_idx {
        if let Err(e) = vm.run(&mut board, state_idx, &[]) {
            runtime_error = Some(format!("runtime error in {} at line {}: {}", vm.func_name(e.func), e.line, e.msg));
            error_line = e.line;
        }
    }
    let mut executed = 0u32;
    if runtime_error.is_none() {
        if let Some(pool) = vm.pool_idx {
            for _ in 0..cycles.clamp(1, 1000) {
                if let Err(e) = vm.run(&mut board, pool, &[]) {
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
    if let Some(ov) = light_override {
        let [r, g, b] = hsv_to_rgb(ov.hue, ov.sat / 100.0, ov.bright / 100.0);
        if ov.target_neo {
            board.set_onboard_neo_rgb([
                (r * 255.0).round() as u8,
                (g * 255.0).round() as u8,
                (b * 255.0).round() as u8,
            ]);
        } else {
            board.set_rgb_percent(r * 100.0, g * 100.0, b * 100.0);
        }
    }
    let pins = collect_pins(&board);
    let lights = LightsSnapshot {
        rgb_pct: board.rgb_snapshot(),
        neo_rgb: board.onboard_neo_snapshot(),
    };
    let module_len = compiled.module.len();
    let vm_ram = std::mem::size_of_val(&vm) + 2048;
    let runtime_bytes = RUNTIME_RP2040.len();
    let flash_bytes = runtime_bytes + module_len + 512;
    let ram_kb = vm_ram as f32 / 1024.0;
    let flash_kb = flash_bytes as f32 / 1024.0;
    let s = &compiled.stats;
    let memory = MemoryReport {
        ram_used_kb: ram_kb,
        ram_total_kb: 264.0,
        flash_used_kb: flash_kb,
        flash_total_kb: 2048.0,
        rows: vec![
            MemoryRow { region: "SRAM".into(), range: "0x20000000..0x20042000".into(), used: format!("{ram_kb:.1} KB / 264 KB"), accent: 1 },
            MemoryRow { region: "Flash ROM".into(), range: "0x10000000..0x10200000".into(), used: format!("{flash_kb:.1} KB / 2048 KB"), accent: 0 },
            MemoryRow { region: "Runtime image".into(), range: "0x10000000..0x10020000".into(), used: format!("{:.1} KB / 128 KB slot", runtime_bytes as f32 / 1024.0), accent: 0 },
            MemoryRow { region: "Program module".into(), range: format!("0x10020000..0x{:08X}", 0x1002_0000u32 + module_len as u32), used: format!("{:.2} KB · {} B code+data", module_len as f32 / 1024.0, s.code_bytes + s.data_bytes), accent: 0 },
            MemoryRow { region: "VM heap".into(), range: "lists, globals, stacks".into(), used: "12 lists × 32 f32 = 1.5 KB".into(), accent: 0 },
            MemoryRow { region: "Strings".into(), range: "static + scratch".into(), used: format!("{} B static · 768 B max", s.data_bytes), accent: 0 },
            MemoryRow { region: "BootROM".into(), range: "0x00000000..0x00004000".into(), used: "16 KB (Read-Only)".into(), accent: 0 },
            MemoryRow { region: "SIO / GPIO".into(), range: "0xD0000000..0xD0000180".into(), used: "Core0 IO Bus".into(), accent: 2 },
        ],
    };
    let stats = StatsReport {
        api_functions: s.api_functions,
        fog_functions_used: s.fog_functions_used,
        program_crafts: s.program_crafts,
        entries: s.entries,
        total_functions: s.total_functions,
        budget: s.budget,
        globals: s.globals,
        vm_functions: s.vm_functions,
        code_bytes: s.code_bytes,
        data_bytes: s.data_bytes,
        uses: compiled.uses,
    };
    RunResult {
        ok: runtime_error.is_none(),
        errors: Vec::new(),
        fatal_error: None,
        runtime_error,
        error_line,
        log,
        cycles: executed,
        module_bytes: module_len,
        pins,
        lights,
        memory: Some(memory),
        stats: Some(stats),
    }
}

// ---------------------------------------------------------------------------
// Boards, USB, Serial, Wipe, UF2 Flash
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

fn is_xiao(vid_raw: &str, product: &str, manufacturer: &str) -> bool {
    let vid = vid_raw.trim().trim_start_matches("0x").trim_start_matches("0X").to_ascii_lowercase();
    let text = format!("{product} {manufacturer}").to_ascii_lowercase();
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
    let mut usb = Vec::new();
    let ttys = scan_ttys();
    let mut matched_ttys = HashSet::new();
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
                    (canon.is_some() && t.sysfs_path == canon)
                        || (canon.is_none()
                            && t.vid == vid
                            && t.pid == pid
                            && t.port.as_deref().map(|p| !matched_ttys.contains(p)).unwrap_or(false))
                })
                .and_then(|t| t.port.clone());
            if let Some(ref p) = port {
                matched_ttys.insert(p.clone());
            }
            usb.push(UsbDevice { vid, pid, product, manufacturer, port, sysfs_path: canon });
        }
    }
    for t in ttys {
        if !t.port.as_deref().map(|p| matched_ttys.contains(p)).unwrap_or(false) {
            usb.push(t);
        }
    }
    usb
}

pub fn mount_rpi() -> Option<PathBuf> {
    let mut candidates = Vec::new();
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

pub fn ensure_rpi_mount() -> Option<PathBuf> {
    if let Some(path) = mount_rpi() {
        return Some(path);
    }
    let label = Path::new("/dev/disk/by-label/RPI-RP2");
    if label.exists() {
        let _ = std::process::Command::new("udisksctl").arg("mount").arg("-b").arg(label).output();
        std::thread::sleep(Duration::from_millis(800));
    }
    mount_rpi()
}

pub fn copy_uf2_to_rpi(file: &Path) -> Result<(u64, PathBuf, PathBuf), String> {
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
                mount = None;
            }
        }
    }
    Err(last)
}

pub fn flash_uf2_file(file: &Path) -> Result<(u64, String), String> {
    copy_uf2_to_rpi(file)
        .map(|(bytes, mount, _)| (bytes, mount.to_string_lossy().to_string()))
        .map_err(|e| format!("{e}. Hold BOOT while plugging USB, wait for the drive, then try again."))
}

pub fn list_boards() -> BoardsSnapshot {
    let usb = scan_usb();
    let mut all = Vec::new();
    let mut xiao_cdc = Vec::new();
    let mut xiao_boot = Vec::new();
    let mut xiao_usb = Vec::new();
    for d in &usb {
        let xiao = is_xiao(&d.vid, &d.product, &d.manufacturer);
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
        let entry = BoardEntry {
            name,
            path: d.port.clone(),
            vid: d.vid.clone(),
            pid: d.pid.clone(),
            product: d.product.clone(),
            manufacturer: d.manufacturer.clone(),
            xiao,
            kind: kind.to_string(),
        };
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
    BoardsSnapshot {
        xiao,
        all,
        rpi_mount: mount_rpi().map(|p| p.to_string_lossy().to_string()),
    }
}

pub fn boards_json(b: &BoardsSnapshot) -> Value {
    let enc = |v: &[BoardEntry]| -> Vec<Value> {
        v.iter()
            .map(|e| {
                json!({
                    "name": e.name, "path": e.path, "vid": e.vid, "pid": e.pid,
                    "product": e.product, "manufacturer": e.manufacturer,
                    "xiao": e.xiao, "kind": e.kind,
                })
            })
            .collect()
    };
    json!({ "xiao": enc(&b.xiao), "all": enc(&b.all), "rpi_mount": b.rpi_mount })
}

pub fn xiao_cdc_path() -> Option<String> {
    list_boards()
        .xiao
        .into_iter()
        .find(|d| d.kind == "cdc")
        .and_then(|d| d.path)
}

pub fn bootsel_active() -> bool {
    mount_rpi().is_some()
        || Path::new("/dev/disk/by-label/RPI-RP2").exists()
        || list_boards().xiao.iter().any(|d| d.kind == "bootsel")
}

pub fn send_touch_wait(path: &str, per_try_ms: u64) -> (Result<(), String>, bool) {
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
        let started = Instant::now();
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

pub fn wipe_touch(path: &str) -> Result<String, String> {
    let target = if path.is_empty() {
        xiao_cdc_path().unwrap_or_default()
    } else {
        path.to_string()
    };
    if target.is_empty() {
        return Err("No XIAO serial port found. Hold BOOT while plugging USB, then use Copy UF2 to RPI-RP2.".into());
    }
    let (res, boot) = send_touch_wait(&target, 1000);
    match res {
        Ok(()) => {
            let _ = ensure_rpi_mount();
            if boot || bootsel_active() {
                Ok(format!("1200-baud touch sent to {target}. BOOTSEL is active. Use Copy UF2 to RPI-RP2 to erase and flash."))
            } else {
                Ok(format!("1200-baud touch sent to {target}. If BOOTSEL did not activate, hold BOOT while plugging USB."))
            }
        }
        Err(e) => Err(format!("Cannot open {target} at 1200 baud: {e}. Hold BOOT while plugging USB instead.")),
    }
}

pub fn flash_source(base_dir: &Path, cfg_dir: &Path, content: &str, name: &str) -> Result<(u64, String, Option<String>), String> {
    let compiled = compile_in_dir(content, name, base_dir).map_err(|errs| {
        errs.first()
            .map(|d| format!("line {}: {}", d.line, d.msg))
            .unwrap_or_else(|| "compile error".to_string())
    })?;
    let uf2 = build_firmware(&compiled.module)?;
    let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or("program");
    let dir = cfg_dir.join("flash");
    let _ = fs::create_dir_all(&dir);
    let file = dir.join(format!("{stem}.uf2"));
    fs::write(&file, &uf2).map_err(|e| format!("cannot write {}: {e}", file.display()))?;

    let cdc_path = xiao_cdc_path();
    let mut touched = None;
    if ensure_rpi_mount().is_none() {
        if let Some(ref p) = cdc_path {
            send_touch_wait(p, 1500).0.map_err(|e| {
                format!("cannot open {p} at 1200 baud: {e}. Close Serial Monitor and try again.")
            })?;
            touched = Some(p.clone());
        }
    }
    let mut found = None;
    for attempt in 0..40 {
        let m = if attempt % 4 == 0 { ensure_rpi_mount() } else { mount_rpi() };
        if m.is_some() {
            found = m;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if found.is_none() {
        let msg = if cdc_path.is_some() || touched.is_some() {
            "RPI-RP2 drive did not appear. Unplug, hold BOOT, plug USB, then click Flash & Run."
        } else {
            "No XIAO serial port or RPI-RP2 drive found. Hold BOOT while plugging USB, then click Flash & Run."
        };
        return Err(format!("{msg} (saved UF2 at {})", file.display()));
    }
    let (bytes, _mount, dest) = copy_uf2_to_rpi(&file)?;
    Ok((bytes, dest.to_string_lossy().to_string(), touched))
}

pub fn build_uf2_dialog(base_dir: &Path, content: &str, name: &str) -> Result<Option<(PathBuf, usize)>, Vec<DiagEntry>> {
    let compiled = compile_in_dir(content, name, base_dir)?;
    let uf2 = build_firmware(&compiled.module).map_err(|e| vec![DiagEntry { file: None, line: 0, col: 0, msg: e }])?;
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
        return Ok(None);
    };
    if path.extension().is_none() {
        path.set_extension("uf2");
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(&path, &uf2).map_err(|e| vec![DiagEntry { file: None, line: 0, col: 0, msg: format!("cannot write {}: {e}", path.display()) }])?;
    Ok(Some((path, uf2.len())))
}

pub fn convert_dialog(folder: bool) -> Option<Result<ConvertOutcome, String>> {
    let picked = if folder {
        rfd::FileDialog::new().set_title("Choose an Arduino library or sketch folder").pick_folder()
    } else {
        rfd::FileDialog::new()
            .set_title("Choose an Arduino / C++ file")
            .add_filter("Arduino / C++", &["cpp", "h", "hpp", "ino", "c"])
            .pick_file()
    }?;
    let name = if folder {
        picked.file_name().and_then(|s| s.to_str()).map(|s| s.to_string())
    } else {
        picked.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string())
    };
    Some(converter::convert_path(&picked, name.as_deref()).map(|r| ConvertOutcome {
        fog_name: r.fog_name,
        source: r.source,
        warnings: r.warnings,
        converted: r.converted.len(),
        is_sketch: r.is_sketch,
    }))
}

pub fn save_fog(cfg_dir: &Path, name: &str, source: &str) -> Result<PathBuf, String> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Fog name must be one word (letters, digits, underscore)".into());
    }
    let dir = cfg_dir.join("fogs");
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let path = dir.join(format!("{name}.fog"));
    fs::write(&path, source).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path)
}

pub fn serial_connect(st: &mut HostState, path: &str, baud: u32) -> Result<(), String> {
    if path.is_empty() {
        return Err("serial port path is empty".into());
    }
    let mut port = serialport::new(path, baud)
        .timeout(Duration::from_millis(5))
        .open()
        .map_err(|e| format!("cannot open {path}: {e}"))?;
    let _ = port.write_data_terminal_ready(true);
    st.serial = Some(port);
    st.serial_buf.clear();
    st.serial_last_cr = false;
    Ok(())
}

pub fn drain_lines_into(buf: &mut Vec<u8>, last_cr: &mut bool, out: &mut Vec<String>) {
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

pub fn serial_poll(st: &mut HostState) -> (bool, Vec<String>) {
    let Some(port) = st.serial.as_mut() else {
        return (false, Vec::new());
    };
    let mut buf = [0u8; 4096];
    let mut closed = false;
    match port.read(&mut buf) {
        Ok(n) if n > 0 => st.serial_buf.extend_from_slice(&buf[..n]),
        Ok(_) => {}
        Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
        Err(_) => closed = true,
    }
    let mut lines = std::mem::take(&mut st.serial_extra);
    drain_lines_into(&mut st.serial_buf, &mut st.serial_last_cr, &mut lines);
    if closed {
        st.serial = None;
        st.serial_buf.clear();
        st.serial_last_cr = false;
        st.serial_extra.clear();
    }
    (!closed, lines)
}

pub fn serial_write(st: &mut HostState, data: &str) -> Result<(), String> {
    let Some(port) = st.serial.as_mut() else {
        return Err("serial port is not connected".into());
    };
    port.write_all(data.as_bytes())
        .and_then(|_| port.flush())
        .map_err(|e| e.to_string())
}

pub fn serial_disconnect(st: &mut HostState) {
    st.serial = None;
    st.serial_buf.clear();
    st.serial_last_cr = false;
    st.serial_extra.clear();
}

pub fn write_cdc_line(st: &mut HostState, line: &str) -> Result<String, String> {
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

pub fn cdc_transact(st: &mut HostState, line: &str, expect_prefix: &str, timeout_ms: u64) -> Result<(String, String), String> {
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
            let mut matched = None;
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
        return Err("timeout waiting for XIAO reply".into());
    }
    let path = xiao_cdc_path().ok_or_else(|| "No XIAO CDC serial port found".to_string())?;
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
    Err("timeout waiting for XIAO reply".into())
}

pub fn check_pin_rate_limit(st: &mut HostState, key: &str) -> Result<(), String> {
    let now = Instant::now();
    if let Some(prev) = st.last_pin_cmd.get(key) {
        let elapsed = now.duration_since(*prev);
        if elapsed < Duration::from_millis(100) {
            return Err(format!("Rate limit on {key}: wait {} ms", 100 - elapsed.as_millis()));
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
        return Err("Rate limit: max 8 pin commands/sec".into());
    }
    st.last_pin_cmd.insert(key.to_string(), now);
    st.pin_cmd_times.push_back(now);
    Ok(())
}

pub fn parse_pin_kv(reply: &str) -> HashMap<String, i32> {
    let mut out = HashMap::new();
    for tok in reply.split_whitespace() {
        if let Some((k, v)) = tok.split_once('=') {
            if let Ok(n) = v.parse::<i32>() {
                out.insert(k.to_string(), n);
            }
        }
    }
    out
}

pub fn is_valid_d_pin(pin: &str) -> bool {
    matches!(pin, "D0" | "D1" | "D2" | "D3" | "D4" | "D5" | "D6" | "D7" | "D8" | "D9" | "D10")
}

pub fn send_pin_cmd(st: &mut HostState, action: &str, pin: &str, mv: u16) -> Result<(String, HashMap<String, i32>), (bool, String)> {
    let pin = pin.to_ascii_uppercase();
    let is_all = action == "off" && pin == "ALL";
    if !is_all && !is_valid_d_pin(&pin) {
        return Err((false, format!("Invalid pin '{pin}' (use D0..D10)")));
    }
    let key = if is_all { "ALL" } else { pin.as_str() };
    check_pin_rate_limit(st, key).map_err(|m| (true, m))?;
    if st.serial.is_none() && xiao_cdc_path().is_none() {
        return Err((false, "offline".into()));
    }
    let line = match action {
        "in" => format!("@s6 pin in {pin}\n"),
        "out" => format!("@s6 pin out {pin} {}\n", mv.min(3300)),
        "off" if is_all => "@s6 pin off all\n".into(),
        "off" => format!("@s6 pin off {pin}\n"),
        _ => return Err((false, format!("unknown pin action '{action}'"))),
    };
    let (_path, reply) = cdc_transact(st, &line, "[s6f0m] pin ", 400).map_err(|e| (false, e))?;
    if reply.starts_with("[s6f0m] err:") {
        let err = reply.trim_start_matches("[s6f0m] err:").trim().to_string();
        let rl = err.to_ascii_lowercase().contains("rate limit");
        return Err((rl, err));
    }
    let kv = parse_pin_kv(&reply);
    Ok((reply, kv))
}

pub fn send_servo_cmd(st: &mut HostState, pin: &str, angle: Option<u16>) -> Result<(String, HashMap<String, i32>), (bool, String)> {
    let pin = pin.to_ascii_uppercase();
    if !is_valid_d_pin(&pin) {
        return Err((false, format!("Invalid pin '{pin}' (use D0..D10)")));
    }
    check_pin_rate_limit(st, &pin).map_err(|m| (true, m))?;
    if st.serial.is_none() && xiao_cdc_path().is_none() {
        return Err((false, "offline".into()));
    }
    let line = match angle {
        Some(deg) => format!("@s6 servo {pin} {}\n", deg.min(180)),
        None => format!("@s6 servo off {pin}\n"),
    };
    let (_path, reply) = cdc_transact(st, &line, "[s6f0m] pin ", 400).map_err(|e| (false, e))?;
    if reply.starts_with("[s6f0m] err:") {
        let err = reply.trim_start_matches("[s6f0m] err:").trim().to_string();
        let rl = err.to_ascii_lowercase().contains("rate limit");
        return Err((rl, err));
    }
    Ok((reply.clone(), parse_pin_kv(&reply)))
}

pub fn poll_pins_live(st: &mut HostState) -> Option<HashMap<String, PinPollValue>> {
    if st.serial.is_none() && xiao_cdc_path().is_none() {
        return None;
    }
    let (_path, reply) = cdc_transact(st, "@s6 pin poll\n", "[s6f0m] pinpoll", 260).ok()?;
    if reply.starts_with("[s6f0m] err:") {
        return None;
    }
    let mut map = HashMap::new();
    for tok in reply.trim_start_matches("[s6f0m] pinpoll").split_whitespace() {
        if tok == "none" { continue; }
        let parts: Vec<&str> = tok.split(':').collect();
        if parts.len() >= 3 && is_valid_d_pin(parts[0]) {
            match parts[1] {
                "in" if parts.len() >= 4 => {
                    map.insert(parts[0].to_string(), PinPollValue::In {
                        val: parts[2].parse::<i32>().unwrap_or(0) != 0,
                        mv: parts[3].parse::<i32>().unwrap_or(-1),
                    });
                }
                "out" => {
                    map.insert(parts[0].to_string(), PinPollValue::Out {
                        mv: parts[2].parse::<i32>().unwrap_or(0),
                    });
                }
                "servo" => {
                    map.insert(parts[0].to_string(), PinPollValue::Servo {
                        angle: parts[2].parse::<u16>().unwrap_or(90).min(180),
                    });
                }
                "i2s" => {
                    map.insert(parts[0].to_string(), PinPollValue::I2s);
                }
                _ => {}
            }
        }
    }
    Some(map)
}

pub fn send_i2s_cmd(
    st: &mut HostState,
    start: bool,
    preset: usize,
    rate: u32,
    freq: u32,
    vol: u32,
    wave: &str,
) -> Result<String, (bool, String)> {
    let now = Instant::now();
    if let Some(prev) = st.last_i2s_cmd {
        let elapsed = now.duration_since(prev);
        if elapsed < Duration::from_millis(150) {
            return Err((true, format!("I2S rate limit: wait {} ms", 150 - elapsed.as_millis())));
        }
    }
    st.last_i2s_cmd = Some(now);
    if st.serial.is_none() && xiao_cdc_path().is_none() {
        return Err((false, "offline".into()));
    }
    let line = if start {
        let w = match wave { "square" => "square", "saw" => "saw", _ => "sine" };
        format!("@s6 i2s start {} {} {} {} {w}\n", preset.min(2), rate.clamp(8000, 48000), freq.clamp(50, 8000), vol.min(100))
    } else {
        "@s6 i2s stop\n".into()
    };
    let (_path, reply) = cdc_transact(st, &line, "[s6f0m] i2s ", 500).map_err(|e| (false, e))?;
    if reply.starts_with("[s6f0m] err:") {
        return Err((false, reply.trim_start_matches("[s6f0m] err:").trim().to_string()));
    }
    Ok(reply)
}

pub fn self_test() -> i32 {
    let dir = env::temp_dir().join(format!("s6f0m-selftest-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    ensure_builtin_project_fogs(&dir);
    let mut st = HostState::new(dir.clone(), None, "rgb.mfbs".into());
    let mut all_ok = true;
    for ex in crate::data::EXAMPLES {
        let mut sim = SimConfig::default();
        if ex.file == "adc.s6" {
            sim.adc[0] = 2048;
        }
        let r = run_sim(&dir, ex.content, ex.file, 1, &sim, None);
        if !r.ok {
            eprintln!("self-test example failed: {}: {:?} {:?}", ex.file, r.errors, r.runtime_error);
            all_ok = false;
        }
        if ex.file == "thermo.s6" && !r.log.contains("25.5") {
            eprintln!("self-test thermo.s6 did not print 25.5: {}", r.log);
            all_ok = false;
        }
        if ex.file == "servo.s6" && !r.log.contains("servo D10/MOSI") {
            eprintln!("self-test servo.s6 did not trace servo pulses on D10: {}", r.log);
            all_ok = false;
        }
    }
    let sim = SimConfig::default();
    let run = run_sim(&dir, DEFAULT_SOURCE, "rgb.mfbs", 2, &sim, None);
    let light_rgb = run_sim(
        &dir,
        DEFAULT_SOURCE,
        "rgb.mfbs",
        1,
        &sim,
        Some(&LightOverride { target_neo: false, hue: 120.0, sat: 100.0, bright: 100.0 }),
    );
    let light_neo = run_sim(
        &dir,
        DEFAULT_SOURCE,
        "rgb.mfbs",
        1,
        &sim,
        Some(&LightOverride { target_neo: true, hue: 240.0, sat: 100.0, bright: 100.0 }),
    );
    let lights_ok = light_rgb.lights.rgb_pct[1] > 95.0
        && light_rgb.lights.rgb_pct[0] < 5.0
        && light_neo.lights.neo_rgb[2] > 245;
    let rl_ok = check_pin_rate_limit(&mut st, "D0").is_ok() && check_pin_rate_limit(&mut st, "D0").is_err();
    let kv = parse_pin_kv("[s6f0m] pin D0 in val=1 raw=2048 mv=1650");
    let kv_ok = kv.get("val") == Some(&1) && kv.get("mv") == Some(&1650);
    let servo_kv = parse_pin_kv("[s6f0m] pin D10 servo angle=90 us=1450");
    let servo_ok = servo_kv.get("angle") == Some(&90) && servo_kv.get("us") == Some(&1450);
    let uf2 = compile_in_dir(DEFAULT_SOURCE, "rgb.mfbs", &dir)
        .ok()
        .and_then(|c| build_firmware(&c.module).ok())
        .map(|u| u.len())
        .unwrap_or(0);
    let total = run.stats.as_ref().map(|s| s.total_functions).unwrap_or(0);
    let ram = run.memory.as_ref().map(|m| m.ram_used_kb).unwrap_or(0.0);
    println!(
        "self-test: native_rust=true html_bytes=0 run_ok={} examples_ok={all_ok} examples={} log_lines={} pins={} functions={total} ram_kb={ram:.1} uf2_bytes={uf2} lights_ok={lights_ok} rl_ok={rl_ok} kv_ok={kv_ok} servo_ok={servo_ok}",
        run.ok,
        crate::data::EXAMPLES.len(),
        run.log.lines().count(),
        run.pins.len()
    );
    let _ = fs::remove_dir_all(&dir);
    if run.ok && all_ok && total > 0 && !run.pins.is_empty() && uf2 > 0 && lights_ok && rl_ok && kv_ok && servo_ok {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("s6f0m_wb_native_{}_{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unsaved_draft_is_ignored_and_removed_on_boot() {
        let cfg = temp_dir("unsaved");
        fs::write(cfg.join("last.mfbs"), "unsaved scratch code").unwrap();
        fs::write(cfg.join("state.json"), r#"{"name":"untitled.mfbs","path":null}"#).unwrap();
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
        write_saved_project(&cfg, "robot.mfbs", &proj).unwrap();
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
