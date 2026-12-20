//! S6F0M direct-register runtime for the Seeed Studio XIAO RP2040.
//!
//! No Arduino, C++ or SDK runtime is used. The code starts from the RP2040
//! boot ROM, loads the second-stage bootloader from `.boot2`, sets up clocks
//! and peripherals with raw registers, and runs the S6F0M bytecode module that
//! the builder places at flash offset 0x20000.

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};

use s6vm::vm::Value;
use s6vm::{
    is_adc_pin, is_board_pin, is_led_pin, pwm_slice_channel, BResult, Board, PinMode, Vm,
    FLASH_BASE, MAX_NEO_PIXELS, PROGRAM_FLASH_OFFSET,
};
use core::cell::UnsafeCell;
use rp2040_hal::usb::UsbBus;
use usb_device::{bus::UsbBusAllocator, prelude::*};
use usbd_serial::SerialPort;

// ---------------------------------------------------------------------------
// USB CDC serial console (appears as /dev/ttyACM0, VID 0x2e8a PID 0x000a)
// ---------------------------------------------------------------------------

const USB_TX_CAP: usize = 1024;
const USB_RX_CAP: usize = 256;

struct UsbBuffers {
    tx: UnsafeCell<[u8; USB_TX_CAP]>,
    rx: UnsafeCell<[u8; USB_RX_CAP]>,
}
unsafe impl Sync for UsbBuffers {}
static USB_BUFS: UsbBuffers = UsbBuffers {
    tx: UnsafeCell::new([0; USB_TX_CAP]),
    rx: UnsafeCell::new([0; USB_RX_CAP]),
};
static mut USB_TX_HEAD: usize = 0;
static mut USB_TX_LEN: usize = 0;
static mut USB_RX_HEAD: usize = 0;
static mut USB_RX_LEN: usize = 0;
static mut USB_ALLOC: Option<UsbBusAllocator<UsbBus>> = None;
static mut USB_SERIAL: Option<SerialPort<'static, UsbBus>> = None;
static mut USB_DEV: Option<UsbDevice<'static, UsbBus>> = None;

fn usb_init() {
    unsafe {
        let mut pac = match rp2040_hal::pac::Peripherals::take() {
            Some(p) => p,
            None => return,
        };
        let mut watchdog = rp2040_hal::watchdog::Watchdog::new(pac.WATCHDOG);
        let clocks = match rp2040_hal::clocks::init_clocks_and_plls(
            12_000_000,
            pac.XOSC,
            pac.CLOCKS,
            pac.PLL_SYS,
            pac.PLL_USB,
            &mut pac.RESETS,
            &mut watchdog,
        ) {
            Ok(c) => c,
            Err(_) => return,
        };
        let bus = UsbBus::new(pac.USBCTRL_REGS, pac.USBCTRL_DPRAM, clocks.usb_clock, true, &mut pac.RESETS);
        let alloc_ptr = core::ptr::addr_of_mut!(USB_ALLOC);
        (*alloc_ptr) = Some(UsbBusAllocator::new(bus));
        let alloc: &'static UsbBusAllocator<UsbBus> = match (*alloc_ptr).as_ref() {
            Some(a) => a,
            None => return,
        };
        let serial = SerialPort::new(alloc);
        let builder = UsbDeviceBuilder::new(alloc, UsbVidPid(0x2e8a, 0x000a))
            .strings(&[StringDescriptors::default()
                .manufacturer("Seeed Studio")
                .product("XIAO RP2040")
                .serial_number("S6F0M")])
            .expect("usb strings")
            .max_packet_size_0(64)
            .expect("usb ep0 size");
        let dev = builder
            .device_class(usbd_serial::USB_CLASS_CDC)
            .build();
        *core::ptr::addr_of_mut!(USB_SERIAL) = Some(serial);
        *core::ptr::addr_of_mut!(USB_DEV) = Some(dev);
    }
}

/// Jump to the RP2040 ROM USB bootloader (the same path `reset_usb_boot(0, 0)` uses).
fn reset_to_bootsel() -> ! {
    unsafe {
        let lookup_offset = read_volatile(0x0000_0018u32 as *const u16) as usize;
        let func_table = read_volatile(0x0000_0014u32 as *const u16) as *const u16;
        let lookup: extern "C" fn(*const u16, u32) -> *const () =
            core::mem::transmute(lookup_offset);
        let reset: extern "C" fn(u32, u32) =
            core::mem::transmute(lookup(func_table, u16::from_le_bytes(*b"UB") as u32));
        reset(0, 0);
    }
    loop {
        core::hint::spin_loop();
    }
}

fn usb_tx_push(byte: u8) {
    unsafe {
        let tx = &mut *USB_BUFS.tx.get();
        if USB_TX_LEN < USB_TX_CAP {
            let idx = (USB_TX_HEAD + USB_TX_LEN) % USB_TX_CAP;
            tx[idx] = byte;
            USB_TX_LEN += 1;
        }
    }
}

fn usb_rx_push(byte: u8) {
    unsafe {
        let rx = &mut *USB_BUFS.rx.get();
        if USB_RX_LEN < USB_RX_CAP {
            let idx = (USB_RX_HEAD + USB_RX_LEN) % USB_RX_CAP;
            rx[idx] = byte;
            USB_RX_LEN += 1;
        }
    }
}

