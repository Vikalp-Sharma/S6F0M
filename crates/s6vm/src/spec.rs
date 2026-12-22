//! S6F0M limits, pin map for the Seeed Studio XIAO RP2040, and built-in API.

pub const FUNC_BUDGET: usize = 200;
pub const PIN_COUNT: usize = 30;

pub const MAX_FUNCS: usize = 256;
pub const MAX_GLOBALS: usize = 48;
pub const MAX_LOCALS: usize = 32;
pub const MAX_LOCAL_STACK: usize = 192;
pub const MAX_STACK: usize = 128;
pub const MAX_FRAMES: usize = 16;
pub const MAX_LISTS: usize = 12;
pub const MAX_LIST_LEN: usize = 32;
pub const STR_BUF: usize = 1024;
pub const STR_STATIC_MAX: usize = 768;
pub const STR_SCRATCH_SLOT: usize = 32;
pub const MAX_NEO_PIXELS: usize = 64;

/// Flash offset where the compiler puts the S6F0M module inside the UF2 image.
pub const PROGRAM_FLASH_OFFSET: u32 = 0x0002_0000;
/// RP2040 flash base address.
pub const FLASH_BASE: u32 = 0x1000_0000;

/// Maximum size of the embedded RP2040 runtime image.
pub const MAX_RUNTIME_BYTES: usize = PROGRAM_FLASH_OFFSET as usize;

pub const MODE_LOOK: f32 = 0.0;
pub const MODE_DRIVE: f32 = 1.0;
pub const MODE_RISE: f32 = 2.0;
pub const MODE_FALL: f32 = 3.0;

/// Pin constants exposed by the language, resolved by the compiler.
/// Names are lowercase; source lookup is case-insensitive.
pub const PIN_CONSTANTS: &[(&str, u8)] = &[
    ("d0", 26),
    ("a0", 26),
    ("d1", 27),
    ("a1", 27),
    ("d2", 28),
    ("a2", 28),
    ("d3", 29),
    ("a3", 29),
    ("d4", 6),
    ("sda", 6),
    ("d5", 7),
    ("scl", 7),
    ("d6", 0),
    ("tx", 0),
    ("d7", 1),
    ("rx", 1),
    ("d8", 2),
    ("sck", 2),
    ("d9", 4),
    ("miso", 4),
    ("d10", 3),
    ("mosi", 3),
    ("neopwr", 11),
    ("neo_pwr", 11),
    ("neopix", 12),
    ("ledr", 17),
    ("ledg", 16),
    ("ledb", 25),
];

pub fn pin_lookup(name: &str) -> Option<u8> {
    PIN_CONSTANTS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, pin)| *pin)
}

/// Pins bonded out on the standard XIAO RP2040 (headers plus onboard devices).
pub fn is_board_pin(pin: u8) -> bool {
    matches!(
        pin,
        0 | 1 | 2 | 3 | 4 | 6 | 7 | 11 | 12 | 16 | 17 | 25 | 26 | 27 | 28 | 29
    )
}

pub fn is_led_pin(pin: u8) -> bool {
    matches!(pin, 16 | 17 | 25)
}

pub fn is_adc_pin(pin: u8) -> bool {
    matches!(pin, 26..=29)
}

/// Hardware PWM slice and channel for every RP2040 GPIO (function F4).
pub fn pwm_slice_channel(pin: u8) -> (u8, bool) {
    (((pin >> 1) & 7), (pin & 1) != 0)
}

pub fn pin_label(pin: u8) -> &'static str {
    match pin {
        0 => "D6/TX",
        1 => "D7/RX",
        2 => "D8/SCK",
        3 => "D10/MOSI",
        4 => "D9/MISO",
        6 => "D4/SDA",
        7 => "D5/SCL",
        11 => "NEOPWR",
        12 => "NEOPIX",
        16 => "LEDG",
        17 => "LEDR",
        25 => "LEDB",
        26 => "D0/A0",
        27 => "D1/A1",
        28 => "D2/A2",
        29 => "D3/A3",
        _ => "unconnected",
    }
}

