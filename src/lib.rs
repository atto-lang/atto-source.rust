#![forbid(unsafe_code)]
// Stage-0 host semantics, not a source compiler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op { Add, Sub, Mul, Div }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault { Overflow, DivisionByZero }
pub fn eval(op: Op, a: i64, b: i64) -> Result<i64, Fault> {
    if op == Op::Div && b == 0 { return Err(Fault::DivisionByZero); }
    match op {
        Op::Add => a.checked_add(b), Op::Sub => a.checked_sub(b),
        Op::Mul => a.checked_mul(b), Op::Div => a.checked_div(b),
    }.ok_or(Fault::Overflow)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compare_widened_oracle() {
        let xs = [i64::MIN,i64::MIN+1,-65536,-2,-1,0,1,2,65536,i64::MAX-1,i64::MAX];
        for a in xs { for b in xs { for op in [Op::Add,Op::Sub,Op::Mul,Op::Div] {
            let (x,y) = (i128::from(a),i128::from(b));
            let expected = if op == Op::Div && b == 0 { Err(Fault::DivisionByZero) } else {
                let z = match op { Op::Add=>x+y,Op::Sub=>x-y,Op::Mul=>x*y,Op::Div=>x/y };
                i64::try_from(z).map_err(|_| Fault::Overflow)
            };
            assert_eq!(eval(op,a,b),expected);
        }}}
    }
}