fn usb_rx_pop() -> i32 {
    unsafe {
        let rx = &*USB_BUFS.rx.get();
        if USB_RX_LEN == 0 {
            return -1;
        }
        let b = rx[USB_RX_HEAD];
        USB_RX_HEAD = (USB_RX_HEAD + 1) % USB_RX_CAP;
        USB_RX_LEN -= 1;
        b as i32
    }
}

#[allow(static_mut_refs)]
pub fn usb_poll() {
    unsafe {
        let dev_ptr = core::ptr::addr_of_mut!(USB_DEV);
        let ser_ptr = core::ptr::addr_of_mut!(USB_SERIAL);
        let (Some(dev), Some(serial)) = ((*dev_ptr).as_mut(), (*ser_ptr).as_mut()) else {
            return;
        };
        let _ = dev.poll(&mut [serial]);
        // Hidden USB behaviour in every S6F0M program: a 1200-baud touch
        // (opening the port at 1200 bps) reboots straight into BOOTSEL.
        if serial.line_coding().data_rate() == 1200 {
            reset_to_bootsel();
        }
        let mut rbuf = [0u8; 64];
        loop {
            match serial.read(&mut rbuf) {
                Ok(n) if n > 0 => {
                    for &b in &rbuf[..n] {
                        usb_rx_push(b);
                    }
                }
                _ => break,
            }
        }
        let tx = &mut *USB_BUFS.tx.get();
        loop {
            let len = USB_TX_LEN;
            if len == 0 {
                break;
            }
            let head = USB_TX_HEAD;
            let mut n = len.min(64);
            if n > USB_TX_CAP - head {
                n = USB_TX_CAP - head;
            }
            let mut tmp = [0u8; 64];
            tmp[..n].copy_from_slice(&tx[head..head + n]);
            match serial.write(&tmp[..n]) {
                Ok(0) => break,
                Ok(w) => {
                    USB_TX_HEAD = (head + w) % USB_TX_CAP;
                    USB_TX_LEN = len - w;
                }
                Err(_) => break,
            }
        }
        let _ = dev.poll(&mut [serial]);
    }
}

// ---------------------------------------------------------------------------
// Boot, vectors and linker-provided symbols
// ---------------------------------------------------------------------------

#[link_section = ".boot2"]
#[used]
pub static BOOT2: [u8; 256] = rp2040_boot2::BOOT_LOADER_W25Q080;

global_asm!(
    r#"
    .syntax unified
    .thumb

    .section .vectors, "a", %progbits
    .global __vectors
    __vectors:
        .word __stack_top
        .word reset
        .rept 14
        .word unhandled
        .endr
        .rept 26
        .word unhandled
        .endr

    .section .text.reset, "ax", %progbits
    .thumb_func
    .global reset
    reset:
        ldr r0, =__stack_top
        mov sp, r0

        // Copy .data from flash to RAM.
        ldr r0, =__sdata
        ldr r1, =__sidata
        ldr r2, =__edata
    1:
        cmp r0, r2
        bcs 2f
        ldr r3, [r1]
        str r3, [r0]
        adds r0, #4
        adds r1, #4
        b 1b
    2:
        // Zero .bss.
        ldr r0, =__sbss
        ldr r1, =__ebss
        movs r2, #0
    3:
        cmp r0, r1
        bcs 4f
        str r2, [r0]
        adds r0, #4
        b 3b
    4:
        bl rust_entry
    5:
        b 5b

    .thumb_func
    .global unhandled
    unhandled:
        b unhandled
    "#
);

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

// ---------------------------------------------------------------------------
// Register helpers and addresses
// ---------------------------------------------------------------------------

const RESETS_BASE: usize = 0x4000_c000;
const CLOCKS_BASE: usize = 0x4000_8000;
const XOSC_BASE: usize = 0x4002_4000;
const PLL_SYS_BASE: usize = 0x4002_8000;
const IO_BANK0_BASE: usize = 0x4001_4000;
const PADS_BANK0_BASE: usize = 0x4001_c000;
const SIO_BASE: usize = 0xd000_0000;
const TIMER_BASE: usize = 0x4005_4000;
const UART0_BASE: usize = 0x4003_4000;
const ADC_BASE: usize = 0x4004_c000;
const PWM_BASE: usize = 0x4005_0000;
const PIO0_BASE: usize = 0x5020_0000;
const SPI0_BASE: usize = 0x4003_c000;
const PPB_AIRCR: usize = 0xe000_ed0c;

#[inline(always)]
unsafe fn wr(addr: usize, value: u32) {
    write_volatile(addr as *mut u32, value);
}

#[inline(always)]
unsafe fn rd(addr: usize) -> u32 {
    read_volatile(addr as *const u32)
}

fn unreset(bit: u32) {
    unsafe {
        let cur = rd(RESETS_BASE);
        wr(RESETS_BASE, cur & !(1 << bit));
        while rd(RESETS_BASE + 0x08) & (1 << bit) == 0 {}
    }
}

fn peripheral_resets() {
    // ADC, IO_BANK0, PADS_BANK0, PIO0, PWM, SPI0, UART0. PLLs, clocks and USB
    // are set up by rp2040-hal in usb_init().
    unreset(0);
    unreset(5);
    unreset(8);
    unreset(10);
    unreset(14);
    unreset(16);
    unreset(22);
}

// ---------------------------------------------------------------------------
// Clock tree: 12 MHz crystal -> PLL_SYS 125 MHz
// ---------------------------------------------------------------------------

