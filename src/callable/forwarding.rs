//! Closed unary callbacks with private tail forwarding. Resolve and verify
//! contracts by parameter position before selecting a literal entry path.
use super::*;
use Error::Callback;
const PROFILE: Error = Callback("PROFILE");
struct Path {
    input: Option<i64>,
    calls: Vec<usize>,
}
enum Body<'a> {
    Tail(&'a str),
    Return(Path),
    Branch {
        less_than: Option<i64>,
        early: Path,
        last: Path,
    },
}
struct Contract<'a> {
    ranges: Vec<(u64, u64)>,
    order: Vec<(usize, usize)>,
    joint: Vec<usize>,
    body: Body<'a>,
}
impl Contract<'_> {
    fn edge(&self, to: &Self) -> R<()> {
        if self.ranges.len() != to.ranges.len() {
            return Err(PROFILE);
        }
        for ((lo, hi), (a, b)) in self.ranges.iter().zip(&to.ranges) {
            if a < lo || b > hi {
                return Err(Callback("ANNOTATION"));
            }
        }
        if !self.order.iter().all(|e| to.order.contains(e)) {
            return Err(Callback("ORDER"));
        }
        if !self.joint.is_empty() && self.joint != to.joint {
            return Err(PROFILE);
        }
        Ok(())
    }
    fn verify(&self, calls: &[usize]) -> R<()> {
        let mut counts = vec![0; self.ranges.len()];
        for &i in calls {
            if self.order.iter().any(|&(a, b)| b == i && counts[a] == 0) {
                return Err(Callback("ORDER"));
            }
            counts[i] += 1;
            if counts[i] > self.ranges[i].1 {
                return Err(Callback("MAX"));
            }
        }
        if !self.joint.is_empty() && self.joint.iter().map(|&i| counts[i]).sum::<u64>() != 1 {
            return Err(Callback("GROUP"));
        }
        if self
            .ranges
            .iter()
            .enumerate()
            .any(|(i, &(lo, _))| counts[i] < lo)
        {
            return Err(Callback("MIN"));
        }
        Ok(())
    }
}
impl<'a> Parser<'a> {
    fn callback_ref(&mut self) -> R<&'a str> {
        let n = self.ident()?;
        self.take(S("ref"));
        Ok(n)
    }
    fn natural(&mut self) -> R<i64> {
        if !matches!(self.tokens.get(self.at), Some(Token::Num(_))) {
            return Err(PROFILE);
        }
        self.literal()
    }
    fn path(&mut self, slots: &Map<&str, usize>, x: &'a str, iter: Option<&'a str>) -> R<Path> {
        let mut calls = Vec::new();
        while let Some(W(n)) = self.tokens.get(self.at) {
            let Some(&slot) = slots.get(n) else { break };
            self.at += 1;
            self.require(P(b'('))?;
            calls.push(slot);
            if calls.len() > MAX_DEPTH {
                return Err(Error::Limit);
            }
        }
        let input = if self.take(W(x)) {
            None
        } else if iter.is_some_and(|i| self.take(W(i))) {
            Some(0)
        } else {
            Some(self.natural()?)
        };
        for _ in &calls {
            self.require(P(b')'))?;
        }
        self.require(P(b';'))?;
        calls.reverse();
        Ok(Path { input, calls })
    }
    // Keep the unbounded sentinel distinct from a finite u32::MAX even
    // when the compiler host has 32-bit pointers.
    fn callback_bound(&mut self) -> R<u64> {
        match self.tokens.get(self.at) {
            Some(Token::Num(s)) => {
                self.at += 1;
                Ok(u64::from(s.parse::<u32>().map_err(|_| PROFILE)?))
            }
            _ => Err(PROFILE),
        }
    }
    fn callback_range(&mut self) -> R<(u64, u64)> {
        let tag = self.ident()?;
        let range = match tag {
            "never" => (0, 0),
            "optional" => (0, 1),
            "once" => (1, 1),
            "some" => (1, u64::MAX),
            "many" => (0, u64::MAX),
            "exactly" | "between" | "at_least" | "at_most" => {
                self.require(P(b'('))?;
                let n = self.callback_bound()?;
                let pair = match tag {
                    "at_least" => (n, u64::MAX),
                    "at_most" => (0, n),
                    "between" => {
                        self.require(P(b','))?;
                        (n, self.callback_bound()?)
                    }
                    _ if n > 0 => (n, n),
                    _ => return Err(PROFILE),
                };
                self.require(P(b')'))?;
                pair
            }
            _ => return Err(PROFILE),
        };
        if range.0 > range.1 {
            return Err(PROFILE);
        }
        Ok(range)
    }
    fn contract(&mut self, group: Vec<&'a str>) -> R<Contract<'a>> {
        let mut names = Vec::new();
        let mut ranges = Vec::new();
        let mut edges = Vec::new();
        while self.take(P(b'@')) {
            if names.len() >= 8 {
                return Err(PROFILE);
            }
            ranges.push(self.callback_range().map_err(|_| Callback("ANNOTATION"))?);
            while self.take(P(b'@')) {
                let after = match self.ident()? {
                    "after" => true,
                    "before" => false,
                    _ => return Err(Callback("ANNOTATION")),
                };
                self.require(P(b'('))?;
                edges.push((names.len(), self.ident()?, after));
                self.require(P(b')'))?;
            }
            self.sequence([W("Fnc"), P(b'<'), W("int"), P(b','), W("int"), P(b'>')])?;
            let n = self.ident()?;
            if names.contains(&n) {
                return Err(PROFILE);
            }
            names.push(n);
            self.require(P(b','))?;
        }
        self.require(W("int"))?;
        let x = self.ident()?;
        if names.is_empty() || names.contains(&x) {
            return Err(PROFILE);
        }
        self.sequence([P(b')'), P(b':'), W("int"), P(b'{')])?;
        let mut order = Vec::new();
        for (i, n, after) in edges {
            let j = index(&names, n).map_err(|_| Callback("ORDER"))?;
            if i == j {
                return Err(Callback("ORDER"));
            }
            order.push(if after { (j, i) } else { (i, j) });
        }
        let mut joint = Vec::new();
        for n in group {
            let j = index(&names, n).map_err(|_| PROFILE)?;
            if joint.contains(&j) {
                return Err(PROFILE);
            }
            joint.push(j);
        }
        if joint.len() == 1 {
            return Err(PROFILE);
        }
        joint.sort_unstable();
        let mut slots: Map<_, _> = names
            .iter()
            .copied()
            .enumerate()
            .map(|(i, n)| (n, i))
            .collect();
        if let [W("return"), W(next), P(b'('), ..] = &self.tokens[self.at..] {
            let next = *next;
            if !names.contains(&next) {
                self.at += 3;
                for n in names {
                    if self.callback_ref()? != n {
                        return Err(PROFILE);
                    }
                    self.require(P(b','))?;
                }
                self.sequence([W(x), P(b')'), P(b';'), P(b'}')])?;
                return Ok(Contract {
                    ranges,
                    order,
                    joint,
                    body: Body::Tail(next),
                });
            }
        }
        while self.take(W("val")) {
            let alias = self.ident()?;
            self.require(P(b'='))?;
            let i = *slots.get(self.callback_ref()?).ok_or(PROFILE)?;
            if alias == x || slots.insert(alias, i).is_some() {
                return Err(PROFILE);
            }
            self.require(P(b';'))?;
        }
        let mut repeat = false;
        let branch = if self.take(W("if")) {
            self.sequence([W(x), P(b'<')])?;
            let limit = self.natural()?;
            self.sequence([P(b'{'), W("return")])?;
            let early = self.path(&slots, x, None)?;
            self.require(P(b'}'))?;
            Some((Some(limit), early))
        } else if self.take(W("for")) {
            // Positive guard means the first iteration always returns.
            // A fall-through body instead feeds its counts into the exit.
            self.sequence([P(b'('), W("let")])?;
            let i = self.ident()?;
            if slots.contains_key(i) || i == x {
                return Err(PROFILE);
            }
            self.sequence([
                P(b'='),
                Token::Num("0"),
                P(b';'),
                W(i),
                P(b'<'),
                W(x),
                P(b';'),
                W(i),
                P(b'+'),
                P(b'+'),
                P(b')'),
                P(b'{'),
                W("if"),
                W(i),
                P(b'<'),
            ])?;
            if self.natural()? == 0 {
                return Err(PROFILE);
            }
            self.require(P(b'{'))?;
            if self.take(W("val")) {
                self.ident()?;
                self.require(P(b'='))?;
                repeat = true;
            } else {
                self.require(W("return"))?;
            }
            let early = self.path(&slots, x, Some(i))?;
            self.sequence([P(b'}'), P(b'}')])?;
            Some((None, early))
        } else {
            None
        };
        self.require(W("return"))?;
        let last = self.path(&slots, x, None)?;
        self.require(P(b'}'))?;
        let mut c = Contract {
            ranges,
            order,
            joint,
            body: Body::Return(last),
        };
        if let Body::Return(last) = &c.body {
            if let Some((_, early)) = &branch {
                if repeat {
                    c.verify(&[early.calls.as_slice(), last.calls.as_slice()].concat())?;
                    return Err(PROFILE);
                }
                c.verify(&early.calls)?;
            }
            c.verify(&last.calls)?;
        }
        if let Some((less_than, early)) = branch {
            let Body::Return(last) = c.body else {
                return Err(PROFILE);
            };
            c.body = Body::Branch {
                less_than,
                early,
                last,
            };
        }
        Ok(c)
    }
}

