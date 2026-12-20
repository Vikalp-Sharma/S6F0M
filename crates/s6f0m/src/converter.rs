//! Practical Arduino/C++ subset converter.
//!
//! It reads `.h`, `.hpp`, `.cpp`, `.cc` and `.ino` files, finds simple functions,
//! and rewrites register-oriented code to S6F0M Fogs. Unsupported functions are
//! skipped with a warning so the generated Fog still compiles.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
enum CKind {
    Word(String),
    Num(String),
    Str(String),
    Char(u8),
    Sym(String),
}

#[derive(Clone, Debug)]
struct CTok {
    kind: CKind,
    line: u32,
}

#[derive(Clone, Debug)]
struct CFunc {
    raw_name: String,
    params: Vec<CTok>,
    body: Vec<CTok>,
    file: String,
}

#[derive(Clone, Debug)]
pub struct ConvertResult {
    pub fog_name: String,
    pub source: String,
    pub warnings: Vec<String>,
    pub converted: Vec<String>,
    pub skipped: Vec<String>,
    pub is_sketch: bool,
}

fn strip_comments(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let mut state = 0u8; // 0 normal, 1 line, 2 block, 3 string, 4 char
    while i < chars.len() {
        let c = chars[i];
        let n = if i + 1 < chars.len() { chars[i + 1] } else { '\0' };
        match state {
            0 => {
                if c == '/' && n == '/' {
                    state = 1;
                    out.push(' ');
                    out.push(' ');
                    i += 2;
                } else if c == '/' && n == '*' {
                    state = 2;
                    out.push(' ');
                    out.push(' ');
                    i += 2;
                } else {
                    if c == '"' {
                        state = 3;
                    } else if c == '\'' {
                        state = 4;
                    }
                    out.push(c);
                    i += 1;
                }
            }
            1 => {
                if c == '\n' {
                    state = 0;
                    out.push('\n');
                } else {
                    out.push(' ');
                }
                i += 1;
            }
            2 => {
                if c == '*' && n == '/' {
                    state = 0;
                    out.push(' ');
                    out.push(' ');
                    i += 2;
                } else {
                    out.push(if c == '\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
            3 | 4 => {
                out.push(c);
                if c == '\\' && i + 1 < chars.len() {
                    out.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                if (state == 3 && c == '"') || (state == 4 && c == '\'') {
                    state = 0;
                }
                i += 1;
            }
            _ => unreachable!(),
        }
    }
    out
}

fn prepare_source(src: &str) -> (String, HashMap<String, String>) {
    let stripped = strip_comments(src);
    let mut macros = HashMap::new();
    let mut clean = String::new();
    for line in stripped.lines() {
        let trim = line.trim_start();
        if let Some(rest) = trim.strip_prefix("#define") {
            let rest = rest.trim_start();
            let mut parts = rest.splitn(2, |c: char| c.is_whitespace());
            if let Some(name) = parts.next() {
                if !name.contains('(') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    if let Some(val) = parts.next() {
                        let v = val.trim().trim_end_matches("//").trim();
                        if !v.is_empty() {
                            macros.insert(name.to_string(), v.to_string());
                        }
                    }
                }
            }
            clean.push('\n');
        } else if trim.starts_with('#') {
            clean.push('\n');
        } else {
            clean.push_str(line);
            clean.push('\n');
        }
    }
    (clean, macros)
}

fn tokenize(src: &str) -> Vec<CTok> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = 1u32;
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(CTok { kind: CKind::Word(chars[start..i].iter().collect()), line });
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || (chars[i] == '+' || chars[i] == '-') && i > start && (chars[i - 1] == 'e' || chars[i - 1] == 'E') && !chars[start..i].iter().collect::<String>().starts_with("0x")) {
                i += 1;
            }
            out.push(CTok { kind: CKind::Num(chars[start..i].iter().collect()), line });
            continue;
        }
        if c == '"' {
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    let e = chars[i + 1];
                    i += 2;
                    match e {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        '"' => s.push('"'),
                        '\\' => s.push('\\'),
                        other => s.push(other),
                    }
                } else {
                    s.push(chars[i]);
                    i += 1;
                }
            }
            if i < chars.len() {
                i += 1;
            }
            out.push(CTok { kind: CKind::Str(s), line });
            continue;
        }
        if c == '\'' {
            i += 1;
            let b = if i < chars.len() && chars[i] == '\\' && i + 1 < chars.len() {
                let e = chars[i + 1];
                i += 2;
                match e {
                    'n' => b'\n',
                    't' => b'\t',
                    'r' => b'\r',
                    '0' => 0,
                    other => other as u8,
                }
            } else if i < chars.len() {
                let v = chars[i] as u8;
                i += 1;
                v
            } else {
                0
            };
            if i < chars.len() && chars[i] == '\'' {
                i += 1;
            }
            out.push(CTok { kind: CKind::Char(b), line });
            continue;
        }
        let rest: String = chars[i..chars.len().min(i + 3)].iter().collect();
        let mut matched = None;
        for op in ["<<=", ">>=", "::", "->", "++", "--", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^="] {
            if rest.starts_with(op) {
                matched = Some(op);
                break;
            }
        }
        if let Some(op) = matched {
            i += op.len();
            out.push(CTok { kind: CKind::Sym(op.to_string()), line });
        } else {
            i += 1;
            out.push(CTok { kind: CKind::Sym(c.to_string()), line });
        }
    }
    out
}