#[allow(dead_code)]
fn clock_init() {
    unsafe {
        // Start the crystal oscillator.
        wr(XOSC_BASE, 0x00fa_b000 | 0x0000_0aa0);
        wr(XOSC_BASE + 0x0c, 64);
        while rd(XOSC_BASE + 0x04) & (1 << 31) == 0 {}

        // PLL_SYS: 12 MHz / 1 * 125 = 1500 MHz VCO, / 6 / 2 = 125 MHz.
        wr(PLL_SYS_BASE + 0x00, 1);
        wr(PLL_SYS_BASE + 0x08, 125);
        wr(PLL_SYS_BASE + 0x04, 0x2f);
        wr(PLL_SYS_BASE + 0x04, 0x0e);
        while rd(PLL_SYS_BASE + 0x00) & (1 << 31) == 0 {}
        wr(PLL_SYS_BASE + 0x0c, (6 << 16) | (2 << 12));
        wr(PLL_SYS_BASE + 0x04, 0x06);

        // CLK_REF = XOSC.
        wr(CLOCKS_BASE + 0x30, 2);
        while rd(CLOCKS_BASE + 0x38) & 0x4 == 0 {}

        // CLK_SYS = PLL_SYS, divide by 1.
        wr(CLOCKS_BASE + 0x40, 1 << 16);
        wr(CLOCKS_BASE + 0x3c, 1);
        while rd(CLOCKS_BASE + 0x44) & 0x2 == 0 {}

        // CLK_PERI = CLK_SYS, divide by 1.
        wr(CLOCKS_BASE + 0x4c, 1 << 16);
        wr(CLOCKS_BASE + 0x48, 1 << 11);

        // CLK_ADC = CLK_SYS / 3.
        wr(CLOCKS_BASE + 0x64, 3 << 16);
        wr(CLOCKS_BASE + 0x60, 1 << 11);
    }
}

#[inline]
fn timer_us() -> u32 {
    unsafe { rd(TIMER_BASE + 0x28) }
}

fn delay_us(us: u32) {
    let start = timer_us();
    while timer_us().wrapping_sub(start) < us {}
}

// ---------------------------------------------------------------------------
// GPIO helpers
// ---------------------------------------------------------------------------

fn gpio_func(pin: u8, func: u32) {
    unsafe {
        let addr = IO_BANK0_BASE + 0x04 + 8 * pin as usize;
        let cur = rd(addr);
        wr(addr, (cur & !0x1f) | (func & 0x1f));
    }
}

fn pad_clear(pin: u8) {
    unsafe {
        let addr = PADS_BANK0_BASE + 0x04 + 4 * pin as usize;
        let cur = rd(addr);
        // Clear OD, IE, DRIVE, PUE, PDE, SCHMITT so the caller can set them.
        wr(addr, cur & !((1 << 7) | (1 << 6) | (3 << 4) | (1 << 3) | (1 << 2) | (1 << 1)));
    }
}

fn pad_digital(pin: u8, mode: PinMode) {
    pad_clear(pin);
    let mut bits = (1 << 6) | (1 << 1) | (1 << 4); // IE, SCHMITT, DRIVE=2
    match mode {
        PinMode::Rise => bits |= 1 << 3, // pull-up
        PinMode::Fall => bits |= 1 << 2, // pull-down
        _ => {}
    }
    unsafe {
        let addr = PADS_BANK0_BASE + 0x04 + 4 * pin as usize;
        wr(addr, bits);
    }
}

fn pad_open_drain(pin: u8) {
    pad_clear(pin);
    // IE, SCHMITT, DRIVE=2, PUE, OD.
    unsafe {
        let addr = PADS_BANK0_BASE + 0x04 + 4 * pin as usize;
        wr(addr, (1 << 6) | (1 << 4) | (1 << 3) | (1 << 1) | (1 << 7));
    }
}

#[inline]
fn pin_valid(pin: u8) -> BResult<()> {
    if is_board_pin(pin) {
        Ok(())
    } else {
        Err("pin is not connected on the XIAO RP2040")
    }
}

// ---------------------------------------------------------------------------
// Board implementation
// ---------------------------------------------------------------------------

struct Rp2040Board {
    modes: [u8; 30],
    neo_pin: u8,
    neo_count: u8,
    neo_bright: u8,
    neo_pixels: [[u8; 3]; MAX_NEO_PIXELS],
    i2c_ready: bool,
    i2c_sda: u8,
    i2c_scl: u8,
    i2c_half_us: u32,
    spi_ready: bool,
    spi_hz: u32,
}

impl Rp2040Board {
    fn new() -> Self {
        Rp2040Board {
            modes: [0xff; 30],
            neo_pin: 0xff,
            neo_count: 0,
            neo_bright: 100,
            neo_pixels: [[0; 3]; MAX_NEO_PIXELS],
            i2c_ready: false,
            i2c_sda: 6,
            i2c_scl: 7,
            i2c_half_us: 5,
            spi_ready: false,
            spi_hz: 1_000_000,
        }
    }

