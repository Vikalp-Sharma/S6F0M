//! Fog loader, semantic checker, and bytecode compiler for S6F0M.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use s6vm::vm::{StrRef, FUNC_ENTRY_LEN, HEADER_LEN, MAGIC, VERSION};
use s6vm::*;

use crate::ast::*;
use crate::fogdata::{builtin_fog, builtin_fog_craft_count};
use crate::parser::parse_source;

#[derive(Clone, Debug)]
pub struct Diag {
    pub file: Option<String>,
    pub line: u32,
    pub col: u32,
    pub msg: String,
}

impl Diag {
    pub fn new(file: Option<&str>, line: u32, col: u32, msg: impl Into<String>) -> Self {
        Diag {
            file: file.map(|s| s.to_string()),
            line,
            col,
            msg: msg.into(),
        }
    }
}

impl fmt::Display for Diag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.file {
            Some(file) => write!(f, "{file}:{}:{}: {}", self.line, self.col, self.msg),
            None => write!(f, "line {}, col {}: {}", self.line, self.col, self.msg),
        }
    }
}

#[derive(Clone, Debug)]
pub struct CompileStats {
    pub api_functions: usize,
    pub fog_functions_used: usize,
    pub program_crafts: usize,
    pub entries: usize,
    pub total_functions: usize,
    pub budget: usize,
    pub globals: usize,
    pub vm_functions: usize,
    pub code_bytes: usize,
    pub data_bytes: usize,
}

#[derive(Clone, Debug)]
pub struct Compiled {
    pub module: Vec<u8>,
    pub stats: CompileStats,
    pub craft_names: Vec<String>,
    pub has_state: bool,
    pub has_pool: bool,
    pub uses: Vec<String>,
}

#[derive(Default)]
struct Flat {
    globals: Vec<(String, Option<Expr>, Sp)>,
    crafts: Vec<(String, Vec<String>, Vec<Stmt>, Sp)>,
    fog_crafts: usize,
    state: Option<(Vec<Stmt>, Sp)>,
    pool: Option<(Vec<Stmt>, Sp)>,
    uses: Vec<String>,
}

struct Loader<'a> {
    search_dirs: &'a [PathBuf],
    loaded: HashSet<String>,
    loading: HashSet<String>,
    flat: Flat,
    default_dir: PathBuf,
}

fn find_fog_file(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let wanted = format!("{name}.fog").to_ascii_lowercase();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        let mut matches: Vec<PathBuf> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if fname.to_ascii_lowercase() == wanted {
                matches.push(path);
            }
        }
        matches.sort();
        if let Some(p) = matches.into_iter().next() {
            return Some(p);
        }
    }
    None
}

impl<'a> Loader<'a> {
    fn dirs_for(&self, current_dir: &Path) -> Vec<PathBuf> {
        let mut dirs = vec![current_dir.to_path_buf()];
        for d in self.search_dirs {
            if !dirs.contains(d) {
                dirs.push(d.clone());
            }
        }
        if !dirs.contains(&self.default_dir) {
            dirs.push(self.default_dir.clone());
        }
        dirs
    }

    fn load_fog(&mut self, name: &str, current_dir: &Path, sp: Sp, from_file: Option<&str>) -> Result<(), Diag> {
        let key = name.to_ascii_lowercase();
        if self.loaded.contains(&key) {
            return Ok(());
        }
        if self.loading.contains(&key) {
            return Err(Diag::new(from_file, sp.line, sp.col, format!("Fog cycle detected at '{name}'")));
        }
        self.loading.insert(key.clone());
        let (source, label, dir, _embedded) = match builtin_fog(name) {
            Some(fog) => (
                fog.source.to_string(),
                format!("<built-in Fog {}>", fog.name),
                current_dir.to_path_buf(),
                true,
            ),
            None => {
                let dirs = self.dirs_for(current_dir);
                let path = find_fog_file(name, &dirs).ok_or_else(|| {
                    Diag::new(
                        from_file,
                        sp.line,
                        sp.col,
                        format!("cannot find Fog '{name}'. Put {name}.fog next to the program or in ./fogs/, or use a built-in Fog (Halo, Beacon, Npxlm, Thermo, Servo)"),
                    )
                })?;
                let src = fs::read_to_string(&path).map_err(|e| {
                    Diag::new(from_file, sp.line, sp.col, format!("cannot read Fog '{}': {e}", path.display()))
                })?;
                let parent = path.parent().unwrap_or(Path::new(".")).to_path_buf();
                (src, path.display().to_string(), parent, false)
            }
        };
        let label_for_parser = label.clone();
        let program = parse_source(&source).map_err(|e| Diag::new(Some(&label_for_parser), e.line, e.col, e.msg))?;
        let mut uses = Vec::new();
        self.expand_items(program.items, &dir, Some(&label), false, &mut uses)?;
        self.flat.uses.push(format!("{} ({})", name, label));
        self.loading.remove(&key);
        self.loaded.insert(key);
        Ok(())
    }

    fn expand_items(
        &mut self,
        items: Vec<Item>,
        current_dir: &Path,
        file: Option<&str>,
        allow_entries: bool,
        local_uses: &mut Vec<String>,
    ) -> Result<(), Diag> {
        for item in items {
            match item {
                Item::Use(name, sp) => {
                    local_uses.push(name.clone());
                    self.load_fog(&name, current_dir, sp, file)?;
                }
                Item::Fog { items, sp: _, .. } => {
                    // The Fog wrapper is allowed in main files and in Fog files.
                    // Its contents may hold only use/hold/craft items.
                    let mut inner_uses = Vec::new();
                    self.expand_items(items, current_dir, file, false, &mut inner_uses)?;
                }
                Item::Global { name, init, sp } => {
                    self.flat.globals.push((name, init, sp));
                }
                Item::Craft { name, params, body, sp } => {
                    if !allow_entries {
                        self.flat.fog_crafts += 1;
                    }
                    self.flat.crafts.push((name, params, body, sp));
                }
                Item::State { body, sp } => {
                    if !allow_entries {
                        return Err(Diag::new(file, sp.line, sp.col, "State is only allowed in the main program, not in a Fog file"));
                    }
                    if self.flat.state.is_some() {
                        return Err(Diag::new(file, sp.line, sp.col, "program has more than one State { } block"));
                    }
                    self.flat.state = Some((body, sp));
                }
                Item::Pool { body, sp } => {
                    if !allow_entries {
                        return Err(Diag::new(file, sp.line, sp.col, "Pool is only allowed in the main program, not in a Fog file"));
                    }
                    if self.flat.pool.is_some() {
                        return Err(Diag::new(file, sp.line, sp.col, "program has more than one Pool { } block"));
                    }
                    self.flat.pool = Some((body, sp));
                }
            }
        }
        Ok(())
    }
}