fn sym(t: Option<&CTok>, s: &str) -> bool {
    matches!(t, Some(CTok { kind: CKind::Sym(x), .. }) if x == s)
}

fn word<'a>(t: Option<&'a CTok>) -> Option<&'a str> {
    match t {
        Some(CTok { kind: CKind::Word(w), .. }) => Some(w),
        _ => None,
    }
}

fn matching(tokens: &[CTok], open_at: usize, open: &str, close: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = open_at;
    while i < tokens.len() {
        if sym(tokens.get(i), open) {
            depth += 1;
        } else if sym(tokens.get(i), close) {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn split_top(tokens: &[CTok], sep: &str) -> Vec<Vec<CTok>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    let mut depth = 0i32;
    for t in tokens {
        if sym(Some(t), "(") || sym(Some(t), "[") || sym(Some(t), "{") {
            depth += 1;
        } else if sym(Some(t), ")") || sym(Some(t), "]") || sym(Some(t), "}") {
            depth -= 1;
        }
        if depth == 0 && sym(Some(t), sep) {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(t.clone());
        }
    }
    if !cur.is_empty() || !out.is_empty() {
        out.push(cur);
    }
    out
}

fn extract_functions(tokens: &[CTok], file: &str) -> Vec<CFunc> {
    let controls = ["if", "for", "while", "switch", "catch", "else", "do", "sizeof"];
    let mut funcs = Vec::new();
    let mut i = 0usize;
    while i + 1 < tokens.len() {
        let Some(name) = word(tokens.get(i)) else {
            i += 1;
            continue;
        };
        if !sym(tokens.get(i + 1), "(") {
            i += 1;
            continue;
        }
        let Some(close) = matching(tokens, i + 1, "(", ")") else {
            i += 1;
            continue;
        };
        if !sym(tokens.get(close + 1), "{") {
            i += 1;
            continue;
        }
        if controls.contains(&name) {
            i += 1;
            continue;
        }
        let Some(end) = matching(tokens, close + 1, "{", "}") else {
            i += 1;
            continue;
        };
        // Class::Class(...) constructor.
        let is_ctor = i >= 2 && sym(tokens.get(i - 1), "::") && word(tokens.get(i - 2)).map(|w| w.eq_ignore_ascii_case(name)).unwrap_or(false);
        if !is_ctor && !name.starts_with('~') {
            funcs.push(CFunc {
                raw_name: name.to_string(),
                params: tokens[i + 2..close].to_vec(),
                body: tokens[close + 2..end].to_vec(),
                file: file.to_string(),
            });
        }
        i = end + 1;
    }
    funcs
}

fn is_type_word(w: &str) -> bool {
    matches!(
        w,
        "void" | "bool" | "char" | "short" | "int" | "long" | "float" | "double" | "signed" | "unsigned"
            | "byte" | "size_t" | "uint8_t" | "uint16_t" | "uint32_t" | "uint64_t" | "int8_t" | "int16_t"
            | "int32_t" | "int64_t" | "auto" | "const" | "static" | "volatile" | "register"
    )
}

fn number_to_s6(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("0x") {
        raw.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L')).to_string()
    } else {
        raw.trim_end_matches(|c| matches!(c, 'f' | 'F' | 'd' | 'D' | 'u' | 'U' | 'l' | 'L')).to_string()
    }
}

struct ExprCtx<'a> {
    macros: &'a HashMap<String, String>,
    wire_var: Option<String>,
    wire_idx: usize,
}

fn translate_expr(tokens: &[CTok], cx: &mut ExprCtx) -> Result<String, String> {
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        let t = &tokens[i];
        match &t.kind {
            CKind::Num(n) => {
                parts.push(number_to_s6(n));
                i += 1;
            }
            CKind::Str(s) => {
                let mut out = String::from("\"");
                for c in s.chars() {
                    match c {
                        '\\' => out.push_str("\\\\"),
                        '"' => out.push_str("\\\""),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        other => out.push(other),
                    }
                }
                out.push('"');
                parts.push(out);
                i += 1;
            }
            CKind::Char(b) => {
                parts.push(format!("{}", *b));
                i += 1;
            }
            CKind::Sym(s) => {
                match s.as_str() {
                    "(" => {
                        // C-style cast: (type) expr
                        if let Some(close) = matching(tokens, i, "(", ")") {
                            let inside = &tokens[i + 1..close];
                            let is_cast = !inside.is_empty()
                                && inside.iter().all(|x| match &x.kind {
                                    CKind::Word(w) => is_type_word(w) || !w.is_empty(),
                                    CKind::Sym(x) => x == "*" || x == "const",
                                    _ => false,
                                })
                                && inside.iter().any(|x| matches!(&x.kind, CKind::Word(w) if is_type_word(w)))
                                && close + 1 < tokens.len();
                            if is_cast {
                                i = close + 1;
                                continue;
                            }
                        }
                        parts.push("(".to_string());
                        i += 1;
                    }
                    ")" | "]" | "[" | "," => {
                        parts.push(s.clone());
                        i += 1;
                    }
                    "&&" => {
                        parts.push("and".to_string());
                        i += 1;
                    }
                    "||" => {
                        parts.push("or".to_string());
                        i += 1;
                    }
                    "!" => {
                        parts.push("not".to_string());
                        i += 1;
                    }
                    "=" => return Err("assignment inside an expression is not supported".to_string()),
                    "->" => return Err("class member access '->' is not supported".to_string()),
                    "." => return Err("member access '.' is not supported in expressions".to_string()),
                    "::" => return Err("namespace/class qualification '::' is not supported".to_string()),
                    "?" | ":" => return Err("ternary expressions are not supported".to_string()),
                    "++" | "--" => return Err("increment/decrement inside an expression is not supported".to_string()),
                    "+" | "-" | "*" | "/" | "%" | "<" | ">" | "<=" | ">=" | "==" | "!=" | "<<" | ">>" | "&" | "|" | "^" | "~" => {
                        parts.push(s.clone());
                        i += 1;
                    }
                    _ => return Err(format!("unsupported operator '{s}'")),
                }
            }
            CKind::Word(w) => {
                let lw = w.to_ascii_lowercase();
                // Wire.read / Wire.available
                if lw == "wire" && sym(tokens.get(i + 1), ".") {
                    let member = word(tokens.get(i + 2)).unwrap_or("");
                    if member.eq_ignore_ascii_case("read") && sym(tokens.get(i + 3), "(") && sym(tokens.get(i + 4), ")") {
                        let var = cx.wire_var.clone().ok_or_else(|| "Wire.read() without a previous requestFrom() in this function".to_string())?;
                        parts.push(format!("{var}[{}]", cx.wire_idx));
                        cx.wire_idx += 1;
                        i += 5;
                        continue;
                    }
                    if member.eq_ignore_ascii_case("available") && sym(tokens.get(i + 3), "(") && sym(tokens.get(i + 4), ")") {
                        let var = cx.wire_var.clone().ok_or_else(|| "Wire.available() without Wire.read() data".to_string())?;
                        parts.push(format!("count({var})"));
                        i += 5;
                        continue;
                    }
                    return Err(format!("Wire.{member} is only supported as a statement or Wire.read()/available() in an expression"));
                }
                if lw == "spi" && sym(tokens.get(i + 1), ".") {
                    let member = word(tokens.get(i + 2)).unwrap_or("");
                    if member.eq_ignore_ascii_case("transfer") && sym(tokens.get(i + 3), "(") {
                        parts.push("spixfer".to_string());
                        i += 3;
                        continue;
                    }
                    return Err(format!("SPI.{member} is not supported"));
                }
                if lw == "serial" && sym(tokens.get(i + 1), ".") {
                    return Err("Serial.print is only supported as a statement".to_string());
                }
                if lw == "this" {
                    return Err("'this' member access is not supported".to_string());
                }
                if sym(tokens.get(i + 1), "(") {
                    let s6name = match lw.as_str() {
                        "digitalwrite" => "lume",
                        "digitalread" => "grab",
                        "analogread" => "sense",
                        "pinmode" => "knot",
                        "delay" => "rest",
                        "delaymicroseconds" => "rest",
                        "millis" => "tick",
                        "micros" => "mote",
                        "analogwrite" => {
                            let close = matching(tokens, i + 1, "(", ")").ok_or_else(|| "unclosed analogWrite( )".to_string())?;
                            let args = split_top(&tokens[i + 2..close], ",");
                            if args.len() != 2 {
                                return Err("analogWrite expects 2 arguments".to_string());
                            }
                            let pin = translate_expr(&args[0], cx)?;
                            let val = translate_expr(&args[1], cx)?;
                            parts.push(format!("glow({pin}, ({val}) * 100 / 255)"));
                            i = close + 1;
                            continue;
                        }
                        other => other,
                    };
                    if lw == "delaymicroseconds" {
                        let close = matching(tokens, i + 1, "(", ")").ok_or_else(|| "unclosed delayMicroseconds( )".to_string())?;
                        let args = split_top(&tokens[i + 2..close], ",");
                        let arg = translate_expr(args.first().map(|v| v.as_slice()).unwrap_or(&[]), cx)?;
                        parts.push(format!("rest(({arg}) / 1000)"));
                        i = close + 1;
                        continue;
                    }
                    parts.push(s6name.to_string());
                    i += 1;
                    continue;
                }
                let replacement = match lw.as_str() {
                    "true" | "high" => Some("on".to_string()),
                    "false" | "low" => Some("off".to_string()),
                    "output" => Some("drive".to_string()),
                    "input" => Some("look".to_string()),
                    "input_pullup" => Some("rise".to_string()),
                    "input_pulldown" => Some("fall".to_string()),
                    "led_builtin" => Some("LEDR".to_string()),
                    "null" | "nullptr" => Some("0".to_string()),
                    _ => {
                        if let Some(m) = cx.macros.get(w) {
                            Some(format!("({m})"))
                        } else {
                            None
                        }
                    }
                };
                parts.push(replacement.unwrap_or_else(|| w.clone()));
                i += 1;
            }
        }
    }
    Ok(parts.join(" "))
}

