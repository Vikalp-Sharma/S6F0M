//! s6f0m command line: compiler, interpreter, converter, and UF2 builder.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use s6f0m::compiler::compile_file;
use s6f0m::converter::convert_path;
use s6f0m::fogdata::{builtin_fog, builtin_fog_craft_count, BUILTIN_FOGS};
use s6f0m::{build_firmware, Compiled, MockBoard};
use s6vm::*;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn dispatch(args: &[String]) -> Result<u8, String> {
    if args.is_empty() {
        print_help();
        return Ok(0);
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            print_help();
            Ok(0)
        }
        "-V" | "--version" | "version" => {
            println!("s6f0m {VERSION} (x86-64 Linux; XIAO RP2040 direct runtime)");
            Ok(0)
        }
        "run" => cmd_run(&args[1..]),
        "check" => cmd_check(&args[1..]),
        "build" => cmd_build(&args[1..]),
        "bytecode" => cmd_bytecode(&args[1..]),
        "convert" => cmd_convert(&args[1..]),
        "funcs" | "functions" => {
            cmd_funcs();
            Ok(0)
        }
        "fogs" => {
            cmd_fogs(&args[1..]);
            Ok(0)
        }
        "pins" => {
            cmd_pins();
            Ok(0)
        }
        "elfbin" => cmd_elfbin(&args[1..]),
        other => Err(format!("unknown command '{other}'. Try: s6f0m help")),
    }
}

fn print_help() {
    println!(
        "S6F0M {VERSION} - language, compiler, interpreter and RP2040 firmware builder\n\
\n\
USAGE\n\
  s6f0m run <file.s6> [options]       Compile and simulate on Linux\n\
  s6f0m check <file.s6>               Parse, resolve Fogs and check names/arity\n\
  s6f0m build <file.s6> [-o out.uf2]  Build a flashable XIAO RP2040 UF2\n\
  s6f0m bytecode <file.s6> [-o f.s6b] Write the S6F0M bytecode module\n\
  s6f0m convert <file|dir> [-o out]   Convert an Arduino/C++ library or sketch\n\
  s6f0m funcs                         List built-in functions and the budget\n\
  s6f0m fogs [Name]                   List or show built-in Fogs\n\
  s6f0m pins                          Show the XIAO RP2040 pin map\n\
  s6f0m version                       Show the version\n\
\n\
RUN OPTIONS\n\
  --pool N             Number of Pool{{ }} passes (default 3)\n\
  --no-trace           Hide simulated hardware events\n\
  --adc PIN=RAW        Simulated ADC value, e.g. --adc D0=2048\n\
  --input PIN=0|1      Simulated digital input, e.g. --input D1=1\n\
  --i2c-device ADDR    Attach a virtual I2C register device, e.g. 0x18\n\
  --reg A:R=VAL        Seed a virtual register, e.g. --reg 0x18:0x05=0x19\n\
  --uart TEXT          Queue text for uartget()\n\
  --temp C             Simulated on-die temperature\n\
\n\
BUILD OPTIONS\n\
  -o, --out PATH       UF2 output path (default: next to source)\n\
  --bytecode PATH      Also write the .s6b module\n\
\n\
CONVERT OPTIONS\n\
  -o, --out PATH       Output .fog/.s6 path (default: print to console)\n\
  --name NAME          Fog name for a library\n\
\n\
FOG SEARCH\n\
  Local Fogs: <program dir>/<Name>.fog, <program dir>/fogs/, ./fogs/\n\
  Built-in:   Halo, Beacon, Npxlm, Thermo, Servo"
    );
}

fn collect_fog_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("fogs"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            dirs.push(p.join("fogs"));
            dirs.push(p.join("../fogs"));
            dirs.push(p.join("../share/s6f0m/fogs"));
        }
    }
    dirs
}

fn compile_or_print(path: &str) -> Result<Compiled, u8> {
    match compile_file(Path::new(path), &collect_fog_dirs()) {
        Ok(c) => Ok(c),
        Err(diags) => {
            for d in diags {
                eprintln!("{d}");
            }
            Err(1)
        }
    }
}

