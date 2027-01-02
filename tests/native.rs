use atto_rust::{compile, evaluate, parse, Error};

fn source(e: &str) -> String {
    format!("pub fnc main(): int {{ return {e}; }}")
}

fn binary(op: &str, a: i64, b: i64) -> String {
    match op {
        "div_trunc" | "rem" | "mod" => format!("Integer.{op}({a}, {b})"),
        _ => format!("({a}) {op} ({b})"),
    }
}

/// Linux runners can briefly report ETXTBSY when a just-written guest is
/// executed (filesystem/security scanning keeps a write reference open).
/// Retry that one transient error instead of turning it into a test failure.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn run_guest(path: &std::path::Path) -> std::process::Output {
    use std::time::Duration;
    for _ in 0..100 {
        match std::process::Command::new(path).output() {
            Ok(out) => return out,
            Err(e) if e.raw_os_error() == Some(26) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => panic!("failed to execute {}: {e}", path.display()),
        }
    }
    panic!("guest {} remained busy (ETXTBSY)", path.display());
}

#[test]
fn rejected_before_artifact() {
    for s in [
        "actor A {}",
        "pub fnc main(): int { return 1 % 2; }",
        "pub fnc main(): int { return 9223372036854775808; }",
        "pub fnc main(): int { return 1; } extra",
        "pub fnc main(): int { return 1; } pub fnc main(): int { return 2; }",
    ] {
        assert!(compile(s).is_err(), "{s}");
    }
    assert!(matches!(compile(&" ".repeat(4097)), Err(Error::Limit)));
    assert!(matches!(
        compile(&source(&format!("{}1{}", "(".repeat(33), ")".repeat(33)))),
        Err(Error::Limit)
    ));
}