struct Translator<'a> {
    toks: Vec<CTok>,
    pos: usize,
    macros: &'a HashMap<String, String>,
    lines: Vec<String>,
    indent: usize,
    wire_seq: usize,
    cx: ExprCtx<'a>,
}

impl<'a> Translator<'a> {
    fn new(body: Vec<CTok>, macros: &'a HashMap<String, String>) -> Self {
        Translator {
            toks: body,
            pos: 0,
            macros,
            lines: Vec::new(),
            indent: 0,
            wire_seq: 0,
            cx: ExprCtx { macros, wire_var: None, wire_idx: 0 },
        }
    }

    fn peek(&self) -> Option<&CTok> {
        self.toks.get(self.pos)
    }

    fn is_word(&self, w: &str) -> bool {
        word(self.peek()).map(|x| x.eq_ignore_ascii_case(w)).unwrap_or(false)
    }

    fn is_sym(&self, s: &str) -> bool {
        sym(self.peek(), s)
    }

    fn emit(&mut self, line: impl Into<String>) {
        let pad = "  ".repeat(self.indent);
        self.lines.push(format!("{pad}{}", line.into()));
    }

    fn skip_semi(&mut self) {
        if self.is_sym(";") {
            self.pos += 1;
        }
    }

    fn take_paren_expr(&mut self) -> Result<Vec<CTok>, String> {
        if !self.is_sym("(") {
            return Err("expected '('".to_string());
        }
        let close = matching(&self.toks, self.pos, "(", ")").ok_or_else(|| "unclosed '('".to_string())?;
        let inner = self.toks[self.pos + 1..close].to_vec();
        self.pos = close + 1;
        Ok(inner)
    }

