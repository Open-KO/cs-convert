//! MAP-909: reading the Lua quest scripts of later 1534 servers (one file per NPC). The scripts are **read, never run**:
//! this module parses the subset they use into a tree, from the Lua 5.1 reference manual's grammar. A construct outside
//! the subset (`for`, `while`, `repeat`, `function`, tables, `require`, ...) makes the block that holds it unreadable,
//! and the whole file when it stands at the top level.

use std::{borrow::Cow, fmt};

/// MAP-909: the largest file read.
pub const MAX_BYTES: usize = 1 << 20;

/// MAP-909: the deepest nesting of blocks and of expressions.
pub const MAX_NESTING: usize = 64;

/// A parsed script.
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    pub block: Block,
}

/// A block: its statements in order.
pub type Block = Vec<Stmt>;

/// A statement of the subset, or the mark of a block that isn't.
#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    /// `local a, b = x, y` (values may be fewer).
    Local { names: Vec<String>, values: Vec<Expr> },
    /// `a, b = x, y`.
    Assign { names: Vec<String>, values: Vec<Expr> },
    /// A call standing as a statement.
    Call(Call),
    /// `if c then ... elseif c then ... else ... end`.
    If {
        branches: Vec<(Expr, Block)>,
        otherwise: Option<Block>,
    },
    /// `return` with its values.
    Return(Vec<Expr>),
    /// `do ... end`.
    Do(Block),
    /// The block this stands in holds something outside the subset, at `line`.
    Unreadable { line: u32, reason: String },
}

/// A call `name(args)`, or `a.b(args)` / `a:b(args)` as one dotted name.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub name: String,
    pub args: Vec<Expr>,
    pub line: u32,
}

/// An expression of the subset.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Nil,
    Bool(bool),
    Number(f64),
    Str(String),
    Name(String),
    Call(Call),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Or,
    And,
    Lt,
    Gt,
    Le,
    Ge,
    Ne,
    Eq,
    Concat,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
}

/// Why a file is not read at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LuaError {
    TooLarge(usize),
    /// A construct outside the subset at the top level, or a syntax error there.
    Unreadable {
        line: u32,
        reason: String,
    },
}

impl fmt::Display for LuaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(bytes) => write!(f, "{bytes} bytes, more than {MAX_BYTES}"),
            Self::Unreadable { line, reason } => write!(f, "line {line}: {reason}"),
        }
    }
}

impl std::error::Error for LuaError {}

/// MAP-909: the file's text, as UTF-8, else as CP949.
fn decode(bytes: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Cow::Borrowed(text),
        Err(_) => encoding_rs::EUC_KR.decode_without_bom_handling(bytes).0,
    }
}

/// Reads a script from its bytes.
pub fn read(bytes: &[u8]) -> Result<Script, LuaError> {
    if bytes.len() > MAX_BYTES {
        return Err(LuaError::TooLarge(bytes.len()));
    }
    // Q-2705: a UTF-8 byte order mark at the start is skipped.
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let text = decode(bytes);
    let tokens = lex(&text)?;
    let mut parser = Parser {
        tokens,
        at: 0,
        depth: 0,
    };
    let block = parser.block()?;
    match parser.peek() {
        Tok::Eof => Ok(Script { block }),
        _ => Err(LuaError::Unreadable {
            line: parser.line(),
            reason: format!("unexpected {}", parser.peek()),
        }),
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Name(String),
    Number(f64),
    Str(String),
    Keyword(&'static str),
    Symbol(&'static str),
    Eof,
}

impl fmt::Display for Tok {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(_) => write!(f, "name"),
            Self::Number(_) => write!(f, "number"),
            Self::Str(_) => write!(f, "string"),
            Self::Keyword(word) => write!(f, "`{word}`"),
            Self::Symbol(symbol) => write!(f, "`{symbol}`"),
            Self::Eof => write!(f, "end of file"),
        }
    }
}

const KEYWORDS: [&str; 21] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until",
];

/// Longest first, so that `..` is not read as `.`.
const SYMBOLS: [&str; 27] = [
    "...", "..", "==", "~=", "<=", ">=", "::", "+", "-", "*", "/", "%", "^", "#", "<", ">", "=", "(", ")",
    "{", "}", "[", "]", ";", ":", ",", ".",
];

