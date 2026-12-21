//! Embedded offline catalog, pinout metadata, snippets, and reference docs.

pub const DEFAULT_SOURCE: &str = include_str!("../../../examples/rgb.s6");
pub const THERMO_FOG: &str = include_str!("../../../fogs/Thermo.fog");
pub const VERSION: &str = "0.4.0";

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
    PinMeta { name: "D10", gpio: "GPIO3", caps: "SPI0 MOSI · PWM1B", snips: &[("spi", "spiinit(D8, D9, D10, 1000k)"), ("on", "on(D10)")] },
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
    ("Custom Craft Helper", "Reusable function with parameter & return.", "fn double(x) {\n  return x * 2\n}\n\nSetup {\n  println(\"double(21) =\", double(21))\n}\n\nForever {\n  sleep(1000)\n}\n"),
];

pub const FN_GROUPS: &[(&str, &[(&str, &str, &str)])] = &[
    ("Easy", &[
        ("neo(r, g, b)", "1-line onboard NeoPixel (0..255). Auto-powers NEOPWR.", "neo(0, 255, 180)"),
        ("neooff()", "Safely clear & turn off onboard NeoPixel.", "neooff()"),
        ("rgb(r, g, b)", "Onboard PWM RGB LED (0..100%). Alias for tint.", "rgb(80, 0, 100)"),
        ("rgboff()", "Turn off onboard PWM RGB LED.", "rgboff()"),
        ("blinkled(n, on, off)", "Blink onboard blue LEDB (GPIO25) n times.", "blinkled(3, 150, 150)"),
        ("on(pin) / off(pin)", "Auto-drive pin HIGH / LOW.", "on(D0)"),
        ("println(...) / log(...)", "Aliases for yell() console print.", "println("),
        ("sleep(ms) / wait(ms) / delay(ms)", "Aliases for rest(ms).", "sleep("),
        ("millis() / ms() / micros() / us()", "Aliases for tick() / mote().", "millis()"),
        ("Setup { } / Forever { }", "Aliases for State { } / Pool { }.", "Setup {\n  \n}\n\nForever {\n  \n}"),
        ("let x = 0 / fn name() { }", "Aliases for hold / craft.", "let "),
        ("if / elif / otherwise", "Branching with && || !.", "if "),
        ("repeat n as i { }", "Loop n times (alias for ring).", "repeat "),
    ]),
    ("GPIO", &[
        ("knot(pin, mode) / mode(pin, mode)", "Set mode: look/input, drive/output, rise/pullup, fall/pulldown.", "mode("),
        ("lume(pin, on) / write(pin, on)", "Digital write (logical on active-LOW LEDs).", "write("),
        ("grab(pin) / read(pin)", "Digital read (0 or 1).", "read("),
        ("flip(pin) / toggle(pin)", "Toggle output pin (reclaims from PWM).", "toggle("),
        ("blink(pin, n, on, off)", "Blocking blink sequence.", "blink("),
    ]),
    ("PWM", &[
        ("glow(pin, pct) / pwm(pin, pct)", "1 kHz hardware PWM 0..100%.", "pwm("),
        ("dim(pin)", "Set PWM pin to 0%.", "dim("),
        ("fade(pin, a, b, ms)", "Blocking PWM ramp.", "fade("),
        ("tint(r, g, b) / rgb(r, g, b)", "Onboard RGB LED 0..100%.", "rgb("),
    ]),
    ("Analog", &[
        ("sense(pin) / adc(pin)", "12-bit ADC 0..4095 on D0..D3.", "adc("),
        ("volt(pin) / mv(pin) / voltage(pin)", "ADC millivolts 0..3300.", "mv("),
        ("fever() / temp() / celsius()", "RP2040 die temp (°C).", "temp()"),
        ("rest(ms) / sleep(ms)", "Sleep ms (keeps USB alive).", "sleep("),
        ("tick() / millis()", "Milliseconds since boot.", "millis()"),
        ("mote() / micros()", "Microseconds since boot.", "micros()"),
        ("reboot() / reset() / restart()", "System reset.", "reset()"),
    ]),
    ("I2C / SPI", &[
        ("wire(sda, scl, hz) / i2cinit(...)", "Open-drain software I2C (D4, D5).", "i2cinit(D4, D5, 100k)"),
        ("tell(addr, ...) / i2cwrite(...)", "Write bytes to 7-bit I2C addr.", "i2cwrite("),
        ("fetch(addr, reg, n) / i2cread(...)", "Read n register bytes -> list.", "i2cread("),
        ("hear(addr, n) / i2craw(...)", "Raw read n bytes -> list.", "i2craw("),
        ("ping(addr) / i2cping(addr)", "1 if device ACKed.", "i2cping("),
        ("sniff() / i2cscan()", "Scan 0x08..0x77 -> list.", "i2cscan()"),
        ("spinew(...) / spiinit(...)", "SPI0 on D8 SCK, D9 MISO, D10 MOSI.", "spiinit(D8, D9, D10, 1000k)"),
        ("spixfer(b) / spisend(b)", "Transfer 1 SPI byte.", "spisend("),
    ]),
    ("NeoPixel", &[
        ("neo(r, g, b)", "Easy 1-line onboard NeoPixel (0..255).", "neo("),
        ("neooff()", "Clear & turn off onboard NeoPixel.", "neooff()"),
        ("neoset(pin, count) / pixinit(...)", "WS2812 PIO strip (1..64). NEOPIX powers NEOPWR.", "neoset(NEOPIX, 1)"),
        ("neopaint(pin, i, r, g, b) / pixset(...)", "Set pixel RGB 0..255.", "neopaint("),
        ("neoshow(pin) / pixshow(pin)", "Latch frame at 800 kHz.", "neoshow("),
        ("neoclear(pin) / pixclear(pin)", "Clear and show.", "neoclear("),
        ("neobright(pin, pct) / pixbright(...)", "Brightness scale 0..100%.", "neobright("),
    ]),
    ("Math / Data", &[
        ("count(x) / len(x) / size(x)", "Length of list or string.", "len("),
        ("push(list, v) / append(list, v)", "Append number to list.", "append("),
        ("whole(x) / int(x) / trunc(x)", "Truncate toward zero.", "int("),
        ("real(x) / float(x) / num(x)", "Convert to number.", "float("),
        ("text(x) / str(x) / string(x)", "Convert number to string.", "str("),
        ("bind(v, lo, hi) / clamp(...) / limit(...)", "Clamp value to range.", "clamp("),
        ("mix(a, b, t) / lerp(a, b, t)", "Linear interpolation.", "lerp("),
        ("roll(n) / random(n) / sow(s) / seed(s)", "PRNG helpers.", "random("),
        ("root(x) / sqrt(x) / sin(d) / cos(d)", "Math helpers (degrees).", "sqrt("),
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
