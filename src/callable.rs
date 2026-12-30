//! Closed integer calls and returned unary lambdas. Every operand gets a
//! runtime slot before substitution, including unused and repeated inputs.
use super::*;
use Token::{Punct as P, Scoped as S, Word as W};

impl<'a> Parser<'a> {
    fn ident(&mut self) -> Result<&'a str, Error> {
        match self.tokens.get(self.at) {
            Some(W(n))
                if !reserved(n)
                    && !matches!(
                        *n,
                        "_" | "type"
                            | "self"
                            | "take"
                            | "borrow"
                            | "share"
                            | "async"
                            | "suspends"
                            | "task"
                            | "bool"
                            | "new"
                            | "throw"
                            | "raise"
                            | "panic"
                    ) =>
            {
                self.at += 1;
                Ok(n)
            }
            _ => Err(Error::Syntax),
        }
    }
    fn sequence(&mut self, ts: impl IntoIterator<Item = Token<'a>>) -> Result<(), Error> {
        for t in ts {
            self.require(t)?;
        }
        Ok(())
    }
}

// Only checked arithmetic is admitted. Never close over the caller's names.
fn check(e: &Expr, params: &[&str]) -> Result<(), Error> {
    match e {
        Expr::Int(_) => Ok(()),
        Expr::Name(n) if params.contains(&n.as_str()) => Ok(()),
        Expr::Binary(Op::Add | Op::Sub | Op::Mul, l, r) => {
            check(l, params)?;
            check(r, params)
        }
        _ => Err(Error::Unsupported),
    }
}
fn args(
    p: &mut Parser<'_>,
    names: &[&str],
    out: &mut HirProgram,
    grouped: bool,
) -> Result<(), Error> {
    if grouped {
        p.require(P(b'('))?;
    }
    for (i, n) in names.iter().enumerate() {
        if i != 0 {
            p.require(P(b','))?;
        }
        let expr = p.expr(0)?;
        check(&expr, &[])?;
        let value = resolve(&expr, &[], false)?;
        let slot = out.runtime.len();
        out.runtime.push(value);
        out.bindings.push(ConstBinding {
            name: n.to_string(),
            ty: ScalarType::I64,
            value: BindingValue::Runtime(slot),
        });
    }
    if grouped {
        p.require(P(b')'))?;
    }
    Ok(())
}
pub(super) fn lower(mut p: Parser<'_>) -> Result<HirProgram, Error> {
    let alias = if p.take(W("type")) {
        let n = p.ident()?;
        p.sequence([
            P(b'='),
            P(b'('),
            W("int"),
            P(b')'),
            P(b'.'),
            Token::FatArrow,
            W("int"),
            P(b';'),
        ])?;
        Some(n)
    } else {
        None
    };
    let mut used: Vec<_> = alias.into_iter().collect();
    let mut definitions = Vec::new();
    let mut targets = std::collections::BTreeMap::new();
    while p.take(W("fnc")) {
        let function = p.ident()?;
        if used.contains(&function) {
            return Err(Error::DuplicateBinding);
        }
        used.push(function);
        p.require(P(b'('))?;
        let mut names = Vec::new();
        if !p.take(P(b')')) {
            loop {
                if names.len() >= if alias.is_some() { 4 } else { 6 } {
                    return Err(Error::Limit);
                }
                let n = if p.take(W("int")) {
                    p.ident()?
                } else {
                    let n = p.ident()?;
                    p.sequence([P(b':'), W("int")])?;
                    n
                };
                if names.contains(&n) || used.contains(&n) {
                    return Err(Error::DuplicateBinding);
                }
                names.push(n);
                if !p.take(P(b',')) {
                    break;
                }
            }
            p.require(P(b')'))?;
        }
        p.sequence([P(b':'), W(alias.unwrap_or("int")), P(b'{'), W("return")])?;
        let captures = if alias.is_some() {
            if names.is_empty() {
                return Err(Error::Unsupported);
            }
            p.require(P(b'|'))?;
            let input = p.ident()?;
            if names.contains(&input) || used.contains(&input) {
                return Err(Error::DuplicateBinding);
            }
            p.sequence([P(b'|'), Token::ThinArrow])?;
            names.push(input);
            names.len() - 1
        } else {
            0
        };
        let body = p.expr(0)?;
        check(&body, &names)?;
        p.sequence([P(b';'), P(b'}')])?;
        if alias.is_none() {
            targets.insert(function, (definitions.len(), names.clone()));
        }
        definitions.push((function, names, captures, body));
        if alias.is_some() {
            break;
        }
    }
    p.sequence([
        W("pub"),
        W("fnc"),
        W("main"),
        P(b'('),
        P(b')'),
        P(b':'),
        W("int"),
        P(b'{'),
    ])?;
    let mut out = HirProgram {
        bindings: vec![],
        runtime: vec![],
        result: HirExpr {
            ty: ScalarType::I64,
            kind: HirKind::Literal(0),
        },
        param_count: 0,
    };
    while p.take(W("const")) {
        let name = p.ident()?;
        if used.contains(&name) {
            return Err(Error::DuplicateBinding);
        }
        used.push(name);
        p.require(P(b'='))?;
        let source = p.ident()?;
        let plan = if alias.is_some() && targets.is_empty() {
            let (function, names, captures, _) = definitions.first().ok_or(Error::Syntax)?;
            if *function != source {
                return Err(Error::UnknownName);
            }
            args(&mut p, &names[..*captures], &mut out, true)?;
            (0, names[*captures..].to_vec())
        } else {
            let (index, inputs) = targets.get(source).ok_or(Error::UnknownName)?;
            if p.take(S("partial")) {
                // A single partial stage. Evaluate fixed operands immediately
                // in source order and preserve the original names of holes.
                if !out.runtime.is_empty() {
                    return Err(Error::Unsupported);
                }
                let mut open = Vec::new();
                for (i, n) in inputs.iter().enumerate() {
                    if i > 0 {
                        p.require(P(b','))?;
                    }
                    if p.take(P(b'$')) {
                        open.push(*n);
                    } else {
                        args(&mut p, &[*n], &mut out, false)?;
                    }
                }
                if open.is_empty() || open.len() == inputs.len() {
                    return Err(Error::Syntax);
                }
                (*index, open)
            } else {
                p.require(S("ref"))?;
                (*index, inputs.clone())
            }
        };
        p.require(P(b';'))?;
        targets.insert(name, plan);
    }
    p.require(W("return"))?;
    let (index, inputs) = targets.get(p.ident()?).ok_or(Error::UnknownName)?;
    let (_, _, _, body) = &definitions[*index];
    // Do not resolve a different declaration against a partial's bindings.
    if !out.runtime.is_empty()
        && out
            .bindings
            .iter()
            .any(|b| inputs.contains(&b.name.as_str()))
    {
        return Err(Error::Unsupported);
    }
    out.result = if p.take(S("arity!")) {
        HirExpr {
            ty: ScalarType::I64,
            kind: HirKind::Literal(inputs.len() as i64),
        }
    } else {
        let scoped = if inputs.is_empty() {
            p.take(S("call!")) || p.take(S("do!"))
        } else {
            p.take(S("call")) || p.take(S("do"))
        };
        args(&mut p, inputs, &mut out, !scoped)?;
        resolve(body, &out.bindings, false)?
    };
    p.sequence([P(b';'), P(b'}')])?;
    if p.at != p.tokens.len() {
        return Err(Error::Syntax);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(source: &str) -> i64 {
        evaluate(&parse(source).unwrap()).unwrap()
    }
    const HEAD: &str = "fnc sub(int a,int b):int{return a-b;} pub fnc main():int{const f=sub::ref;";
    #[test]
    fn scoped_calls_keep_order_and_identity() {
        for (e, want) in [
            ("f(47,5)", 42),
            ("f::call 47,5", 42),
            ("sub::do 5,47", -42),
            ("sub::arity!", 2),
            ("f::arity!", 2),
        ] {
            let src = format!("{HEAD}return {e};}}");
            assert_eq!(run(&src), want);
            compile(&src).unwrap();
            compile_optimized(&src).unwrap();
        }
    }
    #[test]
    fn invalid_selectors_are_not_values() {
        for e in [
            "f::arity",
            "f::arity::ref",
            "f::ref!",
            "f::ref(1,2)",
            "f ::call 1,2",
            "f:: call 1,2",
            "f::call!",
            "f::do 1",
            "f::do 1,2,3",
            "f",
            "unknown(1,2)",
        ] {
            assert!(compile(&format!("{HEAD}return {e};}}")).is_err(), "{e}");
        }
    }
    #[test]
    fn snapshot_and_unused_argument_are_eager() {
        let s="type Handler = (int). => int; fnc make(int bias,int scale): Handler {return |x| -> x*scale+bias;} pub fnc main():int{const h=make(2,4);const g=h::ref;return g(10);}";
        assert_eq!(run(s), 42);
        assert_eq!(
            evaluate(
                &parse(
                    &s.replace("x*scale+bias", "x")
                        .replace("make(2,4)", "make(9223372036854775807+1,4)")
                )
                .unwrap()
            ),
            Err(Error::Overflow)
        );
        assert!(parse(&s.replace("x*scale+bias", "other")).is_err());
    }
}
