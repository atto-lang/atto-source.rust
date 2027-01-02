//! Bounded forward-only CFG admission, including two-edge typed phi nodes.
//! No loops; native lowering is limited to bounded scalar DAGs.
use super::{emit_checked, patch_forward32, Error, Expr, Op, Order, Predicate, Ssa, MAX_TOKENS};
const MAX_BLOCKS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ty {
    I64,
    Bool,
}
#[derive(Clone, Copy, Debug)]
enum Value {
    Int,
    #[cfg_attr(not(test), allow(dead_code))]
    Bool,
    Checked(usize, usize),
    Literal(i64),
    Boolean(bool),
    Arithmetic(Op, usize, usize),
    Compare(Order, usize, usize),
    Phi {
        ty: Ty,
        edges: [(usize, usize); 2],
    },
}
#[derive(Clone, Copy, Debug)]
struct Def {
    id: usize,
    value: Value,
}
#[derive(Clone, Copy, Debug)]
enum Term {
    Return(usize),
    Jump(usize),
    Branch {
        condition: usize,
        yes: usize,
        no: usize,
    },
}
struct Block {
    defs: Vec<Def>,
    term: Term,
}
#[derive(Clone, Copy)]
struct Site {
    block: usize,
    position: usize,
    ty: Ty,
}

// Strict forward edges give a topological order; each reachable block's
// dominators are the intersection of its predecessors plus itself.
fn verify(blocks: &[Block]) -> Result<(), Error> {
    if blocks.is_empty() {
        return Err(Error::Syntax);
    }
    if blocks.len() > MAX_BLOCKS {
        return Err(Error::Limit);
    }
    let mut incoming = vec![Vec::<usize>::new(); blocks.len()];
    for (i, b) in blocks.iter().enumerate() {
        let mut edge = |target: usize| -> Result<(), Error> {
            if target <= i || target >= blocks.len() {
                return Err(Error::Syntax);
            }
            incoming[target].push(i);
            Ok(())
        };
        match b.term {
            Term::Return(_) => {}
            Term::Jump(target) => edge(target)?,
            Term::Branch { yes, no, .. } => {
                if yes == no {
                    return Err(Error::Syntax);
                }
                edge(yes)?;
                edge(no)?;
            }
        }
    }
    let mut dom = vec![0u64; blocks.len()];
    dom[0] = 1;
    for i in 1..blocks.len() {
        if incoming[i].is_empty() {
            return Err(Error::Syntax);
        }
        let mut common = u64::MAX;
        for &p in &incoming[i] {
            common &= dom[p];
        }
        dom[i] = common | (1u64 << i);
    }
    let mut sites = [None::<Site>; MAX_TOKENS];
    let mut count = 0usize;
    for (block, b) in blocks.iter().enumerate() {
        let check = |sites: &[Option<Site>],
                     id: usize,
                     position: usize,
                     expected: Ty|
         -> Result<(), Error> {
            let s = sites.get(id).and_then(|s| *s).ok_or(Error::Syntax)?;
            if s.ty != expected {
                return Err(Error::Syntax);
            }
            if s.block == block {
                if s.position >= position {
                    return Err(Error::Syntax);
                }
            } else if dom[block] & (1u64 << s.block) == 0 {
                return Err(Error::Syntax);
            }
            Ok(())
        };
        let mut ordinary_seen = false;
        for (position, d) in b.defs.iter().enumerate() {
            if count >= MAX_TOKENS || d.id >= MAX_TOKENS {
                return Err(Error::Limit);
            }
            if sites[d.id].is_some() {
                return Err(Error::Syntax);
            }
            if !matches!(d.value, Value::Phi { .. }) {
                ordinary_seen = true;
            }
            let ty = match d.value {
                Value::Phi { ty, edges } => {
                    if ordinary_seen || incoming[block].len() != 2 {
                        return Err(Error::Syntax);
                    }
                    let [(a, x), (b, y)] = edges;
                    let p = incoming[block][0];
                    let q = incoming[block][1];
                    if !((a == p && b == q) || (a == q && b == p)) {
                        return Err(Error::Syntax);
                    }
                    for (pred, id) in [(a, x), (b, y)] {
                        let site = sites.get(id).and_then(|s| *s).ok_or(Error::Syntax)?;
                        if site.ty != ty || dom[pred] & (1u64 << site.block) == 0 {
                            return Err(Error::Syntax);
                        }
                    }
                    ty
                }
                Value::Int | Value::Literal(_) => Ty::I64,
                Value::Bool | Value::Boolean(_) => Ty::Bool,
                Value::Checked(a, b) | Value::Arithmetic(_, a, b) | Value::Compare(_, a, b) => {
                    check(&sites, a, position, Ty::I64)?;
                    check(&sites, b, position, Ty::I64)?;
                    if matches!(d.value, Value::Compare(..)) {
                        Ty::Bool
                    } else {
                        Ty::I64
                    }
                }
            };
            sites[d.id] = Some(Site {
                block,
                position,
                ty,
            });
            count += 1;
        }
        match b.term {
            Term::Return(id) => check(&sites, id, b.defs.len(), Ty::I64)?,
            Term::Branch { condition, .. } => check(&sites, condition, b.defs.len(), Ty::Bool)?,
            Term::Jump(_) => {}
        }
    }
    Ok(())
}

