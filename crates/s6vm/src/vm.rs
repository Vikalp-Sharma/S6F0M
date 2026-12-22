//! Bytecode loader and stack VM. No heap, no std, no floating-point libm.

use crate::board::{Board, PinMode};
use crate::spec::*;

pub const HEADER_LEN: usize = 24;
pub const FUNC_ENTRY_LEN: usize = 16;
pub const MAGIC: &[u8; 4] = b"S6F1";
pub const VERSION: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Opcode {
    Nop = 0,
    PushNum = 1,
    PushStr = 2,
    PushUnit = 3,
    Pop = 4,
    Dup = 5,
    LoadLocal = 6,
    StoreLocal = 7,
    LoadGlobal = 8,
    StoreGlobal = 9,
    Add = 10,
    Sub = 11,
    Mul = 12,
    Div = 13,
    Mod = 14,
    Neg = 15,
    Not = 16,
    Eq = 17,
    Ne = 18,
    Lt = 19,
    Le = 20,
    Gt = 21,
    Ge = 22,
    BitAnd = 23,
    BitOr = 24,
    BitXor = 25,
    Shl = 26,
    Shr = 27,
    BitNot = 28,
    Jump = 29,
    JumpIfFalse = 30,
    Call = 31,
    Native = 32,
    Return = 33,
    MakeList = 34,
    Index = 35,
    Line = 36,
}

