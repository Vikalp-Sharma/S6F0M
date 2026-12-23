//! Complete pure-Rust S6F0M Workbench UI (`egui` + `eframe::glow`).
//! Zero HTML, zero CSS, zero JavaScript, zero WebView.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use egui::text::CCursor;
use egui::{
    Align, Align2, Color32, Frame, Id, Key, Layout, Margin, Modifiers, Pos2, Rect, RichText,
    Rounding, ScrollArea, Sense, Stroke, TextEdit, TextureHandle, Ui, Vec2,
};

use crate::backend::{
    self, BoardEntry, BoardsSnapshot, ConvertOutcome, DiagEntry, FogEntry, HostState,
    LightsSnapshot, MemoryReport, PinPollValue, PinSimRow, RunResult, SimConfig,
    StatsReport,
};
use crate::data::{
    self, EXAMPLES, FN_GROUPS, I2S_PRESETS, LEFT_PADS, NPXLM_COLORS, PIN_ORDER, RIGHT_PADS,
    SHORTCUTS, SNIPPETS,
};
use crate::editor;
use crate::theme::{
    self, AMBER, BG, CORAL, CORAL_BG, DIM, EMERALD, GOLD, HW_TEXT, ICE, LINE, LINE_HI, MUTE, PANEL,
    PANEL2, PANEL3, SAGE, TEXT, VIOLET,
};
use crate::xiao3d::{
    self, BoardViewPreset, PadPillKind, PadVisual, Xiao3dAction, Xiao3dState,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum RightTab {
    Lights,
    Pins,
    I2s,
    Memory,
    Stats,
    Sim,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LogFilter {
    All,
    Out,
    Hw,
    Sys,
    Err,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LogKind {
    Out,
    Hw,
    Sys,
    Ok,
    Warn,
    Err,
}

struct LogEntry {
    ts: String,
    text: String,
    kind: LogKind,
}

struct Toast {
    text: String,
    kind: LogKind,
    expires: Instant,
}

#[derive(Clone, Default)]
struct PinCtrlState {
    mode: u8, // 0=off, 1=in, 2=out
    mv: u16,
    pwm: f32,       // output duty in percent, 0..100
    servo_deg: u16, // servo angle, 0..180 degrees (50 Hz, 500..2400 us)
    out_tab: u8,    // output sub-tab: 0=Voltage, 1=PWM, 2=Servo
    in_val: bool,
    in_mv: i32, // -1 if digital-only
    hist: VecDeque<f32>,
}

impl PinCtrlState {
    fn new() -> Self {
        Self { mode: 0, mv: 1650, pwm: 50.0, servo_deg: 90, out_tab: 0, in_val: false, in_mv: -1, hist: VecDeque::new() }
    }
    fn set_mv(&mut self, mv: u16) {
        self.mv = mv;
        self.pwm = mv as f32 * 100.0 / 3300.0;
    }
    fn set_pwm(&mut self, pct: f32) {
        self.pwm = pct.clamp(0.0, 100.0);
        self.mv = (self.pwm * 33.0).round() as u16;
    }
    fn set_servo(&mut self, deg: u16) {
        self.servo_deg = deg.min(180);
    }
    fn servo_us(&self) -> u32 {
        servo_pulse_us(self.servo_deg)
    }
    fn push_hist(&mut self, v: f32) {
        self.hist.push_back(v.clamp(0.0, 1.0));
        while self.hist.len() > 32 {
            self.hist.pop_front();
        }
    }
}

struct I2sState {
    active: bool,
    preset: usize,
    rate: u32,
    freq: u32,
    vol: u32,
    wave: &'static str,
    last_at: Option<Instant>,
}

impl Default for I2sState {
    fn default() -> Self {
        Self { active: false, preset: 0, rate: 44100, freq: 440, vol: 40, wave: "sine", last_at: None }
    }
}

enum Modal {
    Boards,
    Serial,
    Wipe,
    Convert,
    ConvertResult(ConvertOutcome),
    Snippets,
    Functions { search: String, cat: String },
    Docs { tab: &'static str },
    Shortcuts,
    GoToLine { text: String },
    FogView(FogEntry),
}

enum BgEvent {
    Boards(BoardsSnapshot),
    FlashDone(Result<(u64, String, Option<String>), String>),
    BuildDone(Result<Option<(PathBuf, usize)>, Vec<DiagEntry>>),
    WipeDone(Result<String, String>),
    BootselFlashDone(Result<(u64, String), String>),
    LightLiveDone(Result<String, String>),
    ServoLiveDone {
        pin: String,
        deg: u16,
        res: Result<(String, HashMap<String, i32>), (bool, String)>,
    },
    CdcReply { tag: &'static str, res: Result<(String, String), String> },
}

pub struct WorkbenchApp {
    host: Arc<Mutex<HostState>>,
    rx_bg: Receiver<BgEvent>,
    tx_bg: std::sync::mpsc::Sender<BgEvent>,
    raise_flag: Arc<std::sync::atomic::AtomicBool>,
    emblem: Option<TextureHandle>,

    // Editor & file state (saved-only reload)
    code: String,
    name: String,
    path: Option<PathBuf>,
    dirty: bool,
    bps: BTreeSet<usize>,
    cur_line: usize,
    cur_col: usize,
    cursor_char_req: Option<usize>,
    err_line: u32,
    errors: Vec<DiagEntry>,
    runtime_error: Option<String>,
    pending_check_at: Option<Instant>,
    show_explorer: bool,
    show_find: bool,
    find_query: String,
    find_idx: isize,
    find_meta: String,
    fogs: Vec<FogEntry>,
    ac_prefs: editor::AutoCompletePrefs,
    ac_items: Vec<editor::AcCandidate>,
    ac_sel: usize,
    ac_start_char: usize,
    ac_end_char: usize,
    ac_prefix: String,
    ac_dismissed: bool,
    ac_caret_pos: Option<Pos2>,
    ac_cursor_char: usize,

    // Execution & status
    flashing: bool,
    building: bool,
    exec_label: String,
    exec_kind: LogKind, // Sys=ready, Ok=ok, Warn=run, Err=err
    module_bytes: usize,
    pins_sim: Vec<PinSimRow>,
    lights: LightsSnapshot,
    memory: Option<MemoryReport>,
    stats: Option<StatsReport>,
    sim: SimConfig,

    // Hardware & USB
    boards: BoardsSnapshot,
    last_board_scan: Instant,
    serial_on: bool,
    serial_port: String,
    last_serial_poll: Instant,

    // 3D & Inspector
    xiao3d: Xiao3dState,
    right_tab: RightTab,
    selected_pin: String,
    pin_ctrl: HashMap<String, PinCtrlState>,
    pin_cmd_times: VecDeque<Instant>,
    pin_last_at: HashMap<String, Instant>,
    rl_msg: String,
    rl_until: Option<Instant>,
    last_pin_poll: Instant,
    servo_pending: Option<(String, u16)>,
    servo_in_flight: bool,
    last_servo_send: Option<Instant>,
    last_servo_sent: Option<(String, u16)>,
    servo_live_pin: Option<String>,
    servo_live_status: String,
    servo_live_on: bool,
    i2s: I2sState,

    // Lights tab
    light_target_neo: bool,
    light_hue: f32,
    light_sat: f32,
    light_bright: f32,
    light_override: bool,
    light_live_status: String,
    light_live_on: bool,
    last_light_send: Option<Instant>,
    light_send_dirty: bool,

    // Console
    logs: VecDeque<LogEntry>,
    log_filter: LogFilter,
    log_search: String,
    log_ts: bool,
    log_scroll_bottom: bool,
    repl_input: String,

    // Overlays
    modal: Option<Modal>,
    toasts: Vec<Toast>,
    show_miles: bool,

    // Resizable layout
    right_w: f32,
    console_h: f32,
}

fn now_hms() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Display local-ish HH:MM:SS cleanly without adding chrono crate
    let day_s = secs % 86400;
    format!("{:02}:{:02}:{:02}", day_s / 3600, (day_s % 3600) / 60, day_s % 60)
}

impl WorkbenchApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        raise_flag: Arc<std::sync::atomic::AtomicBool>,
        initial_tab: Option<String>,
    ) -> Self {
        theme::install_fonts_and_style(&cc.egui_ctx);
        let emblem = theme::load_emblem_texture(&cc.egui_ctx);

        let cfg = backend::config_dir();
        let _ = fs::create_dir_all(&cfg);
        backend::ensure_builtin_project_fogs(&cfg);
        // Saved-only reload: never restores unsaved drafts / last.mfbs.
        let (saved_name, saved_path, saved_content) = backend::load_saved_project(&cfg);
        let fogs = backend::list_fogs(&cfg);
        let ac_prefs = editor::AutoCompletePrefs::load(&cfg);
        let host = Arc::new(Mutex::new(HostState::new(cfg, saved_path.clone(), saved_name.clone())));
        let (tx_bg, rx_bg) = mpsc::channel();

        let mut pin_ctrl = HashMap::new();
        for &p in PIN_ORDER {
            pin_ctrl.insert(p.to_string(), PinCtrlState::new());
        }

        let right_tab = match initial_tab.as_deref() {
            Some("pins") | Some("xmao") => RightTab::Pins,
            Some("i2s") => RightTab::I2s,
            Some("memory") => RightTab::Memory,
            Some("stats") => RightTab::Stats,
            Some("sim") => RightTab::Sim,
            _ => RightTab::Lights,
        };

        let mut xiao3d = Xiao3dState::default();
        if let Ok(v) = std::env::var("S6F0M_VIEW") {
            match v.as_str() {
                "front" => xiao3d.snap_preset(BoardViewPreset::Front),
                "back" => xiao3d.snap_preset(BoardViewPreset::Back),
                "side" => xiao3d.snap_preset(BoardViewPreset::Side),
                _ => xiao3d.snap_preset(BoardViewPreset::Tilt),
            }
        }
        let mut app = Self {
            host,
            rx_bg,
            tx_bg,
            raise_flag,
            emblem,
            code: saved_content,
            name: saved_name,
            path: saved_path,
            dirty: false,
            bps: BTreeSet::new(),
            cur_line: 1,
            cur_col: 1,
            cursor_char_req: None,
            err_line: 0,
            errors: Vec::new(),
            runtime_error: None,
            pending_check_at: None,
            show_explorer: true,
            show_find: false,
            find_query: String::new(),
            find_idx: -1,
            find_meta: String::new(),
            fogs,
            ac_prefs,
            ac_items: Vec::new(),
            ac_sel: 0,
            ac_start_char: 0,
            ac_end_char: 0,
            ac_prefix: String::new(),
            ac_dismissed: false,
            ac_caret_pos: None,
            ac_cursor_char: 0,
            flashing: false,
            building: false,
            exec_label: "READY".into(),
            exec_kind: LogKind::Sys,
            module_bytes: 0,
            pins_sim: Vec::new(),
            lights: LightsSnapshot::default(),
            memory: None,
            stats: None,
            sim: SimConfig::default(),
            boards: BoardsSnapshot::default(),
            last_board_scan: Instant::now() - Duration::from_secs(10),
            serial_on: false,
            serial_port: String::new(),
            last_serial_poll: Instant::now(),
            xiao3d,
            right_tab,
            selected_pin: "D0".into(),
            pin_ctrl,
            pin_cmd_times: VecDeque::new(),
            pin_last_at: HashMap::new(),
            rl_msg: String::new(),
            rl_until: None,
            last_pin_poll: Instant::now(),
            servo_pending: None,
            servo_in_flight: false,
            last_servo_send: None,
            last_servo_sent: None,
            servo_live_pin: None,
            servo_live_status: "Live preview (connect XIAO)".into(),
            servo_live_on: false,
            i2s: I2sState::default(),
            light_target_neo: false,
            light_hue: 0.0,
            light_sat: 100.0,
            light_bright: 100.0,
            light_override: false,
            light_live_status: "Preview only".into(),
            light_live_on: false,
            last_light_send: None,
            light_send_dirty: false,
            logs: VecDeque::new(),
            log_filter: LogFilter::All,
            log_search: String::new(),
            log_ts: false,
            log_scroll_bottom: true,
            repl_input: String::new(),
            modal: None,
            toasts: Vec::new(),
            show_miles: false,
            right_w: 486.0,
            console_h: 156.0,
        };

        app.log(format!("S6F0M Workbench v{} · 100% Pure Rust (eframe + glow OpenGL 3D)", data::VERSION), LogKind::Sys);
        app.log("Zero HTML/CSS/JS/WebView. Solid-depth 3D XIAO + saved-only reload + Pin I/O + PIO1 I2S ready.", LogKind::Hw);
        if app.path.is_some() {
            app.log(format!("[project] restored saved file {}", app.name), LogKind::Ok);
        }
        app.run_sim(false);
        app.spawn_board_scan();
        if let Ok(m) = std::env::var("S6F0M_MODAL") {
            match m.as_str() {
                "funcs" => app.modal = Some(Modal::Functions { search: String::new(), cat: "All".into() }),
                "docs" => app.modal = Some(Modal::Docs { tab: "Guide" }),
                _ => {}
            }
        }
        if let Ok(p) = std::env::var("S6F0M_PIN") {
            let up = p.to_ascii_uppercase();
            if PIN_ORDER.contains(&up.as_str()) {
                app.selected_pin = up;
            }
        }
        if let Ok(ot) = std::env::var("S6F0M_OUT_TAB") {
            let pin = app.selected_pin.clone();
            let pc = app.pin_ctrl.entry(pin).or_insert_with(PinCtrlState::new);
            match ot.as_str() {
                "servo" => { pc.mode = 2; pc.out_tab = 2; pc.set_servo(125); }
                "pwm" => { pc.mode = 2; pc.out_tab = 1; pc.set_pwm(65.0); }
                "volt" => { pc.mode = 2; pc.out_tab = 0; pc.set_mv(2500); }
                _ => {}
            }
        }
        app
    }

    fn log(&mut self, text: impl Into<String>, kind: LogKind) {
        self.logs.push_back(LogEntry { ts: now_hms(), text: text.into(), kind });
        while self.logs.len() > 600 {
            self.logs.pop_front();
        }
        self.log_scroll_bottom = true;
    }

    fn toast(&mut self, text: impl Into<String>, kind: LogKind, ms: u64) {
        self.toasts.push(Toast { text: text.into(), kind, expires: Instant::now() + Duration::from_millis(ms) });
        while self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    fn error_count(&self) -> usize {
        if !self.errors.is_empty() {
            self.errors.len()
        } else if self.runtime_error.is_some() {
            1
        } else {
            0
        }
    }

    fn has_error(&self) -> bool {
        self.error_count() > 0
    }

    fn base_dir(&self) -> PathBuf {
        self.host.lock().map(|g| g.base_dir()).unwrap_or_else(|_| backend::config_dir())
    }

    fn cfg_dir(&self) -> PathBuf {
        self.host.lock().map(|g| g.config_dir.clone()).unwrap_or_else(|_| backend::config_dir())
    }

    fn has_cdc(&self) -> bool {
        self.boards.xiao.iter().any(|b| b.kind == "cdc")
    }

    fn spawn_board_scan(&mut self) {
        self.last_board_scan = Instant::now();
        let tx = self.tx_bg.clone();
        thread::spawn(move || {
            let snap = backend::list_boards();
            let _ = tx.send(BgEvent::Boards(snap));
        });
    }

    fn apply_run_result(&mut self, r: RunResult, verbose: bool) {
        if !r.errors.is_empty() {
            self.err_line = r.errors[0].line;
            self.errors = r.errors;
            self.runtime_error = None;
            if verbose {
                let msgs: Vec<String> = self.errors.iter().map(|d| format!("[compile] line {}:{} {}", d.line, d.col, d.msg)).collect();
                for m in msgs {
                    self.log(m, LogKind::Err);
                }
            }
            self.exec_label = format!("ERROR · {}", self.errors.len());
            self.exec_kind = LogKind::Err;
            return;
        }
        if let Some(fatal) = r.fatal_error {
            self.err_line = 0;
            self.errors = vec![DiagEntry { file: None, line: 0, col: 0, msg: fatal.clone() }];
            self.runtime_error = None;
            if verbose {
                self.log(format!("[run] {fatal}"), LogKind::Err);
            }
            self.exec_label = "ERROR".into();
            self.exec_kind = LogKind::Err;
            return;
        }
        self.errors.clear();
        self.runtime_error = r.runtime_error.clone();
        self.err_line = r.error_line;
        if verbose {
            for line in r.log.replace("\r\n", "\n").lines() {
                if line.is_empty() { continue; }
                let k = if line.starts_with("[hw]") {
                    LogKind::Hw
                } else if line.to_ascii_lowercase().contains("error") {
                    LogKind::Err
                } else if line.starts_with("S6F0M") {
                    LogKind::Sys
                } else {
                    LogKind::Out
                };
                self.log(line.to_string(), k);
            }
            if let Some(ref re) = r.runtime_error {
                self.log(re.clone(), LogKind::Err);
            }
        }
        self.module_bytes = r.module_bytes;
        self.pins_sim = r.pins;
        if !self.light_override {
            self.lights = r.lights;
            self.sync_hsv_from_current();
        }
        self.memory = r.memory;
        self.stats = r.stats;
        if verbose {
            let fn_tot = self.stats.as_ref().map(|s| s.total_functions).unwrap_or(0);
            let ram = self.memory.as_ref().map(|m| m.ram_used_kb).unwrap_or(0.0);
            self.log(
                format!("[sim] {} Pool pass(es) · {fn_tot}/200 fn · {} B module · {ram:.1} KB RAM", r.cycles, r.module_bytes),
                if r.runtime_error.is_some() { LogKind::Warn } else { LogKind::Ok },
            );
        }
        if r.runtime_error.is_some() {
            self.exec_label = "RUNTIME ERR".into();
            self.exec_kind = LogKind::Err;
        } else {
            self.exec_label = if verbose { "OK".into() } else { "READY".into() };
            self.exec_kind = LogKind::Ok;
        }
    }

    fn run_sim(&mut self, verbose: bool) -> bool {
        let base = self.base_dir();
        let cycles = if verbose { 2 } else { 1 };
        let r = backend::run_sim(&base, &self.code, &self.name, cycles, &self.sim, None);
        let ok = r.ok;
        self.apply_run_result(r, verbose);
        ok
    }

    fn sync_hsv_from_current(&mut self) {
        let [r, g, b] = self.current_target_rgb255();
        let (h, s, v) = theme::rgb_to_hsv(r, g, b);
        self.light_hue = h;
        self.light_sat = s;
        self.light_bright = v;
    }

    fn current_rgb255(&self) -> [u8; 3] {
        [
            (self.lights.rgb_pct[0] * 2.55).round().clamp(0.0, 255.0) as u8,
            (self.lights.rgb_pct[1] * 2.55).round().clamp(0.0, 255.0) as u8,
            (self.lights.rgb_pct[2] * 2.55).round().clamp(0.0, 255.0) as u8,
        ]
    }

    fn current_target_rgb255(&self) -> [u8; 3] {
        if self.light_target_neo {
            self.lights.neo_rgb
        } else {
            self.current_rgb255()
        }
    }

    fn queue_light_apply(&mut self) {
        let [r, g, b] = theme::hsv_to_rgb(self.light_hue, self.light_sat / 100.0, self.light_bright / 100.0);
        if self.light_target_neo {
            self.lights.neo_rgb = [(r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8];
        } else {
            self.lights.rgb_pct = [r * 100.0, g * 100.0, b * 100.0];
        }
        self.light_override = true;
        self.light_send_dirty = true;
    }

    fn flush_light_live(&mut self) {
        if !self.light_send_dirty {
            return;
        }
        if let Some(prev) = self.last_light_send {
            if prev.elapsed() < Duration::from_millis(55) {
                return;
            }
        }
        self.light_send_dirty = false;
        self.last_light_send = Some(Instant::now());
        let [r, g, b] = theme::hsv_to_rgb(self.light_hue, self.light_sat / 100.0, self.light_bright / 100.0);
        let target = if self.light_target_neo { "neo" } else { "rgb" };
        let line = format!(
            "@s6 light {target} {} {} {}\n",
            (r * 255.0).round() as u8,
            (g * 255.0).round() as u8,
            (b * 255.0).round() as u8
        );
        let host = self.host.clone();
        let tx = self.tx_bg.clone();
        thread::spawn(move || {
            let res = host.lock().ok().ok_or_else(|| "lock poisoned".into()).and_then(|mut st| backend::write_cdc_line(&mut st, &line));
            let _ = tx.send(BgEvent::LightLiveDone(res));
        });
    }

    fn resume_board(&mut self) {
        let host = self.host.clone();
        let tx = self.tx_bg.clone();
        thread::spawn(move || {
            let res = host
                .lock()
                .ok()
                .ok_or_else(|| "lock poisoned".to_string())
                .and_then(|mut st| backend::cdc_transact(&mut st, "@s6 run\n", "[s6f0m]", 350));
            let _ = tx.send(BgEvent::CdcReply { tag: "lights", res });
        });
    }

    fn send_info(&mut self) {
        let host = self.host.clone();
        let tx = self.tx_bg.clone();
        thread::spawn(move || {
            let res = host
                .lock()
                .ok()
                .ok_or_else(|| "lock poisoned".to_string())
                .and_then(|mut st| backend::cdc_transact(&mut st, "@s6 info\n", "[s6f0m] info:", 350));
            let _ = tx.send(BgEvent::CdcReply { tag: "usb", res });
        });
    }

    fn i2s_owned_pins(&self) -> HashMap<&'static str, &'static str> {
        let mut m = HashMap::new();
        if self.i2s.active {
            if let Some(p) = I2S_PRESETS.get(self.i2s.preset) {
                m.insert(p.bclk, "BCLK");
                m.insert(p.lrclk, "LRCLK");
                m.insert(p.dout, "DOUT");
            }
        }
        m
    }

    fn flag_rl(&mut self, msg: impl Into<String>) {
        self.rl_msg = msg.into();
        self.rl_until = Some(Instant::now() + Duration::from_millis(1400));
    }

    fn allow_pin_rate(&mut self, key: &str) -> bool {
        let now = Instant::now();
        if let Some(prev) = self.pin_last_at.get(key) {
            let el = now.duration_since(*prev);
            if el < Duration::from_millis(100) {
                self.flag_rl(format!("Throttled {key} ({} ms)", 100 - el.as_millis()));
                return false;
            }
        }
        while let Some(front) = self.pin_cmd_times.front() {
            if now.duration_since(*front) >= Duration::from_secs(1) {
                self.pin_cmd_times.pop_front();
            } else {
                break;
            }
        }
        if self.pin_cmd_times.len() >= 8 {
            self.flag_rl("Throttled: max 8 pin cmds/sec");
            return false;
        }
        self.pin_last_at.insert(key.to_string(), now);
        self.pin_cmd_times.push_back(now);
        true
    }

    fn set_pin_mode(&mut self, pin: &str, mode: u8, mv_opt: Option<u16>) {
        if !PIN_ORDER.contains(&pin) {
            return;
        }
        if let Some(role) = self.i2s_owned_pins().get(pin).copied() {
            self.toast(format!("{pin} is locked by I2S ({role}) — stop I2S first"), LogKind::Warn, 2400);
            return;
        }
        let cur_mode = self.pin_ctrl.get(pin).map(|c| c.mode).unwrap_or(0);
        let cur_mv = self.pin_ctrl.get(pin).map(|c| c.mv).unwrap_or(1650);
        let cur_out_tab = self.pin_ctrl.get(pin).map(|c| c.out_tab).unwrap_or(0);
        let cur_servo = self.pin_ctrl.get(pin).map(|c| c.servo_deg).unwrap_or(90);
        if mode == 1 && cur_mode == 2 {
            self.toast(format!("Release Output/Servo on {pin} (set Off) before Input"), LogKind::Err, 2500);
            return;
        }
        if mode == 2 && cur_mode == 1 {
            self.toast(format!("Release Input on {pin} (set Off) before Output/Servo"), LogKind::Err, 2500);
            return;
        }
        if mode == 2 && cur_out_tab == 2 && mv_opt.is_none() {
            self.set_servo_angle(pin, cur_servo);
            return;
        }
        if mode != 2 {
            self.clear_servo_state(pin);
        }
        if !self.allow_pin_rate(pin) {
            return;
        }
        let mv = if mode == 2 { mv_opt.unwrap_or(cur_mv).min(3300) } else { 0 };
        let action = match mode { 1 => "in", 2 => "out", _ => "off" };
        if self.has_cdc() {
            let res = self.host.lock().map_err(|_| ()).map(|mut st| backend::send_pin_cmd(&mut st, action, pin, mv));
            match res {
                Ok(Ok((reply, kv))) => {
                    let pc = self.pin_ctrl.entry(pin.to_string()).or_insert_with(PinCtrlState::new);
                    pc.mode = mode;
                    if mode == 2 {
                        pc.set_mv(mv);
                        pc.push_hist(mv as f32 / 3300.0);
                    } else if mode == 1 {
                        pc.in_val = kv.get("val").copied().unwrap_or(0) != 0;
                        pc.in_mv = kv.get("mv").copied().unwrap_or(-1);
                        let hv = if pc.in_mv >= 0 { pc.in_mv as f32 / 3300.0 } else if pc.in_val { 1.0 } else { 0.0 };
                        pc.push_hist(hv);
                    }
                    self.log(reply, LogKind::Sys);
                }
                Ok(Err((rl, err))) => {
                    if rl {
                        self.flag_rl(err);
                    } else if err != "offline" {
                        self.log(format!("[pin] {err}"), LogKind::Err);
                        self.toast(err, LogKind::Err, 2500);
                    }
                }
                Err(_) => {}
            }
        } else {
            let adc_idx = match pin { "D0" => Some(0), "D1" => Some(1), "D2" => Some(2), "D3" => Some(3), _ => None };
            let dig_idx = match pin { "D0" => Some(0), "D1" => Some(1), "D2" => Some(2), "D3" => Some(3), "D4" => Some(4), "D5" => Some(5), _ => None };
            let pc = self.pin_ctrl.entry(pin.to_string()).or_insert_with(PinCtrlState::new);
            pc.mode = mode;
            if mode == 2 {
                pc.set_mv(mv);
                pc.push_hist(mv as f32 / 3300.0);
            } else if mode == 1 {
                if let Some(i) = adc_idx {
                    pc.in_mv = (self.sim.adc[i] as f32 * 3300.0 / 4095.0).round() as i32;
                    pc.in_val = pc.in_mv >= 1650;
                    pc.push_hist(pc.in_mv as f32 / 3300.0);
                } else {
                    pc.in_mv = -1;
                    pc.in_val = dig_idx.map(|i| self.sim.inputs[i]).unwrap_or(false);
                    pc.push_hist(if pc.in_val { 1.0 } else { 0.0 });
                }
            }
            let (out_tab, pwm) = self.pin_ctrl.get(pin).map(|c| (c.out_tab, c.pwm)).unwrap_or((0, 0.0));
            let desc = match mode {
                2 if out_tab == 1 => format!("{:.0}% PWM OUT ({:.2}V)", pwm, mv as f32 / 1000.0),
                2 => format!("{:.2}V OUT", mv as f32 / 1000.0),
                1 => "INPUT".into(),
                _ => "OFF (Hi-Z)".into(),
            };
            self.log(format!("[sim-pin] {pin} -> {desc}"), LogKind::Hw);
        }
    }

    fn clear_servo_state(&mut self, pin: &str) {
        if self.servo_pending.as_ref().map(|(p, _)| p.as_str()) == Some(pin) {
            self.servo_pending = None;
        }
        if self.last_servo_sent.as_ref().map(|(p, _)| p.as_str()) == Some(pin) {
            self.last_servo_sent = None;
            self.servo_live_on = false;
        }
        if self.servo_live_pin.as_deref() == Some(pin) {
            self.servo_live_pin = None;
            self.servo_live_on = false;
            self.servo_live_status = format!("Live preview · {pin} detached");
        }
    }

    fn queue_servo_live(&mut self, pin: &str, deg: u16, log_sim: bool) {
        if !PIN_ORDER.contains(&pin) {
            return;
        }
        if let Some(role) = self.i2s_owned_pins().get(pin).copied() {
            self.toast(format!("{pin} is locked by I2S ({role}) — stop I2S first"), LogKind::Warn, 2400);
            return;
        }
        let cur_mode = self.pin_ctrl.get(pin).map(|c| c.mode).unwrap_or(0);
        if cur_mode == 1 {
            self.toast(format!("Release Input on {pin} (set Off) before driving servo"), LogKind::Err, 2500);
            return;
        }
        let angle = deg.min(180);
        let us = servo_pulse_us(angle);
        let pc = self.pin_ctrl.entry(pin.to_string()).or_insert_with(PinCtrlState::new);
        pc.mode = 2;
        pc.out_tab = 2;
        pc.set_servo(angle);
        pc.push_hist(angle as f32 / 180.0);
        self.servo_live_pin = Some(pin.to_string());
        if self.has_cdc() {
            self.servo_pending = Some((pin.to_string(), angle));
            if !self.servo_in_flight && self.last_servo_sent.as_ref() != Some(&(pin.to_string(), angle)) {
                self.servo_live_status = format!("Live · {pin} {angle}° ({us} us)…");
            }
        } else {
            self.servo_pending = None;
            self.servo_live_on = false;
            self.servo_live_status = format!("Live preview · {pin} {angle}° ({us} us)");
            if log_sim {
                self.log(format!("[sim-servo] {pin} -> {angle}° ({us} us @ 50 Hz)"), LogKind::Hw);
            }
        }
    }

    fn flush_servo_live(&mut self) {
        if self.servo_in_flight {
            return;
        }
        let Some((pin, deg)) = self.servo_pending.clone() else {
            return;
        };
        let still_servo = self.pin_ctrl.get(&pin).map(|c| c.mode == 2 && c.out_tab == 2).unwrap_or(false);
        if !still_servo {
            self.servo_pending = None;
            return;
        }
        let us = servo_pulse_us(deg);
        if !self.has_cdc() {
            self.servo_pending = None;
            self.servo_live_on = false;
            self.servo_live_pin = Some(pin.clone());
            self.servo_live_status = format!("Live preview · {pin} {deg}° ({us} us)");
            return;
        }
        if self.last_servo_sent.as_ref() == Some(&(pin.clone(), deg)) {
            self.servo_pending = None;
            return;
        }
        // Stay cleanly inside the v0.5.0 firmware rate guard (100 ms/pin, max 8 cmds/sec).
        if let Some(prev) = self.last_servo_send {
            if prev.elapsed() < Duration::from_millis(135) {
                return;
            }
        }
        self.servo_pending = None;
        self.servo_in_flight = true;
        self.last_servo_send = Some(Instant::now());
        self.servo_live_pin = Some(pin.clone());
        self.servo_live_status = format!("Streaming · {pin} {deg}° ({us} us)…");
        let host = self.host.clone();
        let tx = self.tx_bg.clone();
        thread::spawn(move || {
            let res = host
                .lock()
                .map_err(|_| (false, "lock poisoned".to_string()))
                .and_then(|mut st| backend::send_servo_cmd(&mut st, &pin, Some(deg)));
            let _ = tx.send(BgEvent::ServoLiveDone { pin, deg, res });
        });
    }

    fn set_servo_angle(&mut self, pin: &str, deg: u16) {
        self.queue_servo_live(pin, deg, true);
        self.flush_servo_live();
    }

    fn release_all_pins(&mut self) {
        if !self.allow_pin_rate("ALL") {
            return;
        }
        self.servo_pending = None;
        self.last_servo_sent = None;
        self.servo_live_pin = None;
        self.servo_live_on = false;
        self.servo_live_status = "Live preview (detached)".into();
        if self.has_cdc() {
            if let Ok(mut st) = self.host.lock() {
                let _ = backend::send_pin_cmd(&mut st, "off", "ALL", 0);
            }
        }
        let owned = self.i2s_owned_pins();
        for &p in PIN_ORDER {
            if !owned.contains_key(p) {
                if let Some(pc) = self.pin_ctrl.get_mut(p) {
                    pc.mode = 0;
                }
            }
        }
        self.toast("Released all non-I2S pins to Hi-Z", LogKind::Ok, 1800);
    }

    fn toggle_i2s(&mut self, start: bool) {
        let now = Instant::now();
        if let Some(prev) = self.i2s.last_at {
            if now.duration_since(prev) < Duration::from_millis(150) {
                self.flag_rl("I2S throttled (150 ms)");
                self.toast("I2S rate limit — wait 150 ms", LogKind::Warn, 1600);
                return;
            }
        }
        self.i2s.last_at = Some(now);
        if start {
            if let Some(p) = I2S_PRESETS.get(self.i2s.preset) {
                let busy: Vec<&str> = [p.bclk, p.lrclk, p.dout]
                    .into_iter()
                    .filter(|n| self.pin_ctrl.get(*n).map(|c| c.mode != 0).unwrap_or(false))
                    .collect();
                if !busy.is_empty() {
                    self.toast(format!("Release {} (set Off) before starting I2S", busy.join(", ")), LogKind::Err, 2600);
                    return;
                }
            }
        }
        if self.has_cdc() {
            let res = self.host.lock().map_err(|_| ()).map(|mut st| {
                backend::send_i2s_cmd(&mut st, start, self.i2s.preset, self.i2s.rate, self.i2s.freq, self.i2s.vol, self.i2s.wave)
            });
            match res {
                Ok(Ok(reply)) => self.log(reply, LogKind::Sys),
                Ok(Err((rl, err))) => {
                    if rl { self.flag_rl(err.clone()); }
                    self.log(format!("[i2s] {err}"), LogKind::Err);
                    self.toast(err, LogKind::Err, 2400);
                    return;
                }
                Err(_) => return,
            }
        } else {
            let msg = if start {
                format!("[sim-i2s] start {} {}Hz @ {}Hz", self.i2s.wave, self.i2s.freq, self.i2s.rate)
            } else {
                "[sim-i2s] stop".into()
            };
            self.log(msg, LogKind::Hw);
        }
        self.i2s.active = start;
        let msg = if start {
            format!("PIO1 I2S active · {} Hz {}", self.i2s.freq, self.i2s.wave)
        } else {
            "I2S stopped · pins released".into()
        };
        self.toast(msg, if start { LogKind::Ok } else { LogKind::Sys }, 2100);
    }

    fn do_flash(&mut self) {
        if self.flashing {
            return;
        }
        if self.has_error() {
            self.toast("Fix error(s) before flashing", LogKind::Err, 2400);
            if self.err_line > 0 {
                self.jump_to_line(self.err_line as usize);
            }
            return;
        }
        if !self.run_sim(true) {
            self.toast("Flash blocked — fix error(s) first", LogKind::Err, 2400);
            if self.err_line > 0 {
                self.jump_to_line(self.err_line as usize);
            }
            return;
        }
        self.flashing = true;
        self.exec_label = "FLASHING".into();
        self.exec_kind = LogKind::Warn;
        if self.serial_on {
            self.disconnect_serial();
        }
        self.log("[flash] building UF2 -> 1200-baud touch -> wait RPI-RP2 -> copy...", LogKind::Sys);
        let base = self.base_dir();
        let cfg = self.cfg_dir();
        let code = self.code.clone();
        let name = self.name.clone();
        let tx = self.tx_bg.clone();
        let host = self.host.clone();
        thread::spawn(move || {
            if let Ok(mut st) = host.lock() {
                backend::serial_disconnect(&mut st);
            }
            let res = backend::flash_source(&base, &cfg, &code, &name);
            let _ = tx.send(BgEvent::FlashDone(res));
        });
    }

    fn do_build(&mut self) {
        if self.building {
            return;
        }
        self.building = true;
        self.exec_label = "BUILDING".into();
        self.exec_kind = LogKind::Warn;
        let base = self.base_dir();
        let code = self.code.clone();
        let name = self.name.clone();
        let tx = self.tx_bg.clone();
        thread::spawn(move || {
            let res = backend::build_uf2_dialog(&base, &code, &name);
            let _ = tx.send(BgEvent::BuildDone(res));
        });
    }

    fn reset_editor_view_state(&mut self) {
        self.bps.clear();
        self.errors.clear();
        self.runtime_error = None;
        self.err_line = 0;
        self.light_override = false;
        self.ac_items.clear();
        self.ac_prefix.clear();
        self.ac_dismissed = false;
        self.cur_line = 1;
        self.cur_col = 1;
        self.cursor_char_req = Some(0);
    }

    fn do_new(&mut self) {
        self.code = "Setup {\n  println(\"S6F0M on XIAO RP2040\")\n  neo(0, 200, 255)\n}\n\nForever {\n  blinkled(1, 200, 800)\n}\n".into();
        self.name = "untitled.mfbs".into();
        self.path = None;
        self.dirty = false;
        self.reset_editor_view_state();
        if let Ok(mut st) = self.host.lock() {
            st.current_path = None;
            st.current_name = self.name.clone();
        }
        self.log("[file] new untitled.mfbs (unsaved)", LogKind::Sys);
        self.run_sim(false);
    }

    fn load_example(&mut self, idx: usize) {
        let Some(ex) = EXAMPLES.get(idx) else { return };
        self.code = ex.content.to_string();
        self.name = ex.file.to_string();
        self.path = None;
        self.dirty = false;
        self.reset_editor_view_state();
        if let Ok(mut st) = self.host.lock() {
            st.current_path = None;
            st.current_name = self.name.clone();
        }
        self.log(format!("[example] loaded {} — {}", ex.file, ex.title), LogKind::Sys);
        self.run_sim(false);
    }

    fn do_open(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Open S6F0M file")
            .add_filter("S6F0M (.mfbs, .s6)", &["mfbs", "s6"])
            .add_filter("All files", &["*"])
            .pick_file()
        else {
            return;
        };
        match fs::read_to_string(&path) {
            Ok(content) => {
                let name = backend::file_name_of(&path);
                let cfg = self.cfg_dir();
                let _ = backend::write_saved_project(&cfg, &name, &path);
                if let Ok(mut st) = self.host.lock() {
                    st.current_path = Some(path.clone());
                    st.current_name = name.clone();
                }
                self.code = content;
                self.name = name;
                self.path = Some(path.clone());
                self.dirty = false;
                self.reset_editor_view_state();
                self.log(format!("[file] opened {}", path.display()), LogKind::Sys);
                self.run_sim(false);
            }
            Err(e) => self.log(format!("[open] cannot read {}: {e}", path.display()), LogKind::Err),
        }
    }

    fn do_save(&mut self, save_as: bool) {
        let target = if save_as || self.path.is_none() {
            let Some(mut p) = rfd::FileDialog::new()
                .set_title(if save_as { "Save S6F0M file as" } else { "Save S6F0M file" })
                .add_filter("S6F0M (.mfbs, .s6)", &["mfbs", "s6"])
                .set_file_name(backend::with_mfbs(&self.name))
                .save_file()
            else {
                return;
            };
            if p.extension().is_none() {
                p.set_extension("mfbs");
            }
            p
        } else {
            self.path.clone().unwrap()
        };
        if let Some(parent) = target.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match fs::write(&target, &self.code) {
            Ok(()) => {
                let name = backend::file_name_of(&target);
                let cfg = self.cfg_dir();
                let _ = backend::write_saved_project(&cfg, &name, &target);
                if let Ok(mut st) = self.host.lock() {
                    st.current_path = Some(target.clone());
                    st.current_name = name.clone();
                }
                self.name = name.clone();
                self.path = Some(target.clone());
                self.dirty = false;
                self.log(format!("[file] saved {}", target.display()), LogKind::Ok);
                self.toast(format!("Saved {name}"), LogKind::Ok, 1800);
            }
            Err(e) => {
                self.log(format!("[save] cannot write {}: {e}", target.display()), LogKind::Err);
                self.toast("Save failed", LogKind::Err, 2200);
            }
        }
    }

    fn do_save_logs(&mut self) {
        let stem = PathBuf::from(&self.name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("s6f0m")
            .to_string();
        let Some(mut p) = rfd::FileDialog::new()
            .set_title("Save UART logs")
            .add_filter("Log files", &["log", "txt"])
            .set_file_name(format!("{stem}.log"))
            .save_file()
        else {
            return;
        };
        if p.extension().is_none() {
            p.set_extension("log");
        }
        let body: String = self
            .logs
            .iter()
            .map(|e| if self.log_ts { format!("[{}] {}", e.ts, e.text) } else { e.text.clone() })
            .collect::<Vec<_>>()
            .join("\n");
        match fs::write(&p, body) {
            Ok(()) => {
                self.log(format!("[logs] exported to {}", p.display()), LogKind::Ok);
                self.toast("Exported log file", LogKind::Ok, 1800);
            }
            Err(e) => self.log(format!("[logs] {e}"), LogKind::Err),
        }
    }

    fn connect_serial(&mut self, path: &str) {
        let res = self.host.lock().map(|mut st| backend::serial_connect(&mut st, path, 115200)).unwrap_or_else(|_| Err("lock".into()));
        match res {
            Ok(()) => {
                self.serial_on = true;
                self.serial_port = path.to_string();
                self.log(format!("[serial] connected {path} @ 115200 8N1"), LogKind::Ok);
                self.toast(format!("Connected to {path}"), LogKind::Ok, 1800);
            }
            Err(e) => {
                self.log(format!("[serial] {e}"), LogKind::Err);
                self.toast(e, LogKind::Err, 2400);
            }
        }
    }

    fn disconnect_serial(&mut self) {
        if !self.serial_on {
            return;
        }
        if let Ok(mut st) = self.host.lock() {
            backend::serial_disconnect(&mut st);
        }
        self.serial_on = false;
        self.serial_port.clear();
        self.log("[serial] disconnected", LogKind::Warn);
        self.toast("Serial disconnected", LogKind::Warn, 1600);
    }

    fn toggle_quick_serial(&mut self) {
        if self.serial_on {
            self.disconnect_serial();
            return;
        }
        self.boards = backend::list_boards();
        let cdc: Vec<String> = self.boards.xiao.iter().filter(|d| d.kind == "cdc").filter_map(|d| d.path.clone()).collect();
        if cdc.len() == 1 {
            self.connect_serial(&cdc[0]);
        } else {
            self.modal = Some(Modal::Serial);
        }
    }

    fn insert_snippet_inline(&mut self, snip: &str) {
        if !self.code.ends_with('\n') && !self.code.is_empty() {
            self.code.push('\n');
        }
        self.code.push_str(snip);
        self.dirty = true;
        self.pending_check_at = Some(Instant::now() + Duration::from_millis(260));
    }

    fn accept_completion(&mut self, cand: &editor::AcCandidate) {
        let (new_code, new_caret) = editor::apply_completion(&self.code, self.ac_start_char, self.ac_end_char, &cand.insert);
        self.code = new_code;
        self.cursor_char_req = Some(new_caret);
        self.dirty = true;
        let cfg = self.cfg_dir();
        self.ac_prefs.record_accept(&cand.label, &cfg);
        self.ac_items.clear();
        self.ac_prefix.clear();
        self.ac_dismissed = true;
        self.pending_check_at = Some(Instant::now() + Duration::from_millis(260));
    }

    fn jump_to_line(&mut self, line: usize) {
        let max_l = self.code.split('\n').count().max(1);
        let ln = line.clamp(1, max_l);
        self.cur_line = ln;
        self.cur_col = 1;
        self.cursor_char_req = Some(editor::char_offset_of_line(&self.code, ln));
    }

    fn step_find(&mut self, dir: isize) {
        let q = self.find_query.to_ascii_lowercase();
        if q.is_empty() {
            self.find_meta.clear();
            return;
        }
        let hay = self.code.to_ascii_lowercase();
        let hits: Vec<usize> = hay.match_indices(&q).map(|(i, _)| i).collect();
        if hits.is_empty() {
            self.find_meta = "0 hits".into();
            return;
        }
        let len = hits.len() as isize;
        self.find_idx = (self.find_idx + dir).rem_euclid(len);
        let byte_pos = hits[self.find_idx as usize];
        let char_pos = self.code[..byte_pos].chars().count();
        let (ln, col) = editor::cursor_line_col(&self.code, char_pos);
        self.cur_line = ln;
        self.cur_col = col;
        self.cursor_char_req = Some(char_pos);
        self.find_meta = format!("{}/{}", self.find_idx + 1, hits.len());
    }

    fn eval_repl(&mut self) {
        let raw = self.repl_input.trim().to_string();
        if raw.is_empty() {
            return;
        }
        self.repl_input.clear();
        self.log(format!("s6f> {raw}"), LogKind::Sys);
        let parts: Vec<&str> = raw.split_whitespace().collect();
        let cmd = parts[0].to_ascii_lowercase();
        match cmd.as_str() {
            "clear" => { self.logs.clear(); }
            "help" => self.log("Commands: run, format, snippets, funcs, docs, clear, boards, examples, info, rgb R G B, neo R G B, rgboff, neooff, resume, or math. Connected Serial forwards raw lines.", LogKind::Hw),
            "run" => { self.run_sim(true); }
            "format" => {
                let f = editor::format_code(&self.code);
                if f != self.code { self.code = f; self.dirty = true; self.toast("Formatted code", LogKind::Ok, 1500); }
                else { self.toast("Code already formatted", LogKind::Sys, 1300); }
            }
            "snippets" => self.modal = Some(Modal::Snippets),
            "funcs" => self.modal = Some(Modal::Functions { search: String::new(), cat: "All".into() }),
            "docs" => self.modal = Some(Modal::Docs { tab: "Pinout" }),
            "boards" => { self.spawn_board_scan(); self.modal = Some(Modal::Boards); }
            "examples" => {
                let names: Vec<String> = EXAMPLES.iter().map(|e| format!("{} ({})", e.file, e.tag)).collect();
                self.log(format!("Examples: {}", names.join(" · ")), LogKind::Hw);
            }
            "info" => self.send_info(),
            "resume" => self.resume_board(),
            "rgboff" | "neooff" => {
                self.light_target_neo = cmd == "neooff";
                self.light_bright = 0.0;
                self.right_tab = RightTab::Lights;
                self.queue_light_apply();
            }
            "rgb" | "neo" if parts.len() == 4 => {
                let parse_ch = |s: &str| s.parse::<i32>().map(|v| v.clamp(0, 255) as u8);
                match (parse_ch(parts[1]), parse_ch(parts[2]), parse_ch(parts[3])) {
                    (Ok(r), Ok(g), Ok(b)) => {
                        let (h, s, v) = theme::rgb_to_hsv(r, g, b);
                        self.light_target_neo = cmd == "neo";
                        self.light_hue = h;
                        self.light_sat = s;
                        self.light_bright = v;
                        self.right_tab = RightTab::Lights;
                        self.queue_light_apply();
                    }
                    _ => self.log("=> usage: rgb R G B (0..255) or neo R G B (0..255)", LogKind::Err),
                }
            }
            _ if self.serial_on => {
                let line = format!("{raw}\r\n");
                let res = self.host.lock().map(|mut st| backend::serial_write(&mut st, &line)).unwrap_or_else(|_| Err("lock".into()));
                if let Err(e) = res {
                    self.log(format!("[serial] {e}"), LogKind::Err);
                }
            }
            _ if raw.chars().all(|c| c.is_ascii_digit() || "+-*/(). ".contains(c)) => {
                match eval_math(&raw) {
                    Some(v) => self.log(format!("=> {v}"), LogKind::Ok),
                    None => self.log("=> syntax error", LogKind::Err),
                }
            }
            _ => self.log("=> unknown command (try help)", LogKind::Hw),
        }
    }

    fn drain_bg(&mut self, ctx: &egui::Context) {
        if self.raise_flag.swap(false, std::sync::atomic::Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.log("[workbench] window raised", LogKind::Sys);
        }
        while let Ok(ev) = self.rx_bg.try_recv() {
            match ev {
                BgEvent::Boards(b) => self.boards = b,
                BgEvent::FlashDone(res) => {
                    self.flashing = false;
                    match res {
                        Ok((bytes, dest, touched)) => {
                            let via = touched.map(|t| format!("1200-baud touch {t}")).unwrap_or_else(|| "RPI-RP2 ready".into());
                            self.log(format!("[flash] flashed {bytes} B -> {dest} ({via})"), LogKind::Ok);
                            self.exec_label = "FLASHED".into();
                            self.exec_kind = LogKind::Ok;
                            self.toast(format!("Flashed {} KB to XIAO RP2040", bytes / 1024), LogKind::Ok, 3000);
                            self.spawn_board_scan();
                        }
                        Err(e) => {
                            self.log(format!("[flash] {e}"), LogKind::Err);
                            self.exec_label = "FLASH FAIL".into();
                            self.exec_kind = LogKind::Err;
                            self.toast("Flash failed — see Console", LogKind::Err, 3400);
                        }
                    }
                }
                BgEvent::BuildDone(res) => {
                    self.building = false;
                    match res {
                        Ok(None) => {
                            self.exec_label = "READY".into();
                            self.exec_kind = LogKind::Sys;
                        }
                        Ok(Some((path, bytes))) => {
                            self.log(format!("[build] UF2 written: {} ({bytes} B, {} blocks)", path.display(), bytes / 512), LogKind::Ok);
                            self.exec_label = "BUILT".into();
                            self.exec_kind = LogKind::Ok;
                            self.toast(format!("UF2 built ({} KB)", bytes / 1024), LogKind::Ok, 2200);
                        }
                        Err(errs) => {
                            for d in &errs {
                                self.log(format!("[build] line {}:{} {}", d.line, d.col, d.msg), LogKind::Err);
                            }
                            self.errors = errs;
                            self.err_line = self.errors.first().map(|e| e.line).unwrap_or(0);
                            self.exec_label = "ERROR".into();
                            self.exec_kind = LogKind::Err;
                            self.toast("Build blocked — fix error(s)", LogKind::Err, 2400);
                        }
                    }
                }
                BgEvent::WipeDone(res) => match res {
                    Ok(m) => { self.log(format!("[wipe] {m}"), LogKind::Ok); self.spawn_board_scan(); }
                    Err(e) => self.log(format!("[wipe] {e}"), LogKind::Err),
                },
                BgEvent::BootselFlashDone(res) => match res {
                    Ok((b, m)) => { self.log(format!("[wipe] copied {b} B to {m}"), LogKind::Ok); self.toast("UF2 copied to RPI-RP2", LogKind::Ok, 2200); }
                    Err(e) => self.log(format!("[wipe] {e}"), LogKind::Err),
                },
                BgEvent::LightLiveDone(res) => match res {
                    Ok(path) => {
                        self.light_live_status = format!("Live on XIAO · {path}");
                        self.light_live_on = true;
                    }
                    Err(e) => {
                        self.light_live_status = e;
                        self.light_live_on = false;
                    }
                },
                BgEvent::ServoLiveDone { pin, deg, res } => {
                    self.servo_in_flight = false;
                    let still_servo = self.pin_ctrl.get(&pin).map(|c| c.mode == 2 && c.out_tab == 2).unwrap_or(false);
                    if !still_servo {
                        continue;
                    }
                    let us = servo_pulse_us(deg);
                    match res {
                        Ok((reply, _kv)) => {
                            self.last_servo_sent = Some((pin.clone(), deg));
                            self.servo_live_pin = Some(pin.clone());
                            self.servo_live_on = true;
                            self.servo_live_status = format!("Live on XIAO · {pin} {deg}° ({us} us)");
                            if self.servo_pending.is_none() {
                                self.log(reply, LogKind::Sys);
                            }
                        }
                        Err((rl, err)) => {
                            if rl {
                                if self.servo_pending.is_none() {
                                    self.servo_pending = Some((pin.clone(), deg));
                                }
                                self.servo_live_pin = Some(pin);
                                self.servo_live_status = format!("Rate guard · syncing {deg}°…");
                            } else if err == "offline" {
                                self.servo_live_pin = Some(pin);
                                self.servo_live_on = false;
                                self.servo_live_status = "Live preview (offline)".into();
                            } else {
                                self.servo_live_pin = Some(pin);
                                self.servo_live_on = false;
                                self.servo_live_status = err.clone();
                                self.log(format!("[servo] {err}"), LogKind::Err);
                                self.toast(err, LogKind::Err, 2500);
                            }
                        }
                    }
                }
                BgEvent::CdcReply { tag, res } => match res {
                    Ok((path, reply)) => {
                        if tag == "lights" {
                            self.light_live_status = format!("Program running on XIAO · {path}");
                            self.light_live_on = false;
                            self.toast("Resumed program on XIAO", LogKind::Ok, 1800);
                        }
                        self.log(reply, LogKind::Ok);
                    }
                    Err(e) => {
                        self.log(format!("[{tag}] {e}"), LogKind::Warn);
                        if tag == "lights" {
                            self.toast(e, LogKind::Warn, 2000);
                        }
                    }
                },
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut actions = Vec::new();
        ctx.input_mut(|i| {
            let cmd = i.modifiers.command || i.modifiers.ctrl;
            let shift = i.modifiers.shift;
            if i.consume_key(Modifiers::NONE, Key::Escape) { actions.push("esc"); }
            if i.consume_key(Modifiers::NONE, Key::F1) { actions.push("shortcuts"); }
            if i.consume_key(Modifiers::SHIFT, Key::F5) { actions.push("halt"); }
            if i.consume_key(Modifiers::NONE, Key::F5) { actions.push("run"); }
            if i.consume_key(Modifiers::NONE, Key::F10) { actions.push("step"); }
            if cmd && i.consume_key(Modifiers::COMMAND, Key::Enter) { actions.push("run"); }
            if cmd && shift && i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S) { actions.push("save_as"); }
            else if cmd && i.consume_key(Modifiers::COMMAND, Key::S) { actions.push("save"); }
            if cmd && i.consume_key(Modifiers::COMMAND, Key::O) { actions.push("open"); }
            if cmd && i.consume_key(Modifiers::COMMAND, Key::N) { actions.push("new"); }
            if cmd && i.consume_key(Modifiers::COMMAND, Key::B) { actions.push("build"); }
            if cmd && i.consume_key(Modifiers::COMMAND, Key::F) { actions.push("find"); }
            if cmd && i.consume_key(Modifiers::COMMAND, Key::G) { actions.push("goto"); }
            if cmd && i.consume_key(Modifiers::COMMAND, Key::E) { actions.push("explorer"); }
            if cmd && i.consume_key(Modifiers::COMMAND, Key::R) { actions.push("run"); }
            if cmd && i.consume_key(Modifiers::COMMAND, Key::Slash) { actions.push("comment"); }
        });
        for a in actions {
            match a {
                "esc" => {
                    if !self.ac_items.is_empty() && !self.ac_dismissed {
                        self.ac_dismissed = true;
                        self.ac_items.clear();
                    } else if self.modal.is_some() { self.modal = None; }
                    else if self.show_miles { self.show_miles = false; }
                    else if self.show_find { self.show_find = false; }
                }
                "shortcuts" => self.modal = Some(Modal::Shortcuts),
                "halt" => { self.log("[halt] simulation stopped", LogKind::Warn); self.exec_label = "HALTED".into(); self.exec_kind = LogKind::Warn; }
                "step" => self.log(format!("[step] simulation runs full Pool passes in v{}", data::VERSION), LogKind::Hw),
                "run" => { self.run_sim(true); }
                "save" => self.do_save(false),
                "save_as" => self.do_save(true),
                "open" => self.do_open(),
                "new" => self.do_new(),
                "build" => self.do_build(),
                "find" => self.show_find = true,
                "goto" => self.modal = Some(Modal::GoToLine { text: self.cur_line.to_string() }),
                "explorer" => self.show_explorer = !self.show_explorer,
                "comment" => {
                    self.code = editor::toggle_comment_line(&self.code, self.cur_line);
                    self.dirty = true;
                    self.pending_check_at = Some(Instant::now() + Duration::from_millis(260));
                }
                _ => {}
            }
        }
    }

    fn tick_timers(&mut self, ctx: &egui::Context) {
        self.xiao3d.tick_inertia(ctx);
        self.flush_light_live();
        self.flush_servo_live();

        if let Some(t) = self.pending_check_at {
            if Instant::now() >= t && !self.flashing {
                self.pending_check_at = None;
                self.run_sim(false);
            } else {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
        }
        if !self.flashing && !self.serial_on && self.modal.is_none() && self.last_board_scan.elapsed() >= Duration::from_secs(5) {
            self.spawn_board_scan();
        }
        if self.serial_on && self.last_serial_poll.elapsed() >= Duration::from_millis(160) {
            self.last_serial_poll = Instant::now();
            let polled = self.host.lock().map(|mut st| backend::serial_poll(&mut st)).ok();
            if let Some((connected, lines)) = polled {
                for l in lines {
                    let k = if l.starts_with("[s6f0m]") { LogKind::Sys } else { LogKind::Out };
                    self.log(l, k);
                }
                if !connected {
                    self.serial_on = false;
                    self.serial_port.clear();
                    self.log("[serial] device disconnected", LogKind::Warn);
                }
            }
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        let has_in = self.pin_ctrl.values().any(|c| c.mode == 1);
        if has_in && !self.flashing && self.last_pin_poll.elapsed() >= Duration::from_millis(450) {
            self.last_pin_poll = Instant::now();
            if self.has_cdc() {
                if let Ok(mut st) = self.host.lock() {
                    if let Some(map) = backend::poll_pins_live(&mut st) {
                        for (name, val) in map {
                            if let (PinPollValue::In { val, mv }, Some(pc)) = (val, self.pin_ctrl.get_mut(&name)) {
                                if pc.mode == 1 {
                                    pc.in_val = val;
                                    pc.in_mv = mv;
                                    pc.push_hist(if mv >= 0 { mv as f32 / 3300.0 } else if val { 1.0 } else { 0.0 });
                                }
                            }
                        }
                    }
                }
            } else {
                for &p in PIN_ORDER {
                    if let Some(pc) = self.pin_ctrl.get_mut(p) {
                        if pc.mode == 1 {
                            match p {
                                "D0" | "D1" | "D2" | "D3" => {
                                    let idx = (p.as_bytes()[1] - b'0') as usize;
                                    pc.in_mv = (self.sim.adc[idx] as f32 * 3300.0 / 4095.0).round() as i32;
                                    pc.in_val = pc.in_mv >= 1650;
                                    pc.push_hist(pc.in_mv as f32 / 3300.0);
                                }
                                "D4" | "D5" => {
                                    let idx = (p.as_bytes()[1] - b'0') as usize;
                                    pc.in_mv = -1;
                                    pc.in_val = self.sim.inputs[idx];
                                    pc.push_hist(if pc.in_val { 1.0 } else { 0.0 });
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        let now = Instant::now();
        self.toasts.retain(|t| t.expires > now);
        if self.flashing || self.building || !self.toasts.is_empty() || self.light_send_dirty || self.servo_pending.is_some() || self.servo_in_flight || self.i2s.active || self.xiao3d.anim_preset {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if has_in || self.serial_on || self.has_cdc() {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
    }

    // ------------------------------------------------------------------ Top Command Bar
    fn draw_topbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("topbar")
            .exact_height(54.0)
            .frame(Frame::none().fill(Color32::from_rgb(16, 20, 28)).stroke(Stroke::new(1.0_f32, LINE)).inner_margin(Margin::symmetric(14.0, 7.0)))
            .show(ctx, |ui| {
                // Machined top specular highlight + subtle bottom hairline
                let r = ui.max_rect();
                ui.painter().line_segment([Pos2::new(r.left() - 14.0, r.top() - 6.0), Pos2::new(r.right() + 14.0, r.top() - 6.0)], Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 22)));

                let mut menu_btn_rect = Rect::NOTHING;
                ui.horizontal_centered(|ui| {
                    // Tightly cropped full-bleed metallic emblem (no nested double border)
                    if let Some(tex) = &self.emblem {
                        ui.add(
                            egui::Image::new(tex)
                                .fit_to_exact_size(Vec2::splat(34.0))
                                .rounding(Rounding::same(8.0)),
                        );
                    }
                    ui.add_space(2.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("S6F0M").font(theme::display_font(16.0)).color(Color32::from_rgb(242, 246, 252)));
                            Frame::none()
                                .fill(Color32::from_rgb(24, 34, 50))
                                .stroke(Stroke::new(1.0_f32, ICE.linear_multiply(0.38)))
                                .rounding(Rounding::same(99.0))
                                .inner_margin(Margin::symmetric(6.0, 1.0))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(format!("v{}", data::VERSION)).font(theme::mono_bold(9.0)).color(ICE));
                                });
                        });
                        ui.label(RichText::new("XIAO RP2040 · Hardware Studio").font(egui::FontId::proportional(9.6)).color(MUTE));
                    });

                    ui.add_space(6.0);
                    // Connection badge with smooth pulsing live dot
                    let (conn_col, conn_txt) = if self.serial_on {
                        (ICE, format!("CDC · {}", self.serial_port))
                    } else if let Some(d) = self.boards.xiao.first() {
                        if d.kind == "bootsel" {
                            (GOLD, "BOOTSEL · RPI-RP2".into())
                        } else {
                            (SAGE, format!("XIAO · {}", d.path.as_deref().unwrap_or("USB")))
                        }
                    } else {
                        (MUTE, "No XIAO found".into())
                    };
                    let conn_active = conn_col != MUTE;
                    let pulse = if conn_active { (ctx.input(|i| i.time) as f32 * 2.8).sin() * 0.5 + 0.5 } else { 0.0 };
                    let conn_btn = ui.add(
                        egui::Button::new(RichText::new(format!("    {conn_txt}")).font(egui::FontId::monospace(10.2)).color(if conn_active { conn_col } else { DIM }))
                            .fill(Color32::from_rgb(7, 9, 13))
                            .stroke(Stroke::new(1.0_f32, if conn_active { conn_col.linear_multiply(0.38 + 0.16 * pulse) } else { LINE_HI }))
                            .rounding(Rounding::same(99.0))
                            .min_size(Vec2::new(0.0, 26.0)),
                    );
                    let cdot = conn_btn.rect.left_center() + Vec2::new(12.0, 0.0);
                    if conn_active {
                        ui.painter().circle_filled(cdot, 5.2 + 1.8 * pulse, conn_col.linear_multiply(0.28 + 0.18 * pulse));
                    }
                    ui.painter().circle_filled(cdot, 3.0, conn_col);
                    if conn_btn.clicked() {
                        self.spawn_board_scan();
                        self.modal = Some(Modal::Boards);
                    }

                    // Right utility cluster (transport bar sits centered across header below!)
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let menu_btn = ui.add(egui::Button::new(RichText::new("    Miles").size(11.5)).min_size(Vec2::new(68.0, 29.0)));
                        menu_btn_rect = menu_btn.rect;
                        draw_hamburger_icon(ui.painter(), menu_btn.rect.left_center() + Vec2::new(14.0, 0.0), TEXT);
                        if menu_btn.clicked() {
                            self.show_miles = !self.show_miles;
                        }
                        let keys_btn = ui.add(egui::Button::new("").min_size(Vec2::new(30.0, 29.0))).on_hover_text("Shortcuts (F1)");
                        draw_keyboard_icon(ui.painter(), keys_btn.rect.center(), DIM);
                        if keys_btn.clicked() {
                            self.modal = Some(Modal::Shortcuts);
                        }
                        if ui.add(
                            egui::Button::new(RichText::new("API").font(theme::mono_bold(10.0)).color(ICE))
                                .fill(Color32::from_rgb(20, 30, 44))
                                .stroke(Stroke::new(1.0_f32, ICE.linear_multiply(0.4)))
                                .min_size(Vec2::new(40.0, 29.0)),
                        ).on_hover_text("Functions, Keywords & Aliases (State, Pool, ring, Servo, Fogs)").clicked() {
                            self.modal = Some(Modal::Functions { search: String::new(), cat: "All".into() });
                        }
                    });
                });

                // Iconic centered machined transport bar (like classic v0.2.3/v0.2.4!)
                let min_cx = 408.0_f32;
                let max_cx = (ctx.screen_rect().right() - 340.0).max(min_cx);
                let bar_center = Pos2::new(ctx.screen_rect().center().x.clamp(min_cx, max_cx), 27.0);
                egui::Area::new(Id::new("topbar_center_transport"))
                    .order(egui::Order::Middle)
                    .pivot(Align2::CENTER_CENTER)
                    .fixed_pos(bar_center)
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let exp_btn = ui.add(egui::Button::new("").fill(Color32::from_rgb(10, 13, 19)).stroke(Stroke::new(1.0_f32, LINE)).min_size(Vec2::new(29.0, 29.0))).on_hover_text("Toggle Explorer (Ctrl+E)");
                            draw_explorer_icon(ui.painter(), exp_btn.rect.center(), if self.show_explorer { ICE } else { DIM });
                            if exp_btn.clicked() {
                                self.show_explorer = !self.show_explorer;
                            }

                            Frame::none()
                                .fill(Color32::from_rgb(6, 8, 12))
                                .stroke(Stroke::new(1.0_f32, LINE_HI))
                                .rounding(Rounding::same(10.0))
                                .inner_margin(Margin::symmetric(5.0, 3.5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        // Error-gated Flash & Run button with soft glow + vector triangle -> spinner
                                        let n_err = self.error_count();
                                        let blocked = !self.flashing && n_err > 0;
                                        let (f_fill, f_stroke, f_fg, f_txt) = if self.flashing {
                                            (Color32::from_rgb(22, 46, 78), ICE, Color32::from_rgb(224, 242, 254), "     Flashing…".to_string())
                                        } else if blocked {
                                            (Color32::from_rgb(56, 23, 27), CORAL, Color32::from_rgb(254, 202, 202), if n_err == 1 { "     Fix error".into() } else { format!("     Fix {n_err} errors") })
                                        } else {
                                            (Color32::from_rgb(232, 239, 250), Color32::WHITE, Color32::from_rgb(7, 9, 13), "     Flash & Run".into())
                                        };
                                        let f_resp = ui.add_enabled(
                                            !self.flashing && !blocked,
                                            egui::Button::new(RichText::new(f_txt).font(theme::mono_bold(11.0)).color(f_fg))
                                                .fill(f_fill)
                                                .stroke(Stroke::new(1.0_f32, f_stroke))
                                                .rounding(Rounding::same(6.5))
                                                .min_size(Vec2::new(120.0, 27.0)),
                                        );
                                        if !self.flashing && !blocked {
                                            ui.painter().rect_stroke(f_resp.rect.expand(1.5), Rounding::same(8.0), Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(186, 220, 255, 42)));
                                        }
                                        let ic_pos = f_resp.rect.left_center() + Vec2::new(14.0, 0.0);
                                        if self.flashing {
                                            draw_spinner(ui.painter(), ic_pos, 5.8, Color32::from_rgb(191, 219, 254));
                                        } else if blocked {
                                            draw_error_x_icon(ui.painter(), ic_pos, 4.8, CORAL);
                                        } else {
                                            draw_play_tri_icon(ui.painter(), ic_pos, 5.2, Color32::from_rgb(7, 9, 13));
                                        }
                                        if f_resp.clicked() {
                                            self.do_flash();
                                        }

                                        // Simulate with cube/play-box vector icon
                                        let sim_resp = ui.add(egui::Button::new(RichText::new("    Simulate").size(11.0).color(TEXT)).fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE_HI)).rounding(Rounding::same(6.0)).min_size(Vec2::new(82.0, 27.0))).on_hover_text("Ctrl+Enter / F5");
                                        draw_sim_icon(ui.painter(), sim_resp.rect.left_center() + Vec2::new(13.0, 0.0), DIM);
                                        if sim_resp.clicked() {
                                            self.run_sim(true);
                                        }
                                        // UF2 build button with chip/download vector icon -> spinner
                                        let b_lbl = if self.building { "    Building…" } else { "    UF2" };
                                        let b_resp = ui.add_enabled(!self.building, egui::Button::new(RichText::new(b_lbl).font(egui::FontId::monospace(10.6)).color(TEXT)).fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(6.0)).min_size(Vec2::new(62.0, 27.0)));
                                        let b_ic = b_resp.rect.left_center() + Vec2::new(13.0, 0.0);
                                        if self.building {
                                            draw_spinner(ui.painter(), b_ic, 5.2, ICE);
                                        } else {
                                            draw_chip_icon(ui.painter(), b_ic, DIM);
                                        }
                                        if b_resp.clicked() {
                                            self.do_build();
                                        }
                                        // Serial toggle with pulse waveform vector icon
                                        let ser_lbl = if self.serial_on { "    Disconnect" } else { "    Serial" };
                                        let ser_fill = if self.serial_on { Color32::from_rgb(20, 42, 68) } else { PANEL2 };
                                        let ser_col = if self.serial_on { ICE } else { TEXT };
                                        let ser_resp = ui.add(egui::Button::new(RichText::new(ser_lbl).font(egui::FontId::monospace(10.6)).color(ser_col)).fill(ser_fill).stroke(Stroke::new(1.0_f32, if self.serial_on { ICE.linear_multiply(0.55) } else { LINE })).rounding(Rounding::same(6.0)).min_size(Vec2::new(72.0, 27.0)));
                                        draw_pulse_icon(ui.painter(), ser_resp.rect.left_center() + Vec2::new(13.0, 0.0), if self.serial_on { ICE } else { DIM });
                                        if ser_resp.clicked() {
                                            self.toggle_quick_serial();
                                        }
                                    });
                                });
                        });
                    });

                // Miles dropdown popup anchored top-right
                        if self.show_miles {
                            let area_pos = Pos2::new(ctx.screen_rect().right() - 216.0, 52.0);
                            let dd_resp = egui::Area::new(Id::new("miles_dd"))
                                .order(egui::Order::Foreground)
                                .fixed_pos(area_pos)
                                .show(ctx, |ui| {
                                    Frame::none()
                                        .fill(PANEL2)
                                        .stroke(Stroke::new(1.0_f32, LINE_HI))
                                        .rounding(Rounding::same(10.0))
                                        .inner_margin(Margin::same(6.0))
                                        .show(ui, |ui| {
                                            ui.set_width(200.0);
                                            let item = |ui: &mut Ui, label: &str, hint: &str, enabled: bool| -> bool {
                                                let resp = ui.add_enabled(
                                                    enabled,
                                                    egui::Button::new(RichText::new(format!("{label:<22}{hint}")).font(egui::FontId::monospace(10.5)))
                                                        .fill(Color32::TRANSPARENT)
                                                        .stroke(Stroke::NONE)
                                                        .min_size(Vec2::new(196.0, 24.0)),
                                                );
                                                resp.clicked()
                                            };
                                            if item(ui, "New File", "Ctrl+N", true) { self.show_miles = false; self.do_new(); }
                                            if item(ui, "Open...", "Ctrl+O", true) { self.show_miles = false; self.do_open(); }
                                            if item(ui, "Save", "Ctrl+S", true) { self.show_miles = false; self.do_save(false); }
                                            if item(ui, "Save As...", "Ctrl+Shift+S", true) { self.show_miles = false; self.do_save(true); }
                                            if item(ui, "Quick Snippets...", "", true) { self.show_miles = false; self.modal = Some(Modal::Snippets); }
                                            ui.separator();
                                            if item(ui, "Flash to XIAO", "", !self.flashing && !self.has_error()) { self.show_miles = false; self.do_flash(); }
                                            if item(ui, "Build UF2", "Ctrl+B", !self.building) { self.show_miles = false; self.do_build(); }
                                            if item(ui, "Boards & USB", "", true) { self.show_miles = false; self.spawn_board_scan(); self.modal = Some(Modal::Boards); }
                                            if item(ui, "Serial Monitor", "", true) { self.show_miles = false; self.modal = Some(Modal::Serial); }
                                            if item(ui, "Wipe / BOOTSEL", "", true) { self.show_miles = false; self.modal = Some(Modal::Wipe); }
                                            ui.separator();
                                            if item(ui, "Convert Arduino/C++", "", true) { self.show_miles = false; self.modal = Some(Modal::Convert); }
                                            if item(ui, "Auto-Format Code", "", true) {
                                                self.show_miles = false;
                                                self.code = editor::format_code(&self.code);
                                                self.dirty = true;
                                                self.toast("Formatted code", LogKind::Ok, 1500);
                                            }
                                            if item(ui, "Export Console Log", "", true) { self.show_miles = false; self.do_save_logs(); }
                                            if item(ui, "Functions & Aliases", "", true) { self.show_miles = false; self.modal = Some(Modal::Functions { search: String::new(), cat: "All".into() }); }
                                            if item(ui, "Docs & Pinout", "", true) { self.show_miles = false; self.modal = Some(Modal::Docs { tab: "Pinout" }); }
                                            if item(ui, "Shortcuts", "F1", true) { self.show_miles = false; self.modal = Some(Modal::Shortcuts); }
                                        });
                                });
                            if ctx.input(|i| i.pointer.any_pressed()) {
                                if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                                    if !dd_resp.response.rect.contains(pos) && !menu_btn_rect.contains(pos) {
                                        self.show_miles = false;
                                    }
                                }
                            }
                        }
            });
    }

    // ------------------------------------------------------------------ Bottom Console Panel
    fn draw_console(&mut self, ctx: &egui::Context) {
        let max_console_h = (ctx.screen_rect().height() * 0.48).clamp(140.0, 420.0);
        self.console_h = self.console_h.clamp(112.0, max_console_h);
        egui::TopBottomPanel::bottom("console")
            .exact_height(self.console_h)
            .resizable(false)
            .frame(Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;

                // Explicit top-edge vertical drag handle (zero auto-grow feedback loop!)
                let (h_rect, h_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::drag());
                let active_drag = h_resp.dragged();
                let hover_drag = h_resp.hovered();
                if hover_drag || active_drag {
                    ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
                }
                if active_drag {
                    self.console_h = (self.console_h - h_resp.drag_delta().y).clamp(112.0, max_console_h);
                    ctx.request_repaint();
                }
                let bar_col = if active_drag {
                    ICE
                } else if hover_drag {
                    LINE_HI
                } else {
                    LINE
                };
                ui.painter().rect_filled(h_rect, Rounding::ZERO, bar_col);

                // Header with pill filter chips and live error badge
                Frame::none().fill(PANEL).stroke(Stroke::new(1.0_f32, LINE)).inner_margin(Margin::symmetric(10.0, 4.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("CONSOLE").font(theme::mono_bold(9.6)).color(MUTE));
                        ui.add_space(4.0);
                        let err_n = self.logs.iter().filter(|e| e.kind == LogKind::Err).count();
                        Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(6.0)).inner_margin(Margin::same(2.0)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for (f, lbl) in [
                                    (LogFilter::All, "All".to_string()),
                                    (LogFilter::Out, "Out".to_string()),
                                    (LogFilter::Hw, "HW".to_string()),
                                    (LogFilter::Sys, "Sys".to_string()),
                                    (LogFilter::Err, if err_n > 0 { format!("Err {err_n}") } else { "Err".to_string() }),
                                ] {
                                    let active = self.log_filter == f;
                                    let fg = if f == LogFilter::Err && err_n > 0 {
                                        CORAL
                                    } else if active {
                                        TEXT
                                    } else {
                                        DIM
                                    };
                                    if ui.add(
                                        egui::Button::new(RichText::new(lbl).font(egui::FontId::monospace(9.6)).color(fg))
                                            .fill(if active { PANEL3 } else { Color32::TRANSPARENT })
                                            .stroke(Stroke::new(1.0_f32, if active { LINE_HI } else { Color32::TRANSPARENT }))
                                            .rounding(Rounding::same(4.0))
                                            .min_size(Vec2::new(34.0, 19.0)),
                                    ).clicked() {
                                        self.log_filter = f;
                                    }
                                }
                            });
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Clear").clicked() { self.logs.clear(); }
                            if ui.small_button("Save").clicked() { self.do_save_logs(); }
                            if ui.selectable_label(self.log_ts, RichText::new("Time").font(egui::FontId::monospace(9.6))).clicked() {
                                self.log_ts = !self.log_ts;
                            }
                            Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(6.0)).inner_margin(Margin::symmetric(6.0, 2.0)).show(ui, |ui| {
                                ui.add(TextEdit::singleline(&mut self.log_search).hint_text("Filter log...").desired_width(126.0).font(egui::FontId::monospace(10.0)).frame(false));
                            });
                        });
                    });
                });

                // Pin REPL bar cleanly to the bottom first so ScrollArea fills exact remainder
                let repl_h = 38.0;
                let log_h = (ui.available_height() - repl_h).max(24.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), log_h),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        ScrollArea::vertical()
                            .id_salt("log_scroll")
                            .max_height(log_h)
                            .stick_to_bottom(self.log_scroll_bottom)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let needle = self.log_search.trim().to_ascii_lowercase();
                                Frame::none().inner_margin(Margin::symmetric(12.0, 6.0)).show(ui, |ui| {
                                    for e in &self.logs {
                                        let match_filter = match self.log_filter {
                                            LogFilter::All => true,
                                            LogFilter::Out => e.kind == LogKind::Out,
                                            LogFilter::Hw => e.kind == LogKind::Hw,
                                            LogFilter::Sys => matches!(e.kind, LogKind::Sys | LogKind::Ok | LogKind::Warn),
                                            LogFilter::Err => e.kind == LogKind::Err,
                                        };
                                        if !match_filter { continue; }
                                        if !needle.is_empty() && !e.text.to_ascii_lowercase().contains(&needle) { continue; }
                                        let col = match e.kind {
                                            LogKind::Out => TEXT,
                                            LogKind::Hw => HW_TEXT,
                                            LogKind::Sys => ICE,
                                            LogKind::Ok => SAGE,
                                            LogKind::Warn => AMBER,
                                            LogKind::Err => CORAL,
                                        };
                                        ui.horizontal_wrapped(|ui| {
                                            if self.log_ts {
                                                ui.label(RichText::new(&e.ts).font(egui::FontId::monospace(9.8)).color(MUTE));
                                            }
                                            ui.label(RichText::new(&e.text).font(egui::FontId::monospace(10.9)).color(col));
                                        });
                                    }
                                });
                            });
                    },
                );
                self.log_scroll_bottom = false;

                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), repl_h),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        Frame::none().fill(PANEL).stroke(Stroke::new(1.0_f32, LINE)).inner_margin(Margin::symmetric(10.0, 4.0)).show(ui, |ui| {
                            Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE_HI)).rounding(Rounding::same(6.0)).inner_margin(Margin::symmetric(8.0, 3.0)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("s6f>").font(theme::mono_bold(10.8)).color(ICE));
                                    let resp = ui.add(
                                        TextEdit::singleline(&mut self.repl_input)
                                            .hint_text("help, run, examples, info, rgb R G B, neo R G B, resume, boards, or math...")
                                            .desired_width((ui.available_width() - 62.0).max(120.0))
                                            .font(egui::FontId::monospace(10.9))
                                            .frame(false),
                                    );
                                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                                    if enter || ui.add(
                                        egui::Button::new(RichText::new("Send").font(theme::mono_bold(9.8)).color(ICE))
                                            .fill(PANEL2)
                                            .stroke(Stroke::new(1.0_f32, ICE.linear_multiply(0.4)))
                                            .rounding(Rounding::same(4.0))
                                            .min_size(Vec2::new(48.0, 20.0)),
                                    ).clicked() {
                                        self.eval_repl();
                                        resp.request_focus();
                                    }
                                });
                            });
                        });
                    },
                );
            });
    }

    // ------------------------------------------------------------------ Left Explorer Rail
    fn draw_explorer(&mut self, ctx: &egui::Context) {
        if !self.show_explorer {
            return;
        }
        egui::SidePanel::left("explorer")
            .exact_width(204.0)
            .resizable(false)
            .frame(Frame::none().fill(PANEL).stroke(Stroke::new(1.0_f32, LINE)))
            .show(ctx, |ui| {
                Frame::none().fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE)).inner_margin(Margin::symmetric(10.0, 7.0)).show(ui, |ui| {
                    ui.label(RichText::new("WORKSPACE").font(theme::mono_bold(9.4)).color(MUTE));
                    ui.add_space(4.0);
                    ui.columns(2, |cols| {
                        if cols[0].add(
                            egui::Button::new(RichText::new("+ New").font(theme::mono_bold(10.2)).color(TEXT))
                                .fill(PANEL3)
                                .stroke(Stroke::new(1.0_f32, LINE_HI))
                                .min_size(Vec2::new(cols[0].available_width(), 24.0)),
                        ).clicked() {
                            self.do_new();
                        }
                        if cols[1].add(
                            egui::Button::new(RichText::new("Open").font(theme::mono_bold(10.2)).color(DIM))
                                .fill(BG)
                                .stroke(Stroke::new(1.0_f32, LINE))
                                .min_size(Vec2::new(cols[1].available_width(), 24.0)),
                        ).clicked() {
                            self.do_open();
                        }
                    });
                });
                let foot_h = 28.0;
                ScrollArea::vertical().id_salt("exp_scroll").max_height((ui.available_height() - foot_h).max(80.0)).show(ui, |ui| {
                    Frame::none().inner_margin(Margin::symmetric(9.0, 10.0)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("EXAMPLES").font(theme::mono_bold(9.2)).color(MUTE));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                Frame::none().fill(PANEL3).rounding(Rounding::same(99.0)).inner_margin(Margin::symmetric(5.0, 1.0)).show(ui, |ui| {
                                    ui.label(RichText::new(format!("{}", EXAMPLES.len())).font(egui::FontId::monospace(8.6)).color(ICE));
                                });
                            });
                        });
                        ui.add_space(4.0);
                        for (i, ex) in EXAMPLES.iter().enumerate() {
                            let active = self.name == ex.file;
                            let tag_col = match ex.tag {
                                "PWM" => ICE,
                                "FOG" => Color32::from_rgb(103, 232, 249),
                                "GPIO" => SAGE,
                                "EASY" => EMERALD,
                                "ADC" => AMBER,
                                "PIO" => VIOLET,
                                "I2C" => GOLD,
                                "SERVO" => Color32::from_rgb(56, 189, 248),
                                _ => DIM,
                            };
                            let fill = if active { Color32::from_rgb(24, 34, 50) } else { Color32::TRANSPARENT };
                            let stroke = if active { Stroke::new(1.0_f32, ICE.linear_multiply(0.5)) } else { Stroke::NONE };
                            let resp = Frame::none()
                                .fill(fill)
                                .stroke(stroke)
                                .rounding(Rounding::same(6.0))
                                .inner_margin(Margin::symmetric(7.0, 4.5))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        let (bar_r, _) = ui.allocate_exact_size(Vec2::new(2.5, 11.0), Sense::hover());
                                        ui.painter().rect_filled(bar_r, Rounding::same(2.0), if active { ICE } else { tag_col.linear_multiply(0.32) });
                                        ui.label(RichText::new(ex.file).font(egui::FontId::monospace(10.8)).color(if active { Color32::WHITE } else { DIM }));
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            Frame::none()
                                                .fill(Color32::from_rgb(13, 17, 24))
                                                .stroke(Stroke::new(0.8_f32, LINE_HI))
                                                .rounding(Rounding::same(4.0))
                                                .inner_margin(Margin::symmetric(5.0, 1.0))
                                                .show(ui, |ui| {
                                                    ui.label(RichText::new(ex.tag).font(theme::mono_bold(7.6)).color(tag_col.linear_multiply(0.85)));
                                                });
                                        });
                                    });
                                })
                                .response
                                .interact(Sense::click())
                                .on_hover_text(ex.desc);
                            if resp.hovered() && !active {
                                ui.painter().rect_stroke(resp.rect, Rounding::same(6.0), Stroke::new(1.0_f32, LINE));
                            }
                            if resp.clicked() {
                                self.load_example(i);
                            }
                        }

                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("FOG LIBRARIES").font(theme::mono_bold(9.2)).color(MUTE));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                Frame::none().fill(PANEL3).rounding(Rounding::same(99.0)).inner_margin(Margin::symmetric(5.0, 1.0)).show(ui, |ui| {
                                    ui.label(RichText::new(format!("{}", self.fogs.len())).font(egui::FontId::monospace(8.6)).color(Color32::from_rgb(103, 232, 249)));
                                });
                            });
                        });
                        ui.add_space(4.0);
                        let fogs_clone = self.fogs.clone();
                        for f in fogs_clone {
                            let resp = Frame::none()
                                .fill(Color32::TRANSPARENT)
                                .rounding(Rounding::same(6.0))
                                .inner_margin(Margin::symmetric(7.0, 4.5))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        let (bar_r, _) = ui.allocate_exact_size(Vec2::new(3.0, 12.0), Sense::hover());
                                        ui.painter().rect_filled(bar_r, Rounding::same(2.0), Color32::from_rgba_unmultiplied(103, 232, 249, 130));
                                        ui.label(RichText::new(format!("{}.fog", f.name)).font(egui::FontId::monospace(10.8)).color(DIM));
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.label(RichText::new(format!("{} fn", f.crafts)).font(egui::FontId::monospace(8.2)).color(MUTE));
                                        });
                                    });
                                })
                                .response
                                .interact(Sense::click())
                                .on_hover_text(&f.desc);
                            if resp.hovered() {
                                ui.painter().rect_stroke(resp.rect, Rounding::same(6.0), Stroke::new(1.0_f32, LINE));
                            }
                            if resp.clicked() {
                                self.modal = Some(Modal::FogView(f));
                            }
                        }
                    });
                });
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    Frame::none().fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE)).inner_margin(Margin::symmetric(10.0, 5.0)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let (dot_col, txt) = if self.path.is_some() {
                            (EMERALD, "Saved project reloads")
                        } else {
                            (MUTE, "Saved-only reload")
                        };
                        ui.horizontal(|ui| {
                            let (dr, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                            ui.painter().circle_filled(dr.center(), 2.8, dot_col);
                            ui.label(RichText::new(txt).font(egui::FontId::proportional(9.6)).color(MUTE));
                        });
                    });
                });
            });
    }

    // ------------------------------------------------------------------ Right 3D XIAO + Inspector
    fn draw_right_pane(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("right_pane")
            .resizable(true)
            .default_width(self.right_w)
            .width_range(360.0..=660.0)
            .frame(Frame::none().fill(PANEL).stroke(Stroke::new(1.0_f32, LINE)))
            .show(ctx, |ui| {
                // Board header
                let rgb = self.current_rgb255();
                let neo = self.lights.neo_rgb;
                Frame::none().fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE)).inner_margin(Margin::symmetric(10.0, 5.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui.label(RichText::new("XIAO").font(theme::mono_bold(9.8)).color(MUTE));
                        led_chip(ui, rgb, &format!("RGB {}·{}·{}", self.lights.rgb_pct[0].round() as u8, self.lights.rgb_pct[1].round() as u8, self.lights.rgb_pct[2].round() as u8));
                        led_chip(ui, neo, &format!("NEO {}·{}·{}", neo[0], neo[1], neo[2]));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(6.0)).inner_margin(Margin::same(2.0)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 1.0;
                                    for (preset, lbl, w) in [
                                        (BoardViewPreset::Side, "Side", 34.0),
                                        (BoardViewPreset::Back, "Back", 36.0),
                                        (BoardViewPreset::Front, "Front", 38.0),
                                        (BoardViewPreset::Tilt, "3D", 28.0),
                                    ] {
                                        let act = self.xiao3d.view == preset;
                                        if ui.add(
                                            egui::Button::new(RichText::new(lbl).font(egui::FontId::monospace(9.2)).color(if act { Color32::WHITE } else { DIM }))
                                                .fill(if act { PANEL3 } else { Color32::TRANSPARENT })
                                                .stroke(Stroke::new(1.0_f32, if act { LINE_HI } else { Color32::TRANSPARENT }))
                                                .rounding(Rounding::same(4.0))
                                                .min_size(Vec2::new(w, 19.0)),
                                        ).clicked() {
                                            self.xiao3d.set_preset(preset);
                                        }
                                    }
                                });
                            });
                        });
                    });
                });

                // Build live pad visual state for 3D engine
                let owned = self.i2s_owned_pins();
                let sim_by: HashMap<&str, &PinSimRow> = self.pins_sim.iter().map(|p| (p.name.as_str(), p)).collect();
                let mk_vis = |name: &str| -> PadVisual {
                    let selected = self.selected_pin == name;
                    if name == "5V" { return PadVisual { selected, mode: 5, mv: 0, pill: None }; }
                    if name == "3V3" { return PadVisual { selected, mode: 6, mv: 0, pill: None }; }
                    if name == "GND" { return PadVisual { selected, mode: 7, mv: 0, pill: None }; }
                    if let Some(role) = owned.get(name).copied() {
                        return PadVisual { selected, mode: 4, mv: 0, pill: Some(PadPillKind::I2s(role)) };
                    }
                    if let Some(pc) = self.pin_ctrl.get(name) {
                        if pc.mode == 1 {
                            let pill = if pc.in_mv >= 0 { PadPillKind::Volts(pc.in_mv as u16) } else if pc.in_val { PadPillKind::Hi } else { PadPillKind::Lo };
                            return PadVisual { selected, mode: if pc.in_val { 1 } else { 2 }, mv: 0, pill: Some(pill) };
                        }
                        if pc.mode == 2 {
                            let pill = match pc.out_tab {
                                1 => PadPillKind::Pwm(pc.pwm.round() as u8),
                                2 => PadPillKind::Servo(pc.servo_deg.min(180) as u8),
                                _ => PadPillKind::Volts(pc.mv),
                            };
                            return PadVisual { selected, mode: 3, mv: pc.mv, pill: Some(pill) };
                        }
                    }
                    if let Some(sp) = sim_by.get(name) {
                        if let Some(ang) = sp.servo_angle {
                            return PadVisual { selected, mode: 3, mv: 0, pill: Some(PadPillKind::Servo(ang.round() as u8)) };
                        } else if sp.pwm > 0.0 {
                            return PadVisual { selected, mode: 0, mv: 0, pill: Some(PadPillKind::Pwm(sp.pwm.round() as u8)) };
                        } else if sp.level {
                            return PadVisual { selected, mode: 0, mv: 0, pill: Some(PadPillKind::Hi) };
                        }
                    }
                    PadVisual { selected, mode: 0, mv: 0, pill: None }
                };
                let mut left_vis = [PadVisual { selected: false, mode: 0, mv: 0, pill: None }; 7];
                let mut right_vis = [PadVisual { selected: false, mode: 0, mv: 0, pill: None }; 7];
                for i in 0..7 {
                    left_vis[i] = mk_vis(LEFT_PADS[i]);
                    right_vis[i] = mk_vis(RIGHT_PADS[i]);
                }

                // True solid-depth hardware-z-buffered 3D XIAO RP2040 stage!
                let stage_h = (ctx.screen_rect().height() * 0.28).clamp(224.0, 260.0);
                let actions = xiao3d::render_xiao_stage(ui, &mut self.xiao3d, stage_h, neo, rgb, left_vis, right_vis);
                for act in actions {
                    match act {
                        Xiao3dAction::ClickPad(name) => {
                            if data::pin_meta(&name).is_some() {
                                self.selected_pin = name;
                                self.right_tab = RightTab::Pins;
                            }
                        }
                        Xiao3dAction::ClickNeo => {
                            self.light_target_neo = true;
                            self.light_override = false;
                            self.sync_hsv_from_current();
                            self.right_tab = RightTab::Lights;
                        }
                        Xiao3dAction::ClickRgb => {
                            self.light_target_neo = false;
                            self.light_override = false;
                            self.sync_hsv_from_current();
                            self.right_tab = RightTab::Lights;
                        }
                    }
                }

                // Pin inspector strip (clean 2-row layout prevents crowding quick snippets)
                let sel_name = self.selected_pin.clone();
                let meta = data::pin_meta(&sel_name);
                Frame::none().fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE)).inner_margin(Margin::symmetric(10.0, 5.0)).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            let gpio = meta.map(|m| m.gpio).unwrap_or("");
                            ui.label(RichText::new(format!("{sel_name} · {gpio}")).font(theme::mono_bold(10.5)).color(ICE));
                            if let Some(m) = meta {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    for &(lbl, code) in m.snips.iter().rev() {
                                        if ui.small_button(lbl).clicked() {
                                            self.insert_snippet_inline(&format!("{code}\n"));
                                        }
                                    }
                                });
                            }
                        });
                        let caps = meta.map(|m| m.caps).unwrap_or("XIAO RP2040");
                        ui.label(RichText::new(caps).font(egui::FontId::monospace(9.2)).color(DIM));
                    });
                });

                // Inspector tabs bar with silky animated sliding ice underline!
                Frame::none().fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE)).inner_margin(Margin::symmetric(6.0, 2.0)).show(ui, |ui| {
                    let mut tab_rects = Vec::with_capacity(6);
                    let mut act_idx = 0usize;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (idx, (tab, lbl)) in [
                            (RightTab::Lights, "Lights"),
                            (RightTab::Pins, "Pins"),
                            (RightTab::I2s, "I2S"),
                            (RightTab::Memory, "Memory"),
                            (RightTab::Stats, "Stats"),
                            (RightTab::Sim, "Sim I/O"),
                        ].into_iter().enumerate() {
                            let act = self.right_tab == tab;
                            if act { act_idx = idx; }
                            let btn = ui.add(
                                egui::Button::new(RichText::new(lbl).font(egui::FontId::proportional(11.2)).color(if act { Color32::WHITE } else { DIM }))
                                    .fill(if act { Color32::from_rgb(20, 26, 36) } else { Color32::TRANSPARENT })
                                    .stroke(Stroke::NONE)
                                    .min_size(Vec2::new(56.0, 26.0)),
                            );
                            tab_rects.push(btn.rect);
                            if btn.clicked() {
                                self.right_tab = tab;
                            }
                        }
                    });
                    let target_r = tab_rects[act_idx];
                    let anim_x = ctx.animate_value_with_time(Id::new("tab_ul_x"), target_r.left() + 6.0, 0.16);
                    let anim_w = ctx.animate_value_with_time(Id::new("tab_ul_w"), (target_r.width() - 12.0).max(16.0), 0.16);
                    let y = target_r.bottom();
                    ui.painter().line_segment([Pos2::new(anim_x, y), Pos2::new(anim_x + anim_w, y)], Stroke::new(2.2_f32, ICE));
                });

                ScrollArea::vertical().id_salt("inspector_scroll").auto_shrink([false, false]).show(ui, |ui| {
                    Frame::none().inner_margin(Margin::symmetric(11.0, 9.0)).show(ui, |ui| {
                        match self.right_tab {
                            RightTab::Lights => self.draw_tab_lights(ui),
                            RightTab::Pins => self.draw_tab_pins(ui),
                            RightTab::I2s => self.draw_tab_i2s(ui),
                            RightTab::Memory => self.draw_tab_memory(ui),
                            RightTab::Stats => self.draw_tab_stats(ui),
                            RightTab::Sim => self.draw_tab_sim(ui),
                        }
                    });
                });
            });
    }

    fn draw_tab_lights(&mut self, ui: &mut Ui) {
        let rgb = self.current_rgb255();
        let neo = self.lights.neo_rgb;
        // Target segmented toggle with live color jewel dots
        Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(8.0)).inner_margin(Margin::same(3.0)).show(ui, |ui| {
            ui.columns(2, |cols| {
                let rgb_on = (rgb[0] as u16 + rgb[1] as u16 + rgb[2] as u16) > 5;
                let neo_on = (neo[0] as u16 + neo[1] as u16 + neo[2] as u16) > 5;
                let b1 = cols[0].add(
                    egui::Button::new("")
                        .fill(if !self.light_target_neo { PANEL3 } else { Color32::TRANSPARENT })
                        .stroke(Stroke::new(1.0_f32, if !self.light_target_neo { LINE_HI } else { Color32::TRANSPARENT }))
                        .min_size(Vec2::new(cols[0].available_width(), 27.0)),
                );
                let l1_txt = "Onboard RGB";
                let l1_col = if !self.light_target_neo { TEXT } else { DIM };
                let l1_font = egui::FontId::monospace(10.6);
                let l1_gal = cols[0].painter().layout_no_wrap(l1_txt.into(), l1_font.clone(), l1_col);
                let l1_tot = 12.0 + l1_gal.size().x;
                let d1 = Pos2::new(b1.rect.center().x - l1_tot * 0.5 + 4.0, b1.rect.center().y);
                if rgb_on { cols[0].painter().circle_filled(d1, 6.0, Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 70)); }
                cols[0].painter().circle_filled(d1, 3.6, if rgb_on { Color32::from_rgb(rgb[0], rgb[1], rgb[2]) } else { Color32::from_rgb(44, 52, 66) });
                cols[0].painter().text(Pos2::new(d1.x + 8.5, b1.rect.center().y), Align2::LEFT_CENTER, l1_txt, l1_font, l1_col);
                if b1.clicked() { self.light_target_neo = false; self.light_override = false; self.sync_hsv_from_current(); }

                let b2 = cols[1].add(
                    egui::Button::new("")
                        .fill(if self.light_target_neo { PANEL3 } else { Color32::TRANSPARENT })
                        .stroke(Stroke::new(1.0_f32, if self.light_target_neo { LINE_HI } else { Color32::TRANSPARENT }))
                        .min_size(Vec2::new(cols[1].available_width(), 27.0)),
                );
                let l2_txt = "Onboard NeoPixel";
                let l2_col = if self.light_target_neo { TEXT } else { DIM };
                let l2_font = egui::FontId::monospace(10.6);
                let l2_gal = cols[1].painter().layout_no_wrap(l2_txt.into(), l2_font.clone(), l2_col);
                let l2_tot = 12.0 + l2_gal.size().x;
                let d2 = Pos2::new(b2.rect.center().x - l2_tot * 0.5 + 4.0, b2.rect.center().y);
                if neo_on { cols[1].painter().circle_filled(d2, 6.0, Color32::from_rgba_unmultiplied(neo[0], neo[1], neo[2], 70)); }
                cols[1].painter().circle_filled(d2, 3.6, if neo_on { Color32::from_rgb(neo[0], neo[1], neo[2]) } else { Color32::from_rgb(44, 52, 66) });
                cols[1].painter().text(Pos2::new(d2.x + 8.5, b2.rect.center().y), Align2::LEFT_CENTER, l2_txt, l2_font, l2_col);
                if b2.clicked() { self.light_target_neo = true; self.light_override = false; self.sync_hsv_from_current(); }
            });
        });

        ui.add_space(7.0);
        // Skeuomorphic gradient sliders wrapped in recessed studio card
        let mut changed = false;
        let hue_stops: Vec<Color32> = (0..=12)
            .map(|i| {
                let [r, g, b] = theme::hsv_to_rgb(i as f32 * 30.0, 1.0, 1.0);
                Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
            })
            .collect();
        let [hr, hg, hb] = theme::hsv_to_rgb(self.light_hue, 1.0, 1.0);
        let pure_hue = Color32::from_rgb((hr * 255.0) as u8, (hg * 255.0) as u8, (hb * 255.0) as u8);
        let sat_stops = vec![Color32::from_rgb(200, 204, 210), pure_hue];
        let [sr, sg, sb] = theme::hsv_to_rgb(self.light_hue, self.light_sat / 100.0, 1.0);
        let light_stops = vec![Color32::from_rgb(12, 14, 18), Color32::from_rgb((sr * 255.0) as u8, (sg * 255.0) as u8, (sb * 255.0) as u8)];
        let hue_lbl = format!("{}°", self.light_hue.round() as i32);
        let sat_lbl = format!("{}%", self.light_sat.round() as i32);
        let lit_lbl = format!("{}%", self.light_bright.round() as i32);
        Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(9.0)).inner_margin(Margin::symmetric(10.0, 8.0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0;
            if gradient_slider(ui, "Hue", &mut self.light_hue, 0.0..=359.0, &hue_lbl, &hue_stops, pure_hue) {
                changed = true;
            }
            if gradient_slider(ui, "Sat", &mut self.light_sat, 0.0..=100.0, &sat_lbl, &sat_stops, Color32::from_rgb((sr * 255.0) as u8, (sg * 255.0) as u8, (sb * 255.0) as u8)) {
                changed = true;
            }
            let [lr, lg, lb] = theme::hsv_to_rgb(self.light_hue, self.light_sat / 100.0, self.light_bright / 100.0);
            if gradient_slider(ui, "Light", &mut self.light_bright, 0.0..=100.0, &lit_lbl, &light_stops, Color32::from_rgb((lr * 255.0) as u8, (lg * 255.0) as u8, (lb * 255.0) as u8)) {
                changed = true;
            }
        });
        if changed {
            self.queue_light_apply();
        }

        ui.add_space(7.0);
        // Full-width balanced 4x2 jewel swatch grid with active ring
        for row in 0..2 {
            ui.columns(4, |cols| {
                for k in 0..4 {
                    let c = &NPXLM_COLORS[row * 4 + k];
                    let col = Color32::from_rgb(c.rgb[0], c.rgb[1], c.rgb[2]);
                    let selected = (self.light_hue - c.hue).abs() < 4.0 && (self.light_sat - c.sat).abs() < 8.0 && (self.light_bright - c.bright).abs() < 8.0;
                    let resp = cols[k].add(
                        egui::Button::new(RichText::new(format!("   {}", c.name)).font(egui::FontId::monospace(10.0)).color(if selected { Color32::WHITE } else { TEXT }))
                            .fill(if selected { PANEL3 } else { PANEL2 })
                            .stroke(Stroke::new(1.0_f32, if selected { col.linear_multiply(0.85) } else { LINE }))
                            .rounding(Rounding::same(6.0))
                            .min_size(Vec2::new(cols[k].available_width(), 26.0)),
                    );
                    let dot_p = resp.rect.left_center() + Vec2::new(13.0, 0.0);
                    if selected {
                        cols[k].painter().circle_filled(dot_p, 6.2, col.linear_multiply(0.35));
                    }
                    cols[k].painter().circle_filled(dot_p, 3.9, col);
                    if resp.clicked() {
                        self.light_hue = c.hue;
                        self.light_sat = c.sat;
                        self.light_bright = c.bright;
                        self.queue_light_apply();
                    }
                }
            });
            if row == 0 {
                ui.add_space(4.0);
            }
        }

        ui.add_space(6.0);
        let [rf, gf, bf] = theme::hsv_to_rgb(self.light_hue, self.light_sat / 100.0, self.light_bright / 100.0);
        let cur = if self.light_override {
            [(rf * 255.0).round() as u8, (gf * 255.0).round() as u8, (bf * 255.0).round() as u8]
        } else {
            self.current_target_rgb255()
        };
        let orb_col = Color32::from_rgb(cur[0], cur[1], cur[2]);
        Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(8.0)).inner_margin(Margin::symmetric(9.0, 6.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (orb_r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                if cur[0] as u16 + cur[1] as u16 + cur[2] as u16 > 5 {
                    ui.painter().circle_filled(orb_r.center(), 11.0, Color32::from_rgba_unmultiplied(cur[0], cur[1], cur[2], 70));
                }
                ui.painter().circle_filled(orb_r.center(), 8.5, orb_col);
                ui.painter().circle_stroke(orb_r.center(), 8.5, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 65)));
                let target_lbl = if self.light_target_neo { "NeoPixel" } else { "RGB" };
                ui.label(RichText::new(format!("{target_lbl} · #{:02X}{:02X}{:02X} · {},{},{}", cur[0], cur[1], cur[2], cur[0], cur[1], cur[2])).font(egui::FontId::monospace(10.5)).color(TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Off").clicked() {
                        self.light_bright = 0.0;
                        self.queue_light_apply();
                    }
                    if ui.small_button("Insert").clicked() {
                        let snippet = if self.light_target_neo {
                            format!("neo({}, {}, {})\n", cur[0], cur[1], cur[2])
                        } else {
                            format!("rgb({}, {}, {})\n", (cur[0] as f32 / 2.55).round() as u8, (cur[1] as f32 / 2.55).round() as u8, (cur[2] as f32 / 2.55).round() as u8)
                        };
                        self.insert_snippet_inline(&snippet);
                        self.toast(format!("Inserted {}", snippet.trim()), LogKind::Ok, 1600);
                    }
                });
            });
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.light_live_status).font(egui::FontId::monospace(10.0)).color(if self.light_live_on { SAGE } else { DIM }));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Follow program").clicked() { self.resume_board(); }
                if ui.small_button("Info").clicked() { self.send_info(); }
            });
        });
    }

    fn draw_tab_pins(&mut self, ui: &mut Ui) {
        let sel = if PIN_ORDER.contains(&self.selected_pin.as_str()) { self.selected_pin.clone() } else { "D0".to_string() };
        let rl_hit = self.rl_until.map(|t| Instant::now() < t).unwrap_or(false);
        Frame::none()
            .fill(if rl_hit { Color32::from_rgba_premultiplied(64, 42, 10, 190) } else { Color32::from_rgb(10, 13, 18) })
            .stroke(Stroke::new(1.0_f32, if rl_hit { AMBER } else { LINE }))
            .rounding(Rounding::same(6.0))
            .inner_margin(Margin::symmetric(8.0, 4.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("RATE GUARD").font(theme::mono_bold(9.5)).color(if rl_hit { GOLD } else { DIM }));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let msg = if rl_hit { self.rl_msg.as_str() } else { "Limit: 100 ms/pin · max 8 cmds/s" };
                        ui.label(RichText::new(msg).font(egui::FontId::monospace(9.5)).color(if rl_hit { GOLD } else { DIM }));
                    });
                });
            });
        ui.add_space(6.0);

        let owned = self.i2s_owned_pins();
        let i2s_role = owned.get(sel.as_str()).copied();
        let pc = self.pin_ctrl.get(&sel).cloned().unwrap_or_else(PinCtrlState::new);
        let gpio = data::pin_meta(&sel).map(|m| m.gpio).unwrap_or("");
        let is_adc = data::is_adc_pin(&sel);

        let mut req_mode: Option<(u8, Option<u16>)> = None;
        let mut req_servo: Option<u16> = None;
        let mut req_servo_live: Option<(u16, bool)> = None;
        let mut req_clear_servo = false;
        let mut req_all_off = false;

        Frame::none().fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE_HI)).rounding(Rounding::same(9.0)).inner_margin(Margin::same(9.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{sel} · {gpio}")).font(theme::mono_bold(11.5)).color(TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("All Off").clicked() { req_all_off = true; }
                });
            });
            if sel == "D6" || sel == "D7" {
                let (u, l) = if sel == "D6" { ("TX", "LEDG") } else { ("RX", "LEDR") };
                ui.label(RichText::new(format!("Note: {sel} is UART0 {u} & shares PWM slice 0 with onboard {l}.")).font(egui::FontId::monospace(9.5)).color(AMBER));
            }
            ui.add_space(4.0);
            ui.columns(3, |cols| {
                let off_en = i2s_role.is_none();
                let in_en = i2s_role.is_none() && pc.mode != 2;
                let out_en = i2s_role.is_none() && pc.mode != 1;
                if cols[0].add_enabled(off_en, egui::Button::new(RichText::new("Off / Hi-Z").font(theme::mono_bold(10.0)).color(if pc.mode == 0 { TEXT } else { DIM })).fill(if pc.mode == 0 { PANEL3 } else { BG }).min_size(Vec2::new(cols[0].available_width(), 24.0))).clicked() {
                    req_mode = Some((0, None));
                }
                if cols[1].add_enabled(in_en, egui::Button::new(RichText::new("Input").font(theme::mono_bold(10.0)).color(if pc.mode == 1 { EMERALD } else { DIM })).fill(if pc.mode == 1 { Color32::from_rgb(12, 48, 38) } else { BG }).min_size(Vec2::new(cols[1].available_width(), 24.0))).clicked() {
                    req_mode = Some((1, None));
                }
                if cols[2].add_enabled(out_en, egui::Button::new(RichText::new("Output").font(theme::mono_bold(10.0)).color(if pc.mode == 2 { GOLD } else { DIM })).fill(if pc.mode == 2 { Color32::from_rgb(64, 46, 14) } else { BG }).min_size(Vec2::new(cols[2].available_width(), 24.0))).clicked() {
                    if pc.out_tab == 2 {
                        req_servo = Some(pc.servo_deg);
                    } else {
                        req_mode = Some((2, Some(pc.mv)));
                    }
                }
            });

            if let Some(role) = i2s_role {
                ui.label(RichText::new(format!("Locked by I2S ({role}). Stop I2S to change Input/Output.")).font(egui::FontId::monospace(9.5)).color(CORAL));
            } else if pc.mode == 2 {
                // Output sub-tabs: Voltage, PWM duty, and 50 Hz Servo angle
                let mut out_tab = self.pin_ctrl.get(&sel).map(|c| c.out_tab).unwrap_or(0);
                Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(7.0)).inner_margin(Margin::same(2.0)).show(ui, |ui| {
                    ui.columns(3, |cols| {
                        for (idx, lbl, acc) in [(0u8, "Voltage", GOLD), (1u8, "PWM", GOLD), (2u8, "Servo", ICE)] {
                            let act = out_tab == idx;
                            let btn = cols[idx as usize].add(
                                egui::Button::new(RichText::new(lbl).font(theme::mono_bold(10.0)).color(if act { acc } else { DIM }))
                                    .fill(if act { if idx == 2 { Color32::from_rgb(18, 34, 52) } else { Color32::from_rgb(40, 32, 14) } } else { Color32::TRANSPARENT })
                                    .stroke(Stroke::new(1.0_f32, if act { acc.linear_multiply(0.75) } else { Color32::TRANSPARENT }))
                                    .min_size(Vec2::new(cols[idx as usize].available_width(), 23.0)),
                            );
                            if btn.clicked() && !act {
                                out_tab = idx;
                                if idx == 2 {
                                    req_servo = Some(pc.servo_deg);
                                } else {
                                    req_clear_servo = true;
                                }
                            }
                        }
                    });
                });
                if let Some(e) = self.pin_ctrl.get_mut(&sel) {
                    e.out_tab = out_tab;
                }
                ui.add_space(3.0);
                if out_tab == 2 {
                    let pulse_us = pc.servo_us();
                    ui.label(RichText::new(format!("Servo 50 Hz live on {sel} ({}° · {pulse_us} us). Input locked.", pc.servo_deg)).font(egui::FontId::monospace(9.2)).color(ICE));
                    draw_servo_gauge(ui, pc.servo_deg as f32);
                    let mut deg_f = pc.servo_deg as f32;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Angle").font(egui::FontId::monospace(10.2)).color(DIM));
                        let resp = styled_track_slider(ui, &mut deg_f, 0.0..=180.0, 1.0, ICE);
                        ui.label(RichText::new(format!("{:.0}°", deg_f)).font(theme::mono_bold(10.6)).color(ICE));
                        let deg_u = deg_f.round() as u16;
                        if resp.changed() {
                            if let Some(e) = self.pin_ctrl.get_mut(&sel) {
                                e.set_servo(deg_u);
                                e.push_hist(deg_u as f32 / 180.0);
                            }
                            req_servo_live = Some((deg_u, resp.clicked()));
                        } else if resp.drag_stopped() {
                            req_servo_live = Some((deg_u, true));
                        }
                    });
                    ui.horizontal(|ui| {
                        let pin_matches = self.servo_live_pin.as_deref() == Some(sel.as_str());
                        let is_live = pin_matches && self.servo_live_on && self.has_cdc();
                        let is_busy = (self.servo_pending.as_ref().map(|(p, _)| p.as_str()) == Some(sel.as_str()))
                            || (pin_matches && self.servo_in_flight);
                        let dot_col = if is_live {
                            EMERALD
                        } else if is_busy {
                            GOLD
                        } else {
                            DIM
                        };
                        let status_text = if pin_matches {
                            self.servo_live_status.clone()
                        } else if self.has_cdc() {
                            format!("Ready · drag bar to stream {sel} live")
                        } else {
                            format!("Live preview · {sel} {}° ({pulse_us} us)", pc.servo_deg)
                        };
                        let (dr, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                        ui.painter().circle_filled(dr.center(), 3.2, dot_col);
                        ui.label(RichText::new(status_text).font(egui::FontId::monospace(9.0)).color(if is_live { SAGE } else { DIM }));
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for d in [0u16, 45, 90, 135, 180] {
                            let active = pc.servo_deg == d;
                            if ui.add(egui::Button::new(RichText::new(format!("{d}°")).font(egui::FontId::monospace(9.4)).color(if active { Color32::WHITE } else { DIM })).fill(if active { Color32::from_rgb(22, 46, 72) } else { BG })).clicked() {
                                req_servo = Some(d);
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Button::new(RichText::new("Detach").font(theme::mono_bold(9.4)).color(CORAL)).fill(CORAL_BG).stroke(Stroke::new(0.8_f32, CORAL.linear_multiply(0.5)))).clicked() {
                                req_mode = Some((0, None));
                            }
                        });
                    });
                    ui.columns(2, |cols| {
                        info_box(&mut cols[0], "SERVO ANGLE", &format!("{}°", pc.servo_deg), ICE);
                        info_box(&mut cols[1], "PULSE · 50 Hz", &format!("{pulse_us} us / 20 ms"), TEXT);
                    });
                } else if out_tab == 1 {
                    ui.label(RichText::new(format!("Output active ({:.2} V). Input reading is locked — click Off first.", pc.mv as f32 / 1000.0)).font(egui::FontId::monospace(9.5)).color(CORAL));
                    let mut pct_f = pc.pwm;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Duty").font(egui::FontId::monospace(10.5)).color(DIM));
                        let resp = styled_track_slider(ui, &mut pct_f, 0.0..=100.0, 1.0, GOLD);
                        ui.label(RichText::new(format!("{:.0}%", pct_f)).font(theme::mono_bold(10.8)).color(GOLD));
                        if resp.changed() {
                            if let Some(e) = self.pin_ctrl.get_mut(&sel) { e.set_pwm(pct_f); }
                        }
                        if resp.drag_stopped() || resp.clicked() {
                            req_mode = Some((2, Some((pct_f * 33.0).round() as u16)));
                        }
                    });
                    ui.horizontal(|ui| {
                        for v in [0u8, 10, 25, 50, 75, 100] {
                            if ui.small_button(format!("{v}%")).clicked() {
                                req_mode = Some((2, Some(v as u16 * 33)));
                            }
                        }
                    });
                    ui.columns(2, |cols| {
                        info_box(&mut cols[0], "PWM DUTY", &format!("{:.0}%", pc.pwm), GOLD);
                        info_box(&mut cols[1], "PWM OUTPUT · 1 kHz", &format!("{:.2} V · {} mV", pc.mv as f32 / 1000.0, pc.mv), TEXT);
                    });
                } else {
                    ui.label(RichText::new(format!("Output active ({:.2} V). Input reading is locked — click Off first.", pc.mv as f32 / 1000.0)).font(egui::FontId::monospace(9.5)).color(CORAL));
                    let mut mv_f = pc.mv as f32;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Volts").font(egui::FontId::monospace(10.5)).color(DIM));
                        let resp = styled_track_slider(ui, &mut mv_f, 0.0..=3300.0, 50.0, GOLD);
                        ui.label(RichText::new(format!("{:.2} V", mv_f / 1000.0)).font(theme::mono_bold(10.8)).color(GOLD));
                        if resp.changed() {
                            if let Some(e) = self.pin_ctrl.get_mut(&sel) { e.set_mv(mv_f.round() as u16); }
                        }
                        if resp.drag_stopped() || resp.clicked() {
                            req_mode = Some((2, Some(mv_f.round() as u16)));
                        }
                    });
                    ui.horizontal(|ui| {
                        for v in [0u16, 500, 1000, 1650, 2500, 3300] {
                            let lbl = if v == 1650 { "1.65V".into() } else { format!("{:.1}V", v as f32 / 1000.0) };
                            if ui.small_button(lbl).clicked() { req_mode = Some((2, Some(v))); }
                        }
                    });
                    ui.columns(2, |cols| {
                        let duty = (pc.mv as f32 * 100.0 / 3300.0).round() as u32;
                        let method = if pc.mv == 0 || pc.mv >= 3300 { "Digital drive".into() } else { format!("PWM ~{duty}% @ 1 kHz") };
                        info_box(&mut cols[0], "OUTPUT TARGET", &format!("{} mV", pc.mv), GOLD);
                        info_box(&mut cols[1], "DRIVE METHOD", &method, TEXT);
                    });
                }
            } else if pc.mode == 1 {
                ui.label(RichText::new("Input active — Output/Servo is locked. Click Off first.").font(egui::FontId::monospace(9.5)).color(EMERALD));
                ui.columns(2, |cols| {
                    let d_txt = if pc.in_val { "HIGH (1)" } else { "LOW (0)" };
                    let v_txt = if pc.in_mv >= 0 { format!("{:.2} V ({} mV)", pc.in_mv as f32 / 1000.0, pc.in_mv) } else { "Digital only".into() };
                    info_box(&mut cols[0], "DIGITAL LOGIC", d_txt, if pc.in_val { EMERALD } else { DIM });
                    info_box(&mut cols[1], if is_adc { "ANALOG POWER IN" } else { "ADC PIN?" }, &v_txt, GOLD);
                });
                draw_sparkline(ui, &pc.hist, EMERALD, 30.0);
            } else {
                ui.label(RichText::new("Select Input to read data/voltage, or Output for 0–3.30 V, PWM%, or 50 Hz Servo.").font(egui::FontId::monospace(9.5)).color(MUTE));
            }
        });

        if req_all_off { self.release_all_pins(); }
        if req_clear_servo { self.clear_servo_state(&sel); }
        if let Some(deg) = req_servo {
            self.set_servo_angle(&sel, deg);
        } else if let Some((deg, log_sim)) = req_servo_live {
            self.queue_servo_live(&sel, deg, log_sim);
            self.flush_servo_live();
        } else if let Some((m, mv)) = req_mode {
            self.set_pin_mode(&sel, m, mv);
        }

        ui.add_space(4.0);
        Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(8.0)).inner_margin(Margin::symmetric(10.0, 6.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("pins_tbl").striped(true).spacing(Vec2::new(28.0, 2.0)).show(ui, |ui| {
                for h in ["PIN", "GPIO", "MODE", "VALUE"] {
                    ui.label(RichText::new(h).font(theme::mono_bold(9.0)).color(MUTE));
                }
                ui.end_row();
                let owned = self.i2s_owned_pins();
                let sim_by: HashMap<&str, &PinSimRow> = self.pins_sim.iter().map(|p| (p.name.as_str(), p)).collect();
                for &name in PIN_ORDER {
                    let c = self.pin_ctrl.get(name);
                    let sp = sim_by.get(name).copied();
                    let ir = owned.get(name).copied();
                    let gpio = data::pin_meta(name).map(|m| m.gpio).unwrap_or("");
                    let dir = if let Some(r) = ir { format!("I2S · {r}") }
                        else if c.map(|x| x.mode == 1).unwrap_or(false) { "IN (LIVE)".into() }
                        else if let Some(x) = c.filter(|x| x.mode == 2) {
                            match x.out_tab { 1 => "OUT · PWM".into(), 2 => "OUT · SERVO".into(), _ => "OUT (LIVE)".into() }
                        }
                        else { sp.map(|x| x.dir.clone()).unwrap_or_else(|| "HI-Z".into()) };
                    let val = if ir.is_some() { "LOCK".into() }
                        else if let Some(x) = c.filter(|x| x.mode == 1) { if x.in_mv >= 0 { format!("{:.2}V", x.in_mv as f32 / 1000.0) } else if x.in_val { "HIGH".into() } else { "LOW".into() } }
                        else if let Some(x) = c.filter(|x| x.mode == 2) {
                            match x.out_tab { 1 => format!("{:.0}% PWM", x.pwm), 2 => format!("{}°", x.servo_deg), _ => format!("{:.2}V", x.mv as f32 / 1000.0) }
                        }
                        else { sp.map(|x| x.value.clone()).unwrap_or_else(|| "—".into()) };
                    let is_sel = self.selected_pin == name;
                    let on = ir.is_some() || c.map(|x| x.mode != 0).unwrap_or(false);
                    if ui.selectable_label(is_sel, RichText::new(name).font(egui::FontId::monospace(10.0)).color(if on { ICE } else { DIM })).clicked() {
                        self.selected_pin = name.to_string();
                    }
                    ui.label(RichText::new(gpio).font(egui::FontId::monospace(9.6)).color(MUTE));
                    let dir_col = if ir.is_some() { VIOLET }
                        else if c.map(|x| x.mode == 1).unwrap_or(false) { EMERALD }
                        else if c.map(|x| x.mode == 2 && x.out_tab == 2).unwrap_or(false) { ICE }
                        else if c.map(|x| x.mode == 2).unwrap_or(false) { GOLD }
                        else if sp.and_then(|x| x.servo_angle).is_some() { ICE }
                        else { DIM };
                    Frame::none().fill(dir_col.linear_multiply(0.14)).stroke(Stroke::new(0.8_f32, dir_col.linear_multiply(0.35))).rounding(Rounding::same(4.0)).inner_margin(Margin::symmetric(5.0, 0.5)).show(ui, |ui| {
                        ui.label(RichText::new(dir).font(theme::mono_bold(8.6)).color(dir_col));
                    });
                    ui.label(RichText::new(val).font(egui::FontId::monospace(9.6)).color(if on { GOLD } else { DIM }));
                    ui.end_row();
                }
            });
        });
    }

    fn draw_tab_i2s(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let col = if self.i2s.active { VIOLET } else { MUTE };
            let txt = if self.i2s.active { "PIO1 I2S TX ACTIVE" } else { "PIO1 I2S IDLE" };
            let (dr, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            if self.i2s.active {
                ui.painter().circle_filled(dr.center(), 6.0, col.linear_multiply(0.35));
            }
            ui.painter().circle_filled(dr.center(), 3.6, col);
            ui.label(RichText::new(txt).font(theme::mono_bold(10.2)).color(col));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let lbl = if self.i2s.active { "Stop I2S" } else { "Start Tone" };
                let fill = if self.i2s.active { CORAL_BG } else { Color32::from_rgb(226, 234, 246) };
                let fg = if self.i2s.active { CORAL } else { BG };
                if ui.add(egui::Button::new(RichText::new(lbl).font(theme::mono_bold(10.8)).color(fg)).fill(fill).min_size(Vec2::new(82.0, 26.0))).clicked() {
                    self.toggle_i2s(!self.i2s.active);
                }
            });
        });

        ui.add_space(5.0);
        // Live waveform scope with subtle oscilloscope graticule
        let (wr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.0), Sense::hover());
        let wp = ui.painter_at(wr);
        wp.rect_filled(wr, Rounding::same(7.0), Color32::from_rgb(7, 10, 15));
        for k in 1..6 {
            let x = wr.left() + wr.width() * (k as f32 / 6.0);
            wp.line_segment([Pos2::new(x, wr.top() + 3.0), Pos2::new(x, wr.bottom() - 3.0)], Stroke::new(0.7_f32, Color32::from_rgba_unmultiplied(147, 197, 253, 18)));
        }
        for fy in [0.22_f32, 0.78] {
            let y = wr.top() + wr.height() * fy;
            wp.line_segment([Pos2::new(wr.left() + 4.0, y), Pos2::new(wr.right() - 4.0, y)], Stroke::new(0.6_f32, Color32::from_rgba_unmultiplied(147, 197, 253, 12)));
        }
        wp.line_segment([Pos2::new(wr.left() + 4.0, wr.center().y), Pos2::new(wr.right() - 4.0, wr.center().y)], Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(147, 197, 253, 34)));
        wp.rect_stroke(wr, Rounding::same(7.0), Stroke::new(1.0_f32, LINE));
        let cycles = (self.i2s.freq as f32 / 220.0).clamp(1.5, 6.0);
        let phase = if self.i2s.active { ui.input(|i| i.time) as f32 * 3.8 } else { 0.0 };
        let pts: Vec<Pos2> = (0..=96)
            .map(|i| {
                let t = (i as f32 / 96.0) * cycles + phase;
                let f = t - t.floor();
                let y = match self.i2s.wave {
                    "square" => if f < 0.5 { -1.0 } else { 1.0 },
                    "saw" => 2.0 * f - 1.0,
                    _ => (t * std::f32::consts::TAU).sin(),
                };
                Pos2::new(wr.left() + (i as f32 / 96.0) * wr.width(), wr.center().y - y * wr.height() * 0.36)
            })
            .collect();
        let wcol = if self.i2s.active { VIOLET } else { Color32::from_rgb(104, 122, 148) };
        if self.i2s.active {
            wp.add(egui::Shape::line(pts.clone(), Stroke::new(4.5_f32, wcol.linear_multiply(0.28))));
        }
        wp.add(egui::Shape::line(pts, Stroke::new(2.0_f32, wcol)));

        ui.add_space(6.0);
        Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(8.0)).inner_margin(Margin::symmetric(10.0, 8.0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.add_sized([42.0, 20.0], egui::Label::new(RichText::new("Pins").font(egui::FontId::monospace(10.2)).color(DIM)));
                ui.add_enabled_ui(!self.i2s.active, |ui| {
                    let cur_p = &I2S_PRESETS[self.i2s.preset];
                    egui::ComboBox::from_id_salt("i2s_preset")
                        .selected_text(format!("{} ({})", cur_p.label, cur_p.gpios))
                        .width((ui.available_width() - 4.0).max(160.0))
                        .show_ui(ui, |ui| {
                            for p in I2S_PRESETS {
                                ui.selectable_value(&mut self.i2s.preset, p.id, format!("{} ({})", p.label, p.gpios));
                            }
                        });
                });
            });
            ui.horizontal(|ui| {
                ui.add_sized([42.0, 20.0], egui::Label::new(RichText::new("Wave").font(egui::FontId::monospace(10.2)).color(DIM)));
                egui::ComboBox::from_id_salt("i2s_wave")
                    .selected_text(self.i2s.wave)
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.i2s.wave, "sine", "Sine (clean tone)");
                        ui.selectable_value(&mut self.i2s.wave, "square", "Square (beeper)");
                        ui.selectable_value(&mut self.i2s.wave, "saw", "Sawtooth (synth)");
                    });
                ui.add_space(6.0);
                ui.label(RichText::new("Rate").font(egui::FontId::monospace(10.0)).color(DIM));
                egui::ComboBox::from_id_salt("i2s_rate")
                    .selected_text(format_rate_khz(self.i2s.rate))
                    .width(86.0)
                    .show_ui(ui, |ui| {
                        for rt in [16000u32, 22050, 44100, 48000] {
                            ui.selectable_value(&mut self.i2s.rate, rt, format_rate_khz(rt));
                        }
                    });
            });
            let mut f = self.i2s.freq as f32;
            let f_stops = [Color32::from_rgb(38, 48, 66), VIOLET];
            let f_lbl = format!("{} Hz", self.i2s.freq);
            if gradient_slider(ui, "Freq", &mut f, 110.0..=2000.0, &f_lbl, &f_stops, VIOLET) {
                self.i2s.freq = (f / 10.0).round() as u32 * 10;
            }
            let mut v = self.i2s.vol as f32;
            let v_stops = [Color32::from_rgb(38, 48, 66), ICE];
            let v_lbl = format!("{}%", self.i2s.vol);
            if gradient_slider(ui, "Vol", &mut v, 0.0..=100.0, &v_lbl, &v_stops, ICE) {
                self.i2s.vol = v.round() as u32;
            }
        });

        let p = &I2S_PRESETS[self.i2s.preset];
        Frame::none().fill(Color32::from_rgb(10, 13, 18)).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(6.0)).inner_margin(Margin::same(7.0)).show(ui, |ui| {
            ui.label(RichText::new("MAX98357A / PCM5102A Wiring (3.3 V logic):").font(theme::mono_bold(9.5)).color(TEXT));
            ui.label(RichText::new(format!("BCLK -> {} · LRCLK -> {} · DIN -> {} · GND -> GND", p.bclk, p.lrclk, p.dout)).font(egui::FontId::monospace(9.5)).color(ICE));
            ui.label(RichText::new("Uses PIO1 SM0 (zero conflict with NeoPixel on PIO0). Rate limit: 150 ms.").font(egui::FontId::monospace(9.2)).color(DIM));
        });
    }

    fn draw_tab_memory(&mut self, ui: &mut Ui) {
        let Some(m) = &self.memory else {
            ui.label(RichText::new("Run Simulate to inspect SRAM & Flash layout.").color(DIM));
            return;
        };
        ui.columns(2, |cols| {
            meter_card(&mut cols[0], "SRAM", &format!("{:.1} / {} KB", m.ram_used_kb, m.ram_total_kb as u32), m.ram_used_kb / m.ram_total_kb, ICE);
            meter_card(&mut cols[1], "Flash", &format!("{:.1} KB / 2 MB", m.flash_used_kb), m.flash_used_kb / m.flash_total_kb, TEXT);
        });
        ui.add_space(7.0);
        Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(8.0)).inner_margin(Margin::symmetric(10.0, 8.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("mem_tbl").striped(true).spacing(Vec2::new(18.0, 5.0)).show(ui, |ui| {
                for h in ["REGION", "RANGE", "USED"] {
                    ui.label(RichText::new(h).font(theme::mono_bold(9.0)).color(MUTE));
                }
                ui.end_row();
                for row in &m.rows {
                    let c = match row.accent { 1 => ICE, 2 => AMBER, _ => DIM };
                    ui.label(RichText::new(&row.region).font(egui::FontId::monospace(10.2)).color(c));
                    ui.label(RichText::new(&row.range).font(egui::FontId::monospace(9.5)).color(MUTE));
                    ui.label(RichText::new(&row.used).font(egui::FontId::monospace(9.8)).color(TEXT));
                    ui.end_row();
                }
            });
        });
    }

    fn draw_tab_stats(&mut self, ui: &mut Ui) {
        let Some(s) = &self.stats else {
            ui.label(RichText::new("Run Simulate to view function budget & bytecode stats.").color(DIM));
            return;
        };
        let frac = s.total_functions as f32 / s.budget.max(1) as f32;
        meter_card(ui, "Function Budget", &format!("{} / {}", s.total_functions, s.budget), frac, if frac > 0.85 { AMBER } else { ICE });
        ui.add_space(6.0);
        ui.columns(2, |cols| {
            info_box(&mut cols[0], "BUILT-IN API", &s.api_functions.to_string(), TEXT);
            info_box(&mut cols[1], "FOG CRAFTS", &s.fog_functions_used.to_string(), TEXT);
        });
        ui.columns(2, |cols| {
            info_box(&mut cols[0], "USER CRAFTS", &s.program_crafts.to_string(), TEXT);
            info_box(&mut cols[1], "ENTRY BLOCKS", &s.entries.to_string(), TEXT);
        });
        ui.columns(2, |cols| {
            info_box(&mut cols[0], "VM FUNCTIONS", &s.vm_functions.to_string(), TEXT);
            info_box(&mut cols[1], "GLOBALS", &format!("{} / 48", s.globals), TEXT);
        });
        ui.columns(2, |cols| {
            info_box(&mut cols[0], "CODE BYTES", &format!("{} B", s.code_bytes), TEXT);
            info_box(&mut cols[1], "STRING DATA", &format!("{} / 768 B", s.data_bytes), TEXT);
        });
        if !s.uses.is_empty() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for u in &s.uses {
                    Frame::none().fill(Color32::from_rgba_unmultiplied(147, 197, 253, 20)).stroke(Stroke::new(1.0_f32, ICE.linear_multiply(0.4))).rounding(Rounding::same(4.0)).inner_margin(Margin::symmetric(6.0, 2.0)).show(ui, |ui| {
                        ui.label(RichText::new(format!("use {u}")).font(egui::FontId::monospace(9.8)).color(ICE));
                    });
                }
            });
        }
    }

    fn draw_tab_sim(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("ANALOG INPUTS (12-BIT ADC · 0..4095)").font(theme::mono_bold(9.2)).color(MUTE));
        ui.add_space(2.0);
        Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(8.0)).inner_margin(Margin::symmetric(10.0, 7.0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            let adc_stops = [Color32::from_rgb(30, 38, 52), ICE];
            for i in 0..4 {
                let mut v = self.sim.adc[i] as f32;
                let mv = (v * 3300.0 / 4095.0).round() as u32;
                let lbl = format!("D{i}");
                let val_txt = format!("{mv}mV");
                if gradient_slider(ui, &lbl, &mut v, 0.0..=4095.0, &val_txt, &adc_stops, ICE) {
                    self.sim.adc[i] = v.round() as u16;
                }
            }
        });
        ui.add_space(7.0);
        ui.label(RichText::new("DIGITAL INPUTS (read / grab)").font(theme::mono_bold(9.2)).color(MUTE));
        ui.add_space(2.0);
        for row in 0..2 {
            ui.columns(3, |cols| {
                for k in 0..3 {
                    let i = row * 3 + k;
                    let high = self.sim.inputs[i];
                    let lbl = format!("D{i} · {}", if high { "HIGH" } else { "LOW" });
                    let fill = if high { Color32::from_rgb(16, 48, 34) } else { BG };
                    let stroke = if high { EMERALD.linear_multiply(0.55) } else { LINE };
                    let fg = if high { SAGE } else { DIM };
                    if cols[k].add(egui::Button::new(RichText::new(lbl).font(theme::mono_bold(9.8)).color(fg)).fill(fill).stroke(Stroke::new(1.0_f32, stroke)).rounding(Rounding::same(6.0)).min_size(Vec2::new(cols[k].available_width(), 24.0))).clicked() {
                        self.sim.inputs[i] = !high;
                    }
                }
            });
            if row == 0 { ui.add_space(3.0); }
        }
        ui.add_space(7.0);
        Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(8.0)).inner_margin(Margin::symmetric(10.0, 7.0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            let t_stops = [ICE, AMBER, CORAL];
            let die_lbl = format!("{:.1}°", self.sim.temp);
            gradient_slider(ui, "Die", &mut self.sim.temp, 0.0..=75.0, &die_lbl, &t_stops, AMBER);
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.sim.mcp9808_enabled, RichText::new("MCP9808 (0x18)").font(egui::FontId::monospace(9.8)).color(DIM));
                let mut mt = self.sim.mcp9808_temp;
                let mt_lbl = format!("{:.1}°", mt);
                if gradient_slider(ui, "", &mut mt, -20.0..=80.0, &mt_lbl, &t_stops, EMERALD) {
                    self.sim.mcp9808_temp = mt;
                }
            });
        });
        ui.add_space(7.0);
        ui.horizontal(|ui| {
            Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE_HI)).rounding(Rounding::same(6.0)).inner_margin(Margin::symmetric(8.0, 4.0)).show(ui, |ui| {
                ui.add(TextEdit::singleline(&mut self.sim.uart).hint_text("Queued UART RX bytes...").desired_width((ui.available_width() - 102.0).max(120.0)).font(egui::FontId::monospace(10.2)).frame(false));
            });
            if ui.add(egui::Button::new(RichText::new("Apply & Run").font(theme::mono_bold(10.0)).color(Color32::WHITE)).fill(Color32::from_rgb(28, 44, 68)).stroke(Stroke::new(1.0_f32, ICE.linear_multiply(0.55))).min_size(Vec2::new(88.0, 25.0))).clicked() {
                self.run_sim(true);
            }
        });
    }

    // ------------------------------------------------------------------ Center Editor Pane
    fn draw_editor(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(Frame::none().fill(BG))
            .show(ctx, |ui| {
                // Elevated editor tab bar with top ice hairline on active file pill
                Frame::none().fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE)).inner_margin(Margin::symmetric(10.0, 5.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let dot_col = if self.has_error() { CORAL } else if self.dirty { GOLD } else { EMERALD };
                        let tab_resp = Frame::none()
                            .fill(BG)
                            .stroke(Stroke::new(1.0_f32, LINE_HI))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(9.0, 3.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                    ui.painter().circle_filled(dot_r.center(), 3.2, dot_col);
                                    ui.label(RichText::new(&self.name).font(theme::mono_bold(11.0)).color(Color32::from_rgb(240, 245, 252)));
                                    Frame::none().fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(4.0)).inner_margin(Margin::symmetric(5.0, 0.5)).show(ui, |ui| {
                                        ui.label(RichText::new(format!("{} BP", self.bps.len())).font(egui::FontId::monospace(8.8)).color(MUTE));
                                    });
                                });
                            })
                            .response;
                        ui.painter().line_segment(
                            [Pos2::new(tab_resp.rect.left() + 8.0, tab_resp.rect.top() + 0.5), Pos2::new(tab_resp.rect.right() - 8.0, tab_resp.rect.top() + 0.5)],
                            Stroke::new(1.6_f32, dot_col.linear_multiply(0.85)),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let save_fill = if self.dirty { Color32::from_rgb(26, 42, 66) } else { PANEL3 };
                            let save_fg = if self.dirty { ICE } else { TEXT };
                            let save_stroke = if self.dirty { ICE.linear_multiply(0.55) } else { LINE };
                            if ui.add(egui::Button::new(RichText::new("Save").font(theme::mono_bold(10.0)).color(save_fg)).fill(save_fill).stroke(Stroke::new(1.0_f32, save_stroke)).min_size(Vec2::new(48.0, 22.0))).clicked() {
                                self.do_save(false);
                            }
                            if ui.add(egui::Button::new(RichText::new("# /").font(egui::FontId::monospace(10.0)).color(DIM)).fill(PANEL).min_size(Vec2::new(36.0, 22.0))).clicked() {
                                self.code = editor::toggle_comment_line(&self.code, self.cur_line);
                                self.dirty = true;
                                self.pending_check_at = Some(Instant::now() + Duration::from_millis(260));
                            }
                            if ui.add(egui::Button::new(RichText::new("Find").font(egui::FontId::monospace(10.0)).color(if self.show_find { ICE } else { DIM })).fill(PANEL).min_size(Vec2::new(42.0, 22.0))).clicked() {
                                self.show_find = !self.show_find;
                            }
                            if ui.add(egui::Button::new(RichText::new("Fmt").font(egui::FontId::monospace(10.0)).color(DIM)).fill(PANEL).min_size(Vec2::new(38.0, 22.0))).clicked() {
                                let f = editor::format_code(&self.code);
                                if f != self.code { self.code = f; self.dirty = true; self.toast("Formatted code (2-space indent)", LogKind::Ok, 1600); }
                                else { self.toast("Code already formatted", LogKind::Sys, 1200); }
                            }
                            if ui.add(egui::Button::new(RichText::new("API").font(theme::mono_bold(10.0)).color(ICE)).fill(Color32::from_rgb(18, 28, 42)).stroke(Stroke::new(0.8_f32, ICE.linear_multiply(0.35))).min_size(Vec2::new(36.0, 22.0))).on_hover_text("Functions, Keywords & Aliases").clicked() {
                                self.modal = Some(Modal::Functions { search: String::new(), cat: "All".into() });
                            }
                            if ui.add(egui::Button::new(RichText::new("Snippets").font(egui::FontId::monospace(10.0)).color(DIM)).fill(PANEL).min_size(Vec2::new(62.0, 22.0))).clicked() {
                                self.modal = Some(Modal::Snippets);
                            }
                            // Live autocomplete preference menu
                            egui::ComboBox::from_id_salt("ac_pref_dd")
                                .selected_text(if self.ac_prefs.enabled { format!("Auto: {}", self.ac_prefs.mode.label()) } else { "Auto: Off".into() })
                                .width(92.0)
                                .show_ui(ui, |ui| {
                                    let cfg = self.cfg_dir();
                                    let mut ch = ui.checkbox(&mut self.ac_prefs.enabled, "Enable auto-suggest").changed();
                                    ui.separator();
                                    for mode in [editor::AcPrefMode::Smart, editor::AcPrefMode::Easy, editor::AcPrefMode::Classic, editor::AcPrefMode::Funcs] {
                                        if ui.selectable_value(&mut self.ac_prefs.mode, mode, mode.label()).changed() {
                                            ch = true;
                                        }
                                    }
                                    ui.separator();
                                    if ui.small_button("Reset learned").clicked() {
                                        self.ac_prefs.freq.clear();
                                        ch = true;
                                        self.toast("Cleared learned completion weights", LogKind::Sys, 1500);
                                    }
                                    if ch {
                                        self.ac_prefs.save(&cfg);
                                        self.ac_dismissed = false;
                                    }
                                });
                        });
                    });
                });

                // Optional find bar
                if self.show_find {
                    Frame::none().fill(PANEL).stroke(Stroke::new(1.0_f32, LINE)).inner_margin(Margin::symmetric(10.0, 4.0)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let r = ui.add(TextEdit::singleline(&mut self.find_query).hint_text("Find in code...").desired_width(220.0).font(egui::FontId::monospace(11.0)));
                            if r.changed() { self.find_idx = -1; self.step_find(1); }
                            ui.label(RichText::new(&self.find_meta).font(egui::FontId::monospace(10.0)).color(DIM));
                            if ui.small_button("Prev").clicked() { self.step_find(-1); }
                            if ui.small_button("Next").clicked() { self.step_find(1); }
                            if ui.small_button("Close").clicked() { self.show_find = false; }
                        });
                    });
                }

                // Reserve space for diagnostics + status bar
                let has_diags = self.has_error();
                let diag_h = if has_diags { (26.0 + self.error_count().min(3) as f32 * 20.0).min(92.0) } else { 0.0 };
                let status_h = 25.0;
                let ed_h = (ui.available_height() - diag_h - status_h).max(120.0);

                // Intercept autocomplete keys BEFORE TextEdit processes Tab / Enter / Up / Down.
                let mut ac_accept: Option<usize> = None;
                let ed_focused = ctx.memory(|m| m.has_focus(Id::new("s6_code_edit")));
                if ed_focused && self.ac_prefs.enabled && !self.ac_dismissed && !self.ac_items.is_empty() && self.modal.is_none() {
                    ctx.input_mut(|i| {
                        if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                            self.ac_sel = (self.ac_sel + 1) % self.ac_items.len();
                        }
                        if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                            self.ac_sel = (self.ac_sel + self.ac_items.len() - 1) % self.ac_items.len();
                        }
                        if i.consume_key(Modifiers::NONE, Key::Tab) || i.consume_key(Modifiers::NONE, Key::Enter) {
                            ac_accept = Some(self.ac_sel.min(self.ac_items.len() - 1));
                        }
                    });
                }
                if let Some(idx) = ac_accept {
                    if let Some(cand) = self.ac_items.get(idx).cloned() {
                        self.accept_completion(&cand);
                    }
                }

                // Gutter + Syntax-highlighted code editor sharing one scroll area
                let line_count = self.code.split('\n').count().max(1);
                let font_size = 12.8;
                let row_h = ui.fonts(|f| f.row_height(&egui::FontId::monospace(font_size)));
                let mut caret_screen_pos: Option<Pos2> = None;
                let mut ghost_suffix: Option<String> = None;
                if self.ac_prefs.enabled && !self.ac_dismissed && !self.ac_items.is_empty() && ed_focused {
                    let top = &self.ac_items[self.ac_sel.min(self.ac_items.len() - 1)];
                    if top.insert.to_ascii_lowercase().starts_with(&self.ac_prefix.to_ascii_lowercase()) {
                        let first_line = top.insert.lines().next().unwrap_or(&top.insert);
                        if first_line.len() > self.ac_prefix.len() && first_line.is_char_boundary(self.ac_prefix.len()) {
                            ghost_suffix = Some(first_line[self.ac_prefix.len()..].to_string());
                        }
                    }
                }

                let ed_top_y = ui.cursor().top();
                let ed_bottom_y = ed_top_y + ed_h;
                ScrollArea::both().id_salt("editor_scroll").max_height(ed_h).auto_shrink([false, false]).show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        // Line-number gutter with clickable breakpoint dots + vertical hairline
                        Frame::none().fill(Color32::from_rgb(12, 16, 23)).inner_margin(Margin::symmetric(6.0, 6.0)).show(ui, |ui| {
                            ui.set_min_width(44.0);
                            let gutter_r = ui.max_rect();
                            ui.painter().line_segment(
                                [Pos2::new(gutter_r.right() + 5.0, gutter_r.top() - 6.0), Pos2::new(gutter_r.right() + 5.0, gutter_r.bottom() + 260.0)],
                                Stroke::new(1.0_f32, LINE),
                            );
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                for ln in 1..=line_count {
                                    let has_bp = self.bps.contains(&ln);
                                    let is_err = self.err_line == ln as u32;
                                    let is_cur = self.cur_line == ln;
                                    let (lr, lresp) = ui.allocate_exact_size(Vec2::new(40.0, row_h), Sense::click());
                                    if is_err {
                                        ui.painter().rect_filled(Rect::from_min_max(Pos2::new(lr.left() - 6.0, lr.top()), Pos2::new(lr.right() + 6.0, lr.bottom())), Rounding::ZERO, Color32::from_rgb(38, 17, 21));
                                    } else if is_cur {
                                        ui.painter().rect_filled(Rect::from_min_max(Pos2::new(lr.left() - 6.0, lr.top()), Pos2::new(lr.right() + 6.0, lr.bottom())), Rounding::ZERO, Color32::from_rgb(18, 25, 36));
                                    }
                                    if has_bp {
                                        ui.painter().circle_filled(Pos2::new(lr.left() + 6.0, lr.center().y), 3.4, CORAL);
                                    }
                                    let c = if is_err { CORAL } else if is_cur { ICE } else { MUTE };
                                    ui.painter().text(Pos2::new(lr.right() - 4.0, lr.center().y), Align2::RIGHT_CENTER, format!("{ln}"), egui::FontId::monospace(10.6), c);
                                    if lresp.clicked() {
                                        if has_bp { self.bps.remove(&ln); } else { self.bps.insert(ln); }
                                    }
                                }
                            });
                        });

                        // Paint continuous full-width current-line / error-line highlight band behind code!
                        let ed_band_left = ui.cursor().left();
                        let ed_band_w = ui.available_width().max(640.0);
                        let band_top = ui.cursor().top() + 6.0;
                        if self.err_line > 0 && (self.err_line as usize) <= line_count {
                            let y = band_top + (self.err_line as usize - 1) as f32 * row_h;
                            ui.painter().rect_filled(Rect::from_min_size(Pos2::new(ed_band_left, y), Vec2::new(ed_band_w, row_h)), Rounding::ZERO, Color32::from_rgb(38, 17, 21));
                        }
                        if self.cur_line >= 1 && self.cur_line <= line_count {
                            let y = band_top + (self.cur_line - 1) as f32 * row_h;
                            ui.painter().rect_filled(Rect::from_min_size(Pos2::new(ed_band_left, y), Vec2::new(ed_band_w, row_h)), Rounding::ZERO, Color32::from_rgb(16, 22, 32));
                        }

                        // Syntax-highlighted editor
                        let err_l = self.err_line;
                        let cur_l = self.cur_line;
                        let mut layouter = |ui: &Ui, s: &str, _wrap_w: f32| {
                            let job = editor::highlight_job(s, font_size, err_l, cur_l);
                            ui.fonts(|f| f.layout_job(job))
                        };
                        let ed_id = Id::new("s6_code_edit");
                        let out = TextEdit::multiline(&mut self.code)
                            .id(ed_id)
                            .code_editor()
                            .desired_width(ui.available_width().max(640.0))
                            .desired_rows(line_count.max(24))
                            .font(egui::FontId::monospace(font_size))
                            .margin(Margin::symmetric(10.0, 6.0))
                            .frame(false)
                            .layouter(&mut layouter)
                            .show(ui);

                        if let Some(req) = self.cursor_char_req.take() {
                            let mut st = out.state;
                            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(CCursor::new(req))));
                            st.store(ui.ctx(), ed_id);
                            out.response.request_focus();
                        } else if let Some(range) = out.cursor_range {
                            let ci = range.primary.ccursor.index;
                            let (ln, col) = editor::cursor_line_col(&self.code, ci);
                            self.cur_line = ln;
                            self.cur_col = col;
                            self.ac_cursor_char = ci;
                            let galley_pos = out.galley_pos;
                            let c_rect = out.galley.pos_from_cursor(&range.primary);
                            let cp = Pos2::new(galley_pos.x + c_rect.min.x, galley_pos.y + c_rect.min.y);
                            caret_screen_pos = Some(cp);
                            self.ac_caret_pos = Some(Pos2::new(cp.x, cp.y + row_h));
                            if let Some(ref gs) = ghost_suffix {
                                ui.painter().text(
                                    cp,
                                    Align2::LEFT_TOP,
                                    gs,
                                    egui::FontId::monospace(font_size),
                                    Color32::from_rgba_unmultiplied(147, 197, 253, 108),
                                );
                            }
                        }
                        if out.response.changed() {
                            self.dirty = true;
                            self.ac_dismissed = false;
                            self.pending_check_at = Some(Instant::now() + Duration::from_millis(280));
                            ctx.request_repaint();
                        }
                        if out.response.has_focus() && self.ac_prefs.enabled && !self.ac_dismissed {
                            let (st_c, pfx) = editor::word_prefix_at(&self.code, self.ac_cursor_char);
                            if pfx != self.ac_prefix || out.response.changed() {
                                self.ac_start_char = st_c;
                                self.ac_end_char = self.ac_cursor_char;
                                self.ac_prefix = pfx;
                                self.ac_items = editor::rank_completions(&self.code, &self.ac_prefix, &self.ac_prefs, 7);
                                self.ac_sel = 0;
                            }
                        } else if !out.response.has_focus() {
                            self.ac_items.clear();
                        }
                    });
                });

                // Floating autocomplete preference popup anchored beneath caret (flips above when near bottom!)
                let _ = caret_screen_pos;
                if ed_focused && self.ac_prefs.enabled && !self.ac_dismissed && !self.ac_items.is_empty() && self.modal.is_none() {
                    if let Some(anchor) = self.ac_caret_pos {
                        let items = self.ac_items.clone();
                        let sel_i = self.ac_sel.min(items.len() - 1);
                        let screen = ctx.screen_rect();
                        let est_pop_h = (items.len() as f32 * 46.0 + 28.0).min(360.0);
                        let pop_x = anchor.x.clamp(12.0, (screen.right() - 332.0).max(12.0));
                        let pop_y = if anchor.y + est_pop_h > ed_bottom_y && anchor.y - row_h - est_pop_h - 4.0 >= ed_top_y {
                            anchor.y - row_h - est_pop_h - 4.0
                        } else {
                            anchor.y.clamp(56.0, (screen.bottom() - est_pop_h - 8.0).max(56.0))
                        };
                        let mut clicked_cand: Option<editor::AcCandidate> = None;
                        egui::Area::new(Id::new("ac_popup"))
                            .order(egui::Order::Foreground)
                            .fixed_pos(Pos2::new(pop_x, pop_y))
                            .show(ctx, |ui| {
                                Frame::none()
                                    .fill(Color32::from_rgb(16, 20, 28))
                                    .stroke(Stroke::new(1.0_f32, LINE_HI))
                                    .rounding(Rounding::same(8.0))
                                    .inner_margin(Margin::same(4.0))
                                    .show(ui, |ui| {
                                        ui.set_width(316.0);
                                        for (i, c) in items.iter().enumerate() {
                                            let active = i == sel_i;
                                            let kcol = match c.kind {
                                                "EASY" => SAGE,
                                                "VAR" => ICE,
                                                "FOG" => Color32::from_rgb(103, 232, 249),
                                                "PIN" => GOLD,
                                                "KW" => VIOLET,
                                                _ => AMBER,
                                            };
                                            let resp = Frame::none()
                                                .fill(if active { Color32::from_rgb(28, 39, 58) } else { Color32::TRANSPARENT })
                                                .stroke(Stroke::new(0.8_f32, if active { ICE.linear_multiply(0.55) } else { Color32::TRANSPARENT }))
                                                .rounding(Rounding::same(5.0))
                                                .inner_margin(Margin::symmetric(7.0, 3.0))
                                                .show(ui, |ui| {
                                                    ui.set_width(ui.available_width());
                                                    ui.horizontal(|ui| {
                                                        ui.label(RichText::new(&c.label).font(theme::mono_bold(11.0)).color(if active { Color32::WHITE } else { TEXT }));
                                                        if c.freq > 0 {
                                                            ui.label(RichText::new(format!("x{}", c.freq)).font(theme::mono_bold(8.5)).color(GOLD));
                                                        }
                                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                            ui.label(RichText::new(c.kind).font(theme::mono_bold(8.5)).color(kcol));
                                                        });
                                                    });
                                                    ui.label(RichText::new(c.desc).font(egui::FontId::proportional(10.0)).color(DIM));
                                                })
                                                .response
                                                .interact(Sense::click());
                                            if resp.clicked() {
                                                clicked_cand = Some(c.clone());
                                            }
                                        }
                                        ui.separator();
                                        ui.label(RichText::new(format!("Tab/Enter accept · ↑↓ choose · Mode: {} · Esc hide", self.ac_prefs.mode.label())).font(egui::FontId::monospace(8.8)).color(MUTE));
                                    });
                            });
                        if let Some(c) = clicked_cand {
                            self.accept_completion(&c);
                        }
                    }
                }

                // Diagnostics bar
                if has_diags {
                    let mut jump_target = None;
                    Frame::none().fill(CORAL_BG).stroke(Stroke::new(1.0_f32, CORAL.linear_multiply(0.5))).inner_margin(Margin::symmetric(10.0, 4.0)).show(ui, |ui| {
                        let n = self.error_count();
                        ui.label(RichText::new(format!("{n} {} · Flash blocked until fixed · click row to jump", if n == 1 { "ERROR" } else { "ERRORS" })).font(theme::mono_bold(10.0)).color(CORAL));
                        if !self.errors.is_empty() {
                            for d in self.errors.iter().take(3) {
                                let loc = if d.line > 0 { format!("L{}:{}", d.line, d.col) } else { "ERR".into() };
                                if ui.selectable_label(false, RichText::new(format!("{loc}  {}", d.msg)).font(egui::FontId::monospace(10.2)).color(TEXT)).clicked() {
                                    jump_target = Some(d.line.max(1) as usize);
                                }
                            }
                        } else if let Some(ref re) = self.runtime_error {
                            if ui.selectable_label(false, RichText::new(format!("L{}  {re}", self.err_line)).font(egui::FontId::monospace(10.2)).color(TEXT)).clicked() {
                                jump_target = Some(self.err_line.max(1) as usize);
                            }
                        }
                    });
                    if let Some(ln) = jump_target {
                        self.jump_to_line(ln);
                    }
                }

                // Status bar
                Frame::none().fill(PANEL).stroke(Stroke::new(1.0_f32, LINE)).inner_margin(Margin::symmetric(10.0, 3.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let def_fn = s6vm::BUILTINS.len() + s6f0m::fogdata::builtin_fog_craft_count() + 2;
                        let fn_tot = self.stats.as_ref().map(|s| s.total_functions).unwrap_or(def_fn);
                        let fn_bud = self.stats.as_ref().map(|s| s.budget).unwrap_or(s6vm::FUNC_BUDGET);
                        ui.label(RichText::new(format!("Ln {}, Col {}  ·  {fn_tot} / {fn_bud} fn  ·  {} B", self.cur_line, self.cur_col, self.module_bytes)).font(egui::FontId::monospace(10.2)).color(DIM));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let pill_col = match self.exec_kind {
                                LogKind::Ok => SAGE,
                                LogKind::Err => CORAL,
                                LogKind::Warn => AMBER,
                                _ => ICE,
                            };
                            Frame::none().fill(pill_col.linear_multiply(0.14)).stroke(Stroke::new(1.0_f32, pill_col.linear_multiply(0.5))).rounding(Rounding::same(4.0)).inner_margin(Margin::symmetric(6.0, 1.0)).show(ui, |ui| {
                                ui.label(RichText::new(&self.exec_label).font(theme::mono_bold(9.5)).color(pill_col));
                            });
                            if self.has_error() {
                                if ui.small_button(RichText::new(format!("{} ERR", self.error_count())).color(CORAL)).clicked() && self.err_line > 0 {
                                    self.jump_to_line(self.err_line as usize);
                                }
                            }
                        });
                    });
                });
            });
    }

    // ------------------------------------------------------------------ Modals & Toasts
    fn draw_modals(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.modal.take() else { return };
        let mut keep = true;
        let title = match &modal {
            Modal::Boards => "Boards & USB",
            Modal::Serial => "Serial Monitor",
            Modal::Wipe => "Wipe / BOOTSEL",
            Modal::Convert => "Convert Arduino / C++",
            Modal::ConvertResult(r) => if r.is_sketch { "Converted Sketch" } else { "Converted Fog" },
            Modal::Snippets => "Quick Code Snippets",
            Modal::Functions { .. } => "Functions, Keywords & Aliases",
            Modal::Docs { .. } => "S6F0M Docs & Pinout",
            Modal::Shortcuts => "Keyboard Shortcuts",
            Modal::GoToLine { .. } => "Go to Line",
            Modal::FogView(_) => "Fog Library Source",
        };
        let mut open = true;
        let win_w = if matches!(modal, Modal::Functions { .. }) { 740.0 } else { 540.0 };
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(win_w)
            .fixed_size(if matches!(modal, Modal::Functions { .. }) { Vec2::new(740.0, 500.0) } else { Vec2::new(540.0, 460.0) })
            .show(ctx, |ui| {
                // Keep search bar & category chips sticky above the scroll region in Functions modal.
                if let Modal::Functions { search, cat } = &mut modal {
                    ui.add(
                        TextEdit::singleline(search)
                            .hint_text("Search keywords (ring, State, Pool), aliases (Setup, repeat, turn), functions, or Fogs...")
                            .desired_width(ui.available_width())
                            .font(egui::FontId::monospace(10.6)),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(3.5, 3.5);
                        ui.spacing_mut().button_padding = Vec2::new(6.0, 2.5);
                        for name in std::iter::once("All").chain(FN_GROUPS.iter().map(|(k, _)| *k)) {
                            let act = cat == name;
                            let btn = egui::Button::new(
                                RichText::new(name)
                                    .font(theme::mono_bold(9.0))
                                    .color(if act { Color32::WHITE } else { DIM }),
                            )
                            .fill(if act { Color32::from_rgb(24, 42, 66) } else { PANEL2 })
                            .stroke(Stroke::new(1.0_f32, if act { ICE.linear_multiply(0.65) } else { LINE }))
                            .rounding(Rounding::same(5.0));
                            if ui.add(btn).clicked() {
                                *cat = name.to_string();
                            }
                        }
                    });
                    ui.add_space(5.0);
                    let q = search.trim().to_ascii_lowercase();
                    ScrollArea::vertical().id_salt("funcs_scroll").max_height(412.0).show(ui, |ui| {
                        let mut shown = 0usize;
                        for &(g, items) in FN_GROUPS {
                            if cat != "All" && q.is_empty() && cat != g { continue; }
                            let matching: Vec<_> = items.iter().filter(|e| {
                                q.is_empty()
                                    || e.sig.to_ascii_lowercase().contains(&q)
                                    || e.aliases.to_ascii_lowercase().contains(&q)
                                    || e.doc.to_ascii_lowercase().contains(&q)
                                    || g.to_ascii_lowercase().contains(&q)
                            }).collect();
                            if matching.is_empty() { continue; }
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(g.to_ascii_uppercase()).font(theme::mono_bold(9.2)).color(MUTE));
                                ui.label(RichText::new(format!("({})", matching.len())).font(egui::FontId::monospace(8.6)).color(MUTE));
                            });
                            ui.add_space(2.0);
                            for e in matching {
                                shown += 1;
                                let b_col = match e.badge {
                                    "KW" => theme::TK_KW,
                                    "OP" => VIOLET,
                                    "ALIAS" => SAGE,
                                    "EASY" => EMERALD,
                                    "FOG" => theme::TK_FOG,
                                    "PIN" => GOLD,
                                    _ => theme::TK_FN,
                                };
                                Frame::none()
                                    .fill(PANEL2)
                                    .stroke(Stroke::new(0.8_f32, LINE))
                                    .rounding(Rounding::same(7.0))
                                    .inner_margin(Margin::symmetric(9.0, 5.0))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 1.5;
                                                ui.horizontal_wrapped(|ui| {
                                                    Frame::none()
                                                        .fill(b_col.linear_multiply(0.14))
                                                        .stroke(Stroke::new(0.8_f32, b_col.linear_multiply(0.45)))
                                                        .rounding(Rounding::same(4.0))
                                                        .inner_margin(Margin::symmetric(4.5, 0.5))
                                                        .show(ui, |ui| {
                                                            ui.label(RichText::new(e.badge).font(theme::mono_bold(8.0)).color(b_col));
                                                        });
                                                    ui.label(RichText::new(e.sig).font(theme::mono_bold(10.5)).color(TEXT));
                                                    if !e.aliases.is_empty() {
                                                        ui.label(RichText::new(format!("aka: {}", e.aliases)).font(egui::FontId::monospace(9.3)).color(ICE.linear_multiply(0.88)));
                                                    }
                                                });
                                                ui.label(RichText::new(e.doc).font(egui::FontId::proportional(10.4)).color(DIM));
                                            });
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if ui.add(
                                                    egui::Button::new(RichText::new("Insert").font(theme::mono_bold(9.4)).color(ICE))
                                                        .fill(Color32::from_rgb(18, 28, 42))
                                                        .stroke(Stroke::new(0.8_f32, ICE.linear_multiply(0.35)))
                                                        .min_size(Vec2::new(50.0, 22.0)),
                                                ).clicked() {
                                                    self.insert_snippet_inline(e.insert);
                                                    keep = false;
                                                }
                                            });
                                        });
                                    });
                            }
                        }
                        if shown == 0 {
                            ui.label(RichText::new("No matching functions, keywords, or aliases.").color(MUTE));
                        }
                    });
                } else {
                ScrollArea::vertical().max_height(460.0).show(ui, |ui| match &mut modal {
                    Modal::Boards => {
                        ui.label(RichText::new("XIAO RP2040 boards are scanned automatically across USB and CDC ACM ports.").color(DIM));
                        ui.add_space(6.0);
                        ui.label(RichText::new("XIAO RP2040").font(theme::mono_bold(10.0)).color(MUTE));
                        draw_device_list(ui, &self.boards.xiao, "No XIAO detected. Check cable or hold BOOT while plugging USB.");
                        ui.add_space(8.0);
                        ui.label(RichText::new("ALL USB DEVICES").font(theme::mono_bold(10.0)).color(MUTE));
                        draw_device_list(ui, &self.boards.all, "No USB devices reported.");
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("Refresh").clicked() { self.spawn_board_scan(); }
                            if ui.button("Serial Monitor").clicked() { keep = false; self.modal = Some(Modal::Serial); }
                        });
                    }
                    Modal::Serial => {
                        ui.label(RichText::new("USB CDC 2e8a:000a at 115200 8N1 (mirrored to UART0 on D6/TX, D7/RX).").color(DIM));
                        if self.serial_on {
                            ui.label(RichText::new(format!("Connected to {}.", self.serial_port)).color(SAGE));
                        }
                        let cdc: Vec<BoardEntry> = self.boards.xiao.iter().filter(|d| d.kind == "cdc" && d.path.is_some()).cloned().collect();
                        if cdc.is_empty() {
                            ui.label(RichText::new("No XIAO serial port found.").color(AMBER));
                        } else {
                            for d in cdc {
                                let p = d.path.unwrap_or_default();
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&p).font(theme::mono_bold(11.0)).color(ICE));
                                    ui.label(RichText::new(format!("{} · 115200 8N1", d.product)).color(DIM));
                                    if ui.button("Connect").clicked() {
                                        self.connect_serial(&p);
                                        keep = false;
                                    }
                                });
                            }
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("Refresh").clicked() { self.spawn_board_scan(); }
                            if ui.button("Disconnect").clicked() { self.disconnect_serial(); }
                        });
                    }
                    Modal::Wipe => {
                        ui.label(RichText::new("Put the XIAO into BOOTSEL via 1200-baud touch, then copy a .uf2 image to RPI-RP2.").color(DIM));
                        let cdc: Vec<String> = self.boards.xiao.iter().filter(|d| d.kind == "cdc").filter_map(|d| d.path.clone()).collect();
                        for p in cdc {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&p).font(theme::mono_bold(11.0)).color(ICE));
                                if ui.button("BOOTSEL Touch").clicked() {
                                    let tx = self.tx_bg.clone();
                                    let pc = p.clone();
                                    thread::spawn(move || { let _ = tx.send(BgEvent::WipeDone(backend::wipe_touch(&pc))); });
                                    keep = false;
                                }
                            });
                        }
                        ui.add_space(8.0);
                        if ui.button("Copy UF2 to RPI-RP2...").clicked() {
                            if let Some(file) = rfd::FileDialog::new().add_filter("UF2", &["uf2"]).pick_file() {
                                let tx = self.tx_bg.clone();
                                thread::spawn(move || { let _ = tx.send(BgEvent::BootselFlashDone(backend::flash_uf2_file(&file))); });
                            }
                        }
                    }
                    Modal::Convert => {
                        ui.label(RichText::new("Convert Arduino / C++ (.cpp, .h, .ino) into S6F0M Fogs or sketches.").color(DIM));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("Convert File...").clicked() {
                                if let Some(res) = backend::convert_dialog(false) {
                                    match res {
                                        Ok(o) => { keep = false; self.modal = Some(Modal::ConvertResult(o)); }
                                        Err(e) => self.toast(e, LogKind::Err, 2800),
                                    }
                                }
                            }
                            if ui.button("Convert Folder...").clicked() {
                                if let Some(res) = backend::convert_dialog(true) {
                                    match res {
                                        Ok(o) => { keep = false; self.modal = Some(Modal::ConvertResult(o)); }
                                        Err(e) => self.toast(e, LogKind::Err, 2800),
                                    }
                                }
                            }
                        });
                    }
                    Modal::ConvertResult(r) => {
                        ui.label(RichText::new(format!("{} · {} craft(s)", r.fog_name, r.converted)).font(theme::mono_bold(11.0)).color(ICE));
                        if !r.warnings.is_empty() {
                            ui.label(RichText::new(r.warnings.join(" · ")).color(AMBER));
                        }
                        ui.add(TextEdit::multiline(&mut r.source.as_str()).code_editor().desired_width(500.0).desired_rows(12));
                        ui.horizontal(|ui| {
                            if ui.button("Insert in Editor").clicked() {
                                let nm = if r.is_sketch { "sketch.mfbs".into() } else { format!("{}.mfbs", r.fog_name) };
                                self.code = r.source.clone();
                                self.name = nm.clone();
                                self.path = None;
                                self.dirty = true;
                                if let Ok(mut st) = self.host.lock() { st.current_path = None; st.current_name = nm; }
                                self.run_sim(false);
                                keep = false;
                            }
                            if !r.is_sketch && ui.button("Save Fog").clicked() {
                                let cfg = self.cfg_dir();
                                match backend::save_fog(&cfg, &r.fog_name, &r.source) {
                                    Ok(p) => { self.log(format!("[convert] saved {}", p.display()), LogKind::Ok); self.fogs = backend::list_fogs(&cfg); }
                                    Err(e) => self.log(format!("[convert] {e}"), LogKind::Err),
                                }
                            }
                        });
                    }
                    Modal::Snippets => {
                        for (title, desc, code) in SNIPPETS {
                            Frame::none().fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(8.0)).inner_margin(Margin::same(8.0)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(*title).font(theme::display_font(12.5)).color(TEXT));
                                        ui.label(RichText::new(*desc).color(DIM).size(11.0));
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.button("Load").clicked() {
                                            self.code = (*code).to_string();
                                            self.dirty = true;
                                            self.run_sim(true);
                                            self.toast(format!("Loaded snippet: {title}"), LogKind::Ok, 1800);
                                            keep = false;
                                        }
                                    });
                                });
                            });
                        }
                    }
                    Modal::Functions { .. } => {}
                    Modal::Docs { tab } => {
                        ui.horizontal(|ui| {
                            for t in ["Pinout", "Guide", "Protocol", "About"] {
                                if ui.selectable_label(*tab == t, t).clicked() {
                                    *tab = t;
                                }
                            }
                        });
                        ui.separator();
                        match *tab {
                            "Pinout" => {
                                kv(ui, "D0..D3 / A0..A3", "GPIO26..29 · ADC0..3 · PWM5A/5B/6A/6B");
                                kv(ui, "D4 / D5", "GPIO6 / GPIO7 · Open-drain I2C1 SDA/SCL");
                                kv(ui, "D6 / D7", "GPIO0 / GPIO1 · UART0 TX/RX (115200 8N1)");
                                kv(ui, "D8 / D9 / D10", "GPIO2 SCK · GPIO4 MISO · GPIO3 MOSI");
                                kv(ui, "Onboard RGB LED", "LEDR 17 · LEDG 16 · LEDB 25 (active-LOW PWM)");
                                kv(ui, "Onboard NeoPixel", "NEOPIX GPIO12 (PIO0 800 kHz) · NEOPWR GPIO11");
                                kv(ui, "Servo Default", "D10 (GPIO3, PWM1B) · 50 Hz / 500..2400 us (D0..D10 supported)");
                                kv(ui, "I2S Presets (PIO1)", "D0/D1/D2 · D8/D10/D9 · D4/D5/D10");
                            }
                            "Guide" => {
                                ui.label("Pure-Rust S6F0M compiles to S6F1 bytecode and runs offline on the direct-register RP2040 VM (48 built-ins + 21 Fog helpers = 69/200 API).");
                                ui.code("use Servo\n\nState {                # alias: Setup / Start\n  attach(D10)\n  println(\"Hello XIAO!\")\n  neo(0, 200, 255)\n}\n\nPool {                 # alias: Forever\n  ring 3 as i {        # alias: repeat 3 as i\n    turn(D10, i * 60)\n    rest(300ms)        # alias: sleep / wait / delay\n  }\n}");
                                ui.label("Click API in the topbar or editor toolbar to search every keyword, alias, built-in, and Fog helper.");
                            }
                            "Protocol" => {
                                kv(ui, "USB CDC Console", "VID 2e8a · PID 000a · 115200 8N1");
                                kv(ui, "BOOTSEL Touch", "Open serial at 1200 baud");
                                kv(ui, "Live LED Control", "@s6 light rgb|neo R G B · @s6 run · @s6 info");
                                kv(ui, "Live Pin I/O", "@s6 pin in|out|off D0..D10 [mV] · off all · poll");
                                kv(ui, "Live Servo (50 Hz)", "@s6 servo D0..D10 <0..180> · @s6 servo off D0..D10");
                                kv(ui, "PIO1 I2S Audio", "@s6 i2s start <p> <rate> <hz> <vol> <wave> · stop");
                                kv(ui, "Rate Limits", "Pins/Servo: 100 ms / 8 per s · I2S: 150 ms");
                            }
                            _ => {
                                kv(ui, "Workbench", &format!("v{} (100% Pure Rust · eframe + glow 3D)", data::VERSION));
                                kv(ui, "HTML / CSS / JS", "0 bytes — zero WebView");
                                kv(ui, "API Budget", &format!("{} built-ins + {} Fog helpers / {}", s6vm::BUILTINS.len(), s6f0m::fogdata::builtin_fog_craft_count(), s6vm::FUNC_BUDGET));
                                kv(ui, "Embedded Examples", &format!("{} integrated offline", EXAMPLES.len()));
                                kv(ui, "Embedded Fogs", &format!("{} built-in pure S6F0M Fogs", self.fogs.len()));
                            }
                        }
                    }
                    Modal::Shortcuts => {
                        for &(k, desc) in SHORTCUTS {
                            kv(ui, desc, k);
                        }
                    }
                    Modal::GoToLine { text } => {
                        let max_l = self.code.split('\n').count().max(1);
                        ui.label(format!("Jump to line (1..{max_l}):"));
                        ui.add(TextEdit::singleline(text).desired_width(120.0));
                        if ui.button("Jump").clicked() {
                            if let Ok(ln) = text.trim().parse::<usize>() {
                                self.jump_to_line(ln);
                            }
                            keep = false;
                        }
                    }
                    Modal::FogView(f) => {
                        ui.label(RichText::new(&f.desc).color(DIM));
                        ui.add(TextEdit::multiline(&mut f.source.as_str()).code_editor().desired_width(500.0).desired_rows(14));
                        if ui.button(format!("Insert use {}", f.name)).clicked() {
                            self.insert_snippet_inline(&format!("use {}\n", f.name));
                            keep = false;
                        }
                    }
                });
                }
            });
        if open && keep && self.modal.is_none() {
            self.modal = Some(modal);
        }
    }

    fn draw_toasts(&self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        let mut y = 58.0;
        let right = ctx.screen_rect().right() - 16.0;
        let now = Instant::now();
        for (idx, t) in self.toasts.iter().enumerate() {
            let rem = t.expires.saturating_duration_since(now).as_secs_f32();
            let fade_out = (rem / 0.25).clamp(0.0, 1.0);
            let slide = ctx.animate_value_with_time(Id::new(("toast_s", idx, t.text.len())), 0.0, 0.18);
            let _ = slide;
            let x_off = (1.0 - fade_out) * 18.0;
            let alpha = (245.0 * fade_out) as u8;
            let (border, fg) = match t.kind {
                LogKind::Ok => (Color32::from_rgba_unmultiplied(45, 97, 67, alpha), Color32::from_rgba_unmultiplied(SAGE.r(), SAGE.g(), SAGE.b(), alpha)),
                LogKind::Err => (Color32::from_rgba_unmultiplied(122, 52, 59, alpha), Color32::from_rgba_unmultiplied(CORAL.r(), CORAL.g(), CORAL.b(), alpha)),
                LogKind::Warn => (Color32::from_rgba_unmultiplied(92, 75, 50, alpha), Color32::from_rgba_unmultiplied(AMBER.r(), AMBER.g(), AMBER.b(), alpha)),
                _ => (Color32::from_rgba_unmultiplied(LINE_HI.r(), LINE_HI.g(), LINE_HI.b(), alpha), Color32::from_rgba_unmultiplied(TEXT.r(), TEXT.g(), TEXT.b(), alpha)),
            };
            egui::Area::new(Id::new(("toast", idx)))
                .order(egui::Order::Tooltip)
                .pivot(Align2::RIGHT_TOP)
                .fixed_pos(Pos2::new(right + x_off, y))
                .show(ctx, |ui| {
                    Frame::none()
                        .fill(Color32::from_rgba_unmultiplied(14, 18, 25, alpha))
                        .stroke(Stroke::new(1.0_f32, border))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(Margin::symmetric(12.0, 7.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(format!("●  {}", t.text)).font(egui::FontId::monospace(11.0)).color(fg));
                        });
                });
            y += 38.0;
        }
    }
}

