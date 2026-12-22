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

`State` and `Pool` are optional individually, but a program needs at least one entry block to do work. Function budget = 69 API functions (48 built-ins + 21 built-in Fog helpers: Halo 1, Beacon 1, Npxlm 12, Thermo 2, Servo 5) + your `craft` functions (including crafts pulled in with `use`) + State + Pool. Maximum 200. A program with State + Pool uses 71/200; a program that uses Servo uses 76/200; a program that uses Npxlm uses 83/200.

## Easy words (for beginners)

The same language accepts friendlier words. They compile to the same bytecode, so the function budget does not change.

| Common word | Same as | Meaning |
|---|---|---|
| `Setup { }` / `Start { }` | `State { }` | Runs once at startup (`begin()` stays usable as a Fog craft name) |
| `Forever { }` | `Pool { }` | Loops forever after Setup |
| `let` / `var` | `hold` | Declare a variable (`let x = 0` or global `let ticks = 0`) |
| `fn` / `func` / `def` | `craft` | Define a helper function |
| `when` / `if` | `when` | Conditional; `elif`, `else`, `otherwise` branches |
| `repeat N { }` | `ring N { }` | Repeat without a counter (add `as i` to use a counter) |
| `loop { }` | `while 1 { }` | Loop forever |
| `until cond { }` | `while not cond { }` | Loop until the condition is true |
| `during cond { }` | `while cond { }` | Same as `while` |
| `break` / `halt` | `halt` | Leave the current loop |
| `continue` / `skip` | `skip` | Jump to the next loop pass |
| `return` | `give` | Return from a helper function |
| `x++` / `x--` | `x += 1` / `x -= 1` | Increment or decrement a variable |
| `&&` / `||` / `!` | `and` / `or` / `not` | Boolean operators |
| `on` / `off` | `1` / `0` | Boolean true / false |

Aliases for built-ins: `print` / `say` / `println` / `log` = `yell`; `sleep` / `wait` / `delay` = `rest`; `millis` / `ms` = `tick`; `micros` / `us` = `mote`; `reset` / `restart` = `reboot`; `mode` = `knot`; `write` = `lume`; `read` = `grab`; `toggle` = `flip`; `pwm` = `glow`; `rgb` = `tint`; `servoangle` / `servowrite` / `turn` = `servo`; `servodetach` / `servostop` = `servooff`; `adc` / `analog` = `sense`; `mv` / `voltage` = `volt`; `temp` / `celsius` = `fever`; `i2cinit` / `i2cnew` = `wire`; `i2cwrite` = `tell`; `i2cread` = `fetch`; `i2craw` = `hear`; `i2cping` = `ping`; `i2cscan` = `sniff`; `spiinit` = `spinew`; `spisend` = `spixfer`; `pixinit` = `neoset`; `pixset` = `neopaint`; `pixshow` = `neoshow`; `pixclear` = `neoclear`; `pixbright` = `neobright`; `len` / `size` = `count`; `append` / `add` = `push`; `int` / `trunc` = `whole`; `float` / `num` = `real`; `str` / `string` = `text`; `clamp` / `limit` = `bind`; `lerp` = `mix`; `sin` = `sine`; `cos` = `cosine`; `sqrt` = `root`; `random` = `roll`; `seed` = `sow`.

Constants: `true`/`on`/`yes`/`high` = 1; `false`/`off`/`no`/`low` = 0. Pin and mode aliases: `LED` = `LEDR`, `NEOPIXEL` = `NEOPIX`, `input` = `look`, `output` = `drive`, `pullup`/`up` = `rise`, `pulldown`/`down` = `fall`. Pin names are case-insensitive.

```s6
let ticks = 0

Setup {
  say("ready")
  mode(LED, output)
}

Forever {
  ticks++
  on(LED)
  print("tick", ticks)
  sleep(500ms)
  off(LED)
  if ticks > 3 && ticks < 6 {
    print("middle")
  } elif ticks == 6 {
    print("six")
  } otherwise {
    print("other")
  }
}
```

See `examples/easy.s6` for a complete working file.

## Values and expressions

- Numbers are 32-bit floats. `1`, `2.5`, `0x1F`, `100k` (100000), `600ms` (600, milliseconds), `2s` (2000) are valid. Supported number suffixes are `ms`, `s` and `k`.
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

