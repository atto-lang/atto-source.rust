//! Fuse a local, single-use worker into the scalar SSA pipeline. No shared
//! handles, externally visible scheduling, or guest callbacks are admitted.
//! The argument block runs in source order, before startup and the sole DATA.
use super::*;
use Token::{Punct as P, Word as W};

impl<'a> Parser<'a> {
    fn actor_name(&mut self) -> Result<&'a str, Error> {
        match self.tokens.get(self.at) {
            Some(W(name))
                if !reserved(name) && !matches!(*name, "self" | "mail" | "spawn" | "init") =>
            {
                self.at += 1;
                Ok(name)
            }
            _ => Err(Error::Syntax),
        }
    }
    fn need_tokens(&mut self, seq: &[Token<'a>]) -> Result<(), Error> {
        for token in seq {
            self.require(token.clone())?;
        }
        Ok(())
    }

    fn field_loan(&mut self, mode: &'a str, bound: &str, field: &'a str) -> Result<(), Error> {
        self.need_tokens(&[
            W("self"),
            P(b'.'),
            W("handle_state"),
            P(b'('),
            W("critical"),
            P(b'-'),
            W(mode),
            P(b'|'),
        ])?;
        let loan = self.actor_name()?;
        if loan == bound || loan == field {
            return Err(Error::DuplicateBinding);
        }
        self.need_tokens(&[P(b'|'), Token::ThinArrow])?;
        if mode == "write" {
            self.require(P(b'{'))?;
        }
        self.need_tokens(&[W(loan), P(b'.'), W(field)])
    }

    fn actor_operand(&mut self, bindings: &[ConstBinding]) -> Result<Expr, Error> {
        let e = self.expr(0)?;
        self.require(P(b';'))?;
        erase_hir(&resolve(&e, bindings, false)?, bindings)
    }
}