    fn take_stmt_tokens(&mut self) -> Result<Vec<CTok>, String> {
        let start = self.pos;
        let mut depth = 0i32;
        while self.pos < self.toks.len() {
            let t = &self.toks[self.pos];
            if sym(Some(t), "(") || sym(Some(t), "[") || sym(Some(t), "{") {
                depth += 1;
            } else if sym(Some(t), ")") || sym(Some(t), "]") || sym(Some(t), "}") {
                depth -= 1;
            }
            if depth == 0 && sym(Some(t), ";") {
                let out = self.toks[start..self.pos].to_vec();
                self.pos += 1;
                return Ok(out);
            }
            if depth == 0 && (sym(Some(t), "{") || sym(Some(t), "}")) {
                return Err("expected ';' before block".to_string());
            }
            self.pos += 1;
        }
        Err("statement is missing ';'".to_string())
    }

    fn expr(&mut self, tokens: &[CTok]) -> Result<String, String> {
        translate_expr(tokens, &mut self.cx)
    }

    fn statement_from_tokens(&mut self, toks: &[CTok]) -> Result<(), String> {
        if toks.is_empty() {
            return Ok(());
        }
        let save_toks = std::mem::replace(&mut self.toks, toks.to_vec());
        let save_pos = std::mem::replace(&mut self.pos, 0);
        let r = self.simple_statement();
        self.toks = save_toks;
        self.pos = save_pos;
        r
    }

