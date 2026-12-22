//! True solid-depth hardware-z-buffered 3D Seeed Studio XIAO RP2040 renderer
//! built in 100% pure Rust using `eframe::glow` (OpenGL) + `egui::Painter` overlays.

use std::sync::{Arc, Mutex};

use eframe::glow::{self, HasContext};
use egui::{Align2, Color32, Pos2, Rect, Rounding, Sense, Stroke, Ui, Vec2};

use crate::data::{LEFT_PADS, RIGHT_PADS};
use crate::theme::{self, AMBER, EMERALD, ICE, MUTE, VIOLET};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoardViewPreset {
    Tilt,
    Front,
    Back,
    Side,
}

#[derive(Clone, Copy, Debug)]
pub struct PadVisual {
    pub selected: bool,
    pub mode: u8, // 0=normal, 1=in_hi, 2=in_lo, 3=out, 4=i2s, 5=5v, 6=3v3, 7=gnd
    pub mv: u16,
    pub pill: Option<PadPillKind>,
}

#[derive(Clone, Copy, Debug)]
pub enum PadPillKind {
    Hi,
    Lo,
    Volts(u16),
    I2s(&'static str),
    Pwm(u8),
    Servo(u8),
}

pub struct Xiao3dState {
    pub view: BoardViewPreset,
    pub rx: f32, // current pitch degrees
    pub ry: f32, // current yaw degrees
    pub zoom: f32,
    pub target_rx: f32,
    pub target_ry: f32,
    pub target_zoom: f32,
    pub anim_preset: bool,
    pub vel_x: f32,
    pub vel_y: f32,
    pub dragging: bool,
    pub last_drag_pos: Option<Pos2>,
    pub drag_moved: f32,
    pub cur_neo: [f32; 3],
    pub cur_rgb: [f32; 3],
    last_tick: Option<f64>,
    gpu: Arc<Mutex<Option<GpuRenderer>>>,
}

impl Default for Xiao3dState {
    fn default() -> Self {
        Self {
            view: BoardViewPreset::Tilt,
            rx: 20.0,
            ry: -28.0,
            zoom: 1.04,
            target_rx: 20.0,
            target_ry: -28.0,
            target_zoom: 1.04,
            anim_preset: false,
            vel_x: 0.0,
            vel_y: 0.0,
            dragging: false,
            last_drag_pos: None,
            drag_moved: 0.0,
            cur_neo: [0.0, 0.0, 0.0],
            cur_rgb: [0.0, 0.0, 0.0],
            last_tick: None,
            gpu: Arc::new(Mutex::new(None)),
        }
    }
}

impl Xiao3dState {
    fn preset_angles(preset: BoardViewPreset) -> (f32, f32, f32) {
        match preset {
            BoardViewPreset::Tilt => (20.0, -28.0, 1.04),
            BoardViewPreset::Front => (0.0, 0.0, 1.04),
            BoardViewPreset::Back => (0.0, 180.0, 1.04),
            BoardViewPreset::Side => (6.0, -84.0, 1.08),
        }
    }

    pub fn set_preset(&mut self, preset: BoardViewPreset) {
        self.view = preset;
        self.vel_x = 0.0;
        self.vel_y = 0.0;
        let (rx, ry, z) = Self::preset_angles(preset);
        self.target_rx = rx;
        // Shortest angular yaw path (keeps 3D spins feeling natural!)
        let mut dy = (ry - self.ry) % 360.0;
        if dy > 180.0 { dy -= 360.0; }
        if dy < -180.0 { dy += 360.0; }
        self.target_ry = self.ry + dy;
        self.target_zoom = z;
        self.anim_preset = true;
    }

    pub fn snap_preset(&mut self, preset: BoardViewPreset) {
        self.view = preset;
        let (rx, ry, z) = Self::preset_angles(preset);
        self.rx = rx;
        self.ry = ry;
        self.zoom = z;
        self.target_rx = rx;
        self.target_ry = ry;
        self.target_zoom = z;
        self.anim_preset = false;
        self.vel_x = 0.0;
        self.vel_y = 0.0;
    }

    pub fn tick_inertia(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let dt = self.last_tick.map(|prev| (now - prev) as f32).unwrap_or(0.016).clamp(0.001, 0.05);
        self.last_tick = Some(now);

        if self.dragging {
            self.anim_preset = false;
            return;
        }
        let mut moving = false;
        if self.anim_preset {
            let k = 1.0 - (-10.5 * dt).exp();
            self.rx += (self.target_rx - self.rx) * k;
            self.ry += (self.target_ry - self.ry) * k;
            self.zoom += (self.target_zoom - self.zoom) * k;
            if (self.target_rx - self.rx).abs() < 0.08
                && (self.target_ry - self.ry).abs() < 0.08
                && (self.target_zoom - self.zoom).abs() < 0.002
            {
                self.rx = self.target_rx;
                self.ry = self.target_ry;
                self.zoom = self.target_zoom;
                self.anim_preset = false;
            } else {
                moving = true;
            }
        } else if self.vel_x.abs() > 0.04 || self.vel_y.abs() > 0.04 {
            self.ry += self.vel_y;
            self.rx = (self.rx + self.vel_x).clamp(-78.0, 78.0);
            let damp = 0.89_f32.powf(dt * 60.0);
            self.vel_x *= damp;
            self.vel_y *= damp;
            moving = true;
        } else {
            self.vel_x = 0.0;
            self.vel_y = 0.0;
        }
        if moving {
            ctx.request_repaint();
        }
    }

    fn step_led_smooth(&mut self, ctx: &egui::Context, neo: [u8; 3], rgb: [u8; 3]) -> ([u8; 3], [u8; 3]) {
        let mut dirty = false;
        let k = 0.22_f32;
        for i in 0..3 {
            let tn = neo[i] as f32;
            let tr = rgb[i] as f32;
            if (tn - self.cur_neo[i]).abs() > 0.6 {
                self.cur_neo[i] += (tn - self.cur_neo[i]) * k;
                dirty = true;
            } else {
                self.cur_neo[i] = tn;
            }
            if (tr - self.cur_rgb[i]).abs() > 0.6 {
                self.cur_rgb[i] += (tr - self.cur_rgb[i]) * k;
                dirty = true;
            } else {
                self.cur_rgb[i] = tr;
            }
        }
        if dirty {
            ctx.request_repaint();
        }
        (
            [self.cur_neo[0].round() as u8, self.cur_neo[1].round() as u8, self.cur_neo[2].round() as u8],
            [self.cur_rgb[0].round() as u8, self.cur_rgb[1].round() as u8, self.cur_rgb[2].round() as u8],
        )
    }

