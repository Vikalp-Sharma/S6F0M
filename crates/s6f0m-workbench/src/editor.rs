//! Pure-Rust S6F0M syntax highlighter, formatter, comment toggle, and gutter helpers.

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId};

use crate::theme::{TEXT, TK_COM, TK_FN, TK_FOG, TK_KW, TK_NUM, TK_OP, TK_PIN, TK_STR};

fn is_keyword(w: &str) -> bool {
    matches!(
        w.to_ascii_lowercase().as_str(),
        "state" | "setup" | "start" | "pool" | "forever" | "fog" | "use" | "hold" | "let" | "var"
            | "craft" | "fn" | "func" | "def" | "set" | "when" | "if" | "else" | "elif"
            | "otherwise" | "ring" | "repeat" | "as" | "during" | "while" | "until" | "loop"
            | "halt" | "break" | "skip" | "continue" | "give" | "return" | "and" | "or" | "not"
    )
}

fn is_pin_or_const(w: &str) -> bool {
    matches!(
        w.to_ascii_lowercase().as_str(),
        "d0" | "d1" | "d2" | "d3" | "d4" | "d5" | "d6" | "d7" | "d8" | "d9" | "d10"
            | "a0" | "a1" | "a2" | "a3" | "sda" | "scl" | "tx" | "rx" | "sck" | "miso" | "mosi"
            | "neopwr" | "neo_pwr" | "neopix" | "neopixel" | "led" | "ledr" | "ledg" | "ledb"
            | "look" | "drive" | "rise" | "fall" | "input" | "output" | "pullup" | "pulldown"
            | "up" | "down" | "true" | "false" | "yes" | "no" | "on" | "off" | "high" | "low"
    )
}

fn is_builtin(w: &str) -> bool {
    matches!(
        w.to_ascii_lowercase().as_str(),
        "knot" | "lume" | "grab" | "flip" | "blink" | "blinkled" | "glow" | "dim" | "fade"
            | "tint" | "rgb" | "rgboff" | "neo" | "neooff" | "sense" | "analog" | "adc"
            | "volt" | "voltage" | "mv" | "fever" | "temp" | "celsius" | "rest" | "wait"
            | "sleep" | "delay" | "tick" | "millis" | "ms" | "mote" | "micros" | "us"
            | "reboot" | "reset" | "restart" | "yell" | "print" | "say" | "println" | "log"
            | "uartopen" | "serialopen" | "uartput" | "serialput" | "uartget" | "serialget"
            | "uarttext" | "serialtext" | "wire" | "i2cinit" | "i2cnew" | "tell" | "i2cwrite"
            | "fetch" | "i2cread" | "hear" | "i2craw" | "ping" | "i2cping" | "sniff" | "i2cscan"
            | "spinew" | "spiinit" | "spixfer" | "spisend" | "neoset" | "pixinit" | "neopaint"
            | "pixset" | "neoshow" | "pixshow" | "neoclear" | "pixclear" | "neobright"
            | "pixbright" | "count" | "len" | "size" | "push" | "append" | "add" | "whole"
            | "int" | "trunc" | "real" | "float" | "num" | "text" | "str" | "string" | "bind"
            | "clamp" | "limit" | "mix" | "lerp" | "roll" | "random" | "sow" | "seed" | "root"
            | "sqrt" | "sine" | "sin" | "cosine" | "cos" | "pwm" | "read" | "write" | "toggle"
            | "mode" | "halo" | "beacon" | "pxlpin" | "pxlraw" | "pxlwrite" | "pxlshow"
            | "pxlcolor" | "pxloff" | "pxlrgb" | "pwmwrite" | "pwmcolor" | "pwmoff" | "pwmrgb"
            | "pwmcustom" | "begin" | "readtempc" | "servo" | "servooff" | "servowrite"
            | "servoangle" | "turn" | "servodetach" | "servostop" | "attach" | "center"
            | "steer" | "sweep" | "detach"
    )
}

fn is_fog_name(w: &str) -> bool {
    matches!(w, "Halo" | "Beacon" | "Npxlm" | "Thermo" | "Servo")
}

