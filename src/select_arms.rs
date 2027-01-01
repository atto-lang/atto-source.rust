//! Select arms v1 for this backend. The shared pass checks the program and
//! lowers it to scalar Atto with one small helper per branch. This backend has
//! conditional expressions instead of guarded helper returns, so each helper is
//! written out at its call. A helper's parameters have the same names as its
//! arguments, so this is a plain text substitution and stays lazy.
use crate::{select_arms_v1, Error, MAX_SOURCE};

/// Largest source the shared pass reads.
pub const MAX_SELECT_SOURCE: usize = 65536;

/// Check `source` and lower it to the scalar source this backend compiles.
///
/// # Errors
/// The shared `E_SELECT_ARMS_*` line, or `E_LIMIT` when the result is larger
/// than this backend accepts.
pub fn lower(source: &str) -> Result<String, String> {
    inline(&select_arms_v1::lower(source)?).ok_or_else(|| "E_LIMIT".into())
}

/// Lower and parse, for the reference evaluator.
///
/// # Errors
/// As [`lower`], plus this backend's own limits.
pub fn parse(source: &str) -> Result<crate::Expr, String> {
    crate::parse(&lower(source)?).map_err(code)
}

/// Compile to a standalone Linux x86-64 ELF, like [`crate::compile`].
///
/// # Errors
/// As [`lower`], plus this backend's own limits.
pub fn compile(source: &str) -> Result<Vec<u8>, String> {
    crate::compile(&lower(source)?).map_err(code)
}

fn code(e: Error) -> String {
    format!("E_{e:?}").to_uppercase()
}

fn inline(lowered: &str) -> Option<String> {
    let (helpers, main) = lowered.split_at(lowered.find("pub fnc main(")?);
    let mut bodies: Vec<String> = Vec::new();
    for helper in helpers.split_terminator("}\n") {
        let (_, body) = helper.split_once("{\n")?;
        let (first, rest) = body.split_once('\n')?;
        let text = if let Some(guard) = first.strip_prefix("  if ") {
            let (condition, yes) = guard.strip_suffix("; fi")?.split_once(" then return ")?;
            let no = rest.strip_prefix("  return ")?.strip_suffix(";\n")?;
            format!("(if {condition} then {yes} else {no} fi)")
        } else {
            first.strip_prefix("  return ")?.strip_suffix(';')?.to_owned()
        };
        let text = expand(&text, &bodies)?;
        bodies.push(text);
    }
    expand(main, &bodies)
}

// Replace each `hN(...)`. Arguments are names, so the first `)` ends the call.
fn expand(text: &str, bodies: &[String]) -> Option<String> {
    let (mut out, mut rest, mut inside_word) = (String::new(), text, false);
    while let Some(c) = rest.chars().next() {
        let digits = rest[1..].bytes().take_while(u8::is_ascii_digit).count();
        if c == 'h' && !inside_word && digits > 0 && rest[1 + digits..].starts_with('(') {
            out.push_str(bodies.get(rest[1..=digits].parse::<usize>().ok()?)?);
            rest = &rest[rest.find(')')? + 1..];
        } else if let Some(after) = rest.strip_prefix("==") {
            out.push_str("eq");
            rest = after;
        } else {
            out.push(c);
            rest = &rest[1..];
        }
        inside_word = c.is_ascii_alphanumeric();
        if out.len() > MAX_SOURCE {
            return None;
        }
    }
    Some(out)
}
