//! Linux simulator for the XIAO RP2040 peripherals. No hardware is touched.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;

use s6vm::vm::fmt_num;
use s6vm::*;

#[derive(Clone, Copy)]
struct PinSim {
    mode: Option<PinMode>,
    level: bool,
    pwm: f32,
    servo_angle: Option<f32>,
}

impl Default for PinSim {
    fn default() -> Self {
        PinSim { mode: None, level: false, pwm: 0.0, servo_angle: None }
    }
}

pub struct MockBoard {
    pub out: String,
    pub trace: bool,
    pub rebooted: bool,
    pins: [PinSim; PIN_COUNT],
    adc_override: [Option<f32>; PIN_COUNT],
    input_override: [Option<bool>; PIN_COUNT],
    now_us: f64,
    temp_c: f32,

    i2c_ready: bool,
    i2c_sda: u8,
    i2c_scl: u8,
    i2c_hz: u32,
    i2c_devices: HashMap<u8, [u8; 256]>,

    spi_ready: bool,
    spi_hz: u32,

    neo_pin: Option<u8>,
    neo_count: u8,
    neo_pixels: Vec<[u8; 3]>,
    neo_bright: u8,
    onboard_neo: [u8; 3],

    uart_tx: u8,
    uart_rx: u8,
    uart_baud: u32,
    uart_rx_queue: VecDeque<u8>,
}

impl Default for MockBoard {
    fn default() -> Self {
        Self::new(true)
    }
}

fn mode_name(mode: PinMode) -> &'static str {
    match mode {
        PinMode::Look => "look",
        PinMode::Drive => "drive",
        PinMode::Rise => "rise",
        PinMode::Fall => "fall",
    }
}