    fn init_hardware(&mut self) {
        // Bring up clocks + USB CDC first. The XIAO then enumerates as a
        // 2e8a:000a serial port so the Workbench detects it automatically.
        usb_init();
        peripheral_resets();

        // Console: UART0 on D6 (GPIO0, TX) and D7 (GPIO1, RX), 115200 8N1, plus USB CDC.
        let _ = self.uart_init(0, 1, 115200);

        // Give the USB host time to enumerate the CDC device.
        let start = timer_us();
        while timer_us().wrapping_sub(start) < 400_000 {
            usb_poll();
        }
    }

    // ---- SIO helpers ----

    fn sio_out(&self, pin: u8, high: bool) {
        unsafe {
            if high {
                wr(SIO_BASE + 0x14, 1 << pin);
            } else {
                wr(SIO_BASE + 0x18, 1 << pin);
            }
        }
    }

    fn sio_oe(&self, pin: u8, output: bool) {
        unsafe {
            if output {
                wr(SIO_BASE + 0x24, 1 << pin);
            } else {
                wr(SIO_BASE + 0x28, 1 << pin);
            }
        }
    }

    fn sio_in(&self, pin: u8) -> bool {
        unsafe { (rd(SIO_BASE + 0x04) >> pin) & 1 != 0 }
    }

    fn physical_level(pin: u8, logical: bool) -> bool {
        if is_led_pin(pin) {
            !logical
        } else {
            logical
        }
    }

    // ---- Software I2C ----

    fn i2c_delay(&self) {
        delay_us(self.i2c_half_us);
    }

    fn i2c_release_sda(&self) {
        self.sio_out(self.i2c_sda, true);
    }

    fn i2c_low_sda(&self) {
        self.sio_out(self.i2c_sda, false);
    }

    fn i2c_release_scl(&self) {
        self.sio_out(self.i2c_scl, true);
    }

    fn i2c_low_scl(&self) {
        self.sio_out(self.i2c_scl, false);
    }

    fn i2c_start(&self) {
        self.i2c_release_sda();
        self.i2c_release_scl();
        self.i2c_delay();
        self.i2c_low_sda();
        self.i2c_delay();
        self.i2c_low_scl();
        self.i2c_delay();
    }

    fn i2c_stop(&self) {
        self.i2c_low_sda();
        self.i2c_low_scl();
        self.i2c_delay();
        self.i2c_release_scl();
        self.i2c_delay();
        self.i2c_release_sda();
        self.i2c_delay();
    }

    /// Send one byte and return true when the device ACKed.
    fn i2c_tx_byte(&self, byte: u8) -> bool {
        for bit in (0..8).rev() {
            if (byte >> bit) & 1 != 0 {
                self.i2c_release_sda();
            } else {
                self.i2c_low_sda();
            }
            self.i2c_delay();
            self.i2c_release_scl();
            self.i2c_delay();
            self.i2c_low_scl();
        }
        self.i2c_delay();
        // Release SDA for the ACK bit.
        self.i2c_release_sda();
        self.i2c_delay();
        self.i2c_release_scl();
        self.i2c_delay();
        let ack = !self.sio_in(self.i2c_sda);
        self.i2c_low_scl();
        self.i2c_delay();
        ack
    }

    fn i2c_rx_byte(&self, send_ack: bool) -> u8 {
        self.i2c_release_sda();
        let mut byte = 0u8;
        for _ in 0..8 {
            self.i2c_delay();
            self.i2c_release_scl();
            self.i2c_delay();
            byte = (byte << 1) | if self.sio_in(self.i2c_sda) { 1 } else { 0 };
            self.i2c_low_scl();
        }
        self.i2c_delay();
        if send_ack {
            self.i2c_low_sda();
        } else {
            self.i2c_release_sda();
        }
        self.i2c_delay();
        self.i2c_release_scl();
        self.i2c_delay();
        self.i2c_low_scl();
        self.i2c_delay();
        self.i2c_release_sda();
        byte
    }

    fn i2c_ensure(&mut self) {
        if !self.i2c_ready {
            let _ = <Self as Board>::i2c_init(self, 6, 7, 100_000);
        }
    }

    // ---- NeoPixel PIO ----

    fn neo_configure_pio(&self, pin: u8) {
        unsafe {
            // Disable and restart SM0.
            wr(PIO0_BASE + 0x00, 0);
            wr(PIO0_BASE + 0x00, 1 << 4);
            wr(PIO0_BASE + 0x00, 0);

            // WS2812 800 kHz program (same pre-assembled pioasm output as
            // NPXLM / pico-examples ws2812.pio):
            //   out x, 1      side 0 [2]
            //   jmp !x, 3     side 1 [1]
            //   jmp 0         side 1 [4]
            //   nop           side 0 [4]
            wr(PIO0_BASE + 0x48, 0x6221);
            wr(PIO0_BASE + 0x4c, 0x1123);
            wr(PIO0_BASE + 0x50, 0x1400);
            wr(PIO0_BASE + 0x54, 0xa442);

            // CLKDIV = 15.625 -> 8 MHz side-set clock.
            wr(PIO0_BASE + 0xc8, (15 << 16) | (160 << 8));
            // EXECCTRL: side-set enable, wrap top = 3.
            wr(PIO0_BASE + 0xcc, 0x4000_3000);
            // SHIFTCTRL: FJOIN_TX, AUTOPULL, 24-bit output words.
            wr(PIO0_BASE + 0xd0, 0x7002_0000);
            // PINCTRL: SIDESET_BASE = data pin (bits 14:10),
            // SIDESET_COUNT = 1 (bits 31:29). OUT/SET/IN counts stay zero.
            let pin_ctrl = ((pin as u32) << 10) | (1 << 29);
            wr(PIO0_BASE + 0xdc, pin_ctrl);

            // GPIO selects PIO0 (F6) with a plain digital pad.
            pad_digital(pin, PinMode::Drive);
            gpio_func(pin, 6);

            // Execute SET PINDIRS, 1 so the PIO drives the pin.
            wr(PIO0_BASE + 0xd8, 0xe081);
            delay_us(4);

            // Enable SM0.
            wr(PIO0_BASE + 0x00, 1);
        }
    }