fn default_fog_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join("fogs")
}

fn load_flat(source: &str, file: Option<&str>, base_dir: &Path, fog_dirs: &[PathBuf]) -> Result<Flat, Diag> {
    let program = parse_source(source).map_err(|e| Diag::new(file, e.line, e.col, e.msg))?;
    let mut search = vec![base_dir.join("fogs")];
    for d in fog_dirs {
        if !search.contains(d) {
            search.push(d.clone());
        }
    }
    let mut loader = Loader {
        search_dirs: &search,
        loaded: HashSet::new(),
        loading: HashSet::new(),
        flat: Flat::default(),
        default_dir: default_fog_dir(),
    };
    let mut uses = Vec::new();
    loader.expand_items(program.items, base_dir, file, true, &mut uses)?;
    loader.flat.uses = uses;
    Ok(loader.flat)
}

/// Compile a source string. Fog files are looked up in `fog_dirs`, next to
/// `base_dir`, and in `base_dir/fogs`.
pub fn compile_source(source: &str, file: Option<&str>, base_dir: &Path, fog_dirs: &[PathBuf]) -> Result<Compiled, Vec<Diag>> {
    let flat = load_flat(source, file, base_dir, fog_dirs).map_err(|d| vec![d])?;
    compile_flat(flat).map_err(|d| vec![d])
}

/// Compile a `.s6` file. Local Fogs are searched next to the file, in its
/// `fogs/` folder, in `extra_fog_dirs`, and in `./fogs`.
pub fn compile_file(path: &Path, extra_fog_dirs: &[PathBuf]) -> Result<Compiled, Vec<Diag>> {
    let source = fs::read_to_string(path).map_err(|e| {
        vec![Diag::new(Some(&path.display().to_string()), 0, 0, format!("cannot read program: {e}"))]
    })?;
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let base_dir = abs.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut dirs = vec![base_dir.clone()];
    for d in extra_fog_dirs {
        if !dirs.contains(d) {
            dirs.push(d.clone());
        }
    }
    compile_source(&source, Some(&path.display().to_string()), &base_dir, &dirs)
}

#[derive(Clone, Debug)]
enum FnKind {
    Init,
    Craft,
    State,
    Pool,
}

struct FnBuild {
    name: String,
    arity: u8,
    nlocals: u8,
    #[allow(dead_code)]
    kind: FnKind,
    code: Vec<u8>,
}

struct LoopCtx {
    break_patches: Vec<usize>,
    continue_patches: Vec<usize>,
    continue_target: Option<u32>,
}

struct FnCtx {
    code: Vec<u8>,
    scopes: Vec<HashMap<String, u8>>,
    next_local: usize,
    loops: Vec<LoopCtx>,
}

impl FnCtx {
    fn new() -> Self {
        FnCtx {
            code: Vec::new(),
            scopes: vec![HashMap::new()],
            next_local: 0,
            loops: Vec::new(),
        }
    }

    fn emit_u8(&mut self, b: u8) {
        self.code.push(b);
    }

    fn emit_u16(&mut self, v: u16) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    fn emit_u32(&mut self, v: u32) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    fn emit_f32(&mut self, v: f32) {
        self.code.extend_from_slice(&v.to_bits().to_le_bytes());
    }

    fn emit_op(&mut self, op: Opcode) {
        self.emit_u8(op as u8);
    }

    fn emit_push_num(&mut self, v: f32) {
        self.emit_op(Opcode::PushNum);
        self.emit_f32(v);
    }

    fn emit_jump(&mut self, op: Opcode) -> usize {
        self.emit_op(op);
        let pos = self.code.len();
        self.emit_u32(0);
        pos
    }

    fn emit_jump_to(&mut self, op: Opcode, target: u32) {
        self.emit_op(op);
        self.emit_u32(target);
    }

    fn patch_u32(&mut self, pos: usize, target: u32) {
        self.code[pos..pos + 4].copy_from_slice(&target.to_le_bytes());
    }