fn num(x: f32) -> String {
    let mut buf = [0u8; 32];
    let n = fmt_num(x, &mut buf);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

impl MockBoard {
    pub fn new(trace: bool) -> Self {
        MockBoard {
            out: String::new(),
            trace,
            rebooted: false,
            pins: [PinSim::default(); PIN_COUNT],
            adc_override: [None; PIN_COUNT],
            input_override: [None; PIN_COUNT],
            now_us: 0.0,
            temp_c: 27.0,
            i2c_ready: false,
            i2c_sda: 6,
            i2c_scl: 7,
            i2c_hz: 100_000,
            i2c_devices: HashMap::new(),
            spi_ready: false,
            spi_hz: 1_000_000,
            neo_pin: None,
            neo_count: 0,
            neo_pixels: Vec::new(),
            neo_bright: 100,
            onboard_neo: [0, 0, 0],
            uart_tx: 0,
            uart_rx: 1,
            uart_baud: 115_200,
            uart_rx_queue: VecDeque::new(),
        }
    }

    pub fn add_i2c_device(&mut self, addr: u8) {
        self.i2c_devices.entry(addr & 0x7F).or_insert([0u8; 256]);
    }

    pub fn set_reg(&mut self, addr: u8, reg: u8, value: u8) {
        self.i2c_devices.entry(addr & 0x7F).or_insert([0u8; 256])[reg as usize] = value;
    }

    pub fn set_adc(&mut self, pin: u8, raw: f32) {
        if (pin as usize) < PIN_COUNT {
            self.adc_override[pin as usize] = Some(raw);
        }
    }

    pub fn set_input(&mut self, pin: u8, high: bool) {
        if (pin as usize) < PIN_COUNT {
            self.input_override[pin as usize] = Some(high);
        }
    }

    pub fn set_temp(&mut self, celsius: f32) {
        self.temp_c = celsius;
    }

    pub fn push_uart_input(&mut self, text: &str) {
        self.uart_rx_queue.extend(text.as_bytes());
    }

    pub fn take_output(&mut self) -> String {
        std::mem::take(&mut self.out)
    }

    /// Configured GPIO snapshot for the workbench XMAO view.
    /// Returns (pin, mode, level, pwm_percent) for every configured pin.
    pub fn pin_snapshot(&self) -> Vec<(u8, u8, bool, f32)> {
        let mut out = Vec::new();
        for (pin, sim) in self.pins.iter().enumerate() {
            if sim.mode.is_some() || sim.pwm > 0.0 || sim.servo_angle.is_some() {
                let mode = sim.mode.unwrap_or(PinMode::Drive);
                out.push((pin as u8, mode as u8, sim.level, sim.pwm));
            }
        }
        out
    }

    /// Active servo angle snapshot as (pin, angle_degrees).
    pub fn servo_snapshot(&self) -> Vec<(u8, f32)> {
        let mut out = Vec::new();
        for (pin, sim) in self.pins.iter().enumerate() {
            if let Some(a) = sim.servo_angle {
                out.push((pin as u8, a));
            }
        }
        out
    }

    /// Active NeoPixel strip as (pin, pixel_count, brightness_percent).
    pub fn neo_snapshot(&self) -> Option<(u8, u8, u8)> {
        self.neo_pin.map(|pin| (pin, self.neo_count, self.neo_bright))
    }

    /// Onboard RGB LED PWM duties in percent as (red, green, blue).
    pub fn rgb_snapshot(&self) -> [f32; 3] {
        [self.pins[17].pwm, self.pins[16].pwm, self.pins[25].pwm]
    }

    /// Override the onboard RGB LED duties in percent (used by the Lights panel).
    pub fn set_rgb_percent(&mut self, r: f32, g: f32, b: f32) {
        for (pin, value) in [(17usize, r), (16, g), (25, b)] {
            let v = value.clamp(0.0, 100.0);
            self.pins[pin].mode = Some(PinMode::Drive);
            self.pins[pin].pwm = v;
        }
    }

    /// NeoPixel buffer with strip brightness applied, one RGB triple per pixel.
    pub fn neo_pixels_snapshot(&self) -> Vec<[u8; 3]> {
        self.neo_pixels
            .iter()
            .map(|px| {
                [
                    ((px[0] as u32 * self.neo_bright as u32 + 50) / 100).min(255) as u8,
                    ((px[1] as u32 * self.neo_bright as u32 + 50) / 100).min(255) as u8,
                    ((px[2] as u32 * self.neo_bright as u32 + 50) / 100).min(255) as u8,
                ]
            })
            .collect()
    }

    /// Override one NeoPixel colour in the strip buffer (used by the Lights panel).
    pub fn set_neo_pixel_rgb(&mut self, index: usize, rgb: [u8; 3]) {
        if let Some(px) = self.neo_pixels.get_mut(index) {
            *px = rgb;
        }
    }

    /// Onboard WS2812 NeoPixel LED colour on NEOPIX (always present).
    pub fn onboard_neo_snapshot(&self) -> [u8; 3] {
        self.onboard_neo
    }

    /// Override the onboard NeoPixel LED colour (used by the Lights panel).
    pub fn set_onboard_neo_rgb(&mut self, rgb: [u8; 3]) {
        self.onboard_neo = rgb;
    }

    fn hw(&mut self, line: &str) {
        if self.trace {
            self.out.push_str("[hw] ");
            self.out.push_str(line);
            self.out.push('\n');
        }
    }

    fn check_pin(&self, pin: u8) -> BResult<()> {
        if !is_board_pin(pin) {
            return Err("pin is not connected on the XIAO RP2040 (use D0..D10 or a named LED/NeoPixel pin)");
        }
        Ok(())
    }

    fn ensure_i2c(&mut self) {
        if !self.i2c_ready {
            self.i2c_sda = 6;
            self.i2c_scl = 7;
            self.i2c_hz = 100_000;
            self.i2c_ready = true;
            self.hw("auto wire D4/SDA D5/SCL 100000Hz");
        }
    }
}

impl Board for MockBoard {
    fn gpio_mode(&mut self, pin: u8, mode: PinMode) -> BResult<()> {
        self.check_pin(pin)?;
        self.pins[pin as usize].mode = Some(mode);
        self.pins[pin as usize].servo_angle = None;
        self.hw(&format!("knot {} {}", pin_label(pin), mode_name(mode)));
        Ok(())
    }

    fn gpio_write(&mut self, pin: u8, high: bool) -> BResult<()> {
        self.check_pin(pin)?;
        // Writing a pin makes it an output even when knot(..., drive) was omitted.
        self.pins[pin as usize].mode = Some(PinMode::Drive);
        self.pins[pin as usize].level = high;
        self.pins[pin as usize].servo_angle = None;
        self.hw(&format!("lume {} {}", pin_label(pin), if high { "on" } else { "off" }));
        Ok(())
    }

    fn gpio_read(&mut self, pin: u8) -> BResult<bool> {
        self.check_pin(pin)?;
        let v = self.input_override[pin as usize].unwrap_or(self.pins[pin as usize].level);
        self.hw(&format!("grab {} -> {}", pin_label(pin), if v { 1 } else { 0 }));
        Ok(v)
    }

    fn gpio_toggle(&mut self, pin: u8) -> BResult<()> {
        self.check_pin(pin)?;
        if self.pins[pin as usize].mode != Some(PinMode::Drive) {
            return Err("flip needs the pin configured with knot(pin, drive) first");
        }
        let level = !self.pins[pin as usize].level;
        self.pins[pin as usize].level = level;
        self.hw(&format!("flip {} -> {}", pin_label(pin), if level { "on" } else { "off" }));
        Ok(())
    }

    fn pwm_write(&mut self, pin: u8, percent: f32) -> BResult<()> {
        self.check_pin(pin)?;
        let p = if !percent.is_finite() || percent < 0.0 {
            0.0
        } else if percent > 100.0 {
            100.0
        } else {
            percent
        };
        self.pins[pin as usize].mode = Some(PinMode::Drive);
        self.pins[pin as usize].pwm = p;
        self.pins[pin as usize].servo_angle = None;
        self.hw(&format!("glow {} {}%", pin_label(pin), num(p)));
        Ok(())
    }

    fn pwm_stop(&mut self, pin: u8) -> BResult<()> {
        self.check_pin(pin)?;
        self.pins[pin as usize].pwm = 0.0;
        self.pins[pin as usize].servo_angle = None;
        self.hw(&format!("dim {}", pin_label(pin)));
        Ok(())
    }

    fn servo_write(&mut self, pin: u8, angle: f32) -> BResult<()> {
        self.check_pin(pin)?;
        if is_led_pin(pin) || pin == 11 || pin == 12 {
            return Err("servo needs an edge pin (D0..D10)");
        }
        let a = if angle.is_finite() { angle.clamp(0.0, 180.0) } else { 90.0 };
        let pulse_us = (500.0 + a * (1900.0 / 180.0)).round() as u32;
        self.pins[pin as usize].mode = Some(PinMode::Drive);
        self.pins[pin as usize].pwm = 0.0;
        self.pins[pin as usize].servo_angle = Some(a);
        self.hw(&format!("servo {} {}° ({pulse_us} us @ 50 Hz)", pin_label(pin), num(a)));
        Ok(())
    }

    fn servo_stop(&mut self, pin: u8) -> BResult<()> {
        self.check_pin(pin)?;
        self.pins[pin as usize].servo_angle = None;
        self.pins[pin as usize].pwm = 0.0;
        self.hw(&format!("servooff {}", pin_label(pin)));
        Ok(())
    }

    fn adc_read(&mut self, pin: u8) -> BResult<f32> {
        if !is_adc_pin(pin) {
            return Err("sense/volt need an analog pin: D0/A0..D3/A3");
        }
        let raw = self.adc_override[pin as usize].unwrap_or(0.0).clamp(0.0, 4095.0);
        self.hw(&format!("sense {} -> {}", pin_label(pin), num(raw)));
        Ok(raw)
    }

    fn temp_c(&mut self) -> BResult<f32> {
        self.hw(&format!("fever -> {}", num(self.temp_c)));
        Ok(self.temp_c)
    }

    fn delay_ms(&mut self, ms: f32) {
        if ms > 0.0 {
            self.now_us += ms as f64 * 1000.0;
            self.hw(&format!("rest {}ms", num(ms)));
        }
    }

    fn millis(&mut self) -> f32 {
        (self.now_us / 1000.0) as f32
    }

    fn micros(&mut self) -> f32 {
        self.now_us as f32
    }

    fn write_out(&mut self, bytes: &[u8]) {
        self.out.push_str(&String::from_utf8_lossy(bytes));
    }

    fn uart_init(&mut self, tx: u8, rx: u8, baud: u32) -> BResult<()> {
        if tx != 0 || rx != 1 {
            return Err("UART0 on the XIAO uses TX=D6 and RX=D7");
        }
        self.uart_tx = tx;
        self.uart_rx = rx;
        self.uart_baud = baud;
        self.hw(&format!("uartopen D6/TX D7/RX {baud} baud"));
        Ok(())
    }

    fn uart_put(&mut self, byte: u8) -> BResult<()> {
        self.hw(&format!("uart tx 0x{byte:02x}"));
        Ok(())
    }

    fn uart_get(&mut self) -> i32 {
        match self.uart_rx_queue.pop_front() {
            Some(b) => b as i32,
            None => -1,
        }
    }

    fn i2c_init(&mut self, sda: u8, scl: u8, hz: u32) -> BResult<()> {
        self.check_pin(sda)?;
        self.check_pin(scl)?;
        if sda == scl {
            return Err("I2C SDA and SCL must be different pins");
        }
        self.i2c_ready = true;
        self.i2c_sda = sda;
        self.i2c_scl = scl;
        self.i2c_hz = hz;
        self.hw(&format!("wire {} {} {hz}Hz", pin_label(sda), pin_label(scl)));
        Ok(())
    }

    fn i2c_write(&mut self, addr: u8, bytes: &[u8]) -> bool {
        self.ensure_i2c();
        let addr = addr & 0x7F;
        if !self.i2c_devices.contains_key(&addr) {
            self.hw(&format!("i2c write 0x{addr:02x} nack"));
            return false;
        }
        let mut line = format!("i2c write 0x{addr:02x}");
        for b in bytes {
            let _ = write!(line, " {b:02x}");
        }
        self.hw(&line);
        if bytes.len() >= 2 {
            let reg = bytes[0] as usize;
            let dev = self.i2c_devices.get_mut(&addr).unwrap();
            for (i, b) in bytes[1..].iter().enumerate() {
                dev[(reg + i) & 0xFF] = *b;
            }
        }
        true
    }

    fn i2c_read_reg(&mut self, addr: u8, reg: u8, buf: &mut [u8]) -> i32 {
        self.ensure_i2c();
        let addr = addr & 0x7F;
        let Some(dev) = self.i2c_devices.get(&addr) else {
            self.hw(&format!("i2c read 0x{addr:02x} nack"));
            return -1;
        };
        let mut line = format!("i2c read 0x{addr:02x} reg 0x{reg:02x} ->");
        for (i, slot) in buf.iter_mut().enumerate() {
            let v = dev[(reg as usize + i) & 0xFF];
            *slot = v;
            let _ = write!(line, " {v:02x}");
        }
        self.hw(&line);
        buf.len() as i32
    }

    fn i2c_read(&mut self, addr: u8, buf: &mut [u8]) -> i32 {
        self.ensure_i2c();
        let addr = addr & 0x7F;
        let Some(dev) = self.i2c_devices.get(&addr) else {
            self.hw(&format!("i2c read 0x{addr:02x} nack"));
            return -1;
        };
        let mut line = format!("i2c read 0x{addr:02x} ->");
        for (i, slot) in buf.iter_mut().enumerate() {
            let v = dev[i & 0xFF];
            *slot = v;
            let _ = write!(line, " {v:02x}");
        }
        self.hw(&line);
        buf.len() as i32
    }

    fn spi_init(&mut self, sck: u8, miso: u8, mosi: u8, hz: u32) -> BResult<()> {
        if sck != 2 || miso != 4 || mosi != 3 {
            return Err("SPI0 on the XIAO uses sck=D8, miso=D9, mosi=D10");
        }
        self.spi_ready = true;
        self.spi_hz = hz;
        self.hw(&format!("spinew D8/SCK D9/MISO D10/MOSI {hz}Hz"));
        Ok(())
    }

    fn spi_xfer(&mut self, byte: u8) -> BResult<u8> {
        if !self.spi_ready {
            return Err("spixfer needs spinew(...) first");
        }
        self.hw(&format!("spi xfer 0x{byte:02x} -> 0xff"));
        Ok(0xFF)
    }

    fn neo_init(&mut self, pin: u8, count: u8) -> BResult<()> {
        self.check_pin(pin)?;
        if count == 0 || count as usize > MAX_NEO_PIXELS {
            return Err("pixel count must be 1..64");
        }
        if pin == 12 {
            self.pins[11].level = true;
        }
        self.neo_pin = Some(pin);
        self.neo_count = count;
        self.neo_pixels = vec![[0u8; 3]; count as usize];
        self.neo_bright = 100;
        self.hw(&format!("neoset {} {}", pin_label(pin), count));
        Ok(())
    }

    fn neo_set(&mut self, pin: u8, index: u8, r: u8, g: u8, b: u8) -> BResult<()> {
        match self.neo_pin {
            Some(p) if p == pin => {}
            Some(_) => return Err("this pin has no active strip; call neoset(pin, count) first"),
            None => return Err("no NeoPixel strip yet; call neoset(pin, count) first"),
        }
        if index >= self.neo_count {
            return Err("pixel index is outside the strip");
        }
        self.neo_pixels[index as usize] = [r, g, b];
        self.hw(&format!("neopaint {}[{index}] = ({r}, {g}, {b})", pin_label(pin)));
        Ok(())
    }

    fn neo_show(&mut self, pin: u8) -> BResult<()> {
        match self.neo_pin {
            Some(p) if p == pin => {}
            Some(_) => return Err("this pin has no active strip; call neoset(pin, count) first"),
            None => return Err("no NeoPixel strip yet; call neoset(pin, count) first"),
        }
        let mut line = format!("neoshow {}:", pin_label(pin));
        for px in &self.neo_pixels {
            let r = ((px[0] as u32 * self.neo_bright as u32 + 50) / 100).min(255) as u8;
            let g = ((px[1] as u32 * self.neo_bright as u32 + 50) / 100).min(255) as u8;
            let b = ((px[2] as u32 * self.neo_bright as u32 + 50) / 100).min(255) as u8;
            let _ = write!(line, " #{r:02x}{g:02x}{b:02x}");
        }
        if pin == 12 {
            if let Some(px) = self.neo_pixels.first() {
                self.onboard_neo = [
                    ((px[0] as u32 * self.neo_bright as u32 + 50) / 100).min(255) as u8,
                    ((px[1] as u32 * self.neo_bright as u32 + 50) / 100).min(255) as u8,
                    ((px[2] as u32 * self.neo_bright as u32 + 50) / 100).min(255) as u8,
                ];
            }
        }
        self.hw(&line);
        Ok(())
    }

    fn neo_clear(&mut self, pin: u8) -> BResult<()> {
        match self.neo_pin {
            Some(p) if p == pin => {}
            Some(_) => return Err("this pin has no active strip; call neoset(pin, count) first"),
            None => return Err("no NeoPixel strip yet; call neoset(pin, count) first"),
        }
        for px in &mut self.neo_pixels {
            *px = [0u8; 3];
        }
        self.neo_show(pin)
    }

    fn neo_bright(&mut self, pin: u8, percent: u8) -> BResult<()> {
        match self.neo_pin {
            Some(p) if p == pin => {}
            Some(_) => return Err("this pin has no active strip; call neoset(pin, count) first"),
            None => return Err("no NeoPixel strip yet; call neoset(pin, count) first"),
        }
        self.neo_bright = percent.min(100);
        self.hw(&format!("neobright {} {}%", pin_label(pin), self.neo_bright));
        Ok(())
    }

    fn reboot(&mut self) {
        self.rebooted = true;
        self.hw("reboot");
    }
}