pub fn highlight_job(text: &str, font_size: f32, _err_line: u32, _cur_line: usize) -> LayoutJob {
    let mut job = LayoutJob::default();
    let font = FontId::monospace(font_size);
    let make_fmt = |color: Color32, line_bg: Color32| TextFormat {
        font_id: font.clone(),
        color,
        background: line_bg,
        ..Default::default()
    };

    let total_lines = text.split('\n').count();
    for (idx, line) in text.split('\n').enumerate() {
        let _ln = idx + 1;
        let line_bg = Color32::TRANSPARENT;
        let bytes = line.as_bytes();
        let n = bytes.len();
        let mut i = 0;
        while i < n {
            let b = bytes[i];
            if b == b'#' || (b == b'/' && i + 1 < n && bytes[i + 1] == b'/') {
                job.append(&line[i..], 0.0, make_fmt(TK_COM, line_bg));
                break;
            }
            if b == b'"' {
                let mut j = i + 1;
                while j < n && bytes[j] != b'"' {
                    if bytes[j] == b'\\' && j + 1 < n {
                        j += 2;
                    } else {
                        j += 1;
                    }
                }
                if j < n {
                    j += 1;
                }
                job.append(&line[i..j], 0.0, make_fmt(TK_STR, line_bg));
                i = j;
                continue;
            }
            if b.is_ascii_digit() {
                let mut k = i + 1;
                if b == b'0' && k < n && matches!(bytes[k], b'x' | b'X' | b'b' | b'B') {
                    k += 1;
                    while k < n && (bytes[k].is_ascii_hexdigit() || bytes[k] == b'_') {
                        k += 1;
                    }
                } else {
                    while k < n && (bytes[k].is_ascii_digit() || bytes[k] == b'.' || bytes[k] == b'_') {
                        k += 1;
                    }
                }
                while k < n && bytes[k].is_ascii_alphabetic() {
                    k += 1;
                }
                job.append(&line[i..k], 0.0, make_fmt(TK_NUM, line_bg));
                i = k;
                continue;
            }
            if b.is_ascii_alphabetic() || b == b'_' {
                let mut m = i + 1;
                while m < n && (bytes[m].is_ascii_alphanumeric() || bytes[m] == b'_') {
                    m += 1;
                }
                let w = &line[i..m];
                let col = if is_keyword(w) {
                    TK_KW
                } else if is_pin_or_const(w) {
                    TK_PIN
                } else if is_builtin(w) {
                    TK_FN
                } else if is_fog_name(w) {
                    TK_FOG
                } else {
                    TEXT
                };
                job.append(w, 0.0, make_fmt(col, line_bg));
                i = m;
                continue;
            }
            // Advance one UTF-8 character safely
            let ch_len = line[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            let s = &line[i..i + ch_len];
            let col = if ch_len == 1 && "=<>!+-*/%&|^~".as_bytes().contains(&b) {
                TK_OP
            } else {
                TEXT
            };
            job.append(s, 0.0, make_fmt(col, line_bg));
            i += ch_len;
        }
        if idx + 1 < total_lines {
            job.append("\n", 0.0, make_fmt(TEXT, line_bg));
        }
    }
    job
}

pub fn format_code(src: &str) -> String {
    let mut depth = 0usize;
    let mut out = Vec::new();
    for raw in src.replace("\r\n", "\n").split('\n') {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            out.push(String::new());
            continue;
        }
        let is_comment = trimmed.starts_with('#') || trimmed.starts_with("//");
        if !is_comment && trimmed.starts_with('}') {
            depth = depth.saturating_sub(1);
        }
        out.push(format!("{}{}", "  ".repeat(depth), trimmed));
        if !is_comment {
            let mut in_str = false;
            let mut esc = false;
            let mut opens = 0isize;
            let mut closes = 0isize;
            let mut prev = '\0';
            for ch in trimmed.chars() {
                if in_str {
                    if esc {
                        esc = false;
                    } else if ch == '\\' {
                        esc = true;
                    } else if ch == '"' {
                        in_str = false;
                    }
                    continue;
                }
                if ch == '#' || (prev == '/' && ch == '/') {
                    break;
                }
                if ch == '"' {
                    in_str = true;
                } else if ch == '{' {
                    opens += 1;
                } else if ch == '}' {
                    closes += 1;
                }
                prev = ch;
            }
            let mut net = opens - closes;
            if trimmed.starts_with('}') {
                net += 1;
            }
            depth = (depth as isize + net).max(0) as usize;
        }
    }
    out.join("\n")
}