impl eframe::App for WorkbenchApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_bg(ctx);
        self.handle_shortcuts(ctx);
        self.tick_timers(ctx);

        self.draw_topbar(ctx);
        self.draw_console(ctx);
        self.draw_explorer(ctx);
        self.draw_right_pane(ctx);
        self.draw_editor(ctx);
        self.draw_modals(ctx);
        self.draw_toasts(ctx);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            self.xiao3d.destroy_gl(gl);
        }
    }
}

// ---------------------------------------------------------------------------
// Tiny UI helpers & safe math evaluator
// ---------------------------------------------------------------------------

fn gradient_slider(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    val_text: &str,
    stops: &[Color32],
    knob_col: Color32,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        if !label.is_empty() {
            ui.add_sized([38.0, 20.0], egui::Label::new(RichText::new(label).font(egui::FontId::monospace(10.6)).color(DIM)));
        }
        let track_w = (ui.available_width() - 52.0).max(80.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(track_w, 20.0), Sense::click_and_drag());
        let min = *range.start();
        let max = *range.end();
        if resp.clicked() || resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let t = ((pos.x - rect.left() - 7.0) / (rect.width() - 14.0).max(1.0)).clamp(0.0, 1.0);
                *value = min + t * (max - min);
                changed = true;
            }
        }
        let p = ui.painter();
        let bar = Rect::from_min_max(Pos2::new(rect.left() + 6.0, rect.center().y - 4.5), Pos2::new(rect.right() - 6.0, rect.center().y + 4.5));
        if stops.len() >= 2 {
            p.circle_filled(Pos2::new(bar.left(), bar.center().y), 4.5, stops[0]);
            p.circle_filled(Pos2::new(bar.right(), bar.center().y), 4.5, stops[stops.len() - 1]);
            let mut mesh = egui::Mesh::default();
            for (i, &c) in stops.iter().enumerate() {
                let t = i as f32 / (stops.len() - 1) as f32;
                let x = bar.left() + t * bar.width();
                mesh.colored_vertex(Pos2::new(x, bar.top()), c);
                mesh.colored_vertex(Pos2::new(x, bar.bottom()), c);
                if i > 0 {
                    let b = (i as u32 - 1) * 2;
                    mesh.add_triangle(b, b + 1, b + 2);
                    mesh.add_triangle(b + 1, b + 3, b + 2);
                }
            }
            p.add(egui::Shape::mesh(mesh));
        }
        p.rect_stroke(bar.expand2(Vec2::new(4.5, 0.0)), Rounding::same(4.5), Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 38)));
        let t = ((*value - min) / (max - min).max(1e-5)).clamp(0.0, 1.0);
        let kx = rect.left() + 7.0 + t * (rect.width() - 14.0);
        let kc = Pos2::new(kx, rect.center().y);
        p.circle_filled(kc + Vec2::new(0.0, 1.5), 7.5, Color32::from_rgba_unmultiplied(0, 0, 0, 140));
        p.circle_filled(kc, 7.0, knob_col);
        p.circle_stroke(kc, 7.0, Stroke::new(2.0_f32, Color32::from_rgb(240, 245, 252)));
        ui.add_sized([46.0, 20.0], egui::Label::new(RichText::new(val_text).font(egui::FontId::monospace(10.2)).color(ICE)));
    });
    changed
}