/// The length of a long bracket's opening `[=*[` at the start of `rest`, with its level.
fn long_open(rest: &str) -> Option<(usize, usize)> {
    let bytes = rest.as_bytes();
    if bytes.first() != Some(&b'[') {
        return None;
    }
    let level = bytes[1..].iter().take_while(|&&byte| byte == b'=').count();
    (bytes.get(1 + level) == Some(&b'[')).then_some((level + 2, level))
}

fn lex(text: &str) -> Result<Vec<(Tok, u32)>, LuaError> {
    let mut tokens = Vec::new();
    let mut line = 1u32;
    let mut rest = text;
    let error = |line: u32, reason: &str| LuaError::Unreadable {
        line,
        reason: reason.to_owned(),
    };
    loop {
        let trimmed = rest.trim_start_matches(|c: char| {
            if c == '\n' {
                line += 1;
            }
            c.is_whitespace()
        });
        rest = trimmed;
        if rest.is_empty() {
            tokens.push((Tok::Eof, line));
            return Ok(tokens);
        }
        if let Some(comment) = rest.strip_prefix("--") {
            if let Some((open, level)) = long_open(comment) {
                let close = format!("]{}]", "=".repeat(level));
                let body = &comment[open..];
                let end = body
                    .find(&close)
                    .ok_or_else(|| error(line, "unfinished comment"))?;
                line += body[..end].matches('\n').count() as u32;
                rest = &body[end + close.len()..];
            } else {
                rest = comment.find('\n').map_or("", |end| &comment[end..]);
            }
            continue;
        }
        let start = line;
        let first = rest.chars().next().expect("not empty");
        if let Some((open, level)) = long_open(rest) {
            let close = format!("]{}]", "=".repeat(level));
            let body = &rest[open..];
            let end = body
                .find(&close)
                .ok_or_else(|| error(line, "unfinished string"))?;
            let value = body[..end].strip_prefix('\n').unwrap_or(&body[..end]);
            line += body[..end].matches('\n').count() as u32;
            tokens.push((Tok::Str(value.to_owned()), start));
            rest = &body[end + close.len()..];
        } else if first == '"' || first == '\'' {
            let mut value = String::new();
            let mut chars = rest[1..].char_indices();
            let mut closed = None;
            while let Some((index, c)) = chars.next() {
                match c {
                    c if c == first => {
                        closed = Some(index + 2);
                        break;
                    }
                    '\n' => return Err(error(line, "unfinished string")),
                    '\\' => match chars.next().map(|(_, c)| c) {
                        Some('n') => value.push('\n'),
                        Some('t') => value.push('\t'),
                        Some('r') => value.push('\r'),
                        Some('\n') => {
                            line += 1;
                            value.push('\n');
                        }
                        Some(digit) if digit.is_ascii_digit() => {
                            let mut code = digit.to_digit(10).unwrap_or(0);
                            for _ in 0..2 {
                                let Some((_, next)) = chars.clone().next() else {
                                    break;
                                };
                                let Some(more) = next.to_digit(10) else { break };
                                code = code * 10 + more;
                                chars.next();
                            }
                            value.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        Some(other) => value.push(other),
                        None => return Err(error(line, "unfinished string")),
                    },
                    c => value.push(c),
                }
            }
            let end = closed.ok_or_else(|| error(line, "unfinished string"))?;
            tokens.push((Tok::Str(value), start));
            rest = &rest[end..];
        } else if first.is_ascii_digit()
            || (first == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit()))
        {
            let (value, length) = number(rest).ok_or_else(|| error(line, "malformed number"))?;
            tokens.push((Tok::Number(value), start));
            rest = &rest[length..];
        } else if first.is_alphabetic() || first == '_' {
            let length = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            let word = &rest[..length];
            tokens.push((
                match KEYWORDS.iter().find(|&&keyword| keyword == word) {
                    Some(keyword) => Tok::Keyword(keyword),
                    None => Tok::Name(word.to_owned()),
                },
                start,
            ));
            rest = &rest[length..];
        } else if let Some(symbol) = SYMBOLS.iter().find(|symbol| rest.starts_with(**symbol)) {
            tokens.push((Tok::Symbol(symbol), start));
            rest = &rest[symbol.len()..];
        } else {
            return Err(error(line, &format!("unexpected character {first:?}")));
        }
    }
}