fn print_compile_summary(c: &Compiled) {
    let s = &c.stats;
    println!(
        "compiled: {} API fns (built-ins + Fog helpers) + {} program crafts + {} entry blocks = {}/{} functions",
        s.api_functions,
        s.program_crafts,
        s.entries,
        s.total_functions,
        s.budget
    );
    println!(
        "bytecode: {} VM functions, {} globals, {} code bytes, {} text bytes ({} bytes total)",
        s.vm_functions,
        s.globals,
        s.code_bytes,
        s.data_bytes,
        s.code_bytes + s.data_bytes
    );
}

fn cmd_check(args: &[String]) -> Result<u8, String> {
    let path = args.first().ok_or("usage: s6f0m check <file.s6>")?;
    let c = match compile_or_print(path) {
        Ok(c) => c,
        Err(_) => return Ok(1),
    };
    print_compile_summary(&c);
    println!("OK: {path}");
    Ok(0)
}

fn cmd_build(args: &[String]) -> Result<u8, String> {
    let mut path: Option<String> = None;
    let mut out: Option<PathBuf> = None;
    let mut bytecode: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" => {
                i += 1;
                out = Some(PathBuf::from(args.get(i).ok_or("missing path after -o")?));
            }
            "--bytecode" => {
                i += 1;
                bytecode = Some(PathBuf::from(args.get(i).ok_or("missing path after --bytecode")?));
            }
            a if a.starts_with('-') => return Err(format!("unknown build option '{a}'")),
            a => path = Some(a.to_string()),
        }
        i += 1;
    }
    let path = path.ok_or("usage: s6f0m build <file.s6> [-o out.uf2]")?;
    let c = match compile_or_print(&path) {
        Ok(c) => c,
        Err(_) => return Ok(1),
    };
    let uf2 = build_firmware(&c.module).map_err(|e| e)?;
    let out = out.unwrap_or_else(|| Path::new(&path).with_extension("uf2"));
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
    }
    fs::write(&out, &uf2).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    if let Some(bc) = bytecode {
        fs::write(&bc, &c.module).map_err(|e| format!("cannot write {}: {e}", bc.display()))?;
    }
    print_compile_summary(&c);
    println!(
        "UF2: {} ({} bytes, {} blocks, RP2040 family 0xE48BFF56)",
        out.display(),
        uf2.len(),
        uf2.len() / 512
    );
    println!("Flash: hold BOOT, plug USB, copy the .uf2 to the RPI-RP2 drive.");
    println!("Console: USB CDC 2e8a:000a at 115200 8N1 + UART0 on D6/TX and D7/RX at 115200 8N1.");
    println!("Auto: 1200-baud serial touch enters BOOTSEL; every program sends RAM/flash telemetry at startup.");
    Ok(0)
}

fn cmd_bytecode(args: &[String]) -> Result<u8, String> {
    let mut path: Option<String> = None;
    let mut out: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" => {
                i += 1;
                out = Some(PathBuf::from(args.get(i).ok_or("missing path after -o")?));
            }
            a if a.starts_with('-') => return Err(format!("unknown bytecode option '{a}'")),
            a => path = Some(a.to_string()),
        }
        i += 1;
    }
    let path = path.ok_or("usage: s6f0m bytecode <file.s6> [-o out.s6b]")?;
    let c = match compile_or_print(&path) {
        Ok(c) => c,
        Err(_) => return Ok(1),
    };
    let out = out.unwrap_or_else(|| Path::new(&path).with_extension("s6b"));
    fs::write(&out, &c.module).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    println!("bytecode: {} ({} bytes)", out.display(), c.module.len());
    Ok(0)
}

fn parse_addr(text: &str) -> Result<u8, String> {
    let v = if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).map_err(|_| format!("bad number '{text}'"))?
    } else {
        text.parse::<u32>().map_err(|_| format!("bad number '{text}'"))?
    };
    if v > 0xff {
        return Err(format!("byte/address '{text}' is out of range (0..255)"));
    }
    Ok(v as u8)
}