    fn here(&self) -> u32 {
        self.code.len() as u32
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn declare(&mut self, name: &str, sp: Sp) -> Result<u8, Diag> {
        if self.scopes.last().unwrap().contains_key(name) {
            return Err(Diag::new(None, sp.line, sp.col, format!("'{name}' is already declared in this block")));
        }
        if self.next_local >= MAX_LOCALS {
            return Err(Diag::new(None, sp.line, sp.col, format!("too many local variables (max {MAX_LOCALS} per function)")));
        }
        let slot = self.next_local as u8;
        self.next_local += 1;
        self.scopes.last_mut().unwrap().insert(name.to_string(), slot);
        Ok(slot)
    }

    fn hidden_slot(&mut self, sp: Sp) -> Result<u8, Diag> {
        if self.next_local >= MAX_LOCALS {
            return Err(Diag::new(None, sp.line, sp.col, format!("too many local variables (max {MAX_LOCALS} per function)")));
        }
        let slot = self.next_local as u8;
        self.next_local += 1;
        Ok(slot)
    }

    fn lookup_local(&self, name: &str) -> Option<u8> {
        for scope in self.scopes.iter().rev() {
            if let Some(slot) = scope.get(name) {
                return Some(*slot);
            }
        }
        None
    }
}

struct Compiler {
    funcs: Vec<FnBuild>,
    callable: HashMap<String, (u16, u8)>,
    globals: HashMap<String, u8>,
    data: Vec<u8>,
    code: Vec<u8>,
}

fn assign_op_bin(op: AssignOp) -> Option<BinOp> {
    Some(match op {
        AssignOp::Set => return None,
        AssignOp::Add => BinOp::Add,
        AssignOp::Sub => BinOp::Sub,
        AssignOp::Mul => BinOp::Mul,
        AssignOp::Div => BinOp::Div,
        AssignOp::Mod => BinOp::Mod,
        AssignOp::BitAnd => BinOp::BitAnd,
        AssignOp::BitOr => BinOp::BitOr,
        AssignOp::BitXor => BinOp::BitXor,
        AssignOp::Shl => BinOp::Shl,
        AssignOp::Shr => BinOp::Shr,
    })
}

fn bin_opcode(op: BinOp) -> Opcode {
    match op {
        BinOp::Add => Opcode::Add,
        BinOp::Sub => Opcode::Sub,
        BinOp::Mul => Opcode::Mul,
        BinOp::Div => Opcode::Div,
        BinOp::Mod => Opcode::Mod,
        BinOp::Eq => Opcode::Eq,
        BinOp::Ne => Opcode::Ne,
        BinOp::Lt => Opcode::Lt,
        BinOp::Le => Opcode::Le,
        BinOp::Gt => Opcode::Gt,
        BinOp::Ge => Opcode::Ge,
        BinOp::And | BinOp::Or => Opcode::Nop,
        BinOp::BitAnd => Opcode::BitAnd,
        BinOp::BitOr => Opcode::BitOr,
        BinOp::BitXor => Opcode::BitXor,
        BinOp::Shl => Opcode::Shl,
        BinOp::Shr => Opcode::Shr,
    }
}

fn constant_value(name: &str) -> Option<f32> {
    Some(match name {
        "true" | "on" | "yes" | "high" => 1.0,
        "false" | "off" | "no" | "low" => 0.0,
        "look" | "input" => MODE_LOOK,
        "drive" | "output" => MODE_DRIVE,
        "rise" | "pullup" | "up" => MODE_RISE,
        "fall" | "pulldown" | "down" => MODE_FALL,
        "led" => 17.0,
        "neopixel" => 12.0,
        other => match pin_lookup(other) {
            Some(pin) => pin as f32,
            None => return None,
        },
    })
}

/// Friendly aliases for the 48 built-ins. They compile to the same native
/// calls, so the function budget and bytecode stay unchanged.
fn builtin_alias(name: &str) -> Option<&'static str> {
    Some(match name {
        "print" | "say" | "println" | "log" => "yell",
        "wait" | "sleep" | "delay" => "rest",
        "millis" | "ms" => "tick",
        "micros" | "us" => "mote",
        "reset" | "restart" => "reboot",
        "pwm" => "glow",
        "servowrite" | "servoangle" | "turn" => "servo",
        "servodetach" | "servostop" => "servooff",
        "rgb" => "tint",
        "analog" | "adc" => "sense",
        "voltage" | "mv" => "volt",
        "temp" | "celsius" => "fever",
        "sin" => "sine",
        "cos" => "cosine",
        "sqrt" => "root",
        "random" => "roll",
        "seed" => "sow",
        "read" => "grab",
        "write" => "lume",
        "toggle" => "flip",
        "mode" => "knot",
        "len" | "size" => "count",
        "append" | "add" => "push",
        "int" | "trunc" => "whole",
        "float" | "num" => "real",
        "str" | "string" => "text",
        "clamp" | "limit" => "bind",
        "lerp" => "mix",
        "serialopen" => "uartopen",
        "serialput" => "uartput",
        "serialget" => "uartget",
        "serialtext" => "uarttext",
        "i2cinit" | "i2cnew" => "wire",
        "i2cwrite" => "tell",
        "i2cread" => "fetch",
        "i2craw" => "hear",
        "i2cping" => "ping",
        "i2cscan" => "sniff",
        "spiinit" => "spinew",
        "spisend" => "spixfer",
        "pixinit" => "neoset",
        "pixset" => "neopaint",
        "pixshow" => "neoshow",
        "pixclear" => "neoclear",
        "pixbright" => "neobright",
        _ => return None,
    })
}

fn is_shortcut_fn(name: &str) -> bool {
    matches!(name, "on" | "off" | "neo" | "neooff" | "rgboff" | "blinkled")
}

impl Compiler {
    fn err<T>(&self, sp: Sp, msg: impl Into<String>) -> Result<T, Diag> {
        Err(Diag::new(None, sp.line, sp.col, msg))
    }

    fn intern(&mut self, text: &str) -> Result<StrRef, Diag> {
        let bytes = text.as_bytes();
        if let Some(pos) = self.find_bytes(bytes) {
            return Ok(StrRef { off: pos as u16, len: bytes.len() as u16 });
        }
        if self.data.len() + bytes.len() > STR_STATIC_MAX {
            return Err(Diag::new(None, 0, 0, format!("text data exceeds {STR_STATIC_MAX} bytes; shorten strings or use fewer literals")));
        }
        let off = self.data.len();
        self.data.extend_from_slice(bytes);
        Ok(StrRef { off: off as u16, len: bytes.len() as u16 })
    }

    fn find_bytes(&self, bytes: &[u8]) -> Option<usize> {
        if bytes.is_empty() {
            return Some(0);
        }
        self.data.windows(bytes.len()).position(|w| w == bytes)
    }

    fn load_name(&self, ctx: &mut FnCtx, name: &str, sp: Sp) -> Result<(), Diag> {
        if let Some(slot) = ctx.lookup_local(name) {
            ctx.emit_op(Opcode::LoadLocal);
            ctx.emit_u8(slot);
        } else if let Some(slot) = self.globals.get(name) {
            ctx.emit_op(Opcode::LoadGlobal);
            ctx.emit_u8(*slot);
        } else if let Some(v) = constant_value(name) {
            ctx.emit_push_num(v);
        } else if self.callable.contains_key(name)
            || builtin_by_name(name).is_some()
            || builtin_alias(name).is_some()
            || is_shortcut_fn(name)
        {
            return self.err(sp, format!("function '{name}' must be called with ( )"));
        } else {
            return self.err(sp, format!("unknown name '{name}' (declare it with hold {name} = ...)"));
        }
        Ok(())
    }

