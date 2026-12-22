//! Native differential for the HTTP actor guest handlers (`actors/*.atto`).
//! Linux x86-64 only: the compiler emits Linux x86-64 ELF. Each handler is
//! compiled with `compile_args` (parameters bound in declaration order) and
//! executed as a standalone guest; stdout (8 LE bytes) and exit codes must
//! agree with the `evaluate_args` reference. This is the material-execution
//! evidence that the compiled artifact — not just the interpreter — produces
//! the values the HTTP tests assert over the wire.

#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use atto_rust::{compile_args, evaluate_args, Error};
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

fn run_guest(path: &std::path::Path) -> std::process::Output {
    for _ in 0..100 {
        match std::process::Command::new(path).output() {
            Ok(out) => return out,
            Err(e) if e.raw_os_error() == Some(26) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => panic!("failed to execute {}: {e}", path.display()),
        }
    }
    panic!("guest {} remained busy (ETXTBSY)", path.display());
}

fn check(source: &str, args: &[i64], dir: &std::path::Path, name: &str) {
    let expected = evaluate_args(source, args);
    let path = dir.join(name);
    std::fs::write(&path, compile_args(source, args).unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let output = run_guest(&path);
    match expected {
        Ok(n) => {
            assert!(output.status.success(), "{source} args={args:?}");
            assert_eq!(output.stdout, n.to_le_bytes(), "{source} args={args:?}");
        }
        Err(Error::Overflow) => {
            assert_eq!(output.status.code(), Some(70), "{source} args={args:?}");
            assert!(output.stdout.is_empty());
        }
        Err(Error::DivisionByZero) => {
            assert_eq!(output.status.code(), Some(71), "{source} args={args:?}");
            assert!(output.stdout.is_empty());
        }
        Err(e) => panic!("unexpected reference error {e:?} for {source} args={args:?}"),
    }
}

#[test]
fn actor_guest_handlers_execute_natively() {
    let dir = std::env::temp_dir().join(format!("atto-rust-actors-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let shared = include_str!("../actors/shared.atto");
    let isolated = include_str!("../actors/isolated.atto");
    let fail = include_str!("../actors/fail.atto");
    // Values match the HTTP expectations: shared n+counter, isolated n*2+upstream.
    check(shared, &[3, 1], &dir, "shared-3-1");
    check(shared, &[1, 1], &dir, "shared-1-1");
    check(isolated, &[3, 103], &dir, "isolated-3-103");
    check(isolated, &[5, 105], &dir, "isolated-5-105");
    check(isolated, &[2, 102], &dir, "isolated-2-102");
    // The fail handler faults natively on divisor 0 (exit 71), succeeds otherwise.
    check(fail, &[0], &dir, "fail-0");
    check(fail, &[2], &dir, "fail-2");
    std::fs::remove_dir_all(dir).unwrap();
}