    fn neo_apply_bright(&self, channel: u8) -> u8 {
        ((channel as u32 * self.neo_bright as u32 + 50) / 100).min(255) as u8
    }
}

impl Board for Rp2040Board {
    fn gpio_mode(&mut self, pin: u8, mode: PinMode) -> BResult<()> {
        pin_valid(pin)?;
        pad_digital(pin, mode);
        gpio_func(pin, 5); // SIO
        match mode {
            PinMode::Drive => {
                self.sio_out(pin, Self::physical_level(pin, false));
                self.sio_oe(pin, true);
            }
            _ => {
                self.sio_oe(pin, false);
            }
        }
        self.modes[pin as usize] = mode as u8;
        Ok(())
    }

    fn gpio_write(&mut self, pin: u8, high: bool) -> BResult<()> {
        pin_valid(pin)?;
        // lume() works without a separate knot(..., drive): switch to SIO output.
        if self.modes[pin as usize] != PinMode::Drive as u8 {
            pad_digital(pin, PinMode::Drive);
            gpio_func(pin, 5); // SIO
            self.sio_oe(pin, true);
            self.modes[pin as usize] = PinMode::Drive as u8;
        }
        self.sio_out(pin, Self::physical_level(pin, high));
        Ok(())
    }

    fn gpio_read(&mut self, pin: u8) -> BResult<bool> {
        pin_valid(pin)?;
        let physical = self.sio_in(pin);
        Ok(if is_led_pin(pin) { !physical } else { physical })
    }

    fn gpio_toggle(&mut self, pin: u8) -> BResult<()> {
        pin_valid(pin)?;
        if self.modes[pin as usize] != PinMode::Drive as u8 {
            return Err("flip needs a pin configured as drive");
        }
        unsafe {
            wr(SIO_BASE + 0x1c, 1 << pin);
        }
        Ok(())
    }

    fn pwm_write(&mut self, pin: u8, percent: f32) -> BResult<()> {
        pin_valid(pin)?;
        let mut duty = percent;
        if duty < 0.0 {
            duty = 0.0;
        }
        if duty > 100.0 {
            duty = 100.0;
        }
        if is_led_pin(pin) {
            duty = 100.0 - duty;
        }
        pad_digital(pin, PinMode::Drive);
        gpio_func(pin, 4); // PWM
        let (slice, channel_b) = pwm_slice_channel(pin);
        // PWM slice registers start at PWM_BASE + 0x14 * slice:
        //   +0x00 CSR, +0x04 DIV, +0x08 CTR, +0x0c CC, +0x10 TOP.
        // The global enable register PWM_EN is at PWM_BASE + 0xA0.
        let base = PWM_BASE + 0x14 * slice as usize;
        unsafe {
            // DIV integer part lives in bits 19:4: 125 -> 1 MHz counter.
            wr(base + 0x04, 125 << 4);
            wr(base + 0x10, 999); // TOP = 999 -> 1 kHz PWM
            wr(base + 0x00, 1); // CSR: EN, free-running, no inversion
            let count = if duty <= 0.0 {
                0
            } else if duty >= 100.0 {
                1000
            } else {
                (duty * 10.0 + 0.5) as u32
            };
            let cur = rd(base + 0x0c);
            let next = if channel_b {
                (cur & 0x0000_ffff) | (count << 16)
            } else {
                (cur & 0xffff_0000) | count
            };
            wr(base + 0x0c, next);
            // Enable only this slice; keep other slices running (slice 0 has
            // both onboard green A and red B, slice 4 has blue B).
            let en = rd(PWM_BASE + 0xa0);
            wr(PWM_BASE + 0xa0, en | (1 << slice));
        }
        self.modes[pin as usize] = PinMode::Drive as u8;
        Ok(())
    }

    fn pwm_stop(&mut self, pin: u8) -> BResult<()> {
        pin_valid(pin)?;
        // Logical 0 percent keeps active-low LEDs off.
        self.pwm_write(pin, 0.0)
    }

    fn adc_read(&mut self, pin: u8) -> BResult<f32> {
        if !is_adc_pin(pin) {
            return Err("sense/volt need an ADC pin (D0..D3)");
        }
        let channel = (pin - 26) as u32;
        unsafe {
            wr(ADC_BASE + 0x00, 1 | (channel << 12) | (1 << 3));
            while rd(ADC_BASE + 0x00) & (1 << 8) == 0 {}
            Ok((rd(ADC_BASE + 0x04) & 0xfff) as f32)
        }
    }

    fn temp_c(&mut self) -> BResult<f32> {
        unsafe {
            wr(ADC_BASE + 0x00, 1 | (4 << 12) | (1 << 4) | (1 << 3));
            while rd(ADC_BASE + 0x00) & (1 << 8) == 0 {}
            let raw = (rd(ADC_BASE + 0x04) & 0xfff) as f32;
            let volts = raw * 3.3 / 4096.0;
            Ok(27.0 - (volts - 0.706) / 0.001721)
        }
    }