fn draw_play_tri_icon(painter: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let pts = vec![
        Pos2::new(c.x - r * 0.65, c.y - r * 0.90),
        Pos2::new(c.x + r * 0.95, c.y),
        Pos2::new(c.x - r * 0.65, c.y + r * 0.90),
    ];
    painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
}

fn draw_error_x_icon(painter: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let s = Stroke::new(1.8_f32, col);
    painter.line_segment([c + Vec2::new(-r, -r), c + Vec2::new(r, r)], s);
    painter.line_segment([c + Vec2::new(-r, r), c + Vec2::new(r, -r)], s);
}

fn draw_sim_icon(painter: &egui::Painter, c: Pos2, col: Color32) {
    let r = Rect::from_center_size(c, Vec2::new(11.0, 10.0));
    painter.rect_stroke(r, Rounding::same(2.0), Stroke::new(1.2_f32, col));
    let pts = vec![
        Pos2::new(c.x - 1.7, c.y - 2.6),
        Pos2::new(c.x + 2.8, c.y),
        Pos2::new(c.x - 1.7, c.y + 2.6),
    ];
    painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
}

fn draw_chip_icon(painter: &egui::Painter, c: Pos2, col: Color32) {
    let s = Stroke::new(1.15_f32, col);
    let r = Rect::from_center_size(c, Vec2::new(7.4, 7.4));
    painter.rect_stroke(r, Rounding::same(1.3), s);
    for d in [-2.0_f32, 2.0] {
        painter.line_segment([Pos2::new(r.left() - 2.0, c.y + d), Pos2::new(r.left(), c.y + d)], s);
        painter.line_segment([Pos2::new(r.right(), c.y + d), Pos2::new(r.right() + 2.0, c.y + d)], s);
        painter.line_segment([Pos2::new(c.x + d, r.top() - 2.0), Pos2::new(c.x + d, r.top())], s);
        painter.line_segment([Pos2::new(c.x + d, r.bottom()), Pos2::new(c.x + d, r.bottom() + 2.0)], s);
    }
}

