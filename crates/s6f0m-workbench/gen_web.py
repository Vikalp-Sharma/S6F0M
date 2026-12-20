#!/usr/bin/env python3
"""Generate self-contained desktop HTML and Android phone HTML from the Stitch designs."""
import base64
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WEB = ROOT / "crates/s6f0m-workbench/web"
DESIGN = ROOT / "design/stitch/stitch_s6f0m_coding_ide_interface"
DESKTOP_HTML = DESIGN / "s6f0m_debugger_runner_desktop/code.html"
PHONE_HTML = DESIGN / "s6f0m_debugger_runner_phone/code.html"
ANDROID_ASSETS = ROOT / "android/assets"
ANDROID_ASSETS.mkdir(parents=True, exist_ok=True)

emblem64 = (WEB / "emblem.b64").read_text(encoding="utf-8").strip()
emblem_uri = "data:image/png;base64," + emblem64
tailwind_js = (WEB / "vendor/tailwind.js").read_text(encoding="utf-8")
fonts_css = (WEB / "vendor/fonts.css").read_text(encoding="utf-8")

# Inline the woff2 fonts as data URIs so the apps work with no internet.
font_cache = {}
def inline_font(match):
    rel = match.group(1)
    if rel not in font_cache:
        path = WEB / "vendor" / rel
        font_cache[rel] = base64.b64encode(path.read_bytes()).decode("ascii")
    return "url(data:font/woff2;base64," + font_cache[rel] + ")"

fonts_inline = re.sub(r"url\((fonts/[^)]+)\)", inline_font, fonts_css)

def strip_external_font_links(html: str) -> str:
    # Remove the Google Fonts and Material Symbols <link> tags; they are replaced by inline CSS.
    html = re.sub(r'\s*<link href="https://fonts\.googleapis\.com/[^"]*"[^>]*>', "", html)
    html = re.sub(r'\s*<link href="https://fonts\.googleapis\.com/[^"]*"\s*rel="stylesheet">', "", html)
    return html

def replace_tailwind(html: str, inline: bool) -> str:
    tag_re = r'<script src="https://cdn\.tailwindcss\.com\?plugins=forms,container-queries"></script>'
    if inline:
        # Escape closing script tags inside the runtime.
        safe = tailwind_js.replace("</script>", "<\\/script>")
        return re.sub(tag_re, lambda m: "<script>" + safe + "</script>", html, count=1)
    safe = tailwind_js.replace("</script>", "<\\/script>")
    return re.sub(tag_re, lambda m: "<script>" + safe + "</script>", html, count=1)

# ------------------------------------------------------------------ desktop
html = DESKTOP_HTML.read_text(encoding="utf-8")
html = replace_tailwind(html, True)
html = strip_external_font_links(html)
html = html.replace('src="images/image_1.png"', 'src="' + emblem_uri + '"')
css = (WEB / "app.css").read_text(encoding="utf-8")
js = (WEB / "app.js").read_text(encoding="utf-8")
head_inject = "<style id=\"workbench-fonts\">\n" + fonts_inline + "\n</style>\n<style id=\"workbench-style\">\n" + css + "\n</style>\n"
if "<title>" not in html:
    html = html.replace("<head>", "<head>\n<title>S6F0M Workbench · XIAO RP2040</title>", 1)
html = html.replace("</head>", head_inject + "</head>", 1)
html = html.replace("</body>", "<script id=\"workbench-app\">\n" + js + "\n</script>\n</body>", 1)
out = WEB / "index.html"
out.write_text(html, encoding="utf-8")
print(f"wrote {out} ({len(html)} bytes)")

# ------------------------------------------------------------------ phone / APK
phone = PHONE_HTML.read_text(encoding="utf-8")
phone = replace_tailwind(phone, True)
phone = strip_external_font_links(phone)
phone = phone.replace('src="images/image_1.png"', 'src="' + emblem_uri + '"')
app_css = (WEB / "app.css").read_text(encoding="utf-8")
phone_css = (WEB / "phone.css").read_text(encoding="utf-8")
phone_js = (WEB / "phone.js").read_text(encoding="utf-8")
phone_head = ("<style id=\"workbench-fonts\">\n" + fonts_inline + "\n</style>\n"
              + "<style id=\"phone-shared\">\n" + app_css + "\n</style>\n"
              + "<style id=\"phone-style\">\n" + phone_css + "\n</style>\n")
if "<title>" not in phone:
    phone = phone.replace("<head>", "<head>\n<title>S6F0M Workbench</title>", 1)
# Phone markup uses body-level custom CSS in its head before </head>; insert our styles there.
phone = phone.replace("</head>", phone_head + "</head>", 1)
phone = phone.replace("</body>", "<script id=\"phone-app\">\n" + phone_js + "\n</script>\n</body>", 1)
phone_out = ANDROID_ASSETS / "index.html"
phone_out.write_text(phone, encoding="utf-8")
print(f"wrote {phone_out} ({len(phone)} bytes)")
(WEB / "phone.html").write_text(phone, encoding="utf-8")
default_src = (ROOT / "examples/rgb.s6").read_text(encoding="utf-8") if (ROOT / "examples/rgb.s6").exists() else "State { yell(\"S6F0M\") }\nPool { rest(1000) }\n"
(ANDROID_ASSETS / "default.s6").write_text(default_src, encoding="utf-8")
print("wrote", ANDROID_ASSETS / "default.s6")