    fn simple_statement(&mut self) -> Result<(), String> {
        // ++x / --x / x++ / x--
        if self.is_sym("++") || self.is_sym("--") {
            let op = if self.is_sym("++") { "+=" } else { "-=" };
            self.pos += 1;
            let name = word(self.peek()).ok_or_else(|| "increment needs a variable".to_string())?.to_string();
            if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err("bad increment target".to_string());
            }
            self.pos += 1;
            self.skip_semi();
            self.emit(format!("{} {op} 1", name.to_ascii_lowercase()));
            return Ok(());
        }
        if let Some(first) = word(self.peek()).map(|s| s.to_string()) {
            // name++ / name--
            if sym(self.toks.get(self.pos + 1), "++") || sym(self.toks.get(self.pos + 1), "--") {
                let op = if sym(self.toks.get(self.pos + 1), "++") { "+=" } else { "-=" };
                self.pos += 2;
                self.skip_semi();
                self.emit(format!("{} {op} 1", first.to_ascii_lowercase()));
                return Ok(());
            }
            // Assignment.
            if let Some(op_tok) = self.toks.get(self.pos + 1) {
                if let CKind::Sym(s) = &op_tok.kind {
                    if matches!(s.as_str(), "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=") {
                        let name = first.to_ascii_lowercase();
                        let op = s.clone();
                        let rhs = self.toks[self.pos + 2..].to_vec();
                        if rhs.is_empty() {
                            return Err("assignment has no value".to_string());
                        }
                        let value = self.expr(&rhs)?;
                        self.emit(format!("{name} {op} {value}"));
                        return Ok(());
                    }
                }
            }
        }