pub(super) fn validate_scalar(ssa: &[Ssa], result: usize) -> Result<(), Error> {
    if ssa.len() > MAX_TOKENS {
        return Err(Error::Limit);
    }
    let mut defs = Vec::with_capacity(ssa.len());
    for (id, inst) in ssa.iter().enumerate() {
        let value = match *inst {
            Ssa::Const(_) => Value::Int,
            Ssa::Binary { lhs, rhs, .. } => Value::Checked(lhs, rhs),
            // Suspension is not a scalar value; state-machine lowering is
            // required before any CFG form can represent it.
            Ssa::Suspend { .. } => return Err(Error::Unsupported),
        };
        defs.push(Def { id, value });
    }
    verify(&[Block {
        defs,
        term: Term::Return(result),
    }])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(id: usize, value: Value) -> Def {
        Def { id, value }
    }
    fn diamond(use_id: usize) -> Vec<Block> {
        vec![
            Block {
                defs: vec![d(0, Value::Int), d(1, Value::Bool)],
                term: Term::Branch {
                    condition: 1,
                    yes: 1,
                    no: 2,
                },
            },
            Block {
                defs: vec![d(2, Value::Int)],
                term: Term::Jump(3),
            },
            Block {
                defs: vec![d(3, Value::Int)],
                term: Term::Jump(3),
            },
            Block {
                defs: vec![d(4, Value::Checked(use_id, 0))],
                term: Term::Return(4),
            },
        ]
    }
    #[test]
    fn diamond_rejects_non_dominating_uses_and_wrong_types() {
        for id in 0..=5 {
            assert_eq!(verify(&diamond(id)).is_ok(), id == 0);
        }
    }
    #[test]
    fn structural_and_type_controls() {
        let mut b = diamond(0);
        b[1].term = Term::Jump(0);
        assert!(verify(&b).is_err());
        b[1].term = Term::Jump(4);
        assert!(verify(&b).is_err());
        b[1].term = Term::Jump(3);
        b[0].term = Term::Jump(1);
        assert!(verify(&b).is_err());
        b[0].term = Term::Branch {
            condition: 0,
            yes: 1,
            no: 2,
        };
        assert!(verify(&b).is_err());
        b[0].term = Term::Branch {
            condition: 1,
            yes: 1,
            no: 1,
        };
        assert!(verify(&b).is_err());
        b[0].term = Term::Branch {
            condition: 1,
            yes: 1,
            no: 2,
        };
        b[2].defs[0].id = 2;
        assert!(verify(&b).is_err());
        b[2].defs[0].id = 3;
        b[0].defs[1].value = Value::Compare(Order::Equal, 0, 0);
        assert!(verify(&b).is_ok());
        b[0].defs[0].value = Value::Checked(0, 0);
        assert!(verify(&b).is_err());
    }
    #[test]
    fn limits_and_empty_graph() {
        assert!(verify(&[]).is_err());
        assert!(verify(
            &(0..65)
                .map(|_| Block {
                    defs: vec![],
                    term: Term::Return(0)
                })
                .collect::<Vec<_>>()
        )
        .is_err());
        assert!(verify(&[Block {
            defs: vec![d(MAX_TOKENS, Value::Int)],
            term: Term::Return(0)
        }])
        .is_err());
    }
}

#[cfg(test)]
mod phi_tests {
    use super::*;
    fn d(id: usize, value: Value) -> Def {
        Def { id, value }
    }
    fn graph(edges: [(usize, usize); 2], ty: Ty) -> Vec<Block> {
        vec![
            Block {
                defs: vec![d(0, Value::Int), d(1, Value::Bool)],
                term: Term::Branch {
                    condition: 1,
                    yes: 1,
                    no: 2,
                },
            },
            Block {
                defs: vec![d(2, Value::Int)],
                term: Term::Jump(3),
            },
            Block {
                defs: vec![d(3, Value::Int)],
                term: Term::Jump(3),
            },
            Block {
                defs: vec![d(4, Value::Phi { ty, edges })],
                term: Term::Return(4),
            },
        ]
    }
    #[test]
    fn exhaustive_two_edge_join_admission() {
        let mut count = 0;
        for a in 0..=4 {
            for b in 0..=4 {
                for x in 0..=5 {
                    for y in 0..=5 {
                        let available =
                            |pred, id| id == 0 || (pred == 1 && id == 2) || (pred == 2 && id == 3);
                        let expected = ((a == 1 && b == 2) || (a == 2 && b == 1))
                            && available(a, x)
                            && available(b, y);
                        assert_eq!(verify(&graph([(a, x), (b, y)], Ty::I64)).is_ok(), expected);
                        count += 1;
                    }
                }
            }
        }
        assert_eq!(count, 900);
    }
    #[test]
    fn phi_prefix_and_type_controls() {
        assert!(verify(&graph([(1, 2), (2, 3)], Ty::I64)).is_ok());
        assert!(verify(&graph([(1, 3), (2, 2)], Ty::I64)).is_err());
        assert!(verify(&graph([(1, 1), (2, 3)], Ty::I64)).is_err());
        assert!(verify(&graph([(1, 2), (2, 3)], Ty::Bool)).is_err());
        let mut g = graph([(1, 2), (2, 3)], Ty::I64);
        g[3].defs.insert(0, d(5, Value::Int));
        assert!(verify(&g).is_err());
        let mut g = graph([(1, 2), (2, 3)], Ty::I64);
        g[1].term = Term::Return(2);
        assert!(verify(&g).is_err());
        let mut g = graph([(1, 2), (2, 3)], Ty::I64);
        g[3].defs.push(d(5, Value::Checked(4, 0)));
        g[3].term = Term::Return(5);
        assert!(verify(&g).is_ok());
    }
}

