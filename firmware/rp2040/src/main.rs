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

// Live LED, Pin I/O, Servo, and PIO1 I2S control over USB CDC.
// Host lines:
//   "@s6 light rgb|neo R G B", "@s6 run", "@s6 info"
//   "@s6 pin in D0", "@s6 pin out D0 1650", "@s6 pin off D0|all", "@s6 pin poll"
//   "@s6 servo D10 90", "@s6 servo off D10"
//   "@s6 i2s start <preset> <rate> <freq> <vol> <wave>", "@s6 i2s stop"
const MAX_USB_CMD: usize = 64;
static mut USB_CMD_BUF: [u8; MAX_USB_CMD] = [0; MAX_USB_CMD];
static mut USB_CMD_LEN: usize = 0;
static mut LIVE_MODE: bool = false;
static mut LIVE_TARGET: u8 = 0; // 0 = onboard PWM RGB, 1 = onboard NeoPixel
static mut LIVE_R: u8 = 0;
static mut LIVE_G: u8 = 0;
static mut LIVE_B: u8 = 0;
static mut LIVE_DIRTY: bool = false;
static mut INFO_REQ: bool = false;

// 4-slot cooperative ring queue for pin commands so burst USB packets hit rate limiting cleanly
const PIN_Q_CAP: usize = 4;
static mut PIN_Q: [(u8, u8, u16); PIN_Q_CAP] = [(0, 0, 0); PIN_Q_CAP];
static mut PIN_Q_HEAD: usize = 0;
static mut PIN_Q_LEN: usize = 0;
static mut PIN_POLL_PENDING: bool = false;

// Pending I2S command slot
static mut I2S_CMD_PENDING: bool = false;
static mut I2S_CMD_START: bool = false;
static mut I2S_CMD_PRESET: u8 = 0;
static mut I2S_CMD_RATE: u32 = 44_100;
static mut I2S_CMD_FREQ: u32 = 440;
static mut I2S_CMD_VOL: u8 = 40;
static mut I2S_CMD_WAVE: u8 = 0; // 0=sine, 1=square, 2=saw

const D_PIN_GPIO: [u8; 11] = [26, 27, 28, 29, 6, 7, 0, 1, 2, 4, 3];
const D_PIN_NAME: [&str; 11] = ["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9", "D10"];
// (bclk_d, lrclk_d, dout_d) — note bclk and lrclk MUST be adjacent GPIOs for 2-bit PIO side-set.
const I2S_PRESETS: [(u8, u8, u8); 3] = [
    (0, 1, 2),   // D0=GPIO26 BCLK, D1=GPIO27 LRCLK, D2=GPIO28 DOUT
    (8, 10, 9),  // D8=GPIO2  BCLK, D10=GPIO3 LRCLK, D9=GPIO4  DOUT
    (4, 5, 10),  // D4=GPIO6  BCLK, D5=GPIO7  LRCLK, D10=GPIO3 DOUT
];
const SINE64: [i16; 64] = [
    0, 3211, 6392, 9512, 12539, 15446, 18204, 20787,
    23170, 25329, 27245, 28898, 30273, 31356, 32137, 32609,
    32767, 32609, 32137, 31356, 30273, 28898, 27245, 25329,
    23170, 20787, 18204, 15446, 12539, 9512, 6392, 3211,
    0, -3211, -6392, -9512, -12539, -15446, -18204, -20787,
    -23170, -25329, -27245, -28898, -30273, -31356, -32137, -32609,
    -32767, -32609, -32137, -31356, -30273, -28898, -27245, -25329,
    -23170, -20787, -18204, -15446, -12539, -9512, -6392, -3211,
];

const PIN_MIN_INTERVAL_US: u32 = 100_000;
const PIN_GLOBAL_WINDOW_US: u32 = 1_000_000;
const PIN_GLOBAL_MAX_CMDS: u8 = 8;
const PIN_POLL_MIN_US: u32 = 180_000;
const I2S_MIN_INTERVAL_US: u32 = 150_000;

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
        if USB_TX_LEN >= USB_TX_CAP {
            usb_poll();
        }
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

fn parse_dec_byte(s: &[u8]) -> Option<u8> {
    if s.is_empty() || s.len() > 3 {
        return None;
    }
    let mut v: u32 = 0;
    for &c in s {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (c - b'0') as u32;
        if v > 255 {
            return None;
        }
    }
    Some(v as u8)
}

fn parse_dec_u32(s: &[u8]) -> Option<u32> {
    if s.is_empty() || s.len() > 9 {
        return None;
    }
    let mut v: u32 = 0;
    for &c in s {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v.checked_mul(10)?.checked_add((c - b'0') as u32)?;
    }
    Some(v)
}

fn parse_d_pin(s: &[u8]) -> Option<u8> {
    if s.len() < 2 || (s[0] != b'D' && s[0] != b'd') {
        return None;
    }
    let n = parse_dec_u32(&s[1..])?;
    if n <= 10 { Some(n as u8) } else { None }
}

fn next_tok<'a>(s: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    while *pos < s.len() && s[*pos] == b' ' {
        *pos += 1;
    }
    if *pos >= s.len() {
        return None;
    }
    let start = *pos;
    while *pos < s.len() && s[*pos] != b' ' {
        *pos += 1;
    }
    Some(&s[start..*pos])
}

fn enqueue_pin_cmd(kind: u8, idx: u8, mv: u16) {
    unsafe {
        if PIN_Q_LEN < PIN_Q_CAP {
            let slot = (PIN_Q_HEAD + PIN_Q_LEN) % PIN_Q_CAP;
            PIN_Q[slot] = (kind, idx, mv);
            PIN_Q_LEN += 1;
        }
    }
}

fn dequeue_pin_cmd() -> Option<(u8, u8, u16)> {
    unsafe {
        if PIN_Q_LEN == 0 {
            return None;
        }
        let item = PIN_Q[PIN_Q_HEAD];
        PIN_Q_HEAD = (PIN_Q_HEAD + 1) % PIN_Q_CAP;
        PIN_Q_LEN -= 1;
        Some(item)
    }
}