    pub fn destroy_gl(&self, gl: &glow::Context) {
        if let Ok(mut g) = self.gpu.lock() {
            if let Some(r) = g.take() {
                unsafe {
                    r.destroy(gl);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum Xiao3dAction {
    ClickPad(String),
    ClickNeo,
    ClickRgb,
}

// ---------------------------------------------------------------------------
// Minimal pure-Rust linear algebra (column-major Mat4 + Vec3)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct V3([f32; 3]);

impl V3 {
    fn new(x: f32, y: f32, z: f32) -> Self { Self([x, y, z]) }
    fn sub(self, o: Self) -> Self { Self([self.0[0] - o.0[0], self.0[1] - o.0[1], self.0[2] - o.0[2]]) }
    fn cross(self, o: Self) -> Self {
        Self([
            self.0[1] * o.0[2] - self.0[2] * o.0[1],
            self.0[2] * o.0[0] - self.0[0] * o.0[2],
            self.0[0] * o.0[1] - self.0[1] * o.0[0],
        ])
    }
    fn norm(self) -> Self {
        let len = (self.0[0] * self.0[0] + self.0[1] * self.0[1] + self.0[2] * self.0[2]).sqrt().max(1e-6);
        Self([self.0[0] / len, self.0[1] / len, self.0[2] / len])
    }
}

type Mat4 = [f32; 16];

fn mat4_mul(a: Mat4, b: Mat4) -> Mat4 {
    let mut o = [0.0f32; 16];
    for c in 0..4 {
        for r in 0..4 {
            o[c * 4 + r] = a[r] * b[c * 4]
                + a[4 + r] * b[c * 4 + 1]
                + a[8 + r] * b[c * 4 + 2]
                + a[12 + r] * b[c * 4 + 3];
        }
    }
    o
}

fn mat4_perspective(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y_rad * 0.5).tan();
    let nf = 1.0 / (near - far);
    [
        f / aspect.max(0.05), 0.0, 0.0, 0.0,
        0.0, f, 0.0, 0.0,
        0.0, 0.0, (far + near) * nf, -1.0,
        0.0, 0.0, 2.0 * far * near * nf, 0.0,
    ]
}

fn mat4_translate(x: f32, y: f32, z: f32) -> Mat4 {
    [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        x, y, z, 1.0,
    ]
}

fn mat4_rotate_x(rad: f32) -> Mat4 {
    let (s, c) = rad.sin_cos();
    [
        1.0, 0.0, 0.0, 0.0,
        0.0, c, s, 0.0,
        0.0, -s, c, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

fn mat4_rotate_y(rad: f32) -> Mat4 {
    let (s, c) = rad.sin_cos();
    [
        c, 0.0, -s, 0.0,
        0.0, 1.0, 0.0, 0.0,
        s, 0.0, c, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

fn model_view_proj(aspect: f32, rx_deg: f32, ry_deg: f32, zoom: f32) -> (Mat4, Mat4) {
    let rx = rx_deg.to_radians();
    let ry = ry_deg.to_radians();
    let model = mat4_mul(mat4_rotate_x(rx), mat4_rotate_y(ry));
    let dist = 5.38 / zoom.clamp(0.68, 1.85);
    let view = mat4_translate(0.0, 0.03, -dist);
    let mv = mat4_mul(view, model);
    let proj = mat4_perspective(31.0_f32.to_radians(), aspect, 0.4, 25.0);
    (model, mat4_mul(proj, mv))
}

fn project_pt(mvp: &Mat4, rect: Rect, p: [f32; 3]) -> Option<(Pos2, f32)> {
    let x = mvp[0] * p[0] + mvp[4] * p[1] + mvp[8] * p[2] + mvp[12];
    let y = mvp[1] * p[0] + mvp[5] * p[1] + mvp[9] * p[2] + mvp[13];
    let z = mvp[2] * p[0] + mvp[6] * p[1] + mvp[10] * p[2] + mvp[14];
    let w = mvp[3] * p[0] + mvp[7] * p[1] + mvp[11] * p[2] + mvp[15];
    if w <= 0.05 {
        return None;
    }
    let nx = x / w;
    let ny = y / w;
    let nz = z / w;
    let sx = rect.left() + (nx * 0.5 + 0.5) * rect.width();
    let sy = rect.top() + (0.5 - ny * 0.5) * rect.height();
    Some((Pos2::new(sx, sy), nz))
}

// ---------------------------------------------------------------------------
// Solid procedural 3D XIAO RP2040 mesh builder
// ---------------------------------------------------------------------------

// Vertex layout: pos(3), normal(3), color(3), metal_rough(2: metallic, emissive)
const FLOATS_PER_VERT: usize = 11;

struct MeshBuilder {
    verts: Vec<f32>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self { verts: Vec::with_capacity(12_000) }
    }

    fn tri(&mut self, a: V3, b: V3, c: V3, n: V3, col: [f32; 3], metal: f32, emissive: f32) {
        for p in [a, b, c] {
            self.verts.extend_from_slice(&[
                p.0[0], p.0[1], p.0[2],
                n.0[0], n.0[1], n.0[2],
                col[0], col[1], col[2],
                metal, emissive,
            ]);
        }
    }

    fn quad(&mut self, a: V3, b: V3, c: V3, d: V3, col: [f32; 3], metal: f32, emissive: f32) {
        let n = b.sub(a).cross(c.sub(a)).norm();
        self.tri(a, b, c, n, col, metal, emissive);
        self.tri(a, c, d, n, col, metal, emissive);
    }

    fn add_box_clean(
        &mut self,
        cx: f32,
        cy: f32,
        z0: f32,
        z1: f32,
        w: f32,
        h: f32,
        top_col: [f32; 3],
        side_col: [f32; 3],
        metal: f32,
        emissive: f32,
    ) {
        let x0 = cx - w * 0.5;
        let x1 = cx + w * 0.5;
        let y0 = cy - h * 0.5;
        let y1 = cy + h * 0.5;
        let p000 = V3::new(x0, y0, z0);
        let p100 = V3::new(x1, y0, z0);
        let p110 = V3::new(x1, y1, z0);
        let p010 = V3::new(x0, y1, z0);
        let p001 = V3::new(x0, y0, z1);
        let p101 = V3::new(x1, y0, z1);
        let p111 = V3::new(x1, y1, z1);
        let p011 = V3::new(x0, y1, z1);
        // +Z
        self.quad(p001, p101, p111, p011, top_col, metal, emissive);
        // -Z
        self.quad(p100, p000, p010, p110, top_col, metal, emissive);
        // +X
        self.quad(p101, p100, p110, p111, side_col, metal, emissive);
        // -X
        self.quad(p000, p001, p011, p010, side_col, metal, emissive);
        // +Y (top)
        self.quad(p011, p111, p110, p010, side_col, metal, emissive);
        // -Y (bottom)
        self.quad(p000, p100, p101, p001, side_col, metal, emissive);
    }

    fn add_rounded_slab(
        &mut self,
        w: f32,
        h: f32,
        r: f32,
        z0: f32,
        z1: f32,
        face_col: [f32; 3],
        edge_col: [f32; 3],
        metal: f32,
    ) {
        let seg = 6usize;
        let hw = w * 0.5;
        let hh = h * 0.5;
        let corners = [
            (hw - r, hh - r, 0.0_f32),
            (-hw + r, hh - r, std::f32::consts::FRAC_PI_2),
            (-hw + r, -hh + r, std::f32::consts::PI),
            (hw - r, -hh + r, std::f32::consts::PI * 1.5),
        ];
        let mut ring = Vec::with_capacity(corners.len() * (seg + 1));
        for &(cx, cy, a0) in &corners {
            for s in 0..=seg {
                let a = a0 + (s as f32 / seg as f32) * std::f32::consts::FRAC_PI_2;
                ring.push((cx + a.cos() * r, cy + a.sin() * r));
            }
        }
        let n = ring.len();
        let top_c = V3::new(0.0, 0.0, z1);
        let bot_c = V3::new(0.0, 0.0, z0);
        let top_n = V3::new(0.0, 0.0, 1.0);
        let bot_n = V3::new(0.0, 0.0, -1.0);
        // Tiny bevel lip along top & bottom edges for machined light catch!
        let bevel = 0.022_f32;
        for i in 0..n {
            let (x0, y0) = ring[i];
            let (x1, y1) = ring[(i + 1) % n];
            let sx0 = x0 * 0.985;
            let sy0 = y0 * 0.985;
            let sx1 = x1 * 0.985;
            let sy1 = y1 * 0.985;

            self.tri(top_c, V3::new(sx0, sy0, z1), V3::new(sx1, sy1, z1), top_n, face_col, metal, 0.0);
            self.tri(bot_c, V3::new(sx1, sy1, z0), V3::new(sx0, sy0, z0), bot_n, face_col, metal, 0.0);

            // Top bevel chamfer
            let bt0 = V3::new(sx0, sy0, z1);
            let bt1 = V3::new(sx1, sy1, z1);
            let bm0 = V3::new(x0, y0, z1 - bevel);
            let bm1 = V3::new(x1, y1, z1 - bevel);
            let bn = bm0.sub(bt0).cross(bt1.sub(bt0)).norm();
            self.tri(bt0, bm0, bm1, bn, edge_col, metal + 0.25, 0.0);
            self.tri(bt0, bm1, bt1, bn, edge_col, metal + 0.25, 0.0);

            // Bottom bevel chamfer
            let bb0 = V3::new(sx0, sy0, z0);
            let bb1 = V3::new(sx1, sy1, z0);
            let bl0 = V3::new(x0, y0, z0 + bevel);
            let bl1 = V3::new(x1, y1, z0 + bevel);
            let bbn = bb1.sub(bl1).cross(bl0.sub(bl1)).norm();
            self.tri(bl0, bb0, bb1, bbn, edge_col, metal + 0.25, 0.0);
            self.tri(bl0, bb1, bl1, bbn, edge_col, metal + 0.25, 0.0);

            // Straight vertical side wall
            let q0 = V3::new(x0, y0, z1 - bevel);
            let q1 = V3::new(x0, y0, z0 + bevel);
            let q2 = V3::new(x1, y1, z0 + bevel);
            let q3 = V3::new(x1, y1, z1 - bevel);
            self.quad(q0, q1, q2, q3, edge_col, 0.32, 0.0);
        }
    }

    fn add_cylinder(&mut self, cx: f32, cy: f32, z0: f32, z1: f32, rad: f32, segs: usize, col: [f32; 3], metal: f32, emissive: f32) {
        let tc = V3::new(cx, cy, z1);
        let bc = V3::new(cx, cy, z0);
        let tn = V3::new(0.0, 0.0, 1.0);
        let bn = V3::new(0.0, 0.0, -1.0);
        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let t0 = V3::new(cx + c0 * rad, cy + s0 * rad, z1);
            let t1 = V3::new(cx + c1 * rad, cy + s1 * rad, z1);
            let b0 = V3::new(cx + c0 * rad, cy + s0 * rad, z0);
            let b1 = V3::new(cx + c1 * rad, cy + s1 * rad, z0);
            self.tri(tc, t0, t1, tn, col, metal, emissive);
            self.tri(bc, b1, b0, bn, col, metal, emissive);
            let side_n = V3::new((c0 + c1) * 0.5, (s0 + s1) * 0.5, 0.0).norm();
            self.tri(t0, b0, b1, side_n, col, metal, emissive);
            self.tri(t0, b1, t1, side_n, col, metal, emissive);
        }
    }

    fn add_dome(&mut self, cx: f32, cy: f32, z0: f32, rad: f32, stacks: usize, slices: usize, col: [f32; 3], metal: f32, emissive: f32) {
        for st in 0..stacks {
            let p0 = (st as f32 / stacks as f32) * std::f32::consts::FRAC_PI_2;
            let p1 = ((st + 1) as f32 / stacks as f32) * std::f32::consts::FRAC_PI_2;
            let (sp0, cp0) = p0.sin_cos();
            let (sp1, cp1) = p1.sin_cos();
            for sl in 0..slices {
                let t0 = (sl as f32 / slices as f32) * std::f32::consts::TAU;
                let t1 = ((sl + 1) as f32 / slices as f32) * std::f32::consts::TAU;
                let (st0, ct0) = t0.sin_cos();
                let (st1, ct1) = t1.sin_cos();
                let n00 = V3::new(cp0 * ct0, cp0 * st0, sp0);
                let n10 = V3::new(cp0 * ct1, cp0 * st1, sp0);
                let n11 = V3::new(cp1 * ct1, cp1 * st1, sp1);
                let n01 = V3::new(cp1 * ct0, cp1 * st0, sp1);
                let v00 = V3::new(cx + n00.0[0] * rad, cy + n00.0[1] * rad, z0 + n00.0[2] * rad * 0.72);
                let v10 = V3::new(cx + n10.0[0] * rad, cy + n10.0[1] * rad, z0 + n10.0[2] * rad * 0.72);
                let v11 = V3::new(cx + n11.0[0] * rad, cy + n11.0[1] * rad, z0 + n11.0[2] * rad * 0.72);
                let v01 = V3::new(cx + n01.0[0] * rad, cy + n01.0[1] * rad, z0 + n01.0[2] * rad * 0.72);
                self.tri(v00, v10, v11, n00, col, metal, emissive);
                self.tri(v00, v11, v01, n01, col, metal, emissive);
            }
        }
    }
}

// Shared exact board dimensions (world units, exaggerated Z for unmistakable solid depth!).
const PCB_W: f32 = 1.76;
const PCB_H: f32 = 2.08;
const PCB_HALF_D: f32 = 0.125; // Total PCB thickness = 0.25 (solid machined slab!)

fn pad_y(idx: usize) -> f32 {
    // 7 pads centered vertically below the USB-C overhang
    0.54 - idx as f32 * 0.218
}

pub fn build_static_xiao_mesh() -> Vec<f32> {
    let mut m = MeshBuilder::new();
    let pcb_top = [0.028, 0.036, 0.050];
    let pcb_edge = [0.095, 0.118, 0.155];
    let trace_col = [0.064, 0.125, 0.175];
    let trace_gold = [0.36, 0.30, 0.18];
    let alu_top = [0.76, 0.80, 0.86];
    let alu_side = [0.36, 0.41, 0.50];
    let alu_trim = [0.92, 0.95, 1.0];
    let cavity_dark = [0.014, 0.018, 0.026];
    let die_top = [0.045, 0.052, 0.066];
    let die_side = [0.022, 0.027, 0.036];
    let silver = [0.84, 0.87, 0.92];
    let gold = [0.94, 0.76, 0.34];
    let gold_side = [0.68, 0.50, 0.18];
    let btn_body = [0.14, 0.17, 0.22];
    let btn_cap = [0.86, 0.90, 0.95];
    let smd_body = [0.30, 0.21, 0.14];

    // 1. Thick satin-obsidian chamfered PCB slab (-0.125 .. +0.125)
    m.add_rounded_slab(PCB_W, PCB_H, 0.12, -PCB_HALF_D, PCB_HALF_D, pcb_top, pcb_edge, 0.18);

    // 1b. Delicate hairline 3D PCB trace network radiating from RP2040 out to pads & ICs
    let tz0 = PCB_HALF_D;
    let tz1 = PCB_HALF_D + 0.004;
    for i in 0..7 {
        let py = pad_y(i);
        m.add_box_clean(-0.62, py, tz0, tz1, 0.36, 0.011, trace_col, trace_col, 0.45, 0.0);
        m.add_box_clean(0.62, py, tz0, tz1, 0.36, 0.011, trace_col, trace_col, 0.45, 0.0);
        if i == 0 || i == 2 || i == 5 {
            m.add_cylinder(-0.44, py, tz0, tz1 + 0.002, 0.014, 8, trace_gold, 0.7, 0.0);
            m.add_cylinder(0.44, py, tz0, tz1 + 0.002, 0.014, 8, trace_gold, 0.7, 0.0);
        }
    }
    for bx in [-0.42_f32, 0.42_f32] {
        m.add_box_clean(bx, 0.04, tz0, tz1, 0.011, 1.02, trace_col, trace_col, 0.42, 0.0);
    }
    for tx in [-0.14_f32, 0.0, 0.14] {
        m.add_box_clean(tx, 0.36, tz0, tz1, 0.010, 0.50, trace_col, trace_col, 0.42, 0.0);
        m.add_box_clean(tx, -0.52, tz0, tz1, 0.010, 0.32, trace_col, trace_col, 0.42, 0.0);
    }
    // Delicate silkscreen border frame lines
    m.add_box_clean(0.0, 0.94, tz0, tz1, 1.46, 0.009, [0.18, 0.22, 0.29], [0.18, 0.22, 0.29], 0.15, 0.0);
    m.add_box_clean(0.0, -0.95, tz0, tz1, 1.46, 0.009, [0.18, 0.22, 0.29], [0.18, 0.22, 0.29], 0.15, 0.0);

    // 2. Sleek low-profile brushed-aluminum USB-C shell overhanging +Y edge with REAL hollow cavity
    let uz0 = PCB_HALF_D;
    let uz1 = PCB_HALF_D + 0.195;
    let uy = PCB_H * 0.5 - 0.02;
    let uw = 0.78;
    let uh = 0.35;
    m.add_box_clean(0.0, uy - 0.055, uz0, uz1, uw, uh - 0.11, alu_top, alu_side, 0.90, 0.0);
    let mouth_cy = uy + uh * 0.5 - 0.055;
    m.add_box_clean(0.0, mouth_cy, uz1 - 0.032, uz1, uw, 0.11, alu_top, alu_side, 0.92, 0.0);
    m.add_box_clean(0.0, mouth_cy, uz0, uz0 + 0.032, uw, 0.11, alu_top, alu_side, 0.92, 0.0);
    m.add_box_clean(-uw * 0.5 + 0.05, mouth_cy, uz0 + 0.032, uz1 - 0.032, 0.10, 0.11, alu_side, alu_side, 0.90, 0.0);
    m.add_box_clean(uw * 0.5 - 0.05, mouth_cy, uz0 + 0.032, uz1 - 0.032, 0.10, 0.11, alu_side, alu_side, 0.90, 0.0);
    // Crisp CNC specular bevel rim + brushed grooves + dark anchor shadow
    m.add_box_clean(0.0, mouth_cy + 0.056, uz1 - 0.024, uz1 + 0.004, uw + 0.012, 0.016, alu_trim, alu_side, 0.96, 0.0);
    m.add_box_clean(0.0, uy - uh * 0.5 + 0.008, uz0, uz0 + 0.022, uw + 0.03, 0.04, cavity_dark, cavity_dark, 0.1, 0.0);
    m.add_box_clean(-0.22, uy - 0.03, uz1, uz1 + 0.004, 0.014, uh - 0.14, alu_side, alu_side, 0.72, 0.0);
    m.add_box_clean(0.22, uy - 0.03, uz1, uz1 + 0.004, 0.014, uh - 0.14, alu_side, alu_side, 0.72, 0.0);
    // Dark recessed interior + centered USB-C tongue
    m.add_box_clean(0.0, mouth_cy - 0.035, uz0 + 0.032, uz1 - 0.032, uw - 0.20, 0.045, cavity_dark, cavity_dark, 0.1, 0.0);
    m.add_box_clean(0.0, mouth_cy - 0.004, (uz0 + uz1) * 0.5 - 0.015, (uz0 + uz1) * 0.5 + 0.015, 0.36, 0.09, [0.14, 0.16, 0.20], gold, 0.65, 0.0);

    // 3. Raised BOOT & RST tactile switches with cylindrical metallic caps
    for bx in [-0.54_f32, 0.54_f32] {
        m.add_box_clean(bx, 0.56, PCB_HALF_D, PCB_HALF_D + 0.062, 0.19, 0.20, btn_body, [0.08, 0.10, 0.14], 0.28, 0.0);
        m.add_cylinder(bx, 0.56, PCB_HALF_D + 0.062, PCB_HALF_D + 0.116, 0.056, 16, btn_cap, 0.90, 0.0);
    }

    // 4. Raised NeoPixel housing bezel prism (fully clear below USB-C shell!)
    m.add_box_clean(0.0, 0.47, PCB_HALF_D, PCB_HALF_D + 0.078, 0.25, 0.25, [0.76, 0.81, 0.88], [0.36, 0.42, 0.52], 0.84, 0.0);
    m.add_box_clean(0.0, 0.47, PCB_HALF_D + 0.078, PCB_HALF_D + 0.092, 0.185, 0.185, [0.035, 0.042, 0.058], [0.025, 0.032, 0.044], 0.15, 0.0);

    // 5. RP2040 QFN-56 silicon die + 28 fine metallic silver perimeter lead-frame pins!
    m.add_box_clean(0.0, -0.04, PCB_HALF_D, PCB_HALF_D + 0.112, 0.60, 0.60, die_top, die_side, 0.22, 0.0);
    m.add_box_clean(0.0, -0.04, PCB_HALF_D + 0.112, PCB_HALF_D + 0.118, 0.52, 0.52, [0.035, 0.041, 0.054], die_side, 0.16, 0.0);
    m.add_cylinder(-0.19, 0.15, PCB_HALF_D + 0.118, PCB_HALF_D + 0.126, 0.022, 12, [0.72, 0.78, 0.86], 0.7, 0.0);
    for k in 0..7 {
        let off = -0.21 + k as f32 * 0.07;
        m.add_box_clean(off, -0.04 + 0.322, PCB_HALF_D, PCB_HALF_D + 0.026, 0.022, 0.052, silver, silver, 0.92, 0.0);
        m.add_box_clean(off, -0.04 - 0.322, PCB_HALF_D, PCB_HALF_D + 0.026, 0.022, 0.052, silver, silver, 0.92, 0.0);
        m.add_box_clean(-0.322, -0.04 + off, PCB_HALF_D, PCB_HALF_D + 0.026, 0.052, 0.022, silver, silver, 0.92, 0.0);
        m.add_box_clean(0.322, -0.04 + off, PCB_HALF_D, PCB_HALF_D + 0.026, 0.052, 0.022, silver, silver, 0.92, 0.0);
    }

    // 5b. W25Q16 Flash IC (lower-left) + 12 MHz silver Crystal Oscillator (lower-right)
    m.add_box_clean(-0.38, -0.62, PCB_HALF_D, PCB_HALF_D + 0.070, 0.24, 0.20, die_top, die_side, 0.20, 0.0);
    for k in 0..4 {
        let py = -0.695 + k as f32 * 0.05;
        m.add_box_clean(-0.518, py, PCB_HALF_D, PCB_HALF_D + 0.024, 0.042, 0.018, silver, silver, 0.88, 0.0);
        m.add_box_clean(-0.242, py, PCB_HALF_D, PCB_HALF_D + 0.024, 0.042, 0.018, silver, silver, 0.88, 0.0);
    }
    m.add_box_clean(0.38, -0.62, PCB_HALF_D, PCB_HALF_D + 0.058, 0.22, 0.15, [0.74, 0.78, 0.84], [0.42, 0.47, 0.55], 0.92, 0.0);

    // 5c. Subtle raised 0402 SMD resistors/capacitors flanking top & sides
    for &(sx, sy) in &[(-0.54_f32, 0.24_f32), (-0.54, 0.10), (0.54, 0.24), (0.54, 0.10), (-0.28, 0.54), (0.28, 0.54)] {
        m.add_box_clean(sx, sy, PCB_HALF_D, PCB_HALF_D + 0.032, 0.070, 0.038, smd_body, smd_body, 0.25, 0.0);
        m.add_box_clean(sx - 0.032, sy, PCB_HALF_D, PCB_HALF_D + 0.034, 0.019, 0.040, silver, silver, 0.88, 0.0);
        m.add_box_clean(sx + 0.032, sy, PCB_HALF_D, PCB_HALF_D + 0.034, 0.019, 0.040, silver, silver, 0.88, 0.0);
    }

    // 6. Raised RGB LED bar housing (center bottom, lens drawn dynamically)
    m.add_box_clean(0.0, -0.76, PCB_HALF_D, PCB_HALF_D + 0.072, 0.28, 0.125, [0.16, 0.19, 0.25], [0.07, 0.09, 0.13], 0.36, 0.0);

    // 7. 14 rounded-barrel CNC 3D wraparound gold castellations (flat tongue + half-cylinder edge!)
    for i in 0..7 {
        let py = pad_y(i);
        for sx in [-1.0_f32, 1.0_f32] {
            let edge_x = sx * (PCB_W * 0.5);
            // Flat wraparound gold pad across top, side, and bottom
            m.add_box_clean(edge_x - sx * 0.015, py, -PCB_HALF_D - 0.016, PCB_HALF_D + 0.016, 0.155, 0.108, gold, gold_side, 0.94, 0.0);
            // Cylindrical outer plated barrel catching crisp metallic specular highlights!
            m.add_cylinder(edge_x + sx * 0.06, py, -PCB_HALF_D - 0.016, PCB_HALF_D + 0.016, 0.054, 14, gold, 0.95, 0.0);
            // Recessed via hole illusion on front & back
            m.add_cylinder(edge_x - sx * 0.01, py, PCB_HALF_D + 0.016, PCB_HALF_D + 0.021, 0.032, 10, cavity_dark, 0.1, 0.0);
            m.add_cylinder(edge_x - sx * 0.01, py, -PCB_HALF_D - 0.021, -PCB_HALF_D - 0.016, 0.032, 10, cavity_dark, 0.1, 0.0);
        }
    }

    // 8. Back-face extruded gold SWD circular pads & BAT+ / BAT- rectangular pads + trace accents
    for &(sx, sy) in &[(-0.24_f32, 0.18_f32), (0.24, 0.18), (-0.24, -0.26), (0.24, -0.26)] {
        m.add_cylinder(sx, sy, -PCB_HALF_D - 0.028, -PCB_HALF_D, 0.125, 18, gold, 0.92, 0.0);
        m.add_cylinder(sx, sy, -PCB_HALF_D - 0.032, -PCB_HALF_D - 0.028, 0.045, 10, cavity_dark, 0.1, 0.0);
    }
    for &bx in &[-0.25_f32, 0.25_f32] {
        m.add_box_clean(bx, -0.72, -PCB_HALF_D - 0.028, -PCB_HALF_D, 0.28, 0.14, gold, gold_side, 0.92, 0.0);
    }

    m.verts
}

fn build_dynamic_mesh(neo: [u8; 3], rgb: [u8; 3], pwr_pulse: f32, left_vis: &[PadVisual; 7], right_vis: &[PadVisual; 7]) -> Vec<f32> {
    let mut m = MeshBuilder::new();
    let neo_f = [neo[0] as f32 / 255.0, neo[1] as f32 / 255.0, neo[2] as f32 / 255.0];
    let neo_on = (neo[0] as u16 + neo[1] as u16 + neo[2] as u16) > 8;
    let neo_col = if neo_on { neo_f } else { [0.22, 0.28, 0.36] };
    let neo_em = if neo_on { 0.92 } else { 0.0 };
    m.add_dome(0.0, 0.47, PCB_HALF_D + 0.092, 0.082, 7, 18, neo_col, if neo_on { 0.08 } else { 0.35 }, neo_em);

    let rgb_f = [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0];
    let rgb_on = (rgb[0] as u16 + rgb[1] as u16 + rgb[2] as u16) > 8;
    let rgb_col = if rgb_on { rgb_f } else { [0.10, 0.12, 0.17] };
    let rgb_em = if rgb_on { 0.94 } else { 0.0 };
    m.add_box_clean(0.0, -0.76, PCB_HALF_D + 0.072, PCB_HALF_D + 0.100, 0.18, 0.064, rgb_col, rgb_col, 0.12, rgb_em);

    // Crisp glowing emerald PWR micro-LED above D6
    let pwr_g = 0.80 + 0.20 * pwr_pulse;
    m.add_box_clean(-0.56, -0.44, PCB_HALF_D, PCB_HALF_D + 0.042, 0.076, 0.050, [0.22, pwr_g, 0.56], [0.12, pwr_g * 0.85, 0.42], 0.1, 0.95);

    // Glowing mode indicator collars around active/selected pads
    for i in 0..7 {
        let py = pad_y(i);
        for (sx, pv) in [(-1.0_f32, left_vis[i]), (1.0_f32, right_vis[i])] {
            let dot_col = match pv.mode {
                1 => Some(([0.20, 0.83, 0.60], 0.9)),
                2 => Some(([0.06, 0.30, 0.22], 0.45)),
                3 => {
                    let frac = (pv.mv as f32 / 3300.0).clamp(0.0, 1.0);
                    Some(([0.98, 0.72, 0.18], 0.28 + frac * 0.75))
                }
                4 => Some(([0.68, 0.56, 0.98], 0.9)),
                5 => Some(([0.95, 0.35, 0.35], 0.55)),
                6 => Some(([0.96, 0.76, 0.22], 0.55)),
                _ => None,
            };
            let edge_x = sx * (PCB_W * 0.5);
            if let Some((c, em)) = dot_col {
                m.add_cylinder(edge_x - sx * 0.01, py, PCB_HALF_D + 0.016, PCB_HALF_D + 0.030, 0.038, 10, c, 0.15, em);
            }
            if pv.selected {
                m.add_box_clean(edge_x + sx * 0.01, py, PCB_HALF_D + 0.016, PCB_HALF_D + 0.026, 0.215, 0.132, [0.58, 0.77, 0.99], [0.40, 0.65, 0.96], 0.3, 0.75);
            }
        }
    }
    m.verts
}

// ---------------------------------------------------------------------------
// OpenGL `glow` hardware-z-buffered renderer
// ---------------------------------------------------------------------------

struct GpuRenderer {
    bg_program: glow::Program,
    vao_bg: glow::VertexArray,
    vbo_bg: glow::Buffer,
    u_bg_res: Option<glow::UniformLocation>,
    u_bg_left: Option<glow::UniformLocation>,
    u_bg_right: Option<glow::UniformLocation>,
    u_bg_zoom: Option<glow::UniformLocation>,
    program: glow::Program,
    vao_static: glow::VertexArray,
    _vbo_static: glow::Buffer,
    static_vert_count: i32,
    vao_dyn: glow::VertexArray,
    vbo_dyn: glow::Buffer,
    u_mvp: Option<glow::UniformLocation>,
    u_model: Option<glow::UniformLocation>,
}

const BG_VERT_GLSL: &str = r#"
attribute vec2 a_uv;
varying vec2 v_uv;
void main() {
    v_uv = a_uv;
    gl_Position = vec4(a_uv * 2.0 - 1.0, 0.999, 1.0);
}
"#;

const BG_FRAG_GLSL: &str = r#"
#ifdef GL_ES
precision mediump float;
#endif
varying vec2 v_uv;
uniform vec2 u_res;
uniform vec3 u_left;
uniform vec3 u_right;
uniform float u_zoom;

float hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

void main() {
    vec2 px = v_uv * u_res;
    float aspect = u_res.x / max(u_res.y, 1.0);
    vec2 p = (v_uv - 0.5) * vec2(aspect, 1.0);

    // Deep studio obsidian vignette
    vec3 col = mix(vec3(0.036, 0.052, 0.078), vec3(0.016, 0.022, 0.034), smoothstep(0.0, 0.92, length(p * vec2(0.85, 1.05))));

    // Smooth dual-tone studio bounce lights (zero stepped banding!)
    float d_left = length(p - vec2(-0.24 * aspect, 0.18));
    float d_right = length(p - vec2(0.24 * aspect, -0.18));
    col += u_left * exp(-d_left * d_left * 3.8) * 0.17;
    col += u_right * exp(-d_right * d_right * 3.6) * 0.16;

    // Subtle center halo behind the PCB
    float d_mid = length(p * vec2(1.05, 0.92));
    col += vec3(0.18, 0.30, 0.46) * exp(-d_mid * d_mid * 5.2) * 0.10;

    // Crisp micro dot-grid reticle fading smoothly outward
    vec2 cell = mod(px + 10.0, 20.0) - 10.0;
    float dot_m = 1.0 - smoothstep(0.55, 1.35, length(cell));
    float grid_fade = smoothstep(0.88, 0.08, length(p * vec2(0.82, 1.0)));
    col += vec3(0.46, 0.68, 0.92) * (dot_m * grid_fade * 0.085);

    // Soft grounded shadow below the floating XIAO slab
    vec2 sp = (p - vec2(0.0, -0.36)) / vec2(0.28 * u_zoom, 0.055);
    float sh = exp(-dot(sp, sp) * 1.45) * 0.44;
    col *= (1.0 - sh);

    // Anti-banding dither (+/- 0.5 / 255)
    col += (hash12(px) - 0.5) / 255.0;
    gl_FragColor = vec4(clamp(col, 0.0, 1.0), 1.0);
}
"#;

const VERT_GLSL: &str = r#"
attribute vec3 a_pos;
attribute vec3 a_norm;
attribute vec3 a_col;
attribute vec2 a_mat;
uniform mat4 u_mvp;
uniform mat4 u_model;
varying vec3 v_norm;
varying vec3 v_col;
varying vec2 v_mat;
varying vec3 v_world;
void main() {
    gl_Position = u_mvp * vec4(a_pos, 1.0);
    v_world = (u_model * vec4(a_pos, 1.0)).xyz;
    v_norm = normalize((u_model * vec4(a_norm, 0.0)).xyz);
    v_col = a_col;
    v_mat = a_mat;
}
"#;

const FRAG_GLSL: &str = r#"
#ifdef GL_ES
precision mediump float;
#endif
varying vec3 v_norm;
varying vec3 v_col;
varying vec2 v_mat;
varying vec3 v_world;
void main() {
    vec3 n = normalize(v_norm);
    vec3 view = normalize(vec3(0.0, 0.0, 1.0));
    vec3 key = normalize(vec3(0.48, 0.74, 0.88));
    vec3 rim = normalize(vec3(-0.82, 0.18, 0.42));
    vec3 fill = normalize(vec3(0.65, -0.75, 0.35));
    float diff_key = max(dot(n, key), 0.0);
    float diff_rim = max(dot(n, rim), 0.0);
    float diff_fill = max(dot(n, fill), 0.0);
    vec3 half_v = normalize(key + view);
    float shin = mix(28.0, 88.0, v_mat.x);
    float spec = pow(max(dot(n, half_v), 0.0), shin) * mix(0.24, 1.05, v_mat.x);
    float fres = pow(1.0 - max(dot(n, view), 0.0), 2.8) * 0.30;
    float amb = 0.24 + 0.10 * n.y;
    vec3 lit = v_col * (amb + diff_key * 0.94)
             + vec3(0.24, 0.78, 0.96) * (diff_rim * 0.26 + fres * 0.7)
             + vec3(0.62, 0.44, 0.96) * (diff_fill * 0.14 + fres * 0.3)
             + mix(vec3(0.92, 0.96, 1.0), v_col * 1.18, v_mat.x * 0.55) * spec;
    vec3 out_col = mix(lit, v_col * 1.32, v_mat.y);
    gl_FragColor = vec4(clamp(out_col, 0.0, 1.0), 1.0);
}
"#;

unsafe fn setup_attribs(gl: &glow::Context, program: glow::Program) {
    let stride = (FLOATS_PER_VERT * std::mem::size_of::<f32>()) as i32;
    let bind = |name: &str, count: i32, offset_floats: usize| {
        if let Some(loc) = gl.get_attrib_location(program, name) {
            gl.enable_vertex_attrib_array(loc);
            gl.vertex_attrib_pointer_f32(
                loc,
                count,
                glow::FLOAT,
                false,
                stride,
                (offset_floats * std::mem::size_of::<f32>()) as i32,
            );
        }
    };
    bind("a_pos", 3, 0);
    bind("a_norm", 3, 3);
    bind("a_col", 3, 6);
    bind("a_mat", 2, 9);
}

impl GpuRenderer {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        let is_gles = gl.version().is_embedded;
        let hdr = if is_gles { "#version 100" } else { "#version 120" };
        let compile = |kind: u32, src: &str| -> Result<glow::Shader, String> {
            let sh = gl.create_shader(kind)?;
            gl.shader_source(sh, src);
            gl.compile_shader(sh);
            if !gl.get_shader_compile_status(sh) {
                let log = gl.get_shader_info_log(sh);
                gl.delete_shader(sh);
                return Err(log);
            }
            Ok(sh)
        };
        let link = |vs_body: &str, fs_body: &str| -> Result<glow::Program, String> {
            let p = gl.create_program()?;
            let vs = compile(glow::VERTEX_SHADER, &format!("{hdr}\n{vs_body}"))?;
            let fs = compile(glow::FRAGMENT_SHADER, &format!("{hdr}\n{fs_body}"))?;
            gl.attach_shader(p, vs);
            gl.attach_shader(p, fs);
            gl.link_program(p);
            gl.detach_shader(p, vs);
            gl.detach_shader(p, fs);
            gl.delete_shader(vs);
            gl.delete_shader(fs);
            if !gl.get_program_link_status(p) {
                return Err(gl.get_program_info_log(p));
            }
            Ok(p)
        };

        let bg_program = link(BG_VERT_GLSL, BG_FRAG_GLSL)?;
        let bg_quad: [f32; 12] = [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0];
        let bg_bytes: &[u8] = std::slice::from_raw_parts(bg_quad.as_ptr() as *const u8, bg_quad.len() * std::mem::size_of::<f32>());
        let vao_bg = gl.create_vertex_array()?;
        gl.bind_vertex_array(Some(vao_bg));
        let vbo_bg = gl.create_buffer()?;
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo_bg));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bg_bytes, glow::STATIC_DRAW);
        if let Some(loc) = gl.get_attrib_location(bg_program, "a_uv") {
            gl.enable_vertex_attrib_array(loc);
            gl.vertex_attrib_pointer_f32(loc, 2, glow::FLOAT, false, 8, 0);
        }
        let u_bg_res = gl.get_uniform_location(bg_program, "u_res");
        let u_bg_left = gl.get_uniform_location(bg_program, "u_left");
        let u_bg_right = gl.get_uniform_location(bg_program, "u_right");
        let u_bg_zoom = gl.get_uniform_location(bg_program, "u_zoom");

        let program = link(VERT_GLSL, FRAG_GLSL)?;

        let static_verts = build_static_xiao_mesh();
        let static_bytes: &[u8] = std::slice::from_raw_parts(
            static_verts.as_ptr() as *const u8,
            static_verts.len() * std::mem::size_of::<f32>(),
        );
        let vao_static = gl.create_vertex_array()?;
        gl.bind_vertex_array(Some(vao_static));
        let vbo_static = gl.create_buffer()?;
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo_static));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, static_bytes, glow::STATIC_DRAW);
        setup_attribs(gl, program);