/// Human pin table shown by `s6f0m pins`.
pub const PIN_TABLE: &[(&str, u8, &str)] = &[
    ("D0 / A0", 26, "GPIO26, ADC0, PWM5A, I2C1 SDA (alt), SPI1 SCK (alt)"),
    ("D1 / A1", 27, "GPIO27, ADC1, PWM5B, I2C1 SCL (alt), SPI1 TX (alt)"),
    ("D2 / A2", 28, "GPIO28, ADC2, PWM6A, I2C0 SDA (alt), UART0 TX (alt)"),
    ("D3 / A3", 29, "GPIO29, ADC3, PWM6B, I2C0 SCL (alt), UART0 RX (alt)"),
    ("D4 / SDA", 6, "GPIO6, I2C1 SDA, PWM3A, SPI0 SCK (alt)"),
    ("D5 / SCL", 7, "GPIO7, I2C1 SCL, PWM3B, SPI0 TX (alt)"),
    ("D6 / TX", 0, "GPIO0, UART0 TX, PWM0A, SPI0 RX (alt)"),
    ("D7 / RX", 1, "GPIO1, UART0 RX, PWM0B, SPI0 CS (alt)"),
    ("D8 / SCK", 2, "GPIO2, SPI0 SCK, PWM1A, UART0 CTS (alt)"),
    ("D9 / MISO", 4, "GPIO4, SPI0 RX, PWM2A, UART1 TX (alt)"),
    ("D10 / MOSI", 3, "GPIO3, SPI0 TX, PWM1B, UART0 RTS (alt)"),
    ("NEOPWR", 11, "GPIO11, active-HIGH power for onboard WS2812"),
    ("NEOPIX", 12, "GPIO12, onboard WS2812 data input"),
    ("LEDG", 16, "GPIO16, onboard green LED, active-LOW, PWM0A"),
    ("LEDR", 17, "GPIO17, onboard red LED, active-LOW, PWM0B"),
    ("LEDB", 25, "GPIO25, onboard blue LED, active-LOW, PWM4B"),
];

/// Native function ids. The order MUST match `BUILTINS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NativeId {
    Knot = 0,
    Lume = 1,
    Grab = 2,
    Flip = 3,
    Blink = 4,
    Glow = 5,
    Dim = 6,
    Fade = 7,
    Tint = 8,
    Sense = 9,
    Volt = 10,
    Fever = 11,
    Rest = 12,
    Tick = 13,
    Mote = 14,
    Reboot = 15,
    Yell = 16,
    Uartopen = 17,
    Uartput = 18,
    Uartget = 19,
    Uarttext = 20,
    Wire = 21,
    Tell = 22,
    Fetch = 23,
    Hear = 24,
    Ping = 25,
    Sniff = 26,
    Spinew = 27,
    Spixfer = 28,
    Neoset = 29,
    Neopaint = 30,
    Neoshow = 31,
    Neoclear = 32,
    Neobright = 33,
    Count = 34,
    Push = 35,
    Whole = 36,
    Real = 37,
    Text = 38,
    Bind = 39,
    Mix = 40,
    Roll = 41,
    Sow = 42,
    Root = 43,
    Sine = 44,
    Cosine = 45,
    Servo = 46,
    Servooff = 47,
}

#[derive(Clone, Copy, Debug)]
pub struct Builtin {
    pub id: NativeId,
    pub name: &'static str,
    pub min: u8,
    pub max: u8,
    pub sig: &'static str,
    pub doc: &'static str,
}