impl Opcode {
    pub fn from_u8(value: u8) -> Option<Self> {
        Some(match value {
            0 => Opcode::Nop,
            1 => Opcode::PushNum,
            2 => Opcode::PushStr,
            3 => Opcode::PushUnit,
            4 => Opcode::Pop,
            5 => Opcode::Dup,
            6 => Opcode::LoadLocal,
            7 => Opcode::StoreLocal,
            8 => Opcode::LoadGlobal,
            9 => Opcode::StoreGlobal,
            10 => Opcode::Add,
            11 => Opcode::Sub,
            12 => Opcode::Mul,
            13 => Opcode::Div,
            14 => Opcode::Mod,
            15 => Opcode::Neg,
            16 => Opcode::Not,
            17 => Opcode::Eq,
            18 => Opcode::Ne,
            19 => Opcode::Lt,
            20 => Opcode::Le,
            21 => Opcode::Gt,
            22 => Opcode::Ge,
            23 => Opcode::BitAnd,
            24 => Opcode::BitOr,
            25 => Opcode::BitXor,
            26 => Opcode::Shl,
            27 => Opcode::Shr,
            28 => Opcode::BitNot,
            29 => Opcode::Jump,
            30 => Opcode::JumpIfFalse,
            31 => Opcode::Call,
            32 => Opcode::Native,
            33 => Opcode::Return,
            34 => Opcode::MakeList,
            35 => Opcode::Index,
            36 => Opcode::Line,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StrRef {
    pub off: u16,
    pub len: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Unit,
    Num(f32),
    Str(StrRef),
    List(u8),
}

#[derive(Clone, Copy, Debug)]
pub struct FuncMeta {
    pub name: StrRef,
    pub arity: u8,
    pub nlocals: u8,
    pub code_off: u32,
    pub code_len: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct S6Error {
    pub msg: &'static str,
    pub line: u32,
    pub func: u16,
}

/// Parsed view of a compiled S6F0M module.
pub struct Module<'a> {
    pub funcs: [FuncMeta; MAX_FUNCS],
    pub n_funcs: usize,
    pub init_idx: u16,
    pub state_idx: Option<u16>,
    pub pool_idx: Option<u16>,
    pub n_globals: u16,
    pub code: &'a [u8],
    pub data: &'a [u8],
}

fn rd_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let lo = *bytes.get(at)? as u16;
    let hi = *bytes.get(at + 1)? as u16;
    Some(lo | (hi << 8))
}

fn rd_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let mut v = 0u32;
    let mut i = 0;
    while i < 4 {
        v |= (*bytes.get(at + i)? as u32) << (i * 8);
        i += 1;
    }
    Some(v)
}

impl<'a> Module<'a> {
    pub fn parse(module: &'a [u8]) -> Result<Self, &'static str> {
        if module.len() < HEADER_LEN || &module[0..4] != MAGIC {
            return Err("not an S6F0M bytecode module (bad magic)");
        }
        if rd_u16(module, 4) != Some(VERSION) {
            return Err("unsupported S6F0M bytecode version");
        }
        let n_funcs = rd_u16(module, 6).ok_or("truncated header")? as usize;
        let init_idx = rd_u16(module, 8).ok_or("truncated header")?;
        let state_raw = rd_u16(module, 10).ok_or("truncated header")?;
        let pool_raw = rd_u16(module, 12).ok_or("truncated header")?;
        let n_globals = rd_u16(module, 14).ok_or("truncated header")?;
        let code_len = rd_u32(module, 16).ok_or("truncated header")? as usize;
        let data_len = rd_u32(module, 20).ok_or("truncated header")? as usize;
        if n_funcs == 0 || n_funcs > MAX_FUNCS {
            return Err("invalid function count");
        }
        if n_globals as usize > MAX_GLOBALS {
            return Err("too many globals");
        }
        if data_len > STR_STATIC_MAX {
            return Err("string data exceeds the runtime string area");
        }
        if code_len == 0 || code_len > 0x0100_0000 {
            return Err("invalid code size");
        }
        let table_end = HEADER_LEN
            .checked_add(n_funcs.checked_mul(FUNC_ENTRY_LEN).ok_or("bad table size")?)
            .ok_or("bad table size")?;
        let code_start = table_end;
        let data_start = code_start.checked_add(code_len).ok_or("bad code size")?;
        let end = data_start.checked_add(data_len).ok_or("bad data size")?;
        if end > module.len() {
            return Err("truncated bytecode module");
        }
        let code = &module[code_start..data_start];
        let data = &module[data_start..end];
        let mut funcs = [FuncMeta {
            name: StrRef { off: 0, len: 0 },
            arity: 0,
            nlocals: 0,
            code_off: 0,
            code_len: 0,
        }; MAX_FUNCS];
        let mut i = 0;
        while i < n_funcs {
            let at = HEADER_LEN + i * FUNC_ENTRY_LEN;
            let off = rd_u16(module, at).ok_or("truncated function table")?;
            let len = rd_u16(module, at + 2).ok_or("truncated function table")?;
            let arity = *module.get(at + 4).ok_or("truncated function table")?;
            let nlocals = *module.get(at + 5).ok_or("truncated function table")?;
            let code_off = rd_u32(module, at + 8).ok_or("truncated function table")?;
            let fn_len = rd_u32(module, at + 12).ok_or("truncated function table")?;
            if arity > nlocals || nlocals as usize > MAX_LOCALS {
                return Err("invalid function locals or arity");
            }
            let nend = (off as usize).checked_add(len as usize).ok_or("function name outside string data")?;
            if off as usize > data.len() || nend > data.len() {
                return Err("function name outside string data");
            }
            let cend = (code_off as usize).checked_add(fn_len as usize).ok_or("function body outside code area")?;
            if code_off as usize >= code.len() || cend > code.len() {
                return Err("function body outside code area");
            }
            funcs[i] = FuncMeta {
                name: StrRef { off, len },
                arity,
                nlocals,
                code_off,
                code_len: fn_len,
            };
            i += 1;
        }
        let n = n_funcs as u16;
        if init_idx >= n {
            return Err("invalid init function index");
        }
        let state_idx = if state_raw == 0xFFFF {
            None
        } else if state_raw < n {
            Some(state_raw)
        } else {
            return Err("invalid State function index");
        };
        let pool_idx = if pool_raw == 0xFFFF {
            None
        } else if pool_raw < n {
            Some(pool_raw)
        } else {
            return Err("invalid Pool function index");
        };
        Ok(Module {
            funcs,
            n_funcs,
            init_idx,
            state_idx,
            pool_idx,
            n_globals,
            code,
            data,
        })
    }
}

#[derive(Clone, Copy)]
struct Frame {
    func: u16,
    ip: usize,
    base: usize,
}

pub struct Vm<'a> {
    code: &'a [u8],
    funcs: [FuncMeta; MAX_FUNCS],
    n_funcs: usize,
    pub init_idx: u16,
    pub state_idx: Option<u16>,
    pub pool_idx: Option<u16>,
    n_globals: usize,

    stack: [Value; MAX_STACK],
    sp: usize,
    locals: [Value; MAX_LOCAL_STACK],
    lp: usize,
    globals: [Value; MAX_GLOBALS],
    frames: [Frame; MAX_FRAMES],
    fp: usize,

    lists: [[f32; MAX_LIST_LEN]; MAX_LISTS],
    list_lens: [u8; MAX_LISTS],
    next_list: u8,

    str_buf: [u8; STR_BUF],
    static_len: u16,
    scratch_next: u8,

    rng: u32,
    line: u32,
}

impl<'a> Vm<'a> {
    pub fn new(module: &'a [u8]) -> Result<Self, &'static str> {
        let parsed = Module::parse(module)?;
        let mut str_buf = [0u8; STR_BUF];
        let n = parsed.data.len();
        str_buf[..n].copy_from_slice(parsed.data);
        Ok(Vm {
            code: parsed.code,
            funcs: parsed.funcs,
            n_funcs: parsed.n_funcs,
            init_idx: parsed.init_idx,
            state_idx: parsed.state_idx,
            pool_idx: parsed.pool_idx,
            n_globals: parsed.n_globals as usize,
            stack: [Value::Unit; MAX_STACK],
            sp: 0,
            locals: [Value::Unit; MAX_LOCAL_STACK],
            lp: 0,
            globals: [Value::Unit; MAX_GLOBALS],
            frames: [Frame {
                func: 0,
                ip: 0,
                base: 0,
            }; MAX_FRAMES],
            fp: 0,
            lists: [[0.0; MAX_LIST_LEN]; MAX_LISTS],
            list_lens: [0; MAX_LISTS],
            next_list: 0,
            str_buf,
            static_len: n as u16,
            scratch_next: 0,
            rng: 0x9E37_79B9,
            line: 0,
        })
    }

    pub fn func_name(&self, idx: u16) -> &str {
        match self.funcs.get(idx as usize) {
            Some(meta) => {
                let start = meta.name.off as usize;
                let end = start + meta.name.len as usize;
                match self.str_buf.get(start..end) {
                    Some(bytes) => core::str::from_utf8(bytes).unwrap_or("?"),
                    None => "?",
                }
            }
            None => "?",
        }
    }

    pub fn n_funcs(&self) -> usize {
        self.n_funcs
    }

    pub fn n_globals(&self) -> usize {
        self.n_globals
    }

    pub fn func_meta(&self, idx: usize) -> Option<FuncMeta> {
        self.funcs.get(idx).copied()
    }

    fn fail(&self, msg: &'static str) -> S6Error {
        let func = if self.fp > 0 {
            self.frames[self.fp - 1].func
        } else {
            0
        };
        S6Error {
            msg,
            line: self.line,
            func,
        }
    }

    fn push(&mut self, value: Value) -> Result<(), S6Error> {
        if self.sp >= MAX_STACK {
            return Err(self.fail("expression stack overflow"));
        }
        self.stack[self.sp] = value;
        self.sp += 1;
        Ok(())
    }

    fn pop(&mut self) -> Result<Value, S6Error> {
        if self.sp == 0 {
            return Err(self.fail("expression stack underflow"));
        }
        self.sp -= 1;
        Ok(self.stack[self.sp])
    }

    fn pop_num(&mut self) -> Result<f32, S6Error> {
        match self.pop()? {
            Value::Num(v) => Ok(v),
            _ => Err(self.fail("expected a number")),
        }
    }

    fn num_at(&self, base: usize, index: usize) -> Result<f32, S6Error> {
        match self.stack.get(base + index) {
            Some(Value::Num(v)) => Ok(*v),
            Some(_) => Err(self.fail("expected a number")),
            None => Err(self.fail("missing argument")),
        }
    }

    fn val_at(&self, base: usize, index: usize) -> Result<Value, S6Error> {
        self.stack
            .get(base + index)
            .copied()
            .ok_or_else(|| self.fail("missing argument"))
    }

    fn str_bytes(&self, s: StrRef) -> Result<&[u8], S6Error> {
        let start = s.off as usize;
        let end = start + s.len as usize;
        self.str_buf
            .get(start..end)
            .ok_or_else(|| self.fail("string reference out of range"))
    }

    fn alloc_list(&mut self, values: &[f32]) -> Result<Value, S6Error> {
        if values.len() > MAX_LIST_LEN {
            return Err(self.fail("list is too long"));
        }
        let slot = self.next_list as usize;
        if slot >= MAX_LISTS {
            return Err(self.fail("bad list slot"));
        }
        let mut i = 0;
        while i < values.len() {
            self.lists[slot][i] = values[i];
            i += 1;
        }
        self.list_lens[slot] = values.len() as u8;
        self.next_list = ((slot + 1) % MAX_LISTS) as u8;
        Ok(Value::List(slot as u8))
    }

    fn enter(&mut self, func: u16, argc: u8) -> Result<(), S6Error> {
        if func as usize >= self.n_funcs {
            return Err(self.fail("call to an unknown function"));
        }
        if self.fp >= MAX_FRAMES {
            return Err(self.fail("call depth exceeded"));
        }
        let meta = self.funcs[func as usize];
        if argc != meta.arity {
            return Err(self.fail("wrong argument count"));
        }
        let argc = argc as usize;
        if self.sp < argc {
            return Err(self.fail("missing call arguments"));
        }
        let base = self.lp;
        let nlocals = meta.nlocals as usize;
        if base + nlocals > MAX_LOCAL_STACK {
            return Err(self.fail("local variable storage overflow"));
        }
        self.sp -= argc;
        let mut i = 0;
        while i < argc {
            self.locals[base + i] = self.stack[self.sp + i];
            i += 1;
        }
        while i < nlocals {
            self.locals[base + i] = Value::Unit;
            i += 1;
        }
        self.lp = base + nlocals;
        self.frames[self.fp] = Frame {
            func,
            ip: meta.code_off as usize,
            base,
        };
        self.fp += 1;
        Ok(())
    }

    fn jump(&mut self, target: u32) -> Result<(), S6Error> {
        if target as usize >= self.code.len() || self.fp == 0 {
            return Err(self.fail("jump outside code"));
        }
        self.frames[self.fp - 1].ip = target as usize;
        Ok(())
    }

    fn next_u8(&mut self) -> Result<u8, S6Error> {
        if self.fp == 0 {
            return Err(self.fail("no active call frame"));
        }
        let frame = &mut self.frames[self.fp - 1];
        let b = *self
            .code
            .get(frame.ip)
            .ok_or_else(|| S6Error {
                msg: "bytecode ended unexpectedly",
                line: self.line,
                func: frame.func,
            })?;
        frame.ip += 1;
        Ok(b)
    }

    fn next_u16(&mut self) -> Result<u16, S6Error> {
        let lo = self.next_u8()? as u16;
        let hi = self.next_u8()? as u16;
        Ok(lo | (hi << 8))
    }

    fn next_u32(&mut self) -> Result<u32, S6Error> {
        let mut v = 0u32;
        let mut i = 0;
        while i < 4 {
            v |= (self.next_u8()? as u32) << (i * 8);
            i += 1;
        }
        Ok(v)
    }

    /// Run one compiled function to completion. Globals persist between calls.
    pub fn run<B: Board>(
        &mut self,
        board: &mut B,
        func: u16,
        args: &[Value],
    ) -> Result<Value, S6Error> {
        if func as usize >= self.n_funcs {
            return Err(self.fail("unknown entry function"));
        }
        let meta = self.funcs[func as usize];
        if args.len() != meta.arity as usize {
            return Err(self.fail("wrong entry argument count"));
        }
        self.sp = 0;
        self.lp = 0;
        self.fp = 0;
        self.line = 0;
        for &arg in args {
            self.push(arg)?;
        }
        self.enter(func, args.len() as u8)?;
        self.execute(board)
    }

    fn execute<B: Board>(&mut self, board: &mut B) -> Result<Value, S6Error> {
        while self.fp > 0 {
            let op_byte = self.next_u8()?;
            let op = Opcode::from_u8(op_byte).ok_or_else(|| self.fail("unknown opcode"))?;
            match op {
                Opcode::Nop => {}
                Opcode::Line => {
                    self.line = self.next_u32()?;
                }
                Opcode::PushNum => {
                    let bits = self.next_u32()?;
                    let value = f32::from_bits(bits);
                    self.push(Value::Num(value))?;
                }
                Opcode::PushStr => {
                    let off = self.next_u16()?;
                    let len = self.next_u16()?;
                    if off as usize + len as usize > self.static_len as usize {
                        return Err(self.fail("string literal outside static data"));
                    }
                    self.push(Value::Str(StrRef { off, len }))?;
                }
                Opcode::PushUnit => self.push(Value::Unit)?,
                Opcode::Pop => {
                    self.pop()?;
                }
                Opcode::Dup => {
                    let v = *self
                        .stack
                        .get(self.sp.wrapping_sub(1))
                        .ok_or_else(|| self.fail("expression stack underflow"))?;
                    self.push(v)?;
                }
                Opcode::LoadLocal => {
                    let idx = self.next_u8()? as usize;
                    if self.fp == 0 {
                        return Err(self.fail("no active call frame"));
                    }
                    let frame = self.frames[self.fp - 1];
                    let nlocals = self.funcs[frame.func as usize].nlocals as usize;
                    if idx >= nlocals {
                        return Err(self.fail("local variable index out of range"));
                    }
                    let v = self.locals[frame.base + idx];
                    self.push(v)?;
                }
                Opcode::StoreLocal => {
                    let idx = self.next_u8()? as usize;
                    if self.fp == 0 {
                        return Err(self.fail("no active call frame"));
                    }
                    let frame = self.frames[self.fp - 1];
                    let nlocals = self.funcs[frame.func as usize].nlocals as usize;
                    if idx >= nlocals {
                        return Err(self.fail("local variable index out of range"));
                    }
                    let v = self.pop()?;
                    self.locals[frame.base + idx] = v;
                }
                Opcode::LoadGlobal => {
                    let idx = self.next_u8()? as usize;
                    if idx >= self.n_globals {
                        return Err(self.fail("global variable index out of range"));
                    }
                    let v = self.globals[idx];
                    self.push(v)?;
                }
                Opcode::StoreGlobal => {
                    let idx = self.next_u8()? as usize;
                    if idx >= self.n_globals {
                        return Err(self.fail("global variable index out of range"));
                    }
                    let v = self.pop()?;
                    self.globals[idx] = v;
                }
                Opcode::Add
                | Opcode::Sub
                | Opcode::Mul
                | Opcode::Div
                | Opcode::Mod
                | Opcode::Lt
                | Opcode::Le
                | Opcode::Gt
                | Opcode::Ge
                | Opcode::BitAnd
                | Opcode::BitOr
                | Opcode::BitXor
                | Opcode::Shl
                | Opcode::Shr => {
                    let b = self.pop_num()?;
                    let a = self.pop_num()?;
                    let out = match op {
                        Opcode::Add => a + b,
                        Opcode::Sub => a - b,
                        Opcode::Mul => a * b,
                        Opcode::Div => {
                            if b == 0.0 {
                                return Err(self.fail("division by zero"));
                            }
                            a / b
                        }
                        Opcode::Mod => {
                            if !a.is_finite() || !b.is_finite() {
                                return Err(self.fail("remainder requires finite numbers"));
                            }
                            let bi = b as i32;
                            if bi == 0 {
                                return Err(self.fail("remainder by zero"));
                            }
                            ((a as i32).wrapping_rem(bi)) as f32
                        }
                        Opcode::Lt => bool_num(a < b),
                        Opcode::Le => bool_num(a <= b),
                        Opcode::Gt => bool_num(a > b),
                        Opcode::Ge => bool_num(a >= b),
                        Opcode::BitAnd => ((a as i32) & (b as i32)) as f32,
                        Opcode::BitOr => ((a as i32) | (b as i32)) as f32,
                        Opcode::BitXor => ((a as i32) ^ (b as i32)) as f32,
                        Opcode::Shl => ((a as i32).wrapping_shl((b as u32) & 31)) as f32,
                        Opcode::Shr => ((a as i32).wrapping_shr((b as u32) & 31)) as f32,
                        _ => 0.0,
                    };
                    self.push(Value::Num(out))?;
                }
                Opcode::Eq | Opcode::Ne => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let eq = self.values_equal(a, b);
                    let out = if op == Opcode::Eq { eq } else { !eq };
                    self.push(Value::Num(bool_num(out)))?;
                }
                Opcode::Neg => {
                    let a = self.pop_num()?;
                    self.push(Value::Num(-a))?;
                }
                Opcode::Not => {
                    let a = self.pop()?;
                    self.push(Value::Num(bool_num(!self.truthy(a))))?;
                }
                Opcode::BitNot => {
                    let a = self.pop_num()?;
                    self.push(Value::Num((!(a as i32)) as f32))?;
                }
                Opcode::Jump => {
                    let target = self.next_u32()?;
                    self.jump(target)?;
                }
                Opcode::JumpIfFalse => {
                    let target = self.next_u32()?;
                    let v = self.pop()?;
                    if !self.truthy(v) {
                        self.jump(target)?;
                    }
                }
                Opcode::Call => {
                    let func = self.next_u16()?;
                    let argc = self.next_u8()?;
                    self.enter(func, argc)?;
                }
                Opcode::Native => {
                    let id = self.next_u8()?;
                    let argc = self.next_u8()?;
                    self.exec_native(id, argc, board)?;
                }
                Opcode::Return => {
                    let result = self.pop()?;
                    if self.fp == 0 {
                        return Err(self.fail("return without a function"));
                    }
                    let frame = self.frames[self.fp - 1];
                    self.fp -= 1;
                    self.lp = frame.base;
                    self.push(result)?;
                }
                Opcode::MakeList => {
                    let count = self.next_u8()? as usize;
                    if count > MAX_LIST_LEN {
                        return Err(self.fail("list is too long"));
                    }
                    if self.sp < count {
                        return Err(self.fail("expression stack underflow"));
                    }
                    let base = self.sp - count;
                    let mut vals = [0.0f32; MAX_LIST_LEN];
                    let mut i = 0;
                    while i < count {
                        match self.stack[base + i] {
                            Value::Num(v) => vals[i] = v,
                            _ => return Err(self.fail("list items must be numbers")),
                        }
                        i += 1;
                    }
                    self.sp = base;
                    let list = self.alloc_list(&vals[..count])?;
                    self.push(list)?;
                }
                Opcode::Index => {
                    let idx_val = self.pop_num()?;
                    let container = self.pop()?;
                    if !idx_val.is_finite() || idx_val < 0.0 || idx_val > i32::MAX as f32 {
                        return Err(self.fail("index must be a non-negative integer"));
                    }
                    let idx = idx_val as i32;
                    let out = match container {
                        Value::List(slot) => {
                            let slot = slot as usize;
                            let len = self.list_lens.get(slot).copied().unwrap_or(0) as i32;
                            if idx >= len {
                                return Err(self.fail("index outside list"));
                            }
                            self.lists[slot][idx as usize]
                        }
                        Value::Str(s) => {
                            let bytes = self.str_bytes(s)?;
                            match bytes.get(idx as usize) {
                                Some(b) => *b as f32,
                                None => return Err(self.fail("index outside text")),
                            }
                        }
                        _ => return Err(self.fail("value cannot be indexed")),
                    };
                    self.push(Value::Num(out))?;
                }
            }
        }
        self.pop()
    }

    fn values_equal(&self, a: Value, b: Value) -> bool {
        match (a, b) {
            (Value::Unit, Value::Unit) => true,
            (Value::Num(x), Value::Num(y)) => x == y,
            (Value::Str(x), Value::Str(y)) => {
                let (Some(xb), Some(yb)) = (self.str_bytes(x).ok(), self.str_bytes(y).ok()) else {
                    return false;
                };
                xb == yb
            }
            (Value::List(x), Value::List(y)) => {
                let (xi, yi) = (x as usize, y as usize);
                if xi >= MAX_LISTS || yi >= MAX_LISTS || self.list_lens[xi] != self.list_lens[yi] {
                    return false;
                }
                let len = self.list_lens[xi] as usize;
                let mut i = 0;
                while i < len {
                    if self.lists[xi][i] != self.lists[yi][i] {
                        return false;
                    }
                    i += 1;
                }
                true
            }
            _ => false,
        }
    }

    fn truthy(&self, value: Value) -> bool {
        match value {
            Value::Unit => false,
            Value::Num(v) => v != 0.0,
            Value::Str(s) => s.len != 0,
            Value::List(slot) => self.list_lens.get(slot as usize).copied().unwrap_or(0) != 0,
        }
    }

    fn next_random(&mut self) -> u32 {
        let mut x = self.rng;
        if x == 0 {
            x = 0x9E37_79B9;
        }
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    fn write_fmt_num<B: Board>(&self, board: &mut B, value: f32) {
        let mut buf = [0u8; 32];
        let n = fmt_num(value, &mut buf);
        board.write_out(&buf[..n]);
    }

    fn write_value<B: Board>(&self, board: &mut B, value: Value) -> Result<(), S6Error> {
        match value {
            Value::Unit => board.write_out(b"nil"),
            Value::Num(v) => self.write_fmt_num(board, v),
            Value::Str(s) => board.write_out(self.str_bytes(s)?),
            Value::List(slot) => {
                let slot = slot as usize;
                let len = self.list_lens.get(slot).copied().unwrap_or(0) as usize;
                board.write_out(b"[");
                let mut i = 0;
                while i < len {
                    if i > 0 {
                        board.write_out(b", ");
                    }
                    self.write_fmt_num(board, self.lists[slot][i]);
                    i += 1;
                }
                board.write_out(b"]");
            }
        }
        Ok(())
    }

    fn pin_from(&self, value: f32) -> Result<u8, S6Error> {
        if !value.is_finite() || value < 0.0 || value > 29.0 || value != (value as i32) as f32 {
            return Err(self.fail("pin number must be 0..29 (use D0..D10)"));
        }
        Ok(value as u8)
    }

    fn byte_from(&self, value: f32) -> Result<u8, S6Error> {
        if !value.is_finite() || !(0.0..=255.0).contains(&value) || value != (value as i32) as f32 {
            return Err(self.fail("byte value must be an integer in 0..255"));
        }
        Ok(value as u8)
    }

    fn count_from(&self, value: f32, low: i32, high: i32, msg: &'static str) -> Result<i32, S6Error> {
        if !value.is_finite() {
            return Err(self.fail(msg));
        }
        let n = value as i32;
        if value != n as f32 || n < low || n > high {
            return Err(self.fail(msg));
        }
        Ok(n)
    }

    fn exec_native<B: Board>(&mut self, id: u8, argc: u8, board: &mut B) -> Result<(), S6Error> {
        let argc_usize = argc as usize;
        if self.sp < argc_usize {
            return Err(self.fail("missing native arguments"));
        }
        let base = self.sp - argc_usize;
        let builtin = builtin_by_id(id).ok_or_else(|| self.fail("unknown native function"))?;
        if argc < builtin.min || argc > builtin.max {
            return Err(self.fail("wrong argument count for native function"));
        }
        let native = builtin.id;
        match native {
            NativeId::Knot => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                let mode_val = self.num_at(base, 1)?;
                let mode = PinMode::from_value(mode_val)
                    .ok_or_else(|| self.fail("mode must be look, drive, rise or fall"))?;
                self.sp = base;
                board.gpio_mode(pin, mode).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Lume => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                let on = self.truthy(self.val_at(base, 1)?);
                self.sp = base;
                board.gpio_write(pin, on).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Grab => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                self.sp = base;
                let v = board.gpio_read(pin).map_err(|m| self.fail(m))?;
                self.push(Value::Num(bool_num(v)))?;
            }
            NativeId::Flip => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                self.sp = base;
                board.gpio_toggle(pin).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Blink => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                let times = self.count_from(self.num_at(base, 1)?, 0, 100000, "times must be a non-negative integer")?;
                let on_ms = self.num_at(base, 2)?.max(0.0);
                let off_ms = self.num_at(base, 3)?.max(0.0);
                self.sp = base;
                board.gpio_mode(pin, PinMode::Drive).map_err(|m| self.fail(m))?;
                let mut i = 0;
                while i < times {
                    board.gpio_write(pin, true).map_err(|m| self.fail(m))?;
                    board.delay_ms(on_ms);
                    board.gpio_write(pin, false).map_err(|m| self.fail(m))?;
                    board.delay_ms(off_ms);
                    i += 1;
                }
                self.push(Value::Unit)?;
            }
            NativeId::Glow => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                let percent = self.num_at(base, 1)?;
                self.sp = base;
                board.pwm_write(pin, percent).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Dim => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                self.sp = base;
                board.pwm_stop(pin).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Fade => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                let from = self.num_at(base, 1)?;
                let to = self.num_at(base, 2)?;
                let ms = self.num_at(base, 3)?;
                self.sp = base;
                if ms <= 0.0 {
                    board.pwm_write(pin, to).map_err(|m| self.fail(m))?;
                } else {
                    let steps = ((ms / 10.0) as i32).max(1).min(100000);
                    let mut i = 0;
                    while i <= steps {
                        let t = i as f32 / steps as f32;
                        board
                            .pwm_write(pin, from + (to - from) * t)
                            .map_err(|m| self.fail(m))?;
                        board.delay_ms(ms / steps as f32);
                        i += 1;
                    }
                }
                self.push(Value::Unit)?;
            }
            NativeId::Tint => {
                let r = self.num_at(base, 0)?;
                let g = self.num_at(base, 1)?;
                let b = self.num_at(base, 2)?;
                self.sp = base;
                board.pwm_write(17, r).map_err(|m| self.fail(m))?;
                board.pwm_write(16, g).map_err(|m| self.fail(m))?;
                board.pwm_write(25, b).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Sense | NativeId::Volt => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                self.sp = base;
                let raw = board.adc_read(pin).map_err(|m| self.fail(m))?;
                let out = if native == NativeId::Sense {
                    raw
                } else {
                    raw * 3300.0 / 4095.0
                };
                self.push(Value::Num(out))?;
            }
            NativeId::Fever => {
                self.sp = base;
                let t = board.temp_c().map_err(|m| self.fail(m))?;
                self.push(Value::Num(t))?;
            }
            NativeId::Rest => {
                let ms = self.num_at(base, 0)?.max(0.0);
                self.sp = base;
                board.delay_ms(ms);
                self.push(Value::Unit)?;
            }
            NativeId::Tick => {
                self.sp = base;
                let v = board.millis();
                self.push(Value::Num(v))?;
            }
            NativeId::Mote => {
                self.sp = base;
                let v = board.micros();
                self.push(Value::Num(v))?;
            }
            NativeId::Reboot => {
                self.sp = base;
                board.reboot();
                self.push(Value::Unit)?;
            }
            NativeId::Yell => {
                let mut i = 0;
                while i < argc_usize {
                    if i > 0 {
                        board.write_out(b" ");
                    }
                    let v = self.val_at(base, i)?;
                    self.write_value(board, v)?;
                    i += 1;
                }
                board.write_out(b"\n");
                self.sp = base;
                self.push(Value::Unit)?;
            }
            NativeId::Uartopen => {
                let tx = self.pin_from(self.num_at(base, 0)?)?;
                let rx = self.pin_from(self.num_at(base, 1)?)?;
                let baud = self.count_from(self.num_at(base, 2)?, 300, 4_000_000, "baud must be 300..4000000")? as u32;
                self.sp = base;
                board.uart_init(tx, rx, baud).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Uartput => {
                let byte = self.byte_from(self.num_at(base, 0)?)?;
                self.sp = base;
                board.uart_put(byte).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Uartget => {
                self.sp = base;
                let b = board.uart_get();
                self.push(Value::Num(b as f32))?;
            }
            NativeId::Uarttext => {
                let s = match self.val_at(base, 0)? {
                    Value::Str(s) => s,
                    _ => return Err(self.fail("uarttext expects text")),
                };
                self.sp = base;
                let len = self.str_bytes(s)?.len();
                let mut i = 0;
                while i < len {
                    let byte = self.str_bytes(s)?[i];
                    board.uart_put(byte).map_err(|m| self.fail(m))?;
                    i += 1;
                }
                self.push(Value::Unit)?;
            }
            NativeId::Wire => {
                let sda = self.pin_from(self.num_at(base, 0)?)?;
                let scl = self.pin_from(self.num_at(base, 1)?)?;
                let hz = self.count_from(self.num_at(base, 2)?, 1_000, 1_000_000, "I2C speed must be 1000..1000000 Hz")? as u32;
                self.sp = base;
                board.i2c_init(sda, scl, hz).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Tell => {
                let addr = self.count_from(self.num_at(base, 0)?, 0, 127, "I2C address must be 0..127")? as u8;
                let n = argc_usize - 1;
                if n > 16 {
                    return Err(self.fail("tell accepts at most 16 bytes"));
                }
                let mut buf = [0u8; 16];
                let mut i = 0;
                while i < n {
                    buf[i] = self.byte_from(self.num_at(base, 1 + i)?)?;
                    i += 1;
                }
                self.sp = base;
                if !board.i2c_write(addr, &buf[..n]) {
                    return Err(self.fail("I2C device did not acknowledge"));
                }
                self.push(Value::Unit)?;
            }
            NativeId::Fetch | NativeId::Hear => {
                let addr = self.count_from(self.num_at(base, 0)?, 0, 127, "I2C address must be 0..127")? as u8;
                let second = self.count_from(
                    self.num_at(base, 1)?,
                    0,
                    if native == NativeId::Fetch { 255 } else { MAX_LIST_LEN as i32 },
                    if native == NativeId::Fetch { "register must be 0..255" } else { "count must be 1..32" },
                )? as u8;
                let count = if native == NativeId::Fetch {
                    self.count_from(self.num_at(base, 2)?, 1, MAX_LIST_LEN as i32, "count must be 1..32")? as usize
                } else {
                    if second == 0 {
                        return Err(self.fail("count must be 1..32"));
                    }
                    second as usize
                };
                self.sp = base;
                let mut buf = [0u8; MAX_LIST_LEN];
                let got = if native == NativeId::Fetch {
                    board.i2c_read_reg(addr, second, &mut buf[..count])
                } else {
                    board.i2c_read(addr, &mut buf[..count])
                };
                if got != count as i32 {
                    return Err(self.fail("I2C read failed or returned too few bytes"));
                }
                let mut vals = [0.0f32; MAX_LIST_LEN];
                let mut i = 0;
                while i < count {
                    vals[i] = buf[i] as f32;
                    i += 1;
                }
                let list = self.alloc_list(&vals[..count])?;
                self.push(list)?;
            }
            NativeId::Ping => {
                let addr = self.count_from(self.num_at(base, 0)?, 0, 127, "I2C address must be 0..127")? as u8;
                self.sp = base;
                let yes = board.i2c_write(addr, &[]);
                self.push(Value::Num(bool_num(yes)))?;
            }
            NativeId::Sniff => {
                self.sp = base;
                let mut vals = [0.0f32; MAX_LIST_LEN];
                let mut n = 0;
                let mut addr = 0x08u8;
                while addr <= 0x77 {
                    if board.i2c_write(addr, &[]) && n < MAX_LIST_LEN {
                        vals[n] = addr as f32;
                        n += 1;
                    }
                    addr += 1;
                }
                let list = self.alloc_list(&vals[..n])?;
                self.push(list)?;
            }
            NativeId::Spinew => {
                let sck = self.pin_from(self.num_at(base, 0)?)?;
                let miso = self.pin_from(self.num_at(base, 1)?)?;
                let mosi = self.pin_from(self.num_at(base, 2)?)?;
                let hz = self.count_from(self.num_at(base, 3)?, 10_000, 20_000_000, "SPI speed must be 10000..20000000 Hz")? as u32;
                self.sp = base;
                board.spi_init(sck, miso, mosi, hz).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Spixfer => {
                let byte = self.byte_from(self.num_at(base, 0)?)?;
                self.sp = base;
                let rx = board.spi_xfer(byte).map_err(|m| self.fail(m))?;
                self.push(Value::Num(rx as f32))?;
            }
            NativeId::Neoset => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                let count = self.count_from(self.num_at(base, 1)?, 1, MAX_NEO_PIXELS as i32, "pixel count must be 1..64")? as u8;
                self.sp = base;
                board.neo_init(pin, count).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Neopaint => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                let idx = self.count_from(self.num_at(base, 1)?, 0, 63, "pixel index must be 0..63")? as u8;
                let r = self.byte_from(self.num_at(base, 2)?)?;
                let g = self.byte_from(self.num_at(base, 3)?)?;
                let b = self.byte_from(self.num_at(base, 4)?)?;
                self.sp = base;
                board.neo_set(pin, idx, r, g, b).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Neoshow => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                self.sp = base;
                board.neo_show(pin).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Neoclear => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                self.sp = base;
                board.neo_clear(pin).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Neobright => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                let pct = self.count_from(self.num_at(base, 1)?, 0, 100, "brightness must be 0..100")? as u8;
                self.sp = base;
                board.neo_bright(pin, pct).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Count => {
                let v = self.val_at(base, 0)?;
                let out = match v {
                    Value::Str(s) => s.len as f32,
                    Value::List(slot) => self.list_lens.get(slot as usize).copied().unwrap_or(0) as f32,
                    _ => return Err(self.fail("count expects a list or text")),
                };
                self.sp = base;
                self.push(Value::Num(out))?;
            }
            NativeId::Push => {
                let slot = match self.val_at(base, 0)? {
                    Value::List(slot) => slot as usize,
                    _ => return Err(self.fail("push expects a list")),
                };
                let value = self.num_at(base, 1)?;
                if slot >= MAX_LISTS {
                    return Err(self.fail("bad list slot"));
                }
                let len = self.list_lens[slot] as usize;
                if len >= MAX_LIST_LEN {
                    return Err(self.fail("list is full (32 items)"));
                }
                self.lists[slot][len] = value;
                self.list_lens[slot] = (len + 1) as u8;
                let list = Value::List(slot as u8);
                self.sp = base;
                self.push(list)?;
            }
            NativeId::Whole => {
                let v = self.num_at(base, 0)?;
                self.sp = base;
                self.push(Value::Num((v as i32) as f32))?;
            }
            NativeId::Real => {
                let v = self.num_at(base, 0)?;
                self.sp = base;
                self.push(Value::Num(v))?;
            }
            NativeId::Text => {
                let v = self.val_at(base, 0)?;
                let sr = match v {
                    Value::Str(s) => s,
                    Value::Num(n) => {
                        let mut buf = [0u8; 32];
                        let len = fmt_num(n, &mut buf);
                        let slot = self.scratch_next as usize;
                        if slot >= 8 {
                            return Err(self.fail("bad text slot"));
                        }
                        let off = STR_STATIC_MAX + slot * STR_SCRATCH_SLOT;
                        self.str_buf[off..off + len].copy_from_slice(&buf[..len]);
                        self.scratch_next = ((slot + 1) % 8) as u8;
                        StrRef { off: off as u16, len: len as u16 }
                    }
                    _ => return Err(self.fail("text expects a number or text")),
                };
                self.sp = base;
                self.push(Value::Str(sr))?;
            }
            NativeId::Bind => {
                let v = self.num_at(base, 0)?;
                let lo = self.num_at(base, 1)?;
                let hi = self.num_at(base, 2)?;
                let out = if v < lo { lo } else if v > hi { hi } else { v };
                self.sp = base;
                self.push(Value::Num(out))?;
            }
            NativeId::Mix => {
                let a = self.num_at(base, 0)?;
                let b = self.num_at(base, 1)?;
                let t = self.num_at(base, 2)?;
                self.sp = base;
                self.push(Value::Num(a + (b - a) * t))?;
            }
            NativeId::Roll => {
                let n = self.count_from(self.num_at(base, 0)?, 1, 1_000_000_000, "roll count must be a positive integer")? as u32;
                self.sp = base;
                let r = if n <= 1 { 0 } else { self.next_random() % n };
                self.push(Value::Num(r as f32))?;
            }
            NativeId::Sow => {
                let seed = self.num_at(base, 0)? as i64 as u32;
                self.sp = base;
                self.rng = if seed == 0 { 0x9E37_79B9 } else { seed };
                self.push(Value::Unit)?;
            }
            NativeId::Root => {
                let v = self.num_at(base, 0)?;
                if v < 0.0 {
                    return Err(self.fail("root of a negative number"));
                }
                self.sp = base;
                let out = sqrt_f32(v);
                self.push(Value::Num(out))?;
            }
            NativeId::Sine => {
                let deg = self.num_at(base, 0)?;
                self.sp = base;
                self.push(Value::Num(sin_deg(deg)))?;
            }
            NativeId::Cosine => {
                let deg = self.num_at(base, 0)?;
                self.sp = base;
                self.push(Value::Num(sin_deg(deg + 90.0)))?;
            }
            NativeId::Servo => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                let angle = self.num_at(base, 1)?;
                self.sp = base;
                board.servo_write(pin, angle).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
            NativeId::Servooff => {
                let pin = self.pin_from(self.num_at(base, 0)?)?;
                self.sp = base;
                board.servo_stop(pin).map_err(|m| self.fail(m))?;
                self.push(Value::Unit)?;
            }
        }
        Ok(())
    }
}

fn bool_num(v: bool) -> f32 {
    if v {
        1.0
    } else {
        0.0
    }
}

fn sqrt_f32(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut g = if x >= 1.0 { x } else { 1.0 };
    let mut i = 0;
    while i < 24 {
        g = 0.5 * (g + x / g);
        i += 1;
    }
    g
}

/// Sine in degrees using range reduction and a degree-13 Taylor polynomial.
fn sin_deg(deg: f32) -> f32 {
    let mut d = deg % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    // sin(180 - x) = sin(x) keeps the polynomial in [-pi/2, pi/2].
    if d > 90.0 {
        d = 180.0 - d;
    } else if d < -90.0 {
        d = -180.0 - d;
    }
    let x = d * (3.14159265 / 180.0);
    let x2 = x * x;
    let mut term = x;
    let mut sum = x;
    let mut k = 1;
    while k <= 6 {
        let denom = ((2 * k) * (2 * k + 1)) as f32;
        term = -term * x2 / denom;
        sum += term;
        k += 1;
    }
    sum
}

/// Format a number with up to four decimal places, trimming trailing zeros.
pub fn fmt_num(mut x: f32, buf: &mut [u8; 32]) -> usize {
    let mut n = 0usize;
    if x.is_nan() {
        buf[0] = b'n';
        buf[1] = b'a';
        buf[2] = b'n';
        return 3;
    }
    if x == f32::INFINITY || x == f32::NEG_INFINITY {
        if x < 0.0 {
            buf[0] = b'-';
            n = 1;
        }
        buf[n] = b'i';
        buf[n + 1] = b'n';
        buf[n + 2] = b'f';
        return n + 3;
    }
    let mut negative = false;
    if x < 0.0 {
        negative = true;
        x = -x;
    }
    if x > 4.0e14 {
        // Extremely large values still get a stable representation.
        x = 4.0e14;
    }
    let scaled = (x * 10000.0 + 0.5) as u64;
    if scaled == 0 {
        negative = false;
    }
    let integer = scaled / 10000;
    let frac = (scaled % 10000) as u32;
    let mut digits = [0u8; 20];
    let mut nd = 0usize;
    let mut v = integer;
    if v == 0 {
        digits[0] = b'0';
        nd = 1;
    } else {
        while v > 0 {
            digits[nd] = b'0' + (v % 10) as u8;
            nd += 1;
            v /= 10;
        }
    }
    if negative {
        buf[n] = b'-';
        n += 1;
    }
    let mut i = nd;
    while i > 0 {
        i -= 1;
        buf[n] = digits[i];
        n += 1;
    }
    if frac != 0 {
        buf[n] = b'.';
        n += 1;
        let mut f = frac;
        let mut fd = [b'0'; 4];
        let mut j = 4;
        while j > 0 {
            j -= 1;
            fd[j] = b'0' + (f % 10) as u8;
            f /= 10;
        }
        let mut end = 4;
        while end > 0 && fd[end - 1] == b'0' {
            end -= 1;
        }
        let mut k = 0;
        while k < end {
            buf[n] = fd[k];
            n += 1;
            k += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_numbers() {
        let mut buf = [0u8; 32];
        let cases: &[(f32, &str)] = &[
            (0.0, "0"),
            (-0.0, "0"),
            (2.5, "2.5"),
            (-3.0, "-3"),
            (1000.0, "1000"),
            (1.0 / 3.0, "0.3333"),
            (0.00001, "0"),
            (27.34, "27.34"),
            (2048.0, "2048"),
        ];
        for (value, expect) in cases {
            let n = fmt_num(*value, &mut buf);
            assert_eq!(core::str::from_utf8(&buf[..n]).unwrap(), *expect, "{value}");
        }
    }

    #[test]
    fn trig_and_sqrt_are_close() {
        assert!((sin_deg(0.0)).abs() < 1e-5);
        assert!((sin_deg(90.0) - 1.0).abs() < 1e-5);
        assert!((sin_deg(30.0) - 0.5).abs() < 1e-5);
        assert!((sin_deg(180.0)).abs() < 1e-5);
        assert!((sin_deg(-90.0) + 1.0).abs() < 1e-5);
        assert!((sqrt_f32(9.0) - 3.0).abs() < 1e-4);
        assert!((sqrt_f32(2.0) - 1.4142135).abs() < 1e-4);
    }
}
