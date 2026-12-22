//! Embedded offline catalog, pinout metadata, snippets, and reference docs.

pub const DEFAULT_SOURCE: &str = include_str!("../../../examples/rgb.s6");
pub const VERSION: &str = "0.5.0";

pub struct ExampleDef {
    pub file: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    pub tag: &'static str,
    pub content: &'static str,
}

pub const EXAMPLES: &[ExampleDef] = &[
    ExampleDef {
        file: "rgb.s6",
        title: "RGB PWM Mix",
        desc: "Smooth 3-channel active-LOW PWM rainbow on onboard LEDR/LEDG/LEDB.",
        tag: "PWM",
        content: include_str!("../../../examples/rgb.s6"),
    },
    ExampleDef {
        file: "npxlm.s6",
        title: "NPXLM Suite",
        desc: "Onboard NeoPixel + PWM RGB named colours & hue rainbows using Npxlm Fog.",
        tag: "FOG",
        content: include_str!("../../../examples/npxlm.s6"),
    },
    ExampleDef {
        file: "blink.s6",
        title: "LED Blink",
        desc: "Toggle onboard blue LEDB (GPIO25) with logical active-LOW handling.",
        tag: "GPIO",
        content: include_str!("../../../examples/blink.s6"),
    },
    ExampleDef {
        file: "easy.s6",
        title: "Easy Syntax",
        desc: "Beginner aliases: Setup, Forever, let, on(), off(), print(), sleep().",
        tag: "EASY",
        content: include_str!("../../../examples/easy.s6"),
    },
    ExampleDef {
        file: "adc.s6",
        title: "ADC Voltage",
        desc: "Read 12-bit analog input on A0/D0, compute mV, and drive LEDB PWM.",
        tag: "ADC",
        content: include_str!("../../../examples/adc.s6"),
    },
    ExampleDef {
        file: "halo.s6",
        title: "Halo NeoPixel",
        desc: "Rotating rainbow on onboard WS2812 (NEOPIX/GPIO12 + NEOPWR/GPIO11).",
        tag: "PIO",
        content: include_str!("../../../examples/halo.s6"),
    },
    ExampleDef {
        file: "halo8.s6",
        title: "8-LED Strip",
        desc: "Drive 8 external WS2812 pixels on D0 with Halo Fog at 35% brightness.",
        tag: "PIO",
        content: include_str!("../../../examples/halo8.s6"),
    },
    ExampleDef {
        file: "thermo.s6",
        title: "I2C Thermo",
        desc: "Read MCP9808-style temperature sensor at 0x18 via Thermo Fog.",
        tag: "I2C",
        content: include_str!("../../../examples/thermo.s6"),
    },
    ExampleDef {
        file: "servo.s6",
        title: "Servo Sweep",
        desc: "Sweep SG90 / MG90 servo on D10 (GPIO3) at 50 Hz (500..2400 us) via Servo Fog.",
        tag: "SERVO",
        content: include_str!("../../../examples/servo.s6"),
    },
];

pub const PIN_ORDER: &[&str] = &[
    "D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9", "D10",
];

pub const LEFT_PADS: &[&str] = &["D0", "D1", "D2", "D3", "D4", "D5", "D6"];
pub const RIGHT_PADS: &[&str] = &["5V", "GND", "3V3", "D10", "D9", "D8", "D7"];

pub struct PinMeta {
    pub name: &'static str,
    pub gpio: &'static str,
    pub caps: &'static str,
    pub snips: &'static [(&'static str, &'static str)],
}