pub(super) fn contains_selection(e: &Expr) -> bool {
    match e {
        Expr::Select(..) => true,
        Expr::Binary(_, a, b) => contains_selection(a) || contains_selection(b),
        Expr::Block(xs, r) => xs.iter().any(contains_selection) || contains_selection(r),
        _ => false,
    }
}

// Builder creates forward-only blocks; joins are allocated after both arms.
struct Builder {
    blocks: Vec<Block>,
    current: usize,
    next: usize,
}
impl Builder {
    fn new() -> Self {
        Self {
            blocks: vec![Block {
                defs: vec![],
                term: Term::Return(usize::MAX),
            }],
            current: 0,
            next: 0,
        }
    }
    fn block(&mut self) -> Result<usize, Error> {
        if self.blocks.len() >= MAX_BLOCKS {
            return Err(Error::Limit);
        }
        let n = self.blocks.len();
        self.blocks.push(Block {
            defs: vec![],
            term: Term::Return(usize::MAX),
        });
        self.current = n;
        Ok(n)
    }
    fn def(&mut self, value: Value) -> Result<usize, Error> {
        if self.next >= MAX_TOKENS {
            return Err(Error::Limit);
        }
        let id = self.next;
        self.next += 1;
        self.blocks[self.current].defs.push(Def { id, value });
        Ok(id)
    }
    fn expr(&mut self, e: &Expr, locals: &[usize]) -> Result<usize, Error> {
        match e {
            Expr::Int(v) => self.def(Value::Literal(*v)),
            Expr::Local(i) => locals.get(*i).copied().ok_or(Error::UnknownName),
            Expr::Binary(op, a, b) => {
                let a = self.expr(a, locals)?;
                let b = self.expr(b, locals)?;
                self.def(Value::Arithmetic(*op, a, b))
            }
            Expr::Select(c, y, n) => {
                let condition = match c {
                    Predicate::Bool(v) => self.def(Value::Boolean(*v))?,
                    Predicate::Compare(order, a, b) => {
                        let a = self.expr(a, locals)?;
                        let b = self.expr(b, locals)?;
                        self.def(Value::Compare(*order, a, b))?
                    }
                };
                let origin = self.current;
                let yes = self.block()?;
                let y = self.expr(y, locals)?;
                let yend = self.current;
                let no = self.block()?;
                let n = self.expr(n, locals)?;
                let nend = self.current;
                let join = self.block()?;
                self.blocks[origin].term = Term::Branch { condition, yes, no };
                self.blocks[yend].term = Term::Jump(join);
                self.blocks[nend].term = Term::Jump(join);
                self.def(Value::Phi {
                    ty: Ty::I64,
                    edges: [(yend, y), (nend, n)],
                })
            }
            _ => Err(Error::Unsupported),
        }
    }
    fn program(mut self, e: &Expr) -> Result<Vec<Block>, Error> {
        let mut locals = Vec::new();
        let result = if let Expr::Block(xs, r) = e {
            for x in xs {
                let value = self.expr(x, &locals)?;
                locals.push(value);
            }
            self.expr(r, &locals)?
        } else {
            self.expr(e, &locals)?
        };
        self.blocks[self.current].term = Term::Return(result);
        Ok(self.blocks)
    }
}
fn slot(code: &mut Vec<u8>, id: usize, store: bool) -> Result<(), Error> {
    if id >= MAX_TOKENS {
        return Err(Error::Limit);
    }
    code.extend([0x48, if store { 0x89 } else { 0x8b }, 0x85]);
    code.extend(((id * 8) as u32).to_le_bytes());
    Ok(())
}
// All destinations are fresh global SSA IDs; edge sources dominate the
// predecessor. Thus sequential copies cannot clobber any source.
fn edge_copies(blocks: &[Block], from: usize, to: usize, code: &mut Vec<u8>) -> Result<(), Error> {
    for d in &blocks[to].defs {
        if let Value::Phi { edges, .. } = d.value {
            let (_, src) = edges
                .into_iter()
                .find(|(p, _)| *p == from)
                .ok_or(Error::Syntax)?;
            slot(code, src, false)?;
            slot(code, d.id, true)?;
        } else {
            break;
        }
    }
    Ok(())
}
// Decode the written rel32 independently and check the actual destination.
fn verify_rel32(code: &[u8], off: usize, target: usize) -> Result<(), Error> {
    let end = off.checked_add(4).ok_or(Error::Limit)?;
    let raw = code.get(off..end).ok_or(Error::Syntax)?;
    let delta = i32::from_le_bytes(raw.try_into().map_err(|_| Error::Syntax)?);
    let delta = usize::try_from(delta).map_err(|_| Error::Syntax)?;
    let actual = end.checked_add(delta).ok_or(Error::Limit)?;
    // All CFG block entries and exit have an explicit NOP boundary.
    if actual != target || code.get(actual) != Some(&0x90) {
        return Err(Error::Syntax);
    }
    Ok(())
}
fn jump(code: &mut Vec<u8>, fixups: &mut Vec<(usize, usize)>, target: usize) {
    code.push(0xe9);
    fixups.push((code.len(), target));
    code.extend([0; 4]);
}
pub(super) fn emit_program(
    e: &Expr,
    code: &mut Vec<u8>,
    faults: &mut Vec<usize>,
    zero: &mut Vec<usize>,
    shift: &mut Vec<usize>,
) -> Result<(), Error> {
    let blocks = Builder::new().program(e)?;
    verify(&blocks)?;
    // This emitter handles phi edges from Jump terminators only. The builder
    // always inserts those edges; reject any accidental critical edge.
    for b in &blocks {
        if let Term::Branch { yes, no, .. } = b.term {
            for t in [yes, no] {
                if matches!(
                    blocks[t].defs.first().map(|d| d.value),
                    Some(Value::Phi { .. })
                ) {
                    return Err(Error::Syntax);
                }
            }
        }
    }
    code.extend([0x48, 0x81, 0xec]);
    code.extend(((MAX_TOKENS * 8) as u32).to_le_bytes());
    code.extend([0x48, 0x89, 0xe5]);
    let mut offsets = Vec::new();
    let mut fixups = Vec::new();
    let mut returns = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        offsets.push(code.len());
        code.push(0x90); // distinct instruction boundary even for an empty block
        for d in &b.defs {
            match d.value {
                Value::Literal(v) => {
                    code.extend([0x48, 0xb8]);
                    code.extend(v.to_le_bytes());
                }
                Value::Boolean(v) => code.extend([0xb8, u8::from(v), 0, 0, 0]),
                Value::Arithmetic(op, a, b) => {
                    slot(code, a, false)?;
                    code.push(0x50);
                    slot(code, b, false)?;
                    code.push(0x50);
                    emit_checked(&op, code, faults, zero, shift)?;
                    code.push(0x58);
                }
                Value::Compare(order, a, b) => {
                    slot(code, a, false)?;
                    code.push(0x50);
                    slot(code, b, false)?;
                    // pop rcx; cmp rcx, rax; sete/setl/setg al; movzx eax, al
                    let set = match order {
                        Order::Equal => 0x94,
                        Order::Less => 0x9c,
                        Order::Greater => 0x9f,
                    };
                    code.extend([0x59, 0x48, 0x39, 0xc1, 0x0f, set, 0xc0, 0x0f, 0xb6, 0xc0]);
                }
                Value::Phi { .. } => continue, // already populated on incoming edge
                _ => return Err(Error::Syntax),
            }
            slot(code, d.id, true)?;
        }
        match b.term {
            Term::Return(id) => {
                slot(code, id, false)?;
                code.push(0xe9);
                returns.push(code.len());
                code.extend([0; 4]);
            }
            Term::Jump(to) => {
                edge_copies(&blocks, i, to, code)?;
                jump(code, &mut fixups, to);
            }
            Term::Branch { condition, yes, no } => {
                slot(code, condition, false)?;
                code.extend([0x48, 0x85, 0xc0, 0x0f, 0x84]);
                fixups.push((code.len(), no));
                code.extend([0; 4]);
                jump(code, &mut fixups, yes);
            }
        }
    }
    let exit = code.len();
    code.push(0x90);
    for &(off, to) in &fixups {
        patch_forward32(code, off, offsets[to])?;
    }
    for &off in &returns {
        patch_forward32(code, off, exit)?;
    }
    for (off, to) in fixups {
        verify_rel32(code, off, offsets[to])?;
    }
    for off in returns {
        verify_rel32(code, off, exit)?;
    }
    Ok(())
}
#[cfg(test)]
mod lowering_tests {
    use super::*;
    #[test]
    fn nested_selection_and_runtime_binding_build_verified_cfg() {
        for src in [
            "pub fnc main(): int { return 2+(if true then 40 else 1/0 fi); }",
            "pub fnc main(): int { val x=if false then 1/0 else 21 fi; return x+x; }",
            "pub fnc main(): int { return if true then if false then 1 else 42 fi else 0 fi; }",
        ] {
            let e = super::super::parse(src).unwrap();
            let blocks = Builder::new().program(&e).unwrap();
            assert!(blocks.len() >= 4);
            assert!(verify(&blocks).is_ok());
            assert_eq!(super::super::evaluate(&e), Ok(42));
        }
    }
}