fn draw_pulse_icon(painter: &egui::Painter, c: Pos2, col: Color32) {
    let pts = vec![
        Pos2::new(c.x - 5.5, c.y),
        Pos2::new(c.x - 2.8, c.y),
        Pos2::new(c.x - 1.2, c.y - 4.0),
        Pos2::new(c.x + 1.0, c.y + 4.0),
        Pos2::new(c.x + 2.6, c.y),
        Pos2::new(c.x + 5.5, c.y),
    ];
    painter.add(egui::Shape::line(pts, Stroke::new(1.25_f32, col)));
}

fn draw_hamburger_icon(painter: &egui::Painter, c: Pos2, col: Color32) {
    let s = Stroke::new(1.5_f32, col);
    for dy in [-4.0_f32, 0.0, 4.0] {
        painter.line_segment([Pos2::new(c.x - 5.5, c.y + dy), Pos2::new(c.x + 5.5, c.y + dy)], s);
    }
}

fn draw_explorer_icon(painter: &egui::Painter, c: Pos2, col: Color32) {
    let r = Rect::from_center_size(c, Vec2::new(13.0, 11.0));
    painter.rect_stroke(r, Rounding::same(2.0), Stroke::new(1.3_f32, col));
    let div_x = r.left() + 4.5;
    painter.line_segment([Pos2::new(div_x, r.top() + 1.0), Pos2::new(div_x, r.bottom() - 1.0)], Stroke::new(1.3_f32, col));
    painter.rect_filled(Rect::from_min_max(r.min + Vec2::splat(1.2), Pos2::new(div_x, r.bottom() - 1.2)), Rounding::ZERO, col.linear_multiply(0.35));
}