pub const PINS_META: &[PinMeta] = &[
    PinMeta { name: "D0", gpio: "GPIO26", caps: "ADC0 · PWM5A · I2C1 SDA (alt)", snips: &[("on", "on(D0)"), ("pwm", "pwm(D0, 50)"), ("adc", "adc(D0)")] },
    PinMeta { name: "D1", gpio: "GPIO27", caps: "ADC1 · PWM5B · I2C1 SCL (alt)", snips: &[("on", "on(D1)"), ("pwm", "pwm(D1, 50)"), ("adc", "adc(D1)")] },
    PinMeta { name: "D2", gpio: "GPIO28", caps: "ADC2 · PWM6A · I2C0 SDA (alt)", snips: &[("on", "on(D2)"), ("pwm", "pwm(D2, 50)"), ("adc", "adc(D2)")] },
    PinMeta { name: "D3", gpio: "GPIO29", caps: "ADC3 · PWM6B · I2C0 SCL (alt)", snips: &[("on", "on(D3)"), ("pwm", "pwm(D3, 50)"), ("adc", "adc(D3)")] },
    PinMeta { name: "D4", gpio: "GPIO6", caps: "I2C1 SDA · PWM3A · Software I2C default", snips: &[("i2c", "i2cinit(D4, D5, 100k)"), ("scan", "i2cscan()")] },
    PinMeta { name: "D5", gpio: "GPIO7", caps: "I2C1 SCL · PWM3B · Software I2C default", snips: &[("i2c", "i2cinit(D4, D5, 100k)"), ("on", "on(D5)")] },
    PinMeta { name: "D6", gpio: "GPIO0", caps: "UART0 TX · PWM0A (shared w/ LEDG)", snips: &[("uart", "uartopen(D6, D7, 115200)"), ("on", "on(D6)")] },
    PinMeta { name: "D7", gpio: "GPIO1", caps: "UART0 RX · PWM0B (shared w/ LEDR)", snips: &[("uart", "uartopen(D6, D7, 115200)"), ("read", "read(D7)")] },
    PinMeta { name: "D8", gpio: "GPIO2", caps: "SPI0 SCK · PWM1A", snips: &[("spi", "spiinit(D8, D9, D10, 1000k)"), ("on", "on(D8)")] },
    PinMeta { name: "D9", gpio: "GPIO4", caps: "SPI0 MISO · PWM2A", snips: &[("spi", "spiinit(D8, D9, D10, 1000k)"), ("read", "read(D9)")] },
    PinMeta { name: "D10", gpio: "GPIO3", caps: "SPI0 MOSI · PWM1B · Servo default", snips: &[("servo", "servo(D10, 90)"), ("spi", "spiinit(D8, D9, D10, 1000k)"), ("on", "on(D10)")] },
    PinMeta { name: "LEDR", gpio: "GPIO17", caps: "Onboard Red LED · active-LOW · PWM0B", snips: &[("on", "on(LEDR)"), ("rgb", "rgb(100, 0, 0)")] },
    PinMeta { name: "LEDG", gpio: "GPIO16", caps: "Onboard Green LED · active-LOW · PWM0A", snips: &[("on", "on(LEDG)"), ("rgb", "rgb(0, 100, 0)")] },
    PinMeta { name: "LEDB", gpio: "GPIO25", caps: "Onboard Blue LED · active-LOW · PWM4B", snips: &[("blink", "blinkled(3, 150, 150)"), ("rgb", "rgb(0, 0, 100)")] },
    PinMeta { name: "NEOPIX", gpio: "GPIO12", caps: "Onboard WS2812 Data · NEOPWR GPIO11", snips: &[("neo", "neo(0, 255, 255)"), ("off", "neooff()")] },
];

pub fn pin_meta(name: &str) -> Option<&'static PinMeta> {
    PINS_META.iter().find(|m| m.name == name)
}

pub fn is_adc_pin(name: &str) -> bool {
    matches!(name, "D0" | "D1" | "D2" | "D3")
}

pub struct I2sPreset {
    pub id: usize,
    pub label: &'static str,
    pub bclk: &'static str,
    pub lrclk: &'static str,
    pub dout: &'static str,
    pub gpios: &'static str,
}

pub const I2S_PRESETS: &[I2sPreset] = &[
    I2sPreset { id: 0, label: "D0 / D1 / D2", bclk: "D0", lrclk: "D1", dout: "D2", gpios: "GPIO26 / 27 / 28" },
    I2sPreset { id: 1, label: "D8 / D10 / D9", bclk: "D8", lrclk: "D10", dout: "D9", gpios: "GPIO2 / 3 / 4" },
    I2sPreset { id: 2, label: "D4 / D5 / D10", bclk: "D4", lrclk: "D5", dout: "D10", gpios: "GPIO6 / 7 / 3" },
];

pub struct ColorPreset {
    pub name: &'static str,
    pub rgb: [u8; 3],
    pub hue: f32,
    pub sat: f32,
    pub bright: f32,
}