fn parse_value(text: &str) -> Result<f32, String> {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        let v = u32::from_str_radix(hex, 16).map_err(|_| format!("bad number '{text}'"))?;
        return Ok(v as f32);
    }
    text.trim_end_matches("ms").parse::<f32>().map_err(|_| format!("bad number '{text}'"))
}

fn parse_pin(text: &str) -> Result<u8, String> {
    let lower = text.to_ascii_lowercase();
    if let Some(pin) = pin_lookup(&lower) {
        return Ok(pin);
    }
    if let Ok(n) = lower.parse::<u8>() {
        if n < 30 {
            return Ok(n);
        }
    }
    Err(format!("unknown pin '{text}' (use D0..D10, A0..A3, LEDR/LEDG/LEDB, NEOPIX)"))
}

fn cmd_run(args: &[String]) -> Result<u8, String> {
    let mut path: Option<String> = None;
    let mut cycles: u32 = 3;
    let mut trace = true;
    let mut adc_specs: Vec<String> = Vec::new();
    let mut input_specs: Vec<String> = Vec::new();
    let mut devices: Vec<String> = Vec::new();
    let mut regs: Vec<String> = Vec::new();
    let mut uart = String::new();
    let mut temp: Option<f32> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--pool" => {
                i += 1;
                let v = args.get(i).ok_or("missing number after --pool")?;
                cycles = v.parse::<u32>().map_err(|_| format!("bad --pool value '{v}'"))?;
                if cycles == 0 || cycles > 1_000_000 {
                    return Err("--pool must be 1..1000000".to_string());
                }
            }
            "--no-trace" | "--quiet" => trace = false,
            "--trace" => trace = true,
            "--adc" => {
                i += 1;
                adc_specs.push(args.get(i).ok_or("missing PIN=RAW after --adc")?.clone());
            }
            "--input" => {
                i += 1;
                input_specs.push(args.get(i).ok_or("missing PIN=0|1 after --input")?.clone());
            }
            "--i2c-device" => {
                i += 1;
                devices.push(args.get(i).ok_or("missing ADDR after --i2c-device")?.clone());
            }
            "--reg" => {
                i += 1;
                regs.push(args.get(i).ok_or("missing ADDR:REG=VAL after --reg")?.clone());
            }
            "--uart" => {
                i += 1;
                uart = args.get(i).ok_or("missing TEXT after --uart")?.clone();
            }
            "--temp" => {
                i += 1;
                let t = args.get(i).ok_or("missing temperature after --temp")?;
                temp = Some(t.parse::<f32>().map_err(|_| format!("bad temperature '{t}'"))?);
            }
            a if a.starts_with('-') => return Err(format!("unknown run option '{a}'")),
            a => path = Some(a.to_string()),
        }
        i += 1;
    }
    let path = path.ok_or("usage: s6f0m run <file.s6> [options]")?;
    let c = match compile_or_print(&path) {
        Ok(c) => c,
        Err(_) => return Ok(1),
    };
    let module = s6vm::Module::parse(&c.module).map_err(|e| e.to_string())?;
    let mut board = MockBoard::new(trace);
    for spec in &adc_specs {
        let (pin_s, val_s) = spec.split_once('=').ok_or_else(|| format!("bad --adc '{spec}' (use D0=2048)"))?;
        board.set_adc(parse_pin(pin_s)?, parse_value(val_s)?);
    }
    for spec in &input_specs {
        let (pin_s, val_s) = spec.split_once('=').ok_or_else(|| format!("bad --input '{spec}' (use D1=1)"))?;
        let high = match val_s.to_ascii_lowercase().as_str() {
            "1" | "on" | "high" | "true" => true,
            "0" | "off" | "low" | "false" => false,
            _ => return Err(format!("bad input value '{val_s}' (use 0 or 1)")),
        };
        board.set_input(parse_pin(pin_s)?, high);
    }
    for dev in &devices {
        board.add_i2c_device(parse_addr(dev)?);
    }
    for spec in &regs {
        let (left, val_s) = spec.split_once('=').ok_or_else(|| format!("bad --reg '{spec}' (use 0x18:0x05=0x19)"))?;
        let (addr_s, reg_s) = left.split_once(':').ok_or_else(|| format!("bad --reg '{spec}' (use 0x18:0x05=0x19)"))?;
        board.set_reg(parse_addr(addr_s)?, parse_addr(reg_s)?, parse_addr(val_s)?);
    }
    if !uart.is_empty() {
        board.push_uart_input(&uart);
    }
    if let Some(t) = temp {
        board.set_temp(t);
    }
    let mut vm = Vm::new(&c.module).map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), s6vm::S6Error> {
        vm.run(&mut board, vm.init_idx, &[])?;
        if let Some(s) = vm.state_idx {
            vm.run(&mut board, s, &[])?;
        }
        if let Some(p) = vm.pool_idx {
            for _ in 0..cycles {
                vm.run(&mut board, p, &[])?;
                if board.rebooted {
                    break;
                }
            }
        }
        Ok(())
    })();
    let out = board.take_output();
    print!("{out}");
    if let Err(e) = result {
        return Err(format!(
            "runtime error in {} at line {}: {}",
            vm.func_name(e.func),
            e.line,
            e.msg
        ));
    }
    println!(
        "# simulated {} Pool pass(es); heap: {} lists x {} items, {} globals, bytecode {} bytes",
        cycles.min(1_000_000),
        MAX_LISTS,
        MAX_LIST_LEN,
        module.n_globals,
        c.module.len()
    );
    Ok(0)
}

