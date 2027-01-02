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

fn run_guest_with(path: &std::path::Path, args: &[&str], stdin: &[u8]) -> std::process::Output {
    for _ in 0..100 {
        match std::process::Command::new(path)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
        {
            Ok(mut child) => {
                use std::io::Write;
                child.stdin.take().unwrap().write_all(stdin).unwrap();
                return child.wait_with_output().unwrap();
            }
            Err(e) if e.raw_os_error() == Some(26) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => panic!("failed to execute {}: {e}", path.display()),
        }
    }
    panic!("guest {} remained busy (ETXTBSY)", path.display());
}

fn le(values: &[i64]) -> Vec<u8> {
    values.iter().flat_map(|n| n.to_le_bytes()).collect()
}

#[test]
fn suspending_guest_resumes_from_frame_record() {
    let dir = std::env::temp_dir().join(format!("atto-rust-suspend-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let src = "pub fnc main(n: int): int { val doubled = n * 2; val u = await upstream(n); return doubled + u; }";
    let path = dir.join("suspending");
    std::fs::write(&path, compile_args(src, &[3]).unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    // Fresh run suspends: exit 72, frame record (state, arg, count, frame).
    let first = run_guest_with(&path, &[], &[]);
    assert_eq!(first.status.code(), Some(72));
    assert_eq!(first.stdout, le(&[1, 3, 3, 3, 2, 6]));
    // Resume at state 1 with the frame values then the upstream result.
    let resumed = run_guest_with(&path, &["1"], &le(&[3, 2, 6, 103]));
    assert!(resumed.status.success());
    assert_eq!(resumed.stdout, 109i64.to_le_bytes());
    // Bad state and short stdin fail closed with exit 73.
    assert_eq!(run_guest_with(&path, &["9"], &[]).status.code(), Some(73));
    assert_eq!(
        run_guest_with(&path, &["1"], &le(&[3, 2])).status.code(),
        Some(73)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn suspending_guest_checks_shift_count_on_resume() {
    let dir = std::env::temp_dir().join(format!("atto-rust-suspend-shift-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let src = "pub fnc main():int{val distance=await upstream(42);return 1 <<< distance;}";
    let path = dir.join("shift-resume");
    std::fs::write(&path, compile_args(src, &[]).unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let first = run_guest_with(&path, &[], &[]);
    assert_eq!(first.status.code(), Some(72));
    let arg = i64::from_le_bytes(first.stdout[8..16].try_into().unwrap());
    let frame_count = i64::from_le_bytes(first.stdout[16..24].try_into().unwrap());
    assert_eq!(arg, 42);
    assert_eq!(first.stdout.len(), 24 + frame_count as usize * 8);
    for (distance, status, value) in [(63, 0, i64::MIN), (64, 75, 0), (-1, 75, 0)] {
        let mut input = first.stdout[24..].to_vec();
        input.extend_from_slice(&i64::to_le_bytes(distance));
        let resumed = run_guest_with(&path, &["1"], &input);
        assert_eq!(resumed.status.code(), Some(status));
        if status == 0 {
            assert_eq!(resumed.stdout, value.to_le_bytes());
        } else {
            assert!(resumed.stdout.is_empty());
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