fn draw_keyboard_icon(painter: &egui::Painter, c: Pos2, col: Color32) {
    let r = Rect::from_center_size(c, Vec2::new(14.5, 9.5));
    painter.rect_stroke(r, Rounding::same(2.0), Stroke::new(1.2_f32, col));
    for row in 0..2 {
        for col_i in 0..4 {
            let x = r.left() + 2.8 + col_i as f32 * 2.9;
            let y = r.top() + 2.6 + row as f32 * 2.5;
            painter.rect_filled(Rect::from_center_size(Pos2::new(x, y), Vec2::splat(1.4)), Rounding::ZERO, col);
        }
    }
    painter.line_segment([Pos2::new(r.left() + 3.5, r.bottom() - 2.0), Pos2::new(r.right() - 3.5, r.bottom() - 2.0)], Stroke::new(1.2_f32, col));
}

fn draw_spinner(painter: &egui::Painter, center: Pos2, rad: f32, col: Color32) {
    let t = painter.ctx().input(|i| i.time) as f32 * 5.2;
    painter.circle_stroke(center, rad, Stroke::new(2.0_f32, col.linear_multiply(0.25)));
    let pts: Vec<Pos2> = (0..=14)
        .map(|k| {
            let a = t + (k as f32 / 14.0) * std::f32::consts::PI * 1.15;
            Pos2::new(center.x + a.cos() * rad, center.y + a.sin() * rad)
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(2.1_f32, col)));
}

