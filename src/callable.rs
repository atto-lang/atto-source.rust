//! Closed integer calls, unary callbacks, lambdas and local receivers. Every operand gets a
//! runtime slot before substitution, including unused and repeated inputs.
use super::*;
mod forwarding;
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

type R<T> = Result<T, Error>;
type Slot = usize;
type Map<K, V> = std::collections::BTreeMap<K, V>;

// Resolve lexical names once, before any specialization. A callback can only
// invoke a closed unary target, so no recursive expansion is possible.
#[derive(Clone)]
enum Term {
    Num(i64),
    Arg(usize),
    Field(usize),
    Apply(Box<Term>),
    Bin(Op, Box<Term>, Box<Term>),
}
#[derive(Clone)]
struct Def<'a> {
    name: &'a str,
    owner: Option<&'a str>,
    public: bool,
    arity: usize,
    factory: bool,
    forward: bool,
    write: Option<(usize, Term)>,
    body: Term,
}
struct Scope<'a> {
    params: Vec<&'a str>,
    fields: Vec<&'a str>,
    callback: Option<&'a str>,
}
fn index(names: &[&str], n: &str) -> R<usize> {
    names.iter().position(|s| *s == n).ok_or(Error::UnknownName)
}
fn operator(p: &Parser) -> R<Option<(Op, u8)>> {
    Ok(match p.tokens.get(p.at) {
        Some(P(b'+')) => Some((Op::Add, 1)),
        Some(P(b'-')) => Some((Op::Sub, 1)),
        Some(P(b'*')) => Some((Op::Mul, 2)),
        Some(P(b'/')) => return Err(Error::IntDivision),
        _ => None,
    })
}
impl<'a> Parser<'a> {
    fn literal(&mut self) -> R<i64> {
        if !matches!(self.tokens.get(self.at), Some(Token::Num(_) | P(b'-'))) {
            return Err(Error::Syntax);
        }
        match self.atom(0)? {
            Expr::Int(n) => Ok(n),
            _ => Err(Error::Syntax),
        }
    }
    fn field(&mut self, scope: &Scope) -> R<usize> {
        self.sequence([W("self"), P(b'.')])?;
        index(&scope.fields, self.ident()?)
    }
    fn term(&mut self, s: &Scope, min: u8, d: usize) -> R<Term> {
        if d > MAX_DEPTH {
            return Err(Error::Limit);
        }
        let mut t = if self.take(P(b'(')) {
            let v = self.term(s, 0, d + 1)?;
            self.require(P(b')'))?;
            v
        } else if self.take(W("Integer")) {
            self.sequence([P(b'.'), W("div_trunc"), P(b'(')])?;
            let a = self.term(s, 0, d + 1)?;
            self.require(P(b','))?;
            let b = self.term(s, 0, d + 1)?;
            self.require(P(b')'))?;
            Term::Bin(Op::Div, Box::new(a), Box::new(b))
        } else if self.tokens.get(self.at) == Some(&W("self")) {
            Term::Field(self.field(s)?)
        } else if matches!(self.tokens.get(self.at), Some(W(_))) {
            let n = self.ident()?;
            if Some(n) == s.callback {
                self.require(P(b'('))?;
                let arg = self.term(s, 0, d + 1)?;
                self.require(P(b')'))?;
                Term::Apply(Box::new(arg))
            } else {
                Term::Arg(index(&s.params, n)?)
            }
        } else {
            Term::Num(self.literal()?)
        };
        while let Some((op, level)) = operator(self)? {
            if level < min {
                break;
            }
            self.at += 1;
            t = Term::Bin(op, Box::new(t), Box::new(self.term(s, level + 1, d + 1)?));
        }
        Ok(t)
    }
    fn definition(
        &mut self,
        alias: Option<&'a str>,
        owner: Option<&'a str>,
        fields: Vec<&'a str>,
        public: bool,
    ) -> R<Def<'a>> {
        let name = self.ident()?;
        let mut s = Scope {
            params: vec![],
            fields,
            callback: None,
        };
        self.require(P(b'('))?;
        if !self.take(P(b')')) {
            loop {
                let prefix = self.take(W("int"));
                let n = self.ident()?;
                if s.params.contains(&n) || Some(n) == s.callback || n == name || Some(n) == alias {
                    return Err(Error::DuplicateBinding);
                }
                if !prefix {
                    self.require(P(b':'))?;
                }
                if !prefix
                    && owner.is_none()
                    && s.params.is_empty()
                    && s.callback.is_none()
                    && alias.is_some_and(|a| self.take(W(a)))
                {
                    s.callback = Some(n);
                } else {
                    if !prefix {
                        self.require(W("int"))?;
                    }
                    s.params.push(n);
                    if s.params.len() > 6 {
                        return Err(Error::Limit);
                    }
                }
                if !self.take(P(b',')) {
                    break;
                }
            }
            self.require(P(b')'))?;
        }
        self.require(P(b':'))?;
        let factory = owner.is_none() && alias.is_some_and(|a| self.take(W(a)));
        if !factory {
            self.require(W("int"))?;
        }
        self.require(P(b'{'))?;
        let write = if owner.is_some() && self.take(W("set")) {
            let field = self.field(&s)?;
            self.require(Token::Assign)?;
            let value = self.term(&s, 0, 0)?;
            self.require(P(b';'))?;
            Some((field, value))
        } else {
            None
        };
        self.require(W("return"))?;
        let arity = s.params.len();
        if factory {
            if s.callback.is_some() || !(1..=4).contains(&arity) {
                return Err(Error::Unsupported);
            }
            self.require(P(b'|'))?;
            let input = self.ident()?;
            if s.params.contains(&input) || input == name || Some(input) == alias {
                return Err(Error::DuplicateBinding);
            }
            s.params.push(input);
            self.sequence([P(b'|'), Token::ThinArrow])?;
        }
        let body = self.term(&s, 0, 0)?;
        self.sequence([P(b';'), P(b'}')])?;
        Ok(Def {
            name,
            owner,
            public,
            arity,
            factory,
            forward: s.callback.is_some(),
            write,
            body,
        })
    }
}