        // Declaration detection.
        let mut i = 0usize;
        let mut saw_type = false;
        while i < self.toks.len() {
            if let CKind::Word(w) = &self.toks[i].kind {
                if is_type_word(w) {
                    saw_type = true;
                    i += 1;
                    // unsigned long, long int and similar pairs.
                    if matches!(w.as_str(), "unsigned" | "signed" | "long" | "short") {
                        if let Some(CTok { kind: CKind::Word(n), .. }) = self.toks.get(i) {
                            if is_type_word(n) && !matches!(n.as_str(), "const" | "static") {
                                i += 1;
                            }
                        }
                    }
                    continue;
                }
            }
            break;
        }
        if i == 0 && saw_type {
            i = 1;
        }
        if !saw_type {
            // User-defined type: "TypeName name ..." where both are words.
            if let (Some(CTok { kind: CKind::Word(t), .. }), Some(CTok { kind: CKind::Word(n), .. })) =
                (self.toks.get(0), self.toks.get(1))
            {
                if t.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false) && !n.is_empty() {
                    i = 1;
                    saw_type = true;
                }
            }
        }
        if saw_type && i < self.toks.len() {
            let rest = self.toks[i..].to_vec();
            // Pointer or array declarations are not supported.
            if sym(rest.first(), "*") || rest.iter().any(|t| sym(Some(t), "[")) {
                return Err("pointer and array declarations are not supported".to_string());
            }
            let decls = split_top(&rest, ",");
            let mut wrote = false;
            for d in decls {
                let name = word(d.first()).ok_or_else(|| "declaration has no variable name".to_string())?.to_string();
                let name = name.to_ascii_lowercase();
                if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    return Err("bad variable name".to_string());
                }
                let init = if sym(d.get(1), "=") {
                    let expr_toks = &d[2..];
                    if expr_toks.is_empty() {
                        return Err("declaration initializer is empty".to_string());
                    }
                    self.expr(expr_toks)?
                } else if d.len() == 1 {
                    "0".to_string()
                } else {
                    return Err("unsupported declarator".to_string());
                };
                self.emit(format!("hold {name} = {init}"));
                wrote = true;
            }
            if wrote {
                return Ok(());
            }
        }

        // Plain expression statement.
        let all = self.toks.clone();
        let value = self.expr(&all)?;
        if !value.trim().is_empty() {
            self.emit(value);
        }
        Ok(())
    }

    fn translate_substatement(&mut self) -> Result<Vec<String>, String> {
        let saved_len = self.lines.len();
        if self.is_sym("{") {
            self.pos += 1;
            self.indent += 1;
            while self.pos < self.toks.len() && !self.is_sym("}") {
                self.statement()?;
            }
            if !self.is_sym("}") {
                return Err("block is missing '}'".to_string());
            }
            self.pos += 1;
            self.indent -= 1;
        } else {
            self.indent += 1;
            self.statement()?;
            self.indent -= 1;
        }
        Ok(self.lines.drain(saved_len..).collect())
    }

    fn emit_block_vec(&mut self, header: &str, body: Vec<String>, else_body: Option<Vec<String>>) {
        self.emit(header.to_string());
        for line in body {
            self.lines.push(line);
        }
        if let Some(eb) = else_body {
            self.emit("} else {");
            for line in eb {
                self.lines.push(line);
            }
        }
        self.emit("}");
    }

    fn try_wire_begin(&mut self) -> Result<bool, String> {
        // Wire . beginTransmission ( ... )
        if !(self.is_word("Wire") && sym(self.toks.get(self.pos + 1), ".")) {
            return Ok(false);
        }
        let member = match word(self.toks.get(self.pos + 2)) {
            Some(m) => m.to_string(),
            None => return Ok(false),
        };
        if member.eq_ignore_ascii_case("begin") && sym(self.toks.get(self.pos + 3), "(") {
            let close = matching(&self.toks, self.pos + 3, "(", ")").ok_or_else(|| "unclosed Wire.begin( )".to_string())?;
            self.pos = close + 1;
            self.skip_semi();
            self.emit("wire(D4, D5, 100k)");
            return Ok(true);
        }
        if member.eq_ignore_ascii_case("beginTransmission") {
            self.pos += 3;
            let addr_toks = self.take_paren_expr()?;
            let addr = self.expr(&addr_toks)?;
            self.skip_semi();
            // Collect Wire.write(...) statements.
            let mut writes: Vec<String> = Vec::new();
            loop {
                if !(self.is_word("Wire") && sym(self.toks.get(self.pos + 1), ".")) {
                    return Err("Wire.beginTransmission must be followed by Wire.write(...), Wire.endTransmission()".to_string());
                }
                let m = word(self.toks.get(self.pos + 2)).unwrap_or("").to_ascii_lowercase();
                if m == "write" {
                    self.pos += 3;
                    let w_toks = self.take_paren_expr()?;
                    let w = self.expr(&w_toks)?;
                    self.skip_semi();
                    writes.push(w);
                    continue;
                }
                if m == "endtransmission" {
                    self.pos += 3;
                    let end_toks = self.take_paren_expr()?;
                    if !end_toks.is_empty() {
                        // Stop bit argument is ignored on S6F0M.
                    }
                    self.skip_semi();
                    break;
                }
                return Err("Wire.write(...) or Wire.endTransmission() expected".to_string());
            }
            // Optional repeated START + read.
            let mut request: Option<String> = None;
            if self.is_word("Wire") && sym(self.toks.get(self.pos + 1), ".") {
                if word(self.toks.get(self.pos + 2)).map(|m| m.eq_ignore_ascii_case("requestFrom")).unwrap_or(false) {
                    self.pos += 3;
                    let req_toks = self.take_paren_expr()?;
                    let req_args = split_top(&req_toks, ",");
                    if req_args.len() < 2 {
                        return Err("Wire.requestFrom needs address and count".to_string());
                    }
                    request = Some(self.expr(&req_args[1])?);
                    self.skip_semi();
                }
            }
            if let Some(count) = request {
                if writes.is_empty() {
                    let var = format!("__wire{}", self.wire_seq);
                    self.wire_seq += 1;
                    self.emit(format!("hold {var} = hear({addr}, {count})"));
                    self.cx.wire_var = Some(var);
                    self.cx.wire_idx = 0;
                } else {
                    if writes.len() > 1 {
                        // Extra bytes before a read are rare; keep the first register byte.
                    }
                    let reg = &writes[0];
                    let var = format!("__wire{}", self.wire_seq);
                    self.wire_seq += 1;
                    self.emit(format!("hold {var} = fetch({addr}, {reg}, {count})"));
                    self.cx.wire_var = Some(var);
                    self.cx.wire_idx = 0;
                }
            } else if writes.is_empty() {
                return Err("Wire.beginTransmission without Wire.write bytes is not supported".to_string());
            } else {
                self.emit(format!("tell({}, {})", addr, writes.join(", ")));
            }
            return Ok(true);
        }
        if member.eq_ignore_ascii_case("requestFrom") {
            self.pos += 3;
            let req_toks = self.take_paren_expr()?;
            let req_args = split_top(&req_toks, ",");
            if req_args.len() < 2 {
                return Err("Wire.requestFrom needs address and count".to_string());
            }
            let addr = self.expr(&req_args[0])?;
            let count = self.expr(&req_args[1])?;
            self.skip_semi();
            let var = format!("__wire{}", self.wire_seq);
            self.wire_seq += 1;
            self.emit(format!("hold {var} = hear({addr}, {count})"));
            self.cx.wire_var = Some(var);
            self.cx.wire_idx = 0;
            return Ok(true);
        }
        Ok(false)
    }

    fn statement(&mut self) -> Result<(), String> {
        if self.pos >= self.toks.len() {
            return Ok(());
        }
        if self.is_sym(";") {
            self.pos += 1;
            return Ok(());
        }
        if self.is_sym("{") {
            self.pos += 1;
            while self.pos < self.toks.len() && !self.is_sym("}") {
                self.statement()?;
            }
            if !self.is_sym("}") {
                return Err("block is missing '}'".to_string());
            }
            self.pos += 1;
            return Ok(());
        }
        if self.is_word("return") {
            self.pos += 1;
            let rest = self.take_stmt_tokens()?;
            if rest.is_empty() {
                self.emit("give");
            } else {
                let v = self.expr(&rest)?;
                self.emit(format!("give {v}"));
            }
            return Ok(());
        }
        if self.is_word("break") {
            self.pos += 1;
            self.skip_semi();
            self.emit("halt");
            return Ok(());
        }
        if self.is_word("continue") {
            self.pos += 1;
            self.skip_semi();
            self.emit("skip");
            return Ok(());
        }
        if self.is_word("if") {
            self.pos += 1;
            let cond_toks = self.take_paren_expr()?;
            let cond = self.expr(&cond_toks)?;
            let body = self.translate_substatement()?;
            let else_body = if self.is_word("else") {
                self.pos += 1;
                Some(self.translate_substatement()?)
            } else {
                None
            };
            let pad = "  ".repeat(self.indent);
            self.lines.push(format!("{pad}when {cond} {{"));
            for l in body {
                self.lines.push(l);
            }
            if let Some(eb) = else_body {
                self.lines.push(format!("{pad}}} else {{"));
                for l in eb {
                    self.lines.push(l);
                }
            }
            self.lines.push(format!("{pad}}}"));
            return Ok(());
        }
        if self.is_word("while") {
            self.pos += 1;
            let cond_toks = self.take_paren_expr()?;
            let cond = self.expr(&cond_toks)?;
            let body = self.translate_substatement()?;
            self.emit_block_vec(&format!("during {cond} {{"), body, None);
            return Ok(());
        }
        if self.is_word("for") {
            return Err("for loops are not supported; rewrite as a while loop".to_string());
        }
        if let Some(w) = word(self.peek()) {
            if matches!(w, "switch" | "do" | "goto" | "case" | "default" | "try" | "delete" | "new" | "typedef" | "template" | "struct" | "class") {
                return Err(format!("'{w}' is not supported"));
            }
        }
        // Serial.print / println.
        if word(self.peek()).map(|w| w.eq_ignore_ascii_case("Serial")).unwrap_or(false) && sym(self.toks.get(self.pos + 1), ".") {
            let m = word(self.toks.get(self.pos + 2)).unwrap_or("").to_ascii_lowercase();
            if m == "print" || m == "println" {
                self.pos += 3;
                let args_toks = self.take_paren_expr()?;
                let args = split_top(&args_toks, ",");
                let mut vals = Vec::new();
                for a in args {
                    if !a.is_empty() {
                        vals.push(self.expr(&a)?);
                    }
                }
                self.skip_semi();
                self.emit(format!("yell({})", vals.join(", ")));
                return Ok(());
            }
            return Err(format!("Serial.{m} is not supported; use Serial.print/println"));
        }
        if self.try_wire_begin()? {
            return Ok(());
        }
        let stmt = self.take_stmt_tokens()?;
        self.statement_from_tokens(&stmt)
    }

    fn function(&mut self, params: &[String]) -> Result<Vec<String>, String> {
        for p in params {
            // Parameters become normal S6F0M names; shadowing is not attempted.
            let _ = p;
        }
        self.indent = 1;
        while self.pos < self.toks.len() {
            self.statement()?;
        }
        Ok(std::mem::take(&mut self.lines))
    }
}