    fn store_name(&mut self, ctx: &mut FnCtx, name: &str, sp: Sp) -> Result<(), Diag> {
        if let Some(slot) = ctx.lookup_local(name) {
            ctx.emit_op(Opcode::StoreLocal);
            ctx.emit_u8(slot);
        } else if let Some(slot) = self.globals.get(name) {
            ctx.emit_op(Opcode::StoreGlobal);
            ctx.emit_u8(*slot);
        } else {
            return self.err(sp, format!("cannot assign '{name}': declare it first with hold {name} = ..."));
        }
        Ok(())
    }

    fn compile_expr(&mut self, ctx: &mut FnCtx, expr: &Expr) -> Result<(), Diag> {
        let sp = expr.sp;
        match &expr.kind {
            ExprKind::Num(n) => ctx.emit_push_num(*n),
            ExprKind::Str(s) => {
                let sr = self.intern(s)?;
                ctx.emit_op(Opcode::PushStr);
                ctx.emit_u16(sr.off);
                ctx.emit_u16(sr.len);
            }
            ExprKind::Var(name) => self.load_name(ctx, name, sp)?,
            ExprKind::Unary { op, expr } => {
                self.compile_expr(ctx, expr)?;
                ctx.emit_op(match op {
                    UnOp::Neg => Opcode::Neg,
                    UnOp::Not => Opcode::Not,
                    UnOp::BitNot => Opcode::BitNot,
                });
            }
            ExprKind::Binary { op, left, right } => match op {
                BinOp::And => {
                    self.compile_expr(ctx, left)?;
                    let j1 = ctx.emit_jump(Opcode::JumpIfFalse);
                    self.compile_expr(ctx, right)?;
                    let j2 = ctx.emit_jump(Opcode::JumpIfFalse);
                    ctx.emit_push_num(1.0);
                    let j3 = ctx.emit_jump(Opcode::Jump);
                    let false_at = ctx.here();
                    ctx.patch_u32(j1, false_at);
                    ctx.patch_u32(j2, false_at);
                    ctx.emit_push_num(0.0);
                    let end = ctx.here();
                    ctx.patch_u32(j3, end);
                }
                BinOp::Or => {
                    self.compile_expr(ctx, left)?;
                    let j1 = ctx.emit_jump(Opcode::JumpIfFalse);
                    ctx.emit_push_num(1.0);
                    let jend1 = ctx.emit_jump(Opcode::Jump);
                    let check_right = ctx.here();
                    ctx.patch_u32(j1, check_right);
                    self.compile_expr(ctx, right)?;
                    let j2 = ctx.emit_jump(Opcode::JumpIfFalse);
                    ctx.emit_push_num(1.0);
                    let jend2 = ctx.emit_jump(Opcode::Jump);
                    let false_at = ctx.here();
                    ctx.patch_u32(j2, false_at);
                    ctx.emit_push_num(0.0);
                    let end = ctx.here();
                    ctx.patch_u32(jend1, end);
                    ctx.patch_u32(jend2, end);
                }
                _ => {
                    self.compile_expr(ctx, left)?;
                    self.compile_expr(ctx, right)?;
                    ctx.emit_op(bin_opcode(*op));
                }
            },
            ExprKind::List(items) => {
                if items.len() > MAX_LIST_LEN {
                    return self.err(sp, format!("list literal has more than {MAX_LIST_LEN} items"));
                }
                for item in items {
                    self.compile_expr(ctx, item)?;
                }
                ctx.emit_op(Opcode::MakeList);
                ctx.emit_u8(items.len() as u8);
            }
            ExprKind::Index { base, index } => {
                self.compile_expr(ctx, base)?;
                self.compile_expr(ctx, index)?;
                ctx.emit_op(Opcode::Index);
            }
            ExprKind::Call { name, args } => {
                // Very easy zero-budget shortcuts that compile straight to native calls.
                if name == "on" || name == "off" {
                    if args.len() != 1 {
                        return self.err(sp, format!("'{name}' needs 1 argument (pin)"));
                    }
                    self.compile_expr(ctx, &args[0])?;
                    ctx.emit_push_num(if name == "on" { 1.0 } else { 0.0 });
                    ctx.emit_op(Opcode::Native);
                    ctx.emit_u8(NativeId::Lume as u8);
                    ctx.emit_u8(2);
                    return Ok(());
                }
                if name == "rgboff" {
                    if !args.is_empty() {
                        return self.err(sp, "'rgboff' takes no arguments".to_string());
                    }
                    ctx.emit_push_num(0.0);
                    ctx.emit_push_num(0.0);
                    ctx.emit_push_num(0.0);
                    ctx.emit_op(Opcode::Native);
                    ctx.emit_u8(NativeId::Tint as u8);
                    ctx.emit_u8(3);
                    return Ok(());
                }
                if name == "neo" {
                    if args.len() != 3 {
                        return self.err(sp, format!("'neo' needs 3 arguments (r, g, b), got {}", args.len()));
                    }
                    ctx.emit_push_num(12.0);
                    ctx.emit_push_num(1.0);
                    ctx.emit_op(Opcode::Native);
                    ctx.emit_u8(NativeId::Neoset as u8);
                    ctx.emit_u8(2);
                    ctx.emit_op(Opcode::Pop);
                    ctx.emit_push_num(12.0);
                    ctx.emit_push_num(0.0);
                    for a in args {
                        self.compile_expr(ctx, a)?;
                    }
                    ctx.emit_op(Opcode::Native);
                    ctx.emit_u8(NativeId::Neopaint as u8);
                    ctx.emit_u8(5);
                    ctx.emit_op(Opcode::Pop);
                    ctx.emit_push_num(12.0);
                    ctx.emit_op(Opcode::Native);
                    ctx.emit_u8(NativeId::Neoshow as u8);
                    ctx.emit_u8(1);
                    return Ok(());
                }
                if name == "neooff" {
                    if !args.is_empty() {
                        return self.err(sp, "'neooff' takes no arguments".to_string());
                    }
                    ctx.emit_push_num(12.0);
                    ctx.emit_push_num(1.0);
                    ctx.emit_op(Opcode::Native);
                    ctx.emit_u8(NativeId::Neoset as u8);
                    ctx.emit_u8(2);
                    ctx.emit_op(Opcode::Pop);
                    ctx.emit_push_num(12.0);
                    ctx.emit_op(Opcode::Native);
                    ctx.emit_u8(NativeId::Neoclear as u8);
                    ctx.emit_u8(1);
                    return Ok(());
                }
                if name == "blinkled" {
                    if args.len() != 3 {
                        return self.err(sp, format!("'blinkled' needs 3 arguments (times, on_ms, off_ms), got {}", args.len()));
                    }
                    ctx.emit_push_num(25.0);
                    for a in args {
                        self.compile_expr(ctx, a)?;
                    }
                    ctx.emit_op(Opcode::Native);
                    ctx.emit_u8(NativeId::Blink as u8);
                    ctx.emit_u8(4);
                    return Ok(());
                }
                if let Some((idx, arity)) = self.callable.get(name).copied() {
                    if args.len() != arity as usize {
                        return self.err(
                            sp,
                            format!("'{name}' needs {arity} argument(s), got {}", args.len()),
                        );
                    }
                    for a in args {
                        self.compile_expr(ctx, a)?;
                    }
                    ctx.emit_op(Opcode::Call);
                    ctx.emit_u16(idx);
                    ctx.emit_u8(args.len() as u8);
                } else if let Some(b) = builtin_by_name(name).or_else(|| builtin_alias(name).and_then(builtin_by_name)) {
                    if args.len() < b.min as usize || args.len() > b.max as usize {
                        let need = if b.min == b.max {
                            format!("{}", b.min)
                        } else {
                            format!("{}..{}", b.min, b.max)
                        };
                        return self.err(
                            sp,
                            format!("'{}' needs {need} argument(s), got {}", name, args.len()),
                        );
                    }
                    for a in args {
                        self.compile_expr(ctx, a)?;
                    }
                    ctx.emit_op(Opcode::Native);
                    ctx.emit_u8(b.id as u8);
                    ctx.emit_u8(args.len() as u8);
                } else {
                    return self.err(sp, format!("unknown function '{name}'"));
                }
            }
        }
        Ok(())
    }