#[derive(Clone)]
struct Plan {
    def: usize,
    receiver: Option<usize>,
    args: Vec<Option<Slot>>,
    then: Vec<usize>,
    curry: bool,
}
impl Plan {
    fn open(&self) -> usize {
        self.args.iter().filter(|a| a.is_none()).count()
    }
}
struct Object<'a> {
    class: &'a str,
    mutable: bool,
    fields: Vec<Slot>,
}
struct Lower<'a> {
    defs: Vec<Def<'a>>,
    classes: Map<&'a str, Vec<i64>>,
    objects: Vec<Object<'a>>,
    receivers: Map<&'a str, usize>,
    refs: Map<&'a str, Plan>,
    values: Map<&'a str, Slot>,
    out: HirProgram,
}
fn scalar(kind: HirKind) -> HirExpr {
    HirExpr {
        ty: ScalarType::I64,
        kind,
    }
}
fn read(slot: Slot) -> HirExpr {
    scalar(HirKind::Runtime {
        binding: slot,
        slot,
    })
}
impl<'a> Lower<'a> {
    fn emit(&mut self, kind: HirKind) -> R<Slot> {
        let slot = self.out.runtime.len();
        if slot >= MAX_TOKENS {
            return Err(Error::Limit);
        }
        self.out.runtime.push(scalar(kind));
        self.out.bindings.push(ConstBinding {
            name: format!("$slot{slot}"),
            ty: ScalarType::I64,
            value: BindingValue::Runtime(slot),
        });
        Ok(slot)
    }
    fn binary(&mut self, op: Op, a: Slot, b: Slot) -> R<Slot> {
        self.emit(HirKind::Checked(op, Box::new(read(a)), Box::new(read(b))))
    }
    fn eval(&mut self, t: &Term, args: &[Slot], obj: Option<usize>, cb: Option<&Plan>) -> R<Slot> {
        match t {
            Term::Num(n) => self.emit(HirKind::Literal(*n)),
            Term::Arg(i) => args.get(*i).copied().ok_or(Error::Syntax),
            Term::Field(i) => Ok(self.objects[obj.ok_or(Error::Syntax)?].fields[*i]),
            Term::Apply(input) => {
                let x = self.eval(input, args, obj, cb)?;
                self.apply(cb.ok_or(Error::Syntax)?, vec![x], None)
            }
            Term::Bin(op, l, r) => {
                let a = self.eval(l, args, obj, cb)?;
                let b = self.eval(r, args, obj, cb)?;
                self.binary(*op, a, b)
            }
        }
    }
    fn apply(&mut self, plan: &Plan, inputs: Vec<Slot>, cb: Option<&Plan>) -> R<Slot> {
        if inputs.len() != plan.open() || plan.curry {
            return Err(Error::Syntax);
        }
        let mut it = inputs.into_iter();
        let mut args = plan
            .args
            .iter()
            .map(|x| x.or_else(|| it.next()).ok_or(Error::Syntax))
            .collect::<R<Vec<_>>>()?;
        let mut result = None;
        for &id in std::iter::once(&plan.def).chain(&plan.then) {
            let def = self.defs[id].clone();
            if def.forward != cb.is_some() {
                return Err(Error::Unsupported);
            }
            if let Some((field, t)) = &def.write {
                let obj = plan.receiver.ok_or(Error::Syntax)?;
                let v = self.eval(t, &args, Some(obj), None)?;
                self.objects[obj].fields[*field] = v;
            }
            let x = self.eval(&def.body, &args, plan.receiver, cb)?;
            result = Some(x);
            args = vec![x];
        }
        result.ok_or(Error::Syntax)
    }
    fn target(&self, p: &mut Parser<'a>, unary: bool) -> R<Plan> {
        let n = p.ident()?;
        if let Some(plan) = self.refs.get(n) {
            if unary && (plan.open() != 1 || plan.curry) {
                return Err(Error::Syntax);
            }
            return Ok(plan.clone());
        }
        let receiver = self.receivers.get(n).copied();
        let method = if receiver.is_some() {
            p.require(P(b'.'))?;
            p.ident()?
        } else {
            n
        };
        let owner = receiver.map(|i| self.objects[i].class);
        let mut choices = self.defs.iter().enumerate().filter(|(_, f)| {
            f.name == method
                && f.owner == owner
                && f.public
                && (!unary || f.arity == 1 && !f.factory && !f.forward)
        });
        let (def, f) = choices.next().ok_or(Error::UnknownName)?;
        if choices.next().is_some() {
            return Err(Error::Unsupported);
        }
        if let Some(i) = receiver {
            let writes = f.write.is_some();
            if writes && !self.objects[i].mutable {
                return Err(Error::Unsupported);
            }
            // Closed straight-line locals only. Retain the loan through
            // every future use, including use of a derived alias.
            for (&alias, r) in &self.refs {
                if r.receiver == Some(i)
                    && (writes || self.defs[r.def].write.is_some())
                    && p.tokens[p.at..].contains(&W(alias))
                {
                    return Err(Error::Unsupported);
                }
            }
        }
        Ok(Plan {
            def,
            receiver,
            args: vec![None; f.arity],
            then: vec![],
            curry: false,
        })
    }
    fn expr(&mut self, p: &mut Parser<'a>, min: u8, d: usize, scoped: bool) -> R<Slot> {
        if d > MAX_DEPTH {
            return Err(Error::Limit);
        }
        let mut x = if p.take(P(b'(')) {
            let start = p.at;
            if let Some(plan) = self.target(p, false).ok().filter(|_| p.take(S("ref"))) {
                p.require(P(b')'))?;
                self.call(p, &plan, d + 1, false)?
            } else {
                p.at = start;
                let v = self.expr(p, 0, d + 1, true)?;
                p.require(P(b')'))?;
                v
            }
        } else if p.take(W("Integer")) {
            p.sequence([P(b'.'), W("div_trunc"), P(b'(')])?;
            let a = self.expr(p, 0, d + 1, true)?;
            p.require(P(b','))?;
            let b = self.expr(p, 0, d + 1, true)?;
            p.require(P(b')'))?;
            self.binary(Op::Div, a, b)?
        } else if let Some(W(n)) = p.tokens.get(p.at) {
            if let Some(&slot) = self.values.get(n) {
                p.at += 1;
                slot
            } else {
                let plan = self.target(p, false)?;
                if p.take(S("arity!")) {
                    if self.defs[plan.def].forward || self.factory(&plan) || plan.curry {
                        return Err(Error::Unsupported);
                    }
                    self.emit(HirKind::Literal(plan.open() as i64))?
                } else {
                    self.call(p, &plan, d + 1, scoped)?
                }
            }
        } else {
            self.emit(HirKind::Literal(p.literal()?))?
        };
        while let Some((op, level)) = operator(p)? {
            if level < min {
                break;
            }
            p.at += 1;
            let y = self.expr(p, level + 1, d + 1, false)?;
            x = self.binary(op, x, y)?;
        }
        while min == 0 && scoped && p.take(Token::Pipe) {
            // A named stage with explicit arguments inserts the already
            // evaluated pipeline result before those arguments. A bare
            // stage retains the expected unary type for overload resolution.
            let explicit = p.tokens.get(p.at + 1) == Some(&P(b'('));
            let next = self.target(p, !explicit)?;
            let mut inputs = vec![x];
            if explicit {
                if self.factory(&next) || next.curry || self.defs[next.def].forward {
                    return Err(Error::Unsupported);
                }
                p.require(P(b'('))?;
                for i in 1..next.open() {
                    if i > 1 {
                        p.require(P(b','))?;
                    }
                    inputs.push(self.expr(p, 0, d + 1, false)?);
                }
                p.require(P(b')'))?;
            }
            x = self.apply(&next, inputs, None)?;
        }
        Ok(x)
    }
    fn factory(&self, r: &Plan) -> bool {
        let f = &self.defs[r.def];
        f.factory && r.args.len() == f.arity
    }
    fn call(&mut self, p: &mut Parser<'a>, plan: &Plan, d: usize, scoped: bool) -> R<Slot> {
        if self.factory(plan) || plan.curry {
            return Err(Error::Unsupported);
        }
        let forward = self.defs[plan.def].forward;
        let grouped = if !forward
            && plan.open() == 0
            && (p.take(S("call!")) || p.take(S("do!")) || p.take(P(b'!')))
        {
            false
        } else if scoped
            && !forward
            && plan.open() > 0
            && (p.take(S("call")) || p.take(S("do")) || p.take(Token::DotBang))
        {
            false
        } else {
            if plan.receiver.is_none() && p.take(P(b'.')) {
                p.require(W("call"))?;
            }
            p.require(P(b'('))?;
            true
        };
        let cb = if forward {
            let r = self.target(p, true)?;
            p.take(S("ref"));
            if r.receiver
                .is_some_and(|i| !self.objects[i].fields.is_empty())
            {
                return Err(Error::Unsupported);
            }
            Some(r)
        } else {
            None
        };
        // No reentrant access to a borrowed object during argument evaluation.
        let start = p.at;
        let mut args = vec![];
        for i in 0..plan.open() {
            if i > 0 || forward {
                p.require(P(b','))?;
            }
            args.push(self.expr(p, 0, d, false)?);
        }
        if grouped {
            p.require(P(b')'))?;
        }
        if let Some(i) = plan.receiver {
            for token in &p.tokens[start..p.at] {
                if let W(n) = token {
                    if self.receivers.get(n) == Some(&i)
                        || self.refs.get(n).is_some_and(|r| r.receiver == Some(i))
                    {
                        return Err(Error::Unsupported);
                    }
                }
            }
        }
        self.apply(plan, args, cb.as_ref())
    }
    fn bind(&mut self, p: &mut Parser<'a>, name: &'a str, mutable: bool) -> R<()> {
        if p.take(W("new")) {
            let class = p.ident()?;
            p.sequence([P(b'('), P(b')')])?;
            let init = self.classes.get(class).ok_or(Error::UnknownName)?.clone();
            let fields = init
                .into_iter()
                .map(|v| self.emit(HirKind::Literal(v)))
                .collect::<R<_>>()?;
            self.receivers.insert(name, self.objects.len());
            self.objects.push(Object {
                class,
                mutable,
                fields,
            });
            return Ok(());
        }
        if mutable {
            return Err(Error::Unsupported);
        }
        let start = p.at;
        if let Ok(mut r) = self.target(p, false) {
            if self.defs[r.def].forward {
                p.at = start;
            } else if self.factory(&r) {
                p.require(P(b'('))?;
                for (i, x) in r.args.iter_mut().enumerate() {
                    if i > 0 {
                        p.require(P(b','))?;
                    }
                    *x = Some(self.expr(p, 0, 0, false)?);
                }
                p.require(P(b')'))?;
                r.args.push(None);
                self.refs.insert(name, r);
                return Ok(());
            } else if p.take(S("signature!")) && !r.curry {
                // Opaque, unused metadata only. It cannot enter integer HIR.
                return Ok(());
            } else {
                if p.take(S("ref")) {
                    // Copy plan identity, including the original receiver.
                } else if r.curry && p.take(P(b'(')) {
                    r.args[0] = Some(self.expr(p, 0, 0, false)?);
                    p.require(P(b')'))?;
                    r.curry = false;
                } else if !r.curry
                    && r.receiver.is_none()
                    && r.open() == 2
                    && r.args.len() == 2
                    && p.take(S("curry!"))
                {
                    r.curry = true;
                } else if !r.curry && r.receiver.is_none() && p.take(S("partial")) {
                    let before = r.open();
                    for (i, x) in r.args.iter_mut().filter(|x| x.is_none()).enumerate() {
                        if i > 0 {
                            p.require(P(b','))?;
                        }
                        if !p.take(P(b'$')) {
                            *x = Some(self.expr(p, 0, 0, false)?);
                        }
                    }
                    if r.open() == 0 || r.open() == before {
                        return Err(Error::Syntax);
                    }
                } else if r.open() == 1
                    && !r.curry
                    && r.receiver.is_none()
                    && (p.take(S("compose")) || p.take(S("and_then")))
                {
                    let compose = p.tokens[p.at - 1] == S("compose");
                    let mut other = self.target(p, true)?;
                    if compose {
                        std::mem::swap(&mut other, &mut r);
                    }
                    if other.receiver.is_some()
                        || r.receiver.is_some()
                        || other.args.len() != 1
                        || r.then.len() + other.then.len() >= MAX_DEPTH
                    {
                        return Err(Error::Unsupported);
                    }
                    r.then.push(other.def);
                    r.then.extend(other.then);
                } else {
                    p.at = start;
                    let x = self.expr(p, 0, 0, true)?;
                    self.values.insert(name, x);
                    return Ok(());
                }
                self.refs.insert(name, r);
                return Ok(());
            }
        }
        p.at = start;
        let x = self.expr(p, 0, 0, true)?;
        self.values.insert(name, x);
        Ok(())
    }
    fn add(&mut self, f: Def<'a>) -> R<()> {
        if self.defs.iter().any(|g| {
            g.owner == f.owner
                && g.name == f.name
                && g.arity + usize::from(g.forward) == f.arity + usize::from(f.forward)
        }) {
            return Err(Error::DuplicateBinding);
        }
        self.defs.push(f);
        Ok(())
    }
}
fn empty<'a>() -> Lower<'a> {
    Lower {
        defs: vec![],
        classes: Map::new(),
        objects: vec![],
        receivers: Map::new(),
        refs: Map::new(),
        values: Map::new(),
        out: HirProgram {
            bindings: vec![],
            runtime: vec![],
            result: scalar(HirKind::Literal(0)),
            param_count: 0,
        },
    }
}