#[cfg(test)]
mod independent_cfg {
    use super::super::arithmetic_reference::{checked, Fault, Operation};
    use super::*;
    #[derive(Clone, Copy)]
    enum Data {
        Int(i64),
        Bool(bool),
    }
    fn read(slots: &[Option<Data>], id: usize) -> Result<Data, Error> {
        slots.get(id).and_then(|x| *x).ok_or(Error::Syntax)
    }
    fn int(slots: &[Option<Data>], id: usize) -> Result<i64, Error> {
        match read(slots, id)? {
            Data::Int(v) => Ok(v),
            _ => Err(Error::Syntax),
        }
    }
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
        checked(op, a, b).map_err(|f| match f {
            Fault::Overflow => Error::Overflow,
            Fault::DivisionByZero => Error::DivisionByZero,
            Fault::ShiftRange => Error::ShiftRange,
        })
    }
    // Interpret actual verified CFG values, not emitted bytes. Phi reads
    // are taken from a snapshot before any join definitions are published.
    fn interpret(blocks: &[Block]) -> Result<i64, Error> {
        verify(blocks)?;
        let mut slots = [None::<Data>; MAX_TOKENS];
        let mut pc = 0usize;
        let mut predecessor = None::<usize>;
        for _ in 0..blocks.len() {
            let b = blocks.get(pc).ok_or(Error::Syntax)?;
            let before = slots;
            for d in &b.defs {
                let value = match d.value {
                    Value::Literal(v) => Data::Int(v),
                    Value::Boolean(v) => Data::Bool(v),
                    Value::Arithmetic(op, a, b) => {
                        Data::Int(apply(op, int(&slots, a)?, int(&slots, b)?)?)
                    }
                    Value::Compare(order, a, b) => {
                        Data::Bool(order.holds(int(&slots, a)?, int(&slots, b)?))
                    },
                    Value::Phi { edges, .. } => {
                        let p = predecessor.ok_or(Error::Syntax)?;
                        let (_, id) = edges
                            .into_iter()
                            .find(|(pred, _)| *pred == p)
                            .ok_or(Error::Syntax)?;
                        read(&before, id)?
                    }
                    _ => return Err(Error::Syntax),
                };
                let target = slots.get_mut(d.id).ok_or(Error::Syntax)?;
                if target.is_some() {
                    return Err(Error::Syntax);
                }
                *target = Some(value);
            }
            let next = match b.term {
                Term::Return(id) => return int(&slots, id),
                Term::Jump(t) => t,
                Term::Branch { condition, yes, no } => match read(&slots, condition)? {
                    Data::Bool(v) => {
                        if v {
                            yes
                        } else {
                            no
                        }
                    }
                    _ => return Err(Error::Syntax),
                },
            };
            if next <= pc || next >= blocks.len() {
                return Err(Error::Syntax);
            }
            predecessor = Some(pc);
            pc = next;
        }
        Err(Error::Limit)
    }
    fn bin(op: Op, a: i64, b: i64) -> Expr {
        Expr::Binary(op, Box::new(Expr::Int(a)), Box::new(Expr::Int(b)))
    }
    #[test]
    fn exhaustive_selected_arm_correspondence() {
        let xs = [i64::MIN, -1, 0, 1, i64::MAX];
        let ops = [Op::Add, Op::Sub, Op::Mul, Op::Div, Op::Rem, Op::Mod];
        let mut count = 0;
        for flag in [true, false] {
            for a in xs {
                for b in xs {
                    for c in xs {
                        for left in ops {
                            for right in ops {
                                let e = Expr::Select(
                                    Predicate::Bool(flag),
                                    Box::new(bin(left, a, b)),
                                    Box::new(bin(right, b, c)),
                                );
                                let blocks = Builder::new().program(&e).unwrap();
                                assert_eq!(interpret(&blocks), super::super::evaluate(&e));
                                count += 1;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(count, 9000);
    }
    #[test]
    fn nested_condition_and_runtime_fault_order() {
        for s in [
            "pub fnc main(): int { val x=if false then 1/0 else 21 fi; return x+x; }",
            "pub fnc main(): int { val x=1/0; return if true then 42 else 0 fi; }",
            "pub fnc main(): int { return if 1/0 eq 0 then 42 else 0 fi; }",
            "pub fnc main(): int { return if (if true then 2 else 1/0 fi) eq 2 then 42 else 0 fi; }",
            "pub fnc main(): int { val x=if true then 9223372036854775807+1 else 1/0 fi; return 42; }",
        ]{
            let e=super::super::parse(s).unwrap();
            assert_eq!(interpret(&Builder::new().program(&e).unwrap()),super::super::evaluate(&e),"{s}");
        }
    }
    #[test]
    fn decoded_relocation_negative_controls() {
        let mut code = vec![0x90; 12];
        patch_forward32(&mut code, 1, 9).unwrap();
        assert!(verify_rel32(&code, 1, 9).is_ok());
        assert!(verify_rel32(&code, 1, 10).is_err());
        code[9] = 0xcc;
        assert!(verify_rel32(&code, 1, 9).is_err());
        code[9] = 0x90;
        code[1..5].copy_from_slice(&(-1i32).to_le_bytes());
        assert!(verify_rel32(&code, 1, 9).is_err());
        assert!(verify_rel32(&code, usize::MAX, 9).is_err());
    }
}

#[cfg(test)]
mod bounded_path_oracle_tests {
    use super::*;

    // Enumerate paths instead of reproducing the verifier's predecessor
    // intersection algorithm. Forward edges guarantee termination.
    fn paths(adj: &[Vec<usize>], node: usize, mask: u64, seen: &mut [Vec<u64>]) {
        let mask = mask | (1u64 << node);
        seen[node].push(mask);
        for &next in &adj[node] {
            paths(adj, next, mask, seen);
        }
    }

    fn check_graph(adj: &[Vec<usize>], stats: &mut (usize, usize, usize)) {
        let n = adj.len();
        let mut seen = vec![Vec::new(); n];
        paths(adj, 0, 0, &mut seen);
        let reachable = seen.iter().all(|p| !p.is_empty());
        stats.0 += 1;
        stats.2 += usize::from(reachable);
        for (use_block, use_paths) in seen.iter().enumerate() {
            for def_block in 0..n {
                let expected =
                    reachable && use_paths.iter().all(|mask| mask & (1u64 << def_block) != 0);
                let blocks: Vec<Block> = adj
                    .iter()
                    .enumerate()
                    .map(|(i, edges)| {
                        let mut defs = vec![
                            Def {
                                id: 2 * i,
                                value: Value::Int,
                            },
                            Def {
                                id: 2 * i + 1,
                                value: Value::Bool,
                            },
                        ];
                        if i == use_block {
                            defs.push(Def {
                                id: 2 * n,
                                value: Value::Checked(2 * def_block, 2 * i),
                            });
                        }
                        let term = match edges.as_slice() {
                            [] => Term::Return(2 * i),
                            [target] => Term::Jump(*target),
                            [yes, no] => Term::Branch {
                                condition: 2 * i + 1,
                                yes: *yes,
                                no: *no,
                            },
                            _ => unreachable!(),
                        };
                        Block { defs, term }
                    })
                    .collect();
                assert_eq!(
                    verify(&blocks).is_ok(),
                    expected,
                    "graph={adj:?}, def={def_block}, use={use_block}"
                );
                stats.1 += 1;
            }
        }
    }

    fn enumerate(n: usize, adj: &mut Vec<Vec<usize>>, stats: &mut (usize, usize, usize)) {
        let i = adj.len();
        if i == n {
            check_graph(adj, stats);
            return;
        }
        adj.push(vec![]);
        enumerate(n, adj, stats);
        adj.pop();
        for a in i + 1..n {
            adj.push(vec![a]);
            enumerate(n, adj, stats);
            adj.pop();
            for b in a + 1..n {
                adj.push(vec![a, b]);
                enumerate(n, adj, stats);
                adj.pop();
            }
        }
    }

    #[test]
    fn all_forward_graphs_through_five_blocks_match_path_oracle() {
        let mut stats = (0, 0, 0);
        for n in 1..=5 {
            enumerate(n, &mut Vec::new(), &mut stats);
        }
        assert_eq!(stats, (683, 16_377, 101));
    }
}

#[cfg(test)]
mod bounded_phi_edge_oracle_tests {
    use super::*;

    fn enumerate_paths(adj: &[Vec<usize>], node: usize, mask: u64, paths: &mut [Vec<u64>]) {
        let mask = mask | (1u64 << node);
        paths[node].push(mask);
        for &next in &adj[node] {
            enumerate_paths(adj, next, mask, paths);
        }
    }

    fn check_graph(adj: &[Vec<usize>], stats: &mut (usize, usize, usize, usize)) {
        let n = adj.len();
        let mut paths = vec![Vec::new(); n];
        enumerate_paths(adj, 0, 0, &mut paths);
        let reachable = paths.iter().all(|p| !p.is_empty());
        stats.0 += 1;
        for join in 0..n {
            let preds: Vec<_> = (0..join).filter(|&i| adj[i].contains(&join)).collect();
            if preds.len() != 2 {
                continue;
            }
            stats.1 += 1;
            for (a, b) in [(preds[0], preds[1]), (preds[1], preds[0])] {
                for x in 0..n {
                    for y in 0..n {
                        let expected = reachable
                            && paths[a].iter().all(|m| m & (1u64 << x) != 0)
                            && paths[b].iter().all(|m| m & (1u64 << y) != 0);
                        let blocks: Vec<Block> = adj
                            .iter()
                            .enumerate()
                            .map(|(i, edges)| {
                                let mut defs = Vec::new();
                                if i == join {
                                    defs.push(Def {
                                        id: 2 * n,
                                        value: Value::Phi {
                                            ty: Ty::I64,
                                            edges: [(a, 2 * x), (b, 2 * y)],
                                        },
                                    });
                                }
                                defs.push(Def {
                                    id: 2 * i,
                                    value: Value::Int,
                                });
                                defs.push(Def {
                                    id: 2 * i + 1,
                                    value: Value::Bool,
                                });
                                let term = match edges.as_slice() {
                                    [] => Term::Return(2 * i),
                                    [target] => Term::Jump(*target),
                                    [yes, no] => Term::Branch {
                                        condition: 2 * i + 1,
                                        yes: *yes,
                                        no: *no,
                                    },
                                    _ => unreachable!(),
                                };
                                Block { defs, term }
                            })
                            .collect();
                        assert_eq!(
                            verify(&blocks).is_ok(),
                            expected,
                            "graph={adj:?}, join={join}, edges={:?}",
                            [(a, x), (b, y)]
                        );
                        stats.2 += 1;
                        stats.3 += usize::from(expected);
                    }
                }
            }
        }
    }

    fn enumerate(n: usize, adj: &mut Vec<Vec<usize>>, stats: &mut (usize, usize, usize, usize)) {
        let i = adj.len();
        if i == n {
            check_graph(adj, stats);
            return;
        }
        adj.push(vec![]);
        enumerate(n, adj, stats);
        adj.pop();
        for a in i + 1..n {
            adj.push(vec![a]);
            enumerate(n, adj, stats);
            adj.pop();
            for b in a + 1..n {
                adj.push(vec![a, b]);
                enumerate(n, adj, stats);
                adj.pop();
            }
        }
    }

    #[test]
    fn all_two_predecessor_joins_through_five_blocks_match_path_oracle() {
        let mut stats = (0, 0, 0, 0);
        for n in 1..=5 {
            enumerate(n, &mut Vec::new(), &mut stats);
        }
        assert_eq!(stats, (683, 554, 27_060, 682));
    }
}

#[cfg(test)]
mod phi_copy_byte_tests {
    use super::*;

    // Independently decode the restricted RBP-relative load/store form.
    // Reject every other encoding and any displacement outside the slot frame.
    fn decode(bytes: &[u8], slots: &mut [i64]) {
        assert_eq!(bytes.len() % 14, 0);
        for pair in bytes.chunks_exact(14) {
            assert_eq!(&pair[..3], &[0x48, 0x8b, 0x85]);
            assert_eq!(&pair[7..10], &[0x48, 0x89, 0x85]);
            let index = |raw: &[u8]| {
                let displacement = i32::from_le_bytes(raw.try_into().unwrap());
                assert!(displacement >= 0 && displacement % 8 == 0);
                let id = (displacement / 8) as usize;
                assert!(id < MAX_TOKENS);
                id
            };
            let src = index(&pair[3..7]);
            let dst = index(&pair[10..14]);
            let value = slots[src];
            slots[dst] = value;
        }
    }

    fn check(inputs: &[usize], cases: &mut usize, copies: &mut usize) {
        let prefix = inputs.len() / 2;
        let block = |defs, term| Block { defs, term };
        let mut join = Vec::new();
        for j in 0..prefix {
            join.push(Def {
                id: 8 + j,
                value: Value::Phi {
                    ty: Ty::I64,
                    edges: [(1, inputs[2 * j]), (2, inputs[2 * j + 1])],
                },
            });
        }
        let graph = vec![
            block(
                vec![
                    Def {
                        id: 0,
                        value: Value::Literal(-39),
                    },
                    Def {
                        id: 1,
                        value: Value::Literal(-22),
                    },
                    Def {
                        id: 2,
                        value: Value::Literal(-5),
                    },
                    Def {
                        id: 3,
                        value: Value::Boolean(true),
                    },
                ],
                Term::Branch {
                    condition: 3,
                    yes: 1,
                    no: 2,
                },
            ),
            block(vec![], Term::Jump(3)),
            block(vec![], Term::Jump(3)),
            block(join, Term::Return(8)),
        ];
        assert!(verify(&graph).is_ok());
        for edge in 0..2 {
            let initial: Vec<i64> = (0..MAX_TOKENS).map(|i| i as i64 * 17 - 39).collect();
            let mut expected = initial.clone();
            for j in 0..prefix {
                expected[8 + j] = initial[inputs[2 * j + edge]];
            }
            let mut bytes = Vec::new();
            edge_copies(&graph, edge + 1, 3, &mut bytes).unwrap();
            assert_eq!(bytes.len(), 14 * prefix);
            let mut actual = initial;
            decode(&bytes, &mut actual);
            assert_eq!(actual, expected, "inputs={inputs:?}, edge={edge}");
            *cases += 1;
            *copies += prefix;
        }
    }

    fn enumerate(prefix: usize, inputs: &mut Vec<usize>, cases: &mut usize, copies: &mut usize) {
        if inputs.len() == prefix * 2 {
            check(inputs, cases, copies);
            return;
        }
        for source in 0..3 {
            inputs.push(source);
            enumerate(prefix, inputs, cases, copies);
            inputs.pop();
        }
    }

    #[test]
    fn emitted_phi_copy_prefix_matches_independent_snapshot() {
        let (mut cases, mut copies) = (0, 0);
        for prefix in 1..=4 {
            enumerate(prefix, &mut Vec::new(), &mut cases, &mut copies);
        }
        assert_eq!((cases, copies), (14_760, 57_204));
    }

    // Reach both resource limits simultaneously. The selected inputs on
    // the last two predecessors can include their private high-ID values.
    fn boundary_graph(edges: [[(usize, usize); 2]; 2]) -> Vec<Block> {
        assert_eq!(MAX_BLOCKS, 64);
        assert_eq!(MAX_TOKENS, 256);
        let mut graph: Vec<Block> = (0..64)
            .map(|i| Block {
                defs: vec![],
                term: if i == 63 {
                    Term::Return(255)
                } else {
                    Term::Jump(i + 1)
                },
            })
            .collect();
        graph[0].defs = (0..252)
            .map(|id| Def {
                id,
                value: if id == 251 {
                    Value::Boolean(true)
                } else {
                    Value::Literal(id as i64)
                },
            })
            .collect();
        graph[60].term = Term::Branch {
            condition: 251,
            yes: 61,
            no: 62,
        };
        graph[61].defs.push(Def {
            id: 252,
            value: Value::Literal(-11),
        });
        graph[61].term = Term::Jump(63);
        graph[62].defs.push(Def {
            id: 253,
            value: Value::Literal(11),
        });
        graph[62].term = Term::Jump(63);
        for (i, edge) in edges.into_iter().enumerate() {
            graph[63].defs.push(Def {
                id: 254 + i,
                value: Value::Phi {
                    ty: Ty::I64,
                    edges: edge,
                },
            });
        }
        graph
    }

    #[test]
    fn boundary_phi_admission_and_limits() {
        let base = [[(61, 252), (62, 253)], [(61, 0), (62, 250)]];
        assert!(verify(&boundary_graph(base)).is_ok());
        let mut cases = 0;
        let mut accepted = 0;
        for (edge, own) in [(0, 252), (1, 253)] {
            for id in 0..256 {
                let mut inputs = base;
                inputs[0][edge].1 = id;
                // Slot 251 is Boolean, 254/255 are join definitions.
                let expected = id < 251 || id == own;
                assert_eq!(
                    verify(&boundary_graph(inputs)).is_ok(),
                    expected,
                    "edge={edge}, id={id}"
                );
                cases += 1;
                accepted += usize::from(expected);
            }
        }
        assert_eq!((cases, accepted), (512, 504));
        let mut graph = boundary_graph(base);
        graph[63].defs[1].id = 256;
        assert_eq!(verify(&graph), Err(Error::Limit));
        let mut graph = boundary_graph(base);
        graph[63].defs[1].id = 254;
        assert_eq!(verify(&graph), Err(Error::Syntax));
        let mut graph = boundary_graph(base);
        graph[60].term = Term::Branch {
            condition: 251,
            yes: 61,
            no: 64,
        };
        assert_eq!(verify(&graph), Err(Error::Syntax));
        let mut graph = boundary_graph(base);
        graph.push(Block {
            defs: vec![],
            term: Term::Return(0),
        });
        assert_eq!(verify(&graph), Err(Error::Limit));
    }

    #[test]
    fn boundary_phi_copy_bytes_preserve_entire_frame() {
        let mut cases = 0;
        for a in [0, 250, 252] {
            for b in [0, 250, 253] {
                for c in [0, 250, 252] {
                    for d in [0, 250, 253] {
                        let inputs = [[(61, a), (62, b)], [(61, c), (62, d)]];
                        let graph = boundary_graph(inputs);
                        assert!(verify(&graph).is_ok());
                        for edge in 0..2 {
                            let initial: Vec<i64> = (0..256).map(|i| i * 17 - 39).collect();
                            let mut expected = initial.clone();
                            expected[254] = initial[inputs[0][edge].1];
                            expected[255] = initial[inputs[1][edge].1];
                            let mut bytes = vec![];
                            edge_copies(&graph, 61 + edge, 63, &mut bytes).unwrap();
                            assert_eq!(bytes.len(), 28);
                            let mut actual = initial;
                            decode(&bytes, &mut actual);
                            assert_eq!(actual, expected);
                            cases += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(cases, 162);
    }
}

#[cfg(test)]
mod bounded_relocation_validation {
    use super::*;

    #[test]
    fn decoded_forward_relocation_agrees_with_boundary_oracle() {
        let (mut cases, mut accepted) = (0, 0);
        for size in 5usize..=32 {
            for off in 0..=size - 4 {
                for delta in -2i32..=size as i32 {
                    for target in 0..=size {
                        for marker in [false, true] {
                            let mut bytes = vec![0xcc; size];
                            if marker && target < size {
                                bytes[target] = 0x90;
                            }
                            bytes[off..off + 4].copy_from_slice(&delta.to_le_bytes());
                            let expected = marker
                                && target < size
                                && target.checked_sub(off + 4) == usize::try_from(delta).ok()
                                && delta >= 0;
                            assert_eq!(verify_rel32(&bytes,off,target).is_ok(), expected,
                                "size={size}, off={off}, delta={delta}, target={target}, marker={marker}");
                            cases += 1;
                            accepted += usize::from(expected);
                        }
                    }
                }
            }
        }
        assert_eq!((cases, accepted), (570_360, 4_060));
    }

    #[test]
    fn relocation_extreme_offsets_and_signed_words_fail_closed() {
        let mut bytes = [0x90; 12];
        for delta in [i32::MIN, i32::MAX, -1] {
            bytes[1..5].copy_from_slice(&delta.to_le_bytes());
            assert!(verify_rel32(&bytes, 1, 9).is_err());
        }
        assert!(verify_rel32(&bytes, usize::MAX, 9).is_err());
        assert!(verify_rel32(&bytes, 10, 9).is_err());
        assert!(verify_rel32(&bytes, 1, usize::MAX).is_err());
    }
}