    fn delay_ms(&mut self, ms: f32) {
        if ms <= 0.0 {
            return;
        }
        let us = if ms >= 1_000_000.0 {
            1_000_000_000u32
        } else {
            (ms * 1000.0 + 0.5) as u32
        };
        let mut remaining = us;
        while remaining > 0 {
            let step = remaining.min(1_000);
            let step_start = timer_us();
            while timer_us().wrapping_sub(step_start) < step {
                usb_poll();
            }
            remaining -= step;
        }
        usb_poll();
    }

    fn millis(&mut self) -> f32 {
        timer_us() as f32 / 1000.0
    }

    fn micros(&mut self) -> f32 {
        timer_us() as f32
    }

    fn write_out(&mut self, bytes: &[u8]) {
        for &b in bytes {
            let _ = self.uart_put(b);
        }
    }

    fn uart_init(&mut self, tx: u8, rx: u8, baud: u32) -> BResult<()> {
        if tx != 0 || rx != 1 {
            return Err("UART0 on the XIAO RP2040 must use D6 (TX) and D7 (RX)");
        }
        if baud == 0 {
            return Err("baud rate must be greater than zero");
        }
        pad_digital(tx, PinMode::Drive);
        pad_digital(rx, PinMode::Look);
        gpio_func(tx, 2);
        gpio_func(rx, 2);
        let div = 125_000_000.0f32 / (16.0 * baud as f32);
        let ibrd = div as u32;
        let fbrd = ((div - ibrd as f32) * 64.0 + 0.5) as u32;
        unsafe {
            wr(UART0_BASE + 0x30, 0); // disable
            wr(UART0_BASE + 0x24, ibrd.min(0xffff));
            wr(UART0_BASE + 0x28, fbrd.min(63));
            wr(UART0_BASE + 0x2c, 0x70); // 8N1, FIFO on
            wr(UART0_BASE + 0x30, 0x301); // enable, TX, RX
        }
        Ok(())
    }

    fn uart_put(&mut self, byte: u8) -> BResult<()> {
        usb_tx_push(byte);
        // UART0 is a best-effort mirror. Never let a stalled UART block USB output.
        unsafe {
            let mut guard = 0u32;
            while rd(UART0_BASE + 0x18) & (1 << 5) != 0 && guard < 2000 {
                guard += 1;
            }
            if rd(UART0_BASE + 0x18) & (1 << 5) == 0 {
                wr(UART0_BASE, byte as u32);
            }
        }
        Ok(())
    }

    fn uart_get(&mut self) -> i32 {
        let usb_byte = usb_rx_pop();
        if usb_byte >= 0 {
            return usb_byte;
        }
        unsafe {
            if rd(UART0_BASE + 0x18) & (1 << 4) != 0 {
                -1
            } else {
                (rd(UART0_BASE) & 0xff) as i32
            }
        }
    }

    fn i2c_init(&mut self, sda: u8, scl: u8, hz: u32) -> BResult<()> {
        pin_valid(sda)?;
        pin_valid(scl)?;
        if sda == scl {
            return Err("I2C SDA and SCL must use two different pins");
        }
        let hz = hz.clamp(1_000, 1_000_000);
        self.i2c_sda = sda;
        self.i2c_scl = scl;
        self.i2c_half_us = (500_000 / hz).max(1);
        self.i2c_ready = true;

        pad_open_drain(sda);
        pad_open_drain(scl);
        gpio_func(sda, 5);
        gpio_func(scl, 5);
        self.sio_out(sda, true);
        self.sio_out(scl, true);
        self.sio_oe(sda, true);
        self.sio_oe(scl, true);
        self.modes[sda as usize] = PinMode::Drive as u8;
        self.modes[scl as usize] = PinMode::Drive as u8;
        self.i2c_release_sda();
        self.i2c_release_scl();
        delay_us(20);
        Ok(())
    }

    fn i2c_write(&mut self, addr: u8, bytes: &[u8]) -> bool {
        self.i2c_ensure();
        if addr > 0x7f {
            return false;
        }
        self.i2c_start();
        if !self.i2c_tx_byte(addr << 1) {
            self.i2c_stop();
            return false;
        }
        for &b in bytes {
            if !self.i2c_tx_byte(b) {
                self.i2c_stop();
                return false;
            }
        }
        self.i2c_stop();
        true
    }

    fn i2c_read_reg(&mut self, addr: u8, reg: u8, buf: &mut [u8]) -> i32 {
        self.i2c_ensure();
        if addr > 0x7f || buf.is_empty() {
            return -1;
        }
        self.i2c_start();
        if !self.i2c_tx_byte(addr << 1) || !self.i2c_tx_byte(reg) {
            self.i2c_stop();
            return -1;
        }
        // Repeated START for the read phase.
        self.i2c_release_sda();
        self.i2c_release_scl();
        self.i2c_delay();
        self.i2c_low_sda();
        self.i2c_delay();
        self.i2c_low_scl();
        self.i2c_delay();
        if !self.i2c_tx_byte((addr << 1) | 1) {
            self.i2c_stop();
            return -1;
        }
        let len = buf.len();
        for (i, slot) in buf.iter_mut().enumerate() {
            *slot = self.i2c_rx_byte(i + 1 < len);
        }
        self.i2c_stop();
        len as i32
    }