pub(super) fn lower(mut p: Parser<'_>) -> R<HirProgram> {
    let mut l = empty();
    let mut funcs = Map::new();
    let mut used = Vec::new();
    while !p.take(W("pub")) {
        let mut group = Vec::new();
        if p.take(P(b'@')) {
            p.sequence([W("exactly_one_of"), P(b'(')])?;
            loop {
                group.push(p.ident()?);
                if !p.take(P(b',')) {
                    break;
                }
            }
            p.require(P(b')'))?;
        }
        p.require(W("fnc"))?;
        let start = p.at;
        let n = p.ident()?;
        if used.contains(&n) {
            return Err(PROFILE);
        }
        used.push(n);
        p.require(P(b'('))?;
        if p.tokens.get(p.at) == Some(&P(b'@')) {
            if funcs.len() >= 8 {
                return Err(PROFILE);
            }
            funcs.insert(n, p.contract(group)?);
        } else {
            if !group.is_empty() {
                return Err(PROFILE);
            }
            p.at = start;
            let f = p.definition(None, None, vec![], true)?;
            if f.arity != 1 {
                return Err(PROFILE);
            }
            l.add(f)?;
        }
    }
    let mut terminal = None;
    for &n in funcs.keys() {
        let mut current = n;
        let mut seen = Vec::new();
        while let Body::Tail(next) = funcs[current].body {
            if seen.contains(&current) {
                return Err(PROFILE);
            }
            seen.push(current);
            funcs[current].edge(funcs.get(next).ok_or(PROFILE)?)?;
            current = next;
        }
        if terminal.replace(current).is_some_and(|t| t != current) {
            return Err(PROFILE);
        }
    }
    p.sequence([
        W("fnc"),
        W("main"),
        P(b'('),
        P(b')'),
        P(b':'),
        W("int"),
        P(b'{'),
        W("return"),
    ])?;
    let entry = funcs.get(p.ident()?).ok_or(PROFILE)?;
    p.require(P(b'('))?;
    let mut targets = Vec::new();
    for _ in &entry.ranges {
        let plan = l.target(&mut p, true)?;
        if targets.iter().any(|r: &Plan| r.def == plan.def) {
            return Err(PROFILE);
        }
        targets.push(plan);
        p.take(S("ref"));
        p.require(P(b','))?;
    }
    let input = p.natural()?;
    p.sequence([P(b')'), P(b';'), P(b'}')])?;
    if p.at != p.tokens.len() {
        return Err(PROFILE);
    }
    let path = match &funcs[terminal.ok_or(PROFILE)?].body {
        Body::Tail(_) => return Err(PROFILE),
        Body::Return(path) => path,
        Body::Branch {
            less_than,
            early,
            last,
        } => {
            if less_than.map_or(input > 0, |limit| input < limit) {
                early
            } else {
                last
            }
        }
    };
    let mut value = l.emit(HirKind::Literal(path.input.unwrap_or(input)))?;
    for &i in &path.calls {
        value = l.apply(&targets[i], vec![value], None)?;
    }
    l.out.result = read(value);
    Ok(l.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SRC: &str = "fnc pass_on(@optional Fnc<int,int> op, int v): int {return leaf(op,v);}
    fnc leaf(@once Fnc<int,int> work, int x): int {if x < 0 {return work(3);} return work(x);}
    fnc decrease(int a): int {return a-6;}
    pub fnc main(): int {return pass_on(decrease::ref,17);}";
    #[test]
    fn numeric_bounds_are_not_host_sized() {
        let src = SRC
            .replace("@optional", "@between(0,4294967295)")
            .replace("@once", "@exactly(1)");
        assert_eq!(evaluate(&parse(&src).unwrap()), Ok(11));
        for bad in [
            "@at_least(1)",
            "@exactly(0)",
            "@at_most(4294967296)",
            "@between(2,1)",
        ] {
            assert_eq!(
                compile(&src.replace("@exactly(1)", bad)).unwrap_err(),
                Callback("ANNOTATION")
            );
        }
    }
    #[test]
    fn check_all_paths_before_specialization() {
        assert_eq!(evaluate(&parse(SRC).unwrap()), Ok(11));
        for (from, to, why) in [
            ("work(3)", "3", "MIN"),
            ("work(3)", "work(work(3))", "MAX"),
            ("@once", "@many", "ANNOTATION"),
            ("leaf(op,v)", "pass_on(op,v)", "PROFILE"),
        ] {
            let s = SRC.replace(from, to);
            assert_eq!(compile(&s).unwrap_err(), Callback(why));
            assert_eq!(compile_optimized(&s).unwrap_err(), Callback(why));
        }
    }
}
