//! Script lexing and recursive-descent parsing.

use crate::ScriptError;

pub(crate) const MAX_DEPTH: usize = 128;
pub(crate) const MAX_OPS: usize = 256;
const MAX_SOURCE_BYTES: usize = 256 * 1024;
const MAX_TOKENS: usize = 4096;
const MAX_STATEMENTS: usize = 256;
const MAX_ARGS: usize = 64;
const MAX_STRING_BYTES: usize = 64 * 1024;

/// Parsed script program (can be evaluated repeatedly).
#[derive(Debug, Clone)]
pub struct Script {
    pub(crate) statements: Vec<Expr>,
}

impl Script {
    /// Parses script source; returns an error on syntax errors or exceeding complexity limits (nesting depth 128, operator count 256).
    pub fn parse(source: &str) -> Result<Self, ScriptError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(ScriptError::parse(format!(
                "script source exceeds size limit ({MAX_SOURCE_BYTES} bytes)"
            )));
        }
        let tokens = lex(source)?;
        let mut parser = Parser::new(tokens);
        let statements = parser.parse_program()?;
        Ok(Self { statements })
    }
}

/// Parses and validates a script (without executing it).
pub fn validate_script(source: &str) -> Result<(), ScriptError> {
    Script::parse(source).map(|_| ())
}