    fn compile_block(&mut self, ctx: &mut FnCtx, stmts: &[Stmt], is_craft: bool) -> Result<(), Diag> {
        ctx.push_scope();
        let r = self.compile_stmts(ctx, stmts, is_craft);
        ctx.pop_scope();
        r
    }

    fn compile_stmts(&mut self, ctx: &mut FnCtx, stmts: &[Stmt], is_craft: bool) -> Result<(), Diag> {
        for stmt in stmts {
            ctx.emit_op(Opcode::Line);
            ctx.emit_u32(stmt.sp.line);
            self.compile_stmt(ctx, stmt, is_craft)?;
        }
        Ok(())
    }

    fn compile_stmt(&mut self, ctx: &mut FnCtx, stmt: &Stmt, is_craft: bool) -> Result<(), Diag> {
        let sp = stmt.sp;
        match &stmt.kind {
            StmtKind::Hold { name, init } => {
                if let Some(e) = init {
                    self.compile_expr(ctx, e)?;
                } else {
                    ctx.emit_push_num(0.0);
                }
                let slot = ctx.declare(name, sp)?;
                ctx.emit_op(Opcode::StoreLocal);
                ctx.emit_u8(slot);
            }
            StmtKind::Assign { name, op, value } => {
                if let Some(bop) = assign_op_bin(*op) {
                    self.load_name(ctx, name, sp)?;
                    self.compile_expr(ctx, value)?;
                    ctx.emit_op(bin_opcode(bop));
                } else {
                    self.compile_expr(ctx, value)?;
                }
                self.store_name(ctx, name, sp)?;
            }
            StmtKind::Expr(expr) => {
                self.compile_expr(ctx, expr)?;
                ctx.emit_op(Opcode::Pop);
            }
            StmtKind::When { cond, then_body, elifs, else_body } => {
                let mut end_jumps = Vec::new();
                self.compile_expr(ctx, cond)?;
                let mut false_jump = ctx.emit_jump(Opcode::JumpIfFalse);
                self.compile_block(ctx, then_body, is_craft)?;
                let has_more = !elifs.is_empty() || else_body.is_some();
                if has_more {
                    end_jumps.push(ctx.emit_jump(Opcode::Jump));
                }
                let mut next = ctx.here();
                ctx.patch_u32(false_jump, next);
                for (ec, eb, _) in elifs {
                    self.compile_expr(ctx, ec)?;
                    false_jump = ctx.emit_jump(Opcode::JumpIfFalse);
                    self.compile_block(ctx, eb, is_craft)?;
                    end_jumps.push(ctx.emit_jump(Opcode::Jump));
                    next = ctx.here();
                    ctx.patch_u32(false_jump, next);
                }
                if let Some(eb) = else_body {
                    self.compile_block(ctx, eb, is_craft)?;
                }
                let end = ctx.here();
                for j in end_jumps {
                    ctx.patch_u32(j, end);
                }
            }
            StmtKind::Ring { count, var, body } => {
                let temp = ctx.hidden_slot(sp)?;
                self.compile_expr(ctx, count)?;
                ctx.emit_op(Opcode::StoreLocal);
                ctx.emit_u8(temp);
                ctx.push_scope();
                let var_slot = if let Some(v) = var {
                    let slot = ctx.declare(v, sp)?;
                    ctx.emit_push_num(0.0);
                    ctx.emit_op(Opcode::StoreLocal);
                    ctx.emit_u8(slot);
                    Some(slot)
                } else {
                    None
                };
                let loop_start = ctx.here();
                ctx.emit_op(Opcode::LoadLocal);
                ctx.emit_u8(temp);
                ctx.emit_push_num(0.0);
                // Continue while the remaining count is greater than zero.
                ctx.emit_op(Opcode::Gt);
                let exit_jump = ctx.emit_jump(Opcode::JumpIfFalse);
                ctx.loops.push(LoopCtx {
                    break_patches: Vec::new(),
                    continue_patches: Vec::new(),
                    continue_target: None,
                });
                self.compile_stmts(ctx, body, is_craft)?;
                let lctx = ctx.loops.pop().unwrap();
                let step = ctx.here();
                for j in lctx.continue_patches {
                    ctx.patch_u32(j, step);
                }
                if let Some(slot) = var_slot {
                    ctx.emit_op(Opcode::LoadLocal);
                    ctx.emit_u8(slot);
                    ctx.emit_push_num(1.0);
                    ctx.emit_op(Opcode::Add);
                    ctx.emit_op(Opcode::StoreLocal);
                    ctx.emit_u8(slot);
                }
                ctx.emit_op(Opcode::LoadLocal);
                ctx.emit_u8(temp);
                ctx.emit_push_num(1.0);
                ctx.emit_op(Opcode::Sub);
                ctx.emit_op(Opcode::StoreLocal);
                ctx.emit_u8(temp);
                ctx.emit_jump_to(Opcode::Jump, loop_start);
                let end = ctx.here();
                ctx.patch_u32(exit_jump, end);
                for j in lctx.break_patches {
                    ctx.patch_u32(j, end);
                }
                ctx.pop_scope();
                let _ = lctx.continue_target;
            }
            StmtKind::During { cond, body } => {
                let loop_start = ctx.here();
                self.compile_expr(ctx, cond)?;
                let exit_jump = ctx.emit_jump(Opcode::JumpIfFalse);
                ctx.loops.push(LoopCtx {
                    break_patches: Vec::new(),
                    continue_patches: Vec::new(),
                    continue_target: Some(loop_start),
                });
                self.compile_block(ctx, body, is_craft)?;
                ctx.emit_jump_to(Opcode::Jump, loop_start);
                let lctx = ctx.loops.pop().unwrap();
                let end = ctx.here();
                ctx.patch_u32(exit_jump, end);
                for j in lctx.break_patches {
                    ctx.patch_u32(j, end);
                }
                for j in lctx.continue_patches {
                    ctx.patch_u32(j, loop_start);
                }
            }
            StmtKind::Halt => {
                if ctx.loops.is_empty() {
                    return self.err(sp, "halt is only valid inside ring or during");
                }
                let pos = ctx.code.len() + 1;
                ctx.emit_jump(Opcode::Jump);
                ctx.loops.last_mut().unwrap().break_patches.push(pos);
            }
            StmtKind::Skip => {
                let Some(lctx) = ctx.loops.last() else {
                    return self.err(sp, "skip is only valid inside ring or during");
                };
                match lctx.continue_target {
                    Some(target) => ctx.emit_jump_to(Opcode::Jump, target),
                    None => {
                        let pos = ctx.code.len() + 1;
                        ctx.emit_jump(Opcode::Jump);
                        ctx.loops.last_mut().unwrap().continue_patches.push(pos);
                    }
                }
            }
            StmtKind::Give(value) => {
                if !is_craft {
                    return self.err(sp, "give is only valid inside a craft; State and Pool return automatically");
                }
                if let Some(e) = value {
                    self.compile_expr(ctx, e)?;
                } else {
                    ctx.emit_op(Opcode::PushUnit);
                }
                ctx.emit_op(Opcode::Return);
            }
        }
        Ok(())
    }
}