fn led_chip(ui: &mut Ui, rgb: [u8; 3], txt: &str) {
    let on = (rgb[0] as u16 + rgb[1] as u16 + rgb[2] as u16) > 5;
    let dot = if on { Color32::from_rgb(rgb[0], rgb[1], rgb[2]) } else { Color32::from_rgb(38, 46, 61) };
    Frame::none().fill(PANEL3).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(5.0)).inner_margin(Margin::symmetric(5.0, 2.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (dr, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
            if on {
                ui.painter().circle_filled(dr.center(), 5.0, Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 70));
            }
            ui.painter().circle_filled(dr.center(), 3.2, dot);
            ui.label(RichText::new(txt).font(egui::FontId::monospace(8.9)).color(DIM));
        });
    });
}

fn info_box(ui: &mut Ui, k: &str, v: &str, vcol: Color32) {
    Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(6.0)).inner_margin(Margin::symmetric(8.0, 5.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(k).font(egui::FontId::monospace(8.5)).color(MUTE));
        ui.label(RichText::new(v).font(theme::mono_bold(11.8)).color(vcol));
    });
}

fn meter_card(ui: &mut Ui, label: &str, val: &str, frac: f32, col: Color32) {
    Frame::none().fill(BG).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(8.0)).inner_margin(Margin::same(8.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).font(egui::FontId::monospace(10.0)).color(DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(val).font(theme::mono_bold(10.0)).color(col));
            });
        });
        let (tr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
        ui.painter().rect_filled(tr, Rounding::same(99.0), Color32::from_rgb(26, 32, 43));
        let w = (tr.width() * frac.clamp(0.01, 1.0)).max(4.0);
        ui.painter().rect_filled(Rect::from_min_size(tr.min, Vec2::new(w, tr.height())), Rounding::same(99.0), col);
    });
}