pub const NPXLM_COLORS: &[ColorPreset] = &[
    ColorPreset { name: "red", rgb: [255, 0, 0], hue: 0.0, sat: 100.0, bright: 100.0 },
    ColorPreset { name: "orange", rgb: [255, 165, 0], hue: 39.0, sat: 100.0, bright: 100.0 },
    ColorPreset { name: "yellow", rgb: [255, 255, 0], hue: 60.0, sat: 100.0, bright: 100.0 },
    ColorPreset { name: "green", rgb: [0, 255, 0], hue: 120.0, sat: 100.0, bright: 100.0 },
    ColorPreset { name: "cyan", rgb: [0, 255, 255], hue: 180.0, sat: 100.0, bright: 100.0 },
    ColorPreset { name: "blue", rgb: [0, 0, 255], hue: 240.0, sat: 100.0, bright: 100.0 },
    ColorPreset { name: "purple", rgb: [128, 0, 128], hue: 300.0, sat: 100.0, bright: 50.0 },
    ColorPreset { name: "white", rgb: [255, 255, 255], hue: 0.0, sat: 0.0, bright: 100.0 },
];

pub const SNIPPETS: &[(&str, &str, &str)] = &[
    ("Quick NeoPixel + RGB", "Light both onboard LEDs in 2 easy lines.", "Setup {\n  neo(0, 255, 180)\n  rgb(80, 0, 100)\n}\n\nForever {\n  sleep(1000)\n}\n"),
    ("Blink Blue LED", "One-call heartbeat on onboard LEDB (GPIO25).", "Forever {\n  blinkled(2, 150, 150)\n  sleep(700)\n}\n"),
    ("PWM Fade on D0", "Ramp D0 brightness up and down smoothly.", "Forever {\n  fade(D0, 0, 100, 800)\n  fade(D0, 100, 0, 800)\n}\n"),
    ("Read Button on D0", "Pull-up button controlling onboard RGB.", "Setup {\n  mode(D0, pullup)\n}\n\nForever {\n  if read(D0) == 0 {\n    rgb(0, 100, 0)\n  } else {\n    rgboff()\n  }\n  sleep(30)\n}\n"),
    ("ADC Voltage Reader", "Read A0/D0 raw ADC + millivolts.", "Forever {\n  let raw = adc(D0)\n  let millivolts = mv(D0)\n  println(\"ADC:\", raw, \"mV:\", millivolts)\n  pwm(LEDB, raw * 100 / 4095)\n  sleep(250)\n}\n"),
    ("RP2040 Die Temp", "Read internal silicon temperature sensor.", "Forever {\n  println(\"Temp:\", temp(), \"C\")\n  sleep(1000)\n}\n"),
    ("I2C Bus Scanner", "Scan D4/D5 for connected I2C devices.", "Setup {\n  i2cinit(D4, D5, 100k)\n  println(\"Devices:\", i2cscan())\n}\n\nForever {\n  sleep(2000)\n}\n"),
    ("MCP9808 Thermo Fog", "Read external temperature sensor at 0x18.", "use Thermo\n\nSetup {\n  wire(D4, D5, 100k)\n  begin()\n}\n\nForever {\n  println(\"MCP9808:\", readtempc(), \"C\")\n  sleep(1000)\n}\n"),
    ("NPXLM Rainbow", "Smooth hue rainbows on NeoPixel & RGB.", "use Npxlm\n\nForever {\n  pxlrgb(5, 2)\n  pwmrgb(5, 2)\n}\n"),
    ("Servo Sweep (D10)", "Sweep SG90/MG90 servo 0°..180° at 50 Hz.", "use Servo\n\nSetup {\n  attach(D10)\n  center(D10)\n  sleep(500)\n}\n\nForever {\n  sweep(D10, 0, 180, 15)\n  sweep(D10, 180, 0, 15)\n}\n"),
    ("Custom Craft Helper", "Reusable function with parameter & return.", "fn double(x) {\n  return x * 2\n}\n\nSetup {\n  println(\"double(21) =\", double(21))\n}\n\nForever {\n  sleep(1000)\n}\n"),
];

