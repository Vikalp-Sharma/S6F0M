//! Recursive-descent parser for S6F0M.

use crate::ast::*;
use crate::lexer::{lex, Tok, Token};

#[derive(Clone, Debug)]
pub struct PError {
    pub line: u32,
    pub col: u32,
    pub msg: String,
}

impl PError {
    fn new(line: u32, col: u32, msg: impl Into<String>) -> Self {
        PError { line, col, msg: msg.into() }
    }
}

pub fn parse_source(source: &str) -> Result<Program, PError> {
    let tokens = lex(source).map_err(|e| PError::new(e.line, e.col, e.msg))?;
    let mut p = Parser { tokens, pos: 0 };
    p.parse_program()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

fn is_reserved(word: &str) -> bool {
    matches!(
        word,
        "state" | "setup" | "start" | "begin" | "pool" | "forever" | "fog" | "use"
            | "hold" | "let" | "var" | "craft" | "fn" | "func" | "def" | "set"
            | "when" | "if" | "else" | "elif" | "otherwise" | "ring" | "repeat"
            | "as" | "during" | "while" | "until" | "loop" | "halt" | "break"
            | "skip" | "continue" | "give" | "return" | "true" | "false" | "on" | "off"
            | "and" | "or" | "not" | "look" | "drive" | "rise" | "fall"
    )
}

fn is_simple_function_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric())
}