/// Jump targets are emitted relative to each function buffer. Add the final
/// function code offset so every jump operand is an absolute code address.
fn relocate_code(src: &[u8], base: u32) -> Result<Vec<u8>, &'static str> {
    let mut out = src.to_vec();
    let mut ip = 0usize;
    while ip < out.len() {
        let op = out[ip];
        ip += 1;
        let operand_len = match op {
            1 => 4,  // PushNum
            2 => 4,  // PushStr
            6 | 7 | 8 | 9 | 34 => 1,
            29 | 30 => 4, // Jump, JumpIfFalse
            31 => 3, // Call
            32 => 2, // Native
            33 => 0, // Return
            36 => 4, // Line
            _ => 0,
        };
        if ip + operand_len > out.len() {
            return Err("truncated instruction while laying out code");
        }
        if op == 29 || op == 30 {
            let target = u32::from_le_bytes([out[ip], out[ip + 1], out[ip + 2], out[ip + 3]]);
            let shifted = target.checked_add(base).ok_or("jump target overflow")?;
            out[ip..ip + 4].copy_from_slice(&shifted.to_le_bytes());
        }
        ip += operand_len;
    }
    Ok(out)
}

fn compile_flat(flat: Flat) -> Result<Compiled, Diag> {
    let api_functions = BUILTINS.len() + builtin_fog_craft_count();
    let program_crafts = flat.crafts.len();
    let entries = usize::from(flat.state.is_some()) + usize::from(flat.pool.is_some());
    let total_functions = api_functions + program_crafts + entries;
    if flat.state.is_none() && flat.pool.is_none() {
        return Err(Diag::new(None, 0, 0, "program needs a State { } block, a Pool { } block, or both"));
    }
    if total_functions > FUNC_BUDGET {
        return Err(Diag::new(
            None,
            0,
            0,
            format!("function budget exceeded: {total_functions} > {FUNC_BUDGET} (built-ins + Fog helpers + crafts + State/Pool)"),
        ));
    }
    if flat.crafts.len() + 3 > MAX_FUNCS {
        return Err(Diag::new(None, 0, 0, format!("too many crafted functions (max {})", MAX_FUNCS - 3)));
    }

    // Function table: init(0), crafts, State, Pool.
    let mut funcs: Vec<FnBuild> = Vec::new();
    funcs.push(FnBuild {
        name: "<init>".to_string(),
        arity: 0,
        nlocals: 0,
        kind: FnKind::Init,
        code: Vec::new(),
    });
    let mut callable: HashMap<String, (u16, u8)> = HashMap::new();
    for (name, params, _, sp) in &flat.crafts {
        if builtin_by_name(name).is_some() {
            return Err(Diag::new(None, sp.line, sp.col, format!("craft name '{name}' is already a built-in function")));
        }
        if callable.contains_key(name) {
            return Err(Diag::new(None, sp.line, sp.col, format!("function '{name}' is defined more than once")));
        }
        if params.len() > MAX_LOCALS {
            return Err(Diag::new(None, sp.line, sp.col, format!("craft '{name}' has more than {MAX_LOCALS} parameters")));
        }
        let idx = funcs.len() as u16;
        callable.insert(name.clone(), (idx, params.len() as u8));
        funcs.push(FnBuild {
            name: name.clone(),
            arity: params.len() as u8,
            nlocals: 0,
            kind: FnKind::Craft,
            code: Vec::new(),
        });
    }
    let state_idx = flat.state.as_ref().map(|_| {
        let idx = funcs.len() as u16;
        funcs.push(FnBuild {
            name: "State".to_string(),
            arity: 0,
            nlocals: 0,
            kind: FnKind::State,
            code: Vec::new(),
        });
        idx
    });
    let pool_idx = flat.pool.as_ref().map(|_| {
        let idx = funcs.len() as u16;
        funcs.push(FnBuild {
            name: "Pool".to_string(),
            arity: 0,
            nlocals: 0,
            kind: FnKind::Pool,
            code: Vec::new(),
        });
        idx
    });

    // Globals.
    let mut globals = HashMap::new();
    for (i, (name, _, sp)) in flat.globals.iter().enumerate() {
        if globals.contains_key(name) {
            return Err(Diag::new(None, sp.line, sp.col, format!("global '{name}' is declared more than once")));
        }
        if i >= MAX_GLOBALS {
            return Err(Diag::new(None, sp.line, sp.col, format!("too many globals (max {MAX_GLOBALS})")));
        }
        globals.insert(name.clone(), i as u8);
    }

    let mut c = Compiler {
        funcs,
        callable,
        globals,
        data: Vec::new(),
        code: Vec::new(),
    };

    // Compile global initializers into <init>.
    {
        let mut ctx = FnCtx::new();
        for (name, init, _sp) in &flat.globals {
            if let Some(e) = init {
                c.compile_expr(&mut ctx, e)?;
            } else {
                ctx.emit_push_num(0.0);
            }
            let slot = *c.globals.get(name).unwrap();
            ctx.emit_op(Opcode::StoreGlobal);
            ctx.emit_u8(slot);
        }
        ctx.emit_op(Opcode::PushUnit);
        ctx.emit_op(Opcode::Return);
        c.funcs[0].code = ctx.code;
        c.funcs[0].nlocals = ctx.next_local as u8;
    }

    // Compile crafts.
    for (ci, (_name, params, body, _sp)) in flat.crafts.iter().enumerate() {
        let mut ctx = FnCtx::new();
        // Arguments are already copied into locals 0..arity-1 by the VM at Call.
        for p in params {
            let _slot = ctx.declare(p, Sp::default())?;
        }
        c.compile_stmts(&mut ctx, body, true)?;
        ctx.emit_op(Opcode::PushUnit);
        ctx.emit_op(Opcode::Return);
        let fi = 1 + ci;
        c.funcs[fi].nlocals = ctx.next_local as u8;
        c.funcs[fi].code = ctx.code;
    }

    // Compile State and Pool.
    for (body_opt, kind_idx, is_craft) in [(&flat.state, state_idx, false), (&flat.pool, pool_idx, false)] {
        if let (Some((body, _sp)), Some(idx)) = (body_opt, kind_idx) {
            let mut ctx = FnCtx::new();
            c.compile_stmts(&mut ctx, body, is_craft)?;
            ctx.emit_op(Opcode::PushUnit);
            ctx.emit_op(Opcode::Return);
            c.funcs[idx as usize].nlocals = ctx.next_local as u8;
            c.funcs[idx as usize].code = ctx.code;
        }
    }

    // Intern function names and lay out code.
    let mut metas: Vec<(StrRef, u8, u8, u32, u32)> = Vec::with_capacity(c.funcs.len());
    let mut code_off = 0u32;
    let func_names: Vec<String> = c.funcs.iter().map(|f| f.name.clone()).collect();
    let func_shapes: Vec<(u8, u8)> = c.funcs.iter().map(|f| (f.arity, f.nlocals)).collect();
    let func_lens: Vec<u32> = c.funcs.iter().map(|f| f.code.len() as u32).collect();
    for i in 0..c.funcs.len() {
        let nr = c.intern(&func_names[i])?;
        let len = func_lens[i];
        metas.push((nr, func_shapes[i].0, func_shapes[i].1, code_off, len));
        let relocated = relocate_code(&c.funcs[i].code, code_off)
            .map_err(|e| Diag::new(None, 0, 0, e))?;
        c.code.extend_from_slice(&relocated);
        code_off = code_off
            .checked_add(len)
            .ok_or_else(|| Diag::new(None, 0, 0, "compiled program code size overflow"))?;
    }
    if c.code.len() > 0x00FF_FFFF {
        return Err(Diag::new(None, 0, 0, "compiled program is too large"));
    }
    // Re-check data size after function names were added.
    if c.data.len() > STR_STATIC_MAX {
        return Err(Diag::new(None, 0, 0, format!("text data exceeds {STR_STATIC_MAX} bytes including function names")));
    }

    let n_funcs = c.funcs.len() as u16;
    let mut module = Vec::new();
    module.extend_from_slice(MAGIC);
    module.extend_from_slice(&VERSION.to_le_bytes());
    module.extend_from_slice(&n_funcs.to_le_bytes());
    module.extend_from_slice(&0u16.to_le_bytes()); // init_idx
    module.extend_from_slice(&state_idx.unwrap_or(0xFFFF).to_le_bytes());
    module.extend_from_slice(&pool_idx.unwrap_or(0xFFFF).to_le_bytes());
    module.extend_from_slice(&(flat.globals.len() as u16).to_le_bytes());
    module.extend_from_slice(&(c.code.len() as u32).to_le_bytes());
    module.extend_from_slice(&(c.data.len() as u32).to_le_bytes());
    debug_assert_eq!(module.len(), HEADER_LEN);
    for (name, arity, nlocals, off, len) in &metas {
        module.extend_from_slice(&name.off.to_le_bytes());
        module.extend_from_slice(&name.len.to_le_bytes());
        module.push(*arity);
        module.push(*nlocals);
        module.extend_from_slice(&0u16.to_le_bytes());
        module.extend_from_slice(&off.to_le_bytes());
        module.extend_from_slice(&len.to_le_bytes());
    }
    debug_assert_eq!(module.len(), HEADER_LEN + metas.len() * FUNC_ENTRY_LEN);
    module.extend_from_slice(&c.code);
    module.extend_from_slice(&c.data);

    let stats = CompileStats {
        api_functions,
        fog_functions_used: flat.fog_crafts,
        program_crafts: flat.crafts.len().saturating_sub(flat.fog_crafts),
        entries,
        total_functions,
        budget: FUNC_BUDGET,
        globals: flat.globals.len(),
        vm_functions: c.funcs.len(),
        code_bytes: c.code.len(),
        data_bytes: c.data.len(),
    };
    let craft_names: Vec<String> = flat.crafts.iter().map(|(n, _, _, _)| n.clone()).collect();
    let has_state = flat.state.is_some();
    let has_pool = flat.pool.is_some();
    Ok(Compiled {
        module,
        stats,
        craft_names,
        has_state,
        has_pool,
        uses: flat.uses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn base() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn compiles_minimal_program() {
        let src = "State { knot(D0, drive) }\nPool { flip(D0) rest(500ms) }\n";
        let out = compile_source(src, Some("test.s6"), &base(), &[]).unwrap();
        assert_eq!(out.stats.api_functions, 69);
        assert_eq!(out.stats.program_crafts, 0);
        assert_eq!(out.stats.total_functions, 71);
        assert!(Module::parse(&out.module).is_ok());
    }

    #[test]
    fn reports_unknown_function_with_line() {
        let src = "State { nope(1) }\nPool { rest(1) }\n";
        let err = compile_source(src, Some("test.s6"), &base(), &[]).unwrap_err();
        assert!(err[0].to_string().contains("unknown function 'nope'"));
        assert_eq!(err[0].line, 1);
    }

    #[test]
    fn checks_argument_count() {
        let src = "State { knot(D0) }\nPool { rest(1) }\n";
        let err = compile_source(src, Some("test.s6"), &base(), &[]).unwrap_err();
        assert!(err[0].msg.contains("needs 2"));
    }

    #[test]
    fn rejects_break_outside_loop() {
        let src = "State { }\nPool { halt }\n";
        let err = compile_source(src, Some("test.s6"), &base(), &[]).unwrap_err();
        assert!(err[0].msg.contains("halt is only valid"));
    }

    #[test]
    fn loads_builtin_halo_fog() {
        let src = "use Halo\nState { neoset(NEOPIX, 1) }\nPool { halo(NEOPIX, 1, 0) neoshow(NEOPIX) }\n";
        let out = compile_source(src, Some("test.s6"), &base(), &[]).unwrap();
        assert_eq!(out.stats.fog_functions_used, 1);
        assert_eq!(out.stats.program_crafts, 0);
        assert!(out.craft_names.contains(&"halo".to_string()));
    }

    #[test]
    fn loads_builtin_npxlm_fog() {
        let src = "use Npxlm\nState { pxlcolor(\"red\") pwmcolor(\"blue\") }\nPool { rest(100) }\n";
        let out = compile_source(src, Some("test.s6"), &base(), &[]).unwrap();
        assert_eq!(out.stats.fog_functions_used, 12);
        assert_eq!(out.stats.program_crafts, 0);
        assert_eq!(out.stats.total_functions, 83);
        for name in ["pxlcolor", "pxlwrite", "pxlrgb", "pwmcolor", "pwmwrite", "pwmrgb"] {
            assert!(out.craft_names.contains(&name.to_string()), "{name}");
        }
        assert!(Module::parse(&out.module).is_ok());
    }

    #[test]
    fn loads_builtin_thermo_and_servo_fogs() {
        let src = "use Thermo\nuse Servo\nState { begin() attach(D10) turn(D10, 45) }\nPool { hold c = readtempc() steer(D10, 120) detach(D10) rest(100) }\n";
        let out = compile_source(src, Some("servo_thermo.s6"), &base(), &[]).unwrap();
        assert_eq!(out.stats.fog_functions_used, 7);
        assert_eq!(out.stats.program_crafts, 0);
        assert_eq!(out.stats.total_functions, 78);
        let mut board = crate::MockBoard::new(true);
        board.add_i2c_device(0x18);
        board.set_reg(0x18, 0x05, 0x01);
        board.set_reg(0x18, 0x06, 0x98);
        let mut vm = Vm::new(&out.module).unwrap();
        vm.run(&mut board, vm.init_idx, &[]).unwrap();
        vm.run(&mut board, vm.state_idx.unwrap(), &[]).unwrap();
        assert_eq!(board.servo_snapshot(), vec![(3, 45.0)]);
        vm.run(&mut board, vm.pool_idx.unwrap(), &[]).unwrap();
        assert!(board.servo_snapshot().is_empty());
        let log = board.take_output();
        assert!(log.contains("servo D10/MOSI 45°") && log.contains("servo D10/MOSI 120°") && log.contains("servooff D10/MOSI"), "{log}");
    }

    #[test]
    fn easy_aliases_and_shortcuts_compile_and_run() {
        let src = r#"
Setup {
  println("easy ok", len([1, 2, 3]), clamp(200, 0, 100))
  rgb(20, 40, 60)
  neo(255, 80, 0)
  blinkled(2, 10, 10)
  hold v = adc(D0)
  hold t = temp()
  println(mv(D0), int(t), v, millis(), micros())
  rgboff()
  neooff()
}
Pool {
  rest(50ms)
}
"#;
        let out = compile_source(src, Some("easy_ext.s6"), &base(), &[]).unwrap();
        assert_eq!(out.stats.api_functions, 69);
        assert_eq!(out.stats.total_functions, 71);
        let mut board = crate::MockBoard::new(true);
        board.set_adc(26, 2048.0);
        let mut vm = Vm::new(&out.module).unwrap();
        vm.run(&mut board, vm.init_idx, &[]).unwrap();
        if let Some(s) = vm.state_idx {
            vm.run(&mut board, s, &[]).unwrap();
        }
        assert_eq!(board.onboard_neo_snapshot(), [0, 0, 0]);
        assert_eq!(board.rgb_snapshot(), [0.0, 0.0, 0.0]);
        let log = board.take_output();
        assert!(log.contains("easy ok 3 100"), "{log}");
    }
}