    fn i2c_read(&mut self, addr: u8, buf: &mut [u8]) -> i32 {
        self.i2c_ensure();
        if addr > 0x7f || buf.is_empty() {
            return -1;
        }
        self.i2c_start();
        if !self.i2c_tx_byte((addr << 1) | 1) {
            self.i2c_stop();
            return -1;
        }
        let len = buf.len();
        for (i, slot) in buf.iter_mut().enumerate() {
            *slot = self.i2c_rx_byte(i + 1 < len);
        }
        self.i2c_stop();
        len as i32
    }

    fn spi_init(&mut self, sck: u8, miso: u8, mosi: u8, hz: u32) -> BResult<()> {
        if sck != 2 || miso != 4 || mosi != 3 {
            return Err("SPI0 on the XIAO RP2040 must use D8 (SCK), D9 (MISO), D10 (MOSI)");
        }
        if hz == 0 {
            return Err("SPI clock must be greater than zero");
        }
        let mut cpsr = (125_000_000 / hz).clamp(2, 254);
        cpsr &= !1;
        let cpsr = cpsr.max(2);
        pad_digital(sck, PinMode::Drive);
        pad_digital(miso, PinMode::Look);
        pad_digital(mosi, PinMode::Drive);
        gpio_func(sck, 1);
        gpio_func(miso, 1);
        gpio_func(mosi, 1);
        unsafe {
            wr(SPI0_BASE + 0x04, 0);
            wr(SPI0_BASE + 0x00, 7); // 8-bit, SPI mode 0
            wr(SPI0_BASE + 0x10, cpsr);
            wr(SPI0_BASE + 0x04, 2); // SSE
        }
        self.spi_ready = true;
        self.spi_hz = hz;
        Ok(())
    }

    fn spi_xfer(&mut self, byte: u8) -> BResult<u8> {
        if !self.spi_ready {
            return Err("spixfer needs spinew first");
        }
        unsafe {
            while rd(SPI0_BASE + 0x0c) & (1 << 1) == 0 {}
            wr(SPI0_BASE + 0x08, byte as u32);
            while rd(SPI0_BASE + 0x0c) & (1 << 2) == 0 {}
            let got = (rd(SPI0_BASE + 0x08) & 0xff) as u8;
            while rd(SPI0_BASE + 0x0c) & (1 << 4) != 0 {}
            Ok(got)
        }
    }

    fn neo_init(&mut self, pin: u8, count: u8) -> BResult<()> {
        pin_valid(pin)?;
        if count == 0 || count as usize > MAX_NEO_PIXELS {
            return Err("NeoPixel count must be 1..64");
        }
        // Unique NeoPixel pins are supported by configuring the PIO for the
        // most recent strip. The VM's list of strips is capped to one per pin;
        // the runtime stores one buffer and rejects a mismatched pin.
        if self.neo_pin != 0xff && self.neo_pin != pin {
            return Err("the RP2040 runtime supports one NeoPixel pin at a time");
        }
        if pin == 12 {
            // Power the onboard WS2812 through NEOPWR (GPIO11, active-HIGH).
            pad_digital(11, PinMode::Drive);
            gpio_func(11, 5);
            self.sio_out(11, true);
            self.sio_oe(11, true);
            self.modes[11] = PinMode::Drive as u8;
            // Let the WS2812 supply settle before the first frame (NPXLM delay 1 ms).
            delay_us(1_000);
        }
        self.neo_pin = pin;
        self.neo_count = count;
        self.neo_bright = 100;
        for px in self.neo_pixels.iter_mut() {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        }
        self.neo_configure_pio(pin);
        Ok(())
    }

    fn neo_set(&mut self, pin: u8, index: u8, r: u8, g: u8, b: u8) -> BResult<()> {
        if self.neo_pin != pin {
            return Err("neoset was not called for this pin");
        }
        if index >= self.neo_count {
            return Err("NeoPixel index is out of range");
        }
        let px = &mut self.neo_pixels[index as usize];
        px[0] = r;
        px[1] = g;
        px[2] = b;
        Ok(())
    }

    fn neo_show(&mut self, pin: u8) -> BResult<()> {
        if self.neo_pin != pin {
            return Err("neoset was not called for this pin");
        }
        unsafe {
            wr(PIO0_BASE + 0x00, 0);
            wr(PIO0_BASE + 0x00, 1 << 4);
            wr(PIO0_BASE + 0x00, 1);
        }
        for i in 0..self.neo_count as usize {
            let r = self.neo_apply_bright(self.neo_pixels[i][0]);
            let g = self.neo_apply_bright(self.neo_pixels[i][1]);
            let b = self.neo_apply_bright(self.neo_pixels[i][2]);
            let word = ((g as u32) << 24) | ((r as u32) << 16) | ((b as u32) << 8);
            unsafe {
                while rd(PIO0_BASE + 0x04) & (1 << 16) != 0 {}
                wr(PIO0_BASE + 0x10, word);
            }
        }
        unsafe {
            while rd(PIO0_BASE + 0x04) & (1 << 24) == 0 {}
        }
        delay_us(300);
        Ok(())
    }

    fn neo_clear(&mut self, pin: u8) -> BResult<()> {
        if self.neo_pin != pin {
            return Err("neoset was not called for this pin");
        }
        for px in self.neo_pixels.iter_mut() {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        }
        self.neo_show(pin)
    }

