# S6F0M language notes

S6F0M source files use `.s6` (examples) or can be stored in `.mfbs` workbench projects. The compiler emits S6F1 bytecode; it never generates C++ or Arduino code.

## Program shape

```s6
use Halo                  # optional Fog imports at the top

State {                   # runs once after reset
  yell("ready")
}

Pool {                    # loops forever after State
  rest(500ms)
}
```

`State` and `Pool` are optional individually, but a program needs at least one entry block to do work. Function budget = 48 API functions (46 built-ins + 2 Fog helpers) + Fog helpers pulled in + your `craft` functions + State + Pool. Maximum 200.

## Values and expressions

- Numbers are 32-bit floats. `1`, `2.5`, `0x1F`, `100k` (100000), `600ms` (0.6), `1kohm` (1000), `2khz` (2000) are valid.
- Truth: `0` and `unit` are false; non-zero and text are true.
- Operators: `+ - * / %`, comparisons `== != < <= > >=`, logic `and or not`, bitwise `& | ^ << >> ~`.
- Lists: `[1, 2, 3]`, index with `list[0]` (read/write). `count`, `push` work on lists. A list is one of 12 pool lists of up to 32 numbers. List values copy on assignment.
- Text: string literals `"..."`. Strings are limited to 768 bytes total per program.

## Statements

```s6
hold x = 0               # declare a local (type is inferred)
x = x + 1                # assignment
yell("x is", x)          # expression statement / call
when x > 10 {            # if
  x = 0
} otherwise {
  x = x + 1
}
while x < 5 {            # while loop
  x = x + 1
}
ring 8 as i {            # executes body for i = 0..7
  glow(D0, i * 12.5)
}
give x                   # return from a craft
```

`hold` is block scoped. Global `hold` at the top of a program is allowed (up to 48 globals) and persists between Pool passes.

## Crafts

```s6
craft blinkfast(pin, n) {
  blink(pin, n, 40, 40)
}

State {
  blinkfast(LEDB, 3)
}
```

- Names must be single lowercase words and not collide with a built-in.
- Parameters and locals share the 32-local-per-function limit.
- `craft` functions must end with `give` or a call expression is used as a statement.

## Fogs

A Fog is a library of crafts. File `fogs/Name.fog`:

```s6
Fog Name {
  craft begin() {
    wire(D4, D5, 100k)
    tell(0x18, 0x01, 0x60)
  }

  craft readvalue() {
    hold b = fetch(0x18, 0x05, 2)
    give b[0] * 256 + b[1]
  }
}
```

Usage:

```s6
use Name
State { begin() }
Pool {
  yell(readvalue())
  rest(1000)
}
```

Resolution order: built-in Fogs (`Halo`, `Beacon`) first, then `<program dir>/fogs`, `<program dir>`, `./fogs`, and any extra Fog directories passed by the host (the workbench adds its config `fogs/` directory and the project `fogs/` directory). Craft names must be lowercase and unique. A Fog may call built-ins and its own crafts; all crafts become normal VM functions (counted toward 200).

Built-in Fog helpers:

- `halo(pin, count, phase)` — paints a rainbow around `count` pixels at `phase` degrees.
- `beacon(pin, times, on_ms, off_ms)` — configures `pin` as drive and blinks it.

## Pin names and modes

Pin constants: `D0`/`A0`, `D1`/`A1`, `D2`/`A2`, `D3`/`A3`, `D4`/`SDA`, `D5`/`SCL`, `D6`/`TX`, `D7`/`RX`, `D8`/`SCK`, `D9`/`MISO`, `D10`/`MOSI`, `NEOPWR`, `NEOPIX`, `LEDR`, `LEDG`, `LEDB`.

Modes for `knot(pin, mode)`: `look` (input), `drive` (output), `rise` (pull-up input), `fall` (pull-down input).

`LEDR`, `LEDG` and `LEDB` are active-LOW on the board, but S6F0M uses logical levels: `lume(LEDR, on)` lights it, `glow(LEDR, 100)` is full on, `tint(r, g, b)` takes percentages 0..100.

## Built-ins quick reference

See the table in the root README. Notes:

- `glow` / `dim` / `fade` use hardware PWM at 1 kHz; valid on any board GPIO including onboard LEDs.
- `sense` returns 0..4095 on D0..D3; `volt` returns millivolts; `fever` returns the RP2040 temperature sensor in °C.
- `wire(sda, scl, hz)` starts software I2C (default D4/D5, 100 kHz). `tell` writes bytes, `fetch` reads a register, `hear` does a raw read, `ping` checks an address, `sniff` scans 0x08..0x77. Data calls must call `wire` first; the simulator auto-initializes default pins, firmware requires `wire`.
- `spinew` only accepts D8=SCK, D9=MISO, D10=MOSI.
- `uartopen` only accepts TX=D6 and RX=D7 on the XIAO RP2040; the console defaults to 115200 8N1.
- NeoPixel strips: `neoset(pin, count)` once, then `neopaint(pin, index, r, g, b)`, optional `neobright(pin, percent)`, `neoshow(pin)`, `neoclear(pin)`. `NEOPIX` also drives `NEOPWR` (GPIO11) HIGH.

## Errors and diagnostics

Compile errors report line and column. Runtime errors report function name and the last `Line` marker. Typical runtime errors: `expression stack underflow`, `division by zero`, `function call depth exceeded`, `list index out of range`, `pin is not connected on the XIAO RP2040`.

## Limits

- 200-function budget; 256 callable VM functions max.
- 48 globals, 32 locals per function, 192 locals total across live frames, 128 value stack, 16 call frames.
- 12 lists × 32 numbers, 768 B static strings + 8×32 B scratch strings.
- Code limit 16 MiB (firmware slot is 128 KiB at flash offset 0x20000, so keep real programs small).
- No closures, objects, recursion-heavy algorithms, interrupt handlers or dynamic allocation.