pub struct RefEntry {
    pub sig: &'static str,
    pub aliases: &'static str,
    pub doc: &'static str,
    pub insert: &'static str,
    pub badge: &'static str, // "KW", "ALIAS", "EASY", "FN", "FOG", "PIN", "OP"
}

pub const FN_GROUPS: &[(&str, &[RefEntry])] = &[
    ("Structure", &[
        RefEntry { sig: "State { ... }", aliases: "Setup, Start", doc: "Entry block that runs once at boot before Pool. Optional if Pool is present.", insert: "State {\n  \n}\n", badge: "KW" },
        RefEntry { sig: "Pool { ... }", aliases: "Forever", doc: "Main entry block that loops endlessly after State. Optional if State is present.", insert: "Pool {\n  \n}\n", badge: "KW" },
        RefEntry { sig: "hold name = value", aliases: "let, var", doc: "Declare a local or global variable (up to 48 globals, 32 locals per function).", insert: "hold x = 0", badge: "KW" },
        RefEntry { sig: "name = value", aliases: "set name = value", doc: "Assign to an already-declared variable.", insert: "set x = 1", badge: "KW" },
        RefEntry { sig: "craft name(a, b) { ... }", aliases: "fn, func, def", doc: "Define a reusable helper function (one lowercase word, no underscores). Counts toward 200 budget.", insert: "craft name(x) {\n  give x\n}\n", badge: "KW" },
        RefEntry { sig: "give value", aliases: "return", doc: "Return a value from inside a craft (State and Pool return automatically).", insert: "give ", badge: "KW" },
        RefEntry { sig: "use Name", aliases: "", doc: "Import a Fog library (built-in: Halo, Beacon, Npxlm, Thermo, Servo; or local fogs/Name.fog).", insert: "use Servo\n", badge: "KW" },
        RefEntry { sig: "Fog Name { ... }", aliases: "", doc: "Declare a reusable library namespace containing hold globals and craft helpers.", insert: "Fog MyFog {\n  craft helper() {\n    \n  }\n}\n", badge: "KW" },
    ]),
    ("Control", &[
        RefEntry { sig: "ring N as i { ... }", aliases: "repeat N as i", doc: "Repeat block N times with 0-based counter variable i (0..N-1). Zero budget cost.", insert: "ring 5 as i {\n  \n}\n", badge: "KW" },
        RefEntry { sig: "ring N { ... }", aliases: "repeat N", doc: "Repeat block N times without a counter variable.", insert: "ring 3 {\n  \n}\n", badge: "KW" },
        RefEntry { sig: "during cond { ... }", aliases: "while cond", doc: "Loop repeatedly while cond evaluates non-zero (truthy).", insert: "during x < 10 {\n  x++\n}\n", badge: "KW" },
        RefEntry { sig: "until cond { ... }", aliases: "", doc: "Loop until cond becomes true (compiles to while not cond).", insert: "until grab(D0) == 0 {\n  rest(10ms)\n}\n", badge: "KW" },
        RefEntry { sig: "loop { ... }", aliases: "", doc: "Infinite loop inside a block (exit with halt / break).", insert: "loop {\n  \n}\n", badge: "KW" },
        RefEntry { sig: "when cond { ... }", aliases: "if cond", doc: "Conditional branch; executes block when cond is non-zero.", insert: "when x > 0 {\n  \n}\n", badge: "KW" },
        RefEntry { sig: "elif cond { ... }", aliases: "else when, else if", doc: "Chained conditional branch after when / if.", insert: "elif x == 0 {\n  \n}\n", badge: "KW" },
        RefEntry { sig: "otherwise { ... }", aliases: "else", doc: "Fallback branch when no preceding when / elif matched.", insert: "otherwise {\n  \n}\n", badge: "KW" },
        RefEntry { sig: "halt", aliases: "break", doc: "Immediately exit the innermost ring, during, while, until, or loop.", insert: "halt", badge: "KW" },
        RefEntry { sig: "skip", aliases: "continue", doc: "Skip the rest of this loop pass and jump to the next iteration.", insert: "skip", badge: "KW" },
    ]),
    ("Aliases", &[
        RefEntry { sig: "and / or / not", aliases: "&&, ||, !", doc: "Short-circuit boolean logic operators (word or C-style symbols).", insert: " && ", badge: "OP" },
        RefEntry { sig: "x++ / x--", aliases: "x += 1, x -= 1", doc: "Increment or decrement a variable by 1.", insert: "x++", badge: "OP" },
        RefEntry { sig: "+= -= *= /= %=", aliases: "&= |= ^= <<= >>=", doc: "Compound assignment and bitwise operators (& | ^ << >> ~).", insert: " += ", badge: "OP" },
        RefEntry { sig: "true / false", aliases: "on/off, yes/no, high/low", doc: "Boolean numeric constants: 1 (true) and 0 (false).", insert: "high", badge: "ALIAS" },
        RefEntry { sig: "500ms / 2s / 100k", aliases: "0x1F, 0b1010", doc: "Number literal suffixes: ms (×1), s (×1000), k (×1000), hex 0x, binary 0b.", insert: "500ms", badge: "OP" },
        RefEntry { sig: "look / drive", aliases: "input / output", doc: "Pin direction constants for knot() / mode().", insert: "output", badge: "PIN" },
        RefEntry { sig: "rise / fall", aliases: "pullup/up, pulldown/down", doc: "Internal pull-up and pull-down input mode constants.", insert: "pullup", badge: "PIN" },
        RefEntry { sig: "D0..D3 / A0..A3", aliases: "GPIO26..GPIO29", doc: "Analog ADC0..3 + PWM5A/5B/6A/6B edge pins (case-insensitive).", insert: "D0", badge: "PIN" },
        RefEntry { sig: "D4..D10", aliases: "SDA, SCL, TX, RX, SCK, MISO, MOSI", doc: "D4=SDA(6), D5=SCL(7), D6=TX(0), D7=RX(1), D8=SCK(2), D9=MISO(4), D10=MOSI(3).", insert: "D10", badge: "PIN" },
        RefEntry { sig: "LED / NEOPIXEL", aliases: "LEDR(17), LEDG(16), LEDB(25), NEOPIX(12), NEOPWR(11)", doc: "Onboard active-LOW RGB LEDs (logical 1 = ON) and WS2812 NeoPixel pins.", insert: "NEOPIX", badge: "PIN" },
    ]),
    ("Easy", &[
        RefEntry { sig: "neo(r, g, b)", aliases: "", doc: "1-line onboard NeoPixel (0..255). Auto-powers NEOPWR and latches PIO0.", insert: "neo(0, 255, 180)", badge: "EASY" },
        RefEntry { sig: "neooff()", aliases: "", doc: "Safely clear & turn off onboard NeoPixel.", insert: "neooff()", badge: "EASY" },
        RefEntry { sig: "rgb(r, g, b)", aliases: "tint", doc: "Onboard PWM RGB LED (0..100%). Active-LOW polarity handled automatically.", insert: "rgb(80, 0, 100)", badge: "EASY" },
        RefEntry { sig: "rgboff()", aliases: "", doc: "Turn off onboard PWM RGB LED.", insert: "rgboff()", badge: "EASY" },
        RefEntry { sig: "blinkled(n, on_ms, off_ms)", aliases: "", doc: "Blink onboard blue LEDB (GPIO25) n times.", insert: "blinkled(3, 150, 150)", badge: "EASY" },
        RefEntry { sig: "on(pin) / off(pin)", aliases: "lume(pin, 1/0)", doc: "Auto-configure pin as drive and set HIGH or LOW.", insert: "on(D0)", badge: "EASY" },
        RefEntry { sig: "println(v, ...)", aliases: "yell, print, say, log", doc: "Print space-separated values + newline to USB CDC & console.", insert: "println()", badge: "EASY" },
        RefEntry { sig: "sleep(ms)", aliases: "rest, wait, delay", doc: "Sleep ms milliseconds while keeping USB CDC & live controls responsive.", insert: "sleep(500)", badge: "EASY" },
        RefEntry { sig: "millis() / micros()", aliases: "tick/ms, mote/us", doc: "Elapsed milliseconds or microseconds since boot.", insert: "millis()", badge: "EASY" },
        RefEntry { sig: "turn(pin, angle)", aliases: "servo, servowrite, servoangle", doc: "Move hobby servo on D0..D10 to 0..180° using 50 Hz PWM.", insert: "turn(D10, 90)", badge: "EASY" },
    ]),
    ("Servo", &[
        RefEntry { sig: "servo(pin, angle)", aliases: "servowrite, servoangle, turn", doc: "Hardware 50 Hz servo PWM (500..2400 us, 0..180°). Preserves sibling slice rate.", insert: "servo(D10, 90)", badge: "FN" },
        RefEntry { sig: "servooff(pin)", aliases: "servodetach, servostop", doc: "Detach servo, stop pulses (Hi-Z), restore PWM slice to 1 kHz if sibling is free.", insert: "servooff(D10)", badge: "FN" },
        RefEntry { sig: "attach(pin)", aliases: "Servo Fog", doc: "Center and start driving a servo at 90° (use Servo).", insert: "attach(D10)", badge: "FOG" },
        RefEntry { sig: "center(pin)", aliases: "Servo Fog", doc: "Move servo to neutral 90° position.", insert: "center(D10)", badge: "FOG" },
        RefEntry { sig: "steer(pin, angle)", aliases: "Servo Fog", doc: "Move servo safely clamped to 0..180°.", insert: "steer(D10, 45)", badge: "FOG" },
        RefEntry { sig: "sweep(pin, from, to, stepms)", aliases: "Servo Fog", doc: "Smoothly sweep between two angles (up or down) with stepms delay.", insert: "sweep(D10, 0, 180, 15ms)", badge: "FOG" },
        RefEntry { sig: "detach(pin)", aliases: "Servo Fog", doc: "Release servo torque and free its PWM slice.", insert: "detach(D10)", badge: "FOG" },
    ]),
    ("GPIO", &[
        RefEntry { sig: "knot(pin, mode)", aliases: "mode", doc: "Set pin mode: look/input, drive/output, rise/pullup, fall/pulldown.", insert: "mode(D0, output)", badge: "FN" },
        RefEntry { sig: "lume(pin, value)", aliases: "write", doc: "Digital write (on/1 = HIGH, off/0 = LOW; logical on active-LOW LEDs).", insert: "write(D0, 1)", badge: "FN" },
        RefEntry { sig: "grab(pin)", aliases: "read", doc: "Digital read; returns 1 (HIGH) or 0 (LOW).", insert: "read(D0)", badge: "FN" },
        RefEntry { sig: "flip(pin)", aliases: "toggle", doc: "Toggle an output pin (reclaims from PWM or servo).", insert: "toggle(D0)", badge: "FN" },
        RefEntry { sig: "blink(pin, n, on_ms, off_ms)", aliases: "", doc: "Blocking blink sequence on any pin.", insert: "blink(LEDB, 3, 120, 120)", badge: "FN" },
    ]),
    ("PWM", &[
        RefEntry { sig: "glow(pin, pct)", aliases: "pwm", doc: "Hardware PWM duty 0..100% (1 kHz default; 50 Hz if sibling runs servo).", insert: "pwm(D0, 50)", badge: "FN" },
        RefEntry { sig: "dim(pin)", aliases: "", doc: "Set a PWM pin to 0% duty.", insert: "dim(D0)", badge: "FN" },
        RefEntry { sig: "fade(pin, from, to, ms)", aliases: "", doc: "Blocking smooth PWM ramp between two percentages.", insert: "fade(D0, 0, 100, 800)", badge: "FN" },
        RefEntry { sig: "tint(r, g, b)", aliases: "rgb", doc: "Set onboard RGB LED (LEDR/LEDG/LEDB) PWM 0..100%.", insert: "rgb(50, 0, 100)", badge: "FN" },
    ]),
    ("Analog", &[
        RefEntry { sig: "sense(pin)", aliases: "adc, analog", doc: "Raw 12-bit ADC read (0..4095) on D0/A0..D3/A3.", insert: "adc(D0)", badge: "FN" },
        RefEntry { sig: "volt(pin)", aliases: "mv, voltage", doc: "ADC pin voltage in millivolts (0..3300 mV).", insert: "mv(D0)", badge: "FN" },
        RefEntry { sig: "fever()", aliases: "temp, celsius", doc: "RP2040 internal die temperature in °C.", insert: "temp()", badge: "FN" },
        RefEntry { sig: "rest(ms)", aliases: "sleep, wait, delay", doc: "Pause ms milliseconds (fractions allowed; keeps USB alive).", insert: "rest(250ms)", badge: "FN" },
        RefEntry { sig: "tick()", aliases: "millis, ms", doc: "Milliseconds elapsed since boot.", insert: "tick()", badge: "FN" },
        RefEntry { sig: "mote()", aliases: "micros, us", doc: "Microseconds elapsed since boot.", insert: "mote()", badge: "FN" },
        RefEntry { sig: "reboot()", aliases: "reset, restart", doc: "Reset the RP2040 microcontroller.", insert: "reboot()", badge: "FN" },
    ]),
    ("I2C/SPI", &[
        RefEntry { sig: "wire(sda, scl, hz)", aliases: "i2cinit, i2cnew", doc: "Start open-drain software I2C (default D4, D5, 100k).", insert: "i2cinit(D4, D5, 100k)", badge: "FN" },
        RefEntry { sig: "tell(addr, byte, ...)", aliases: "i2cwrite", doc: "Write up to 16 bytes to 7-bit I2C address.", insert: "i2cwrite(0x3C, 0x00)", badge: "FN" },
        RefEntry { sig: "fetch(addr, reg, count)", aliases: "i2cread", doc: "Read count bytes from an I2C register -> list.", insert: "i2cread(0x18, 0x05, 2)", badge: "FN" },
        RefEntry { sig: "hear(addr, count)", aliases: "i2craw", doc: "Raw I2C read -> list of count bytes.", insert: "i2craw(0x18, 2)", badge: "FN" },
        RefEntry { sig: "ping(addr)", aliases: "i2cping", doc: "Return 1 if I2C device ACKed addr.", insert: "i2cping(0x18)", badge: "FN" },
        RefEntry { sig: "sniff()", aliases: "i2cscan", doc: "Scan 0x08..0x77 and return list of responding addresses.", insert: "i2cscan()", badge: "FN" },
        RefEntry { sig: "spinew(sck, miso, mosi, hz)", aliases: "spiinit", doc: "Init SPI0 (XIAO: D8 SCK, D9 MISO, D10 MOSI).", insert: "spiinit(D8, D9, D10, 1000k)", badge: "FN" },
        RefEntry { sig: "spixfer(byte)", aliases: "spisend", doc: "Transfer one SPI byte and return received byte.", insert: "spisend(0xFF)", badge: "FN" },
        RefEntry { sig: "uartopen(tx, rx, baud)", aliases: "serialopen", doc: "Configure UART0 (XIAO: TX=D6, RX=D7).", insert: "uartopen(D6, D7, 115200)", badge: "FN" },
        RefEntry { sig: "uartput(b) / uartget()", aliases: "serialput, serialget", doc: "Send or non-blocking read one UART0 byte (-1 if empty).", insert: "uartget()", badge: "FN" },
        RefEntry { sig: "uarttext(str)", aliases: "serialtext", doc: "Send a string over UART0.", insert: "uarttext(\"hi\")", badge: "FN" },
    ]),
    ("NeoPixel", &[
        RefEntry { sig: "neoset(pin, count)", aliases: "pixinit", doc: "Start WS2812 PIO0 strip (1..64 px). NEOPIX auto-powers NEOPWR.", insert: "neoset(NEOPIX, 1)", badge: "FN" },
        RefEntry { sig: "neopaint(pin, i, r, g, b)", aliases: "pixset", doc: "Set RAM pixel RGB (0..255). Call neoshow to latch.", insert: "neopaint(NEOPIX, 0, 255, 0, 0)", badge: "FN" },
        RefEntry { sig: "neoshow(pin)", aliases: "pixshow", doc: "Latch RGB buffer at 800 kHz WS2812 timing.", insert: "neoshow(NEOPIX)", badge: "FN" },
        RefEntry { sig: "neoclear(pin)", aliases: "pixclear", doc: "Clear all pixels and show immediately.", insert: "neoclear(NEOPIX)", badge: "FN" },
        RefEntry { sig: "neobright(pin, pct)", aliases: "pixbright", doc: "Scale strip brightness 0..100% at show time.", insert: "neobright(NEOPIX, 40)", badge: "FN" },
    ]),
    ("Math", &[
        RefEntry { sig: "count(x)", aliases: "len, size", doc: "Length of a list or string.", insert: "len()", badge: "FN" },
        RefEntry { sig: "push(list, value)", aliases: "append, add", doc: "Append a number to a list (max 32 items).", insert: "append(list, 1)", badge: "FN" },
        RefEntry { sig: "whole(x)", aliases: "int, trunc", doc: "Truncate float toward zero.", insert: "int()", badge: "FN" },
        RefEntry { sig: "real(x)", aliases: "float, num", doc: "Convert value to float.", insert: "float()", badge: "FN" },
        RefEntry { sig: "text(x)", aliases: "str, string", doc: "Convert number to short-lived string.", insert: "str()", badge: "FN" },
        RefEntry { sig: "bind(v, lo, hi)", aliases: "clamp, limit", doc: "Clamp number into [lo, hi].", insert: "clamp(v, 0, 100)", badge: "FN" },
        RefEntry { sig: "mix(a, b, t)", aliases: "lerp", doc: "Linear interpolation: a + (b - a) * t.", insert: "lerp(a, b, 0.5)", badge: "FN" },
        RefEntry { sig: "roll(n) / sow(seed)", aliases: "random, seed", doc: "PRNG integer 0..n-1 and seed helper.", insert: "random(100)", badge: "FN" },
        RefEntry { sig: "root(x) / sine(d) / cosine(d)", aliases: "sqrt, sin, cos", doc: "Square root and trig helpers in degrees.", insert: "sqrt()", badge: "FN" },
    ]),
    ("Fogs", &[
        RefEntry { sig: "halo(pin, count, phase)", aliases: "use Halo", doc: "Paint a moving rainbow wheel across count pixels (call neoshow after).", insert: "halo(NEOPIX, 1, tick() * 0.2)", badge: "FOG" },
        RefEntry { sig: "beacon(pin, n, on, off)", aliases: "use Beacon", doc: "One-call blink helper wrapping blink().", insert: "beacon(LEDB, 3, 120, 120)", badge: "FOG" },
        RefEntry { sig: "begin() / readtempc()", aliases: "use Thermo", doc: "MCP9808 I2C temperature sensor setup and °C reading at 0x18.", insert: "readtempc()", badge: "FOG" },
        RefEntry { sig: "attach / center / steer / sweep / detach", aliases: "use Servo", doc: "Pure-S6F0M 50 Hz servo library (0..180°, 500..2400 us).", insert: "sweep(D10, 0, 180, 15ms)", badge: "FOG" },
        RefEntry { sig: "pxlpin / pxlraw / pxlwrite / pxlshow", aliases: "use Npxlm", doc: "Onboard/strip NeoPixel power, raw 0..255, percent 0..100, and latch helpers.", insert: "pxlwrite(100, 50, 0)", badge: "FOG" },
        RefEntry { sig: "pxlcolor(name) / pxloff() / pxlrgb(s, sec)", aliases: "use Npxlm", doc: "Named colors (red..white), off, and hue rainbow for NeoPixel.", insert: "pxlcolor(\"cyan\")", badge: "FOG" },
        RefEntry { sig: "pwmwrite / pwmcolor / pwmoff / pwmrgb / pwmcustom", aliases: "use Npxlm", doc: "Onboard & external common-anode PWM RGB LED helpers.", insert: "pwmrgb(5, 2)", badge: "FOG" },
    ]),
];

pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+Enter / F5", "Run simulation"),
    ("Shift+F5", "Halt simulation"),
    ("F10", "Step info"),
    ("Ctrl+B", "Build UF2"),
    ("Ctrl+S", "Save file"),
    ("Ctrl+Shift+S", "Save As"),
    ("Ctrl+O", "Open file"),
    ("Ctrl+N", "New file"),
    ("Ctrl+F", "Find in code"),
    ("Ctrl+G", "Go to line"),
    ("Ctrl+/", "Toggle # comment"),
    ("Ctrl+E", "Toggle Explorer"),
    ("F1", "Shortcuts"),
    ("Esc", "Close dialog / find / menu"),
];
