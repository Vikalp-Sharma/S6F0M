---
name: "S6F0M Workbench"
description: "Minimalist monochrome titanium and obsidian design system for the S6F0M embedded debugger and integrated runner targeting the Seeed Studio XIAO RP2040."
---

## Overview

S6F0M Workbench is a minimal, distraction-free hardware debugging and live execution environment for the **Seeed Studio XIAO RP2040**. Echoing the brushed titanium and obsidian squircle emblem, the interface eliminates harsh red/green traffic-light colors in favor of quiet monochrome tonal layers, platinum primary actions, and restrained ice-steel telemetry accents.

## Colors

The palette uses a monochrome dark-first instrument polarity. Obsidian wells (`#090A0C`) and matte carbon surfaces (`#0F1115` / `#15181E`) frame **Platinum** (`#E2E8F0`) primary controls and **Ice Steel** (`#93C5FD`) active hardware telemetry, with **Muted Sand** (`#D4B483`) reserved for subtle breakpoint markers.

```yaml
colors:
  signal-amber: "#D4B483"
  signal-amber-on: "#18130B"
  dark:
    primary: "#CBD5E1"
    on-primary: "#0F1115"
    primary-container: "#262B36"
    on-primary-container: "#F1F5F9"
    secondary: "#E2E8F0"
    on-secondary: "#0F1115"
    secondary-container: "#E2E8F0"
    on-secondary-container: "#0F1115"
    tertiary: "#93C5FD"
    on-tertiary: "#0B192C"
    tertiary-container: "#1E293B"
    on-tertiary-container: "#E0F2FE"
    error: "#CBD5E1"
    on-error: "#0F1115"
    error-container: "#262B36"
    on-error-container: "#F1F5F9"
    background: "#0F1115"
    on-background: "#F1F5F9"
    surface: "#0F1115"
    surface-dim: "#090A0C"
    surface-bright: "#2D3340"
    surface-container-lowest: "#090A0C"
    surface-container-low: "#15181E"
    surface-container: "#1B1F27"
    surface-container-high: "#232833"
    surface-container-highest: "#2D3340"
    on-surface: "#F1F5F9"
    surface-variant: "#232833"
    on-surface-variant: "#94A3B8"
    outline: "#7D8594"
    outline-variant: "#252A34"
    inverse-surface: "#F1F5F9"
    inverse-on-surface: "#15181E"
    inverse-primary: "#334155"
    shadow: "#000000"
    scrim: "#000000"
```

## Typography

**Space Grotesk** anchors compact instrument headers, **Plus Jakarta Sans** handles minimal UI controls, and **JetBrains Mono** renders S6F0M source code, RP2040 registers, and UART runner logs with `tabular-nums` alignment.

```yaml
typography:
  headline-lg:
    fontFamily: "Space Grotesk"
    fontSize: 34px
    fontWeight: 700
    lineHeight: 40px
    letterSpacing: -0.5px
  headline-lg-mobile:
    fontFamily: "Space Grotesk"
    fontSize: 22px
    fontWeight: 700
    lineHeight: 28px
    letterSpacing: -0.25px
  headline-md:
    fontFamily: "Space Grotesk"
    fontSize: 20px
    fontWeight: 700
    lineHeight: 26px
    letterSpacing: -0.2px
  title-lg:
    fontFamily: "Plus Jakarta Sans"
    fontSize: 16px
    fontWeight: 600
    lineHeight: 22px
    letterSpacing: 0px
  title-md:
    fontFamily: "Plus Jakarta Sans"
    fontSize: 14px
    fontWeight: 600
    lineHeight: 20px
    letterSpacing: 0px
  body-md:
    fontFamily: "Plus Jakarta Sans"
    fontSize: 13px
    fontWeight: 400
    lineHeight: 19px
    letterSpacing: 0px
  body-sm:
    fontFamily: "Plus Jakarta Sans"
    fontSize: 12px
    fontWeight: 400
    lineHeight: 16px
    letterSpacing: 0.1px
  label-lg:
    fontFamily: "Plus Jakarta Sans"
    fontSize: 12px
    fontWeight: 600
    lineHeight: 16px
    letterSpacing: 0.2px
  label-sm:
    fontFamily: "Plus Jakarta Sans"
    fontSize: 12px
    fontWeight: 500
    lineHeight: 14px
    letterSpacing: 0.2px
  mono-md:
    fontFamily: "JetBrains Mono"
    fontSize: 13px
    fontWeight: 400
    lineHeight: 20px
    letterSpacing: 0px
  mono-sm:
    fontFamily: "JetBrains Mono"
    fontSize: 12px
    fontWeight: 400
    lineHeight: 16px
    letterSpacing: 0px
```

## Layout & Spacing

Desktop (`1280px`) uses a spacious, minimal **Dual-Column Probe** grid with a clean top transport bar, S6F0M source debugger + integrated runner console on the left, and a minimal monochrome XIAO RP2040 board probe + register inspector on the right. Phone (`390px`) adapts into a clean single-column pocket probe.

```yaml
spacing:
  gutter-xs: 4px
  gutter-sm: 8px
  gutter-md: 12px
  gutter-lg: 16px
  gutter-xl: 24px
  section: 32px
  page-margin: 16px
```

## Elevation & Depth

Surfaces rely on **quiet tonal layering paired with 1px hairline borders** (`outline-variant` `#252A34`). Zero drop shadows, zero neon glows, zero saturated red/green fills.

## Shapes

**Machined Squircle** geometry: `6px` (`sm`), `8px` (`DEFAULT`), `10px` (`md`), and `12px` (`lg`) corners echoing the S6F0M emblem.

```yaml
rounded:
  none: 0px
  sm: 6px
  DEFAULT: 8px
  md: 10px
  lg: 12px
  full: 9999px
```

## Motion & Micro-interaction

Motion is quiet and immediate (`80ms` state transitions, `160ms` panel reveals).

```yaml
motion:
  state-change:
    duration: 80ms
    delay: 0ms
    timingFunction: ease-out
  surface-enter:
    duration: 160ms
    delay: 0ms
    timingFunction: cubic-bezier(0.2, 0, 0, 1)
  surface-exit:
    duration: 120ms
    delay: 0ms
    timingFunction: cubic-bezier(0.3, 0, 1, 1)
```

## Voice & Content Strategy

Minimal, precise hardware copy (`Core0`, `SWD 12 MHz`, `XIAO RP2040`, `PC 0x2000041C`).

## Components

Component implementations live as individual HTML sticker sheet files in
`components/`. Each file contains the canonical, styled HTML components with
`<!-- COMPONENT: name -->` comment markers. Read each file before use.

- **Badge** → `@components/badge.html` — `badge-numeric`, `badge-dot`
- **Button** → `@components/button.html` — `button-primary`, `button-icon`, `button-with-icon`
- **Card** → `@components/card.html` — `card-elevated`, `card-action`, `card-interactive`, `card-interactive-2`
- **Table** → `@components/table.html` — `table-standard`, `table-interactive`, `table-selectable`
- **Tabs** → `@components/tabs.html` — `tabs-horizontal`, `tabs-with-icon`
