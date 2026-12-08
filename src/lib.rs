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
}
