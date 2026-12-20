#!/usr/bin/env python3
"""Generate self-contained S6F0M Workbench v0.2.4 HTML with all app data embedded."""
import base64
import json
import re
from pathlib import Path


def minify_css(src: str) -> str:
    """Safe CSS minifier: strips comments & redundant whitespace without touching calc()/functions."""
    # Strip /* ... */ comments.
    out = re.sub(r"/\*[\s\S]*?\*/", "", src)
    # Collapse runs of whitespace to a single space.
    out = re.sub(r"\s+", " ", out)
    # Remove spaces around structural delimiters only (keeps spaces inside calc(), linear-gradient(), etc.).
    out = re.sub(r"\s*([{}:;,>])\s*", r"\1", out)
    # Remove trailing semicolons before closing braces.
    out = out.replace(";}", "}")
    # Restore space after ':' for CSS pseudo-selectors inside not/where? No, CSS selectors rarely break;
    # safely keep space before '(' in @media queries like 'and ('!
    out = out.replace("and(", "and (")
    return out.strip()

ROOT = Path(__file__).resolve().parents[2]
WEB = ROOT / "crates/s6f0m-workbench/web"
V2 = WEB / "v2"
ANDROID_ASSETS = ROOT / "android/assets"
ANDROID_ASSETS.mkdir(parents=True, exist_ok=True)

emblem64 = (WEB / "emblem.b64").read_text(encoding="utf-8").strip()
emblem_uri = "data:image/png;base64," + emblem64

# Embed ONLY the compact Latin variable fonts (Space Grotesk, Plus Jakarta Sans, JetBrains Mono = ~80 KB raw).
LATIN_FONTS = [
    ("JetBrains Mono", "400 700", "tDbv2o-flEEny0FZhsfKu5WU4zr3E_BX0PnT8RD8yKwBNntkaToggR7BYRbKPxDcwg.woff2"),
    ("Plus Jakarta Sans", "400 700", "LDIoaomQNQcsA88c7O9yZ4KMCoOg4Ko20yw.woff2"),
    ("Space Grotesk", "600 700", "V8mDoQDjQSkFtoMM3T6r8E7mPbF4Cw.woff2"),
]

font_rules = []
for family, weight, filename in LATIN_FONTS:
    data = base64.b64encode((WEB / "vendor/fonts" / filename).read_bytes()).decode("ascii")
    font_rules.append(
        f"@font-face{{font-family:'{family}';font-style:normal;font-weight:{weight};"
        f"font-display:swap;src:url(data:font/woff2;base64,{data}) format('woff2');}}"
    )
fonts_css = "\n".join(font_rules)

# Integrate ALL examples and Fog libraries directly into the app bundle so nothing
# depends on external files, network access, or placeholder fallbacks.
EXAMPLES_META = [
    ("rgb.s6", "RGB PWM Mix", "Smooth 3-channel active-LOW PWM rainbow on onboard LEDR/LEDG/LEDB.", "PWM"),
    ("npxlm.s6", "NPXLM Suite", "Onboard NeoPixel + PWM RGB named colours & hue rainbows using Npxlm Fog.", "FOG"),
    ("blink.s6", "LED Blink", "Toggle onboard blue LEDB (GPIO25) with logical active-LOW handling.", "GPIO"),
    ("easy.s6", "Easy Syntax", "Beginner aliases: Setup, Forever, let, on(), off(), print(), sleep().", "EASY"),
    ("adc.s6", "ADC Voltage", "Read 12-bit analog input on A0/D0, compute mV, and drive LEDB PWM.", "ADC"),
    ("halo.s6", "Halo NeoPixel", "Rotating rainbow on onboard WS2812 (NEOPIX/GPIO12 + NEOPWR/GPIO11).", "PIO"),
    ("halo8.s6", "8-LED Strip", "Drive 8 external WS2812 pixels on D0 with Halo Fog at 35% brightness.", "PIO"),
    ("thermo.s6", "I2C Thermo", "Read MCP9808-style temperature sensor at 0x18 via Thermo Fog.", "I2C"),
]
examples = []
for fname, title, desc, tag in EXAMPLES_META:
    examples.append({
        "file": fname,
        "title": title,
        "desc": desc,
        "tag": tag,
        "content": (ROOT / "examples" / fname).read_text(encoding="utf-8"),
    })

FOGS_META = [
    ("Halo", "Paint a moving rainbow into a NeoPixel strip buffer.", True),
    ("Beacon", "Small helper around blink; an example Fog for new users.", True),
    ("Npxlm", "NPXLM converted to S6F0M: named colours and hue rainbows for onboard NeoPixel and PWM RGB.", True),
    ("Thermo", "MCP9808-style I2C temperature sensor helper converted from Arduino C++.", False),
]
fogs = []
for name, desc, builtin in FOGS_META:
    src = (ROOT / "fogs" / f"{name}.fog").read_text(encoding="utf-8")
    crafts = sum(1 for ln in src.splitlines() if ln.lstrip().startswith("craft "))
    fogs.append({
        "name": name,
        "desc": desc,
        "crafts": crafts,
        "builtin": builtin,
        "source": src,
    })

embedded_data = json.dumps(
    {"version": "0.2.4", "examples": examples, "fogs": fogs},
    ensure_ascii=False,
    separators=(",", ":"),
).replace("</", "<\\/")

template = (V2 / "template.html").read_text(encoding="utf-8")
css = minify_css((V2 / "v2.css").read_text(encoding="utf-8"))
js = (V2 / "v2.js").read_text(encoding="utf-8")

# Inject integrated app data right before the app script.
data_script = f"<script id=\"s6-data\">window.__S6_DATA={embedded_data};</script>\n"
html = (
    template
    .replace("/*__FONTS__*/", fonts_css)
    .replace("/*__CSS__*/", css)
    .replace("/*__EMBLEM__*/", emblem_uri)
    .replace('<script id="s6-app">', data_script + '<script id="s6-app">')
    .replace("/*__JS__*/", js.replace("</script>", "<\\/script>"))
)

out_desktop = WEB / "index.html"
out_desktop.write_text(html, encoding="utf-8")
print(f"wrote {out_desktop} ({len(html)} bytes)")

out_phone = WEB / "phone.html"
out_phone.write_text(html, encoding="utf-8")
print(f"wrote {out_phone} ({len(html)} bytes)")

out_android = ANDROID_ASSETS / "index.html"
out_android.write_text(html, encoding="utf-8")
print(f"wrote {out_android} ({len(html)} bytes)")

default_src = (ROOT / "examples/rgb.s6").read_text(encoding="utf-8")
(ANDROID_ASSETS / "default.s6").write_text(default_src, encoding="utf-8")
print(f"wrote {ANDROID_ASSETS / 'default.s6'}")