fn styled_track_slider(
    ui: &mut Ui,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f64,
    accent: Color32,
) -> egui::Response {
    let w = (ui.available_width() - 56.0).clamp(110.0, 280.0);
    let h = 20.0;
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click_and_drag());
    let lo = *range.start();
    let hi = *range.end();
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - (rect.left() + 8.0)) / (rect.width() - 16.0).max(1.0)).clamp(0.0, 1.0);
            let raw = lo + t * (hi - lo);
            let s = step as f32;
            let next = if s > 0.0 { ((raw / s).round() * s).clamp(lo, hi) } else { raw };
            if (next - *val).abs() > 1e-4 {
                *val = next;
                resp.mark_changed();
            }
        }
    }
    let frac = ((*val - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0);
    let track_y = rect.center().y;
    let x0 = rect.left() + 8.0;
    let x1 = rect.right() - 8.0;
    let kx = x0 + frac * (x1 - x0);
    let p = ui.painter();
    p.rect_filled(Rect::from_min_max(Pos2::new(x0, track_y - 3.0), Pos2::new(x1, track_y + 3.0)), Rounding::same(3.0), Color32::from_rgb(7, 10, 15));
    p.rect_stroke(Rect::from_min_max(Pos2::new(x0, track_y - 3.0), Pos2::new(x1, track_y + 3.0)), Rounding::same(3.0), Stroke::new(0.9_f32, LINE_HI));
    if kx > x0 + 1.0 {
        p.rect_filled(Rect::from_min_max(Pos2::new(x0, track_y - 3.0), Pos2::new(kx, track_y + 3.0)), Rounding::same(3.0), accent.linear_multiply(0.85));
    }
    let kc = Pos2::new(kx, track_y);
    p.circle_filled(kc, 7.2, accent.linear_multiply(0.28));
    p.circle_filled(kc, 5.6, Color32::from_rgb(240, 246, 252));
    p.circle_stroke(kc, 5.6, Stroke::new(1.5_f32, accent));
    resp
}