Resolution order: built-in Fogs (`Halo`, `Beacon`, `Npxlm`, `Thermo`, `Servo`) first, then `<program dir>/fogs`, `<program dir>`, `./fogs`, and any extra Fog directories passed by the host (the workbench adds its config `fogs/` directory and the project `fogs/` directory). Craft names must be lowercase and unique. A Fog may call built-ins and its own crafts; all crafts become normal VM functions (counted toward 200).

All 5 built-in Fog libraries are written in pure S6F0M:

- `Halo` (1 craft) — `halo(pin, count, phase)` paints a rainbow around `count` pixels at `phase` degrees.
- `Beacon` (1 craft) — `beacon(pin, times, on_ms, off_ms)` configures `pin` as drive and blinks it.
- `Npxlm` (12 crafts) — NPXLM converted to S6F0M (see below).
- `Thermo` (2 crafts) — `begin()`, `readtempc()` for MCP9808-style I2C temperature sensors (`0x18`).
- `Servo` (5 crafts) — `attach(pin)`, `center(pin)`, `steer(pin, angle)`, `sweep(pin, fromdeg, todeg, stepms)`, `detach(pin)` using 50 Hz hardware PWM (`500..2400 us`, `0..180°`).

## Npxlm Fog (converted from NPXLM)

`fogs/Npxlm.fog` is a full conversion of the two NPXLM Arduino classes: `pxl` (onboard WS2812 NeoPixel, power NEOPWR/GPIO11, data NEOPIX/GPIO12, GRB, 800 kHz PIO) and `pxlp` (onboard common-anode PWM RGB LED, R=LEDR/17, G=LEDG/16, B=LEDB/25).

```s6
use Npxlm

Setup {
  pxlcolor("cyan")        # NeoPixel named colour
  pwmwrite(80, 10, 50)    # onboard PWM RGB, 0..100
}

Pool {
  pxlrgb(5, 2)            # NeoPixel hue rainbow, speed 5, 2 seconds
  pwmrgb(5, 2)            # PWM RGB hue rainbow, speed 5, 2 seconds
  pxlcolor("green")
  pwmcolor("orange")
  rest(1000)
}
```

| Craft | Same as NPXLM | Behaviour |
|---|---|---|
| `pxlpin(power, data)` | `pxl::pin` | Power pin HIGH, wait 1 ms, set up one pixel, send black. |
| `pxlraw(r, g, b)` | internal `_sendColor` | Raw 0..255 frame to the onboard NeoPixel (GRB order handled by firmware). |
| `pxlwrite(r, g, b)` | `pxl::write` | Percent 0..100 per channel, scaled by 255/100 and clamped. |
| `pxlshow(pin, r, g, b)` | strip write | Raw 0..255 frame to a strip already set up with `neoset(pin, count)` or `pxlpin`. |
| `pxlcolor(name)` | `pxl::setColor` | Named colour: `red`, `green`, `blue`, `white`, `yellow`, `purple`, `cyan`, `orange`. Unknown names turn the LED off. |
| `pxloff()` | black frame | Turns the onboard NeoPixel off. |
| `pxlrgb(speed, seconds)` | `pxl::rgb` | Hue rainbow for `seconds`; speed 1 (80 ms/step, 1 degree) to 10 (8 ms/step, 5 degrees). |
| `pwmwrite(r, g, b)` | `pxlp::write` | Onboard PWM RGB, percent 0..100. `tint()` applies active-LOW polarity. |
| `pwmcolor(name)` | `pxlp::setColor` | Named colour on the onboard PWM RGB LED. |
| `pwmoff()` | black | Turns the onboard PWM RGB LED off. |
| `pwmrgb(speed, seconds)` | `pxlp::rgb` | Hue rainbow on the onboard PWM RGB LED. |
| `pwmcustom(rpin, gpin, bpin, r, g, b)` | `pxlp::pin` + `write` | External common-anode PWM pins; uses `glow(pin, 100 - brightness)`. |

Colour names are lowercase. The rainbow hue restarts at 0 on each call because Fog crafts have no private state. Every craft counts toward the function budget (Npxlm adds 12, so 83/200).

