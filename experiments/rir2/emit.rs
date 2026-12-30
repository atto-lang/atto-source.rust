use std::io::{self, Read, Write};

type Row = (u8, u8, u8);
struct Region {
    width: u8,
    count: u8,
    rows: Vec<Row>,
}

fn decimal(bytes: &[u8]) -> Option<u8> {
    if !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(10 * (bytes[0] - b'0') + bytes[1] - b'0')
}

fn parse(src: &[u8]) -> Option<Region> {
    if !(17..=1547).contains(&src.len())
        || !(src.len() - 11).is_multiple_of(6)
        || !src.starts_with(b"RIR2 ")
        || src[7] != b' '
        || src[10] != 10
    {
        return None;
    }
    let width = decimal(&src[5..7])?;
    let count = decimal(&src[8..10])?;
    if !matches!(width, 8 | 16 | 32 | 64) || !(2..=16).contains(&count) {
        return None;
    }
    let mut rows = Vec::new();
    for row in src[11..].chunks_exact(6) {
        let d = decimal(&row[1..3])?;
        let s = decimal(&row[3..5])?;
        if !matches!(row[0], b'a' | b's' | b'x' | b'w')
            || row[5] != 10
            || d >= count
            || s >= count
            || d == s
        {
            return None;
        }
        rows.push((row[0], d, s));
    }
    Some(Region { width, count, rows })
}

fn main() -> io::Result<()> {
    let mut input = Vec::new();
    io::stdin().take(1548).read_to_end(&mut input)?;
    let mut region = parse(&input).ok_or(io::ErrorKind::InvalidData)?;
    let forward = emit(&region);
    region.rows.reverse();
    for (op, _, _) in &mut region.rows {
        *op = match *op {
            b'a' => b's',
            b's' => b'a',
            other => other,
        };
    }
    let bytes = package(forward, emit(&region), region.count);
    let mut out = io::stdout().lock();
    out.write_all(&bytes)?;
    out.flush()
}
// System V x86-64 leaf functions. Caller supplies a private writable array
// of count canonical zero-extended uint64_t words in RDI. No runtime JIT.
fn emit(r: &Region) -> Vec<u8> {
    let mut code = Vec::new();
    for &(op, d, s) in &r.rows {
        let (a, b) = (8 * d, 8 * s);
        code.extend([0x48, 0x8b, 0x47, a]); // mov rax,[rdi+a]
        if op == b'w' {
            code.extend([
                0x48, 0x8b, 0x4f, b, 0x48, 0x89, 0x4f, a, 0x48, 0x89, 0x47, b,
            ]);
            continue;
        }
        let ins = match op {
            b'a' => 3,
            b's' => 0x2b,
            b'x' => 0x33,
            _ => unreachable!(),
        };
        code.extend([0x48, ins, 0x47, b]);
        match r.width {
            8 => code.extend([0x0f, 0xb6, 0xc0]),
            16 => code.extend([0x0f, 0xb7, 0xc0]),
            32 => code.extend([0x89, 0xc0]),
            64 => (),
            _ => unreachable!(),
        }
        code.extend([0x48, 0x89, 0x47, a]);
    }
    code.push(0xc3);
    code
}

// GNU as packages the exact bytes into ELF. No assembler instruction selection.
fn package(f: Vec<u8>, b: Vec<u8>, _: u8) -> Vec<u8> {
    use std::fmt::Write;
    let mut s = String::from(".text\n");
    for (name, code) in [("rir2_forward", f), ("rir2_inverse", b)] {
        writeln!(s, ".globl {name}\n.type {name},@function\n{name}:").unwrap();
        for chunk in code.chunks(16) {
            s.push_str(".byte ");
            for (i, byte) in chunk.iter().enumerate() {
                if i != 0 {
                    s.push(',');
                }
                write!(s, "{byte}").unwrap();
            }
            s.push('\n');
        }
        writeln!(s, ".size {name},.-{name}").unwrap();
    }
    s.push_str(".section .note.GNU-stack,\"\",@progbits\n");
    s.into_bytes()
}
