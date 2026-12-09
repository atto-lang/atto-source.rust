#![forbid(unsafe_code)]

/// Narrow scalar seed: exactly a constant-returning canonical main.
/// All other source is rejected; this is not a general frontend.
pub fn parse(source: &str) -> Result<i64, &'static str> {
    if source.len() > 4096 { return Err("E_LIMIT"); }
    let body = source.trim().strip_prefix("pub fnc main(): int {")
        .and_then(|s| s.strip_suffix('}')).ok_or("E_UNSUPPORTED")?;
    let literal = body.trim().strip_prefix("return ").and_then(|s| s.strip_suffix(';')).ok_or("E_UNSUPPORTED")?.trim();
    let digits = literal.strip_prefix('-').unwrap_or(literal);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) { return Err("E_UNSUPPORTED"); }
    literal.parse().map_err(|_| "E_RANGE")
}
/// SysV x86-64 leaf function returning i64 in RAX: movabs rax, imm64; ret.
pub fn emit_x64(value: i64) -> [u8; 11] {
    let mut code = [0u8; 11];
    code[0] = 0x48; code[1] = 0xb8;
    code[2..10].copy_from_slice(&value.to_le_bytes()); code[10] = 0xc3;
    code
}

/// Checked host arithmetic reference. Host Rust safety is not guest evidence.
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
    #[test] fn boundaries() {
        for x in [i64::MIN,-1,0,1,i64::MAX] {
            assert_eq!(parse(&format!("pub fnc main(): int {{ return {x}; }}")), Ok(x));
            let b = emit_x64(x); assert_eq!(&b[..2], &[0x48,0xb8]); assert_eq!(&b[2..10], &x.to_le_bytes()); assert_eq!(b[10],0xc3);
        }
    }
    #[test] fn reject() {
        for s in ["", "actor A {}", "pub fnc main(): int { return 1+2; }", "pub fnc main(): int { return 9223372036854775808; }", "pub fnc main(): int { return 0; } trailing"] { assert!(parse(s).is_err()); }
    }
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
