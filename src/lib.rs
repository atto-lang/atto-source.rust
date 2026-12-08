#![forbid(unsafe_code)]

/// Host reference only; not compiler or guest evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op { Add, Sub, Mul, Div }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault { Overflow, DivideByZero }
pub fn eval(op: Op, a: i64, b: i64) -> Result<i64, Fault> {
    let value = match op {
        Op::Add => a.checked_add(b),
        Op::Sub => a.checked_sub(b),
        Op::Mul => a.checked_mul(b),
        Op::Div if b == 0 => return Err(Fault::DivideByZero),
        Op::Div => a.checked_div(b),
    };
    value.ok_or(Fault::Overflow)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundary_reference() {
        let values = [i64::MIN, i64::MIN+1, -2, -1, 0, 1, 2, i64::MAX-1, i64::MAX];
        for a in values { for b in values { for op in [Op::Add,Op::Sub,Op::Mul,Op::Div] {
            let x = i128::from(a); let y = i128::from(b);
            let expected = if op == Op::Div && b == 0 { Err(Fault::DivideByZero) } else {
                let n = match op { Op::Add => x+y, Op::Sub => x-y, Op::Mul => x*y, Op::Div => x/y };
                i64::try_from(n).map_err(|_| Fault::Overflow)
            };
            assert_eq!(eval(op,a,b),expected);
        } } }
    }
}
