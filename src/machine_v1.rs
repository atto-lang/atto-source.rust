//! Explicit host export of the bounded scalar state-machine profile.
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::process::{Command, ExitCode, Stdio};

const BAD: &str = "E_MACHINE_PROJECTION";
enum Op {
    Param(usize),
    Zero(usize),
}
struct Plan {
    arity: usize,
    ops: Vec<Op>,
}

fn parse(bytes: &[u8]) -> Option<Plan> {
    let mut words = bytes.strip_suffix(b"\n")?.split(|b| *b == b' ');
    if words.next()? != b"atto.scalar.projection.v1" {
        return None;
    }
    let &[n @ b'1'..=b'4'] = words.next()? else {
        return None;
    };
    let arity = usize::from(n - b'0');
    let mut ops = Vec::new();
    let mut depth = 0;
    for word in words {
        let &[kind, digit @ b'0'..=b'3'] = word else {
            return None;
        };
        let i = usize::from(digit - b'0');
        if i >= arity || ops.len() >= 127 {
            return None;
        }
        ops.push(match kind {
            b'p' => {
                depth += 1;
                Op::Param(i)
            }
            b'z' if depth >= 2 => {
                depth -= 1;
                Op::Zero(i)
            }
            _ => return None,
        });
    }
    (depth == 1).then_some(Plan { arity, ops })
}

// Trusted build executable only. The guest supplies stdin and no command arguments.
fn compile<S: AsRef<OsStr>>(args: &[S]) -> Result<Vec<u8>, String> {
    let [_, tool] = args else {
        return Err("E_MACHINE_USAGE".into());
    };
    let path = std::path::Path::new(tool);
    if !path.is_absolute() {
        return Err("E_MACHINE_CHECKER_PATH".into());
    }
    let child = Command::new(path)
        .arg("projection")
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut child = child;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or(BAD)?
        .take(513)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() > 512 {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if read.is_err() || bytes.len() > 512 {
        return Err(BAD.into());
    }
    // The checker already wrote the precise semantic diagnostic to stderr.
    if !status.success() {
        return Err(if status.code() == Some(1) && bytes.is_empty() {
            String::new()
        } else {
            "E_MACHINE_CHECKER".into()
        });
    }
    emit(parse(&bytes).ok_or(BAD)?)
}

pub fn run<S: AsRef<OsStr>>(args: &[S]) -> ExitCode {
    match compile(args).and_then(|bytes| {
        std::io::stdout()
            .lock()
            .write_all(&bytes)
            .map_err(|e| e.to_string())
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if !error.is_empty() {
                eprintln!("{error}");
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_stack() {
        let prefix = "atto.scalar.projection.v1 ";
        for bad in [
            "0 p0",
            "5 p0",
            "1 p1",
            "1 p0 z0",
            "1 p0 p0",
            "1 q0",
            "1 p0;",
            "1 p0\np0",
            "2 p0 p1 z2",
        ] {
            assert!(parse(format!("{prefix}{bad}\n").as_bytes()).is_none());
        }
        for n in 1..=4 {
            assert!(parse(format!("{prefix}{n} p{}\n", n - 1).as_bytes()).is_some());
        }
        for n in [63, 64] {
            assert_eq!(
                parse(format!("{prefix}1 p0{}\n", " p0 z0".repeat(n)).as_bytes()).is_some(),
                n == 63
            );
        }
    }
}

// Leaf function using the Linux x86-64 SysV integer argument registers.
// The validated postorder stack has at most 64 entries. Each select consumes
// two values and pushes one. Argument registers remain immutable.
fn emit(plan: Plan) -> Result<Vec<u8>, String> {
    if !cfg!(all(target_arch = "x86_64", target_os = "linux")) {
        return Err("E_MACHINE_TARGET".into());
    }
    let regs = &["%rdi", "%rsi", "%rdx", "%rcx"][..plan.arity];
    let mut asm = String::from(".text\n.globl entry\n.type entry,@function\nentry:\n");
    for op in plan.ops {
        match op {
            Op::Param(i) => asm += &format!("  pushq {}\n", regs[i]),
            Op::Zero(i) => {
                let reg = regs[i];
                asm+=&format!("  popq %r10\n  popq %rax\n  testq {reg}, {reg}\n  cmovneq %r10, %rax\n  pushq %rax\n");
            }
        }
    }
    asm += "  popq %rax\n  ret\n.size entry,.-entry\n.section .note.GNU-stack,\"\",@progbits\n";
    Ok(asm.into_bytes())
}