fn param_names(params: &[CTok]) -> Result<Vec<String>, String> {
    if params.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for group in split_top(params, ",") {
        // Ignore a default value after '='.
        let before_eq: Vec<CTok> = group.iter().take_while(|t| !sym(Some(t), "=")).cloned().collect();
        if before_eq.is_empty() {
            continue;
        }
        if before_eq.len() == 1 && word(before_eq.first()).map(|w| w == "void").unwrap_or(false) {
            continue;
        }
        if before_eq.iter().any(|t| sym(Some(t), "[") || sym(Some(t), "*") || sym(Some(t), "&")) {
            return Err("pointer, reference and array parameters are not supported".to_string());
        }
        let name = before_eq
            .iter()
            .rev()
            .find_map(|t| match &t.kind {
                CKind::Word(w) => Some(w.clone()),
                _ => None,
            })
            .ok_or_else(|| "parameter has no name".to_string())?;
        let lname = name.to_ascii_lowercase();
        if is_type_word(&lname) {
            return Err("parameter needs a name, not only a type".to_string());
        }
        out.push(lname);
    }
    Ok(out)
}

fn gather_files(path: &Path) -> Result<Vec<PathBuf>, String> {
    if path.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }
    let mut files = Vec::new();
    let entries = fs::read_dir(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if matches!(ext.as_str(), "h" | "hpp" | "cpp" | "cc" | "cxx" | "ino") {
            files.push(p);
        }
    }
    files.sort();
    if files.is_empty() {
        return Err(format!("no Arduino/C++ source files found in {}", path.display()));
    }
    Ok(files)
}

