#![forbid(unsafe_code)]
//! Bounded trusted scalar bootstrap; no external code generator.
pub const MAX_SOURCE: usize = 4096;
const MAX_TOKENS: usize = 256;
const MAX_DEPTH: usize = 32;
mod cfg;
mod callable;
mod module_names;
pub mod select_arms;
mod select_arms_v1;
pub mod context;
pub mod header;
pub mod http_actor;
pub mod runtime;
pub mod owner;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Mod,
    BitAnd,
    ShiftLeft,
    ShiftRight,
}
#[derive(Debug)]
pub enum Expr {
    Int(i64),
    Name(String),
    Local(usize),
    Block(Vec<Expr>, Box<Expr>),
    Select(Predicate, Box<Expr>, Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    /// `await upstream(arg)`: a host-supplied asynchronous operation. The
    /// reference evaluator resolves it through a host function; SSA lowering
    /// represents it as `Ssa::Suspend`, and MIR/codegen reject it until
    /// state-machine emission lands (see docs/async-guest-syntax.md).
    Await(Box<Expr>),
}
#[derive(Debug)]
pub enum Predicate {
    Bool(bool),
    Compare(Order, Box<Expr>, Box<Expr>),
}
/// Signed 64-bit comparisons: `eq`, `<` and `>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Equal,
    Less,
    Greater,
}
impl Order {
    fn holds(self, a: i64, b: i64) -> bool {
        match self {
            Order::Equal => a == b,
            Order::Less => a < b,
            Order::Greater => a > b,
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Limit,
    Unsupported,
    Syntax,
    LiteralRange,
    Overflow,
    DivisionByZero,
    ShiftRange,
    ConstOverflow,
    ConstDivisionByZero,
    ConstShiftRange,
    UnknownName,
    DuplicateBinding,
    Callback(&'static str),
    /// A module error; the text is its diagnostic code.
    Module(&'static str),
}

#[derive(Debug, PartialEq)]
enum Token<'a> {
    Word(&'a str),
    Num(&'a str),
    Punct(u8),
    Scoped(&'a str),
    Pipe,
    Assign,
    DotBang,
    FatArrow,
    ThinArrow,
    ShiftLeft,
    ShiftRight,
}
fn lex(s: &str) -> Result<Vec<Token<'_>>, Error> {
    lex_starts(s).map(|(tokens, _)| tokens)
}
/// The tokens and the byte offset where each one starts.
fn lex_starts(s: &str) -> Result<(Vec<Token<'_>>, Vec<usize>), Error> {
    if s.len() > MAX_SOURCE {
        return Err(Error::Limit);
    }
    if !s.is_ascii() {
        return Err(Error::Unsupported);
    }
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut starts = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b[i..].starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        starts.push(start);
        if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(Token::Word(&s[start..i]));
        } else if b[i].is_ascii_digit() {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            out.push(Token::Num(&s[start..i]));
        } else if s[i..].starts_with("::") {
            if out.len() >= MAX_TOKENS { return Err(Error::Limit); }
            if b.get(i+2).is_none_or(|c| !c.is_ascii_alphabetic() && *c != b'_') {
                out.push(Token::Punct(b'$'));
                i += 2;
                continue;
            }
            if i == 0 || b[i - 1].is_ascii_whitespace() {
                return Err(Error::Syntax);
            }
            i += 2;
            let member = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            if b.get(i) == Some(&b'!') {
                i += 1;
            } else if b.get(i).is_some_and(|c| !c.is_ascii_whitespace() && !b";,)".contains(c)) {
                return Err(Error::Syntax);
            }
            out.push(Token::Scoped(&s[member..i]));
        } else if s[i..].starts_with("<<<") || s[i..].starts_with(">>>") {
            out.push(if b[i] == b'<' { Token::ShiftLeft } else { Token::ShiftRight });
            i += 3;
        } else if s[i..].starts_with("|>") || s[i..].starts_with("<-") {
            out.push(if b[i] == b'|' { Token::Pipe } else { Token::Assign });
            i += 2;
        } else if s[i..].starts_with(".!") {
            if i == 0 || b[i-1].is_ascii_whitespace() || !b.get(i+2).is_some_and(u8::is_ascii_whitespace) {
                return Err(Error::Syntax);
            }
            out.push(Token::DotBang);
            i += 2;
        } else if b[i] == b'!' && (i == 0 || b[i-1].is_ascii_whitespace()) {
            return Err(Error::Syntax);
        } else if s[i..].starts_with("=>") || s[i..].starts_with("->") {
            out.push(if b[i] == b'=' { Token::FatArrow } else { Token::ThinArrow });
            i += 2;
        } else if b"():{};+-*/.,=|$!@<>&".contains(&b[i]) {
            out.push(Token::Punct(b[i]));
            i += 1;
        } else {
            return Err(Error::Unsupported);
        }
        if out.len() > MAX_TOKENS {
            return Err(Error::Limit);
        }
    }
    Ok((out, starts))
}
struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    at: usize,
}
impl<'a> Parser<'a> {
    fn take(&mut self, t: Token<'a>) -> bool {
        if self.tokens.get(self.at) == Some(&t) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn require(&mut self, t: Token<'a>) -> Result<(), Error> {
        if self.take(t) {
            Ok(())
        } else {
            Err(Error::Syntax)
        }
    }
    fn atom(&mut self, depth: usize) -> Result<Expr, Error> {
        if depth > MAX_DEPTH {
            return Err(Error::Limit);
        }
        if self.take(Token::Word("await")) {
            self.require(Token::Word("upstream"))?;
            self.require(Token::Punct(b'('))?;
            let arg = self.expr(depth + 1)?;
            self.require(Token::Punct(b')'))?;
            return Ok(Expr::Await(Box::new(arg)));
        }
        let head = if self.take(Token::Word("if")) {
            Some(false)
        } else if self.take(Token::Word("ifnot")) || self.take(Token::Word("unless")) {
            Some(true)
        } else {
            None
        };
        if let Some(negated) = head {
            let condition = if self.take(Token::Word("true")) {
                Predicate::Bool(true)
            } else if self.take(Token::Word("false")) {
                Predicate::Bool(false)
            } else {
                // Bitwise AND has lower precedence than a comparison.
                let a = self.shift(depth + 1)?;
                let order = if self.take(Token::Word("eq")) {
                    Order::Equal
                } else if self.take(Token::Punct(b'<')) {
                    Order::Less
                } else if self.take(Token::Punct(b'>')) {
                    Order::Greater
                } else {
                    return Err(Error::Syntax);
                };
                let b = self.shift(depth + 1)?;
                Predicate::Compare(order, Box::new(a), Box::new(b))
            };
            self.require(Token::Word("then"))?;
            let yes = self.expr(depth + 1)?;
            self.require(Token::Word("else"))?;
            let no = self.expr(depth + 1)?;
            self.require(Token::Word("fi"))?;
            let (yes, no) = if negated { (no, yes) } else { (yes, no) };
            return Ok(Expr::Select(condition, Box::new(yes), Box::new(no)));
        }
        if self.take(Token::Punct(b'(')) {
            let e = self.expr(depth + 1)?;
            self.require(Token::Punct(b')'))?;
            return Ok(e);
        }
        if self.take(Token::Word("Integer")) {
            self.require(Token::Punct(b'.'))?;
            let op = if self.take(Token::Word("rem")) {
                Op::Rem
            } else if self.take(Token::Word("mod")) {
                Op::Mod
            } else {
                return Err(Error::Unsupported);
            };
            self.require(Token::Punct(b'('))?;
            let a = self.expr(depth + 1)?;
            self.require(Token::Punct(b','))?;
            let b = self.expr(depth + 1)?;
            self.require(Token::Punct(b')'))?;
            return Ok(Expr::Binary(op, Box::new(a), Box::new(b)));
        }
        let negative = self.take(Token::Punct(b'-'));
        match self.tokens.get(self.at) {
            Some(Token::Num(s)) => {
                let n = s.parse::<i128>().map_err(|_| Error::LiteralRange)?;
                let signed = if negative { -n } else { n };
                self.at += 1;
                Ok(Expr::Int(
                    i64::try_from(signed).map_err(|_| Error::LiteralRange)?,
                ))
            }
            Some(Token::Word(s)) if !negative && !reserved(s) => {
                let name = (*s).to_owned();
                self.at += 1;
                Ok(Expr::Name(name))
            }
            _ => Err(Error::Syntax),
        }
    }
    fn product(&mut self, depth: usize) -> Result<Expr, Error> {
        let mut e = self.atom(depth)?;
        loop {
            let op = if self.take(Token::Punct(b'*')) {
                Op::Mul
            } else if self.take(Token::Punct(b'/')) {
                Op::Div
            } else {
                break;
            };
            e = Expr::Binary(op, Box::new(e), Box::new(self.atom(depth)?));
        }
        Ok(e)
    }
    fn additive(&mut self, depth: usize) -> Result<Expr, Error> {
        let mut e = self.product(depth)?;
        loop {
            let op = if self.take(Token::Punct(b'+')) {
                Op::Add
            } else if self.take(Token::Punct(b'-')) {
                Op::Sub
            } else {
                break;
            };
            e = Expr::Binary(op, Box::new(e), Box::new(self.product(depth)?));
        }
        Ok(e)
    }
    fn shift(&mut self, depth: usize) -> Result<Expr, Error> {
        let mut e = self.additive(depth)?;
        loop {
            let op = if self.take(Token::ShiftLeft) {
                Op::ShiftLeft
            } else if self.take(Token::ShiftRight) {
                Op::ShiftRight
            } else {
                break;
            };
            e = Expr::Binary(op, Box::new(e), Box::new(self.additive(depth)?));
        }
        Ok(e)
    }
    fn expr(&mut self, depth: usize) -> Result<Expr, Error> {
        let mut e = self.shift(depth)?;
        while self.take(Token::Punct(b'&')) {
            e = Expr::Binary(Op::BitAnd, Box::new(e), Box::new(self.shift(depth)?));
        }
        Ok(e)
    }
}
fn reserved(s: &str) -> bool {
    matches!(
        s,
        "pub"
            | "fnc"
            | "main"
            | "int"
            | "return"
            | "Integer"
            | "rem"
            | "mod"
            | "const"
            | "val"
            | "let"
            | "set"
            | "mut"
            | "true"
            | "false"
            | "actor"
            | "class"
            | "struct"
            | "define"
            | "if"
            | "ifnot"
            | "unless"
            | "then"
            | "else"
            | "fi"
            | "eq"
            | "elif"
            | "while"
            | "end"
            | "await"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScalarType {
    I64,
}

#[derive(Debug)]
struct HirExpr {
    ty: ScalarType,
    kind: HirKind,
}
#[derive(Debug)]
enum HirKind {
    Literal(i64),
    Constant { binding: usize, value: i64 },
    Runtime { binding: usize, slot: usize },
    Checked(Op, Box<HirExpr>, Box<HirExpr>),
    Select(HirPredicate, Box<HirExpr>, Box<HirExpr>),
    Suspend(Box<HirExpr>),
}
#[derive(Debug)]
enum HirPredicate {
    Bool(bool),
    Compare(Order, Box<HirExpr>, Box<HirExpr>),
}
#[derive(Debug)]
struct ConstBinding {
    name: String,
    ty: ScalarType,
    value: BindingValue,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BindingValue {
    Const(i64),
    Runtime(usize),
}
struct HirProgram {
    bindings: Vec<ConstBinding>,
    runtime: Vec<HirExpr>,
    result: HirExpr,
    param_count: usize,
}

fn resolve(e: &Expr, bindings: &[ConstBinding], in_const: bool) -> Result<HirExpr, Error> {
    let kind = match e {
        Expr::Int(n) => HirKind::Literal(*n),
        Expr::Name(name) => {
            let (binding, b) = bindings
                .iter()
                .enumerate()
                .find(|(_, b)| b.name == *name)
                .ok_or(Error::UnknownName)?;
            if b.ty != ScalarType::I64 {
                return Err(Error::Unsupported);
            }
            match b.value {
                BindingValue::Const(value) => HirKind::Constant { binding, value },
                BindingValue::Runtime(slot) if !in_const => HirKind::Runtime { binding, slot },
                BindingValue::Runtime(_) => return Err(Error::Unsupported),
            }
        }
        Expr::Local(_) | Expr::Block(_, _) => return Err(Error::Syntax),
        Expr::Select(condition, yes, no) => {
            let condition = match condition {
                Predicate::Bool(v) => HirPredicate::Bool(*v),
                Predicate::Compare(order, a, b) => HirPredicate::Compare(
                    *order,
                    Box::new(resolve(a, bindings, in_const)?),
                    Box::new(resolve(b, bindings, in_const)?),
                ),
            };
            HirKind::Select(
                condition,
                Box::new(resolve(yes, bindings, in_const)?),
                Box::new(resolve(no, bindings, in_const)?),
            )
        }
        Expr::Binary(op, a, b) => {
            // The initial constexpr profile excludes named call syntax.
            if in_const && matches!(op, Op::Rem | Op::Mod) {
                return Err(Error::Unsupported);
            }
            let a = resolve(a, bindings, in_const)?;
            let b = resolve(b, bindings, in_const)?;
            if a.ty != ScalarType::I64 || b.ty != ScalarType::I64 {
                return Err(Error::Unsupported);
            }
            HirKind::Checked(*op, Box::new(a), Box::new(b))
        }
        Expr::Await(arg) => {
            if in_const {
                return Err(Error::Unsupported);
            }
            let arg = resolve(arg, bindings, in_const)?;
            if arg.ty != ScalarType::I64 {
                return Err(Error::Unsupported);
            }
            HirKind::Suspend(Box::new(arg))
        }
    };
    Ok(HirExpr {
        ty: ScalarType::I64,
        kind,
    })
}

// Erase typed constants only after validating their lexical binding identity.
fn erase_hir(e: &HirExpr, bindings: &[ConstBinding]) -> Result<Expr, Error> {
    if e.ty != ScalarType::I64 {
        return Err(Error::Unsupported);
    }
    Ok(match &e.kind {
        HirKind::Literal(n) => Expr::Int(*n),
        HirKind::Constant { binding, value } => {
            let b = bindings.get(*binding).ok_or(Error::UnknownName)?;
            if b.ty != e.ty || b.value != BindingValue::Const(*value) {
                return Err(Error::Syntax);
            }
            Expr::Int(*value)
        }
        HirKind::Runtime { binding, slot } => {
            let b = bindings.get(*binding).ok_or(Error::UnknownName)?;
            if b.ty != e.ty || b.value != BindingValue::Runtime(*slot) {
                return Err(Error::Syntax);
            }
            Expr::Local(*slot)
        }
        HirKind::Select(condition, yes, no) => {
            let condition = match condition {
                HirPredicate::Bool(v) => Predicate::Bool(*v),
                HirPredicate::Compare(order, a, b) => Predicate::Compare(
                    *order,
                    Box::new(erase_hir(a, bindings)?),
                    Box::new(erase_hir(b, bindings)?),
                ),
            };
            Expr::Select(
                condition,
                Box::new(erase_hir(yes, bindings)?),
                Box::new(erase_hir(no, bindings)?),
            )
        }
        HirKind::Checked(op, a, b) => Expr::Binary(
            *op,
            Box::new(erase_hir(a, bindings)?),
            Box::new(erase_hir(b, bindings)?),
        ),
        HirKind::Suspend(arg) => Expr::Await(Box::new(erase_hir(arg, bindings)?)),
    })
}

/// Turns the members of file-local modules into plain functions.
fn flatten_modules(source: &str) -> Result<String, Error> {
    use module_names::Piece;
    let (tokens, starts) = lex_starts(source)?;
    let pieces: Vec<_> = tokens.iter().map(|t| match t {
        Token::Word(word) => Piece::Word(word),
        Token::Punct(value) => Piece::Punct(*value),
        Token::Scoped(_) => Piece::Selector,
        _ => Piece::Other,
    }).collect();
    let mut out = String::new();
    let mut kept = 0;
    for edit in module_names::flatten(&pieces, reserved).map_err(Error::Module)? {
        out.push_str(&source[kept..starts[edit.tokens.start]]);
        out.push_str(edit.name.as_deref().unwrap_or(" "));
        // Every edit ends in a word or in one punctuation byte.
        let last = edit.tokens.end - 1;
        kept = starts[last] + match pieces[last] { Piece::Word(word) => word.len(), _ => 1 };
    }
    out.push_str(&source[kept..]);
    Ok(out)
}
struct LinkedCoreSource {
    source: String,
    imported_function: Option<&'static str>,
}

/// Link one reviewed scalar import from the byte-pinned library source.
/// The expanded program still passes the normal source and token limits.
fn registered_import(source: &str) -> Result<Option<LinkedCoreSource>, Error> {
    let trimmed = source.trim_start();
    if !trimmed.starts_with("import") && !trimmed.starts_with("//") {
        return Ok(None);
    }
    use Token::{Punct as P, Word as W};
    let (tokens, starts) = lex_starts(source)?;
    if !matches!(tokens.first(), Some(W("import"))) {
        return Ok(None);
    }
    let (canonical, imported_function, namespace, end_token) = match tokens.as_slice() {
        [W("import"), W("fnc"), W("identity"), W("from"), W("core"), P(b'.'), W("identity"), P(b';'), ..] =>
            (include_str!("../library/core/identity.atto"), Some("identity"), None, 7),
        [W("import"), W("module"), W("PerfIds"), W("from"), W("core"), P(b'.'), W("perf_ids"), P(b';'), ..] =>
            (include_str!("../library/core/perf_ids.atto"), None, None, 7),
        [W("import"), W("namespace" | "ns"), W("u32_endian"), W("from"), W("core"), P(b'.'), W("u32_endian"), P(b';'), ..] =>
            (include_str!("../library/core/u32_endian.atto"), None, Some("u32_endian"), 7),
        [W("import"), W("namespace" | "ns"), W("u32_endian"), W("as"), W(binding), W("from"), W("core"), P(b'.'), W("u32_endian"), P(b';'), ..] =>
            (include_str!("../library/core/u32_endian.atto"), None, Some(*binding), 9),
        _ => return Err(Error::Unsupported),
    };
    let guest = &source[starts[end_token] + 1..];
    let source = match namespace {
        // Namespace imports give flat canonical functions a lexical scope.
        // The existing module resolver validates aliases, members and arity.
        Some(binding) => format!("define module {binding} as\n{canonical}\nend\n{guest}"),
        None => format!("{canonical}\n{guest}"),
    };
    Ok(Some(LinkedCoreSource { source, imported_function }))
}

fn parse_hir(source: &str) -> Result<HirProgram, Error> {
    let linked = registered_import(source)?;
    let source = &flatten_modules(linked.as_ref().map_or(source, |link| &link.source))?;
    let mut p = Parser {
        tokens: lex(source)?,
        at: 0,
    };
    if matches!(p.tokens.first(), Some(Token::Word("fnc" | "type" | "define") | Token::Punct(b'@')))
        || matches!(p.tokens.as_slice(), [Token::Word("pub"), Token::Word("fnc"), Token::Word(name), ..] if *name != "main")
    {
        return callable::lower(p, linked.as_ref().and_then(|link| link.imported_function));
    }
    for t in [Token::Word("pub"), Token::Word("fnc"), Token::Word("main")] {
        p.require(t)?;
    }
    p.require(Token::Punct(b'('))?;
    let mut bindings: Vec<ConstBinding> = Vec::new();
    let mut param_count = 0usize;
    if !p.take(Token::Punct(b')')) {
        loop {
            let type_first = p.take(Token::Word("int"));
            let name = match p.tokens.get(p.at) {
                Some(Token::Word(s)) if !reserved(s) => (*s).to_owned(),
                _ => return Err(Error::Syntax),
            };
            p.at += 1;
            if bindings.iter().any(|b| b.name == name) {
                return Err(Error::DuplicateBinding);
            }
            if !type_first {
                p.require(Token::Punct(b':'))?;
                p.require(Token::Word("int"))?;
            }
            bindings.push(ConstBinding {
                name,
                ty: ScalarType::I64,
                value: BindingValue::Runtime(param_count),
            });
            param_count += 1;
            if p.take(Token::Punct(b',')) {
                continue;
            }
            p.require(Token::Punct(b')'))?;
            break;
        }
    }
    if !p.take(Token::ThinArrow) {
        p.require(Token::Punct(b':'))?;
    }
    for t in [Token::Word("int"), Token::Punct(b'{')] {
        p.require(t)?;
    }
    let mut runtime = Vec::new();
    loop {
        let is_const = if p.take(Token::Word("const")) {
            p.require(Token::Word("int"))?;
            true
        } else if p.take(Token::Word("int")) {
            true
        } else if p.take(Token::Word("val")) {
            p.take(Token::Word("int"));
            false
        } else {
            break;
        };
        let name = match p.tokens.get(p.at) {
            Some(Token::Word(s)) if !reserved(s) => (*s).to_owned(),
            _ => return Err(Error::Syntax),
        };
        p.at += 1;
        if bindings.iter().any(|b| b.name == name) {
            return Err(Error::DuplicateBinding);
        }
        p.require(Token::Punct(b'='))?;
        let init = p.expr(0)?;
        p.require(Token::Punct(b';'))?;
        let typed = resolve(&init, &bindings, is_const)?;
        let value = if is_const {
            let resolved = erase_hir(&typed, &bindings)?;
            BindingValue::Const(evaluate(&resolved).map_err(|e| match e {
                Error::Overflow => Error::ConstOverflow,
                Error::DivisionByZero => Error::ConstDivisionByZero,
                Error::ShiftRange => Error::ConstShiftRange,
                other => other,
            })?)
        } else {
            let slot = param_count + runtime.len();
            runtime.push(typed);
            BindingValue::Runtime(slot)
        };
        bindings.push(ConstBinding {
            name,
            ty: ScalarType::I64,
            value,
        });
    }
    p.require(Token::Word("return"))?;
    let result = p.expr(0)?;
    p.require(Token::Punct(b';'))?;
    p.require(Token::Punct(b'}'))?;
    if p.at != p.tokens.len() {
        return Err(Error::Unsupported);
    }
    let result = resolve(&result, &bindings, false)?;
    Ok(HirProgram {
        bindings,
        runtime,
        result,
        param_count,
    })
}

/// The checked signature of the single exported function this backend
/// supports: `pub fnc main(params: int): int`. Header generation derives
/// from this, never from source text, so body-only changes cannot alter
/// the emitted interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionSignature {
    /// Exported function name (always `main` in this backend).
    pub name: String,
    /// Parameter names in declaration order; every parameter is `int`.
    pub params: Vec<String>,
}

impl FunctionSignature {
    /// C ABI symbol for this function.
    pub fn c_symbol(&self) -> String {
        format!("atto_{}", self.name)
    }
}

/// Parse and return the checked signature of a program.
pub fn function_signature(source: &str) -> Result<FunctionSignature, Error> {
    let program = parse_hir(source)?;
    let params = program
        .bindings
        .iter()
        .take(program.param_count)
        .map(|b| b.name.clone())
        .collect();
    Ok(FunctionSignature {
        name: "main".to_owned(),
        params,
    })
}

pub fn parse(source: &str) -> Result<Expr, Error> {
    let program = parse_hir(source)?;
    if program.param_count > 0 {
        // Unbound parameters fail closed; use parse_args to supply values.
        return Err(Error::Unsupported);
    }
    let result = erase_hir(&program.result, &program.bindings)?;
    if program.runtime.is_empty() {
        return Ok(result);
    }
    let initializers = program
        .runtime
        .iter()
        .map(|e| erase_hir(e, &program.bindings))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Expr::Block(initializers, Box::new(result)))
}

/// Parse a program with parameters, binding each parameter to a supplied
/// `i64` literal in declaration order. Fails closed on arity mismatch.
pub fn parse_args(source: &str, args: &[i64]) -> Result<Expr, Error> {
    let program = parse_hir(source)?;
    if args.len() != program.param_count {
        return Err(Error::Unsupported);
    }
    let mut initializers: Vec<Expr> = args.iter().map(|n| Expr::Int(*n)).collect();
    for e in &program.runtime {
        initializers.push(erase_hir(e, &program.bindings)?);
    }
    let result = erase_hir(&program.result, &program.bindings)?;
    if initializers.is_empty() {
        Ok(result)
    } else {
        Ok(Expr::Block(initializers, Box::new(result)))
    }
}

/// Evaluate a parameterized program with parameters bound to `args`.
pub fn evaluate_args(source: &str, args: &[i64]) -> Result<i64, Error> {
    evaluate(&parse_args(source, args)?)
}

/// Evaluate a parameterized program, resolving `await upstream(n)` through
/// the host-supplied `upstream` function.
pub fn evaluate_args_with_upstream(
    source: &str,
    args: &[i64],
    upstream: &dyn Fn(i64) -> Result<i64, Error>,
) -> Result<i64, Error> {
    evaluate_with_upstream(&parse_args(source, args)?, Some(upstream))
}
// Independent wide-integer evaluator: not a native execution substitute.
pub fn evaluate(e: &Expr) -> Result<i64, Error> {
    evaluate_with_upstream(e, None)
}

/// Evaluate with a host-supplied `upstream` operation for `await upstream(n)`.
/// Without a host function, `await` fails closed with `Unsupported`.
pub fn evaluate_with_upstream(
    e: &Expr,
    upstream: Option<&dyn Fn(i64) -> Result<i64, Error>>,
) -> Result<i64, Error> {
    if let Expr::Block(initializers, result) = e {
        let mut locals = Vec::new();
        for init in initializers {
            locals.push(evaluate_local(init, &locals, upstream)?);
        }
        return evaluate_local(result, &locals, upstream);
    }
    evaluate_local(e, &[], upstream)
}
fn evaluate_local(
    e: &Expr,
    locals: &[i64],
    upstream: Option<&dyn Fn(i64) -> Result<i64, Error>>,
) -> Result<i64, Error> {
    match e {
        Expr::Int(n) => Ok(*n),
        Expr::Name(_) => Err(Error::UnknownName),
        Expr::Local(slot) => locals.get(*slot).copied().ok_or(Error::UnknownName),
        Expr::Block(_, _) => Err(Error::Syntax),
        Expr::Await(arg) => {
            let arg = evaluate_local(arg, locals, upstream)?;
            match upstream {
                Some(f) => f(arg),
                None => Err(Error::Unsupported),
            }
        }
        Expr::Select(c, yes, no) => {
            let flag = match c {
                Predicate::Bool(v) => *v,
                Predicate::Compare(order, a, b) => order.holds(
                    evaluate_local(a, locals, upstream)?,
                    evaluate_local(b, locals, upstream)?,
                ),
            };
            evaluate_local(if flag { yes } else { no }, locals, upstream)
        }
        Expr::Binary(op, a, b) => {
            let a = i128::from(evaluate_local(a, locals, upstream)?);
            let b = i128::from(evaluate_local(b, locals, upstream)?);
            let n = match op {
                Op::Add => a + b,
                Op::Sub => a - b,
                Op::Mul => a * b,
                Op::Div => {
                    if b == 0 {
                        return Err(Error::DivisionByZero);
                    }
                    a / b
                }
                Op::Rem => {
                    if b == 0 {
                        return Err(Error::DivisionByZero);
                    }
                    a % b
                }
                Op::Mod => {
                    if b == 0 {
                        return Err(Error::DivisionByZero);
                    }
                    a.rem_euclid(b)
                }
                Op::BitAnd => i128::from((a as i64) & (b as i64)),
                Op::ShiftLeft | Op::ShiftRight => {
                    if !(0..64).contains(&b) {
                        return Err(Error::ShiftRange);
                    }
                    let bits = if *op == Op::ShiftLeft {
                        (a as u64) << (b as u32)
                    } else {
                        (a as u64) >> (b as u32)
                    };
                    i128::from(bits as i64)
                }
            };
            i64::try_from(n).map_err(|_| Error::Overflow)
        }
    }
}
/// Checked stack MIR. An operation consumes two i64 values and may trap
/// on overflow; there is exactly one successful result at termination.
#[derive(Clone, Copy, Debug)]
enum Inst {
    Const(i64),
    Checked(Op),
    Load(usize),
    Save(usize),
}
// Explicit straight-line SSA: instruction index is the unique i64 definition ID.
// This profile deliberately permits only stack-compatible, single-use operands.
#[derive(Clone, Copy, Debug)]
enum Ssa {
    Const(i64),
    Binary {
        op: Op,
        lhs: usize,
        rhs: usize,
    },
    /// Suspension point: `await upstream(arg)`. `arg` is the SSA id of the
    /// already-lowered argument; the result is the operation's `int`
    /// result, supplied on resume. MIR lowering rejects this until
    /// state-machine emission exists.
    Suspend {
        arg: usize,
    },
}
fn lower_ssa(e: &Expr, out: &mut Vec<Ssa>) -> Result<usize, Error> {
    if let Expr::Block(initializers, result) = e {
        let mut locals = Vec::new();
        for init in initializers {
            locals.push(lower_local_ssa(init, out, &locals)?);
        }
        return lower_local_ssa(result, out, &locals);
    }
    lower_local_ssa(e, out, &[])
}
fn lower_local_ssa(e: &Expr, out: &mut Vec<Ssa>, locals: &[usize]) -> Result<usize, Error> {
    let inst = match e {
        Expr::Int(n) => Ssa::Const(*n),
        Expr::Name(_) => return Err(Error::UnknownName),
        Expr::Local(slot) => return locals.get(*slot).copied().ok_or(Error::UnknownName),
        Expr::Block(_, _) => return Err(Error::Syntax),
        Expr::Select(..) => return Err(Error::Unsupported),
        Expr::Await(arg) => {
            let arg = lower_local_ssa(arg, out, locals)?;
            Ssa::Suspend { arg }
        }
        Expr::Binary(op, a, b) => {
            let lhs = lower_local_ssa(a, out, locals)?;
            let rhs = lower_local_ssa(b, out, locals)?;
            Ssa::Binary { op: *op, lhs, rhs }
        }
    };
    if out.len() >= MAX_TOKENS {
        return Err(Error::Limit);
    }
    let id = out.len();
    out.push(inst);
    Ok(id)
}
fn ssa_to_stack(ssa: &[Ssa], result: usize) -> Result<VerifiedMir, Error> {
    if ssa.len() > MAX_TOKENS {
        return Err(Error::Limit);
    }
    let mut stack = Vec::new();
    let mut code = Vec::new();
    for (id, inst) in ssa.iter().enumerate() {
        match *inst {
            Ssa::Const(n) => code.push(Inst::Const(n)),
            Ssa::Binary { op, lhs, rhs } => {
                if lhs >= id || rhs >= id || lhs == rhs {
                    return Err(Error::Syntax);
                }
                if stack.pop() != Some(rhs) || stack.pop() != Some(lhs) {
                    return Err(Error::Syntax);
                }
                code.push(Inst::Checked(op));
            }
            // Suspension has no synchronous MIR form; fail closed.
            Ssa::Suspend { .. } => return Err(Error::Unsupported),
        }
        stack.push(id);
    }
    if stack.as_slice() != [result] {
        return Err(Error::Syntax);
    }
    verify(code)
}
#[cfg(test)]
mod ssa_tests {
    use super::*;
    fn sub(lhs: usize, rhs: usize) -> Ssa {
        Ssa::Binary {
            op: Op::Sub,
            lhs,
            rhs,
        }
    }
    #[test]
    fn explicit_definition_order_and_fault_order() {
        assert!(ssa_to_stack(&[Ssa::Const(8), Ssa::Const(3), sub(0, 1)], 2).is_ok());
        for code in [
            vec![sub(0, 1)],                               // self / forward reference
            vec![Ssa::Const(8), Ssa::Const(3), sub(1, 0)], // reversed order
            vec![Ssa::Const(8), Ssa::Const(3), sub(0, 0)], // duplicate use
            vec![
                Ssa::Const(8),
                Ssa::Const(3),
                sub(0, 1),
                Ssa::Const(9),
                sub(0, 3),
            ], // consumed value
            vec![Ssa::Const(8), Ssa::Const(3)],            // extra live result
        ] {
            assert!(ssa_to_stack(&code, code.len() - 1).is_err());
        }
        assert!(ssa_to_stack(&[Ssa::Const(1)], 1).is_err());
        assert!(ssa_to_stack(&[], 0).is_err());
        assert!(ssa_to_stack(&vec![Ssa::Const(0); MAX_TOKENS + 1], 0).is_err());
    }
    #[test]
    fn exhaust_single_binary_operand_pairs() {
        for lhs in 0..=4 {
            for rhs in 0..=4 {
                for result in 0..=4 {
                    let code = [Ssa::Const(8), Ssa::Const(3), sub(lhs, rhs)];
                    assert_eq!(
                        ssa_to_stack(&code, result).is_ok(),
                        lhs == 0 && rhs == 1 && result == 2
                    );
                }
            }
        }
    }
}
#[cfg(test)]
mod suspension_tests {
    use super::*;
    fn lower(source: &str, args: &[i64]) -> (Vec<Ssa>, usize) {
        let e = parse_args(source, args).unwrap();
        let mut ssa = Vec::new();
        let result = lower_ssa(&e, &mut ssa).unwrap();
        (ssa, result)
    }
    #[test]
    fn await_lowers_to_suspend_with_lowered_argument() {
        let (ssa, result) = lower(
            "pub fnc main(n: int): int { val u = await upstream(n); return n * 2 + u; }",
            &[3],
        );
        assert_eq!(ssa.len(), 5);
        assert!(matches!(ssa[0], Ssa::Const(3)));
        assert!(matches!(ssa[1], Ssa::Suspend { arg: 0 }));
        assert!(matches!(
            ssa[4],
            Ssa::Binary {
                op: Op::Add,
                lhs: 3,
                rhs: 1
            }
        ));
        assert_eq!(result, 4);
        // A computed argument is lowered before the suspension point.
        let (ssa, _) = lower(
            "pub fnc main(n: int): int { return await upstream(n + 1); }",
            &[2],
        );
        assert!(matches!(ssa[2], Ssa::Binary { op: Op::Add, .. }));
        assert!(matches!(ssa[3], Ssa::Suspend { arg: 2 }));
    }
    #[test]
    fn suspension_frame_is_exactly_the_live_pre_suspension_defs() {
        let (ssa, _) = lower(
            "pub fnc main(n: int): int { val u = await upstream(n); return n * 2 + u; }",
            &[3],
        );
        // Only `n` (id 0) is live across the suspension; the resume value
        // and the post-resume constant are not frame entries.
        assert_eq!(suspension_frame(&ssa, 1).unwrap(), vec![0]);
        // A dead pre-suspension definition is excluded.
        let (ssa, _) = lower(
            "pub fnc main(n: int): int { val dead = n + 1; val u = await upstream(n); return u; }",
            &[3],
        );
        assert_eq!(suspension_frame(&ssa, 3).unwrap(), Vec::<usize>::new());
        // Transitive liveness: `doubled` and its operands are live.
        let (ssa, _) = lower(
            "pub fnc main(n: int): int { val doubled = n * 2; val u = await upstream(n); return doubled + u; }",
            &[3],
        );
        assert_eq!(suspension_frame(&ssa, 3).unwrap(), vec![0, 1, 2]);
    }
    #[test]
    fn suspension_frame_rejects_bad_ids_and_forward_refs() {
        let (ssa, _) = lower(
            "pub fnc main(n: int): int { val u = await upstream(n); return u; }",
            &[3],
        );
        assert_eq!(suspension_frame(&ssa, 0), Err(Error::Syntax));
        assert_eq!(suspension_frame(&ssa, 99), Err(Error::Syntax));
        assert_eq!(
            suspension_frame(&[Ssa::Suspend { arg: 1 }, Ssa::Const(1)], 0),
            Err(Error::Syntax)
        );
        assert_eq!(
            suspension_frame(
                &[
                    Ssa::Const(1),
                    Ssa::Suspend { arg: 0 },
                    Ssa::Binary {
                        op: Op::Add,
                        lhs: 2,
                        rhs: 0
                    }
                ],
                1
            ),
            Err(Error::Syntax)
        );
    }
    #[test]
    fn suspending_ssa_still_fails_closed_at_mir() {
        let (ssa, result) = lower(
            "pub fnc main(n: int): int { val u = await upstream(n); return u; }",
            &[3],
        );
        assert!(matches!(
            ssa_to_slots(&ssa, result),
            Err(Error::Unsupported)
        ));
        assert!(matches!(
            ssa_to_stack(&ssa, result),
            Err(Error::Unsupported)
        ));
        assert!(matches!(
            cfg::validate_scalar(&ssa, result),
            Err(Error::Unsupported)
        ));
        assert_eq!(checked_ssa_value(&ssa, result), Err(Error::Unsupported));
    }
    #[test]
    fn multiple_awaits_have_independent_frames() {
        let (ssa, _) = lower(
            "pub fnc main(n: int): int { val a = await upstream(n); val b = await upstream(a); return a + b; }",
            &[3],
        );
        let suspends: Vec<usize> = ssa
            .iter()
            .enumerate()
            .filter_map(|(id, inst)| matches!(inst, Ssa::Suspend { .. }).then_some(id))
            .collect();
        assert_eq!(suspends.len(), 2);
        // First suspension: nothing is live (`n` was consumed as the
        // argument). Second: `a` (the first resume value) is live.
        assert_eq!(
            suspension_frame(&ssa, suspends[0]).unwrap(),
            Vec::<usize>::new()
        );
        assert_eq!(suspension_frame(&ssa, suspends[1]).unwrap(), vec![1]);
    }
    #[test]
    fn state_machine_splits_at_suspends_and_restores_frames() {
        let (ssa, result) = lower(
            "pub fnc main(n: int): int { val doubled = n * 2; val u = await upstream(n); return doubled + u; }",
            &[3],
        );
        let machine = ssa_to_state_machine(&ssa, result).unwrap();
        assert_eq!(machine.0.len(), 2);
        // First segment ends in Suspend carrying the live frame [0, 1, 2].
        assert!(matches!(
            machine.0[0].code.last(),
            Some(StateInst::Suspend { state: 1, frame }) if frame == &[0, 1, 2]
        ));
        // Resume segment restores frame slots, then the resume value.
        assert_eq!(
            machine.0[1].code[..6],
            [
                StateInst::Read,
                StateInst::Save(0),
                StateInst::Read,
                StateInst::Save(1),
                StateInst::Read,
                StateInst::Save(2),
            ]
        );
        assert_eq!(
            machine.0[1].code[6..],
            [
                StateInst::Read,
                StateInst::Save(3),
                StateInst::Load(2),
                StateInst::Load(3),
                StateInst::Checked(Op::Add),
                StateInst::Save(4),
                StateInst::Load(4),
            ]
        );
    }
    #[test]
    fn state_machine_rejects_forward_refs_and_bad_result() {
        assert_eq!(
            ssa_to_state_machine(&[Ssa::Suspend { arg: 1 }, Ssa::Const(1)], 1),
            Err(Error::Syntax)
        );
        let (ssa, _) = lower(
            "pub fnc main(n: int): int { val u = await upstream(n); return u; }",
            &[3],
        );
        assert_eq!(ssa_to_state_machine(&ssa, ssa.len()), Err(Error::Syntax));
        assert_eq!(
            ssa_to_state_machine(&vec![Ssa::Const(0); MAX_TOKENS + 1], 0),
            Err(Error::Limit)
        );
    }
    #[test]
    fn guest_frame_suspends_and_resumes() {
        let src = "pub fnc main(n: int): int { val doubled = n * 2; val u = await upstream(n); return doubled + u; }";
        let frame = match run_guest(src, &[3]).unwrap() {
            GuestOutcome::Suspended(f) => f,
            other => panic!("expected suspension, got {other:?}"),
        };
        assert_eq!(
            frame,
            GuestFrame {
                state: 1,
                arg: 3,
                values: vec![3, 2, 6],
            }
        );
        // Byte form round-trips through the ELF frame-record layout.
        assert_eq!(GuestFrame::from_bytes(&frame.to_bytes()).unwrap(), frame);
        assert_eq!(
            resume_guest(src, &[3], &frame, 103).unwrap(),
            GuestOutcome::Done(109)
        );
        // A non-suspending guest completes directly.
        assert_eq!(
            run_guest("pub fnc main(n: int): int { return n + 1; }", &[3]).unwrap(),
            GuestOutcome::Done(4)
        );
    }
    #[test]
    fn guest_frame_chains_multiple_awaits() {
        let src = "pub fnc main(n: int): int { val a = await upstream(n); val b = await upstream(a); return a + b; }";
        let first = match run_guest(src, &[3]).unwrap() {
            GuestOutcome::Suspended(f) => f,
            other => panic!("expected suspension, got {other:?}"),
        };
        assert_eq!(
            first,
            GuestFrame {
                state: 1,
                arg: 3,
                values: Vec::new(),
            }
        );
        let second = match resume_guest(src, &[3], &first, 103).unwrap() {
            GuestOutcome::Suspended(f) => f,
            other => panic!("expected second suspension, got {other:?}"),
        };
        assert_eq!(
            second,
            GuestFrame {
                state: 2,
                arg: 103,
                values: vec![103],
            }
        );
        assert_eq!(
            resume_guest(src, &[3], &second, 203).unwrap(),
            GuestOutcome::Done(306)
        );
    }
    #[test]
    fn guest_frame_rejects_bad_resume() {
        let src = "pub fnc main(n: int): int { val u = await upstream(n); return u; }";
        let frame = match run_guest(src, &[3]).unwrap() {
            GuestOutcome::Suspended(f) => f,
            other => panic!("expected suspension, got {other:?}"),
        };
        // State 0 is fresh, not a resume point; wrong frame arity fails closed.
        assert_eq!(
            resume_guest(
                src,
                &[3],
                &GuestFrame {
                    state: 0,
                    ..frame.clone()
                },
                103
            ),
            Err(Error::Syntax)
        );
        assert_eq!(
            resume_guest(
                src,
                &[3],
                &GuestFrame {
                    values: vec![1],
                    ..frame.clone()
                },
                103
            ),
            Err(Error::Syntax)
        );
        assert_eq!(GuestFrame::from_bytes(&[0; 8]), Err(Error::Syntax));
        assert_eq!(
            GuestFrame::from_bytes(&frame.to_bytes()[..16]),
            Err(Error::Syntax)
        );
    }
    #[test]
    fn state_machine_compiles_to_elf() {
        // compile_args must accept suspending programs now; the ELF is
        // exercised end-to-end by the Linux differential test.
        let elf = compile_args(
            "pub fnc main(n: int): int { val u = await upstream(n); return n * 2 + u; }",
            &[3],
        )
        .unwrap();
        assert_eq!(&elf[..4], b"\x7fELF");
        // A non-suspending program still takes the synchronous path.
        assert!(compile_args("pub fnc main(n: int): int { return n + 1; }", &[3]).is_ok());
    }
}
// General straight-line SSA lowering: each definition has a unique immutable slot.
fn ssa_to_slots(ssa: &[Ssa], result: usize) -> Result<VerifiedMir, Error> {
    if ssa.len() > MAX_TOKENS {
        return Err(Error::Limit);
    }
    if result >= ssa.len() {
        return Err(Error::Syntax);
    }
    let mut code = Vec::new();
    for (id, inst) in ssa.iter().enumerate() {
        match *inst {
            Ssa::Const(n) => code.push(Inst::Const(n)),
            Ssa::Binary { op, lhs, rhs } => {
                if lhs >= id || rhs >= id {
                    return Err(Error::Syntax);
                }
                code.extend([Inst::Load(lhs), Inst::Load(rhs), Inst::Checked(op)]);
            }
            // Suspension has no synchronous MIR form; fail closed.
            Ssa::Suspend { .. } => return Err(Error::Unsupported),
        }
        code.push(Inst::Save(id));
    }
    code.push(Inst::Load(result));
    verify(code)
}

/// Live definitions at a suspension point: SSA ids defined before
/// `suspend_id` and transitively used by instructions after it. This is
/// exactly the frame a stackless state machine must carry across the
/// resume; the suspension's own argument is consumed before suspension
/// and is therefore not part of the frame. Forward references and a
/// non-suspension `suspend_id` fail closed.
fn suspension_frame(ssa: &[Ssa], suspend_id: usize) -> Result<Vec<usize>, Error> {
    if ssa.len() > MAX_TOKENS {
        return Err(Error::Limit);
    }
    let Some(Ssa::Suspend { arg }) = ssa.get(suspend_id).copied() else {
        return Err(Error::Syntax);
    };
    if arg >= suspend_id {
        return Err(Error::Syntax);
    }
    let operands = |inst: Ssa| -> Result<Vec<usize>, Error> {
        match inst {
            Ssa::Const(_) => Ok(Vec::new()),
            Ssa::Binary { lhs, rhs, .. } => Ok(vec![lhs, rhs]),
            Ssa::Suspend { arg } => Ok(vec![arg]),
        }
    };
    // Seed with operands of instructions after the suspension, then walk
    // backwards through definitions until no new live id appears. The
    // suspension's own id is the resume value, supplied by the runtime,
    // so it is not a pre-suspension frame entry.
    let mut live: Vec<usize> = Vec::new();
    for (idx, inst) in ssa[suspend_id + 1..].iter().enumerate() {
        let id = suspend_id + 1 + idx;
        for op in operands(*inst)? {
            if op >= id {
                return Err(Error::Syntax);
            }
            if op < suspend_id && !live.contains(&op) {
                live.push(op);
            }
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for id in live.clone() {
            // A suspension's argument was consumed when it was issued;
            // do not walk through it into pre-suspension definitions.
            if matches!(ssa[id], Ssa::Suspend { .. }) {
                continue;
            }
            for op in operands(ssa[id])? {
                if op >= id {
                    return Err(Error::Syntax);
                }
                if !live.contains(&op) {
                    live.push(op);
                    changed = true;
                }
            }
        }
    }
    live.sort_unstable();
    Ok(live)
}
/// State-machine instruction: the slot-based form a suspending program
/// lowers to. Segments are straight-line; a non-final segment ends in
/// `Suspend`, and a resume segment begins by restoring its frame slots
/// and the resume value from stdin.
#[derive(Clone, Debug, PartialEq, Eq)]
enum StateInst {
    Const(i64),
    Checked(Op),
    Load(usize),
    Save(usize),
    /// Push the next 8-byte little-endian i64 from stdin (resume input).
    Read,
    /// Terminal: pop the upstream argument, write the frame record
    /// (state, arg, frame values) to stdout, and exit 72.
    Suspend {
        state: usize,
        frame: Vec<usize>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StateSegment {
    code: Vec<StateInst>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct VerifiedStateMachine(Vec<StateSegment>);

/// Split straight-line SSA at suspension points into verified segments.
/// Each resume segment restores `suspension_frame` slots and the resume
/// value (in that order) before continuing; the final segment ends with
/// `Load(result)`. Forward references and malformed segments fail closed.
fn ssa_to_state_machine(ssa: &[Ssa], result: usize) -> Result<VerifiedStateMachine, Error> {
    if ssa.len() > MAX_TOKENS {
        return Err(Error::Limit);
    }
    if result >= ssa.len() {
        return Err(Error::Syntax);
    }
    let mut segments: Vec<Vec<StateInst>> = vec![Vec::new()];
    for (id, inst) in ssa.iter().enumerate() {
        match *inst {
            Ssa::Const(n) => {
                let seg = segments.last_mut().unwrap();
                seg.push(StateInst::Const(n));
                seg.push(StateInst::Save(id));
            }
            Ssa::Binary { op, lhs, rhs } => {
                if lhs >= id || rhs >= id {
                    return Err(Error::Syntax);
                }
                let seg = segments.last_mut().unwrap();
                seg.push(StateInst::Load(lhs));
                seg.push(StateInst::Load(rhs));
                seg.push(StateInst::Checked(op));
                seg.push(StateInst::Save(id));
            }
            Ssa::Suspend { arg } => {
                if arg >= id {
                    return Err(Error::Syntax);
                }
                let frame = suspension_frame(ssa, id)?;
                let state = segments.len();
                let seg = segments.last_mut().unwrap();
                seg.push(StateInst::Load(arg));
                seg.push(StateInst::Suspend {
                    state,
                    frame: frame.clone(),
                });
                // Resume segment: restore frame slots, then the resume
                // value bound to the suspension's own id.
                let mut next = Vec::new();
                for fid in frame {
                    next.push(StateInst::Read);
                    next.push(StateInst::Save(fid));
                }
                next.push(StateInst::Read);
                next.push(StateInst::Save(id));
                segments.push(next);
            }
        }
    }
    segments.last_mut().unwrap().push(StateInst::Load(result));
    for (i, seg) in segments.iter().enumerate() {
        verify_state_segment(seg, i + 1 == segments.len())?;
    }
    Ok(VerifiedStateMachine(
        segments
            .into_iter()
            .map(|code| StateSegment { code })
            .collect(),
    ))
}

fn verify_state_segment(code: &[StateInst], final_segment: bool) -> Result<(), Error> {
    let mut depth = 0usize;
    let mut written: Vec<usize> = Vec::new();
    for (i, inst) in code.iter().enumerate() {
        match *inst {
            StateInst::Const(_) | StateInst::Read => depth += 1,
            StateInst::Checked(_) => {
                if depth < 2 {
                    return Err(Error::Syntax);
                }
                depth -= 1;
            }
            StateInst::Load(slot) => {
                if !written.contains(&slot) {
                    return Err(Error::Syntax);
                }
                depth += 1;
            }
            StateInst::Save(slot) => {
                if depth != 1 || written.contains(&slot) || slot >= MAX_TOKENS {
                    return Err(Error::Syntax);
                }
                depth = 0;
                written.push(slot);
            }
            StateInst::Suspend { .. } => {
                if final_segment || i + 1 != code.len() || depth != 1 {
                    return Err(Error::Syntax);
                }
                depth = 0;
            }
        }
        if depth > MAX_TOKENS {
            return Err(Error::Limit);
        }
    }
    if !final_segment && !matches!(code.last(), Some(StateInst::Suspend { .. })) {
        return Err(Error::Syntax);
    }
    if final_segment && depth != 1 {
        return Err(Error::Syntax);
    }
    Ok(())
}
struct VerifiedMir(Vec<Inst>);
fn verify(code: Vec<Inst>) -> Result<VerifiedMir, Error> {
    let uses_slots = code
        .iter()
        .any(|i| matches!(i, Inst::Load(_) | Inst::Save(_)));
    let limit = if uses_slots {
        4 * MAX_TOKENS + 1
    } else {
        MAX_TOKENS
    };
    if code.len() > limit {
        return Err(Error::Limit);
    }
    let mut depth = 0usize;
    let mut published = 0usize;
    for inst in &code {
        match *inst {
            Inst::Const(_) => {
                depth += 1;
            }
            Inst::Checked(_) => {
                if depth < 2 {
                    return Err(Error::Syntax);
                }
                depth -= 1;
            }
            Inst::Load(slot) => {
                if slot >= published {
                    return Err(Error::Syntax);
                }
                depth += 1;
            }
            Inst::Save(slot) => {
                if depth != 1 || slot != published || slot >= MAX_TOKENS {
                    return Err(Error::Syntax);
                }
                depth = 0;
                published += 1;
            }
        }
        if depth > MAX_TOKENS {
            return Err(Error::Limit);
        }
    }
    if depth != 1 {
        return Err(Error::Syntax);
    }
    Ok(VerifiedMir(code))
}
// Patch only a forward short branch with a checked displacement.
fn patch_forward8(code: &mut [u8], off: usize) -> Result<(), Error> {
    let distance = code
        .len()
        .checked_sub(off.checked_add(1).ok_or(Error::Limit)?)
        .ok_or(Error::Limit)?;
    let displacement = i8::try_from(distance).map_err(|_| Error::Limit)?;
    *code.get_mut(off).ok_or(Error::Limit)? = displacement as u8;
    Ok(())
}
// Validate the entire relocation before changing any byte.
fn patch_forward32(code: &mut [u8], off: usize, target: usize) -> Result<(), Error> {
    let end = off.checked_add(4).ok_or(Error::Limit)?;
    if target >= code.len() {
        return Err(Error::Limit);
    }
    let distance = target.checked_sub(end).ok_or(Error::Limit)?;
    let rel = i32::try_from(distance).map_err(|_| Error::Limit)?;
    let slot = code.get_mut(off..end).ok_or(Error::Limit)?;
    slot.copy_from_slice(&rel.to_le_bytes());
    Ok(())
}
fn emit_checked(
    op: &Op,
    code: &mut Vec<u8>,
    branches: &mut Vec<usize>,
    zero_branches: &mut Vec<usize>,
    shift_branches: &mut Vec<usize>,
) -> Result<(), Error> {
    code.extend([0x58, 0x59]); // pop right into rax, left into rcx
    match op {
        Op::Add => code.extend([0x48, 0x01, 0xc8]),
        Op::Sub => code.extend([0x48, 0x29, 0xc1, 0x48, 0x89, 0xc8]),
        Op::Mul => code.extend([0x48, 0x0f, 0xaf, 0xc1]),
        Op::BitAnd => {
            code.extend([0x48, 0x21, 0xc8, 0x50]); // and rax, rcx; push rax
            return Ok(());
        }
        Op::ShiftLeft | Op::ShiftRight => {
            // Reject invalid distances before the x86 instruction can mask
            // CL to six bits. The unsigned comparison also rejects negatives.
            code.extend([0x48, 0x83, 0xf8, 0x3f, 0x0f, 0x87]); // cmp rax,63; ja rel32
            shift_branches.push(code.len());
            code.extend([0; 4]);
            code.extend([0x48, 0x91]); // xchg rax,rcx (left operand, count)
            let instruction = if *op == Op::ShiftLeft { 0xe0 } else { 0xe8 };
            code.extend([0x48, 0xd3, instruction, 0x50]); // shl/shr rax,cl; push rax
            return Ok(());
        }
        Op::Div => {
            // RAX = right, RCX = left. Swap for signed division.
            code.extend([0x48, 0x91, 0x48, 0x85, 0xc9, 0x0f, 0x84]);
            zero_branches.push(code.len());
            code.extend([0; 4]);
            // Unless divisor is -1, signed quotient cannot overflow.
            code.extend([0x48, 0x83, 0xf9, 0xff, 0x75, 0]);
            let skip = code.len() - 1;
            code.extend([0x48, 0xba]);
            code.extend(i64::MIN.to_le_bytes());
            code.extend([0x48, 0x39, 0xd0, 0x0f, 0x84]);
            branches.push(code.len());
            code.extend([0; 4]);
            patch_forward8(code, skip)?;
            // Sign-extend RAX into RDX:RAX; quotient in RAX.
            code.extend([0x48, 0x99, 0x48, 0xf7, 0xf9, 0x50]);
            return Ok(());
        }
        Op::Rem | Op::Mod => {
            // RAX = dividend; RCX = divisor. Reject zero first.
            code.extend([0x48, 0x91, 0x48, 0x85, 0xc9, 0x0f, 0x84]);
            zero_branches.push(code.len());
            code.extend([0; 4]);
            // Any dividend modulo -1 is zero, even MIN. Bypass
            // signed division here to avoid its quotient overflow.
            code.extend([0x48, 0x83, 0xf9, 0xff, 0x75, 0]);
            let nonunit = code.len() - 1;
            code.extend([0x31, 0xd2, 0xeb, 0]);
            let unit_done = code.len() - 1;
            patch_forward8(code, nonunit)?;
            code.extend([0x48, 0x99, 0x48, 0xf7, 0xf9]);
            patch_forward8(code, unit_done)?;
            if matches!(op, Op::Mod) {
                // If remainder is negative, add |divisor| without
                // computing abs(MIN) in a signed register.
                code.extend([0x48, 0x85, 0xd2, 0x79, 0]);
                let nonnegative = code.len() - 1;
                code.extend([0x48, 0x85, 0xc9, 0x78, 0]);
                let negative_divisor = code.len() - 1;
                code.extend([0x48, 0x01, 0xca, 0xeb, 0]);
                let positive_done = code.len() - 1;
                patch_forward8(code, negative_divisor)?;
                code.extend([0x48, 0x29, 0xca]);
                patch_forward8(code, positive_done)?;
                patch_forward8(code, nonnegative)?;
            }
            code.push(0x52); // publish RDX remainder
            return Ok(());
        }
    }
    code.extend([0x0f, 0x80]); // jo rel32, before publishing result
    branches.push(code.len());
    code.extend([0; 4]);
    code.push(0x50);
    Ok(())
}
fn emit(
    mir: &VerifiedMir,
    code: &mut Vec<u8>,
    branches: &mut Vec<usize>,
    zero_branches: &mut Vec<usize>,
    shift_branches: &mut Vec<usize>,
) -> Result<(), Error> {
    if mir
        .0
        .iter()
        .any(|i| matches!(i, Inst::Load(_) | Inst::Save(_)))
    {
        // Fixed bounded frame; RBP stays stable while operand pushes grow downward.
        code.extend([0x48, 0x81, 0xec]);
        code.extend(((MAX_TOKENS * 8) as u32).to_le_bytes());
        code.extend([0x48, 0x89, 0xe5]);
    }
    for inst in &mir.0 {
        match inst {
            Inst::Load(slot) => {
                code.extend([0x48, 0x8b, 0x85]);
                code.extend(((*slot * 8) as u32).to_le_bytes());
                code.push(0x50);
            }
            Inst::Save(slot) => {
                code.extend([0x58, 0x48, 0x89, 0x85]);
                code.extend(((*slot * 8) as u32).to_le_bytes());
            }
            Inst::Const(n) => {
                code.extend([0x48, 0xb8]);
                code.extend(n.to_le_bytes());
                code.push(0x50); // push operand
            }
            Inst::Checked(op) => emit_checked(op, code, branches, zero_branches, shift_branches)?,
        }
    }
    code.push(0x58); // sole verified result
    Ok(())
}
fn emit_exit(code: &mut Vec<u8>, status: u8) {
    code.extend([0xbf, status, 0, 0, 0, 0xb8, 60, 0, 0, 0, 0x0f, 0x05]);
}
/// Emit a verified state machine. Entry parses `argv[1]` as the resume
/// state (absent = fresh, state 0), allocates the fixed slot frame, and
/// dispatches iteratively to the stored segment. A `Suspend` writes the
/// frame record (state, arg, count, frame values) to stdout and exits
/// 72; a resume segment reads frame values then the resume value from
/// stdin. Bad states and short reads exit 73. The final segment leaves
/// the result in rax for the shared epilogue.
fn emit_state_machine(
    machine: &VerifiedStateMachine,
    code: &mut Vec<u8>,
    branches: &mut Vec<usize>,
    zero_branches: &mut Vec<usize>,
    shift_branches: &mut Vec<usize>,
) -> Result<(), Error> {
    // rcx = resume state; parse argv[1] when argc >= 2.
    code.extend([0x48, 0x8b, 0x04, 0x24]); // mov rax, [rsp] (argc)
    code.extend([0x48, 0x83, 0xf8, 0x02]); // cmp rax, 2
    code.extend([0x73, 0]); // jae parse
    let jae_off = code.len() - 1;
    code.extend([0x48, 0x31, 0xc9]); // xor rcx, rcx (fresh)
    code.extend([0xeb, 0]); // jmp alloc
    let jmp_alloc_off = code.len() - 1;
    let parse_start = code.len();
    code.extend([0x48, 0x8b, 0x74, 0x24, 0x10]); // mov rsi, [rsp+16] (argv[1])
    code.extend([0x48, 0x31, 0xc9]); // xor rcx, rcx
    let parse_loop = code.len();
    code.extend([0x0f, 0xb6, 0x06]); // movzx eax, byte ptr [rsi]
    code.extend([0x84, 0xc0]); // test al, al
    code.extend([0x74, 0]); // je parse_done
    let je_done_off = code.len() - 1;
    code.extend([0x2c, 0x30]); // sub al, '0'
    code.extend([0x80, 0xf8, 0x09]); // cmp al, 9
    code.extend([0x0f, 0x87]); // ja bad_state (rel32)
    let bad_patches = vec![code.len()];
    code.extend([0; 4]);
    code.extend([0x48, 0x69, 0xc9, 0x0a, 0, 0, 0]); // imul rcx, rcx, 10
    code.extend([0x48, 0x0f, 0xb6, 0xc0]); // movzx eax, al
    code.extend([0x48, 0x01, 0xc1]); // add rcx, rax
    code.extend([0x48, 0xff, 0xc6]); // inc rsi
    let back = parse_loop as i64 - (code.len() as i64 + 2);
    code.extend([0xeb, back as u8]); // jmp parse_loop
    {
        let distance = parse_start as i64 - (jae_off as i64 + 1);
        *code.get_mut(jae_off).ok_or(Error::Limit)? =
            i8::try_from(distance).map_err(|_| Error::Limit)? as u8;
    }
    patch_forward8(code, jmp_alloc_off)?;
    patch_forward8(code, je_done_off)?;
    code.extend([0x48, 0x81, 0xec]);
    code.extend(((MAX_TOKENS * 8) as u32).to_le_bytes());
    code.extend([0x48, 0x89, 0xe5]); // mov rbp, rsp
                                     // Dispatch on rcx to segment starts; fall through to bad_state.
    let mut dispatch_patches: Vec<(usize, usize)> = Vec::new();
    for k in 0..machine.0.len() {
        code.extend([0x48, 0x81, 0xf9]);
        code.extend((k as u32).to_le_bytes()); // cmp rcx, k
        code.extend([0x0f, 0x84]); // je segment k (rel32)
        dispatch_patches.push((code.len(), k));
        code.extend([0; 4]);
    }
    code.extend([0xe9]); // jmp bad_state (rel32)
    let jmp_bad_off = code.len();
    code.extend([0; 4]);
    let bad_state = code.len();
    emit_exit(code, 73);
    let mut starts = Vec::with_capacity(machine.0.len());
    for segment in &machine.0 {
        starts.push(code.len());
        for inst in &segment.code {
            match inst {
                StateInst::Const(n) => {
                    code.extend([0x48, 0xb8]);
                    code.extend(n.to_le_bytes());
                    code.push(0x50);
                }
                StateInst::Checked(op) => emit_checked(op, code, branches, zero_branches, shift_branches)?,
                StateInst::Load(slot) => {
                    code.extend([0x48, 0x8b, 0x85]);
                    code.extend(((slot * 8) as u32).to_le_bytes());
                    code.push(0x50);
                }
                StateInst::Save(slot) => {
                    code.extend([0x58, 0x48, 0x89, 0x85]);
                    code.extend(((slot * 8) as u32).to_le_bytes());
                }
                StateInst::Read => {
                    code.extend([0x48, 0x83, 0xec, 0x08]); // sub rsp, 8
                    code.extend([0x48, 0xc7, 0xc7, 0, 0, 0, 0]); // mov rdi, 0
                    code.extend([0x48, 0x89, 0xe6]); // mov rsi, rsp
                    code.extend([0x48, 0xc7, 0xc2, 8, 0, 0, 0]); // mov rdx, 8
                    code.extend([0x48, 0xc7, 0xc0, 0, 0, 0, 0]); // mov rax, 0
                    code.extend([0x0f, 0x05]); // syscall
                    code.extend([0x48, 0x83, 0xf8, 0x08]); // cmp rax, 8
                    code.extend([0x74, 0]); // je ok
                    let je_ok_off = code.len() - 1;
                    emit_exit(code, 73);
                    patch_forward8(code, je_ok_off)?;
                }
                StateInst::Suspend { state, frame } => {
                    code.push(0x58); // pop rax (arg)
                    let buf = 8 * (3 + frame.len());
                    code.extend([0x48, 0x81, 0xec]);
                    code.extend((buf as u32).to_le_bytes()); // sub rsp, buf
                    code.extend([0x48, 0xc7, 0x04, 0x24]);
                    code.extend((*state as u32).to_le_bytes()); // mov [rsp], state
                    code.extend([0x48, 0x89, 0x44, 0x24, 0x08]); // mov [rsp+8], rax
                    code.extend([0x48, 0xc7, 0x44, 0x24, 0x10]);
                    code.extend((frame.len() as u32).to_le_bytes()); // mov [rsp+16], count
                    for (i, fid) in frame.iter().enumerate() {
                        code.extend([0x48, 0x8b, 0x85]);
                        code.extend(((*fid * 8) as u32).to_le_bytes()); // mov rax, [rbp+fid*8]
                        code.extend([0x48, 0x89, 0x84, 0x24]);
                        code.extend(((24 + 8 * i) as u32).to_le_bytes()); // mov [rsp+24+8*i], rax
                    }
                    code.extend([0x48, 0xc7, 0xc7, 1, 0, 0, 0]); // mov rdi, 1
                    code.extend([0x48, 0x89, 0xe6]); // mov rsi, rsp
                    code.extend([0x48, 0xc7, 0xc2]);
                    code.extend((buf as u32).to_le_bytes()); // mov rdx, buf
                    code.extend([0x48, 0xc7, 0xc0, 1, 0, 0, 0]); // mov rax, 1
                    code.extend([0x0f, 0x05]); // syscall
                    emit_exit(code, 72);
                }
            }
        }
    }
    code.push(0x58); // sole verified result
    for (off, k) in dispatch_patches {
        patch_forward32(code, off, starts[k])?;
    }
    patch_forward32(code, jmp_bad_off, bad_state)?;
    for off in bad_patches {
        patch_forward32(code, off, bad_state)?;
    }
    Ok(())
}
#[cfg(test)]
mod mir_tests {
    use super::*;
    #[test]
    fn reject_malformed_mir() {
        for code in [
            vec![],
            vec![Inst::Checked(Op::Add)],
            vec![Inst::Const(1), Inst::Const(2)],
            vec![Inst::Const(1), Inst::Checked(Op::Sub)],
            vec![Inst::Const(0); MAX_TOKENS + 1],
        ] {
            assert!(verify(code).is_err());
        }
        assert!(verify(vec![Inst::Const(1), Inst::Const(2), Inst::Checked(Op::Mul)]).is_ok());
    }
    #[test]
    fn verify_all_small_instruction_shapes() {
        for len in 0..=10 {
            for bits in 0..(1usize << len) {
                let mut depth = 0i32;
                let mut valid = true;
                let mut code = Vec::new();
                for i in 0..len {
                    if bits & (1 << i) == 0 {
                        depth += 1;
                        code.push(Inst::Const(0));
                    } else {
                        if depth < 2 {
                            valid = false;
                        }
                        depth -= 1;
                        code.push(Inst::Checked(Op::Add));
                    }
                }
                assert_eq!(verify(code).is_ok(), valid && depth == 1);
            }
        }
    }
}
fn put16(b: &mut [u8], off: usize, n: u16) {
    b[off..off + 2].copy_from_slice(&n.to_le_bytes());
}
fn put32(b: &mut [u8], off: usize, n: u32) {
    b[off..off + 4].copy_from_slice(&n.to_le_bytes());
}
fn put64(b: &mut [u8], off: usize, n: u64) {
    b[off..off + 8].copy_from_slice(&n.to_le_bytes());
}
/// Linux x86-64 standalone ELF. Trusted fixture ABI: stdout = 8 LE bytes;
/// Exit 70 on checked arithmetic overflow, 71 on zero divisor,
/// 74 on unsuccessful write, and 75 on invalid shift distance.
pub fn compile(source: &str) -> Result<Vec<u8>, Error> {
    compile_with_folding(source, false)
}

/// Opt-in closed scalar folding; errors retain the exact baseline lowering.
pub fn compile_optimized(source: &str) -> Result<Vec<u8>, Error> {
    compile_with_folding(source, true)
}

fn checked_ssa_value(ssa: &[Ssa], result: usize) -> Result<i64, Error> {
    use arithmetic_reference::{checked, Fault, Operation};
    let mut values: Vec<i64> = Vec::new();
    for inst in ssa {
        let value = match *inst {
            Ssa::Const(n) => n,
            Ssa::Binary { op, lhs, rhs } => {
                let op = match op {
                    Op::Add => Operation::Add,
                    Op::Sub => Operation::Sub,
                    Op::Mul => Operation::Mul,
                    Op::Div => Operation::Div,
                    Op::Rem => Operation::Rem,
                    Op::Mod => Operation::Mod,
                    Op::BitAnd => Operation::BitAnd,
                    Op::ShiftLeft => Operation::ShiftLeft,
                    Op::ShiftRight => Operation::ShiftRight,
                };
                checked(
                    op,
                    *values.get(lhs).ok_or(Error::Syntax)?,
                    *values.get(rhs).ok_or(Error::Syntax)?,
                )
                .map_err(|fault| match fault {
                    Fault::Overflow => Error::Overflow,
                    Fault::DivisionByZero => Error::DivisionByZero,
                    Fault::ShiftRange => Error::ShiftRange,
                })?
            }
            Ssa::Suspend { .. } => return Err(Error::Unsupported),
        };
        values.push(value);
    }
    values.get(result).copied().ok_or(Error::Syntax)
}

fn fold_if_agreed(
    original: Result<i64, Error>,
    candidate: Result<i64, Error>,
    baseline: VerifiedMir,
) -> Result<VerifiedMir, Error> {
    match (original, candidate) {
        (Ok(a), Ok(b)) if a == b => verify(vec![Inst::Const(a)]),
        _ => Ok(baseline),
    }
}

// Emit structured selections only as whole result/arm expressions; the
// straight-line verifier continues to reject selections inside arithmetic or
// runtime initializer blocks until general CFG lowering is available.
fn compile_with_folding(source: &str, folding: bool) -> Result<Vec<u8>, Error> {
    compile_expr(&parse(source)?, folding)
}

/// Compile a parameterized program with parameters bound to `args`.
pub fn compile_args(source: &str, args: &[i64]) -> Result<Vec<u8>, Error> {
    compile_expr(&parse_args(source, args)?, false)
}

/// A stackless guest continuation: the frame record a suspending guest
/// carries across an `await`. `values` are the `suspension_frame` slot
/// values, in frame order. The byte form is the same record the native
/// state machine writes on suspension: `[state, arg, count, values...]`,
/// each an 8-byte little-endian i64.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestFrame {
    pub state: usize,
    pub arg: i64,
    pub values: Vec<i64>,
}
impl GuestFrame {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 * (3 + self.values.len()));
        out.extend_from_slice(&(self.state as i64).to_le_bytes());
        out.extend_from_slice(&self.arg.to_le_bytes());
        out.extend_from_slice(&(self.values.len() as i64).to_le_bytes());
        for v in &self.values {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let read = |off: usize| -> Result<i64, Error> {
            let chunk = bytes.get(off..off + 8).ok_or(Error::Syntax)?;
            Ok(i64::from_le_bytes(
                chunk.try_into().map_err(|_| Error::Syntax)?,
            ))
        };
        let state = read(0)?;
        let arg = read(8)?;
        let count = read(16)?;
        if state < 0 || count < 0 || count > MAX_TOKENS as i64 {
            return Err(Error::Syntax);
        }
        if bytes.len() != 24 + 8 * count as usize {
            return Err(Error::Syntax);
        }
        let mut values = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            values.push(read(24 + 8 * i)?);
        }
        Ok(Self {
            state: state as usize,
            arg,
            values,
        })
    }
}

/// Outcome of running a guest to its next suspension point (or completion).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuestOutcome {
    Done(i64),
    Suspended(GuestFrame),
}

/// Run a parameterized guest from the start, executing its state machine
/// until it completes or suspends on `await upstream(arg)`. Admission
/// through `compile_args` (full compiler, including state-machine ELF
/// emission) precedes execution, so a program that cannot be compiled
/// fails closed here too.
pub fn run_guest(source: &str, args: &[i64]) -> Result<GuestOutcome, Error> {
    compile_args(source, args)?;
    let mut ssa = Vec::new();
    let result = lower_ssa(&parse_args(source, args)?, &mut ssa)?;
    let machine = ssa_to_state_machine(&ssa, result)?;
    execute_segment(&machine, 0, &[], &mut vec![None; ssa.len()])
}

/// Resume a suspended guest at `frame.state`, feeding `frame.values` then
/// `resume_value` as the segment's stdin. May suspend again (multiple
/// `await`s); the caller issues a new upstream operation for the new frame.
pub fn resume_guest(
    source: &str,
    args: &[i64],
    frame: &GuestFrame,
    resume_value: i64,
) -> Result<GuestOutcome, Error> {
    compile_args(source, args)?;
    let mut ssa = Vec::new();
    let result = lower_ssa(&parse_args(source, args)?, &mut ssa)?;
    let machine = ssa_to_state_machine(&ssa, result)?;
    if frame.state == 0 || frame.state >= machine.0.len() {
        return Err(Error::Syntax);
    }
    // The resume segment's leading Read/Save pairs restore the frame
    // values, then the resume value; the frame must match exactly.
    let mut leading_reads = 0usize;
    let mut it = machine.0[frame.state].code.iter();
    while let (Some(StateInst::Read), Some(StateInst::Save(_))) = (it.next(), it.next()) {
        leading_reads += 1;
    }
    if leading_reads == 0 || frame.values.len() + 1 != leading_reads {
        return Err(Error::Syntax);
    }
    let mut inputs = frame.values.clone();
    inputs.push(resume_value);
    execute_segment(&machine, frame.state, &inputs, &mut vec![None; ssa.len()])
}

fn execute_segment(
    machine: &VerifiedStateMachine,
    start: usize,
    inputs: &[i64],
    slots: &mut [Option<i64>],
) -> Result<GuestOutcome, Error> {
    let mut stack: Vec<i64> = Vec::new();
    let mut next_input = 0usize;
    for inst in &machine.0[start].code {
        match inst {
            StateInst::Const(n) => stack.push(*n),
            StateInst::Checked(op) => {
                let rhs = stack.pop().ok_or(Error::Syntax)?;
                let lhs = stack.pop().ok_or(Error::Syntax)?;
                let operation = match op {
                    Op::Add => arithmetic_reference::Operation::Add,
                    Op::Sub => arithmetic_reference::Operation::Sub,
                    Op::Mul => arithmetic_reference::Operation::Mul,
                    Op::Div => arithmetic_reference::Operation::Div,
                    Op::Rem => arithmetic_reference::Operation::Rem,
                    Op::Mod => arithmetic_reference::Operation::Mod,
                    Op::BitAnd => arithmetic_reference::Operation::BitAnd,
                    Op::ShiftLeft => arithmetic_reference::Operation::ShiftLeft,
                    Op::ShiftRight => arithmetic_reference::Operation::ShiftRight,
                };
                stack.push(arithmetic_reference::checked(operation, lhs, rhs).map_err(
                    |fault| match fault {
                        arithmetic_reference::Fault::Overflow => Error::Overflow,
                        arithmetic_reference::Fault::DivisionByZero => Error::DivisionByZero,
                        arithmetic_reference::Fault::ShiftRange => Error::ShiftRange,
                    },
                )?);
            }
            StateInst::Load(slot) => {
                stack.push(slots.get(*slot).copied().flatten().ok_or(Error::Syntax)?)
            }
            StateInst::Save(slot) => {
                let value = stack.pop().ok_or(Error::Syntax)?;
                let target = slots.get_mut(*slot).ok_or(Error::Syntax)?;
                if target.is_some() {
                    return Err(Error::Syntax);
                }
                *target = Some(value);
            }
            StateInst::Read => {
                let value = inputs.get(next_input).copied().ok_or(Error::Syntax)?;
                next_input += 1;
                stack.push(value);
            }
            StateInst::Suspend { state, frame } => {
                let arg = stack.pop().ok_or(Error::Syntax)?;
                let mut values = Vec::with_capacity(frame.len());
                for fid in frame {
                    values.push(slots.get(*fid).copied().flatten().ok_or(Error::Syntax)?);
                }
                return Ok(GuestOutcome::Suspended(GuestFrame {
                    state: *state,
                    arg,
                    values,
                }));
            }
        }
    }
    if next_input != inputs.len() || stack.len() != 1 {
        return Err(Error::Syntax);
    }
    Ok(GuestOutcome::Done(stack.pop().ok_or(Error::Syntax)?))
}

fn compile_expr(e: &Expr, folding: bool) -> Result<Vec<u8>, Error> {
    let mut code = Vec::new();
    let mut branches = Vec::new();
    let mut zero_branches = Vec::new();
    let mut shift_branches = Vec::new();
    if cfg::contains_selection(e) {
        cfg::emit_program(e, &mut code, &mut branches, &mut zero_branches, &mut shift_branches)?;
    } else {
        let mut ssa = Vec::new();
        let result = lower_ssa(e, &mut ssa)?;
        if ssa.iter().any(|inst| matches!(inst, Ssa::Suspend { .. })) {
            // State-machine emission: suspending programs have no
            // synchronous MIR form and are never folded.
            let machine = ssa_to_state_machine(&ssa, result)?;
            emit_state_machine(&machine, &mut code, &mut branches, &mut zero_branches, &mut shift_branches)?;
        } else {
            cfg::validate_scalar(&ssa, result)?;
            let runtime = matches!(e, Expr::Block(_, _));
            let mir = if runtime {
                ssa_to_slots(&ssa, result)?
            } else {
                ssa_to_stack(&ssa, result)?
            };
            // Runtime locals retain their execution path until effect-aware folding is implemented.
            let mir = if folding && !runtime {
                fold_if_agreed(evaluate(e), checked_ssa_value(&ssa, result), mir)?
            } else {
                mir
            };
            emit(&mir, &mut code, &mut branches, &mut zero_branches, &mut shift_branches)?;
        }
    }
    code.extend([
        0x50, 0xb8, 1, 0, 0, 0, 0xbf, 1, 0, 0, 0, 0x48, 0x89, 0xe6, 0xba, 8, 0, 0, 0, 0x0f, 0x05,
        0x48, 0x83, 0xf8, 8, 0x75, 9, 0x31, 0xff, 0xb8, 60, 0, 0, 0, 0x0f, 0x05, 0xbf, 74, 0, 0, 0,
        0xb8, 60, 0, 0, 0, 0x0f, 0x05,
    ]);
    let overflow = code.len();
    code.extend([0xbf, 70, 0, 0, 0, 0xb8, 60, 0, 0, 0, 0x0f, 0x05]);
    let zero = code.len();
    code.extend([0xbf, 71, 0, 0, 0, 0xb8, 60, 0, 0, 0, 0x0f, 0x05]);
    for off in zero_branches {
        patch_forward32(&mut code, off, zero)?;
    }
    for off in branches {
        patch_forward32(&mut code, off, overflow)?;
    }
    if !shift_branches.is_empty() {
        let shift_range = code.len();
        emit_exit(&mut code, 75);
        for off in shift_branches {
            patch_forward32(&mut code, off, shift_range)?;
        }
    }
    const HEADER: usize = 64 + 2 * 56;
    const BASE: u64 = 0x400000;
    let size = (HEADER + code.len()) as u64;
    let mut elf = vec![0; HEADER];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    put16(&mut elf, 16, 2);
    put16(&mut elf, 18, 62);
    put32(&mut elf, 20, 1);
    put64(&mut elf, 24, BASE + HEADER as u64);
    put64(&mut elf, 32, 64);
    put16(&mut elf, 52, 64);
    put16(&mut elf, 54, 56);
    put16(&mut elf, 56, 2);
    // One RX PT_LOAD segment, then non-executable PT_GNU_STACK.
    put32(&mut elf, 64, 1);
    put32(&mut elf, 68, 5);
    put64(&mut elf, 80, BASE);
    put64(&mut elf, 88, BASE);
    put64(&mut elf, 96, size);
    put64(&mut elf, 104, size);
    put64(&mut elf, 112, 4096);
    put32(&mut elf, 120, 0x6474e551);
    put32(&mut elf, 124, 6);
    put64(&mut elf, 168, 16);
    elf.extend(code);
    Ok(elf)
}

/// Independent host arithmetic oracle, including division fault distinction.
/// Independent of the source compiler's lowering.
pub mod arithmetic_reference {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Operation {
        Add,
        Sub,
        Mul,
        Div,
        Rem,
        Mod,
        BitAnd,
        ShiftLeft,
        ShiftRight,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Fault {
        Overflow,
        DivisionByZero,
        ShiftRange,
    }
    pub fn checked(op: Operation, a: i64, b: i64) -> Result<i64, Fault> {
        if matches!(op, Operation::Div | Operation::Rem | Operation::Mod) && b == 0 {
            return Err(Fault::DivisionByZero);
        }
        if matches!(op, Operation::Rem | Operation::Mod) && b == -1 {
            return Ok(0);
        }
        if matches!(op, Operation::ShiftLeft | Operation::ShiftRight) && !(0..64).contains(&b) {
            return Err(Fault::ShiftRange);
        }
        match op {
            Operation::Add => a.checked_add(b),
            Operation::Sub => a.checked_sub(b),
            Operation::Mul => a.checked_mul(b),
            Operation::Div => a.checked_div(b),
            Operation::Rem => a.checked_rem(b),
            Operation::Mod => a.checked_rem_euclid(b),
            Operation::BitAnd => Some(a & b),
            Operation::ShiftLeft => Some(a.wrapping_shl(b as u32)),
            Operation::ShiftRight => Some((a as u64).wrapping_shr(b as u32) as i64),
        }
        .ok_or(Fault::Overflow)
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn widened_oracle_and_fault_identity() {
            let xs = [
                i64::MIN,
                i64::MIN + 1,
                -65536,
                -2,
                -1,
                0,
                1,
                2,
                65536,
                i64::MAX - 1,
                i64::MAX,
            ];
            for a in xs {
                for b in xs {
                    for op in [
                        Operation::Add,
                        Operation::Sub,
                        Operation::Mul,
                        Operation::Div,
                        Operation::Rem,
                        Operation::Mod,
                        Operation::BitAnd,
                        Operation::ShiftLeft,
                        Operation::ShiftRight,
                    ] {
                        let (x, y) = (i128::from(a), i128::from(b));
                        let expected =
                            if matches!(op, Operation::Div | Operation::Rem | Operation::Mod)
                                && b == 0
                            {
                                Err(Fault::DivisionByZero)
                            } else if matches!(op, Operation::ShiftLeft | Operation::ShiftRight) && !(0..64).contains(&b) {
                                Err(Fault::ShiftRange)
                            } else {
                                let z = match op {
                                    Operation::Add => x + y,
                                    Operation::Sub => x - y,
                                    Operation::Mul => x * y,
                                    Operation::Div => x / y,
                                    Operation::Rem => x % y,
                                    Operation::Mod => x.rem_euclid(y),
                                    Operation::BitAnd => x & y,
                                    Operation::ShiftLeft => i128::from(((a as u64) << (b as u32)) as i64),
                                    Operation::ShiftRight => i128::from(((a as u64) >> (b as u32)) as i64),
                                };
                                i64::try_from(z).map_err(|_| Fault::Overflow)
                            };
                        assert_eq!(checked(op, a, b), expected);
                    }
                }
            }
            assert_eq!(checked(Operation::Div, i64::MIN, -1), Err(Fault::Overflow));
            assert_eq!(checked(Operation::Div, 0, 0), Err(Fault::DivisionByZero));
        }
    }
}

#[cfg(test)]
mod parameter_tests {
    use super::*;
    #[test]
    fn parameters_bind_in_declaration_order_and_shift_val_slots() {
        let src = "pub fnc main(n: int, upstream: int): int { val doubled = n * 2; return doubled + upstream; }";
        assert_eq!(evaluate_args(src, &[3, 103]).unwrap(), 109);
        assert_eq!(evaluate_args(src, &[5, 105]).unwrap(), 115);
        // compile_args admits the same program through the full codegen path.
        assert_eq!(
            compile_args(src, &[3, 103]).unwrap(),
            compile_args(src, &[3, 103]).unwrap()
        );
        assert_eq!(
            &compile_args(src, &[3, 103]).unwrap()[..7],
            b"\x7fELF\x02\x01\x01"
        );
    }
    #[test]
    fn unbound_or_mismatched_parameters_fail_closed() {
        let src = "pub fnc main(n: int, upstream: int): int { return n + upstream; }";
        assert!(matches!(parse(src), Err(Error::Unsupported)));
        assert!(matches!(parse_args(src, &[1]), Err(Error::Unsupported)));
        assert!(matches!(
            parse_args(src, &[1, 2, 3]),
            Err(Error::Unsupported)
        ));
        // Division by a parameter faults at evaluation, not at compile time.
        assert_eq!(
            evaluate_args("pub fnc main(d: int): int { return 1 / d; }", &[0]),
            Err(Error::DivisionByZero)
        );
        assert!(matches!(
            parse("pub fnc main(n: int, n: int): int { return n; }"),
            Err(Error::DuplicateBinding)
        ));
        assert!(matches!(
            parse("pub fnc main(n: int): int { val n = 1; return n; }"),
            Err(Error::DuplicateBinding)
        ));
    }
}

#[cfg(test)]
mod async_tests {
    use super::*;
    fn upstream(n: i64) -> Result<i64, Error> {
        Ok(100 + n)
    }
    #[test]
    fn await_resolves_through_host_upstream() {
        let src = "pub fnc main(n: int): int { val u = await upstream(n); return n * 2 + u; }";
        assert_eq!(
            evaluate_args_with_upstream(src, &[3], &upstream).unwrap(),
            109
        );
        assert_eq!(
            evaluate_args_with_upstream(src, &[5], &upstream).unwrap(),
            115
        );
        // await in the return expression, and with a computed argument.
        assert_eq!(
            evaluate_args_with_upstream(
                "pub fnc main(n: int): int { return await upstream(n + 1); }",
                &[2],
                &upstream
            )
            .unwrap(),
            103
        );
    }
    #[test]
    fn await_fails_closed_without_host_or_codegen() {
        let src = "pub fnc main(n: int): int { return await upstream(n); }";
        // No host function: the reference evaluator rejects suspension.
        assert_eq!(evaluate_args(src, &[3]), Err(Error::Unsupported));
        // Codegen now emits a state machine for bound parameters; the
        // unbound `compile` entry point still fails closed on parameters.
        assert!(compile_args(src, &[3]).is_ok());
        assert_eq!(compile(src), Err(Error::Unsupported));
        // Unknown operation and await in a const initializer are rejected.
        assert!(matches!(
            parse("pub fnc main(n: int): int { return await other(n); }"),
            Err(Error::Syntax)
        ));
        assert!(matches!(
            parse("pub fnc main(): int { const int x = await upstream(1); return x; }"),
            Err(Error::Unsupported)
        ));
        // `await` is reserved: it cannot name a binding.
        assert!(matches!(
            parse("pub fnc main(): int { val await = 1; return await; }"),
            Err(Error::Syntax)
        ));
    }
}

#[cfg(test)]
mod native_layout_tests {
    use super::*;
    fn u16_at(bytes: &[u8], n: usize) -> u16 {
        u16::from_le_bytes(bytes[n..n + 2].try_into().unwrap())
    }
    fn u32_at(bytes: &[u8], n: usize) -> u32 {
        u32::from_le_bytes(bytes[n..n + 4].try_into().unwrap())
    }
    fn u64_at(bytes: &[u8], n: usize) -> u64 {
        u64::from_le_bytes(bytes[n..n + 8].try_into().unwrap())
    }
    #[test]
    fn executable_layout_and_non_executable_stack() {
        for expression in [
            "0",
            "-9223372036854775808",
            "2+3*4",
            "9223372036854775807+1",
        ] {
            let bytes =
                compile(&format!("pub fnc main(): int {{ return {expression}; }}")).unwrap();
            assert_eq!(&bytes[..7], b"\x7fELF\x02\x01\x01");
            assert_eq!(u64_at(&bytes, 24), 0x400000 + 176);
            assert_eq!(u64_at(&bytes, 32), 64);
            assert_eq!(u32_at(&bytes, 64), 1);
            assert_eq!(u32_at(&bytes, 68), 5);
            assert_eq!(u64_at(&bytes, 96), bytes.len() as u64);
            assert_eq!(u64_at(&bytes, 104), bytes.len() as u64);
            assert_eq!(u32_at(&bytes, 120), 0x6474e551);
            assert_eq!(u32_at(&bytes, 124), 6);
            assert_eq!(u64_at(&bytes, 168), 16);
        }
    }
    // Sealed AOT means a whole-program ET_EXEC image with no interpreter,
    // dynamic loader, dynamic section or relocation dependency. Unsupported
    // constructs are rejected before emission, so every admitted source has
    // this property; the check covers every lowering path.
    #[test]
    fn every_artifact_is_static_aot_without_loader_or_dynamic_section() {
        let sources = [
            "return 0;",
            "return 2+3*4;",
            "return 9223372036854775807+1;",
            "return -7/3;",
            "return Integer.rem(-7,3);",
            "return Integer.mod(-7,3);",
            "return if true then 42 else 1/0 fi;",
            "val x=if false then 1/0 else 21 fi; return x+1;",
        ];
        for body in sources {
            let text = format!("pub fnc main(): int {{ {body} }}");
            for bytes in [compile(&text).unwrap(), compile_optimized(&text).unwrap()] {
                assert_eq!(
                    &bytes[..16],
                    b"\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00"
                );
                assert_eq!(u16_at(&bytes, 16), 2, "e_type must be ET_EXEC");
                assert_eq!(u16_at(&bytes, 18), 62, "e_machine must be x86-64");
                assert_eq!(u32_at(&bytes, 20), 1);
                assert_eq!(u64_at(&bytes, 32), 64);
                assert_eq!(u64_at(&bytes, 40), 0, "no section headers");
                assert_eq!(u16_at(&bytes, 52), 64);
                assert_eq!(u16_at(&bytes, 54), 56);
                assert_eq!(u16_at(&bytes, 56), 2);
                assert_eq!(u16_at(&bytes, 58), 0);
                assert_eq!(u16_at(&bytes, 60), 0);
                assert_eq!(u16_at(&bytes, 62), 0);
                let load = 64;
                let stack = 120;
                assert_eq!(u32_at(&bytes, load), 1, "first phdr is PT_LOAD");
                assert_eq!(u32_at(&bytes, load + 4), 5, "RX only");
                assert_eq!(u64_at(&bytes, load + 8), 0);
                assert_eq!(u64_at(&bytes, load + 16), 0x400000);
                assert_eq!(u64_at(&bytes, load + 24), 0x400000);
                assert_eq!(u64_at(&bytes, load + 32), bytes.len() as u64);
                assert_eq!(u64_at(&bytes, load + 40), bytes.len() as u64);
                assert_eq!(u64_at(&bytes, load + 48), 4096);
                assert_eq!(u32_at(&bytes, stack), 0x6474e551, "PT_GNU_STACK");
                assert_eq!(u32_at(&bytes, stack + 4), 6, "non-executable stack");
                assert_eq!(u64_at(&bytes, stack + 48), 16);
                // The only program headers are PT_LOAD and PT_GNU_STACK;
                // PT_INTERP (3) and PT_DYNAMIC (2) would require a loader.
                for ph in [load, stack] {
                    let kind = u32_at(&bytes, ph);
                    assert!(
                        kind == 1 || kind == 0x6474e551,
                        "unexpected phdr type {kind}"
                    );
                }
                let entry = u64_at(&bytes, 24);
                assert!(entry >= 0x400000 + 176 && entry < 0x400000 + bytes.len() as u64);
            }
        }
    }
}

#[cfg(test)]
mod admission_budget_tests {
    use super::*;
    #[test]
    fn bounded_source_and_nesting() {
        let wrap = |e: &str| format!("pub fnc main(): int {{ return {e}; }}");
        assert_eq!(compile(&" ".repeat(MAX_SOURCE + 1)), Err(Error::Limit));
        let nested = format!(
            "{}1{}",
            "(".repeat(MAX_DEPTH + 1),
            ")".repeat(MAX_DEPTH + 1)
        );
        assert_eq!(compile(&wrap(&nested)), Err(Error::Limit));
        let long = vec!["1"; MAX_TOKENS].join("+");
        assert_eq!(compile(&wrap(&long)), Err(Error::Limit));
        assert_eq!(
            compile(&wrap("170141183460469231731687303715884105728")),
            Err(Error::LiteralRange)
        );
        assert_eq!(compile(&wrap("１")), Err(Error::Unsupported));
    }
    #[test]
    fn short_forward_branch_bounds() {
        let mut valid = vec![0; 128];
        assert_eq!(patch_forward8(&mut valid, 0), Ok(()));
        assert_eq!(valid[0], 127);
        let mut invalid = vec![0; 129];
        assert_eq!(patch_forward8(&mut invalid, 0), Err(Error::Limit));
        assert_eq!(invalid[0], 0);
        assert_eq!(patch_forward8(&mut invalid, usize::MAX), Err(Error::Limit));
    }
}

#[cfg(test)]
mod relocation_tests {
    use super::*;
    #[test]
    fn forward32_is_exact_and_failure_atomic() {
        for size in 5..=64 {
            for off in 0..=size {
                for target in 0..=size {
                    let mut bytes = vec![0xa5; size];
                    let before = bytes.clone();
                    let result = patch_forward32(&mut bytes, off, target);
                    let valid = off + 4 <= target && target < size;
                    assert_eq!(result.is_ok(), valid);
                    if valid {
                        assert_eq!(&bytes[..off], &before[..off]);
                        assert_eq!(&bytes[off + 4..], &before[off + 4..]);
                        let rel = i32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
                        assert_eq!(off + 4 + rel as usize, target);
                    } else {
                        assert_eq!(bytes, before);
                    }
                }
            }
        }
        let mut bytes = [0xa5; 8];
        assert_eq!(
            patch_forward32(&mut bytes, usize::MAX, 7),
            Err(Error::Limit)
        );
        assert_eq!(bytes, [0xa5; 8]);
    }
}

#[cfg(test)]
mod ir_differential {
    use super::*;
    use arithmetic_reference::{checked, Fault, Operation};

    fn apply(op: Op, a: i64, b: i64) -> Result<i64, Error> {
        let op = match op {
            Op::Add => Operation::Add,
            Op::Sub => Operation::Sub,
            Op::Mul => Operation::Mul,
            Op::Div => Operation::Div,
            Op::Rem => Operation::Rem,
            Op::Mod => Operation::Mod,
            Op::BitAnd => Operation::BitAnd,
            Op::ShiftLeft => Operation::ShiftLeft,
            Op::ShiftRight => Operation::ShiftRight,
        };
        checked(op, a, b).map_err(|e| match e {
            Fault::Overflow => Error::Overflow,
            Fault::DivisionByZero => Error::DivisionByZero,
            Fault::ShiftRange => Error::ShiftRange,
        })
    }

    // Validate the entire IR before interpreting any arithmetic.
    // The evaluator uses definition-indexed storage, not a stack.
    fn eval_ssa(code: &[Ssa], result: usize) -> Result<i64, Error> {
        ssa_to_stack(code, result)?;
        let mut values: Vec<i64> = Vec::new();
        for inst in code {
            let value = match *inst {
                Ssa::Const(n) => n,
                Ssa::Binary { op, lhs, rhs } => {
                    let a = *values.get(lhs).ok_or(Error::Syntax)?;
                    let b = *values.get(rhs).ok_or(Error::Syntax)?;
                    apply(op, a, b)?
                }
                Ssa::Suspend { .. } => return Err(Error::Unsupported),
            };
            values.push(value);
        }
        values.get(result).copied().ok_or(Error::Syntax)
    }

    fn eval_mir(mir: &VerifiedMir) -> Result<i64, Error> {
        let mut stack = Vec::new();
        let mut slots = Vec::new();
        for inst in &mir.0 {
            match *inst {
                Inst::Const(n) => stack.push(n),
                Inst::Load(slot) => stack.push(*slots.get(slot).ok_or(Error::Syntax)?),
                Inst::Save(slot) => {
                    if slot != slots.len() {
                        return Err(Error::Syntax);
                    }
                    slots.push(stack.pop().ok_or(Error::Syntax)?);
                }
                Inst::Checked(op) => {
                    let b = stack.pop().ok_or(Error::Syntax)?;
                    let a = stack.pop().ok_or(Error::Syntax)?;
                    stack.push(apply(op, a, b)?);
                }
            }
        }
        match stack.as_slice() {
            [n] => Ok(*n),
            _ => Err(Error::Syntax),
        }
    }

    fn check(expr: &Expr) {
        let mut ssa = Vec::new();
        let result = lower_ssa(expr, &mut ssa).unwrap();
        let mir = ssa_to_stack(&ssa, result).unwrap();
        let expected = evaluate(expr);
        assert_eq!(eval_ssa(&ssa, result), expected);
        assert_eq!(eval_mir(&mir), expected);
    }

    fn binary(op: Op, a: Expr, b: Expr) -> Expr {
        Expr::Binary(op, Box::new(a), Box::new(b))
    }

    #[test]
    fn exhaustive_nested_ir_correspondence() {
        let ops = [Op::Add, Op::Sub, Op::Mul, Op::Div, Op::Rem, Op::Mod];
        let xs = [i64::MIN, -1, 0, 1, i64::MAX];
        let mut count = 0;
        for a in xs {
            for b in xs {
                for c in xs {
                    for inner in ops {
                        for outer in ops {
                            check(&binary(
                                outer,
                                binary(inner, Expr::Int(a), Expr::Int(b)),
                                Expr::Int(c),
                            ));
                            check(&binary(
                                outer,
                                Expr::Int(a),
                                binary(inner, Expr::Int(b), Expr::Int(c)),
                            ));
                            count += 2;
                        }
                    }
                }
            }
        }
        assert_eq!(count, 9000);
    }

    #[test]
    fn competing_faults_and_invalid_ir() {
        for source in [
            "pub fnc main(): int { return (1 / 0) + (9223372036854775807 + 1); }",
            "pub fnc main(): int { return (9223372036854775807 + 1) + (1 / 0); }",
        ] {
            check(&parse(source).unwrap());
        }
        let invalid = [
            Ssa::Const(1),
            Ssa::Const(0),
            Ssa::Binary {
                op: Op::Div,
                lhs: 0,
                rhs: 1,
            },
            Ssa::Binary {
                op: Op::Add,
                lhs: 2,
                rhs: 3,
            },
        ];
        assert_eq!(eval_ssa(&invalid, 3), Err(Error::Syntax));
    }
}

#[cfg(test)]
mod folding_policy_tests {
    use super::*;
    fn baseline() -> VerifiedMir {
        verify(vec![Inst::Const(2), Inst::Const(3), Inst::Checked(Op::Add)]).unwrap()
    }
    #[test]
    fn independent_agreement_required() {
        assert_eq!(fold_if_agreed(Ok(5), Ok(5), baseline()).unwrap().0.len(), 1);
        for (a, b) in [
            (Ok(5), Ok(6)),
            (Err(Error::Overflow), Ok(0)),
            (Ok(5), Err(Error::Overflow)),
            (Err(Error::DivisionByZero), Err(Error::DivisionByZero)),
        ] {
            assert_eq!(fold_if_agreed(a, b, baseline()).unwrap().0.len(), 3);
        }
    }
}

#[cfg(test)]
mod reusable_ssa_tests {
    use super::*;
    #[test]
    fn reusable_definitions_and_slot_checks() {
        let code = [
            Ssa::Const(21),
            Ssa::Binary {
                op: Op::Add,
                lhs: 0,
                rhs: 0,
            },
        ];
        assert!(ssa_to_slots(&code, 1).is_ok());
        assert_eq!(checked_ssa_value(&code, 1), Ok(42));
        assert!(ssa_to_slots(
            &[Ssa::Binary {
                op: Op::Add,
                lhs: 0,
                rhs: 0
            }],
            0
        )
        .is_err());
        assert!(verify(vec![Inst::Load(0)]).is_err());
        assert!(verify(vec![Inst::Const(1), Inst::Save(1), Inst::Load(1)]).is_err());
        assert!(verify(vec![
            Inst::Const(1),
            Inst::Save(0),
            Inst::Const(2),
            Inst::Save(0),
            Inst::Load(0)
        ])
        .is_err());
        assert!(verify(vec![Inst::Const(1), Inst::Save(0), Inst::Load(0)]).is_ok());
    }
    #[test]
    fn exhaustive_prior_definition_pairs() {
        for lhs in 0..=4 {
            for rhs in 0..=4 {
                for result in 0..=4 {
                    let code = [
                        Ssa::Const(8),
                        Ssa::Const(3),
                        Ssa::Binary {
                            op: Op::Sub,
                            lhs,
                            rhs,
                        },
                    ];
                    assert_eq!(
                        ssa_to_slots(&code, result).is_ok(),
                        lhs < 2 && rhs < 2 && result < 3
                    );
                }
            }
        }
    }
}