pub fn toggle_comment_line(src: &str, line_1based: usize) -> String {
    let mut lines: Vec<String> = src.split('\n').map(|s| s.to_string()).collect();
    if line_1based == 0 || line_1based > lines.len() {
        return src.to_string();
    }
    let idx = line_1based - 1;
    let raw = &lines[idx];
    let lead_len = raw.len() - raw.trim_start().len();
    let lead = &raw[..lead_len];
    let rest = &raw[lead_len..];
    if rest.starts_with("# ") {
        lines[idx] = format!("{lead}{}", &rest[2..]);
    } else if rest.starts_with('#') {
        lines[idx] = format!("{lead}{}", &rest[1..]);
    } else if rest.starts_with("// ") {
        lines[idx] = format!("{lead}{}", &rest[3..]);
    } else if rest.starts_with("//") {
        lines[idx] = format!("{lead}{}", &rest[2..]);
    } else if !rest.is_empty() {
        lines[idx] = format!("{lead}# {rest}");
    }
    lines.join("\n")
}

pub fn cursor_line_col(text: &str, char_pos: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut col = 1usize;
    for (i, ch) in text.chars().enumerate() {
        if i >= char_pos {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

pub fn byte_offset_of_line(text: &str, line_1based: usize) -> usize {
    if line_1based <= 1 {
        return 0;
    }
    let mut line = 1usize;
    for (i, ch) in text.char_indices() {
        if ch == '\n' {
            line += 1;
            if line == line_1based {
                return i + 1;
            }
        }
    }
    text.len()
}

pub fn char_offset_of_line(text: &str, line_1based: usize) -> usize {
    let b = byte_offset_of_line(text, line_1based);
    text[..b].chars().count()
}

// ---------------------------------------------------------------------------
// Live Autocomplete + Learned Preference Ranking Engine
// ---------------------------------------------------------------------------

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AcPrefMode {
    Smart,   // Learned frequency first, then balanced
    Easy,    // Prefers beginner aliases (Setup/Forever/let/println/neo/rgb/sleep)
    Classic, // Prefers classic S6F0M words (State/Pool/hold/yell/tint/rest)
    Funcs,   // Prefers function & Fog calls with parameter hints
}

impl AcPrefMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Smart => "Smart",
            Self::Easy => "Easy",
            Self::Classic => "Classic",
            Self::Funcs => "Funcs",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s {
            "easy" => Self::Easy,
            "classic" => Self::Classic,
            "funcs" => Self::Funcs,
            _ => Self::Smart,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Smart => "smart",
            Self::Easy => "easy",
            Self::Classic => "classic",
            Self::Funcs => "funcs",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AcCandidate {
    pub label: String,
    pub insert: String,
    pub kind: &'static str, // EASY, FN, KW, PIN, FOG, VAR
    pub desc: &'static str,
    pub score: i32,
    pub freq: u32,
}

#[derive(Clone, Debug)]
pub struct AutoCompletePrefs {
    pub enabled: bool,
    pub mode: AcPrefMode,
    pub freq: HashMap<String, u32>,
}

impl Default for AutoCompletePrefs {
    fn default() -> Self {
        Self { enabled: true, mode: AcPrefMode::Smart, freq: HashMap::new() }
    }
}

impl AutoCompletePrefs {
    pub fn load(config_dir: &Path) -> Self {
        let path = config_dir.join("autocomplete.json");
        let Ok(raw) = fs::read_to_string(path) else { return Self::default(); };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else { return Self::default(); };
        let enabled = v.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true);
        let mode = v.get("mode").and_then(|x| x.as_str()).map(AcPrefMode::from_str).unwrap_or(AcPrefMode::Smart);
        let mut freq = HashMap::new();
        if let Some(obj) = v.get("freq").and_then(|x| x.as_object()) {
            for (k, n) in obj {
                if let Some(u) = n.as_u64() {
                    freq.insert(k.clone(), u as u32);
                }
            }
        }
        Self { enabled, mode, freq }
    }

    pub fn save(&self, config_dir: &Path) {
        let _ = fs::create_dir_all(config_dir);
        let v = serde_json::json!({
            "enabled": self.enabled,
            "mode": self.mode.as_str(),
            "freq": self.freq,
        });
        let _ = fs::write(config_dir.join("autocomplete.json"), v.to_string());
    }

    pub fn record_accept(&mut self, label: &str, config_dir: &Path) {
        let e = self.freq.entry(label.to_string()).or_insert(0);
        *e = e.saturating_add(1);
        self.save(config_dir);
    }
}

const AC_DICT: &[(&str, &str, &str, &str)] = &[
    // (label, insert, kind, desc)
    // Easy aliases & blocks
    ("Setup", "Setup {\n  \n}", "EASY", "Run once at startup"),
    ("Forever", "Forever {\n  \n}", "EASY", "Repeat loop forever"),
    ("let", "let ", "EASY", "Declare variable"),
    ("fn", "fn name() {\n  \n}", "EASY", "Define helper function"),
    ("if", "if  {\n  \n}", "EASY", "Conditional branch"),
    ("elif", "elif  {\n  \n}", "EASY", "Else-if branch"),
    ("otherwise", "otherwise {\n  \n}", "EASY", "Fallback branch"),
    ("repeat", "repeat 3 as i {\n  \n}", "EASY", "Repeat N times"),
    ("while", "while  {\n  \n}", "EASY", "Loop while true"),
    ("until", "until  {\n  \n}", "EASY", "Loop until true"),
    ("println", "println()", "EASY", "Print line to console"),
    ("print", "print()", "EASY", "Print to console"),
    ("say", "say()", "EASY", "Print message"),
    ("sleep", "sleep(500)", "EASY", "Wait milliseconds"),
    ("wait", "wait(500)", "EASY", "Wait milliseconds"),
    ("delay", "delay(500)", "EASY", "Wait milliseconds"),
    ("neo", "neo(0, 255, 180)", "EASY", "Onboard NeoPixel (0..255)"),
    ("neooff", "neooff()", "EASY", "Turn off onboard NeoPixel"),
    ("rgb", "rgb(80, 0, 100)", "EASY", "Onboard PWM RGB (0..100%)"),
    ("rgboff", "rgboff()", "EASY", "Turn off onboard RGB LED"),
    ("blinkled", "blinkled(2, 150, 150)", "EASY", "Blink onboard blue LEDB"),
    ("on", "on(D0)", "EASY", "Drive pin HIGH"),
    ("off", "off(D0)", "EASY", "Drive pin LOW"),
    ("mode", "mode(D0, output)", "EASY", "Set pin direction"),
    ("read", "read(D0)", "EASY", "Read digital input"),
    ("write", "write(D0, 1)", "EASY", "Write digital output"),
    ("toggle", "toggle(D0)", "EASY", "Flip output pin"),
    ("pwm", "pwm(D0, 50)", "EASY", "1 kHz PWM duty 0..100%"),
    ("adc", "adc(D0)", "EASY", "12-bit analog 0..4095"),
    ("mv", "mv(D0)", "EASY", "Analog millivolts 0..3300"),
    ("temp", "temp()", "EASY", "RP2040 die temp (°C)"),
    ("millis", "millis()", "EASY", "Milliseconds since boot"),
    ("micros", "micros()", "EASY", "Microseconds since boot"),
    ("reset", "reset()", "EASY", "Reboot RP2040"),
    ("len", "len()", "EASY", "Length of list/string"),
    ("append", "append(, )", "EASY", "Append item to list"),
    ("clamp", "clamp(v, 0, 100)", "EASY", "Clamp number to range"),
    ("lerp", "lerp(a, b, 0.5)", "EASY", "Linear interpolate"),
    ("random", "random(100)", "EASY", "Random integer 0..n"),
    ("return", "return ", "EASY", "Return value"),
    ("break", "break", "EASY", "Exit loop"),
    ("continue", "continue", "EASY", "Skip to next iteration"),
    // Classic S6F0M keywords & natives
    ("State", "State {\n  \n}", "KW", "Classic startup block"),
    ("Pool", "Pool {\n  \n}", "KW", "Classic main loop block"),
    ("hold", "hold ", "KW", "Classic variable decl"),
    ("craft", "craft name() {\n  \n}", "KW", "Classic helper function"),
    ("when", "when  {\n  \n}", "KW", "Classic conditional"),
    ("ring", "ring 3 as step {\n  \n}", "KW", "Classic repeat loop"),
    ("give", "give ", "KW", "Classic return"),
    ("halt", "halt", "KW", "Classic break"),
    ("skip", "skip", "KW", "Classic continue"),
    ("use", "use Npxlm", "KW", "Import Fog library"),
    ("Fog", "Fog MyFog {\n  craft helper() {\n    \n  }\n}", "KW", "Declare Fog library"),
    ("yell", "yell()", "FN", "Classic console print"),
    ("rest", "rest(500)", "FN", "Classic sleep ms"),
    ("knot", "knot(D0, drive)", "FN", "Classic pin mode"),
    ("lume", "lume(D0, 1)", "FN", "Classic digital write"),
    ("grab", "grab(D0)", "FN", "Classic digital read"),
    ("flip", "flip(D0)", "FN", "Classic pin toggle"),
    ("blink", "blink(LEDB, 3, 150, 150)", "FN", "Blink sequence"),
    ("glow", "glow(D0, 50)", "FN", "Classic PWM 0..100%"),
    ("dim", "dim(D0)", "FN", "Set PWM to 0%"),
    ("fade", "fade(D0, 0, 100, 800)", "FN", "Blocking PWM ramp"),
    ("tint", "tint(50, 0, 100)", "FN", "Classic onboard RGB"),
    ("sense", "sense(D0)", "FN", "Classic 12-bit ADC"),
    ("volt", "volt(D0)", "FN", "Classic millivolts"),
    ("fever", "fever()", "FN", "Classic die temp (°C)"),
    ("tick", "tick()", "FN", "Classic millis"),
    ("mote", "mote()", "FN", "Classic micros"),
    ("reboot", "reboot()", "FN", "System reset"),
    // I2C / SPI / NeoPixel / Math
    ("i2cinit", "i2cinit(D4, D5, 100k)", "FN", "Open-drain I2C on D4/D5"),
    ("i2cscan", "i2cscan()", "FN", "Scan I2C bus -> list"),
    ("i2cwrite", "i2cwrite(0x3C, 0x00)", "FN", "Write I2C bytes"),
    ("i2cread", "i2cread(0x18, 0x05, 2)", "FN", "Read I2C registers"),
    ("i2cping", "i2cping(0x18)", "FN", "Check I2C ACK"),
    ("wire", "wire(D4, D5, 100k)", "FN", "Classic I2C init"),
    ("sniff", "sniff()", "FN", "Classic I2C scan"),
    ("tell", "tell(0x3C, 0x00)", "FN", "Classic I2C write"),
    ("fetch", "fetch(0x18, 0x05, 2)", "FN", "Classic I2C register read"),
    ("spiinit", "spiinit(D8, D9, D10, 1000k)", "FN", "SPI0 on D8/D9/D10"),
    ("spisend", "spisend(0xFF)", "FN", "Transfer 1 SPI byte"),
    ("spinew", "spinew(D8, D9, D10, 1000k)", "FN", "Classic SPI0 init"),
    ("spixfer", "spixfer(0xFF)", "FN", "Classic SPI0 transfer"),
    ("uartopen", "uartopen(D6, D7, 115200)", "FN", "UART0 on D6/D7"),
    ("uarttext", "uarttext(\"hi\")", "FN", "Write UART text"),
    ("neoset", "neoset(NEOPIX, 1)", "FN", "Init WS2812 PIO strip"),
    ("neopaint", "neopaint(NEOPIX, 0, 255, 0, 0)", "FN", "Paint WS2812 pixel"),
    ("neoshow", "neoshow(NEOPIX)", "FN", "Latch WS2812 frame"),
    ("neoclear", "neoclear(NEOPIX)", "FN", "Clear WS2812 strip"),
    ("neobright", "neobright(NEOPIX, 40)", "FN", "WS2812 brightness %"),
    ("whole", "whole()", "FN", "Truncate to integer"),
    ("real", "real()", "FN", "Convert to float"),
    ("text", "text()", "FN", "Convert to string"),
    ("bind", "bind(v, 0, 100)", "FN", "Clamp value"),
    ("mix", "mix(a, b, 0.5)", "FN", "Interpolate"),
    ("sine", "sine(90)", "FN", "Sine in degrees"),
    ("cosine", "cosine(0)", "FN", "Cosine in degrees"),
    ("sqrt", "sqrt()", "FN", "Square root"),
    // Fogs & Npxlm crafts
    ("Npxlm", "Npxlm", "FOG", "NPXLM NeoPixel + RGB Fog"),
    ("Halo", "Halo", "FOG", "Rainbow NeoPixel Fog"),
    ("Beacon", "Beacon", "FOG", "LED blink helper Fog"),
    ("Thermo", "Thermo", "FOG", "MCP9808 I2C sensor Fog"),
    ("Servo", "Servo", "FOG", "50 Hz hobby servo Fog"),
    ("servo", "servo(D10, 90)", "FN", "50 Hz servo 0..180°"),
    ("servooff", "servooff(D10)", "FN", "Detach servo & free slice"),
    ("servowrite", "servowrite(D10, 90)", "EASY", "Alias for servo()"),
    ("turn", "turn(D10, 90)", "EASY", "Alias for servo()"),
    ("servodetach", "servodetach(D10)", "EASY", "Alias for servooff()"),
    ("attach", "attach(D10)", "FOG", "Attach servo at 90°"),
    ("center", "center(D10)", "FOG", "Center servo to 90°"),
    ("steer", "steer(D10, 90)", "FOG", "Clamped servo angle"),
    ("sweep", "sweep(D10, 0, 180, 15ms)", "FOG", "Sweep servo smoothly"),
    ("detach", "detach(D10)", "FOG", "Detach Servo Fog pin"),
    ("during", "during x < 10 {\n  \n}", "KW", "Classic while loop"),
    ("loop", "loop {\n  \n}", "KW", "Infinite loop"),
    ("else", "else {\n  \n}", "EASY", "Fallback branch"),
    ("set", "set x = ", "KW", "Assign variable"),
    ("LED", "LED", "PIN", "Alias for LEDR (GPIO17)"),
    ("NEOPIXEL", "NEOPIXEL", "PIN", "Alias for NEOPIX (GPIO12)"),
    ("A0", "A0", "PIN", "Alias for D0 (ADC0)"),
    ("A1", "A1", "PIN", "Alias for D1 (ADC1)"),
    ("A2", "A2", "PIN", "Alias for D2 (ADC2)"),
    ("A3", "A3", "PIN", "Alias for D3 (ADC3)"),
    ("true", "true", "PIN", "Boolean 1"),
    ("false", "false", "PIN", "Boolean 0"),
    ("high", "high", "PIN", "Digital HIGH (1)"),
    ("low", "low", "PIN", "Digital LOW (0)"),
    ("pxlcolor", "pxlcolor(\"cyan\")", "FOG", "Named NeoPixel color"),
    ("pxlwrite", "pxlwrite(100, 50, 0)", "FOG", "NeoPixel RGB 0..100%"),
    ("pxlraw", "pxlraw(0, 255, 180)", "FOG", "NeoPixel raw 0..255"),
    ("pxlrgb", "pxlrgb(5, 2)", "FOG", "NeoPixel hue rainbow"),
    ("pxloff", "pxloff()", "FOG", "NeoPixel off"),
    ("pwmcolor", "pwmcolor(\"red\")", "FOG", "Named RGB LED color"),
    ("pwmwrite", "pwmwrite(80, 10, 50)", "FOG", "RGB LED 0..100%"),
    ("pwmrgb", "pwmrgb(5, 2)", "FOG", "RGB LED hue rainbow"),
    ("pwmoff", "pwmoff()", "FOG", "RGB LED off"),
    ("halo", "halo(NEOPIX, 1, tick() * 0.2)", "FOG", "Paint rainbow buffer"),
    ("beacon", "beacon(LEDB, 3, 120, 120)", "FOG", "Blink helper"),
    ("readtempc", "readtempc()", "FOG", "MCP9808 temperature (°C)"),
    // Pins & modes
    ("D0", "D0", "PIN", "GPIO26 · ADC0 · PWM5A"),
    ("D1", "D1", "PIN", "GPIO27 · ADC1 · PWM5B"),
    ("D2", "D2", "PIN", "GPIO28 · ADC2 · PWM6A"),
    ("D3", "D3", "PIN", "GPIO29 · ADC3 · PWM6B"),
    ("D4", "D4", "PIN", "GPIO6 · I2C1 SDA"),
    ("D5", "D5", "PIN", "GPIO7 · I2C1 SCL"),
    ("D6", "D6", "PIN", "GPIO0 · UART0 TX"),
    ("D7", "D7", "PIN", "GPIO1 · UART0 RX"),
    ("D8", "D8", "PIN", "GPIO2 · SPI0 SCK"),
    ("D9", "D9", "PIN", "GPIO4 · SPI0 MISO"),
    ("D10", "D10", "PIN", "GPIO3 · SPI0 MOSI"),
    ("LEDR", "LEDR", "PIN", "Onboard Red LED (GPIO17)"),
    ("LEDG", "LEDG", "PIN", "Onboard Green LED (GPIO16)"),
    ("LEDB", "LEDB", "PIN", "Onboard Blue LED (GPIO25)"),
    ("NEOPIX", "NEOPIX", "PIN", "Onboard WS2812 (GPIO12)"),
    ("output", "output", "PIN", "Output mode"),
    ("input", "input", "PIN", "Input mode"),
    ("pullup", "pullup", "PIN", "Pull-up input mode"),
    ("pulldown", "pulldown", "PIN", "Pull-down input mode"),
    ("drive", "drive", "PIN", "Classic output mode"),
    ("look", "look", "PIN", "Classic input mode"),
    ("rise", "rise", "PIN", "Classic pull-up mode"),
    ("fall", "fall", "PIN", "Classic pull-down mode"),
];

/// Extract identifier prefix immediately before `cursor_char`.
/// Returns `(start_char_idx, prefix_str)`.
pub fn word_prefix_at(text: &str, cursor_char: usize) -> (usize, String) {
    let chars: Vec<char> = text.chars().collect();
    let cur = cursor_char.min(chars.len());
    let mut start = cur;
    while start > 0 && (chars[start - 1].is_ascii_alphanumeric() || chars[start - 1] == '_') {
        start -= 1;
    }
    let prefix: String = chars[start..cur].iter().collect();
    (start, prefix)
}

/// Collect user-defined `let`/`hold`/`fn`/`craft` symbols from current buffer.
fn extract_buffer_symbols(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with('#') || t.starts_with("//") {
            continue;
        }
        let toks: Vec<&str> = t.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').filter(|s| !s.is_empty()).collect();
        if toks.len() >= 2 && matches!(toks[0], "let" | "hold" | "fn" | "craft") {
            let name = toks[1];
            if seen.insert(name.to_string()) {
                out.push(name.to_string());
            }
        }
    }
    out
}

pub fn rank_completions(
    code: &str,
    prefix: &str,
    prefs: &AutoCompletePrefs,
    limit: usize,
) -> Vec<AcCandidate> {
    if !prefs.enabled || prefix.is_empty() {
        return Vec::new();
    }
    let p_low = prefix.to_ascii_lowercase();
    let mut results = Vec::new();
    let mut seen = HashSet::new();

    for &(label, insert, kind, desc) in AC_DICT {
        let l_low = label.to_ascii_lowercase();
        if !l_low.starts_with(&p_low) || l_low == p_low {
            continue;
        }
        if !seen.insert(l_low.clone()) {
            continue;
        }
        let freq = prefs.freq.get(label).copied().unwrap_or(0);
        let mut score = 100 - (label.len().saturating_sub(prefix.len()) as i32 * 2);
        if label.starts_with(prefix) {
            score += 18; // case-exact bonus
        }
        score += (freq.min(50) as i32) * 16;
        match prefs.mode {
            AcPrefMode::Smart => {
                if kind == "EASY" { score += 10; }
                if kind == "FOG" { score += 4; }
            }
            AcPrefMode::Easy => {
                if kind == "EASY" { score += 60; }
                if kind == "KW" { score -= 12; }
            }
            AcPrefMode::Classic => {
                if kind == "KW" || kind == "FN" { score += 55; }
                if kind == "EASY" { score -= 15; }
            }
            AcPrefMode::Funcs => {
                if kind == "FN" || kind == "FOG" { score += 60; }
            }
        }
        results.push(AcCandidate {
            label: label.to_string(),
            insert: insert.to_string(),
            kind,
            desc,
            score,
            freq,
        });
    }

    for sym in extract_buffer_symbols(code) {
        let s_low = sym.to_ascii_lowercase();
        if s_low.starts_with(&p_low) && s_low != p_low && seen.insert(s_low) {
            let freq = prefs.freq.get(&sym).copied().unwrap_or(0);
            results.push(AcCandidate {
                label: sym.clone(),
                insert: sym,
                kind: "VAR",
                desc: "Symbol in current file",
                score: 124 + (freq.min(50) as i32) * 16,
                freq,
            });
        }
    }

    results.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
    results.truncate(limit);
    results
}

pub fn apply_completion(text: &str, start_char: usize, end_char: usize, insert: &str) -> (String, usize) {
    let chars: Vec<char> = text.chars().collect();
    let s = start_char.min(chars.len());
    let e = end_char.min(chars.len()).max(s);
    let mut out = String::with_capacity(text.len() + insert.len());
    for ch in &chars[..s] { out.push(*ch); }
    out.push_str(insert);
    for ch in &chars[e..] { out.push(*ch); }
    // Place cursor inside `()` when completing an empty call, or after `insert`.
    let caret_offset = if let Some(idx) = insert.find("()") {
        insert[..idx].chars().count() + 1
    } else if let Some(idx) = insert.find("  {") {
        insert[..idx].chars().count() + 1
    } else {
        insert.chars().count()
    };
    (out, s + caret_offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autocomplete_respects_mode_and_learned_preference() {
        let mut prefs = AutoCompletePrefs::default();
        // Default Smart favors Easy aliases like `neo`
        let r = rank_completions("", "ne", &prefs, 5);
        assert!(r.iter().any(|c| c.label == "neo"));
        assert!(r.iter().any(|c| c.label == "neoset"));

        // Teach preference for `neoshow` -> must jump to #1!
        prefs.freq.insert("neoshow".into(), 10);
        let r2 = rank_completions("", "ne", &prefs, 5);
        assert_eq!(r2[0].label, "neoshow");

        // Classic mode boosts `State` above `Setup`
        prefs.mode = AcPrefMode::Classic;
        let r3 = rank_completions("", "S", &prefs, 5);
        assert_eq!(r3[0].label, "State");

        // Easy mode boosts `Setup` above `State`
        prefs.mode = AcPrefMode::Easy;
        let r4 = rank_completions("", "S", &prefs, 5);
        assert_eq!(r4[0].label, "Setup");
    }

    #[test]
    fn autocomplete_finds_buffer_symbols_and_places_cursor() {
        let src = "let sensorval = 42\nSetup {\n  sen";
        let prefs = AutoCompletePrefs::default();
        let r = rank_completions(src, "sen", &prefs, 5);
        assert!(r.iter().any(|c| c.label == "sensorval" && c.kind == "VAR"));
        let (out, caret) = apply_completion("pr", 0, 2, "println()");
        assert_eq!(out, "println()");
        assert_eq!(caret, 8);
    }
}
