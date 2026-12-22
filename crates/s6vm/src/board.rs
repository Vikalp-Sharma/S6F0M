//! Hardware contract implemented by the Linux simulator and RP2040 runtime.

pub type BResult<T> = Result<T, &'static str>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PinMode {
    Look = 0,
    Drive = 1,
    Rise = 2,
    Fall = 3,
}

impl PinMode {
    pub fn from_value(value: f32) -> Option<Self> {
        match value as i32 {
            0 => Some(PinMode::Look),
            1 => Some(PinMode::Drive),
            2 => Some(PinMode::Rise),
            3 => Some(PinMode::Fall),
            _ => None,
        }
    }
}

pub trait Board {
    /// Configure a GPIO as look (input), drive (output), rise (pull-up input)
    /// or fall (pull-down input). Logical levels are used for the onboard LEDs.
    fn gpio_mode(&mut self, pin: u8, mode: PinMode) -> BResult<()>;
    fn gpio_write(&mut self, pin: u8, high: bool) -> BResult<()>;
    fn gpio_read(&mut self, pin: u8) -> BResult<bool>;
    fn gpio_toggle(&mut self, pin: u8) -> BResult<()>;

    /// Set a PWM duty in percent (0..100). LEDR/LEDG/LEDB are inverted by the
    /// board so that 100 always means fully on.
    fn pwm_write(&mut self, pin: u8, percent: f32) -> BResult<()>;
    fn pwm_stop(&mut self, pin: u8) -> BResult<()>;

    /// Drive a standard 50 Hz hobby servo (500..2400 us pulse) at 0..180 degrees.
    fn servo_write(&mut self, pin: u8, angle: f32) -> BResult<()> {
        let _ = (pin, angle);
        Err("servo is not supported on this board")
    }
    /// Detach a servo and stop generating 50 Hz pulses on `pin`.
    fn servo_stop(&mut self, pin: u8) -> BResult<()> {
        let _ = pin;
        Ok(())
    }

    /// Raw 12-bit ADC value (0..4095) for D0/A0..D3/A3.
    fn adc_read(&mut self, pin: u8) -> BResult<f32>;
    /// RP2040 on-die temperature sensor in degrees Celsius.
    fn temp_c(&mut self) -> BResult<f32>;

    fn delay_ms(&mut self, ms: f32);
    fn millis(&mut self) -> f32;
    fn micros(&mut self) -> f32;

    /// Console text. On RP2040 this is UART0 (D6 TX / D7 RX, 115200 8N1).
    fn write_out(&mut self, bytes: &[u8]);

    fn uart_init(&mut self, tx: u8, rx: u8, baud: u32) -> BResult<()>;
    fn uart_put(&mut self, byte: u8) -> BResult<()>;
    fn uart_get(&mut self) -> i32;

    fn i2c_init(&mut self, sda: u8, scl: u8, hz: u32) -> BResult<()>;
    /// Send START, address+W, bytes, STOP. Return false when a byte is NACKed.
    fn i2c_write(&mut self, addr: u8, bytes: &[u8]) -> bool;
    /// START, address+W, register, repeated START, address+R, count bytes, STOP.
    /// Returns the number of bytes read, or -1 on error.
    fn i2c_read_reg(&mut self, addr: u8, reg: u8, buf: &mut [u8]) -> i32;
    /// START, address+R, count bytes, STOP. Returns bytes read, or -1 on error.
    fn i2c_read(&mut self, addr: u8, buf: &mut [u8]) -> i32;

    fn spi_init(&mut self, sck: u8, miso: u8, mosi: u8, hz: u32) -> BResult<()>;
    fn spi_xfer(&mut self, byte: u8) -> BResult<u8>;

    fn neo_init(&mut self, pin: u8, count: u8) -> BResult<()>;
    fn neo_set(&mut self, pin: u8, index: u8, r: u8, g: u8, b: u8) -> BResult<()>;
    fn neo_show(&mut self, pin: u8) -> BResult<()>;
    fn neo_clear(&mut self, pin: u8) -> BResult<()>;
    fn neo_bright(&mut self, pin: u8, percent: u8) -> BResult<()>;

    fn reboot(&mut self);
}