    fn neo_bright(&mut self, pin: u8, percent: u8) -> BResult<()> {
        if self.neo_pin != pin {
            return Err("neoset was not called for this pin");
        }
        self.neo_bright = percent.min(100);
        Ok(())
    }

    fn reboot(&mut self) {
        unsafe {
            wr(PPB_AIRCR, 0x05fa_0004);
            core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
            loop {
                core::hint::spin_loop();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Error output helpers
// ---------------------------------------------------------------------------

fn say(board: &mut Rp2040Board, text: &str) {
    board.write_out(text.as_bytes());
}

fn say_u32(board: &mut Rp2040Board, mut n: u32) {
    let mut buf = [0u8; 10];
    let mut i = 0;
    if n == 0 {
        let _ = board.uart_put(b'0');
        return;
    }
    while n > 0 && i < 10 {
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        i += 1;
    }
    while i > 0 {
        i -= 1;
        let _ = board.uart_put(buf[i]);
    }
}

fn report_error(board: &mut Rp2040Board, vm: &Vm, err: s6vm::S6Error) {
    say(board, "\r\nerror: ");
    say(board, err.msg);
    say(board, " in ");
    say(board, vm.func_name(err.func));
    say(board, " at line ");
    say_u32(board, err.line);
    say(board, "\r\n");
}

// ---------------------------------------------------------------------------
// Entry
// ---------------------------------------------------------------------------

fn module_len_at_flash() -> Option<usize> {
    let addr = (FLASH_BASE + PROGRAM_FLASH_OFFSET) as usize;
    unsafe {
        let magic = read_volatile(addr as *const u32);
        if magic != u32::from_le_bytes(*b"S6F1") {
            return None;
        }
        let n_funcs = read_volatile((addr + 6) as *const u16) as usize;
        let code_len = read_volatile((addr + 16) as *const u32) as usize;
        let data_len = read_volatile((addr + 20) as *const u32) as usize;
        if n_funcs == 0 || n_funcs > s6vm::MAX_FUNCS {
            return None;
        }
        let len = 24usize
            .checked_add(n_funcs.checked_mul(16)?)?
            .checked_add(code_len)?
            .checked_add(data_len)?;
        let max = (2 * 1024 * 1024 - PROGRAM_FLASH_OFFSET) as usize;
        if len > max {
            None
        } else {
            Some(len)
        }
    }
}

#[no_mangle]
pub extern "C" fn rust_entry() -> ! {
    let mut board = Rp2040Board::new();
    board.init_hardware();
    say(&mut board, "\r\nS6F0M RP2040 runtime v0.2 · USB CDC 2e8a:000a\r\n");

    let len = match module_len_at_flash() {
        Some(len) => len,
        None => {
            say(&mut board, "No S6F0M program found. Flash a UF2 made by s6f0m build.\r\n");
            loop {
                usb_poll();
                delay_us(1_000);
            }
        }
    };
    let module = unsafe {
        core::slice::from_raw_parts((FLASH_BASE + PROGRAM_FLASH_OFFSET) as *const u8, len)
    };
    let mut vm = match Vm::new(module) {
        Ok(vm) => vm,
        Err(e) => {
            say(&mut board, "Bad program: ");
            say(&mut board, e);
            say(&mut board, "\r\n");
            loop {
                usb_poll();
                delay_us(1_000);
            }
        }
    };

    // Hidden built-in line present in every S6F0M program: send live RAM,
    // flash and function data over USB CDC and listen for a 1200-baud BOOTSEL touch.
    {
        let ram_tenths = ((core::mem::size_of::<Vm>() + 2048) as u32 * 10 + 512) / 1024;
        let module_kb_tenths = (len as u32 * 10) / 1024;
        say(&mut board, "[s6f0m] auto serial: USB CDC 115200 · 1200-baud touch = BOOTSEL · RAM ");
        say_u32(&mut board, ram_tenths / 10);
        say(&mut board, ".");
        say_u32(&mut board, ram_tenths % 10);
        say(&mut board, " KB / 264 KB · module ");
        say_u32(&mut board, module_kb_tenths / 10);
        say(&mut board, ".");
        say_u32(&mut board, module_kb_tenths % 10);
        say(&mut board, " KB · functions ");
        say_u32(&mut board, vm.n_funcs() as u32);
        say(&mut board, "/200\r\n");
    }

    if let Err(e) = vm.run(&mut board, vm.init_idx, &[]) {
        report_error(&mut board, &vm, e);
        say(&mut board, "Halted.\r\n");
        loop {
            usb_poll();
            delay_us(1_000);
        }
    }
    if let Some(state) = vm.state_idx {
        if let Err(e) = vm.run(&mut board, state, &[]) {
            report_error(&mut board, &vm, e);
            say(&mut board, "Halted.\r\n");
            loop {
                usb_poll();
                delay_us(1_000);
            }
        }
    }
    match vm.pool_idx {
        Some(pool) => loop {
            usb_poll();
            if let Err(e) = vm.run(&mut board, pool, &[]) {
                report_error(&mut board, &vm, e);
                say(&mut board, "Halted. Reset the board to run again.\r\n");
                loop {
                    usb_poll();
                    delay_us(1_000);
                }
            }
        },
        None => loop {
            usb_poll();
            delay_us(1_000);
        },
    }
}