pub(super) fn parse_worker(source: &str, args: &[i64]) -> Result<Expr, Error> {
    let mut p = Parser {
        tokens: lex(source)?,
        at: 0,
    };
    if p.tokens.iter().filter(|t| matches!(t, W("await"))).count() != 2 {
        return Err(Error::Unsupported);
    }
    p.need_tokens(&[W("define"), W("actor")])?;
    let actor = p.actor_name()?;
    p.need_tokens(&[W("as"), W("init"), P(b'{')])?;
    let mut schema = Vec::new();
    while !p.take(P(b'}')) {
        p.require(W("int"))?;
        let name = p.actor_name()?;
        if schema.contains(&name) {
            return Err(Error::DuplicateBinding);
        }
        if schema.len() == 256 {
            return Err(Error::Limit);
        }
        schema.push(name);
        p.require(P(b';'))?;
    }
    if schema.is_empty() {
        return Err(Error::Syntax);
    }
    p.need_tokens(&[W("state"), P(b'{'), W("let"), W("int")])?;
    let field = p.actor_name()?;
    p.need_tokens(&[
        P(b';'),
        P(b'}'),
        W("on_start"),
        P(b'('),
        P(b')'),
        P(b':'),
        W("void"),
        P(b'{'),
    ])?;
    if !p.take(W("const")) {
        p.require(W("val"))?;
    }
    let data = p.actor_name()?;
    p.need_tokens(&[
        P(b'='),
        W("self"),
        P(b'.'),
        W("take_init"),
        P(b'('),
        P(b')'),
        P(b';'),
    ])?;
    p.field_loan("write", data, field)?;
    p.require(P(b'='))?;
    // Restrict identifiers to schema projections, then use the ordinary
    // expression parser for precedence, bounds and checked arithmetic.
    let mut expression = Vec::new();
    while !p.take(P(b';')) {
        if p.take(W(data)) {
            p.require(P(b'.'))?;
            let name = p.actor_name()?;
            if !schema.contains(&name) {
                return Err(Error::UnknownName);
            }
            expression.push(W(name));
        } else {
            match p.tokens.get(p.at) {
                Some(t @ (Token::Num(_) | P(b'+' | b'-' | b'*' | b'(' | b')'))) => {
                    expression.push(t.clone());
                    p.at += 1;
                }
                _ => return Err(Error::Syntax),
            }
        }
    }
    expression.push(P(b';'));
    p.need_tokens(&[P(b'}'), P(b')'), P(b';')])?;
    p.need_tokens(&[
        W("return"),
        P(b';'),
        P(b'}'),
        W("receive"),
        P(b'('),
        W("ActorMail"),
        P(b'<'),
        W("int"),
        P(b'>'),
        W("mail"),
        P(b')'),
        P(b':'),
        W("void"),
        P(b'{'),
    ])?;
    p.need_tokens(&[W("self"), P(b'.'), W("send"), P(b'(')])?;
    p.field_loan("read", "mail", field)?;
    p.need_tokens(&[
        P(b')'),
        P(b'+'),
        W("mail"),
        P(b'.'),
        W("value"),
        P(b')'),
        P(b';'),
    ])?;
    p.need_tokens(&[
        W("self"),
        P(b'.'),
        W("end"),
        P(b'('),
        P(b')'),
        P(b';'),
        W("return"),
        P(b';'),
        P(b'}'),
        W("end"),
    ])?;
    p.need_tokens(&[W("pub"), W("async"), W("routine"), W("main"), P(b'(')])?;
    let mut bindings = Vec::<ConstBinding>::new();
    let mut values: Vec<_> = args.iter().copied().map(Expr::Int).collect();
    if !p.take(P(b')')) {
        loop {
            p.require(W("int"))?;
            let name = p.actor_name()?;
            if bindings.iter().any(|b| b.name == name) {
                return Err(Error::DuplicateBinding);
            }
            bindings.push(ConstBinding {
                name: name.into(),
                ty: ScalarType::I64,
                value: BindingValue::Runtime(bindings.len()),
            });
            if p.take(P(b')')) {
                break;
            }
            p.require(P(b','))?;
        }
    }
    if args.len() != bindings.len() {
        return Err(Error::Unsupported);
    }
    p.need_tokens(&[P(b':'), W("int"), P(b'{')])?;
    while p.take(W("let")) {
        p.require(W("int"))?;
        let name = p.actor_name()?;
        if bindings.iter().any(|b| b.name == name) {
            return Err(Error::DuplicateBinding);
        }
        p.require(P(b'='))?;
        let e = p.actor_operand(&bindings)?;
        bindings.push(ConstBinding {
            name: name.into(),
            ty: ScalarType::I64,
            value: BindingValue::Runtime(values.len()),
        });
        values.push(e);
    }
    if p.take(W("const")) {
        p.take(W("ActorRef"));
    } else {
        p.require(W("val"))?;
    }
    let child = p.actor_name()?;
    if bindings.iter().any(|b| b.name == child) {
        return Err(Error::DuplicateBinding);
    }
    p.need_tokens(&[
        P(b'='),
        W("spawn"),
        W(actor),
        P(b'('),
        P(b')'),
        W("with"),
        P(b'{'),
        W("init"),
        P(b'{'),
    ])?;
    let mut slots = std::collections::BTreeMap::new();
    while !p.take(P(b'}')) {
        let key = p.actor_name()?;
        if !schema.contains(&key) {
            return Err(Error::UnknownName);
        }
        if slots.insert(key, values.len()).is_some() {
            return Err(Error::DuplicateBinding);
        }
        p.require(P(b'='))?;
        values.push(p.actor_operand(&bindings)?);
    }
    if slots.len() != schema.len() {
        return Err(Error::Syntax);
    }
    let startup_bindings: Vec<_> = slots
        .into_iter()
        .map(|(name, slot)| ConstBinding {
            name: name.into(),
            ty: ScalarType::I64,
            value: BindingValue::Runtime(slot),
        })
        .collect();
    let mut startup = Parser {
        tokens: expression,
        at: 0,
    };
    let start = startup.actor_operand(&startup_bindings)?;
    let state = values.len();
    values.push(start);
    p.need_tokens(&[P(b'}'), P(b';')])?;
    // A set after spawn rebinds the caller local to a new SSA slot.
    // Neither the startup projections nor actor state alias this slot.
    while p.take(W("set")) {
        let name = p.actor_name()?;
        let index = bindings
            .iter()
            .position(|v| v.name == name)
            .ok_or(Error::UnknownName)?;
        if index < args.len() {
            return Err(Error::Unsupported);
        }
        p.require(Token::Assign)?;
        let next = p.actor_operand(&bindings)?;
        bindings[index].value = BindingValue::Runtime(values.len());
        values.push(next);
    }
    p.need_tokens(&[
        W("await"),
        W(child),
        P(b'.'),
        W("get_ready"),
        P(b'('),
        P(b')'),
        P(b';'),
        W(child),
        P(b'.'),
        W("send"),
        P(b'('),
    ])?;
    let mail = resolve(&p.expr(0)?, &bindings, false)?;
    let mail_slot = values.len();
    values.push(erase_hir(&mail, &bindings)?);
    p.need_tokens(&[
        P(b')'),
        P(b';'),
        W("return"),
        P(b'('),
        W("await"),
        W(child),
        P(b'.'),
        W("outputs"),
        P(b'.'),
        W("next"),
        P(b'('),
        P(b')'),
        P(b')'),
        P(b'.'),
        W("value"),
        P(b'.'),
        W("unwrap"),
        P(b'('),
        P(b')'),
        P(b'.'),
        W("value"),
        P(b';'),
        P(b'}'),
    ])?;
    if p.at != p.tokens.len() {
        return Err(Error::Syntax);
    }
    Ok(Expr::Block(
        values,
        Box::new(Expr::Binary(
            Op::Add,
            Box::new(Expr::Local(state)),
            Box::new(Expr::Local(mail_slot)),
        )),
    ))
}