/// The complete S6F0M built-in function set. All names are new single words.
pub const BUILTINS: &[Builtin] = &[
    Builtin { id: NativeId::Knot, name: "knot", min: 2, max: 2, sig: "knot(pin, mode)", doc: "Set pin mode: look, drive, rise (pull-up) or fall (pull-down)." },
    Builtin { id: NativeId::Lume, name: "lume", min: 2, max: 2, sig: "lume(pin, value)", doc: "Digital write. on/1 = high, off/0 = low. LEDR/LEDG/LEDB use logical levels." },
    Builtin { id: NativeId::Grab, name: "grab", min: 1, max: 1, sig: "grab(pin)", doc: "Digital read; returns 1 or 0." },
    Builtin { id: NativeId::Flip, name: "flip", min: 1, max: 1, sig: "flip(pin)", doc: "Toggle a pin configured as drive." },
    Builtin { id: NativeId::Blink, name: "blink", min: 4, max: 4, sig: "blink(pin, times, on_ms, off_ms)", doc: "Blocking blink. Configures the pin as drive." },
    Builtin { id: NativeId::Glow, name: "glow", min: 2, max: 2, sig: "glow(pin, percent)", doc: "Hardware PWM on any edge pin or onboard RGB pin, 0..100 percent." },
    Builtin { id: NativeId::Dim, name: "dim", min: 1, max: 1, sig: "dim(pin)", doc: "Set a PWM pin to 0 percent." },
    Builtin { id: NativeId::Fade, name: "fade", min: 4, max: 4, sig: "fade(pin, from, to, ms)", doc: "Blocking PWM fade between two percentages over ms milliseconds." },
    Builtin { id: NativeId::Tint, name: "tint", min: 3, max: 3, sig: "tint(r, g, b)", doc: "Set the onboard 3-in-1 RGB LED with PWM, each 0..100 percent." },
    Builtin { id: NativeId::Sense, name: "sense", min: 1, max: 1, sig: "sense(pin)", doc: "Raw 12-bit ADC read (0..4095) on D0/A0..D3/A3." },
    Builtin { id: NativeId::Volt, name: "volt", min: 1, max: 1, sig: "volt(pin)", doc: "ADC pin voltage in millivolts (0..3300)." },
    Builtin { id: NativeId::Fever, name: "fever", min: 0, max: 0, sig: "fever()", doc: "RP2040 on-die temperature in degrees Celsius." },
    Builtin { id: NativeId::Rest, name: "rest", min: 1, max: 1, sig: "rest(ms)", doc: "Sleep for ms milliseconds (fractions allowed)." },
    Builtin { id: NativeId::Tick, name: "tick", min: 0, max: 0, sig: "tick()", doc: "Milliseconds since boot." },
    Builtin { id: NativeId::Mote, name: "mote", min: 0, max: 0, sig: "mote()", doc: "Microseconds since boot." },
    Builtin { id: NativeId::Reboot, name: "reboot", min: 0, max: 0, sig: "reboot()", doc: "Reset the microcontroller (simulator logs it)." },
    Builtin { id: NativeId::Yell, name: "yell", min: 0, max: 16, sig: "yell(value, ...)", doc: "Print values separated by spaces, then a newline." },
    Builtin { id: NativeId::Uartopen, name: "uartopen", min: 3, max: 3, sig: "uartopen(tx, rx, baud)", doc: "Configure UART0. XIAO pins must be TX=D6 and RX=D7." },
    Builtin { id: NativeId::Uartput, name: "uartput", min: 1, max: 1, sig: "uartput(byte)", doc: "Send one byte on UART0." },
    Builtin { id: NativeId::Uartget, name: "uartget", min: 0, max: 0, sig: "uartget()", doc: "Read one UART0 byte without blocking; returns -1 when empty." },
    Builtin { id: NativeId::Uarttext, name: "uarttext", min: 1, max: 1, sig: "uarttext(text)", doc: "Send a string on UART0." },
    Builtin { id: NativeId::Wire, name: "wire", min: 3, max: 3, sig: "wire(sda, scl, hz)", doc: "Start software I2C on two pins. Typical: wire(D4, D5, 100k)." },
    Builtin { id: NativeId::Tell, name: "tell", min: 2, max: 18, sig: "tell(addr, byte, ...)", doc: "I2C write: send bytes to a 7-bit address. Error when NACKed." },
    Builtin { id: NativeId::Fetch, name: "fetch", min: 3, max: 3, sig: "fetch(addr, reg, count)", doc: "I2C register read; returns a list of count bytes." },
    Builtin { id: NativeId::Hear, name: "hear", min: 2, max: 2, sig: "hear(addr, count)", doc: "Raw I2C read; returns a list of count bytes." },
    Builtin { id: NativeId::Ping, name: "ping", min: 1, max: 1, sig: "ping(addr)", doc: "Return 1 when an I2C device acknowledges its address." },
    Builtin { id: NativeId::Sniff, name: "sniff", min: 0, max: 0, sig: "sniff()", doc: "Scan I2C addresses 0x08..0x77; returns a list of replies." },
    Builtin { id: NativeId::Spinew, name: "spinew", min: 4, max: 4, sig: "spinew(sck, miso, mosi, hz)", doc: "Start SPI0. XIAO pins must be sck=D8, miso=D9, mosi=D10." },
    Builtin { id: NativeId::Spixfer, name: "spixfer", min: 1, max: 1, sig: "spixfer(byte)", doc: "Transfer one SPI byte and return the received byte." },
    Builtin { id: NativeId::Neoset, name: "neoset", min: 2, max: 2, sig: "neoset(pin, count)", doc: "Create a WS2812 strip (1..64 pixels). NEOPIX also powers NEOPWR." },
    Builtin { id: NativeId::Neopaint, name: "neopaint", min: 5, max: 5, sig: "neopaint(pin, index, r, g, b)", doc: "Set one pixel in RAM, RGB 0..255. Call neoshow to latch." },
    Builtin { id: NativeId::Neoshow, name: "neoshow", min: 1, max: 1, sig: "neoshow(pin)", doc: "Send the strip buffer with WS2812 timing." },
    Builtin { id: NativeId::Neoclear, name: "neoclear", min: 1, max: 1, sig: "neoclear(pin)", doc: "Clear all pixels and show immediately." },
    Builtin { id: NativeId::Neobright, name: "neobright", min: 2, max: 2, sig: "neobright(pin, percent)", doc: "Scale strip brightness, 0..100 percent, at neoshow time." },
    Builtin { id: NativeId::Count, name: "count", min: 1, max: 1, sig: "count(value)", doc: "Length of a list or string." },
    Builtin { id: NativeId::Push, name: "push", min: 2, max: 2, sig: "push(list, value)", doc: "Append a number to a list." },
    Builtin { id: NativeId::Whole, name: "whole", min: 1, max: 1, sig: "whole(value)", doc: "Truncate a number toward zero." },
    Builtin { id: NativeId::Real, name: "real", min: 1, max: 1, sig: "real(value)", doc: "Convert a value to number." },
    Builtin { id: NativeId::Text, name: "text", min: 1, max: 1, sig: "text(value)", doc: "Convert a number to short-lived text." },
    Builtin { id: NativeId::Bind, name: "bind", min: 3, max: 3, sig: "bind(value, low, high)", doc: "Clamp a number to the low..high range." },
    Builtin { id: NativeId::Mix, name: "mix", min: 3, max: 3, sig: "mix(a, b, t)", doc: "Linear mix: a + (b - a) * t." },
    Builtin { id: NativeId::Roll, name: "roll", min: 1, max: 1, sig: "roll(n)", doc: "Random integer from 0 to n-1." },
    Builtin { id: NativeId::Sow, name: "sow", min: 1, max: 1, sig: "sow(seed)", doc: "Seed the random generator." },
    Builtin { id: NativeId::Root, name: "root", min: 1, max: 1, sig: "root(x)", doc: "Square root." },
    Builtin { id: NativeId::Sine, name: "sine", min: 1, max: 1, sig: "sine(degrees)", doc: "Sine of an angle in degrees, -1..1." },
    Builtin { id: NativeId::Cosine, name: "cosine", min: 1, max: 1, sig: "cosine(degrees)", doc: "Cosine of an angle in degrees, -1..1." },
    Builtin { id: NativeId::Servo, name: "servo", min: 2, max: 2, sig: "servo(pin, angle)", doc: "Drive a hobby servo with 50 Hz PWM (500..2400 us) at 0..180 degrees." },
    Builtin { id: NativeId::Servooff, name: "servooff", min: 1, max: 1, sig: "servooff(pin)", doc: "Detach a servo, stop its 50 Hz pulse, and restore the PWM slice to 1 kHz if free." },
];