        let vao_dyn = gl.create_vertex_array()?;
        gl.bind_vertex_array(Some(vao_dyn));
        let vbo_dyn = gl.create_buffer()?;
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo_dyn));
        setup_attribs(gl, program);
        gl.bind_vertex_array(None);

        let u_mvp = gl.get_uniform_location(program, "u_mvp");
        let u_model = gl.get_uniform_location(program, "u_model");
        Ok(Self {
            bg_program,
            vao_bg,
            vbo_bg,
            u_bg_res,
            u_bg_left,
            u_bg_right,
            u_bg_zoom,
            program,
            vao_static,
            _vbo_static: vbo_static,
            static_vert_count: (static_verts.len() / FLOATS_PER_VERT) as i32,
            vao_dyn,
            vbo_dyn,
            u_mvp,
            u_model,
        })
    }

    unsafe fn paint(
        &self,
        gl: &glow::Context,
        vp_size: [f32; 2],
        bg_left: [f32; 3],
        bg_right: [f32; 3],
        zoom: f32,
        model: &[f32; 16],
        mvp: &[f32; 16],
        dyn_verts: &[f32],
    ) {
        gl.disable(glow::CULL_FACE);

        // 1. Per-pixel smooth studio chamber backdrop (zero stepped banding!)
        gl.disable(glow::DEPTH_TEST);
        gl.depth_mask(false);
        gl.use_program(Some(self.bg_program));
        gl.uniform_2_f32(self.u_bg_res.as_ref(), vp_size[0], vp_size[1]);
        gl.uniform_3_f32(self.u_bg_left.as_ref(), bg_left[0], bg_left[1], bg_left[2]);
        gl.uniform_3_f32(self.u_bg_right.as_ref(), bg_right[0], bg_right[1], bg_right[2]);
        gl.uniform_1_f32(self.u_bg_zoom.as_ref(), zoom);
        gl.bind_vertex_array(Some(self.vao_bg));
        gl.draw_arrays(glow::TRIANGLES, 0, 6);

        // 2. Hardware-z-buffered solid 3D XIAO RP2040 mesh
        gl.depth_mask(true);
        gl.enable(glow::DEPTH_TEST);
        gl.depth_func(glow::LESS);
        gl.clear_depth_f32(1.0);
        gl.clear(glow::DEPTH_BUFFER_BIT);

        gl.use_program(Some(self.program));
        gl.uniform_matrix_4_f32_slice(self.u_mvp.as_ref(), false, mvp);
        gl.uniform_matrix_4_f32_slice(self.u_model.as_ref(), false, model);

        gl.bind_vertex_array(Some(self.vao_static));
        gl.draw_arrays(glow::TRIANGLES, 0, self.static_vert_count);

        if !dyn_verts.is_empty() {
            let dyn_bytes: &[u8] = std::slice::from_raw_parts(
                dyn_verts.as_ptr() as *const u8,
                dyn_verts.len() * std::mem::size_of::<f32>(),
            );
            gl.bind_vertex_array(Some(self.vao_dyn));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo_dyn));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, dyn_bytes, glow::DYNAMIC_DRAW);
            gl.draw_arrays(glow::TRIANGLES, 0, (dyn_verts.len() / FLOATS_PER_VERT) as i32);
        }

        gl.bind_vertex_array(None);
        gl.use_program(None);
        gl.disable(glow::DEPTH_TEST);
    }

    unsafe fn destroy(self, gl: &glow::Context) {
        gl.delete_vertex_array(self.vao_bg);
        gl.delete_buffer(self.vbo_bg);
        gl.delete_program(self.bg_program);
        gl.delete_vertex_array(self.vao_static);
        gl.delete_vertex_array(self.vao_dyn);
        gl.delete_buffer(self._vbo_static);
        gl.delete_buffer(self.vbo_dyn);
        gl.delete_program(self.program);
    }
}