fn is_var_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_') && !is_reserved(name)
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_at(&self, off: usize) -> &Token {
        &self.tokens[(self.pos + off).min(self.tokens.len() - 1)]
    }

    fn advance(&mut self) -> Token {
        let t = self.peek().clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn err<T>(&self, msg: impl Into<String>) -> Result<T, PError> {
        let t = self.peek();
        Err(PError::new(t.line, t.col, msg))
    }

    fn err_at<T>(&self, line: u32, col: u32, msg: impl Into<String>) -> Result<T, PError> {
        Err(PError::new(line, col, msg))
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(&self.peek().kind, Tok::Word(w) if w.eq_ignore_ascii_case(word))
    }

    fn eat_word(&mut self, word: &str) -> bool {
        if self.is_word(word) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: &Tok, what: &str) -> Result<Token, PError> {
        if &self.peek().kind == kind {
            Ok(self.advance())
        } else {
            self.err(format!("expected {what}, found {}", describe(&self.peek().kind)))
        }
    }

    fn expect_word(&mut self, word: &str) -> Result<Token, PError> {
        if self.is_word(word) {
            Ok(self.advance())
        } else {
            self.err(format!("expected '{word}', found {}", describe(&self.peek().kind)))
        }
    }

    fn take_name(&mut self, what: &str) -> Result<(String, Sp), PError> {
        let tok = self.advance();
        match tok.kind {
            Tok::Word(w) => {
                let lw = w.to_ascii_lowercase();
                if is_reserved(&lw) {
                    return self.err_at(tok.line, tok.col, format!("'{w}' is a keyword and cannot be a {what} name"));
                }
                if !is_var_name(&lw) {
                    return self.err_at(tok.line, tok.col, format!("bad {what} name '{w}'"));
                }
                Ok((lw, Sp { line: tok.line, col: tok.col }))
            }
            other => self.err_at(tok.line, tok.col, format!("expected {what} name, found {}", describe(&other))),
        }
    }

    fn take_func_name(&mut self, what: &str) -> Result<(String, Sp), PError> {
        let (name, sp) = self.take_name(what)?;
        if !is_simple_function_name(&name) {
            return self.err_at(
                sp.line,
                sp.col,
                format!("{what} name '{name}' must be one word: letters and digits only, no underscore"),
            );
        }
        Ok((name, sp))
    }

    fn parse_program(&mut self) -> Result<Program, PError> {
        let mut items = Vec::new();
        while self.peek().kind != Tok::Eof {
            items.push(self.parse_item(false)?);
        }
        Ok(Program { items })
    }

    fn parse_item(&mut self, in_fog: bool) -> Result<Item, PError> {
        let t = self.peek().clone();
        let word = match &t.kind {
            Tok::Word(w) => w.to_ascii_lowercase(),
            other => return self.err(format!("expected State/Start, Pool/Loop, Fog, use, hold or craft, found {}", describe(other))),
        };
        let sp = Sp { line: t.line, col: t.col };
        match word.as_str() {
            "use" => {
                self.advance();
                let (name, _) = self.take_name("Fog")?;
                Ok(Item::Use(name, sp))
            }
            "fog" => {
                if in_fog {
                    return self.err("Fog cannot be declared inside another Fog");
                }
                self.advance();
                let (name, _) = self.take_func_name("Fog")?;
                self.expect(&Tok::LBrace, "'{' after Fog name")?;
                let mut items = Vec::new();
                while self.peek().kind != Tok::RBrace {
                    if self.peek().kind == Tok::Eof {
                        return self.err("Fog is missing its closing '}'");
                    }
                    items.push(self.parse_item(true)?);
                }
                self.advance();
                Ok(Item::Fog { name, items, sp })
            }
            "hold" | "let" | "var" => {
                self.advance();
                let (name, nsp) = self.take_name("variable")?;
                let init = if self.peek().kind == Tok::Eq {
                    self.advance();
                    Some(self.parse_expr()?)
                } else {
                    None
                };
                Ok(Item::Global { name, init, sp: nsp })
            }
            "craft" | "fn" | "func" | "def" => {
                self.advance();
                let (name, fsp) = self.take_func_name("craft")?;
                self.expect(&Tok::LParen, "'(' after craft name")?;
                let mut params = Vec::new();
                if self.peek().kind != Tok::RParen {
                    loop {
                        let (p, psp) = self.take_name("parameter")?;
                        if params.contains(&p) {
                            return self.err_at(psp.line, psp.col, format!("duplicate parameter '{p}'"));
                        }
                        params.push(p);
                        if self.peek().kind == Tok::Comma {
                            self.advance();
                            continue;
                        }
                        break;
                    }
                }
                self.expect(&Tok::RParen, "')' after parameters")?;
                let body = self.parse_block()?;
                Ok(Item::Craft { name, params, body, sp: fsp })
            }
            "state" | "setup" | "start" | "begin" | "pool" | "forever" => {
                let is_state = matches!(word.as_str(), "state" | "setup" | "start" | "begin");
                if in_fog {
                    return self.err(format!("{} cannot be inside a Fog", if is_state { "State" } else { "Pool" }));
                }
                self.advance();
                let body = self.parse_block()?;
                if is_state {
                    Ok(Item::State { body, sp })
                } else {
                    Ok(Item::Pool { body, sp })
                }
            }
            _ => self.err(format!("unexpected '{}' at top level", describe(&t.kind))),
        }
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, PError> {
        self.expect(&Tok::LBrace, "'{'")?;
        let mut stmts = Vec::new();
        while self.peek().kind != Tok::RBrace {
            if self.peek().kind == Tok::Eof {
                return self.err("block is missing its closing '}'");
            }
            stmts.push(self.parse_stmt()?);
        }
        self.advance();
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, PError> {
        let t = self.peek().clone();
        let sp = Sp { line: t.line, col: t.col };
        if let Tok::Word(w) = &t.kind {
            let lw = w.to_ascii_lowercase();
            match lw.as_str() {
                "hold" | "let" | "var" => {
                    self.advance();
                    let (name, nsp) = self.take_name("variable")?;
                    let init = if self.peek().kind == Tok::Eq {
                        self.advance();
                        Some(self.parse_expr()?)
                    } else {
                        None
                    };
                    return Ok(Stmt::new(StmtKind::Hold { name, init }, nsp));
                }
                "set" => {
                    self.advance();
                    let (name, nsp) = self.take_name("variable")?;
                    let op = self.parse_assign_op()?;
                    let value = self.parse_expr()?;
                    return Ok(Stmt::new(StmtKind::Assign { name, op, value }, nsp));
                }
                "when" | "if" => {
                    self.advance();
                    let cond = self.parse_expr()?;
                    let then_body = self.parse_block()?;
                    let mut elifs = Vec::new();
                    let mut else_body = None;
                    loop {
                        if self.is_word("elif") {
                            let et = self.advance();
                            let ec = self.parse_expr()?;
                            let eb = self.parse_block()?;
                            elifs.push((ec, eb, Sp { line: et.line, col: et.col }));
                        } else if self.is_word("otherwise") {
                            self.advance();
                            else_body = Some(self.parse_block()?);
                            break;
                        } else if self.is_word("else") {
                            let et = self.advance();
                            if self.is_word("when") || self.is_word("if") {
                                self.advance();
                                let ec = self.parse_expr()?;
                                let eb = self.parse_block()?;
                                elifs.push((ec, eb, Sp { line: et.line, col: et.col }));
                            } else {
                                else_body = Some(self.parse_block()?);
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    return Ok(Stmt::new(StmtKind::When { cond, then_body, elifs, else_body }, sp));
                }
                "ring" | "repeat" => {
                    self.advance();
                    let count = self.parse_expr()?;
                    let var = if self.eat_word("as") {
                        Some(self.take_name("loop counter")?.0)
                    } else {
                        None
                    };
                    let body = self.parse_block()?;
                    return Ok(Stmt::new(StmtKind::Ring { count, var, body }, sp));
                }
                "during" | "while" => {
                    self.advance();
                    let cond = self.parse_expr()?;
                    let body = self.parse_block()?;
                    return Ok(Stmt::new(StmtKind::During { cond, body }, sp));
                }
                "until" => {
                    self.advance();
                    let t = self.peek().clone();
                    let cond = self.parse_expr()?;
                    let neg = Expr::new(
                        ExprKind::Unary { op: UnOp::Not, expr: Box::new(cond) },
                        Sp { line: t.line, col: t.col },
                    );
                    let body = self.parse_block()?;
                    return Ok(Stmt::new(StmtKind::During { cond: neg, body }, sp));
                }
                "loop" => {
                    self.advance();
                    let body = self.parse_block()?;
                    let cond = Expr::new(ExprKind::Num(1.0), sp);
                    return Ok(Stmt::new(StmtKind::During { cond, body }, sp));
                }
                "halt" | "break" => {
                    self.advance();
                    return Ok(Stmt::new(StmtKind::Halt, sp));
                }
                "skip" | "continue" => {
                    self.advance();
                    return Ok(Stmt::new(StmtKind::Skip, sp));
                }
                "give" | "return" => {
                    self.advance();
                    let value = if matches!(self.peek().kind, Tok::RBrace | Tok::Eof) {
                        None
                    } else {
                        Some(self.parse_expr()?)
                    };
                    return Ok(Stmt::new(StmtKind::Give(value), sp));
                }
                _ => {}
            }
        }
        // Assignment: word followed by = or a compound assignment.
        if let Tok::Word(w) = &t.kind {
            let lw = w.to_ascii_lowercase();
            if is_var_name(&lw) && is_assign_tok(&self.peek_at(1).kind) {
                let (name, nsp) = self.take_name("variable")?;
                let op = self.parse_assign_op()?;
                let value = self.parse_expr()?;
                return Ok(Stmt::new(StmtKind::Assign { name, op, value }, nsp));
            }
            // Easy increment / decrement statements: x++ and x--.
            if is_var_name(&lw) && matches!(self.peek_at(1).kind, Tok::PlusPlus | Tok::MinusMinus) {
                let (name, nsp) = self.take_name("variable")?;
                let op_tok = self.advance();
                let op = if op_tok.kind == Tok::PlusPlus { AssignOp::Add } else { AssignOp::Sub };
                let value = Expr::new(ExprKind::Num(1.0), Sp { line: op_tok.line, col: op_tok.col });
                return Ok(Stmt::new(StmtKind::Assign { name, op, value }, nsp));
            }
        }
        let expr = self.parse_expr()?;
        Ok(Stmt::new(StmtKind::Expr(expr), sp))
    }

    fn parse_assign_op(&mut self) -> Result<AssignOp, PError> {
        let tok = self.advance();
        Ok(match tok.kind {
            Tok::Eq => AssignOp::Set,
            Tok::PlusEq => AssignOp::Add,
            Tok::MinusEq => AssignOp::Sub,
            Tok::StarEq => AssignOp::Mul,
            Tok::SlashEq => AssignOp::Div,
            Tok::PercentEq => AssignOp::Mod,
            Tok::AmpEq => AssignOp::BitAnd,
            Tok::PipeEq => AssignOp::BitOr,
            Tok::CaretEq => AssignOp::BitXor,
            Tok::ShlEq => AssignOp::Shl,
            Tok::ShrEq => AssignOp::Shr,
            other => return self.err_at(tok.line, tok.col, format!("expected assignment operator, found {}", describe(&other))),
        })
    }

    fn parse_expr(&mut self) -> Result<Expr, PError> {
        self.parse_or()
    }

    fn binary(&self, op: BinOp, left: Expr, right: Expr, sp: Sp) -> Expr {
        Expr::new(ExprKind::Binary { op, left: Box::new(left), right: Box::new(right) }, sp)
    }

    fn parse_or(&mut self) -> Result<Expr, PError> {
        let mut left = self.parse_and()?;
        while self.is_word("or") || self.peek().kind == Tok::OrOr {
            let t = self.advance();
            let right = self.parse_and()?;
            left = self.binary(BinOp::Or, left, right, Sp { line: t.line, col: t.col });
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, PError> {
        let mut left = self.parse_equality()?;
        while self.is_word("and") || self.peek().kind == Tok::AndAnd {
            let t = self.advance();
            let right = self.parse_equality()?;
            left = self.binary(BinOp::And, left, right, Sp { line: t.line, col: t.col });
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> Result<Expr, PError> {
        let mut left = self.parse_comparison()?;
        loop {
            let op = match self.peek().kind {
                Tok::EqEq => BinOp::Eq,
                Tok::NotEq => BinOp::Ne,
                _ => break,
            };
            let t = self.advance();
            let right = self.parse_comparison()?;
            left = self.binary(op, left, right, Sp { line: t.line, col: t.col });
        }
        Ok(left)
    }

    fn parse_comparison(&mut self) -> Result<Expr, PError> {
        let mut left = self.parse_bitor()?;
        loop {
            let op = match self.peek().kind {
                Tok::Lt => BinOp::Lt,
                Tok::Le => BinOp::Le,
                Tok::Gt => BinOp::Gt,
                Tok::Ge => BinOp::Ge,
                _ => break,
            };
            let t = self.advance();
            let right = self.parse_bitor()?;
            left = self.binary(op, left, right, Sp { line: t.line, col: t.col });
        }
        Ok(left)
    }

    fn parse_bitor(&mut self) -> Result<Expr, PError> {
        let mut left = self.parse_bitxor()?;
        while self.peek().kind == Tok::Pipe {
            let t = self.advance();
            let right = self.parse_bitxor()?;
            left = self.binary(BinOp::BitOr, left, right, Sp { line: t.line, col: t.col });
        }
        Ok(left)
    }

    fn parse_bitxor(&mut self) -> Result<Expr, PError> {
        let mut left = self.parse_bitand()?;
        while self.peek().kind == Tok::Caret {
            let t = self.advance();
            let right = self.parse_bitand()?;
            left = self.binary(BinOp::BitXor, left, right, Sp { line: t.line, col: t.col });
        }
        Ok(left)
    }

    fn parse_bitand(&mut self) -> Result<Expr, PError> {
        let mut left = self.parse_shift()?;
        while self.peek().kind == Tok::Amp {
            let t = self.advance();
            let right = self.parse_shift()?;
            left = self.binary(BinOp::BitAnd, left, right, Sp { line: t.line, col: t.col });
        }
        Ok(left)
    }

    fn parse_shift(&mut self) -> Result<Expr, PError> {
        let mut left = self.parse_add()?;
        loop {
            let op = match self.peek().kind {
                Tok::Shl => BinOp::Shl,
                Tok::Shr => BinOp::Shr,
                _ => break,
            };
            let t = self.advance();
            let right = self.parse_add()?;
            left = self.binary(op, left, right, Sp { line: t.line, col: t.col });
        }
        Ok(left)
    }

    fn parse_add(&mut self) -> Result<Expr, PError> {
        let mut left = self.parse_mul()?;
        loop {
            let op = match self.peek().kind {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => break,
            };
            let t = self.advance();
            let right = self.parse_mul()?;
            left = self.binary(op, left, right, Sp { line: t.line, col: t.col });
        }
        Ok(left)
    }

    fn parse_mul(&mut self) -> Result<Expr, PError> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek().kind {
                Tok::Star => BinOp::Mul,
                Tok::Slash => BinOp::Div,
                Tok::Percent => BinOp::Mod,
                _ => break,
            };
            let t = self.advance();
            let right = self.parse_unary()?;
            left = self.binary(op, left, right, Sp { line: t.line, col: t.col });
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, PError> {
        let t = self.peek().clone();
        let sp = Sp { line: t.line, col: t.col };
        if t.kind == Tok::Minus {
            self.advance();
            let e = self.parse_unary()?;
            return Ok(Expr::new(ExprKind::Unary { op: UnOp::Neg, expr: Box::new(e) }, sp));
        }
        if t.kind == Tok::Plus {
            self.advance();
            return self.parse_unary();
        }
        if t.kind == Tok::Tilde {
            self.advance();
            let e = self.parse_unary()?;
            return Ok(Expr::new(ExprKind::Unary { op: UnOp::BitNot, expr: Box::new(e) }, sp));
        }
        if t.kind == Tok::Bang || self.is_word("not") {
            self.advance();
            let e = self.parse_unary()?;
            return Ok(Expr::new(ExprKind::Unary { op: UnOp::Not, expr: Box::new(e) }, sp));
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<Expr, PError> {
        let mut expr = self.parse_primary()?;
        while self.peek().kind == Tok::LBracket {
            let t = self.advance();
            let index = self.parse_expr()?;
            self.expect(&Tok::RBracket, "']' after index")?;
            expr = Expr::new(ExprKind::Index { base: Box::new(expr), index: Box::new(index) }, Sp { line: t.line, col: t.col });
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, PError> {
        let t = self.advance();
        let sp = Sp { line: t.line, col: t.col };
        match t.kind {
            Tok::Num(n) => Ok(Expr::new(ExprKind::Num(n), sp)),
            Tok::Str(s) => Ok(Expr::new(ExprKind::Str(s), sp)),
            Tok::LParen => {
                let e = self.parse_expr()?;
                self.expect(&Tok::RParen, "')' after expression")?;
                Ok(e)
            }
            Tok::LBracket => {
                let mut items = Vec::new();
                if self.peek().kind != Tok::RBracket {
                    loop {
                        items.push(self.parse_expr()?);
                        if self.peek().kind == Tok::Comma {
                            self.advance();
                            if self.peek().kind == Tok::RBracket {
                                break;
                            }
                            continue;
                        }
                        break;
                    }
                }
                self.expect(&Tok::RBracket, "']' after list")?;
                Ok(Expr::new(ExprKind::List(items), sp))
            }
            Tok::Word(w) => {
                let name = w.to_ascii_lowercase();
                if is_reserved(&name) && !matches!(name.as_str(), "true" | "false" | "on" | "off" | "look" | "drive" | "rise" | "fall") {
                    return self.err_at(sp.line, sp.col, format!("unexpected keyword '{w}' in an expression"));
                }
                if self.peek().kind == Tok::LParen {
                    if !is_simple_function_name(&name) {
                        return self.err_at(sp.line, sp.col, format!("function name '{w}' must be one word: letters and digits only"));
                    }
                    self.advance();
                    let mut args = Vec::new();
                    if self.peek().kind != Tok::RParen {
                        loop {
                            args.push(self.parse_expr()?);
                            if self.peek().kind == Tok::Comma {
                                self.advance();
                                continue;
                            }
                            break;
                        }
                    }
                    self.expect(&Tok::RParen, "')' after arguments")?;
                    Ok(Expr::new(ExprKind::Call { name, args }, sp))
                } else {
                    Ok(Expr::new(ExprKind::Var(name), sp))
                }
            }
            other => self.err_at(sp.line, sp.col, format!("expected expression, found {}", describe(&other))),
        }
    }
}

fn is_assign_tok(tok: &Tok) -> bool {
    matches!(
        tok,
        Tok::Eq
            | Tok::PlusEq
            | Tok::MinusEq
            | Tok::StarEq
            | Tok::SlashEq
            | Tok::PercentEq
            | Tok::AmpEq
            | Tok::PipeEq
            | Tok::CaretEq
            | Tok::ShlEq
            | Tok::ShrEq
    )
}

fn describe(tok: &Tok) -> String {
    match tok {
        Tok::Word(w) => format!("'{w}'"),
        Tok::Num(n) => format!("number {n}"),
        Tok::Str(_) => "text".to_string(),
        Tok::Eof => "end of file".to_string(),
        other => format!("'{}'", match other {
            Tok::LBrace => "{",
            Tok::RBrace => "}",
            Tok::LParen => "(",
            Tok::RParen => ")",
            Tok::LBracket => "[",
            Tok::RBracket => "]",
            Tok::Comma => ",",
            Tok::Colon => ":",
            Tok::Plus => "+",
            Tok::Minus => "-",
            Tok::Star => "*",
            Tok::Slash => "/",
            Tok::Percent => "%",
            Tok::Eq => "=",
            Tok::EqEq => "==",
            Tok::NotEq => "!=",
            Tok::Lt => "<",
            Tok::Le => "<=",
            Tok::Gt => ">",
            Tok::Ge => ">=",
            Tok::Amp => "&",
            Tok::Pipe => "|",
            Tok::AndAnd => "&&",
            Tok::OrOr => "||",
            Tok::Caret => "^",
            Tok::Tilde => "~",
            Tok::Shl => "<<",
            Tok::Shr => ">>",
            Tok::PlusEq => "+=",
            Tok::MinusEq => "-=",
            Tok::StarEq => "*=",
            Tok::SlashEq => "/=",
            Tok::PercentEq => "%=",
            Tok::AmpEq => "&=",
            Tok::PipeEq => "|=",
            Tok::CaretEq => "^=",
            Tok::ShlEq => "<<=",
            Tok::ShrEq => ">>=",
            Tok::PlusPlus => "++",
            Tok::MinusMinus => "--",
            Tok::Arrow => "->",
            Tok::Dot => ".",
            Tok::Bang => "!",
            _ => "token",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_state_and_pool() {
        let p = parse_source("State { knot(D0, drive) }\nPool { flip(D0) rest(500ms) }").unwrap();
        assert_eq!(p.items.len(), 2);
    }

    #[test]
    fn parses_fog_and_functions() {
        let src = "Fog Blinky { craft beacon(pin, ms) { blink(pin, 2, ms, ms) } }\nuse Blinky\nState { beacon(D0, 100ms) }\nPool { rest(1s) }";
        let p = parse_source(src).unwrap();
        assert_eq!(p.items.len(), 4);
    }

    #[test]
    fn parses_when_ring_during() {
        let src = "Pool { hold i = 0 during i < 3 { when i == 1 { yell(\"one\") } else { i += 1 } } ring 2 as k { skip } }";
        assert!(parse_source(src).is_ok());
    }

    #[test]
    fn rejects_underscore_function_name() {
        let err = parse_source("craft my_func() { give 1 } State { }").unwrap_err();
        assert!(err.msg.contains("one word"));
    }
}