/// Convert an Arduino library directory or a `.ino` sketch to S6F0M.
pub fn convert_path(path: &Path, name: Option<&str>) -> Result<ConvertResult, String> {
    let files = gather_files(path)?;
    let is_sketch = files.iter().any(|f| f.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("ino")).unwrap_or(false));
    let default_name = if path.is_dir() {
        path.file_name().and_then(|s| s.to_str()).unwrap_or("Fog").to_string()
    } else {
        path.file_stem().and_then(|s| s.to_str()).unwrap_or("Fog").to_string()
    };
    let fog_name = name.map(|s| s.to_string()).unwrap_or(default_name);
    let mut warnings = Vec::new();
    let mut funcs: Vec<CFunc> = Vec::new();
    let mut macros: HashMap<String, String> = HashMap::new();
    for file in &files {
        let src = fs::read_to_string(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let (clean, file_macros) = prepare_source(&src);
        for (k, v) in file_macros {
            macros.entry(k).or_insert(v);
        }
        let toks = tokenize(&clean);
        for f in extract_functions(&toks, &file.display().to_string()) {
            // Later definitions (usually .cpp) replace earlier declarations (.h).
            if let Some(pos) = funcs.iter().position(|x| x.raw_name.eq_ignore_ascii_case(&f.raw_name)) {
                funcs[pos] = f;
            } else {
                funcs.push(f);
            }
        }
    }

    let mut converted = Vec::new();
    let mut skipped = Vec::new();
    let mut rendered: Vec<(String, Vec<String>, Vec<String>)> = Vec::new();
    for f in &funcs {
        let method = f.raw_name.to_ascii_lowercase();
        if method == "setup" || method == "loop" {
            continue;
        }
        if !method.chars().all(|c| c.is_ascii_lowercase() && c.is_ascii_alphanumeric()) || method.is_empty() {
            skipped.push(format!("{} (name is not one word)", f.raw_name));
            continue;
        }
        let params = match param_names(&f.params) {
            Ok(p) => p,
            Err(e) => {
                skipped.push(format!("{method} ({e})"));
                continue;
            }
        };
        let mut tr = Translator::new(f.body.clone(), &macros);
        match tr.function(&params) {
            Ok(lines) => {
                converted.push(method.clone());
                rendered.push((method, params, lines));
            }
            Err(e) => skipped.push(format!("{method} ({e})")),
        }
    }

    let mut source = String::new();
    source.push_str("# Generated by s6f0m convert. Review before flashing.\n");
    source.push_str("# Supported C++ subset: register I2C via Wire, Serial.print/println, pin/delay/analog helpers,\n");
    source.push_str("# local declarations, assignments, if/else, while, return. Class fields and arbitrary C++\n");
    source.push_str("# are not converted; unsupported functions are listed as skipped warnings.\n");
    if is_sketch {
        source.push_str("# Sketch converted to State/Pool; check pin names if numeric Arduino pins were used.\n");
        let setup = funcs.iter().find(|f| f.raw_name.eq_ignore_ascii_case("setup"));
        let pool = funcs.iter().find(|f| f.raw_name.eq_ignore_ascii_case("loop"));
        if setup.is_none() && pool.is_none() {
            return Err("sketch has no setup() or loop() function".to_string());
        }
        for (which, func) in [("State", setup), ("Pool", pool)] {
            if let Some(f) = func {
                let params = param_names(&f.params)?;
                if !params.is_empty() {
                    warnings.push(format!("{which}: setup/loop parameters are ignored"));
                }
                let mut tr = Translator::new(f.body.clone(), &macros);
                match tr.function(&[]) {
                    Ok(lines) => {
                        source.push_str(&format!("\n{which} {{\n"));
                        for l in lines {
                            source.push_str(&l);
                            source.push('\n');
                        }
                        source.push_str("}\n");
                    }
                    Err(e) => {
                        warnings.push(format!("{which} was not converted: {e}"));
                        source.push_str(&format!("\n{which} {{\n  # skipped: {e}\n}}\n"));
                    }
                }
            }
        }
    } else {
        source.push_str(&format!("\nFog {fog_name} {{\n"));
        for (method, params, lines) in &rendered {
            source.push_str(&format!("  craft {method}({}) {{\n", params.join(", ")));
            for l in lines {
                source.push_str(l);
                source.push('\n');
            }
            source.push_str("  }\n");
        }
        if rendered.is_empty() {
            source.push_str("  # No functions could be converted. See warnings from s6f0m convert.\n");
        }
        source.push_str("}\n");
    }
    for s in &skipped {
        warnings.push(format!("skipped {s}"));
    }
    Ok(ConvertResult {
        fog_name,
        source,
        warnings,
        converted,
        skipped,
        is_sketch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_expression_rewrite() {
        let mut macros = HashMap::new();
        macros.insert("ADDR".to_string(), "0x76".to_string());
        let toks = tokenize("(uint8_t)(ADDR + 1) & 0x0F");
        let mut cx = ExprCtx { macros: &macros, wire_var: None, wire_idx: 0 };
        let s = translate_expr(&toks, &mut cx).unwrap();
        assert!(s.contains("(0x76)"));
        assert!(s.contains("&"));
    }
}
