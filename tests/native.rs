use atto_rust::{compile, evaluate, parse, Error};

fn source(e: &str) -> String { format!("pub fnc main(): int {{ return {e}; }}") }

#[test]
fn rejected_before_artifact() {
    for s in ["actor A {}", "pub fnc main(): int { return 1 % 2; }",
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
    let values = [i64::MIN, -2, -1, 0, 1, 2, i64::MAX];
    let mut count = 0;
    for a in values {
        for b in values {
            for op in ["+", "-", "*", "/"] {
                let s = source(&format!("({a}) {op} ({b})"));
                let expected = evaluate(&parse(&s).unwrap());
                let path = dir.join(format!("guest-{count}"));
                fs::write(&path, compile(&s).unwrap()).unwrap();
                fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
                let output = Command::new(&path).output().unwrap();
                match expected {
                    Ok(n) => { assert!(output.status.success(), "{s}"); assert_eq!(output.stdout, n.to_le_bytes(), "{s}"); }
                    Err(Error::Overflow) => { assert_eq!(output.status.code(), Some(70), "{s}"); assert!(output.stdout.is_empty()); }
                    Err(Error::DivisionByZero) => { assert_eq!(output.status.code(), Some(71), "{s}"); assert!(output.stdout.is_empty()); }
                    Err(e) => panic!("unexpected reference error {e:?}"),
                }
                count += 1;
            }
        }
    }
    for (expr, expected) in [("2 + 3 * 4", Some(14_i64)), ("(2 + 3) * 4", Some(20)), ("9223372036854775807 + 1 - 1", None)] {
        let path = dir.join(format!("guest-{count}"));
        fs::write(&path, compile(&source(expr)).unwrap()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let result = Command::new(&path).output().unwrap();
        match expected { Some(n) => { assert!(result.status.success()); assert_eq!(result.stdout,n.to_le_bytes()); }, None => assert_eq!(result.status.code(),Some(70)) }
        count += 1;
    }
    fs::remove_dir_all(dir).unwrap();
    println!("executed native guest cases: {count}");
    assert_eq!(count,199);
}

#[test]
fn independent_checked_host_reference() {
    // Consolidated boundary corpus from PRs #3 and #4.
    let values=[i64::MIN,i64::MIN+1,-65536,-2,-1,0,1,2,65536,i64::MAX-1,i64::MAX];
    let mut cases=0;
    for a in values { for b in values { for op in ["+","-","*","/"] {
        let (x,y)=(i128::from(a),i128::from(b));
        let wide=match op { "+"=>Some(x+y),"-"=>Some(x-y),"*"=>Some(x*y),_=>x.checked_div(y) };
        let oracle=wide.and_then(|n|i64::try_from(n).ok());
        let checked=match op { "+"=>a.checked_add(b),"-"=>a.checked_sub(b),"*"=>a.checked_mul(b),_=>a.checked_div(b) };
        assert_eq!(checked,oracle);
        {
            let s=source(&format!("({a}) {op} ({b})"));
            assert_eq!(evaluate(&parse(&s).unwrap()).ok(),oracle);
        }
        cases+=1;
    }}}
    assert_eq!(cases,484);
}
#[cfg(all(target_os="linux",target_arch="x86_64"))]
#[test]
fn cli_constant_and_negative_admission() {
    use std::{fs,process::Command};
    let dir=std::env::temp_dir().join(format!("atto-rust-cli-{}",std::process::id()));
    fs::create_dir(&dir).unwrap();
    let input=dir.join("guest.atto"); let output=dir.join("guest");
    let cli=env!("CARGO_BIN_EXE_attoc-rust");
    for value in [i64::MIN,-1,0,1,42,i64::MAX] {
        fs::write(&input,source(&value.to_string())).unwrap();
        let result=Command::new(cli).arg("compile").arg(&input).arg("-o").arg(&output).output().unwrap();
        assert!(result.status.success(),"{:?}",result.stderr);
        let result=Command::new(&output).output().unwrap();
        assert!(result.status.success()); assert_eq!(result.stdout,value.to_le_bytes());
        let before=fs::read(&output).unwrap();
        assert!(!Command::new(cli).arg("compile").arg(&input).arg("-o").arg(&output).output().unwrap().status.success());
        assert_eq!(fs::read(&output).unwrap(),before);
        fs::remove_file(&output).unwrap();
    }
    for invalid in ["","actor A {}","pub fnc main(): int { return 9223372036854775808; }","pub fnc main(): int { return 1; } trailing"] {
        fs::write(&input,invalid).unwrap();
        assert!(!Command::new(cli).arg("compile").arg(&input).arg("-o").arg(&output).output().unwrap().status.success());
        assert!(!output.exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_os="linux",target_arch="x86_64"))]
#[test]
fn division_order_and_fault_precedence() {
    use std::{fs,process::Command,os::unix::fs::PermissionsExt};
    let dir=std::env::temp_dir().join(format!("atto-rust-division-{}",std::process::id()));
    fs::create_dir(&dir).unwrap();
    for (i,(expr,code,value)) in [
        ("-7 / 3",0,Some(-2_i64)), ("7 / -3",0,Some(-2)),
        ("-7 / -3",0,Some(2)), ("20 / 3 * 2",0,Some(12)),
        ("20 / (3 * 2)",0,Some(3)), ("-9223372036854775808 / -1",70,None),
        ("0 / 0",71,None), ("(1 / 0) + (9223372036854775807 + 1)",71,None),
        ("(9223372036854775807 + 1) + (1 / 0)",70,None),
        ("-9223372036854775808 / 1",0,Some(i64::MIN))
    ].into_iter().enumerate() {
        let path=dir.join(format!("guest-{i}"));
        fs::write(&path,compile(&source(expr)).unwrap()).unwrap();
        fs::set_permissions(&path,fs::Permissions::from_mode(0o700)).unwrap();
        let result=Command::new(&path).output().unwrap();
        assert_eq!(result.status.code(),Some(code),"{expr}");
        match value { Some(n)=>assert_eq!(result.stdout,n.to_le_bytes(),"{expr}"), None=>assert!(result.stdout.is_empty(),"{expr}") }
    }
    fs::remove_dir_all(dir).unwrap();
}