fn draw_servo_gauge(ui: &mut Ui, deg: f32) {
    let h = 82.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(180.0), h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(8.0), Color32::from_rgb(7, 10, 15));
    p.rect_stroke(rect, Rounding::same(8.0), Stroke::new(1.0_f32, LINE));

    let center = Pos2::new(rect.center().x, rect.bottom() - 12.0);
    let rad = (rect.height() - 40.0).min(rect.width() * 0.30).max(32.0);
    let a = deg.clamp(0.0, 180.0);

    // Base semicircle track (180° left -> 0° right)
    let segs = 36usize;
    let mut track_pts = Vec::with_capacity(segs + 1);
    let mut fill_pts = Vec::new();
    for i in 0..=segs {
        let frac = i as f32 / segs as f32;
        let ang_deg = frac * 180.0;
        let theta = std::f32::consts::PI - frac * std::f32::consts::PI;
        let pt = Pos2::new(center.x + rad * theta.cos(), center.y - rad * theta.sin());
        track_pts.push(pt);
        if ang_deg <= a {
            fill_pts.push(pt);
        }
    }
    p.add(egui::Shape::line(track_pts, Stroke::new(4.8_f32, PANEL3)));
    let cur_theta = std::f32::consts::PI - (a / 180.0) * std::f32::consts::PI;
    let tip = Pos2::new(center.x + rad * cur_theta.cos(), center.y - rad * cur_theta.sin());
    fill_pts.push(tip);
    if fill_pts.len() >= 2 {
        p.add(egui::Shape::line(fill_pts, Stroke::new(4.8_f32, ICE)));
    }

    // Major ticks (0, 45, 90, 135, 180)
    for t in [0u16, 45, 90, 135, 180] {
        let th = std::f32::consts::PI - (t as f32 / 180.0) * std::f32::consts::PI;
        let r0 = rad - 6.5;
        let r1 = rad + 5.0;
        p.line_segment(
            [
                Pos2::new(center.x + r0 * th.cos(), center.y - r0 * th.sin()),
                Pos2::new(center.x + r1 * th.cos(), center.y - r1 * th.sin()),
            ],
            Stroke::new(1.1_f32, if t == 90 { GOLD.linear_multiply(0.75) } else { LINE_HI }),
        );
        let lr = rad + 13.5;
        p.text(
            Pos2::new(center.x + lr * th.cos(), center.y - lr * th.sin()),
            Align2::CENTER_CENTER,
            format!("{t}°"),
            egui::FontId::monospace(8.2),
            MUTE,
        );
    }

    // Horn needle + pivot hub
    let n_tip = Pos2::new(center.x + (rad - 2.0) * cur_theta.cos(), center.y - (rad - 2.0) * cur_theta.sin());
    p.line_segment([center, n_tip], Stroke::new(2.4_f32, GOLD));
    p.circle_filled(n_tip, 3.0, ICE);
    p.circle_filled(center, 5.8, PANEL3);
    p.circle_stroke(center, 5.8, Stroke::new(1.2_f32, ICE.linear_multiply(0.8)));
    p.circle_filled(center, 2.2, GOLD);

    let us = (500.0 + a * (1900.0 / 180.0)).round() as u32;
    p.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 8.0),
        Align2::LEFT_TOP,
        "SERVO HORN",
        theme::mono_bold(8.5),
        MUTE,
    );
    p.text(
        Pos2::new(rect.right() - 10.0, rect.top() + 8.0),
        Align2::RIGHT_TOP,
        format!("{a:.0}° · {us} us"),
        theme::mono_bold(9.2),
        ICE,
    );
}

fn draw_sparkline(ui: &mut Ui, vals: &VecDeque<f32>, color: Color32, height: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, Rounding::same(5.0), BG);
    p.rect_stroke(r, Rounding::same(5.0), Stroke::new(1.0_f32, LINE));
    if vals.len() < 2 {
        return;
    }
    let pts: Vec<Pos2> = vals
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = r.left() + 3.0 + (i as f32 / (vals.len() - 1) as f32) * (r.width() - 6.0);
            let y = r.bottom() - 3.0 - v.clamp(0.0, 1.0) * (r.height() - 6.0);
            Pos2::new(x, y)
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.8_f32, color)));
}

fn draw_device_list(ui: &mut Ui, list: &[BoardEntry], empty: &str) {
    if list.is_empty() {
        ui.label(RichText::new(empty).color(AMBER).size(11.0));
        return;
    }
    for d in list {
        Frame::none().fill(PANEL2).stroke(Stroke::new(1.0_f32, LINE)).rounding(Rounding::same(6.0)).inner_margin(Margin::symmetric(8.0, 5.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&d.name).font(theme::mono_bold(10.8)).color(ICE));
                let tag_col = if d.kind == "bootsel" { AMBER } else if d.kind == "cdc" { ICE } else { DIM };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(d.kind.to_ascii_uppercase()).font(egui::FontId::monospace(9.0)).color(tag_col));
                });
            });
            ui.label(RichText::new(format!("VID {} · PID {} · {}", d.vid, d.pid, d.manufacturer)).font(egui::FontId::monospace(9.5)).color(DIM));
        });
    }
}

fn kv(ui: &mut Ui, k: &str, v: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(k).font(egui::FontId::monospace(10.5)).color(DIM));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(v).font(egui::FontId::monospace(10.5)).color(TEXT));
        });
    });
    ui.separator();
}

fn format_rate_khz(rate: u32) -> String {
    match rate {
        16000 => "16 kHz".into(),
        22050 => "22.05 kHz".into(),
        44100 => "44.1 kHz".into(),
        48000 => "48 kHz".into(),
        other if other % 1000 == 0 => format!("{} kHz", other / 1000),
        other => format!("{:.2} kHz", other as f32 / 1000.0),
    }
}

// Tiny safe recursive-descent arithmetic evaluator for REPL (`2 + 3 * 4`).
fn eval_math(src: &str) -> Option<f64> {
    let bytes: Vec<char> = src.chars().filter(|c| !c.is_whitespace()).collect();
    let mut pos = 0usize;
    let v = parse_expr(&bytes, &mut pos)?;
    if pos == bytes.len() && v.is_finite() { Some(v) } else { None }
}
fn parse_expr(s: &[char], p: &mut usize) -> Option<f64> {
    let mut v = parse_term(s, p)?;
    while *p < s.len() && (s[*p] == '+' || s[*p] == '-') {
        let op = s[*p]; *p += 1;
        let r = parse_term(s, p)?;
        v = if op == '+' { v + r } else { v - r };
    }
    Some(v)
}
fn parse_term(s: &[char], p: &mut usize) -> Option<f64> {
    let mut v = parse_factor(s, p)?;
    while *p < s.len() && (s[*p] == '*' || s[*p] == '/') {
        let op = s[*p]; *p += 1;
        let r = parse_factor(s, p)?;
        if op == '/' && r.abs() < 1e-15 {
            return None;
        }
        v = if op == '*' { v * r } else { v / r };
    }
    Some(v)
}
fn parse_factor(s: &[char], p: &mut usize) -> Option<f64> {
    if *p < s.len() && s[*p] == '-' {
        *p += 1;
        return Some(-parse_factor(s, p)?);
    }
    if *p < s.len() && s[*p] == '+' {
        *p += 1;
        return parse_factor(s, p);
    }
    if *p < s.len() && s[*p] == '(' {
        *p += 1;
        let v = parse_expr(s, p)?;
        if *p < s.len() && s[*p] == ')' { *p += 1; return Some(v); }
        return None;
    }
    let start = *p;
    while *p < s.len() && (s[*p].is_ascii_digit() || s[*p] == '.') { *p += 1; }
    if *p == start { return None; }
    let num: String = s[start..*p].iter().collect();
    num.parse::<f64>().ok()
}

fn servo_pulse_us(deg: u16) -> u32 {
    (500.0 + deg.min(180) as f32 * (1900.0 / 180.0)).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servo_pulse_and_clamp_match_50hz_spec() {
        assert_eq!(servo_pulse_us(0), 500);
        assert_eq!(servo_pulse_us(90), 1450);
        assert_eq!(servo_pulse_us(180), 2400);
        assert_eq!(servo_pulse_us(270), 2400);
        let mut pc = PinCtrlState::new();
        pc.set_servo(240);
        assert_eq!(pc.servo_deg, 180);
        assert_eq!(pc.servo_us(), 2400);
    }

    #[test]
    fn repl_math_handles_precedence_and_div_zero() {
        assert_eq!(eval_math("2 + 3 * 4"), Some(14.0));
        assert_eq!(eval_math("(10 - 2) / 4"), Some(2.0));
        assert_eq!(eval_math("+7 - -3"), Some(10.0));
        assert_eq!(eval_math("5 / 0"), None);
        assert_eq!(eval_math("1 + "), None);
    }

    #[test]
    fn i2s_rate_formats_precisely() {
        assert_eq!(format_rate_khz(44100), "44.1 kHz");
        assert_eq!(format_rate_khz(22050), "22.05 kHz");
        assert_eq!(format_rate_khz(48000), "48 kHz");
        assert_eq!(format_rate_khz(16000), "16 kHz");
    }
}