/// A number at the start of `text`, decimal or hexadecimal, with its length.
fn number(text: &str) -> Option<(f64, usize)> {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        let length = hex.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(hex.len());
        let value = u64::from_str_radix(&hex[..length], 16).ok()?;
        return Some((value as f64, length + 2));
    }
    let bytes = text.as_bytes();
    let mut length = 0;
    while length < bytes.len() && (bytes[length].is_ascii_digit() || bytes[length] == b'.') {
        length += 1;
    }
    if length < bytes.len() && matches!(bytes[length], b'e' | b'E') {
        let mut end = length + 1;
        if end < bytes.len() && matches!(bytes[end], b'+' | b'-') {
            end += 1;
        }
        let digits = bytes[end..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if digits > 0 {
            length = end + digits;
        }
    }
    let value = text[..length].parse().ok()?;
    Some((value, length))
}

struct Parser {
    tokens: Vec<(Tok, u32)>,
    at: usize,
    depth: usize,
}

/// An error inside a block: the block is unreadable, or the file is when the error can't be skipped.
enum Fault {
    Skip { line: u32, reason: String },
    Fatal(LuaError),
}

impl From<LuaError> for Fault {
    fn from(error: LuaError) -> Self {
        Self::Fatal(error)
    }
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.tokens[self.at].0
    }

    fn line(&self) -> u32 {
        self.tokens[self.at].1
    }

    fn advance(&mut self) -> Tok {
        let token = self.tokens[self.at].0.clone();
        if !matches!(token, Tok::Eof) {
            self.at += 1;
        }
        token
    }

    fn eat(&mut self, token: &Tok) -> bool {
        if self.peek() == token {
            self.advance();
            true
        } else {
            false
        }
    }

    fn fault(&self, reason: impl Into<String>) -> Fault {
        Fault::Skip {
            line: self.line(),
            reason: reason.into(),
        }
    }

    fn expect(&mut self, token: Tok) -> Result<(), Fault> {
        if self.eat(&token) {
            Ok(())
        } else {
            Err(self.fault(format!("expected {token}, found {}", self.peek())))
        }
    }

    fn enter(&mut self) -> Result<(), Fault> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return Err(Fault::Fatal(LuaError::Unreadable {
                line: self.line(),
                reason: format!("nested more than {MAX_NESTING} deep"),
            }));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Whether the next token ends the present block.
    fn at_block_end(&self) -> bool {
        matches!(
            self.peek(),
            Tok::Eof | Tok::Keyword("end" | "else" | "elseif" | "until")
        )
    }

    /// The top-level block: a fault there makes the file unreadable.
    fn block(&mut self) -> Result<Block, LuaError> {
        match self.statements() {
            Ok(block) => Ok(block),
            Err(Fault::Skip { line, reason }) | Err(Fault::Fatal(LuaError::Unreadable { line, reason })) => {
                Err(LuaError::Unreadable { line, reason })
            }
            Err(Fault::Fatal(error)) => Err(error),
        }
    }

    /// A nested block: a fault there leaves the block as one `Unreadable` mark, the rest of it skipped to its end.
    fn inner_block(&mut self) -> Result<Block, Fault> {
        let start = self.at;
        match self.statements() {
            Ok(block) => Ok(block),
            Err(Fault::Skip { line, reason }) => {
                self.at = start;
                self.skip_block()?;
                Ok(vec![Stmt::Unreadable { line, reason }])
            }
            Err(fatal) => Err(fatal),
        }
    }

    /// Skips tokens to the end of the present block, over nested `do`/`then`/`function` ... `end`, `repeat` ... `until`
    /// and brackets.
    fn skip_block(&mut self) -> Result<(), Fault> {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Tok::Eof => {
                    return Err(Fault::Fatal(LuaError::Unreadable {
                        line: self.line(),
                        reason: "block without its end".into(),
                    }));
                }
                Tok::Keyword("end" | "until") | Tok::Symbol(")" | "}" | "]") if depth > 0 => depth -= 1,
                Tok::Keyword("else" | "elseif") if depth > 0 => {}
                Tok::Keyword("end" | "else" | "elseif" | "until") => return Ok(()),
                Tok::Symbol(")" | "}" | "]") => {
                    return Err(Fault::Fatal(LuaError::Unreadable {
                        line: self.line(),
                        reason: "unbalanced bracket".into(),
                    }));
                }
                Tok::Keyword("function" | "if" | "do" | "repeat") | Tok::Symbol("(" | "{" | "[") => {
                    depth += 1
                }
                // `for` and `while` open with their `do`, counted there.
                _ => {}
            }
            self.advance();
        }
    }

    fn statements(&mut self) -> Result<Block, Fault> {
        let mut block = Vec::new();
        while !self.at_block_end() {
            if self.eat(&Tok::Symbol(";")) {
                continue;
            }
            let statement = self.statement()?;
            let last = matches!(statement, Stmt::Return(_));
            block.push(statement);
            if last {
                self.eat(&Tok::Symbol(";"));
                if !self.at_block_end() {
                    return Err(self.fault("statement after return"));
                }
            }
        }
        Ok(block)
    }

    fn statement(&mut self) -> Result<Stmt, Fault> {
        let line = self.line();
        match self.peek().clone() {
            Tok::Keyword("local") => {
                self.advance();
                if matches!(self.peek(), Tok::Keyword("function")) {
                    return Err(self.fault("a function"));
                }
                let names = self.names()?;
                let values = if self.eat(&Tok::Symbol("=")) {
                    self.expressions()?
                } else {
                    Vec::new()
                };
                Ok(Stmt::Local { names, values })
            }
            Tok::Keyword("if") => {
                self.advance();
                self.enter()?;
                let mut branches = Vec::new();
                let condition = self.expression()?;
                self.expect(Tok::Keyword("then"))?;
                branches.push((condition, self.inner_block()?));
                let mut otherwise = None;
                loop {
                    if self.eat(&Tok::Keyword("elseif")) {
                        let condition = self.expression()?;
                        self.expect(Tok::Keyword("then"))?;
                        branches.push((condition, self.inner_block()?));
                    } else if self.eat(&Tok::Keyword("else")) {
                        otherwise = Some(self.inner_block()?);
                        self.expect(Tok::Keyword("end"))?;
                        break;
                    } else {
                        self.expect(Tok::Keyword("end"))?;
                        break;
                    }
                }
                self.leave();
                Ok(Stmt::If { branches, otherwise })
            }
            Tok::Keyword("do") => {
                self.advance();
                self.enter()?;
                let block = self.inner_block()?;
                self.expect(Tok::Keyword("end"))?;
                self.leave();
                Ok(Stmt::Do(block))
            }
            Tok::Keyword("return") => {
                self.advance();
                let values = if self.at_block_end() || matches!(self.peek(), Tok::Symbol(";")) {
                    Vec::new()
                } else {
                    self.expressions()?
                };
                Ok(Stmt::Return(values))
            }
            Tok::Keyword(word @ ("for" | "while" | "repeat" | "function" | "goto" | "break")) => {
                Err(self.fault(format!("`{word}` is outside the subset")))
            }
            Tok::Name(_) => {
                let first = self.dotted()?;
                if matches!(self.peek(), Tok::Symbol("(" | ":") | Tok::Str(_)) {
                    let call = self.call(first, line)?;
                    return Ok(Stmt::Call(call));
                }
                let mut names = vec![first];
                while self.eat(&Tok::Symbol(",")) {
                    names.push(self.name()?);
                }
                self.expect(Tok::Symbol("="))?;
                let values = self.expressions()?;
                Ok(Stmt::Assign { names, values })
            }
            other => Err(self.fault(format!("unexpected {other}"))),
        }
    }

    fn name(&mut self) -> Result<String, Fault> {
        match self.advance() {
            Tok::Name(name) => Ok(name),
            other => Err(self.fault(format!("expected a name, found {other}"))),
        }
    }

    fn names(&mut self) -> Result<Vec<String>, Fault> {
        let mut names = vec![self.name()?];
        while self.eat(&Tok::Symbol(",")) {
            names.push(self.name()?);
        }
        Ok(names)
    }

    /// A name with `.field` parts, as one dotted name; an index `[...]` is outside the subset.
    fn dotted(&mut self) -> Result<String, Fault> {
        let mut name = self.name()?;
        while self.eat(&Tok::Symbol(".")) {
            name.push('.');
            name.push_str(&self.name()?);
        }
        if matches!(self.peek(), Tok::Symbol("[")) {
            return Err(self.fault("a table index"));
        }
        Ok(name)
    }

    /// The call of `name` (its `:method` part joined with `.`) and its arguments.
    fn call(&mut self, mut name: String, line: u32) -> Result<Call, Fault> {
        if self.eat(&Tok::Symbol(":")) {
            name.push('.');
            name.push_str(&self.name()?);
        }
        let args = match self.peek().clone() {
            Tok::Str(text) => {
                self.advance();
                vec![Expr::Str(text)]
            }
            Tok::Symbol("(") => {
                self.advance();
                if self.eat(&Tok::Symbol(")")) {
                    Vec::new()
                } else {
                    let args = self.expressions()?;
                    self.expect(Tok::Symbol(")"))?;
                    args
                }
            }
            other => return Err(self.fault(format!("expected arguments, found {other}"))),
        };
        if matches!(self.peek(), Tok::Symbol("(" | ":" | "." | "[")) {
            return Err(self.fault("a call of a call's result"));
        }
        Ok(Call { name, args, line })
    }

    fn expressions(&mut self) -> Result<Vec<Expr>, Fault> {
        let mut values = vec![self.expression()?];
        while self.eat(&Tok::Symbol(",")) {
            values.push(self.expression()?);
        }
        Ok(values)
    }

    fn expression(&mut self) -> Result<Expr, Fault> {
        self.binary(0)
    }

    /// Lua 5.1's precedence: `or` < `and` < comparison < `..` (right) < `+ -` < `* / %` < unary < `^` (right).
    fn binary(&mut self, min: u8) -> Result<Expr, Fault> {
        self.enter()?;
        let mut left = self.unary()?;
        while let Some((op, precedence, right_assoc)) = self.operator() {
            if precedence < min {
                break;
            }
            self.advance();
            let next = if right_assoc { precedence } else { precedence + 1 };
            let right = self.binary(next)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        self.leave();
        Ok(left)
    }

    fn operator(&self) -> Option<(BinOp, u8, bool)> {
        Some(match self.peek() {
            Tok::Keyword("or") => (BinOp::Or, 1, false),
            Tok::Keyword("and") => (BinOp::And, 2, false),
            Tok::Symbol("<") => (BinOp::Lt, 3, false),
            Tok::Symbol(">") => (BinOp::Gt, 3, false),
            Tok::Symbol("<=") => (BinOp::Le, 3, false),
            Tok::Symbol(">=") => (BinOp::Ge, 3, false),
            Tok::Symbol("~=") => (BinOp::Ne, 3, false),
            Tok::Symbol("==") => (BinOp::Eq, 3, false),
            Tok::Symbol("..") => (BinOp::Concat, 4, true),
            Tok::Symbol("+") => (BinOp::Add, 5, false),
            Tok::Symbol("-") => (BinOp::Sub, 5, false),
            Tok::Symbol("*") => (BinOp::Mul, 6, false),
            Tok::Symbol("/") => (BinOp::Div, 6, false),
            Tok::Symbol("%") => (BinOp::Mod, 6, false),
            Tok::Symbol("^") => (BinOp::Pow, 8, true),
            _ => return None,
        })
    }

    fn unary(&mut self) -> Result<Expr, Fault> {
        let op = match self.peek() {
            Tok::Keyword("not") => Some(UnOp::Not),
            Tok::Symbol("-") => Some(UnOp::Neg),
            Tok::Symbol("#") => return Err(self.fault("the length operator")),
            _ => None,
        };
        if let Some(op) = op {
            self.advance();
            self.enter()?;
            // Unary binds tighter than everything but `^`.
            let operand = self.binary(7)?;
            self.leave();
            return Ok(Expr::Unary(op, Box::new(operand)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr, Fault> {
        let line = self.line();
        match self.peek().clone() {
            Tok::Keyword("nil") => {
                self.advance();
                Ok(Expr::Nil)
            }
            Tok::Keyword("true") => {
                self.advance();
                Ok(Expr::Bool(true))
            }
            Tok::Keyword("false") => {
                self.advance();
                Ok(Expr::Bool(false))
            }
            Tok::Number(value) => {
                self.advance();
                Ok(Expr::Number(value))
            }
            Tok::Str(text) => {
                self.advance();
                Ok(Expr::Str(text))
            }
            Tok::Symbol("(") => {
                self.advance();
                let inner = self.expression()?;
                self.expect(Tok::Symbol(")"))?;
                Ok(inner)
            }
            Tok::Name(_) => {
                let name = self.dotted()?;
                if matches!(self.peek(), Tok::Symbol("(" | ":") | Tok::Str(_)) {
                    return Ok(Expr::Call(self.call(name, line)?));
                }
                Ok(Expr::Name(name))
            }
            Tok::Symbol("{") => Err(self.fault("a table")),
            Tok::Keyword("function") => Err(self.fault("a function")),
            Tok::Symbol("...") => Err(self.fault("`...`")),
            other => Err(self.fault(format!("unexpected {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: Vec<Expr>, line: u32) -> Expr {
        Expr::Call(Call {
            name: name.into(),
            args,
            line,
        })
    }

    /// MAP-909: the form every script has: a row of `if EVENT == n then` blocks with locals, calls and returns.
    #[test]
    fn map_909_a_script_of_event_blocks() {
        let script = read(
            br#"-- a synthetic script
local NPC = 14301
if EVENT == 100 then
    SelectMsg(UID, 2, -1, 4001, NPC, 10, 101, 11, 102)
elseif EVENT == 101 then
    local count = HowmuchItem(UID, 910001000)
    if count >= 3 and CheckNation(UID) ~= 2 then
        RobItem(UID, 910001000, 3); GiveItem(UID, 910002000, 1)
    else
        NpcMsg(UID, 4002, NPC)
    end
    return
end
"#,
        )
        .unwrap();
        assert_eq!(script.block.len(), 2);
        assert_eq!(
            script.block[0],
            Stmt::Local {
                names: vec!["NPC".into()],
                values: vec![Expr::Number(14301.0)]
            }
        );
        let Stmt::If { branches, otherwise } = &script.block[1] else {
            panic!()
        };
        assert!(otherwise.is_none());
        assert_eq!(branches.len(), 2);
        assert_eq!(
            branches[0].0,
            Expr::Binary(
                BinOp::Eq,
                Box::new(Expr::Name("EVENT".into())),
                Box::new(Expr::Number(100.0))
            )
        );
        let Stmt::If {
            branches: inner,
            otherwise: Some(other),
        } = &branches[1].1[1]
        else {
            panic!()
        };
        assert_eq!(
            inner[0].0,
            Expr::Binary(
                BinOp::And,
                Box::new(Expr::Binary(
                    BinOp::Ge,
                    Box::new(Expr::Name("count".into())),
                    Box::new(Expr::Number(3.0))
                )),
                Box::new(Expr::Binary(
                    BinOp::Ne,
                    Box::new(call("CheckNation", vec![Expr::Name("UID".into())], 7)),
                    Box::new(Expr::Number(2.0))
                ))
            )
        );
        assert_eq!(inner[0].1.len(), 2, "two calls on one line, split by `;`");
        assert!(matches!(&other[0], Stmt::Call(Call { name, .. }) if name == "NpcMsg"));
        assert_eq!(branches[1].1.last(), Some(&Stmt::Return(Vec::new())));
    }

    /// MAP-909: a loop inside an event block makes that block unreadable, not the others; at the top level it makes
    /// the file unreadable.
    #[test]
    fn map_909_an_unreadable_block_stays_in_its_block() {
        let script = read(
            b"if EVENT == 1 then\n  for i = 1, 3 do GiveItem(UID, 1, i) end\n  NpcMsg(UID, 5)\nelseif EVENT == 2 then\n  NpcMsg(UID, 6)\nend\n",
        )
        .unwrap();
        let Stmt::If { branches, .. } = &script.block[0] else {
            panic!()
        };
        assert!(matches!(&branches[0].1[..], [Stmt::Unreadable { line: 2, .. }]));
        assert!(matches!(&branches[1].1[0], Stmt::Call(Call { name, .. }) if name == "NpcMsg"));
        for source in [
            "while true do end\n",
            "local t = {1, 2}\n",
            "function f() end\n",
            "x = y[1]\n",
        ] {
            assert!(
                matches!(read(source.as_bytes()), Err(LuaError::Unreadable { .. })),
                "{source}"
            );
        }
    }

    /// Lua 5.1's precedence and associativity: `^` right, `..` right, unary minus below `^`.
    #[test]
    fn map_909_precedence() {
        let value = |source: &str| {
            let Stmt::Local { values, .. } = read(format!("local x = {source}").as_bytes())
                .unwrap()
                .block
                .remove(0)
            else {
                panic!()
            };
            values.into_iter().next().unwrap()
        };
        let n = |v: f64| Box::new(Expr::Number(v));
        assert_eq!(
            value("1 + 2 * 3"),
            Expr::Binary(
                BinOp::Add,
                n(1.0),
                Box::new(Expr::Binary(BinOp::Mul, n(2.0), n(3.0)))
            )
        );
        assert_eq!(
            value("-2 ^ 2"),
            Expr::Unary(UnOp::Neg, Box::new(Expr::Binary(BinOp::Pow, n(2.0), n(2.0))))
        );
        assert_eq!(
            value("2 ^ 3 ^ 2"),
            Expr::Binary(
                BinOp::Pow,
                n(2.0),
                Box::new(Expr::Binary(BinOp::Pow, n(3.0), n(2.0)))
            )
        );
        assert_eq!(
            value("1 - 2 - 3"),
            Expr::Binary(
                BinOp::Sub,
                Box::new(Expr::Binary(BinOp::Sub, n(1.0), n(2.0))),
                n(3.0)
            )
        );
        assert_eq!(value("0x10"), Expr::Number(16.0));
        assert_eq!(value("1.5e2"), Expr::Number(150.0));
        assert_eq!(value("'a\\tb'"), Expr::Str("a\tb".into()));
        assert_eq!(value("[[long\nstring]]"), Expr::Str("long\nstring".into()));
    }

    /// MAP-909: the bounds: 1 MiB, nesting 64; bytes that aren't UTF-8 are read as CP949.
    #[test]
    fn map_909_bounds_and_encoding() {
        assert!(matches!(
            read(&vec![b' '; MAX_BYTES + 1]),
            Err(LuaError::TooLarge(_))
        ));
        let deep = format!(
            "{}NpcMsg(UID, 1){}",
            "if EVENT == 1 then ".repeat(65),
            " end".repeat(65)
        );
        assert!(matches!(read(deep.as_bytes()), Err(LuaError::Unreadable { .. })));
        let shallow = format!(
            "{}NpcMsg(UID, 1){}",
            "if EVENT == 1 then ".repeat(60),
            " end".repeat(60)
        );
        assert!(read(shallow.as_bytes()).is_ok());
        let parens = format!("local x = {}1{}", "(".repeat(100), ")".repeat(100));
        assert!(read(parens.as_bytes()).is_err());
        // 0xB0 0xA1 is a CP949 syllable, not UTF-8.
        let mut bytes = b"local s = \"".to_vec();
        bytes.extend([0xB0, 0xA1]);
        bytes.extend(b"\"\n");
        let Stmt::Local { values, .. } = &read(&bytes).unwrap().block[0] else {
            panic!()
        };
        assert!(matches!(&values[0], Expr::Str(text) if text.chars().count() == 1));
        let mut marked = vec![0xEF, 0xBB, 0xBF];
        marked.extend(b"NpcMsg(UID, 1)\n");
        assert!(read(&marked).is_ok(), "a byte order mark is skipped");
    }

    /// No input panics or loops: a run over pseudo-random token soup and bytes (the fuzz target does more).
    #[test]
    fn map_909_no_input_panics() {
        let pieces = [
            "if", "then", "else", "elseif", "end", "EVENT", "==", "1", "(", ")", "local", "x", "=", ",",
            "for", "do", "while", "{", "}", "\"s\"", "--c\n", "[[", "]]", "..", "-", "not", "return", ";",
            "f", ":", ".", "[",
        ];
        let mut state = 0x2545_f491_u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        for _ in 0..2_000 {
            let length = (next() % 40) as usize;
            let text: Vec<&str> = (0..length)
                .map(|_| pieces[next() as usize % pieces.len()])
                .collect();
            let _ = read(text.join(" ").as_bytes());
            let bytes: Vec<u8> = (0..length).map(|_| next() as u8).collect();
            let _ = read(&bytes);
        }
    }
}