fn parse_usb_command(line: &[u8]) -> bool {
    unsafe {
        if line == b"@s6 run" || line == b"@s6 resume" {
            LIVE_MODE = false;
            LIVE_DIRTY = false;
            return true;
        }
        if line == b"@s6 info" {
            INFO_REQ = true;
            return true;
        }
        if line == b"@s6 pin poll" {
            PIN_POLL_PENDING = true;
            return true;
        }
        if line.len() > 8 && &line[..8] == b"@s6 pin " {
            let mut pos = 8;
            let op = match next_tok(line, &mut pos) { Some(t) => t, None => return false };
            if op == b"in" {
                let p = match next_tok(line, &mut pos).and_then(parse_d_pin) { Some(v) => v, None => return false };
                enqueue_pin_cmd(1, p, 0);
                return true;
            }
            if op == b"out" {
                let p = match next_tok(line, &mut pos).and_then(parse_d_pin) { Some(v) => v, None => return false };
                let mv = match next_tok(line, &mut pos).and_then(parse_dec_u32) { Some(v) if v <= 3300 => v as u16, _ => return false };
                enqueue_pin_cmd(2, p, mv);
                return true;
            }
            if op == b"off" {
                let tok = match next_tok(line, &mut pos) { Some(t) => t, None => return false };
                if tok == b"all" {
                    enqueue_pin_cmd(4, 0, 0);
                    return true;
                }
                let p = match parse_d_pin(tok) { Some(v) => v, None => return false };
                enqueue_pin_cmd(3, p, 0);
                return true;
            }
            return false;
        }
        if line.len() > 10 && &line[..10] == b"@s6 servo " {
            let mut pos = 10;
            let first = match next_tok(line, &mut pos) { Some(t) => t, None => return false };
            if first == b"off" {
                let p = match next_tok(line, &mut pos).and_then(parse_d_pin) { Some(v) => v, None => return false };
                enqueue_pin_cmd(3, p, 0);
                return true;
            }
            let p = match parse_d_pin(first) { Some(v) => v, None => return false };
            let deg = match next_tok(line, &mut pos).and_then(parse_dec_u32) { Some(v) if v <= 180 => v as u16, _ => return false };
            enqueue_pin_cmd(5, p, deg);
            return true;
        }
        if line == b"@s6 i2s stop" {
            I2S_CMD_START = false;
            I2S_CMD_PENDING = true;
            return true;
        }
        if line.len() > 14 && &line[..14] == b"@s6 i2s start " {
            let mut pos = 14;
            let preset = match next_tok(line, &mut pos).and_then(parse_dec_u32) { Some(v) if v < 3 => v as u8, _ => return false };
            let rate = match next_tok(line, &mut pos).and_then(parse_dec_u32) { Some(v) if (8000..=48000).contains(&v) => v, _ => return false };
            let freq = match next_tok(line, &mut pos).and_then(parse_dec_u32) { Some(v) if (50..=8000).contains(&v) => v, _ => return false };
            let vol = match next_tok(line, &mut pos).and_then(parse_dec_u32) { Some(v) if v <= 100 => v as u8, _ => return false };
            let wave = match next_tok(line, &mut pos) {
                Some(b"square") | Some(b"1") => 1u8,
                Some(b"saw") | Some(b"2") => 2u8,
                Some(b"sine") | Some(b"0") | None => 0u8,
                _ => return false,
            };
            I2S_CMD_PRESET = preset;
            I2S_CMD_RATE = rate;
            I2S_CMD_FREQ = freq;
            I2S_CMD_VOL = vol;
            I2S_CMD_WAVE = wave;
            I2S_CMD_START = true;
            I2S_CMD_PENDING = true;
            return true;
        }
        // "@s6 light rgb 255 0 0" or "@s6 light neo 0 255 255"
        if line.len() < 14 || &line[..10] != b"@s6 light " {
            return false;
        }
        let rest = &line[10..];
        let target = if rest.len() >= 4 && &rest[..4] == b"rgb " {
            0u8
        } else if rest.len() >= 4 && &rest[..4] == b"neo " {
            1u8
        } else {
            return false;
        };
        let nums = &rest[4..];
        let mut vals = [0u8; 3];
        let mut count = 0usize;
        let mut start = 0usize;
        let mut i = 0usize;
        while i <= nums.len() && count < 3 {
            if i == nums.len() || nums[i] == b' ' {
                if i > start {
                    match parse_dec_byte(&nums[start..i]) {
                        Some(v) if count < 3 => {
                            vals[count] = v;
                            count += 1;
                        }
                        _ => return false,
                    }
                }
                start = i + 1;
            }
            i += 1;
        }
        if count == 3 {
            LIVE_TARGET = target;
            LIVE_R = vals[0];
            LIVE_G = vals[1];
            LIVE_B = vals[2];
            LIVE_MODE = true;
            LIVE_DIRTY = true;
            return true;
        }
        false
    }
}

// Bytes that are not part of a recognized @s6 command line go to the normal UART RX ring.
fn usb_cmd_feed(byte: u8) {
    unsafe {
        let len = USB_CMD_LEN;
        if len == 0 && byte != b'@' {
            usb_rx_push(byte);
            return;
        }
        if byte == b'\n' {
            let n = USB_CMD_LEN.min(MAX_USB_CMD);
            USB_CMD_LEN = 0;
            let mut end = n;
            while end > 0 && USB_CMD_BUF[end - 1] == b'\r' {
                end -= 1;
            }
            let handled = end >= 3
                && USB_CMD_BUF[0] == b'@'
                && USB_CMD_BUF[1] == b's'
                && USB_CMD_BUF[2] == b'6'
                && {
                    let mut line = [0u8; MAX_USB_CMD];
                    line[..end].copy_from_slice(&USB_CMD_BUF[..end]);
                    parse_usb_command(&line[..end])
                };
            if !handled {
                for i in 0..n {
                    usb_rx_push(USB_CMD_BUF[i]);
                }
                usb_rx_push(byte);
            }
            return;
        }
        if len < MAX_USB_CMD {
            USB_CMD_BUF[len] = byte;
            USB_CMD_LEN = len + 1;
        } else {
            for i in 0..len {
                usb_rx_push(USB_CMD_BUF[i]);
            }
            USB_CMD_LEN = 0;
            usb_rx_push(byte);
        }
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
                        usb_cmd_feed(b);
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
const PIO1_BASE: usize = 0x5030_0000;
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
    // ADC, IO_BANK0, PADS_BANK0, PIO0, PIO1, PWM, SPI0, UART0. PLLs, clocks and USB
    // are set up by rp2040-hal in usb_init().
    unreset(0);
    unreset(5);
    unreset(8);
    unreset(10);
    unreset(11);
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
        // Write only FUNCSEL (clears any stale OUTOVER/OEOVER/INOVER/IRQOVER overrides).
        wr(addr, func & 0x1f);
    }
}

fn pad_clear(pin: u8) {
    unsafe {
        let addr = PADS_BANK0_BASE + 0x04 + 4 * pin as usize;
        let cur = rd(addr);
        // Clear OD, IE, DRIVE, PUE, PDE, SCHMITT, SLEWFAST so the caller can set them.
        wr(addr, cur & !((1 << 7) | (1 << 6) | (3 << 4) | (1 << 3) | (1 << 2) | (1 << 1) | 1));
    }
}