pub(super) fn lower(mut p: Parser<'_>) -> R<HirProgram> {
    if p.tokens.contains(&P(b'@')) {
        return forwarding::lower(p);
    }
    let alias = if p.take(W("type")) {
        let a = p.ident()?;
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
        Some(a)
    } else {
        None
    };
    let mut l = empty();
    let mut used: Vec<_> = alias.into_iter().collect();
    loop {
        if p.take(W("fnc")) {
            let f = p.definition(alias, None, vec![], true)?;
            if Some(f.name) == alias || l.classes.contains_key(f.name) {
                return Err(Error::DuplicateBinding);
            }
            used.push(f.name);
            l.add(f)?;
        } else if p.take(W("define")) {
            p.require(W("class"))?;
            let class = p.ident()?;
            if used.contains(&class) {
                return Err(Error::DuplicateBinding);
            }
            used.push(class);
            p.require(W("as"))?;
            let mut fields = vec![];
            let mut init = vec![];
            while p.take(W("private")) {
                p.sequence([W("let"), W("int")])?;
                let n = p.ident()?;
                if fields.contains(&n) {
                    return Err(Error::DuplicateBinding);
                }
                fields.push(n);
                p.require(P(b'='))?;
                init.push(p.literal()?);
                p.require(P(b';'))?;
            }
            l.classes.insert(class, init);
            while !p.take(W("end")) {
                let public = p.take(W("pub"));
                p.take(W("mtd"));
                l.add(p.definition(alias, Some(class), fields.clone(), public)?)?;
            }
        } else {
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
    while p.take(W("const")) || p.take(W("val")) {
        let mutable = p.tokens[p.at - 1] == W("val") || p.take(W("mut"));
        let name = p.ident()?;
        if used.contains(&name) {
            return Err(Error::DuplicateBinding);
        }
        used.push(name);
        p.require(P(b'='))?;
        l.bind(&mut p, name, mutable)?;
        p.require(P(b';'))?;
    }
    p.require(W("return"))?;
    let result = l.expr(&mut p, 0, 0, true)?;
    l.out.result = read(result);
    p.sequence([P(b';'), P(b'}')])?;
    if p.at != p.tokens.len() {
        return Err(Error::Syntax);
    }
    Ok(l.out)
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

    #[test]
    fn forwarding_is_lexical_and_eager() {
        let src = "type Unary = (int). => int;
        fnc diff(int x,int y):int{return x-y;}
        fnc use_twice(f:Unary,x:int):int{return f(f(x))+f(x);}
        pub fnc main():int{const x=4;const op=diff::partial ::,x;return use_twice(op::ref,diff(22,2));}";
        assert_eq!(run(src), 28);
        assert!(parse(&src.replace("op::ref", "diff::ref")).is_err());
        assert!(parse(&src.replace("f(f(x))", "f(f(z))")).is_err());
        let unused = src
            .replace("f(f(x))+f(x)", "3")
            .replace("diff(22,2)", "Integer.div_trunc(1,0)");
        assert_eq!(
            evaluate(&parse(&unused).unwrap()),
            Err(Error::DivisionByZero)
        );
    }
    #[test]
    fn method_aliases_share_one_receiver_until_last_use() {
        let src = "define class A as private let int n = 3;
        pub bump(int x):int{ set self.n <- self.n + x; return self.n; }
        pub read():int{return self.n;} end
        pub fnc main():int{val a=new A();const f=a.bump::ref;const g=f::ref;
        const x=f(2);const y=g(6);return x+a.read();}";
        assert_eq!(run(src), 16);
        for bad in [
            src.replace("val a", "const a"),
            src.replace("pub bump", "bump"),
            src.replace("const y", "const early=a.read();const y"),
            src.replace("self.n +", "self.absent +"),
        ] {
            assert!(parse(&bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn stages_preserve_order_and_grouping() {
        let src = "fnc inc(int x):int{return x+1;}fnc dbl(int x):int{return 2*x;}
        pub fnc main():int{const h=inc::compose dbl;return (inc::do 4) |> h;}";
        assert_eq!(run(src), 11);
        assert_eq!(run(&src.replace("compose", "and_then")), 12);
        assert!(parse(&src.replace("(inc::do 4)", "inc::do inc::call 3")).is_err());
    }

    #[test]
    fn pipeline_input_precedes_explicit_operands() {
        let src = format!("{HEAD}return f::do 26, 5 |> sub(4);}}");
        assert_eq!(run(&src), 17);
        assert_eq!(run(&src.replace("sub(4)", "f(sub(6,2))")), 17);
        for bad in ["sub", "sub()", "sub(1,2)", "sub(4,)"] {
            assert!(compile(&src.replace("sub(4)", bad)).is_err());
        }
        let trap = src
            .replace("26, 5", "Integer.div_trunc(1,0), 5")
            .replace("sub(4)", "sub(9223372036854775807+1)");
        assert_eq!(evaluate(&parse(&trap).unwrap()), Err(Error::DivisionByZero));
    }
}