pub fn builtin_by_name(name: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|b| b.name == name)
}

pub fn builtin_by_id(id: u8) -> Option<&'static Builtin> {
    BUILTINS.get(id as usize).filter(|b| b.id as u8 == id)
}

pub fn valid_mode(value: f32) -> bool {
    matches!(value as i32, 0..=3) && value == (value as i32) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_ids_match_table_order() {
        for (i, b) in BUILTINS.iter().enumerate() {
            assert_eq!(b.id as u8 as usize, i, "{} id order", b.name);
            assert!(b.min <= b.max);
        }
    }

    #[test]
    fn builtin_names_are_single_new_words() {
        let mut names: std::vec::Vec<&str> = BUILTINS.iter().map(|b| b.name).collect();
        for name in &names {
            assert!(name.chars().all(|c| c.is_ascii_lowercase()), "{}", name);
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), BUILTINS.len());
        assert!(BUILTINS.len() < FUNC_BUDGET);
    }

    #[test]
    fn pin_map_matches_xiao_rp2040() {
        assert_eq!(pin_lookup("d0"), Some(26));
        assert_eq!(pin_lookup("d3"), Some(29));
        assert_eq!(pin_lookup("d4"), Some(6));
        assert_eq!(pin_lookup("d5"), Some(7));
        assert_eq!(pin_lookup("d6"), Some(0));
        assert_eq!(pin_lookup("d7"), Some(1));
        assert_eq!(pin_lookup("d8"), Some(2));
        assert_eq!(pin_lookup("d9"), Some(4));
        assert_eq!(pin_lookup("d10"), Some(3));
        assert_eq!(pin_lookup("neopix"), Some(12));
        assert_eq!(pin_lookup("ledr"), Some(17));
        assert_eq!(pwm_slice_channel(2), (1, false));
        assert_eq!(pwm_slice_channel(3), (1, true));
        assert_eq!(pwm_slice_channel(24), (4, false));
        assert_eq!(pwm_slice_channel(25), (4, true));
        assert_eq!(pwm_slice_channel(26), (5, false));
    }
}
