use atto_rust::{compile, evaluate, parse, Error};

fn source(e: &str) -> String { format!("pub fnc main(): int {{ return {e}; }}") }

#[test]
fn rejected_before_artifact() {
    for s in ["actor A {}", "pub fnc main(): int { return 1 / 2; }",
        "pub fnc main(): int { return 9223372036854775808; }",
        "pub fnc main(): int { return 1; } extra",
        "pub fnc main(): int { return 1; } pub fnc main(): int { return 2; }"] {
        assert!(compile(s).is_err(), "{s}");
    }
    assert!(matches!(compile(&" ".repeat(4097)), Err(Error::Limit)));
    assert!(matches!(compile(&source(&format!("{}1{}", "(".repeat(33), ")".repeat(33)))), Err(Error::Limit)));
}

#[test]
fn deterministic_bytes() {
    let s = source("2 + 3 * 4");
    assert_eq!(compile(&s).unwrap(), compile(&s).unwrap());
    assert_eq!(evaluate(&parse(&s).unwrap()), Ok(14));
}

#[cfg(all(target_os="linux",target_arch="x86_64"))]
#[test]
fn native_differential() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::fs;
    let dir = std::env::temp_dir().join(format!("atto-rust-native-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("guest");
    let values = [i64::MIN, i64::MIN+1, -65536, -2, -1, 0, 1, 2, 65536, i64::MAX-1, i64::MAX];
    let mut count = 0;
    for a in values {
        for b in values {
            for op in ["+", "-", "*"] {
                let s = source(&format!("({a}) {op} ({b})"));
                let expected = evaluate(&parse(&s).unwrap());
                fs::write(&path, compile(&s).unwrap()).unwrap();
                fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
                let output = Command::new(&path).output().unwrap();
                match expected {
                    Ok(n) => { assert!(output.status.success(), "{s}"); assert_eq!(output.stdout, n.to_le_bytes(), "{s}"); }
                    Err(Error::Overflow) => { assert_eq!(output.status.code(), Some(70), "{s}"); assert!(output.stdout.is_empty()); }
                    Err(e) => panic!("unexpected reference error {e:?}"),
                }
                count += 1;
            }
        }
    }
    for (expr, expected) in [("2 + 3 * 4", Some(14_i64)), ("(2 + 3) * 4", Some(20)), ("9223372036854775807 + 1 - 1", None)] {
        fs::write(&path, compile(&source(expr)).unwrap()).unwrap();
        let result = Command::new(&path).output().unwrap();
        match expected { Some(n) => { assert!(result.status.success()); assert_eq!(result.stdout,n.to_le_bytes()); }, None => assert_eq!(result.status.code(),Some(70)) }
        count += 1;
    }
    fs::remove_dir_all(dir).unwrap();
    println!("executed native guest cases: {count}");
    assert_eq!(count,366);
}

#[test]
fn checked_host_reference_boundaries() {
    let xs = [i64::MIN,i64::MIN+1,-65536,-2,-1,0,1,2,65536,i64::MAX-1,i64::MAX];
    for a in xs { for b in xs {
        for (symbol, expected) in [("+",a.checked_add(b)),("-",a.checked_sub(b)),("*",a.checked_mul(b))] {
            let expr = parse(&source(&format!("({a}) {symbol} ({b})"))).unwrap();
            assert_eq!(evaluate(&expr),expected.ok_or(Error::Overflow));
        }
    }}
}