#[derive(Debug, Clone)]
pub(crate) enum Expr {
    Int(i64),
    Double(f64),
    Str(String),
    Var(String),
    Unary(UnaryOp, Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    CompareChain(Vec<Expr>, Vec<BinaryOp>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Assign(AssignOp, String, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum UnaryOp {
    Neg,
    Plus,
    Not,
    BitNot,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    Concat,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum AssignOp {
    Create,
    Set,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
}

fn check_depth(depth: usize) -> Result<(), ScriptError> {
    if depth > MAX_DEPTH {
        return Err(ScriptError::parse(format!(
            "nesting depth limit ({MAX_DEPTH}) exceeded"
        )));
    }
    Ok(())
}

#[derive(Debug, Clone)]
enum Token {
    Int(i64),
    Float(f64),
    Str(String),
    Ident(String),
    LParen,
    RParen,
    Comma,
    Semi,
    Question,
    Colon,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    Tilde,
    Amp,
    Pipe,
    Caret,
    ColonEq,
    Eq,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    DotDot,
    Eof,
}

fn lex(source: &str) -> Result<Vec<Token>, ScriptError> {
    let mut lexer = Lexer {
        source,
        bytes: source.as_bytes(),
        pos: 0,
    };
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next_token()?;
        let done = matches!(token, Token::Eof);
        if tokens.len() >= MAX_TOKENS {
            return Err(ScriptError::parse(format!(
                "script token limit ({MAX_TOKENS}) exceeded"
            )));
        }
        tokens.push(token);
        if done {
            return Ok(tokens);
        }
    }
}

fn hex_value(byte: u8) -> Option<u32> {
    if byte.is_ascii_hexdigit() {
        (byte as char).to_digit(16)
    } else {
        None
    }
}

struct Lexer<'a> {
    source: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn peek_byte(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn byte_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    fn skip_trivia(&mut self) -> Result<(), ScriptError> {
        loop {
            while self
                .peek_byte()
                .is_some_and(|byte| byte.is_ascii_whitespace())
            {
                self.pos += 1;
            }
            if self.peek_byte() == Some(b'/') && self.byte_at(1) == Some(b'/') {
                self.pos += 2;
                while let Some(byte) = self.peek_byte() {
                    self.pos += 1;
                    if byte == b'\n' {
                        break;
                    }
                }
                continue;
            }
            if self.peek_byte() == Some(b'/') && self.byte_at(1) == Some(b'*') {
                let start = self.pos;
                self.pos += 2;
                loop {
                    let Some(byte) = self.peek_byte() else {
                        return Err(ScriptError::parse(format!(
                            "unterminated block comment starting at byte {start}"
                        )));
                    };
                    if byte == b'*' && self.byte_at(1) == Some(b'/') {
                        self.pos += 2;
                        break;
                    }
                    self.pos += 1;
                }
                continue;
            }
            return Ok(());
        }
    }

    fn next_token(&mut self) -> Result<Token, ScriptError> {
        self.skip_trivia()?;
        let Some(byte) = self.peek_byte() else {
            return Ok(Token::Eof);
        };
        match byte {
            b'(' => self.single(Token::LParen),
            b')' => self.single(Token::RParen),
            b',' => self.single(Token::Comma),
            b';' => self.single(Token::Semi),
            b'?' => self.single(Token::Question),
            b'\'' | b'"' => self.lex_string(byte),
            b'0'..=b'9' => self.lex_number(),
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'@' => self.lex_ident(),
            _ => self.lex_operator(),
        }
    }

    fn single(&mut self, token: Token) -> Result<Token, ScriptError> {
        self.pos += 1;
        Ok(token)
    }

    fn lex_operator(&mut self) -> Result<Token, ScriptError> {
        let byte = self.bytes[self.pos];
        let next = self.byte_at(1);
        let two = matches!(
            (byte, next),
            (b':', Some(b'='))
                | (b'=', Some(b'='))
                | (b'!', Some(b'='))
                | (b'<', Some(b'='))
                | (b'>', Some(b'='))
                | (b'&', Some(b'&'))
                | (b'|', Some(b'|'))
                | (b'+', Some(b'='))
                | (b'-', Some(b'='))
                | (b'*', Some(b'='))
                | (b'/', Some(b'='))
                | (b'%', Some(b'='))
                | (b'&', Some(b'='))
                | (b'|', Some(b'='))
                | (b'^', Some(b'='))
                | (b'.', Some(b'.'))
        );
        if two {
            let token = match (byte, next) {
                (b':', _) => Token::ColonEq,
                (b'=', _) => Token::EqEq,
                (b'!', _) => Token::NotEq,
                (b'<', _) => Token::Le,
                (b'>', _) => Token::Ge,
                (b'&', Some(b'&')) => Token::AndAnd,
                (b'|', Some(b'|')) => Token::OrOr,
                (b'+', _) => Token::PlusEq,
                (b'-', _) => Token::MinusEq,
                (b'*', _) => Token::StarEq,
                (b'/', _) => Token::SlashEq,
                (b'%', _) => Token::PercentEq,
                (b'&', Some(b'=')) => Token::AmpEq,
                (b'|', Some(b'=')) => Token::PipeEq,
                (b'^', Some(b'=')) => Token::CaretEq,
                (b'.', _) => Token::DotDot,
                _ => unreachable!(),
            };
            self.pos += 2;
            return Ok(token);
        }
        let token = match byte {
            b':' => Token::Colon,
            b'=' => Token::Eq,
            b'!' => Token::Bang,
            b'~' => Token::Tilde,
            b'<' => Token::Lt,
            b'>' => Token::Gt,
            b'&' => Token::Amp,
            b'|' => Token::Pipe,
            b'^' => Token::Caret,
            b'+' => Token::Plus,
            b'-' => Token::Minus,
            b'*' => Token::Star,
            b'/' => Token::Slash,
            b'%' => Token::Percent,
            other => {
                return Err(ScriptError::parse(format!(
                    "unexpected character '{}' at byte {}",
                    other as char, self.pos
                )));
            }
        };
        self.pos += 1;
        Ok(token)
    }

    fn lex_ident(&mut self) -> Result<Token, ScriptError> {
        let start = self.pos;
        self.pos += 1;
        while self
            .peek_byte()
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            self.pos += 1;
        }
        match &self.source[start..self.pos] {
            "true" => Ok(Token::Int(1)),
            "false" => Ok(Token::Int(0)),
            name => Ok(Token::Ident(name.to_string())),
        }
    }

    fn lex_string(&mut self, quote: u8) -> Result<Token, ScriptError> {
        let start_pos = self.pos;
        self.pos += 1;
        let mut result = String::new();
        let mut chunk_start = self.pos;
        while let Some(byte) = self.peek_byte() {
            if byte == quote {
                result.push_str(&self.source[chunk_start..self.pos]);
                self.pos += 1;
                if result.len() > MAX_STRING_BYTES {
                    return Err(ScriptError::parse(format!(
                        "string literal exceeds length limit ({MAX_STRING_BYTES} bytes)"
                    )));
                }
                return Ok(Token::Str(result));
            }
            if byte == b'\\' {
                result.push_str(&self.source[chunk_start..self.pos]);
                let escape_pos = self.pos;
                self.pos += 1;
                let Some(escaped) = self.peek_byte() else {
                    return Err(ScriptError::parse(format!(
                        "unterminated string literal starting at byte {start_pos}"
                    )));
                };
                let ch = match escaped {
                    b'\\' => '\\',
                    b'\'' => '\'',
                    b'"' => '"',
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    b'0' => '\0',
                    b'x' => {
                        let high = self.byte_at(1).and_then(hex_value);
                        let low = self.byte_at(2).and_then(hex_value);
                        let (Some(high), Some(low)) = (high, low) else {
                            return Err(ScriptError::parse(format!(
                                "invalid hex escape sequence at byte {escape_pos}"
                            )));
                        };
                        result.push(
                            char::from_u32((high << 4) | low)
                                .expect("byte value is a valid Unicode scalar"),
                        );
                        self.pos += 3;
                        chunk_start = self.pos;
                        continue;
                    }
                    b'u' => {
                        if self.byte_at(1) != Some(b'{') {
                            return Err(ScriptError::parse(format!(
                                "invalid unicode escape sequence at byte {escape_pos}"
                            )));
                        }
                        let mut offset = 2;
                        let mut code: u32 = 0;
                        let mut digits = 0usize;
                        let ch = loop {
                            let Some(byte) = self.byte_at(offset) else {
                                return Err(ScriptError::parse(format!(
                                    "unterminated unicode escape sequence at byte {escape_pos}"
                                )));
                            };
                            if byte == b'}' {
                                break char::from_u32(code).ok_or_else(|| {
                                    ScriptError::parse(format!(
                                        "invalid unicode escape sequence at byte {escape_pos}"
                                    ))
                                })?;
                            }
                            let Some(value) = hex_value(byte) else {
                                return Err(ScriptError::parse(format!(
                                    "invalid unicode escape sequence at byte {escape_pos}"
                                )));
                            };
                            digits += 1;
                            if digits > 6 {
                                return Err(ScriptError::parse(format!(
                                    "invalid unicode escape sequence at byte {escape_pos}"
                                )));
                            }
                            code = (code << 4) | value;
                            offset += 1;
                        };
                        if digits == 0 {
                            return Err(ScriptError::parse(format!(
                                "invalid unicode escape sequence at byte {escape_pos}"
                            )));
                        }
                        result.push(ch);
                        self.pos += offset + 1;
                        chunk_start = self.pos;
                        continue;
                    }
                    other => {
                        return Err(ScriptError::parse(format!(
                            "invalid escape sequence '\\{}' at byte {escape_pos}",
                            other as char
                        )));
                    }
                };
                result.push(ch);
                self.pos += 1;
                chunk_start = self.pos;
                continue;
            }
            self.pos += 1;
        }
        Err(ScriptError::parse(format!(
            "unterminated string literal starting at byte {start_pos}"
        )))
    }

    fn lex_number(&mut self) -> Result<Token, ScriptError> {
        let start = self.pos;
        if self.byte_at(0) == Some(b'0') && matches!(self.byte_at(1), Some(b'x' | b'X')) {
            self.pos += 2;
            let hex_start = self.pos;
            while self
                .peek_byte()
                .is_some_and(|byte| byte.is_ascii_hexdigit())
            {
                self.pos += 1;
            }
            if self.pos == hex_start {
                return Err(ScriptError::parse(format!(
                    "invalid hexadecimal literal at byte {start}"
                )));
            }
            let trailing_dot = self.peek_byte() == Some(b'.') && self.byte_at(1) != Some(b'.');
            if self
                .peek_byte()
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                || trailing_dot
            {
                return Err(ScriptError::parse(format!(
                    "invalid character in numeric literal at byte {}",
                    self.pos
                )));
            }
            return i64::from_str_radix(&self.source[hex_start..self.pos], 16)
                .map(Token::Int)
                .map_err(|_| {
                    ScriptError::parse(format!("integer literal out of range at byte {start}"))
                });
        }

        let mut is_float = false;
        while self.peek_byte().is_some_and(|byte| byte.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.peek_byte() == Some(b'.') && self.byte_at(1) != Some(b'.') {
            if !self.byte_at(1).is_some_and(|byte| byte.is_ascii_digit()) {
                return Err(ScriptError::parse(format!(
                    "expected digits after decimal point at byte {}",
                    self.pos
                )));
            }
            is_float = true;
            self.pos += 1;
            while self.peek_byte().is_some_and(|byte| byte.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek_byte(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek_byte(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !self.peek_byte().is_some_and(|byte| byte.is_ascii_digit()) {
                return Err(ScriptError::parse(format!(
                    "expected exponent digits at byte {}",
                    self.pos
                )));
            }
            while self.peek_byte().is_some_and(|byte| byte.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let trailing_dot = self.peek_byte() == Some(b'.') && self.byte_at(1) != Some(b'.');
        if self
            .peek_byte()
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            || trailing_dot
        {
            return Err(ScriptError::parse(format!(
                "invalid character in numeric literal at byte {}",
                self.pos
            )));
        }

        let text = &self.source[start..self.pos];
        if is_float {
            text.parse::<f64>()
                .map(Token::Float)
                .map_err(|_| ScriptError::parse(format!("invalid float literal '{text}'")))
        } else {
            text.parse::<i64>().map(Token::Int).map_err(|_| {
                ScriptError::parse(format!("integer literal '{text}' is out of range"))
            })
        }
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    ops: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            pos: 0,
            ops: 0,
        }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn bump(&mut self) -> Token {
        let token = std::mem::replace(&mut self.tokens[self.pos], Token::Eof);
        self.pos += 1;
        token
    }

    fn count_op(&mut self) -> Result<(), ScriptError> {
        self.ops += 1;
        if self.ops > MAX_OPS {
            return Err(ScriptError::parse(format!(
                "expression has too many operators (limit {MAX_OPS})"
            )));
        }
        Ok(())
    }

    fn parse_program(&mut self) -> Result<Vec<Expr>, ScriptError> {
        let mut statements = Vec::new();
        while !matches!(self.peek(), Token::Eof) {
            if matches!(self.peek(), Token::Semi) {
                self.bump();
                continue;
            }
            if statements.len() >= MAX_STATEMENTS {
                return Err(ScriptError::parse(format!(
                    "script statement limit ({MAX_STATEMENTS}) exceeded"
                )));
            }
            statements.push(self.parse_expr(0)?);
            if matches!(self.peek(), Token::Semi) {
                self.bump();
            } else if !matches!(self.peek(), Token::Eof) {
                return Err(ScriptError::parse(format!(
                    "unexpected token after expression: {:?}",
                    self.peek()
                )));
            }
        }
        if statements.is_empty() {
            return Err(ScriptError::parse("empty script"));
        }
        Ok(statements)
    }

    fn parse_expr(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        check_depth(depth)?;
        self.parse_assign(depth)
    }

    fn parse_assign(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        check_depth(depth)?;
        if let Some((name, op)) = self.take_assignment() {
            self.count_op()?;
            let rhs = self.parse_assign(depth + 1)?;
            return Ok(Expr::Assign(op, name, Box::new(rhs)));
        }
        self.parse_ternary(depth)
    }

    fn take_assignment(&mut self) -> Option<(String, AssignOp)> {
        let Token::Ident(name) = self.peek() else {
            return None;
        };
        let op = match self.tokens.get(self.pos + 1)? {
            Token::ColonEq => AssignOp::Create,
            Token::Eq => AssignOp::Set,
            Token::PlusEq => AssignOp::Add,
            Token::MinusEq => AssignOp::Sub,
            Token::StarEq => AssignOp::Mul,
            Token::SlashEq => AssignOp::Div,
            Token::PercentEq => AssignOp::Rem,
            Token::AmpEq => AssignOp::BitAnd,
            Token::PipeEq => AssignOp::BitOr,
            Token::CaretEq => AssignOp::BitXor,
            _ => return None,
        };
        let name = name.clone();
        self.pos += 2;
        Some((name, op))
    }

    fn parse_ternary(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        let condition = self.parse_or(depth)?;
        if !matches!(self.peek(), Token::Question) {
            return Ok(condition);
        }
        self.bump();
        self.count_op()?;
        let then_branch = self.parse_expr(depth + 1)?;
        if !matches!(self.peek(), Token::Colon) {
            return Err(ScriptError::parse(format!(
                "expected ':' in ternary expression, found {:?}",
                self.peek()
            )));
        }
        self.bump();
        let else_branch = self.parse_assign(depth + 1)?;
        Ok(Expr::Ternary(
            Box::new(condition),
            Box::new(then_branch),
            Box::new(else_branch),
        ))
    }

    fn parse_or(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        let mut left = self.parse_and(depth)?;
        while matches!(self.peek(), Token::OrOr) {
            self.bump();
            self.count_op()?;
            let right = self.parse_and(depth)?;
            left = Expr::Binary(BinaryOp::Or, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        let mut left = self.parse_comparison(depth)?;
        while matches!(self.peek(), Token::AndAnd) {
            self.bump();
            self.count_op()?;
            let right = self.parse_comparison(depth)?;
            left = Expr::Binary(BinaryOp::And, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_comparison(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        let mut operands = vec![self.parse_bit_or(depth)?];
        let mut ops = Vec::new();
        loop {
            let op = match self.peek() {
                Token::EqEq => BinaryOp::Eq,
                Token::NotEq => BinaryOp::Ne,
                Token::Lt => BinaryOp::Lt,
                Token::Le => BinaryOp::Le,
                Token::Gt => BinaryOp::Gt,
                Token::Ge => BinaryOp::Ge,
                _ => break,
            };
            self.bump();
            self.count_op()?;
            ops.push(op);
            operands.push(self.parse_bit_or(depth)?);
        }
        if ops.len() <= 1 {
            let mut operands = operands.into_iter();
            let first = operands.next().expect("first comparison operand");
            Ok(match ops.pop() {
                Some(op) => Expr::Binary(
                    op,
                    Box::new(first),
                    Box::new(operands.next().expect("second comparison operand")),
                ),
                None => first,
            })
        } else {
            Ok(Expr::CompareChain(operands, ops))
        }
    }

    fn parse_bit_or(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        let mut left = self.parse_bit_and(depth)?;
        loop {
            let op = match self.peek() {
                Token::Pipe => BinaryOp::BitOr,
                Token::Caret => BinaryOp::BitXor,
                _ => break,
            };
            self.bump();
            self.count_op()?;
            let right = self.parse_bit_and(depth)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_bit_and(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        let mut left = self.parse_concat(depth)?;
        while matches!(self.peek(), Token::Amp) {
            self.bump();
            self.count_op()?;
            let right = self.parse_concat(depth)?;
            left = Expr::Binary(BinaryOp::BitAnd, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_concat(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        let mut left = self.parse_additive(depth)?;
        while matches!(self.peek(), Token::DotDot) {
            self.bump();
            self.count_op()?;
            let right = self.parse_additive(depth)?;
            left = Expr::Binary(BinaryOp::Concat, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_additive(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        let mut left = self.parse_multiplicative(depth)?;
        loop {
            let op = match self.peek() {
                Token::Plus => BinaryOp::Add,
                Token::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.bump();
            self.count_op()?;
            let right = self.parse_multiplicative(depth)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        let mut left = self.parse_unary(depth)?;
        loop {
            let op = match self.peek() {
                Token::Star => BinaryOp::Mul,
                Token::Slash => BinaryOp::Div,
                Token::Percent => BinaryOp::Rem,
                _ => break,
            };
            self.bump();
            self.count_op()?;
            let right = self.parse_unary(depth)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_unary(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        check_depth(depth)?;
        let op = match self.peek() {
            Token::Minus => UnaryOp::Neg,
            Token::Plus => UnaryOp::Plus,
            Token::Bang => UnaryOp::Not,
            Token::Tilde => UnaryOp::BitNot,
            _ => return self.parse_primary(depth),
        };
        self.bump();
        let inner = self.parse_unary(depth + 1)?;
        Ok(Expr::Unary(op, Box::new(inner)))
    }

    fn parse_primary(&mut self, depth: usize) -> Result<Expr, ScriptError> {
        let token = self.bump();
        match token {
            Token::Int(value) => Ok(Expr::Int(value)),
            Token::Float(value) => Ok(Expr::Double(value)),
            Token::Str(value) => Ok(Expr::Str(value)),
            Token::Ident(name) => {
                if matches!(self.peek(), Token::LParen) {
                    self.bump();
                    check_depth(depth + 1)?;
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Token::RParen) {
                        loop {
                            if args.len() >= MAX_ARGS {
                                return Err(ScriptError::parse(format!(
                                    "call argument limit ({MAX_ARGS}) exceeded"
                                )));
                            }
                            args.push(self.parse_expr(depth + 1)?);
                            match self.peek() {
                                Token::Comma => {
                                    self.bump();
                                }
                                Token::RParen => break,
                                _ => {
                                    return Err(ScriptError::parse(format!(
                                        "expected ',' or ')' in call to '{name}' but found {:?}",
                                        self.peek()
                                    )));
                                }
                            }
                        }
                    }
                    self.bump();
                    Ok(Expr::Call(name, args))
                } else {
                    Ok(Expr::Var(name))
                }
            }
            Token::LParen => {
                let inner = self.parse_expr(depth + 1)?;
                if !matches!(self.peek(), Token::RParen) {
                    return Err(ScriptError::parse(format!(
                        "expected ')' but found {:?}",
                        self.peek()
                    )));
                }
                self.bump();
                Ok(inner)
            }
            Token::Eof => Err(ScriptError::parse("unexpected end of script")),
            other => Err(ScriptError::parse(format!(
                "unexpected token in expression: {other:?}"
            ))),
        }
    }
}
