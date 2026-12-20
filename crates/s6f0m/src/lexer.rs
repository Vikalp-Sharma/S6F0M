//! S6F0M lexer. Whitespace, newlines, `;` and comments (`#`, `//`) are skipped.

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Word(String),
    Num(f32),
    Str(String),
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Eq,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Shl,
    Shr,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    PlusPlus,
    MinusMinus,
    Arrow,
    Dot,
    Bang,
    AndAnd,
    OrOr,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: Tok,
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Debug)]
pub struct LexError {
    pub line: u32,
    pub col: u32,
    pub msg: String,
}

pub fn lex(source: &str) -> Result<Vec<Token>, LexError> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut line = 1u32;
    let mut col = 1u32;

    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            line += 1;
            col = 1;
            i += 1;
            continue;
        }
        if c.is_whitespace() || c == ';' {
            col += 1;
            i += 1;
            continue;
        }
        if c == '#' || (c == '/' && i + 1 < chars.len() && chars[i + 1] == '/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
                col += 1;
            }
            continue;
        }
        let start_line = line;
        let start_col = col;
        let start = i;

        if c.is_ascii_digit() {
            // Hex / binary integer.
            if c == '0' && i + 1 < chars.len() && (chars[i + 1] == 'x' || chars[i + 1] == 'X') {
                i += 2;
                let mut digits = String::new();
                while i < chars.len() && (chars[i].is_ascii_hexdigit() || chars[i] == '_') {
                    if chars[i] != '_' {
                        digits.push(chars[i]);
                    }
                    i += 1;
                }
                if digits.is_empty() {
                    return Err(lerr(start_line, start_col, "hex number needs digits after 0x"));
                }
                let v = u64::from_str_radix(&digits, 16).map_err(|_| lerr(start_line, start_col, "bad hex number"))?;
                finish_number_suffix(&chars, &mut i, v as f32, start_line, start_col, &mut out)?;
                col += (i - start) as u32;
                continue;
            }
            if c == '0' && i + 1 < chars.len() && (chars[i + 1] == 'b' || chars[i + 1] == 'B') {
                i += 2;
                let mut digits = String::new();
                while i < chars.len() && (chars[i] == '0' || chars[i] == '1' || chars[i] == '_') {
                    if chars[i] != '_' {
                        digits.push(chars[i]);
                    }
                    i += 1;
                }
                if digits.is_empty() {
                    return Err(lerr(start_line, start_col, "binary number needs digits after 0b"));
                }
                let v = u64::from_str_radix(&digits, 2).map_err(|_| lerr(start_line, start_col, "bad binary number"))?;
                finish_number_suffix(&chars, &mut i, v as f32, start_line, start_col, &mut out)?;
                col += (i - start) as u32;
                continue;
            }
            let mut text = String::new();
            let mut seen_dot = false;
            while i < chars.len() {
                let d = chars[i];
                if d.is_ascii_digit() {
                    text.push(d);
                    i += 1;
                } else if d == '.' && !seen_dot && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
                    seen_dot = true;
                    text.push(d);
                    i += 1;
                } else if d == '_' {
                    i += 1;
                } else {
                    break;
                }
            }
            // Trailing dot only: 5. is accepted as 5.
            if i < chars.len() && chars[i] == '.' && !seen_dot {
                i += 1;
            }
            let base: f32 = text.parse().map_err(|_| lerr(start_line, start_col, "bad number"))?;
            finish_number_suffix(&chars, &mut i, base, start_line, start_col, &mut out)?;
            col += (i - start) as u32;
            continue;
        }

        if c == '"' {
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < chars.len() {
                let d = chars[i];
                if d == '"' {
                    i += 1;
                    closed = true;
                    break;
                }
                if d == '\n' {
                    return Err(lerr(start_line, start_col, "text literal is not closed before the end of the line"));
                }
                if d == '\\' {
                    i += 1;
                    if i >= chars.len() {
                        break;
                    }
                    let e = chars[i];
                    i += 1;
                    match e {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        '"' => s.push('"'),
                        '\\' => s.push('\\'),
                        '0' => s.push('\0'),
                        other => return Err(lerr(start_line, start_col, &format!("unknown text escape \\{other}"))),
                    }
                } else {
                    s.push(d);
                    i += 1;
                }
            }
            if !closed {
                return Err(lerr(start_line, start_col, "text literal is not closed"));
            }
            out.push(Token { kind: Tok::Str(s), line: start_line, col: start_col });
            col += (i - start) as u32;
            continue;
        }

        if c.is_ascii_alphabetic() || c == '_' {
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            out.push(Token { kind: Tok::Word(word), line: start_line, col: start_col });
            col += (i - start) as u32;
            continue;
        }

        // Multi-character operators first.
        let rest: String = chars[i..chars.len().min(i + 3)].iter().collect();
        let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
        let mut matched = true;
        let tok = match two.as_str() {
            "==" => Tok::EqEq,
            "!=" => Tok::NotEq,
            "<=" => Tok::Le,
            ">=" => Tok::Ge,
            "<<" if rest.starts_with("<<=") => {
                i += 1;
                Tok::ShlEq
            }
            ">>" if rest.starts_with(">>=") => {
                i += 1;
                Tok::ShrEq
            }
            "<<" => Tok::Shl,
            ">>" => Tok::Shr,
            "+=" => Tok::PlusEq,
            "-=" => Tok::MinusEq,
            "*=" => Tok::StarEq,
            "/=" => Tok::SlashEq,
            "%=" => Tok::PercentEq,
            "&=" => Tok::AmpEq,
            "|=" => Tok::PipeEq,
            "^=" => Tok::CaretEq,
            "++" => Tok::PlusPlus,
            "--" => Tok::MinusMinus,
            "->" => Tok::Arrow,
            "&&" => Tok::AndAnd,
            "||" => Tok::OrOr,
            _ => {
                matched = false;
                Tok::Eof
            }
        };
        if matched {
            i += 2;
            out.push(Token { kind: tok, line: start_line, col: start_col });
            col += (i - start) as u32;
            continue;
        }
        let tok = match c {
            '{' => Tok::LBrace,
            '}' => Tok::RBrace,
            '(' => Tok::LParen,
            ')' => Tok::RParen,
            '[' => Tok::LBracket,
            ']' => Tok::RBracket,
            ',' => Tok::Comma,
            ':' => Tok::Colon,
            '+' => Tok::Plus,
            '-' => Tok::Minus,
            '*' => Tok::Star,
            '/' => Tok::Slash,
            '%' => Tok::Percent,
            '=' => Tok::Eq,
            '<' => Tok::Lt,
            '>' => Tok::Gt,
            '&' => Tok::Amp,
            '|' => Tok::Pipe,
            '^' => Tok::Caret,
            '~' => Tok::Tilde,
            '!' => Tok::Bang,
            '.' => Tok::Dot,
            _ => {
                return Err(lerr(start_line, start_col, &format!("unknown character '{c}'")));
            }
        };
        i += 1;
        out.push(Token { kind: tok, line: start_line, col: start_col });
        col += 1;
    }
    out.push(Token { kind: Tok::Eof, line, col });
    Ok(out)
}

