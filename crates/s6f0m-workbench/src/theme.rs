//! Titanium & Obsidian native theme, embedded TTF fonts, and emblem texture.

use egui::{
    Color32, FontData, FontDefinitions, FontFamily, FontId, Rounding, Stroke, TextStyle, Visuals,
};

pub const BG: Color32 = Color32::from_rgb(8, 11, 16);
pub const PANEL: Color32 = Color32::from_rgb(12, 16, 22);
pub const PANEL2: Color32 = Color32::from_rgb(17, 22, 30);
pub const PANEL3: Color32 = Color32::from_rgb(25, 32, 43);
pub const LINE: Color32 = Color32::from_rgb(31, 39, 52);
pub const LINE_HI: Color32 = Color32::from_rgb(52, 65, 86);
pub const TEXT: Color32 = Color32::from_rgb(232, 238, 247);
pub const DIM: Color32 = Color32::from_rgb(144, 156, 176);
pub const MUTE: Color32 = Color32::from_rgb(92, 106, 128);
pub const ICE: Color32 = Color32::from_rgb(147, 197, 253);
pub const SAGE: Color32 = Color32::from_rgb(134, 239, 172);
pub const AMBER: Color32 = Color32::from_rgb(226, 192, 141);
pub const GOLD: Color32 = Color32::from_rgb(252, 211, 77);
pub const CORAL: Color32 = Color32::from_rgb(248, 113, 113);
pub const CORAL_BG: Color32 = Color32::from_rgba_premultiplied(46, 18, 22, 230);
pub const EMERALD: Color32 = Color32::from_rgb(52, 211, 153);
pub const VIOLET: Color32 = Color32::from_rgb(167, 139, 250);
pub const HW_TEXT: Color32 = Color32::from_rgb(124, 140, 164);

pub const TK_KW: Color32 = Color32::from_rgb(130, 198, 255);
pub const TK_FN: Color32 = Color32::from_rgb(242, 200, 128);
pub const TK_PIN: Color32 = Color32::from_rgb(134, 239, 172);
pub const TK_STR: Color32 = Color32::from_rgb(152, 230, 178);
pub const TK_NUM: Color32 = Color32::from_rgb(204, 182, 255);
pub const TK_COM: Color32 = Color32::from_rgb(100, 114, 136);
pub const TK_FOG: Color32 = Color32::from_rgb(103, 232, 249);
pub const TK_OP: Color32 = Color32::from_rgb(154, 170, 192);

pub const FONT_MONO_REG: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");
pub const FONT_MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf");
pub const FONT_SANS: &[u8] = include_bytes!("../assets/fonts/PlusJakartaSans-Regular.ttf");
pub const FONT_DISPLAY: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk-Bold.ttf");
pub const EMBLEM_PNG: &[u8] = include_bytes!("../assets/emblem.png");
pub const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

pub fn display_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn mono_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("mono_bold".into()))
}

pub fn install_fonts_and_style(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("jb_mono".into(), FontData::from_static(FONT_MONO_REG));
    fonts.font_data.insert("jb_mono_b".into(), FontData::from_static(FONT_MONO_BOLD));
    fonts.font_data.insert("jakarta".into(), FontData::from_static(FONT_SANS));
    fonts.font_data.insert("grotesk".into(), FontData::from_static(FONT_DISPLAY));

    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "jb_mono".into());
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "jakarta".into());
    fonts.families.insert(FontFamily::Name("display".into()), vec!["grotesk".into(), "jakarta".into()]);
    fonts.families.insert(FontFamily::Name("mono_bold".into()), vec!["jb_mono_b".into(), "jb_mono".into()]);
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.button_padding = egui::vec2(9.0, 4.5);
    style.spacing.window_margin = egui::Margin::same(14.0);
    style.spacing.slider_width = 160.0;
    style.text_styles.insert(TextStyle::Body, FontId::proportional(12.2));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(11.4));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace(11.4));
    style.text_styles.insert(TextStyle::Small, FontId::monospace(9.8));
    style.text_styles.insert(TextStyle::Heading, display_font(15.0));

    let mut v = Visuals::dark();
    v.dark_mode = true;
    v.override_text_color = Some(TEXT);
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = PANEL2;
    v.code_bg_color = BG;
    v.window_stroke = Stroke::new(1.0_f32, LINE_HI);
    v.window_rounding = Rounding::same(12.0);
    v.menu_rounding = Rounding::same(9.0);
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(147, 197, 253, 52);
    v.selection.stroke = Stroke::new(1.0_f32, ICE);

    v.widgets.noninteractive.bg_fill = PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, DIM);
    v.widgets.noninteractive.rounding = Rounding::same(6.0);

    v.widgets.inactive.bg_fill = PANEL2;
    v.widgets.inactive.weak_bg_fill = PANEL2;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.rounding = Rounding::same(7.0);

    v.widgets.hovered.bg_fill = PANEL3;
    v.widgets.hovered.weak_bg_fill = PANEL3;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, LINE_HI);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.hovered.rounding = Rounding::same(7.0);

    v.widgets.active.bg_fill = Color32::from_rgb(34, 42, 56);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(34, 42, 56);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ICE);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.rounding = Rounding::same(7.0);

    v.widgets.open.bg_fill = PANEL3;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, ICE);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.open.rounding = Rounding::same(7.0);

    style.visuals = v;
    ctx.set_style(style);
}

pub fn load_emblem_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(EMBLEM_PNG).ok()?.into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let pixels = img.into_raw();
    Some(ctx.load_texture(
        "s6f0m_emblem",
        egui::ColorImage::from_rgba_unmultiplied(size, &pixels),
        egui::TextureOptions::LINEAR,
    ))
}

pub fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(ICON_PNG).ok()?.into_rgba8();
    Some(egui::IconData {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

pub fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let mut h = 0.0;
    if d > 1e-6 {
        if (max - rf).abs() < 1e-6 {
            h = ((gf - bf) / d).rem_euclid(6.0);
        } else if (max - gf).abs() < 1e-6 {
            h = (bf - rf) / d + 2.0;
        } else {
            h = (rf - gf) / d + 4.0;
        }
        h *= 60.0;
    }
    let s = if max <= 1e-6 { 0.0 } else { d / max * 100.0 };
    (h.round() % 360.0, s.round(), (max * 100.0).round())
}