fn cmd_convert(args: &[String]) -> Result<u8, String> {
    let mut input: Option<String> = None;
    let mut out: Option<PathBuf> = None;
    let mut name: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" => {
                i += 1;
                out = Some(PathBuf::from(args.get(i).ok_or("missing path after -o")?));
            }
            "--name" => {
                i += 1;
                name = Some(args.get(i).ok_or("missing name after --name")?.clone());
            }
            a if a.starts_with('-') => return Err(format!("unknown convert option '{a}'")),
            a => input = Some(a.to_string()),
        }
        i += 1;
    }
    let input = input.ok_or("usage: s6f0m convert <file|dir> [-o out] [--name FogName]")?;
    let res = convert_path(Path::new(&input), name.as_deref())?;
    for w in &res.warnings {
        eprintln!("warning: {w}");
    }
    match out {
        Some(p) => {
            if let Some(parent) = p.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
                }
            }
            fs::write(&p, &res.source).map_err(|e| format!("cannot write {}: {e}", p.display()))?;
            eprintln!(
                "converted {} function(s), skipped {}; wrote {} ({})",
                res.converted.len(),
                res.skipped.len(),
                p.display(),
                if res.is_sketch { "sketch State/Pool" } else { "Fog" }
            );
        }
        None => print!("{}", res.source),
    }
    Ok(if res.is_sketch || !res.converted.is_empty() { 0 } else { 0 })
}

fn cmd_funcs() {
    println!("S6F0M built-in functions ({}):", BUILTINS.len());
    for b in BUILTINS {
        println!("  {:<36} {}", b.sig, b.doc);
    }
    let fog_helpers = builtin_fog_craft_count();
    println!("\nBuilt-in Fog helpers ({fog_helpers}):");
    for f in BUILTIN_FOGS {
        println!("  use {:<8} adds {} function(s) - {}", f.name, f.crafts, f.description);
    }
    let api = BUILTINS.len() + fog_helpers;
    println!(
        "\nBuilt-in API total: {api}. Standard program (State + Pool) uses {} of {} allowed functions.",
        api + 2,
        FUNC_BUDGET
    );
}