// ---------------------------------------------------------------------------
// Public egui widget: interactive 3D viewport + glow mesh + projected labels
// ---------------------------------------------------------------------------

pub fn render_xiao_stage(
    ui: &mut Ui,
    state: &mut Xiao3dState,
    height: f32,
    neo: [u8; 3],
    rgb: [u8; 3],
    left_vis: [PadVisual; 7],
    right_vis: [PadVisual; 7],
) -> Vec<Xiao3dAction> {
    let mut actions = Vec::new();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click_and_drag());

    let (s_neo, s_rgb) = state.step_led_smooth(ui.ctx(), neo, rgb);
    let pwr_pulse = (ui.input(|i| i.time) as f32 * 2.2).sin() * 0.5 + 0.5;
    let painter = ui.painter_at(rect);
    let neo_sum = s_neo[0] as u16 + s_neo[1] as u16 + s_neo[2] as u16;
    let rgb_sum = s_rgb[0] as u16 + s_rgb[1] as u16 + s_rgb[2] as u16;
    // Dual-tone studio bounce passed directly to per-pixel GLSL backdrop shader
    let c_left = if neo_sum > 8 {
        [s_neo[0] as f32 / 255.0, s_neo[1] as f32 / 255.0, s_neo[2] as f32 / 255.0]
    } else {
        [0.08, 0.72, 0.84]
    };
    let c_right = if rgb_sum > 8 {
        [s_rgb[0] as f32 / 255.0, s_rgb[1] as f32 / 255.0, s_rgb[2] as f32 / 255.0]
    } else {
        [0.54, 0.36, 0.96]
    };
    let vp_zoom = state.zoom;
    let vp_size = [rect.width(), rect.height()];

    // Handle drag-to-orbit, inertia, wheel zoom, double-click reset
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.1 {
            state.zoom = (state.zoom + scroll * 0.0022).clamp(0.70, 1.70);
            state.vel_x = 0.0;
            state.vel_y = 0.0;
        }
    }
    if resp.double_clicked() {
        state.set_preset(BoardViewPreset::Tilt);
    }
    if resp.drag_started() {
        state.dragging = true;
        state.vel_x = 0.0;
        state.vel_y = 0.0;
        state.drag_moved = 0.0;
        state.last_drag_pos = resp.interact_pointer_pos();
    }
    if resp.dragged() {
        let d = resp.drag_delta();
        state.drag_moved += d.length();
        state.ry += d.x * 0.55;
        state.rx = (state.rx + d.y * 0.45).clamp(-78.0, 78.0);
        state.vel_y = d.x * 0.38;
        state.vel_x = d.y * 0.30;
    }
    if resp.drag_stopped() {
        state.dragging = false;
        state.last_drag_pos = None;
    }

    let aspect = (rect.width() / rect.height().max(1.0)).max(0.2);
    let (model, mvp) = model_view_proj(aspect, state.rx, state.ry, state.zoom);
    let dyn_verts = build_dynamic_mesh(s_neo, s_rgb, pwr_pulse, &left_vis, &right_vis);

    // Paint smooth GLSL studio backdrop + true OpenGL 3D depth-buffered mesh inside `rect`
    let gpu_arc = state.gpu.clone();
    let cb = eframe::egui_glow::CallbackFn::new(move |info, painter_gl| {
        let gl = painter_gl.gl();
        let vp = [
            (vp_size[0] * info.pixels_per_point).max(1.0),
            (vp_size[1] * info.pixels_per_point).max(1.0),
        ];
        let mut guard = match gpu_arc.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        if guard.is_none() {
            match unsafe { GpuRenderer::new(gl) } {
                Ok(r) => *guard = Some(r),
                Err(err) => {
                    eprintln!("S6F0M 3D GL shader init error: {err}");
                }
            }
        }
        if let Some(renderer) = guard.as_ref() {
            unsafe { renderer.paint(gl, vp, c_left, c_right, vp_zoom, &model, &mvp, &dyn_verts) };
        }
    });
    painter.add(egui::PaintCallback {
        rect,
        callback: Arc::new(cb),
    });

    // Subtle crisp overlays projected onto the 3D scene (LED halos, RP2040/SWD silkscreen, clickable pads & labels)
    let ry_rad = state.ry.to_radians();
    let rx_rad = state.rx.to_radians();
    let facing_front = ry_rad.cos() * rx_rad.cos() >= 0.0;
    let edge_fade = (ry_rad.cos().abs() - 0.20).clamp(0.0, 0.32) / 0.32;

    if facing_front {
        // Multi-ring ultra-soft emissive bloom around NeoPixel, RGB LED, and emerald PWR micro-LED
        let bloom_fade = ry_rad.cos().max(0.0);
        if neo_sum > 8 && bloom_fade > 0.15 {
            if let Some((pt, _)) = project_pt(&mvp, rect, [0.0, 0.47, PCB_HALF_D + 0.13]) {
                for k in (1..=6).rev() {
                    let frac = k as f32 / 6.0;
                    painter.circle_filled(pt, (5.5 + 21.0 * frac) * state.zoom, Color32::from_rgba_unmultiplied(s_neo[0], s_neo[1], s_neo[2], ((22.0 * (1.0 - frac * 0.72)) * bloom_fade) as u8));
                }
            }
        }
        if rgb_sum > 8 && bloom_fade > 0.15 {
            if let Some((pt, _)) = project_pt(&mvp, rect, [0.0, -0.76, PCB_HALF_D + 0.11]) {
                for k in (1..=6).rev() {
                    let frac = k as f32 / 6.0;
                    painter.circle_filled(pt, (4.5 + 17.5 * frac) * state.zoom, Color32::from_rgba_unmultiplied(s_rgb[0], s_rgb[1], s_rgb[2], ((20.0 * (1.0 - frac * 0.72)) * bloom_fade) as u8));
                }
            }
        }
        if bloom_fade > 0.25 {
            if let Some((pt, _)) = project_pt(&mvp, rect, [-0.56, -0.44, PCB_HALF_D + 0.045]) {
                for k in (1..=4).rev() {
                    let frac = k as f32 / 4.0;
                    painter.circle_filled(pt, (2.2 + 7.5 * frac) * state.zoom, Color32::from_rgba_unmultiplied(52, 211, 153, (((20.0 + 18.0 * pwr_pulse) * (1.0 - frac * 0.65)) * bloom_fade) as u8));
                }
            }
        }
        // Crisp silkscreen wordmarks projected onto PCB & chip faces
        if edge_fade > 0.35 {
            let a = (232.0 * edge_fade) as u8;
            // Crisp subtle inset vignette border
        if let Some((pt, _)) = project_pt(&mvp, rect, [0.0, -0.02, PCB_HALF_D + 0.122]) {
                painter.text(pt, Align2::CENTER_CENTER, "RP2040", theme::display_font((8.8 * state.zoom).clamp(7.0, 13.5)), Color32::from_rgba_unmultiplied(230, 238, 250, a));
            }
            if let Some((pt, _)) = project_pt(&mvp, rect, [0.0, -0.14, PCB_HALF_D + 0.122]) {
                painter.text(pt, Align2::CENTER_CENTER, "DUAL M0+", egui::FontId::monospace((5.2 * state.zoom).clamp(4.2, 7.6)), Color32::from_rgba_unmultiplied(136, 156, 188, (190.0 * edge_fade) as u8));
            }
            for &(lbl, sx, sy, sz, is_dark) in &[
                ("BOOT", -0.54_f32, 0.72_f32, PCB_HALF_D + 0.01, false),
                ("RST", 0.54, 0.72, PCB_HALF_D + 0.01, false),
                ("NEO", 0.0, 0.65, PCB_HALF_D + 0.01, false),
                ("2MB", -0.38, -0.62, PCB_HALF_D + 0.075, false),
                ("12M", 0.38, -0.62, PCB_HALF_D + 0.063, true),
                ("RGB", 0.0, -0.92, PCB_HALF_D + 0.01, false),
            ] {
                if let Some((pt, _)) = project_pt(&mvp, rect, [sx, sy, sz]) {
                    let lc = if is_dark {
                        Color32::from_rgba_unmultiplied(28, 34, 44, (220.0 * edge_fade) as u8)
                    } else {
                        Color32::from_rgba_unmultiplied(166, 184, 210, (190.0 * edge_fade) as u8)
                    };
                    painter.text(pt, Align2::CENTER_CENTER, lbl, egui::FontId::monospace((5.3 * state.zoom).clamp(4.4, 7.8)), lc);
                }
            }
        }
    } else if edge_fade > 0.35 {
        let a = (220.0 * edge_fade) as u8;
        if let Some((pt, _)) = project_pt(&mvp, rect, [0.0, 0.62, -PCB_HALF_D - 0.01]) {
            painter.text(pt, Align2::CENTER_CENTER, "XIAO RP2040", theme::display_font((9.5 * state.zoom).clamp(7.0, 14.0)), Color32::from_rgba_unmultiplied(230, 236, 244, a));
        }
        for &(lbl, sx, sy) in &[("SWCLK", -0.24_f32, 0.02_f32), ("SWDIO", 0.24, 0.02), ("GND", -0.24, -0.42), ("3V3", 0.24, -0.42)] {
            if let Some((pt, _)) = project_pt(&mvp, rect, [sx, sy, -PCB_HALF_D - 0.015]) {
                painter.text(pt, Align2::CENTER_CENTER, lbl, egui::FontId::monospace((7.2 * state.zoom).clamp(5.5, 10.0)), Color32::from_rgba_unmultiplied(159, 176, 200, a));
            }
        }
        for &(lbl, bx) in &[("BAT+", -0.25_f32), ("BAT-", 0.25_f32)] {
            if let Some((pt, _)) = project_pt(&mvp, rect, [bx, -0.72, -PCB_HALF_D - 0.04]) {
                painter.text(pt, Align2::CENTER_CENTER, lbl, egui::FontId::monospace((6.8 * state.zoom).clamp(5.0, 9.5)), Color32::from_rgb(10, 12, 16));
            }
        }
    }

    // 360-degree zero-clipping clickable pad labels projected outside the 3D slab
    let click_pos = if resp.clicked() && state.drag_moved < 5.0 { resp.interact_pointer_pos() } else { None };
    let mut handled_click = false;

    if facing_front {
        if let Some(cp) = click_pos {
            if let Some((pt, _)) = project_pt(&mvp, rect, [0.0, 0.47, PCB_HALF_D + 0.14]) {
                if pt.distance(cp) < 18.0 * state.zoom {
                    actions.push(Xiao3dAction::ClickNeo);
                    handled_click = true;
                }
            }
            if !handled_click {
                if let Some((pt, _)) = project_pt(&mvp, rect, [0.0, -0.76, PCB_HALF_D + 0.10]) {
                    if pt.distance(cp) < 18.0 * state.zoom {
                        actions.push(Xiao3dAction::ClickRgb);
                        handled_click = true;
                    }
                }
            }
        }
    }

    if edge_fade > 0.05 {
        let z_lbl = if facing_front { PCB_HALF_D } else { -PCB_HALF_D };
        for i in 0..7 {
            let py = pad_y(i);
            for (sx, name, pv) in [(-1.0_f32, LEFT_PADS[i], left_vis[i]), (1.0_f32, RIGHT_PADS[i], right_vis[i])] {
                let Some((pad_pt, _)) = project_pt(&mvp, rect, [sx * (PCB_W * 0.5), py, z_lbl]) else { continue };
                let Some((lbl_pt, _)) = project_pt(&mvp, rect, [sx * (PCB_W * 0.5 + 0.24), py, z_lbl]) else { continue };
                let on_right = lbl_pt.x >= pad_pt.x;
                let align = if on_right { Align2::LEFT_CENTER } else { Align2::RIGHT_CENTER };
                let base_col = if pv.selected {
                    ICE
                } else {
                    match pv.mode {
                        1 | 2 => EMERALD,
                        3 => theme::GOLD,
                        4 => VIOLET,
                        _ => Color32::from_rgb(168, 182, 204),
                    }
                };
                let col = Color32::from_rgba_unmultiplied(base_col.r(), base_col.g(), base_col.b(), (255.0 * edge_fade) as u8);
                let pill_txt = pv.pill.map(|pk| match pk {
                    PadPillKind::Hi => "HI".to_string(),
                    PadPillKind::Lo => "LO".to_string(),
                    PadPillKind::Volts(mv) => format!("{:.1}V", mv as f32 / 1000.0),
                    PadPillKind::I2s(role) => role.to_string(),
                    PadPillKind::Pwm(pct) => format!("{pct}%"),
                    PadPillKind::Servo(deg) => format!("{deg}°"),
                });
                let full_txt = match (&pill_txt, on_right) {
                    (Some(p), true) => format!("{name}  {p}"),
                    (Some(p), false) => format!("{p}  {name}"),
                    (None, _) => name.to_string(),
                };
                let font = if pv.selected || pv.mode == 1 || pv.mode == 3 || pv.mode == 4 {
                    theme::mono_bold(9.5)
                } else {
                    egui::FontId::monospace(9.5)
                };
                let gal = painter.layout_no_wrap(full_txt.clone(), font.clone(), col);
                let text_rect = align.anchor_size(lbl_pt, gal.size());
                if pill_txt.is_some() {
                    let pill_col = match pv.mode {
                        1 | 2 => EMERALD,
                        3 => AMBER,
                        4 => VIOLET,
                        _ => ICE,
                    };
                    painter.rect_filled(
                        text_rect.expand2(Vec2::new(3.0, 1.0)),
                        Rounding::same(3.0),
                        Color32::from_rgba_unmultiplied(9, 13, 19, (220.0 * edge_fade) as u8),
                    );
                    painter.rect_stroke(
                        text_rect.expand2(Vec2::new(3.0, 1.0)),
                        Rounding::same(3.0),
                        Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(pill_col.r(), pill_col.g(), pill_col.b(), (120.0 * edge_fade) as u8)),
                    );
                }
                painter.text(lbl_pt, align, full_txt, font, col);

                if !handled_click {
                    if let Some(cp) = click_pos {
                        if text_rect.expand(6.0).contains(cp) || pad_pt.distance(cp) < 14.0 {
                            actions.push(Xiao3dAction::ClickPad(name.to_string()));
                            handled_click = true;
                        }
                    }
                }
            }
        }
    }

    // Corner hint badge
    let hint_pos = rect.right_bottom() - Vec2::new(8.0, 6.0);
    let hint_font = egui::FontId::monospace(9.0);
    let hint_gal = painter.layout_no_wrap("Drag · Scroll zoom · Click pad".into(), hint_font.clone(), MUTE);
    let hint_rect = Align2::RIGHT_BOTTOM.anchor_size(hint_pos, hint_gal.size()).expand2(Vec2::new(5.0, 2.0));
    painter.rect_filled(hint_rect, Rounding::same(4.0), Color32::from_rgba_unmultiplied(8, 10, 14, 200));
    painter.rect_stroke(hint_rect, Rounding::same(4.0), Stroke::new(0.7_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 18)));
    painter.text(hint_pos, Align2::RIGHT_BOTTOM, "Drag · Scroll zoom · Click pad", hint_font, MUTE);

    // Subtle inset chamber border
    painter.rect_stroke(rect, Rounding::ZERO, Stroke::new(1.0_f32, theme::LINE));

    actions
}