## Pin names and modes

Pin constants: `D0`/`A0`, `D1`/`A1`, `D2`/`A2`, `D3`/`A3`, `D4`/`SDA`, `D5`/`SCL`, `D6`/`TX`, `D7`/`RX`, `D8`/`SCK`, `D9`/`MISO`, `D10`/`MOSI`, `NEOPWR`, `NEOPIX`, `LEDR`, `LEDG`, `LEDB`.

Modes for `knot(pin, mode)`: `look` (input), `drive` (output), `rise` (pull-up input), `fall` (pull-down input).

`LEDR`, `LEDG` and `LEDB` are active-LOW on the board, but S6F0M uses logical levels: `lume(LEDR, on)` lights it, `glow(LEDR, 100)` is full on, `tint(r, g, b)` takes percentages 0..100.

## Built-ins quick reference

See the table in the root README. Notes:

- `glow` / `dim` / `fade` use hardware PWM at 1 kHz; valid on any board GPIO including onboard LEDs.
- `servo(pin, angle)` switches that pin's PWM slice to **50 Hz (`20 ms` period, `500..2400 us` pulse)** for standard SG90/MG90 servos (`0..180°`). Sibling channels on the same slice stay at 50 Hz until `servooff(pin)` detaches the servo and restores 1 kHz. Live USB CDC command: `@s6 servo D10 90` and `@s6 servo off D10`.
- `sense` returns 0..4095 on D0..D3; `volt` returns millivolts; `fever` returns the RP2040 temperature sensor in °C.
- `wire(sda, scl, hz)` starts software I2C (default D4/D5, 100 kHz). `tell` writes bytes, `fetch` reads a register, `hear` does a raw read, `ping` checks an address, `sniff` scans 0x08..0x77. Data calls must call `wire` first; the simulator auto-initializes default pins, firmware requires `wire`.
- `spinew` only accepts D8=SCK, D9=MISO, D10=MOSI.
- `uartopen` only accepts TX=D6 and RX=D7 on the XIAO RP2040; the console defaults to 115200 8N1.
- Firmware v0.2 sends `yell` / `print` text to USB CDC (VID `0x2e8a`, PID `0x000a`, 115200 8N1) and mirrors it to UART0 on D6/D7 when the transmit FIFO has space. Opening the USB port at 1200 baud makes the firmware reboot into BOOTSEL (`RPI-RP2`). At startup the firmware prints a banner and a telemetry line with RAM, module size and function count.
- The board can also be driven from the Workbench **Lights** tab. The simulator accepts a `light` object in a `run` call and returns the current LED values in `lights`; the host sends a new `run` on every hue or brightness change. When a XIAO CDC port is connected the host also writes `@s6 light rgb R G B`, `@s6 light neo R G B` (0..255) or `@s6 run` to it. Live mode pauses the program between Pool passes or in `delay_ms`, applies the colour through the normal PWM / NeoPixel (PIO) code, and resumes when `@s6 run` arrives. `follow program` in the UI sends that resume line.
- Pin and mode aliases: `LED` = `LEDR`, `NEOPIXEL` = `NEOPIX`; `input` = `look`, `output` = `drive`, `pullup`/`up` = `rise`, `pulldown`/`down` = `fall`.
- NeoPixel strips: `neoset(pin, count)` once, then `neopaint(pin, index, r, g, b)`, optional `neobright(pin, percent)`, `neoshow(pin)`, `neoclear(pin)`. `NEOPIX` also drives `NEOPWR` (GPIO11) HIGH.

## Errors and diagnostics

Compile errors report line and column. Runtime errors report function name and the last `Line` marker. Typical runtime errors: `expression stack underflow`, `division by zero`, `function call depth exceeded`, `list index out of range`, `pin is not connected on the XIAO RP2040`.

## Limits

- 200-function budget; 256 callable VM functions max.
- 48 globals, 32 locals per function, 192 locals total across live frames, 128 value stack, 16 call frames.
- 12 lists × 32 numbers, 768 B static strings + 8×32 B scratch strings.
- Code limit 16 MiB (firmware slot is 128 KiB at flash offset 0x20000, so keep real programs small).
- No closures, objects, recursion-heavy algorithms, interrupt handlers or dynamic allocation.