fn lerr(line: u32, col: u32, msg: &str) -> LexError {
    LexError { line, col, msg: msg.to_string() }
}

fn finish_number_suffix(
    chars: &[char],
    i: &mut usize,
    base: f32,
    line: u32,
    col: u32,
    out: &mut Vec<Token>,
) -> Result<(), LexError> {
    let start = *i;
    while *i < chars.len() && chars[*i].is_ascii_alphabetic() {
        *i += 1;
    }
    let suffix: String = chars[start..*i].iter().collect::<String>().to_ascii_lowercase();
    let value = match suffix.as_str() {
        "" => base,
        "ms" => base,
        "s" => base * 1000.0,
        "k" => base * 1000.0,
        _ => {
            return Err(lerr(
                line,
                col,
                &format!("unknown number suffix '{suffix}' (use ms, s or k)"),
            ));
        }
    };
    out.push(Token { kind: Tok::Num(value), line, col });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_units() {
        let toks = lex("1 2.5 250ms 2s 4.7k 0x1F 0b1010").unwrap();
        let nums: Vec<f32> = toks
            .iter()
            .filter_map(|t| if let Tok::Num(n) = t.kind { Some(n) } else { None })
            .collect();
        assert_eq!(nums, vec![1.0, 2.5, 250.0, 2000.0, 4700.0, 31.0, 10.0]);
    }

    #[test]
    fn comments_are_skipped() {
        let toks = lex("State { # comment\n yell(\"ok\") // tail\n}").unwrap();
        assert!(toks.iter().any(|t| t.kind == Tok::Str("ok".into())));
    }
}