#[test]
fn deterministic_bytes() {
    let s = source("2 + 3 * 4");
    assert_eq!(compile(&s).unwrap(), compile(&s).unwrap());
    assert_eq!(evaluate(&parse(&s).unwrap()), Ok(14));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_differential() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("atto-rust-native-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let values = [i64::MIN, -2, -1, 0, 1, 2, i64::MAX];
    let mut count = 0;
    for a in values {
        for b in values {
            for op in ["+", "-", "*", "div_trunc"] {
                let s = source(&binary(op, a, b));
                let expected = evaluate(&parse(&s).unwrap());
                let path = dir.join(format!("guest-{count}"));
                fs::write(&path, compile(&s).unwrap()).unwrap();
                fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
                let output = run_guest(&path);
                match expected {
                    Ok(n) => {
                        assert!(output.status.success(), "{s}");
                        assert_eq!(output.stdout, n.to_le_bytes(), "{s}");
                    }
                    Err(Error::Overflow) => {
                        assert_eq!(output.status.code(), Some(70), "{s}");
                        assert!(output.stdout.is_empty());
                    }
                    Err(Error::DivisionByZero) => {
                        assert_eq!(output.status.code(), Some(71), "{s}");
                        assert!(output.stdout.is_empty());
                    }
                    Err(e) => panic!("unexpected reference error {e:?}"),
                }
                count += 1;
            }
        }
    }
    for (expr, expected) in [
        ("2 + 3 * 4", Some(14_i64)),
        ("(2 + 3) * 4", Some(20)),
        ("9223372036854775807 + 1 - 1", None),
    ] {
        let path = dir.join(format!("guest-{count}"));
        fs::write(&path, compile(&source(expr)).unwrap()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let result = run_guest(&path);
        match expected {
            Some(n) => {
                assert!(result.status.success());
                assert_eq!(result.stdout, n.to_le_bytes());
            }
            None => assert_eq!(result.status.code(), Some(70)),
        }
        count += 1;
    }
    fs::remove_dir_all(dir).unwrap();
    println!("executed native guest cases: {count}");
    assert_eq!(count, 199);
}

#[test]
fn independent_checked_host_reference() {
    // Consolidated boundary corpus from PRs #3 and #4.
    let values = [
        i64::MIN,
        i64::MIN + 1,
        -65536,
        -2,
        -1,
        0,
        1,
        2,
        65536,
        i64::MAX - 1,
        i64::MAX,
    ];
    let mut cases = 0;
    for a in values {
        for b in values {
            for op in ["+", "-", "*", "div_trunc"] {
                let (x, y) = (i128::from(a), i128::from(b));
                let wide = match op {
                    "+" => Some(x + y),
                    "-" => Some(x - y),
                    "*" => Some(x * y),
                    _ => x.checked_div(y),
                };
                let oracle = wide.and_then(|n| i64::try_from(n).ok());
                let checked = match op {
                    "+" => a.checked_add(b),
                    "-" => a.checked_sub(b),
                    "*" => a.checked_mul(b),
                    _ => a.checked_div(b),
                };
                assert_eq!(checked, oracle);
                {
                    let s = source(&binary(op, a, b));
                    assert_eq!(evaluate(&parse(&s).unwrap()).ok(), oracle);
                }
                cases += 1;
            }
        }
    }
    assert_eq!(cases, 484);
}
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn cli_constant_and_negative_admission() {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!("atto-rust-cli-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let input = dir.join("guest.atto");
    let output = dir.join("guest");
    let cli = env!("CARGO_BIN_EXE_attoc-rust");
    for value in [i64::MIN, -1, 0, 1, 42, i64::MAX] {
        fs::write(&input, source(&value.to_string())).unwrap();
        let result = Command::new(cli)
            .arg("compile")
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap();
        assert!(result.status.success(), "{:?}", result.stderr);
        let result = run_guest(&output);
        assert!(result.status.success());
        assert_eq!(result.stdout, value.to_le_bytes());
        let before = fs::read(&output).unwrap();
        assert!(!Command::new(cli)
            .arg("compile")
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap()
            .status
            .success());
        assert_eq!(fs::read(&output).unwrap(), before);
        fs::remove_file(&output).unwrap();
    }
    for invalid in [
        "",
        "actor A {}",
        "pub fnc main(): int { return 9223372036854775808; }",
        "pub fnc main(): int { return 1; } trailing",
    ] {
        fs::write(&input, invalid).unwrap();
        assert!(!Command::new(cli)
            .arg("compile")
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap()
            .status
            .success());
        assert!(!output.exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn division_order_and_fault_precedence() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = std::env::temp_dir().join(format!("atto-rust-division-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for (i, (expr, code, value)) in [
        ("Integer.div_trunc(-7, 3)", 0, Some(-2_i64)),
        ("Integer.div_trunc(7, -3)", 0, Some(-2)),
        ("Integer.div_trunc(-7, -3)", 0, Some(2)),
        ("Integer.div_trunc(20, 3) * 2", 0, Some(12)),
        ("Integer.div_trunc(20, 3 * 2)", 0, Some(3)),
        ("Integer.div_trunc(-9223372036854775808, -1)", 70, None),
        ("Integer.div_trunc(0, 0)", 71, None),
        ("Integer.div_trunc(1, 0) + (9223372036854775807 + 1)", 71, None),
        ("(9223372036854775807 + 1) + Integer.div_trunc(1, 0)", 70, None),
        ("Integer.div_trunc(-9223372036854775808, 1)", 0, Some(i64::MIN)),
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.join(format!("guest-{i}"));
        fs::write(&path, compile(&source(expr)).unwrap()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let result = run_guest(&path);
        assert_eq!(result.status.code(), Some(code), "{expr}");
        match value {
            Some(n) => assert_eq!(result.stdout, n.to_le_bytes(), "{expr}"),
            None => assert!(result.stdout.is_empty(), "{expr}"),
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn slash_on_integers_is_refused() {
    for body in [
        "return 7 / 2;",
        "return 7/2;",
        "return 1 + 8 / 3 * 2;",
        "return 1/0;",
        "return if true then 42 else 1/0 fi;",
        "return Integer.div_trunc(7 / 2, 1);",
        "return Integer.rem(7 / 2, 1);",
        "const int a = 8 / 2; return a;",
        "val x = 8 / 2; return 42;",
    ] {
        let s = format!("pub fnc main(): int {{ {body} }}");
        assert_eq!(compile(&s), Err(Error::IntDivision), "{body}");
        assert_eq!(
            atto_rust::compile_optimized(&s),
            Err(Error::IntDivision),
            "{body}"
        );
    }
    for s in [
        "fnc half(int x): int { return x / 2; } pub fnc main(): int { return half(8); }",
        "fnc half(int x): int { return Integer.div_trunc(x, 2); } pub fnc main(): int { return half(8 / 2); }",
    ] {
        assert_eq!(compile(s), Err(Error::IntDivision), "{s}");
    }
}

#[test]
fn whole_number_division_is_named() {
    for (body, expected) in [
        ("return Integer.div_trunc(7, 2);", Ok(3)),
        ("return Integer.div_trunc(-7, 2);", Ok(-3)),
        ("return Integer.div_trunc(7, -2);", Ok(-3)),
        ("return Integer.div_trunc(20, Integer.div_trunc(3, 2));", Ok(20)),
        ("const int a = Integer.div_trunc(9, 2); return a;", Ok(4)),
        ("return Integer.div_trunc(1, 0);", Err(Error::DivisionByZero)),
        (
            "return Integer.div_trunc(-9223372036854775808, -1);",
            Err(Error::Overflow),
        ),
    ] {
        let s = format!("pub fnc main(): int {{ {body} }}");
        assert_eq!(evaluate(&parse(&s).unwrap()), expected, "{body}");
    }
    let called = "fnc half(int x): int { return Integer.div_trunc(x, 2); } pub fnc main(): int { return half(9) * 2; }";
    assert_eq!(evaluate(&parse(called).unwrap()), Ok(8));
    for bad in [
        "Integer.div_trunc(1)",
        "Integer.div_trunc(1,2,3)",
        "Integer.div_trunc(1,)",
        "div_trunc(1,2)",
        "Integer.div_floor(1,2)",
    ] {
        assert!(compile(&source(bad)).is_err(), "{bad}");
    }
}

#[test]
fn named_remainder_admission_and_host_reference() {
    for bad in [
        "Integer.rem(1)",
        "Integer.mod(1,2,3)",
        "Integer.foo(1,2)",
        "Integer.rem(1,)",
        "Integer.mod(1,2",
        "1 % 2",
        "rem(1,2)",
    ] {
        assert!(compile(&source(bad)).is_err(), "{bad}");
    }
    for name in ["rem", "mod"] {
        assert_eq!(
            evaluate(&parse(&source(&format!("Integer.{name}(-9223372036854775808,-1)"))).unwrap()),
            Ok(0)
        );
        assert_eq!(
            evaluate(&parse(&source(&format!("Integer.{name}(1,0)"))).unwrap()),
            Err(Error::DivisionByZero)
        );
    }
}
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn named_remainder_native_differential() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = std::env::temp_dir().join(format!("atto-rust-rem-mod-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let xs = [
        i64::MIN,
        i64::MIN + 1,
        -65536,
        -2,
        -1,
        0,
        1,
        2,
        65536,
        i64::MAX - 1,
        i64::MAX,
    ];
    let mut n = 0;
    let mut check = |expr: &str, expected: Result<i64, i32>| {
        let s = source(expr);
        let host = evaluate(&parse(&s).unwrap());
        match expected {
            Ok(v) => assert_eq!(host, Ok(v), "{expr}"),
            Err(70) => assert_eq!(host, Err(Error::Overflow), "{expr}"),
            Err(71) => assert_eq!(host, Err(Error::DivisionByZero), "{expr}"),
            Err(other) => panic!("unexpected fixture code {other}"),
        }
        let path = dir.join(format!("guest-{n}"));
        fs::write(&path, compile(&s).unwrap()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let out = run_guest(&path);
        match expected {
            Ok(v) => {
                assert_eq!(out.status.code(), Some(0), "{expr}");
                assert_eq!(out.stdout, v.to_le_bytes(), "{expr}");
            }
            Err(code) => {
                assert_eq!(out.status.code(), Some(code), "{expr}");
                assert!(out.stdout.is_empty(), "{expr}");
            }
        }
        n += 1;
    };
    for a in xs {
        for b in xs {
            for name in ["rem", "mod"] {
                let expected = if b == 0 {
                    Err(71)
                } else {
                    let (x, y) = (i128::from(a), i128::from(b));
                    Ok(i64::try_from(if name == "rem" {
                        x % y
                    } else {
                        x.rem_euclid(y)
                    })
                    .unwrap())
                };
                check(&format!("Integer.{name}({a},{b})"), expected);
            }
        }
    }
    for (expr, expected) in [
        ("Integer.rem(-7,3)", Ok(-1)),
        ("Integer.mod(-7,-3)", Ok(2)),
        ("Integer.mod(-1,-9223372036854775808)", Ok(i64::MAX)),
        ("Integer.rem(-9223372036854775808,-1)", Ok(0)),
        ("Integer.mod(Integer.rem(-7,3),3)*2", Ok(4)),
        ("Integer.mod(9223372036854775807+1,0)", Err(70)),
        ("Integer.rem(Integer.div_trunc(1,0),9223372036854775807+1)", Err(71)),
        ("Integer.mod(1,0)+1", Err(71)),
    ] {
        check(expr, expected);
    }
    assert_eq!(n, 250);
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn nested_checked_arithmetic_against_independent_oracle() {
    use atto_rust::arithmetic_reference::{checked, Fault, Operation};
    use std::{fs, os::unix::fs::PermissionsExt};
    fn expr(op: Operation, a: &str, b: &str) -> String {
        match op {
            Operation::Add => format!("({a}) + ({b})"),
            Operation::Sub => format!("({a}) - ({b})"),
            Operation::Mul => format!("({a}) * ({b})"),
            Operation::Div => format!("Integer.div_trunc({a}, {b})"),
            Operation::Rem => format!("Integer.rem({a}, {b})"),
            Operation::Mod => format!("Integer.mod({a}, {b})"),
        }
    }
    let dir = std::env::temp_dir().join(format!("atto-rust-nested-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let ops = [
        Operation::Add,
        Operation::Sub,
        Operation::Mul,
        Operation::Div,
        Operation::Rem,
        Operation::Mod,
    ];
    let triples = [
        (i64::MIN, -1, 0),
        (i64::MAX, 1, -1),
        (-7, 3, 2),
        (0, 0, 1),
        (1, i64::MIN, -1),
    ];
    let mut count = 0;
    for (a, b, c) in triples {
        for inner in ops {
            for outer in ops {
                for left in [true, false] {
                    let (s, expected) = if left {
                        (
                            expr(
                                outer,
                                &expr(inner, &a.to_string(), &b.to_string()),
                                &c.to_string(),
                            ),
                            checked(inner, a, b).and_then(|v| checked(outer, v, c)),
                        )
                    } else {
                        (
                            expr(
                                outer,
                                &a.to_string(),
                                &expr(inner, &b.to_string(), &c.to_string()),
                            ),
                            checked(inner, b, c).and_then(|v| checked(outer, a, v)),
                        )
                    };
                    let src = source(&s);
                    let expected_eval = expected.map_err(|f| match f {
                        Fault::Overflow => Error::Overflow,
                        Fault::DivisionByZero => Error::DivisionByZero,
                    });
                    assert_eq!(evaluate(&parse(&src).unwrap()), expected_eval, "{src}");
                    let artifact = compile(&src).unwrap();
                    assert_eq!(artifact, compile(&src).unwrap(), "{src}");
                    let path = dir.join(format!("guest-{count}"));
                    fs::write(&path, artifact).unwrap();
                    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
                    let out = run_guest(&path);
                    match expected_eval {
                        Ok(n) => {
                            assert_eq!(out.status.code(), Some(0), "{src}");
                            assert_eq!(out.stdout, n.to_le_bytes(), "{src}");
                        }
                        Err(Error::Overflow) => {
                            assert_eq!(out.status.code(), Some(70), "{src}");
                            assert!(out.stdout.is_empty(), "{src}");
                        }
                        Err(Error::DivisionByZero) => {
                            assert_eq!(out.status.code(), Some(71), "{src}");
                            assert!(out.stdout.is_empty(), "{src}");
                        }
                        Err(e) => panic!("unexpected error {e:?}"),
                    }
                    count += 1;
                }
            }
        }
    }
    assert_eq!(count, 360);
    fs::remove_dir_all(dir).unwrap();
    println!("executed nested independent oracle guests: {count}");
}

#[test]
fn optimized_admission_and_fault_fallback() {
    use atto_rust::compile_optimized;
    for expr in [
        "9223372036854775807+1",
        "Integer.div_trunc(1,0)",
        "Integer.div_trunc(-9223372036854775808,-1)",
        "0*Integer.div_trunc(1,0)",
        "Integer.div_trunc(1,0)+(9223372036854775807+1)",
        "(9223372036854775807+1)+Integer.div_trunc(1,0)",
    ] {
        let s = source(expr);
        assert_eq!(
            compile_optimized(&s).unwrap(),
            compile(&s).unwrap(),
            "{expr}"
        );
    }
    for s in [
        "actor A {}",
        "pub fnc main(): int { return 1 % 2; }",
        "pub fnc main(): int { return 9223372036854775808; }",
    ] {
        assert_eq!(compile_optimized(s), compile(s));
    }
    assert!(
        compile_optimized(&source("2+3*4")).unwrap().len()
            < compile(&source("2+3*4")).unwrap().len()
    );
}
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn optimized_and_baseline_native_equivalence() {
    use atto_rust::compile_optimized;
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = std::env::temp_dir().join(format!("atto-rust-opt-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let xs = [i64::MIN, -1, 0, 1, i64::MAX];
    let mut count = 0;
    for a in xs {
        for b in xs {
            for op in ["+", "-", "*", "div_trunc", "rem", "mod"] {
                let s = source(&binary(op, a, b));
                let before = compile(&s).unwrap();
                let after = compile_optimized(&s).unwrap();
                let expected = evaluate(&parse(&s).unwrap());
                if expected.is_err() {
                    assert_eq!(before, after, "{s}");
                } else {
                    assert!(after.len() < before.len(), "{s}");
                }
                assert_eq!(after, compile_optimized(&s).unwrap());
                for (label, bytes) in [("base", before), ("opt", after)] {
                    let path = dir.join(format!("{label}-{count}"));
                    fs::write(&path, bytes).unwrap();
                    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
                    let out = run_guest(&path);
                    match &expected {
                        Ok(n) => {
                            assert_eq!(out.status.code(), Some(0), "{s}");
                            assert_eq!(out.stdout, n.to_le_bytes(), "{s}");
                        }
                        Err(Error::Overflow) => {
                            assert_eq!(out.status.code(), Some(70), "{s}");
                            assert!(out.stdout.is_empty());
                        }
                        Err(Error::DivisionByZero) => {
                            assert_eq!(out.status.code(), Some(71), "{s}");
                            assert!(out.stdout.is_empty());
                        }
                        Err(e) => panic!("unexpected error {e:?}"),
                    }
                }
                count += 1;
            }
        }
    }
    assert_eq!(count, 150);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn typed_const_admission_and_values() {
    for (body, value) in [
        ("const int a = 40; int b = 2; return a+b;", 42),
        ("int a = 7; const int b = a*a; return b+a;", 56),
        (
            "const int a = -9223372036854775808; return Integer.mod(a,-1);",
            0,
        ),
        ("const int a = 1+2*3; return a+a;", 14),
    ] {
        let s = format!("pub fnc main(): int {{ {body} }}");
        assert_eq!(evaluate(&parse(&s).unwrap()), Ok(value));
        assert!(compile(&s).is_ok());
        assert!(atto_rust::compile_optimized(&s).is_ok());
    }
    for (body, error) in [
        (
            "const int a = 9223372036854775807+1; return 0;",
            Error::ConstOverflow,
        ),
        ("int a = Integer.div_trunc(1,0); return 0;", Error::ConstDivisionByZero),
        ("int a = a; return a;", Error::UnknownName),
        ("int a = b; int b = 1; return a;", Error::UnknownName),
        (
            "int a = 1; const int a = 2; return a;",
            Error::DuplicateBinding,
        ),
        (
            "const int a = Integer.mod(1,2); return a;",
            Error::Unsupported,
        ),
    ] {
        let s = format!("pub fnc main(): int {{ {body} }}");
        assert_eq!(compile(&s), Err(error));
    }
    for body in [
        "let int a = 1; return a;",
        "int a = 1; a = 2; return a;",
        "const mut int a = 1; return a;",
        "const int a = foo(1); return a;",
    ] {
        let s = format!("pub fnc main(): int {{ {body} }}");
        assert!(compile(&s).is_err());
    }
}

#[test]
fn runtime_val_admission_and_eager_faults() {
    for (body, expected) in [
        ("val int x = 21; return x+x;", Ok(42)),
        (
            "const int k = 2; val x = k+3; val int y = x*x; return x+y;",
            Ok(30),
        ),
        ("val int x = Integer.div_trunc(1,0); return 42;", Err(Error::DivisionByZero)),
        (
            "val int x = 9223372036854775807+1; return 0;",
            Err(Error::Overflow),
        ),
        (
            "val x = Integer.div_trunc(1,0); val y = 9223372036854775807+1; return 0;",
            Err(Error::DivisionByZero),
        ),
        (
            "val x = 9223372036854775807+1; val y = Integer.div_trunc(1,0); return 0;",
            Err(Error::Overflow),
        ),
    ] {
        let s = format!("pub fnc main(): int {{ {body} }}");
        assert_eq!(evaluate(&parse(&s).unwrap()), expected);
        assert_eq!(
            compile(&s).unwrap(),
            atto_rust::compile_optimized(&s).unwrap()
        );
    }
    for body in [
        "val x=x; return x;",
        "val x=y; val y=2; return x;",
        "val x=1; const int y=x; return y;",
        "val x=1; val x=2; return x;",
        "val x=1; x=2; return x;",
        "val mut int x=1; return x;",
    ] {
        let s = format!("pub fnc main(): int {{ {body} }}");
        assert!(compile(&s).is_err(), "{body}");
    }
}
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn runtime_val_native_cases() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = std::env::temp_dir().join(format!("atto-rust-val-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for (i, (body, status, value)) in [
        ("val x=21; return x+x;", 0, 42_i64),
        ("val x=7; val y=x*x; return y-x;", 0, 42),
        ("val x=Integer.div_trunc(1,0); return 42;", 71, 0),
        ("val x=9223372036854775807+1; return 42;", 70, 0),
        ("val x=Integer.div_trunc(1,0); val y=9223372036854775807+1; return 0;", 71, 0),
        ("val x=9223372036854775807+1; val y=Integer.div_trunc(1,0); return 0;", 70, 0),
        ("val x=-7; return Integer.mod(x,3);", 0, 2),
        ("val x=9; val y=x; return y+x;", 0, 18),
    ]
    .into_iter()
    .enumerate()
    {
        let src = format!("pub fnc main(): int {{ {body} }}");
        let path = dir.join(format!("guest-{i}"));
        fs::write(&path, compile(&src).unwrap()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let out = run_guest(&path);
        assert_eq!(out.status.code(), Some(status), "{body}");
        if status == 0 {
            assert_eq!(out.stdout, value.to_le_bytes());
        } else {
            assert!(out.stdout.is_empty());
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn value_if_admission() {
    for (expr, expected) in [
        ("if true then 42 else Integer.div_trunc(1,0) fi", Ok(42)),
        ("if false then Integer.div_trunc(1,0) else 42 fi", Ok(42)),
        ("if 6*7 eq 42 then 42 else Integer.div_trunc(1,0) fi", Ok(42)),
        ("unless false then 42 else Integer.div_trunc(1,0) fi", Ok(42)),
        ("ifnot true then Integer.div_trunc(1,0) else 42 fi", Ok(42)),
        ("if Integer.div_trunc(1,0) eq 0 then 42 else 0 fi", Err(Error::DivisionByZero)),
        (
            "if true then 9223372036854775807+1 else 42 fi",
            Err(Error::Overflow),
        ),
        (
            "if true then if false then Integer.div_trunc(1,0) else 42 fi else Integer.div_trunc(1,0) fi",
            Ok(42),
        ),
    ] {
        let s = source(expr);
        assert_eq!(evaluate(&parse(&s).unwrap()), expected, "{expr}");
        assert_eq!(
            compile(&s).unwrap(),
            atto_rust::compile_optimized(&s).unwrap()
        );
    }
    for expr in [
        "if 1 then 42 else 0 fi",
        "if true then 42 fi",
        "if true then 42 else false fi",
        "if true then 42 else unknown fi",
        "if true then return 42 else 0 fi",
    ] {
        assert!(compile(&source(expr)).is_err(), "{expr}");
    }
    let s = "pub fnc main(): int { const int v = if true then 42 else Integer.div_trunc(1,0) fi; return v; }";
    assert_eq!(evaluate(&parse(s).unwrap()), Ok(42));
    assert!(compile(s).is_ok());
}
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn value_if_native_selected_arm() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = std::env::temp_dir().join(format!("atto-rust-if-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for (i, (expr, status, value)) in [
        ("if true then 42 else Integer.div_trunc(1,0) fi", 0, 42_i64),
        ("if false then Integer.div_trunc(1,0) else 42 fi", 0, 42),
        ("if 6*7 eq 42 then 42 else Integer.div_trunc(1,0) fi", 0, 42),
        ("if 1 eq 2 then Integer.div_trunc(1,0) else 42 fi", 0, 42),
        ("ifnot true then Integer.div_trunc(1,0) else 42 fi", 0, 42),
        ("unless false then 42 else Integer.div_trunc(1,0) fi", 0, 42),
        ("if Integer.div_trunc(1,0) eq 0 then 42 else 0 fi", 71, 0),
        ("if true then 9223372036854775807+1 else 42 fi", 70, 0),
        ("if false then 42 else Integer.div_trunc(1,0) fi", 71, 0),
        (
            "if true then if false then Integer.div_trunc(1,0) else 42 fi else Integer.div_trunc(1,0) fi",
            0,
            42,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.join(format!("guest-{i}"));
        fs::write(&path, compile(&source(expr)).unwrap()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let out = run_guest(&path);
        assert_eq!(out.status.code(), Some(status), "{expr}");
        if status == 0 {
            assert_eq!(out.stdout, value.to_le_bytes());
        } else {
            assert!(out.stdout.is_empty());
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn cfg_phi_native_runtime_bindings() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = std::env::temp_dir().join(format!("atto-rust-cfg-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for (i, (body, status, value)) in [
        ("val x=if false then Integer.div_trunc(1,0) else 21 fi; return x+x;", 0, 42_i64),
        ("return 2+(if true then 40 else Integer.div_trunc(1,0) fi);", 0, 42),
        ("val x=21; return if x eq 21 then x+x else Integer.div_trunc(1,0) fi;", 0, 42),
        ("val x=if true then Integer.div_trunc(1,0) else 21 fi; return 42;", 71, 0),
        (
            "val x=if true then 9223372036854775807+1 else 21 fi; return 42;",
            70,
            0,
        ),
        (
            "return (if true then 40 else 0 fi)+(if false then Integer.div_trunc(1,0) else 2 fi);",
            0,
            42,
        ),
        (
            "val x=if true then 40 else Integer.div_trunc(1,0) fi; val y=if x eq 40 then 2 else Integer.div_trunc(1,0) fi; return x+y;",
            0,
            42,
        ),
        (
            "return if (if true then 2 else Integer.div_trunc(1,0) fi) eq 2 then 42 else 0 fi;",
            0,
            42,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let src = format!("pub fnc main(): int {{ {body} }}");
        let bytes = compile(&src).unwrap();
        assert_eq!(bytes, atto_rust::compile_optimized(&src).unwrap());
        let path = dir.join(format!("guest-{i}"));
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let out = run_guest(&path);
        assert_eq!(out.status.code(), Some(status), "{body}");
        if status == 0 {
            assert_eq!(out.stdout, value.to_le_bytes());
        } else {
            assert!(out.stdout.is_empty());
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