fn cmd_fogs(args: &[String]) {
    if let Some(name) = args.first() {
        match builtin_fog(name) {
            Some(f) => {
                println!("Fog {} - {}\n", f.name, f.description);
                print!("{}", f.source);
            }
            None => println!(
                "No built-in Fog '{}'. Built-ins: {}. Local Fogs are .fog files next to the program or in ./fogs/.",
                name,
                BUILTIN_FOGS.iter().map(|f| f.name).collect::<Vec<_>>().join(", ")
            ),
        }
        return;
    }
    println!("Built-in Fogs (use <Name>):");
    for f in BUILTIN_FOGS {
        println!("  {:<8} {} function(s)  {}", f.name, f.crafts, f.description);
    }
    println!("\nLocal Fog syntax:\n  Fog MyFog {{\n    craft hello(pin) {{\n      blink(pin, 2, 100ms, 100ms)\n    }}\n  }}\n  use MyFog\n  State {{ hello(D0) }}");
}

fn cmd_pins() {
    println!("Seeed Studio XIAO RP2040 pin map (language constants are case-insensitive):\n");
    println!("  {:<12} {:<5} {}", "XIAO", "GPIO", "Functions / notes");
    for (name, gpio, note) in PIN_TABLE {
        println!("  {name:<12} {gpio:<5} {note}");
    }
    println!("\nOnboard: NEOPIX data GPIO12 + NEOPWR power GPIO11; RGB LED R=GPIO17 G=GPIO16 B=GPIO25 (active-LOW).");
    println!("All GPIO are 3.3 V only. Aggregate GPIO current is limited; do not drive 5 V loads directly.");
    println!("ADC: 12-bit, 0..4095, 3.3 V reference. PWM: 8 slices, 1 kHz default (switches slice to 50 Hz / 500..2400 us for servo()).");
}

fn cmd_elfbin(args: &[String]) -> Result<u8, String> {
    let input = args.first().ok_or("usage: s6f0m elfbin <firmware.elf> <runtime.bin>")?;
    let output = args.get(1).ok_or("usage: s6f0m elfbin <firmware.elf> <runtime.bin>")?;
    let elf = fs::read(input).map_err(|e| format!("cannot read {input}: {e}"))?;
    if elf.len() < 52 || &elf[0..4] != b"\x7fELF" || elf[4] != 1 || elf[5] != 1 {
        return Err("not a little-endian ELF32 file".to_string());
    }
    let u16_at = |at: usize| -> Result<u16, String> {
        elf.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(|| "truncated ELF".to_string())
    };
    let u32_at = |at: usize| -> Result<u32, String> {
        elf.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| "truncated ELF".to_string())
    };
    let phoff = u32_at(28)? as usize;
    let phentsize = u16_at(42)? as usize;
    let phnum = u16_at(44)? as usize;
    let mut loads: Vec<(u32, &[u8])> = Vec::new();
    for i in 0..phnum {
        let at = phoff + i * phentsize;
        if u32_at(at)? != 1 {
            continue;
        }
        let off = u32_at(at + 4)? as usize;
        let paddr = u32_at(at + 12)?;
        let filesz = u32_at(at + 16)? as usize;
        if filesz == 0 {
            continue;
        }
        let end = off.checked_add(filesz).ok_or("bad ELF segment")?;
        if end > elf.len() {
            return Err("ELF segment outside file".to_string());
        }
        loads.push((paddr, &elf[off..end]));
    }
    if loads.is_empty() {
        return Err("ELF has no loadable segments".to_string());
    }
    let base = loads.iter().map(|(a, _)| *a).min().unwrap();
    let end = loads.iter().map(|(a, d)| *a as usize + d.len()).max().unwrap();
    if base != FLASH_BASE {
        eprintln!("warning: lowest load address is 0x{base:08x}, expected 0x{FLASH_BASE:08x}");
    }
    let mut image = vec![0u8; end - base as usize];
    for (addr, data) in loads {
        let at = (addr - base) as usize;
        image[at..at + data.len()].copy_from_slice(data);
    }
    fs::write(output, &image).map_err(|e| format!("cannot write {output}: {e}"))?;
    println!("wrote {output}: base 0x{base:08x}, {} bytes", image.len());
    Ok(0)
}