fn pad_digital_strong(pin: u8) {
    pad_clear(pin);
    // IE=1, SCHMITT=1, DRIVE=3 (12 mA), SLEWFAST=1, OD=0 for NEOPWR & WS2812 DIN.
    unsafe {
        let addr = PADS_BANK0_BASE + 0x04 + 4 * pin as usize;
        wr(addr, (1 << 6) | (3 << 4) | (1 << 1) | 1);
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
    // True open-drain emulation on RP2040: OD MUST stay 0 so OE=1 drives LOW
    // and OE=0 floats HIGH via the internal pull-up (PUE).
    unsafe {
        let addr = PADS_BANK0_BASE + 0x04 + 4 * pin as usize;
        wr(addr, (1 << 6) | (1 << 4) | (1 << 3) | (1 << 1)); // IE, DRIVE=2, PUE, SCHMITT
    }
}

fn pad_analog(pin: u8) {
    // Disable digital input buffer, pulls and output driver to prevent ADC leakage.
    unsafe {
        let addr = PADS_BANK0_BASE + 0x04 + 4 * pin as usize;
        wr(addr, 1 << 7); // OD=1, IE=0, PUE=0, PDE=0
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
    pwm_active: u32,
    servo_active: u32,
    servo_angle: [u8; 30],
    pwm_slice_top: [u16; 8],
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
    saved_neo_active: bool,
    saved_neo_pin: u8,
    saved_neo_count: u8,
    saved_neo_bright: u8,
    saved_neo_px0: [u8; 3],
    last_ram_tenths: u32,
    last_mod_tenths: u32,
    last_budget_funcs: u32,
    // Manual live pin control (0=sketch/auto, 1=in, 2=out, 3=i2s, 4=servo)
    manual_dir: [u8; 30],
    manual_mv: [u16; 30],
    last_pin_us: [u32; 11],
    last_pin_valid: u16,
    pin_win_start: u32,
    pin_win_count: u8,
    poll_last_us: u32,
    poll_last_valid: bool,
    // PIO1 I2S master TX tone generator
    i2s_active: bool,
    i2s_preset: u8,
    i2s_rate: u32,
    i2s_freq: u32,
    i2s_vol: u8,
    i2s_wave: u8,
    i2s_phase: u32,
    i2s_phase_inc: u32,
    i2s_last_us: u32,
    i2s_last_valid: bool,
}

impl Rp2040Board {
    fn new() -> Self {
        Rp2040Board {
            modes: [0xff; 30],
            pwm_active: 0,
            servo_active: 0,
            servo_angle: [90; 30],
            pwm_slice_top: [999; 8],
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
            saved_neo_active: false,
            saved_neo_pin: 0xff,
            saved_neo_count: 0,
            saved_neo_bright: 100,
            saved_neo_px0: [0, 0, 0],
            last_ram_tenths: 0,
            last_mod_tenths: 0,
            last_budget_funcs: 0,
            manual_dir: [0; 30],
            manual_mv: [0; 30],
            last_pin_us: [0; 11],
            last_pin_valid: 0,
            pin_win_start: 0,
            pin_win_count: 0,
            poll_last_us: 0,
            poll_last_valid: false,
            i2s_active: false,
            i2s_preset: 0,
            i2s_rate: 44_100,
            i2s_freq: 440,
            i2s_vol: 40,
            i2s_wave: 0,
            i2s_phase: 0,
            i2s_phase_inc: 0,
            i2s_last_us: 0,
            i2s_last_valid: false,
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
        self.sio_oe(self.i2c_sda, false);
    }

    fn i2c_low_sda(&self) {
        self.sio_out(self.i2c_sda, false);
        self.sio_oe(self.i2c_sda, true);
    }

    fn i2c_release_scl(&self) {
        self.sio_oe(self.i2c_scl, false);
    }

    fn i2c_low_scl(&self) {
        self.sio_out(self.i2c_scl, false);
        self.sio_oe(self.i2c_scl, true);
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

    fn neo_power_on(&mut self) {
        self.pwm_active &= !(1 << 11);
        pad_digital_strong(11);
        gpio_func(11, 5);
        self.sio_out(11, true);
        self.sio_oe(11, true);
        self.modes[11] = PinMode::Drive as u8;
        // Let the WS2812 supply rail and internal POR settle before first frame.
        delay_us(5_000);
    }

    fn neo_configure_pio(&self, pin: u8) {
        unsafe {
            // Disable SM0 and reset SM state + clock divider.
            wr(PIO0_BASE + 0x00, 0);
            wr(PIO0_BASE + 0x00, (1 << 4) | (1 << 8));
            wr(PIO0_BASE + 0x00, 0);

            // WS2812 800 kHz program (12 cycles/bit @ 9.6 MHz = 1.250 us):
            //   bit 0: T0H = 3 cycles (312 ns), T0L = 9 cycles (938 ns)
            //   bit 1: T1H = 8 cycles (833 ns), T1L = 4 cycles (417 ns)
            // Works cleanly on WS2812B, WS2812B-2020 (XIAO RP2040) and SK6812.
            //   0: out x, 1      side 0 [3]
            //   1: jmp !x, 3     side 1 [2]
            //   2: jmp 0         side 1 [4]
            //   3: nop           side 0 [4]
            wr(PIO0_BASE + 0x48, 0x6321);
            wr(PIO0_BASE + 0x4c, 0x1223);
            wr(PIO0_BASE + 0x50, 0x1400);
            wr(PIO0_BASE + 0x54, 0xa442);

            // CLKDIV = 125 MHz / 9.6 MHz = 13.0208 -> INT=13, FRAC=5.
            wr(PIO0_BASE + 0xc8, (13 << 16) | (5 << 8));
            // EXECCTRL: mandatory 1-bit side-set (SIDE_EN = 0), wrap top = 3, bottom = 0.
            wr(PIO0_BASE + 0xcc, 0x0000_3000);
            // Reset TX FIFO by toggling FJOIN_TX, then set FJOIN_TX | PULL_THRESH=24 | AUTOPULL.
            wr(PIO0_BASE + 0xd0, 0);
            wr(PIO0_BASE + 0xd0, 0x7002_0000);
            // PINCTRL: SIDESET_COUNT=1 (bits 31:29), SET_COUNT=1 (bits 28:26),
            // SIDESET_BASE=pin (bits 14:10), SET_BASE=pin (bits 9:5).
            // SET_COUNT and SET_BASE MUST be set so `SET PINDIRS, 1` drives the pin!
            let pin_ctrl = (1 << 29)
                | (1 << 26)
                | ((pin as u32) << 10)
                | ((pin as u32) << 5);
            wr(PIO0_BASE + 0xdc, pin_ctrl);

            // Force SM0 to configure data pin as output LOW and start at PC = 0
            // before connecting the pad to PIO0 (glitch-free).
            wr(PIO0_BASE + 0xd8, 0xe081); // SET PINDIRS, 1 side 0
            wr(PIO0_BASE + 0xd8, 0xe000); // SET PINS, 0 side 0
            wr(PIO0_BASE + 0xd8, 0x0000); // JMP 0 side 0

            // Strong digital output pad connected to PIO0 (F6).
            pad_digital_strong(pin);
            gpio_func(pin, 6);

            // Enable SM0 (stalls at PC=0 with side 0 = LOW until TXF0 receives data).
            wr(PIO0_BASE + 0x00, 1);
            delay_us(300);
        }
    }

    fn neo_apply_bright(&self, channel: u8) -> u8 {
        ((channel as u32 * self.neo_bright as u32 + 50) / 100).min(255) as u8
    }

    fn info_service(&mut self) {
        if !unsafe { INFO_REQ } {
            return;
        }
        unsafe {
            INFO_REQ = false;
        }
        say(self, "[s6f0m] info: v0.5.0 · RAM ");
        say_u32(self, self.last_ram_tenths / 10);
        say(self, ".");
        say_u32(self, self.last_ram_tenths % 10);
        say(self, " KB / 264 KB · module ");
        say_u32(self, self.last_mod_tenths / 10);
        say(self, ".");
        say_u32(self, self.last_mod_tenths % 10);
        say(self, " KB · functions ");
        say_u32(self, self.last_budget_funcs);
        say(self, "/200 · mode ");
        say(self, if unsafe { LIVE_MODE } { "live" } else { "run" });
        say(self, if self.i2s_active { " · i2s on\r\n" } else { "\r\n" });
    }

    // ---- Rate limiter, live pin I/O & mutual exclusion ----

    fn pin_rate_ok(&mut self, d_idx: usize) -> bool {
        let now = timer_us();
        if (self.last_pin_valid & (1 << d_idx)) != 0
            && now.wrapping_sub(self.last_pin_us[d_idx]) < PIN_MIN_INTERVAL_US
        {
            return false;
        }
        if self.pin_win_count == 0 || now.wrapping_sub(self.pin_win_start) >= PIN_GLOBAL_WINDOW_US {
            self.pin_win_start = now;
            self.pin_win_count = 1;
        } else if self.pin_win_count >= PIN_GLOBAL_MAX_CMDS {
            return false;
        } else {
            self.pin_win_count += 1;
        }
        self.last_pin_us[d_idx] = now;
        self.last_pin_valid |= 1 << d_idx;
        true
    }

    fn adc_read_raw_unchecked(&mut self, gpio: u8) -> Option<u16> {
        if !is_adc_pin(gpio) {
            return None;
        }
        self.pwm_active &= !(1 << gpio);
        pad_analog(gpio);
        let channel = (gpio - 26) as u32;
        let sel = 1u32 | (channel << 12);
        unsafe {
            wr(ADC_BASE + 0x00, sel);
            delay_us(10);
            let t0 = timer_us();
            while rd(ADC_BASE + 0x00) & (1 << 8) == 0 {
                if timer_us().wrapping_sub(t0) > 5_000 {
                    return None;
                }
            }
            wr(ADC_BASE + 0x00, sel | (1 << 2)); // START_ONCE
            let t1 = timer_us();
            while rd(ADC_BASE + 0x00) & (1 << 8) == 0 {
                if timer_us().wrapping_sub(t1) > 5_000 {
                    return None;
                }
            }
            Some((rd(ADC_BASE + 0x04) & 0xfff) as u16)
        }
    }

    fn read_input_pin(&mut self, gpio: u8) -> (bool, i32, i32) {
        pad_digital(gpio, PinMode::Look);
        gpio_func(gpio, 5);
        self.sio_oe(gpio, false);
        delay_us(10);
        let val = self.sio_in(gpio);
        if is_adc_pin(gpio) {
            if let Some(raw) = self.adc_read_raw_unchecked(gpio) {
                // Restore digital input buffer after ADC sample so logic level stays readable.
                pad_digital(gpio, PinMode::Look);
                gpio_func(gpio, 5);
                self.sio_oe(gpio, false);
                let mv = ((raw as u32) * 3300 + 2047) / 4095;
                return (val, raw as i32, mv as i32);
            }
            pad_digital(gpio, PinMode::Look);
            gpio_func(gpio, 5);
            self.sio_oe(gpio, false);
        }
        (val, -1, -1)
    }

    fn slice_has_servo(&self, slice: u8) -> bool {
        let mut mask = self.servo_active;
        while mask != 0 {
            let p = mask.trailing_zeros() as u8;
            if pwm_slice_channel(p).0 == slice {
                return true;
            }
            mask &= mask - 1;
        }
        false
    }

    fn servo_stop_hw(&mut self, pin: u8) {
        if (self.servo_active & (1 << pin)) == 0 {
            return;
        }
        self.servo_active &= !(1 << pin);
        let (slice, channel_b) = pwm_slice_channel(pin);
        let base = PWM_BASE + 0x14 * slice as usize;
        unsafe {
            let cur = rd(base + 0x0c);
            let next = if channel_b { cur & 0x0000_ffff } else { cur & 0xffff_0000 };
            wr(base + 0x0c, next);
            if !self.slice_has_servo(slice) {
                self.pwm_slice_top[slice as usize] = 999;
                wr(base + 0x10, 999);
            }
        }
    }

    fn servo_write_hw(&mut self, pin: u8, angle: f32) -> (u8, u32) {
        let a = if angle.is_finite() { angle.clamp(0.0, 180.0) } else { 90.0 };
        let pulse_us = (500.0 + a * (1900.0 / 180.0) + 0.5) as u32;
        let pulse_us = pulse_us.clamp(500, 2400);
        let deg_u8 = (a + 0.5) as u8;

        self.pwm_active &= !(1 << pin);
        self.servo_active |= 1 << pin;
        self.servo_angle[pin as usize] = deg_u8;
        pad_digital(pin, PinMode::Drive);
        gpio_func(pin, 4); // PWM

        let (slice, channel_b) = pwm_slice_channel(pin);
        let base = PWM_BASE + 0x14 * slice as usize;
        self.pwm_slice_top[slice as usize] = 19_999; // 20 ms period = 50 Hz @ 1 MHz
        unsafe {
            wr(base + 0x04, 125 << 4); // 125 MHz / 125 = 1 MHz (1 us/tick)
            wr(base + 0x10, 19_999);
            let cur = rd(base + 0x0c);
            let next = if channel_b {
                (cur & 0x0000_ffff) | (pulse_us << 16)
            } else {
                (cur & 0xffff_0000) | pulse_us
            };
            wr(base + 0x0c, next);
            wr(base + 0x00, 1);
            let en = rd(PWM_BASE + 0xa0);
            wr(PWM_BASE + 0xa0, en | (1 << slice));
        }
        self.modes[pin as usize] = PinMode::Drive as u8;
        (deg_u8, pulse_us)
    }

    fn pwm_write_hw(&mut self, pin: u8, percent: f32) {
        let mut duty = if percent.is_finite() { percent } else { 0.0 };
        if duty < 0.0 {
            duty = 0.0;
        }
        if duty > 100.0 {
            duty = 100.0;
        }
        if is_led_pin(pin) {
            duty = 100.0 - duty;
        }
        self.servo_stop_hw(pin);
        pad_digital(pin, PinMode::Drive);
        gpio_func(pin, 4); // PWM
        self.pwm_active |= 1 << pin;
        let (slice, channel_b) = pwm_slice_channel(pin);
        let base = PWM_BASE + 0x14 * slice as usize;
        // Preserve 50 Hz frame rate if the sibling channel on this slice is driving a servo.
        let top = if self.slice_has_servo(slice) {
            self.pwm_slice_top[slice as usize] as u32
        } else {
            self.pwm_slice_top[slice as usize] = 999;
            999
        };
        unsafe {
            wr(base + 0x04, 125 << 4);
            wr(base + 0x10, top);
            wr(base + 0x00, 1);
            let count = if duty <= 0.0 {
                0
            } else if duty >= 100.0 {
                top + 1
            } else {
                (duty * ((top + 1) as f32) / 100.0 + 0.5) as u32
            };
            let cur = rd(base + 0x0c);
            let next = if channel_b {
                (cur & 0x0000_ffff) | (count << 16)
            } else {
                (cur & 0xffff_0000) | count
            };
            wr(base + 0x0c, next);
            let en = rd(PWM_BASE + 0xa0);
            wr(PWM_BASE + 0xa0, en | (1 << slice));
        }
        self.modes[pin as usize] = PinMode::Drive as u8;
    }

    fn apply_pin_out_mv(&mut self, gpio: u8, mv: u16) -> u8 {
        self.servo_stop_hw(gpio);
        if mv == 0 {
            self.pwm_active &= !(1 << gpio);
            pad_digital(gpio, PinMode::Drive);
            gpio_func(gpio, 5);
            self.sio_out(gpio, false);
            self.sio_oe(gpio, true);
            self.modes[gpio as usize] = PinMode::Drive as u8;
            0
        } else if mv >= 3300 {
            self.pwm_active &= !(1 << gpio);
            pad_digital(gpio, PinMode::Drive);
            gpio_func(gpio, 5);
            self.sio_out(gpio, true);
            self.sio_oe(gpio, true);
            self.modes[gpio as usize] = PinMode::Drive as u8;
            100
        } else {
            let pct = mv as f32 * 100.0 / 3300.0;
            self.pwm_write_hw(gpio, pct);
            ((mv as u32 * 100 + 1650) / 3300) as u8
        }
    }

    fn pin_release_gpio(&mut self, gpio: u8) {
        self.manual_dir[gpio as usize] = 0;
        self.manual_mv[gpio as usize] = 0;
        self.servo_stop_hw(gpio);
        self.pwm_active &= !(1 << gpio);
        pad_digital(gpio, PinMode::Look);
        gpio_func(gpio, 5);
        self.sio_oe(gpio, false);
        self.modes[gpio as usize] = 0xff;
    }

    fn pin_service(&mut self) {
        while let Some((kind, idx, mv)) = dequeue_pin_cmd() {
            if kind == 4 {
                for d in 0..11usize {
                    let gpio = D_PIN_GPIO[d];
                    if self.manual_dir[gpio as usize] != 3 {
                        self.pin_release_gpio(gpio);
                    }
                }
                say(self, "[s6f0m] pin all off\r\n");
            } else if (idx as usize) < 11 {
                let d = idx as usize;
                let gpio = D_PIN_GPIO[d];
                let name = D_PIN_NAME[d];
                if !self.pin_rate_ok(d) {
                    say(self, "[s6f0m] err: rate limit — wait 100 ms\r\n");
                } else if self.manual_dir[gpio as usize] == 3 {
                    say(self, "[s6f0m] err: ");
                    say(self, name);
                    say(self, " is in use by I2S — stop I2S first\r\n");
                } else if kind == 1 {
                    if self.manual_dir[gpio as usize] == 2 || self.manual_dir[gpio as usize] == 4 {
                        say(self, "[s6f0m] err: ");
                        say(self, name);
                        say(self, " is in Output/Servo mode — release Output before Input\r\n");
                    } else {
                        self.manual_dir[gpio as usize] = 1;
                        self.manual_mv[gpio as usize] = 0;
                        self.servo_stop_hw(gpio);
                        self.pwm_active &= !(1 << gpio);
                        self.modes[gpio as usize] = PinMode::Look as u8;
                        let (val, raw, got_mv) = self.read_input_pin(gpio);
                        say(self, "[s6f0m] pin ");
                        say(self, name);
                        say(self, " in val=");
                        say_u32(self, if val { 1 } else { 0 });
                        say(self, " raw=");
                        if raw >= 0 { say_u32(self, raw as u32); } else { say(self, "-1"); }
                        say(self, " mv=");
                        if got_mv >= 0 { say_u32(self, got_mv as u32); } else { say(self, "-1"); }
                        say(self, "\r\n");
                    }
                } else if kind == 2 {
                    if self.manual_dir[gpio as usize] == 1 {
                        say(self, "[s6f0m] err: ");
                        say(self, name);
                        say(self, " is in Input mode — release Input before sending voltage\r\n");
                    } else {
                        let clamped = mv.min(3300);
                        self.manual_dir[gpio as usize] = 2;
                        self.manual_mv[gpio as usize] = clamped;
                        let duty = self.apply_pin_out_mv(gpio, clamped);
                        say(self, "[s6f0m] pin ");
                        say(self, name);
                        say(self, " out mv=");
                        say_u32(self, clamped as u32);
                        say(self, " duty=");
                        say_u32(self, duty as u32);
                        say(self, "\r\n");
                    }
                } else if kind == 5 {
                    if self.manual_dir[gpio as usize] == 1 {
                        say(self, "[s6f0m] err: ");
                        say(self, name);
                        say(self, " is in Input mode — release Input before driving servo\r\n");
                    } else {
                        let angle = mv.min(180);
                        self.manual_dir[gpio as usize] = 4;
                        self.manual_mv[gpio as usize] = angle;
                        let (deg, us) = self.servo_write_hw(gpio, angle as f32);
                        say(self, "[s6f0m] pin ");
                        say(self, name);
                        say(self, " servo angle=");
                        say_u32(self, deg as u32);
                        say(self, " us=");
                        say_u32(self, us);
                        say(self, "\r\n");
                    }
                } else if kind == 3 {
                    self.pin_release_gpio(gpio);
                    say(self, "[s6f0m] pin ");
                    say(self, name);
                    say(self, " off\r\n");
                }
            }
        }
        if unsafe { PIN_POLL_PENDING } {
            unsafe { PIN_POLL_PENDING = false; }
            let now = timer_us();
            if self.poll_last_valid && now.wrapping_sub(self.poll_last_us) < PIN_POLL_MIN_US {
                return;
            }
            self.poll_last_us = now;
            self.poll_last_valid = true;
            let mut any = false;
            say(self, "[s6f0m] pinpoll");
            for d in 0..11usize {
                let gpio = D_PIN_GPIO[d];
                let md = self.manual_dir[gpio as usize];
                if md == 0 {
                    continue;
                }
                any = true;
                say(self, " ");
                say(self, D_PIN_NAME[d]);
                if md == 1 {
                    let (val, _raw, got_mv) = self.read_input_pin(gpio);
                    say(self, ":in:");
                    say_u32(self, if val { 1 } else { 0 });
                    say(self, ":");
                    if got_mv >= 0 { say_u32(self, got_mv as u32); } else { say(self, "-1"); }
                } else if md == 2 {
                    say(self, ":out:");
                    say_u32(self, self.manual_mv[gpio as usize] as u32);
                } else if md == 4 {
                    say(self, ":servo:");
                    say_u32(self, self.manual_mv[gpio as usize] as u32);
                } else {
                    say(self, ":i2s:1");
                }
            }
            if !any {
                say(self, " none");
            }
            say(self, "\r\n");
        }
    }

    // ---- PIO1 16-bit Stereo I2S TX tone generator ----

    fn i2s_stop_hw(&mut self) {
        if !self.i2s_active {
            return;
        }
        unsafe {
            wr(PIO1_BASE + 0x00, 0);
        }
        let (bd, ld, dd) = I2S_PRESETS[self.i2s_preset as usize % 3];
        for d in [bd, ld, dd] {
            let gpio = D_PIN_GPIO[d as usize];
            self.pin_release_gpio(gpio);
        }
        self.i2s_active = false;
    }

    fn i2s_next_word(&mut self) -> u32 {
        let idx = (self.i2s_phase >> 26) as usize;
        let base: i32 = match self.i2s_wave {
            1 => if self.i2s_phase & 0x8000_0000 != 0 { 22_000 } else { -22_000 },
            2 => ((self.i2s_phase >> 16) as i32) - 32_768,
            _ => SINE64[idx] as i32,
        };
        let sample = ((base * self.i2s_vol as i32) / 100).clamp(-32_767, 32_767) as i16;
        self.i2s_phase = self.i2s_phase.wrapping_add(self.i2s_phase_inc);
        let u = sample as u16 as u32;
        (u << 16) | u
    }

    fn i2s_configure_pio1(&mut self, bclk_gpio: u8, dout_gpio: u8, rate_hz: u32) -> bool {
        let lrclk_gpio = bclk_gpio + 1;
        let div_q8 = (125_000_000u64 << 8) / (rate_hz as u64 * 64);
        let div_int = (div_q8 >> 8).clamp(1, 65_535) as u32;
        let div_frac = (div_q8 & 0xff) as u32;
        unsafe {
            wr(PIO1_BASE + 0x00, 0);
            wr(PIO1_BASE + 0x00, (1 << 4) | (1 << 8));
            wr(PIO1_BASE + 0x00, 0);

            // 16-bit stereo Philips-style I2S TX (side_set 2: bit0=BCLK, bit1=LRCLK, 64 cycles/frame).
            wr(PIO1_BASE + 0x48, 0x7001); // 0: out pins, 1    side 0b10
            wr(PIO1_BASE + 0x4c, 0x1840); // 1: jmp x--, 0     side 0b11
            wr(PIO1_BASE + 0x50, 0x6001); // 2: out pins, 1    side 0b00
            wr(PIO1_BASE + 0x54, 0xa822); // 3: mov x, y       side 0b01
            wr(PIO1_BASE + 0x58, 0x6001); // 4: out pins, 1    side 0b00
            wr(PIO1_BASE + 0x5c, 0x0844); // 5: jmp x--, 4     side 0b01
            wr(PIO1_BASE + 0x60, 0x7001); // 6: out pins, 1    side 0b10
            wr(PIO1_BASE + 0x64, 0xb822); // 7: mov x, y       side 0b11

            wr(PIO1_BASE + 0xc8, (div_int << 16) | (div_frac << 8));
            // EXECCTRL: SIDE_EN=0, WRAP_TOP=7, WRAP_BOTTOM=0.
            wr(PIO1_BASE + 0xcc, 0x0000_7000);
            // Reset TX FIFO, then FJOIN_TX | PULL_THRESH=32 (0) | MSB-first | AUTOPULL.
            wr(PIO1_BASE + 0xd0, 0);
            wr(PIO1_BASE + 0xd0, 0x4002_0000);

            // Configure pin directions for BCLK+LRCLK then DOUT.
            wr(PIO1_BASE + 0xdc, (2 << 26) | ((bclk_gpio as u32) << 5));
            wr(PIO1_BASE + 0xd8, 0xe083); // SET PINDIRS, 3
            wr(PIO1_BASE + 0xdc, (1 << 26) | (dout_gpio as u32) << 5);
            wr(PIO1_BASE + 0xd8, 0xe081); // SET PINDIRS, 1

            // Final PINCTRL: SIDESET_COUNT=2, OUT_COUNT=1, SIDESET_BASE=bclk, OUT_BASE=dout.
            wr(
                PIO1_BASE + 0xdc,
                (2 << 29) | (1 << 20) | ((bclk_gpio as u32) << 10) | (dout_gpio as u32),
            );
            wr(PIO1_BASE + 0xd8, 0xe04e); // SET Y, 14
            wr(PIO1_BASE + 0xd8, 0xe02e); // SET X, 14
            wr(PIO1_BASE + 0xd8, 0x0000); // JMP 0

            // Connect pads to PIO1 (F7).
            pad_digital_strong(bclk_gpio);
            pad_digital_strong(lrclk_gpio);
            pad_digital_strong(dout_gpio);
            gpio_func(bclk_gpio, 7);
            gpio_func(lrclk_gpio, 7);
            gpio_func(dout_gpio, 7);

            for _ in 0..8 {
                let w = self.i2s_next_word();
                if rd(PIO1_BASE + 0x04) & (1 << 16) != 0 {
                    break;
                }
                wr(PIO1_BASE + 0x10, w);
            }
            wr(PIO1_BASE + 0x00, 1);
        }
        true
    }

    fn i2s_service(&mut self) {
        if unsafe { I2S_CMD_PENDING } {
            let (start, preset, rate, freq, vol, wave) = unsafe {
                I2S_CMD_PENDING = false;
                (I2S_CMD_START, I2S_CMD_PRESET, I2S_CMD_RATE, I2S_CMD_FREQ, I2S_CMD_VOL, I2S_CMD_WAVE)
            };
            let now = timer_us();
            if self.i2s_last_valid && now.wrapping_sub(self.i2s_last_us) < I2S_MIN_INTERVAL_US {
                say(self, "[s6f0m] err: I2S rate limit — wait 150 ms\r\n");
            } else {
                self.i2s_last_us = now;
                self.i2s_last_valid = true;
                if !start {
                    self.i2s_stop_hw();
                    say(self, "[s6f0m] i2s off\r\n");
                } else {
                    let (bd, ld, dd) = I2S_PRESETS[preset as usize % 3];
                    let bg = D_PIN_GPIO[bd as usize];
                    let lg = D_PIN_GPIO[ld as usize];
                    let dg = D_PIN_GPIO[dd as usize];
                    let busy = [bg, lg, dg].iter().any(|&g| {
                        let md = self.manual_dir[g as usize];
                        md == 1 || md == 2
                    });
                    if busy {
                        say(self, "[s6f0m] err: I2S preset pin locked as Input/Output — release it first\r\n");
                    } else if lg != bg + 1 {
                        say(self, "[s6f0m] err: I2S BCLK and LRCLK must be adjacent GPIOs\r\n");
                    } else {
                        if self.i2s_active {
                            self.i2s_stop_hw();
                        }
                        self.i2s_preset = preset;
                        self.i2s_rate = rate;
                        self.i2s_freq = freq;
                        self.i2s_vol = vol;
                        self.i2s_wave = wave;
                        self.i2s_phase = 0;
                        self.i2s_phase_inc = (((freq as u64) << 32) / (rate as u64)) as u32;
                        for g in [bg, lg, dg] {
                            self.pwm_active &= !(1 << g);
                            self.manual_dir[g as usize] = 3;
                            self.manual_mv[g as usize] = 0;
                        }
                        let _ = self.i2s_configure_pio1(bg, dg, rate);
                        self.i2s_active = true;
                        say(self, "[s6f0m] i2s on p=");
                        say_u32(self, preset as u32);
                        say(self, " rate=");
                        say_u32(self, rate);
                        say(self, " freq=");
                        say_u32(self, freq);
                        say(self, " vol=");
                        say_u32(self, vol as u32);
                        say(self, " wave=");
                        say(self, match wave { 1 => "square", 2 => "saw", _ => "sine" });
                        say(self, " bclk=");
                        say(self, D_PIN_NAME[bd as usize]);
                        say(self, " lrclk=");
                        say(self, D_PIN_NAME[ld as usize]);
                        say(self, " dout=");
                        say(self, D_PIN_NAME[dd as usize]);
                        say(self, "\r\n");
                    }
                }
            }
        }
        if self.i2s_active {
            // Keep the 8-word PIO1 TX FIFO topped up continuously.
            let mut n = 0u8;
            while unsafe { rd(PIO1_BASE + 0x04) & (1 << 16) == 0 } && n < 8 {
                let w = self.i2s_next_word();
                unsafe {
                    wr(PIO1_BASE + 0x10, w);
                }
                n += 1;
            }
        }
    }

    // Apply the latest Workbench Lights command to the real onboard LEDs.
    fn live_apply(&mut self) {
        let (target, r, g, b) = unsafe {
            LIVE_DIRTY = false;
            (LIVE_TARGET, LIVE_R, LIVE_G, LIVE_B)
        };
        if target == 1 {
            if !self.saved_neo_active {
                self.saved_neo_active = true;
                self.saved_neo_pin = self.neo_pin;
                self.saved_neo_count = self.neo_count;
                self.saved_neo_bright = self.neo_bright;
                self.saved_neo_px0 = self.neo_pixels[0];
            }
            if self.neo_pin != 12 {
                self.neo_power_on();
                self.pwm_active &= !(1 << 12);
                self.neo_pin = 12;
                self.neo_count = 1;
                self.neo_bright = 100;
                self.neo_pixels[0] = [0, 0, 0];
                self.neo_configure_pio(12);
            }
            self.neo_bright = 100;
            self.neo_pixels[0] = [r, g, b];
            let _ = <Self as Board>::neo_show(self, 12);
            say(self, "[s6f0m] live neo ");
        } else {
            let _ = <Self as Board>::pwm_write(self, 17, r as f32 * 100.0 / 255.0);
            let _ = <Self as Board>::pwm_write(self, 16, g as f32 * 100.0 / 255.0);
            let _ = <Self as Board>::pwm_write(self, 25, b as f32 * 100.0 / 255.0);
            say(self, "[s6f0m] live rgb ");
        }
        say_u32(self, r as u32);
        say(self, " ");
        say_u32(self, g as u32);
        say(self, " ");
        say_u32(self, b as u32);
        say(self, "\r\n");
    }

    // Pause the program while the Workbench Lights tab is live. The program
    // continues when the host sends "@s6 run".
    fn live_service(&mut self) {
        self.live_apply();
        while unsafe { LIVE_MODE } {
            usb_poll();
            self.info_service();
            self.pin_service();
            self.i2s_service();
            if unsafe { LIVE_DIRTY } {
                self.live_apply();
            }
            let wait_us = if self.i2s_active { 80 } else { 1_000 };
            let t0 = timer_us();
            while timer_us().wrapping_sub(t0) < wait_us {
                usb_poll();
                self.i2s_service();
            }
        }
        if self.saved_neo_active {
            self.saved_neo_active = false;
            let prev_pin = self.saved_neo_pin;
            self.neo_pin = prev_pin;
            self.neo_count = self.saved_neo_count;
            self.neo_bright = self.saved_neo_bright;
            self.neo_pixels[0] = self.saved_neo_px0;
            if prev_pin != 0xff {
                self.neo_configure_pio(prev_pin);
                let _ = <Self as Board>::neo_show(self, prev_pin);
            } else {
                // Clear the onboard NeoPixel when resuming a sketch that did not initialize one.
                self.neo_pin = 12;
                self.neo_count = 1;
                self.neo_pixels[0] = [0, 0, 0];
                let _ = <Self as Board>::neo_show(self, 12);
                self.neo_pin = 0xff;
                self.neo_count = 0;
            }
        }
        unsafe {
            LIVE_DIRTY = false;
        }
        say(self, "[s6f0m] live off, program resumed\r\n");
    }
}

impl Board for Rp2040Board {
    fn gpio_mode(&mut self, pin: u8, mode: PinMode) -> BResult<()> {
        pin_valid(pin)?;
        if self.manual_dir[pin as usize] != 0 {
            return Ok(());
        }
        self.servo_stop_hw(pin);
        self.pwm_active &= !(1 << pin);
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
        if self.manual_dir[pin as usize] != 0 {
            return Ok(());
        }
        // lume() works without a separate knot(..., drive) and also reclaims pins from PWM.
        if self.modes[pin as usize] != PinMode::Drive as u8
            || (self.pwm_active & (1 << pin)) != 0
            || (self.servo_active & (1 << pin)) != 0
        {
            self.servo_stop_hw(pin);
            self.pwm_active &= !(1 << pin);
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
        if self.manual_dir[pin as usize] != 0 {
            return Ok(());
        }
        if self.modes[pin as usize] != PinMode::Drive as u8 {
            return Err("flip needs a pin configured as drive");
        }
        if (self.pwm_active & (1 << pin)) != 0 || (self.servo_active & (1 << pin)) != 0 {
            self.servo_stop_hw(pin);
            self.pwm_active &= !(1 << pin);
            pad_digital(pin, PinMode::Drive);
            gpio_func(pin, 5); // SIO
            self.sio_oe(pin, true);
        }
        unsafe {
            wr(SIO_BASE + 0x1c, 1 << pin);
        }
        Ok(())
    }

    fn pwm_write(&mut self, pin: u8, percent: f32) -> BResult<()> {
        pin_valid(pin)?;
        if self.manual_dir[pin as usize] != 0 {
            return Ok(());
        }
        self.pwm_write_hw(pin, percent);
        Ok(())
    }

    fn pwm_stop(&mut self, pin: u8) -> BResult<()> {
        pin_valid(pin)?;
        // Logical 0 percent keeps active-low LEDs off.
        self.pwm_write(pin, 0.0)
    }

    fn servo_write(&mut self, pin: u8, angle: f32) -> BResult<()> {
        pin_valid(pin)?;
        if is_led_pin(pin) || pin == 11 || pin == 12 {
            return Err("servo needs an edge pin (D0..D10)");
        }
        if self.manual_dir[pin as usize] != 0 {
            return Ok(());
        }
        let _ = self.servo_write_hw(pin, angle);
        Ok(())
    }

    fn servo_stop(&mut self, pin: u8) -> BResult<()> {
        pin_valid(pin)?;
        if self.manual_dir[pin as usize] != 0 {
            return Ok(());
        }
        self.servo_stop_hw(pin);
        pad_digital(pin, PinMode::Look);
        gpio_func(pin, 5);
        self.sio_oe(pin, false);
        self.modes[pin as usize] = 0xff;
        Ok(())
    }

    fn adc_read(&mut self, pin: u8) -> BResult<f32> {
        if !is_adc_pin(pin) {
            return Err("sense/volt need an ADC pin (D0..D3)");
        }
        if self.manual_dir[pin as usize] == 2 || self.manual_dir[pin as usize] == 3 || self.manual_dir[pin as usize] == 4 {
            if self.manual_dir[pin as usize] == 4 {
                return Ok(0.0);
            }
            return Ok(self.manual_mv[pin as usize] as f32 * 4095.0 / 3300.0);
        }
        let raw = self.adc_read_raw_unchecked(pin).ok_or("ADC conversion timed out")?;
        if self.manual_dir[pin as usize] == 1 {
            pad_digital(pin, PinMode::Look);
            gpio_func(pin, 5);
            self.sio_oe(pin, false);
        }
        Ok(raw as f32)
    }

    fn temp_c(&mut self) -> BResult<f32> {
        // EN (bit 0) | TS_EN (bit 1, NOT bit 4 RROBIN!) | AINSEL=4 (bits 14:12)
        let sel = 1u32 | (1 << 1) | (4 << 12);
        unsafe {
            wr(ADC_BASE + 0x00, sel);
            delay_us(50);
            let t0 = timer_us();
            while rd(ADC_BASE + 0x00) & (1 << 8) == 0 {
                if timer_us().wrapping_sub(t0) > 5_000 {
                    return Err("temperature ADC not ready");
                }
            }
            wr(ADC_BASE + 0x00, sel | (1 << 2)); // START_ONCE
            let t1 = timer_us();
            while rd(ADC_BASE + 0x00) & (1 << 8) == 0 {
                if timer_us().wrapping_sub(t1) > 5_000 {
                    return Err("temperature ADC conversion timed out");
                }
            }
            let raw = (rd(ADC_BASE + 0x04) & 0xfff) as f32;
            let volts = raw * 3.3 / 4096.0;
            Ok(27.0 - (volts - 0.706) / 0.001721)
        }
    }

    fn delay_ms(&mut self, ms: f32) {
        self.info_service();
        self.pin_service();
        self.i2s_service();
        if unsafe { LIVE_MODE } {
            self.live_service();
        }
        if !ms.is_finite() || ms <= 0.0 {
            return;
        }
        let us = if ms >= 1_000_000.0 {
            1_000_000_000u32
        } else {
            (ms * 1000.0 + 0.5) as u32
        };
        let mut remaining = us;
        while remaining > 0 {
            let max_step = if self.i2s_active { 80 } else { 1_000 };
            let step = remaining.min(max_step);
            let step_start = timer_us();
            while timer_us().wrapping_sub(step_start) < step {
                usb_poll();
                self.info_service();
                self.pin_service();
                self.i2s_service();
                if unsafe { LIVE_MODE } {
                    self.live_service();
                }
            }
            remaining -= step;
        }
        usb_poll();
        self.info_service();
        self.pin_service();
        self.i2s_service();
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
        self.servo_stop_hw(sda);
        self.servo_stop_hw(scl);
        self.pwm_active &= !((1 << sda) | (1 << scl));
        gpio_func(sda, 5);
        gpio_func(scl, 5);
        // Output latch stays 0; OE toggles between high-Z pull-up (release) and LOW (drive).
        self.sio_out(sda, false);
        self.sio_out(scl, false);
        self.sio_oe(sda, false);
        self.sio_oe(scl, false);
        self.modes[sda as usize] = PinMode::Rise as u8;
        self.modes[scl as usize] = PinMode::Rise as u8;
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
            let t0 = timer_us();
            while rd(SPI0_BASE + 0x0c) & (1 << 1) == 0 {
                if timer_us().wrapping_sub(t0) > 10_000 {
                    return Err("SPI TX FIFO timed out");
                }
            }
            wr(SPI0_BASE + 0x08, byte as u32);
            let t1 = timer_us();
            while rd(SPI0_BASE + 0x0c) & (1 << 2) == 0 {
                if timer_us().wrapping_sub(t1) > 10_000 {
                    return Err("SPI RX FIFO timed out");
                }
            }
            let got = (rd(SPI0_BASE + 0x08) & 0xff) as u8;
            let t2 = timer_us();
            while rd(SPI0_BASE + 0x0c) & (1 << 4) != 0 {
                if timer_us().wrapping_sub(t2) > 10_000 {
                    return Err("SPI busy flag timed out");
                }
            }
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
            self.neo_power_on();
        }
        self.servo_stop_hw(pin);
        self.pwm_active &= !(1 << pin);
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
            wr(PIO0_BASE + 0x00, (1 << 4) | (1 << 8));
            wr(PIO0_BASE + 0xd8, 0xe081); // Ensure PINDIRS=1
            wr(PIO0_BASE + 0xd8, 0x0000); // Force PC back to 0
            wr(PIO0_BASE + 0x00, 1);
        }
        for i in 0..self.neo_count as usize {
            let r = self.neo_apply_bright(self.neo_pixels[i][0]);
            let g = self.neo_apply_bright(self.neo_pixels[i][1]);
            let b = self.neo_apply_bright(self.neo_pixels[i][2]);
            let word = ((g as u32) << 24) | ((r as u32) << 16) | ((b as u32) << 8);
            // Never busy-wait without servicing USB: keep the CDC port and the
            // 1200-baud BOOTSEL touch alive, and time out instead of wedging
            // the whole board if the PIO state machine stops draining.
            let t0 = timer_us();
            while unsafe { rd(PIO0_BASE + 0x04) & (1 << 16) != 0 } {
                usb_poll();
                if timer_us().wrapping_sub(t0) > 5_000 {
                    return Err("NeoPixel PIO stalled (TX FIFO full); check the data pin");
                }
            }
            unsafe {
                wr(PIO0_BASE + 0x10, word);
            }
        }
        let t1 = timer_us();
        while unsafe { rd(PIO0_BASE + 0x04) & (1 << 24) == 0 } {
            usb_poll();
            if timer_us().wrapping_sub(t1) > 10_000 {
                return Err("NeoPixel PIO did not finish the frame");
            }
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

fn idle_loop(board: &mut Rp2040Board) -> ! {
    loop {
        usb_poll();
        board.info_service();
        board.pin_service();
        board.i2s_service();
        if unsafe { LIVE_MODE } {
            board.live_service();
        }
        delay_us(if board.i2s_active { 80 } else { 1_000 });
    }
}

#[no_mangle]
pub extern "C" fn rust_entry() -> ! {
    let mut board = Rp2040Board::new();
    board.init_hardware();
    say(&mut board, "\r\nS6F0M RP2040 runtime v0.5.0 · USB CDC 2e8a:000a\r\n");

    let len = match module_len_at_flash() {
        Some(len) => len,
        None => {
            say(&mut board, "No S6F0M program found. Flash a UF2 made by s6f0m build.\r\n");
            idle_loop(&mut board);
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
            idle_loop(&mut board);
        }
    };

    // Hidden built-in line present in every S6F0M program: send live RAM,
    // flash and function budget data over USB CDC and listen for a 1200-baud BOOTSEL touch.
    {
        let ram_tenths = ((core::mem::size_of::<Vm>() + 2048) as u32 * 10 + 512) / 1024;
        let module_kb_tenths = (len as u32 * 10) / 1024;
        // Compiler budget: 69 API fns (48 built-ins + 21 built-in Fog crafts) + all VM funcs except <init>.
        let budget_funcs = 69u32 + (vm.n_funcs() as u32).saturating_sub(1);
        board.last_ram_tenths = ram_tenths;
        board.last_mod_tenths = module_kb_tenths;
        board.last_budget_funcs = budget_funcs;
        say(&mut board, "[s6f0m] auto serial: USB CDC 115200 · 1200-baud touch = BOOTSEL · RAM ");
        say_u32(&mut board, ram_tenths / 10);
        say(&mut board, ".");
        say_u32(&mut board, ram_tenths % 10);
        say(&mut board, " KB / 264 KB · module ");
        say_u32(&mut board, module_kb_tenths / 10);
        say(&mut board, ".");
        say_u32(&mut board, module_kb_tenths % 10);
        say(&mut board, " KB · functions ");
        say_u32(&mut board, budget_funcs);
        say(&mut board, "/200\r\n");
    }

    if let Err(e) = vm.run(&mut board, vm.init_idx, &[]) {
        report_error(&mut board, &vm, e);
        say(&mut board, "Halted.\r\n");
        idle_loop(&mut board);
    }
    if let Some(state) = vm.state_idx {
        if let Err(e) = vm.run(&mut board, state, &[]) {
            report_error(&mut board, &vm, e);
            say(&mut board, "Halted.\r\n");
            idle_loop(&mut board);
        }
    }
    match vm.pool_idx {
        Some(pool) => loop {
            usb_poll();
            board.info_service();
            board.pin_service();
            board.i2s_service();
            if unsafe { LIVE_MODE } {
                board.live_service();
            }
            if let Err(e) = vm.run(&mut board, pool, &[]) {
                report_error(&mut board, &vm, e);
                say(&mut board, "Halted. Reset the board to run again.\r\n");
                idle_loop(&mut board);
            }
        },
        None => idle_loop(&mut board),
    }
}
