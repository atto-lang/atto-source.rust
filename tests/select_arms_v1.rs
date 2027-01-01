//! The shared select-arms corpus: every rejection must match byte for byte, and
//! every accepted program must compute the recorded result.
use atto_rust::{evaluate, select_arms, Error};

struct Case<'a> {
    name: &'a str,
    expect: &'a str,
    source: &'a str,
    output: &'a str,
}
fn corpus() -> Vec<Case<'static>> {
    let text = include_str!("select_arms_v1/corpus.txt");
    let cases: Vec<Case> = text
        .split("=== ")
        .skip(1)
        .map(|record| {
            let (name, rest) = record.split_once("\n--- ").unwrap();
            let (expect, rest) = rest.split_once('\n').unwrap();
            let (source, output) = rest.split_once("--- output\n").unwrap();
            Case { name, expect, source, output }
        })
        .collect();
    assert!(cases.len() >= 100, "corpus is truncated");
    cases
}

#[test]
fn corpus_results() {
    let mut accepted = 0;
    for c in corpus() {
        if c.expect.starts_with("reject") {
            assert_eq!(select_arms::lower(c.source).unwrap_err(), c.output.trim_end(), "{}", c.name);
            continue;
        }
        let e = select_arms::parse(c.source).unwrap_or_else(|e| panic!("{}: {e}", c.name));
        let want = match c.expect.strip_prefix("result ") {
            Some(n) => Ok(n.parse().unwrap()),
            None => Err(Error::Overflow),
        };
        assert_eq!(evaluate(&e), want, "{}", c.name);
        assert!(select_arms::compile(c.source).is_ok(), "{}", c.name);
        accepted += 1;
    }
    assert!(accepted >= 40);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn corpus_native() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("atto-rust-select-arms-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    for c in corpus().iter().filter(|c| !c.expect.starts_with("reject")) {
        let path = dir.join(c.name);
        std::fs::write(&path, select_arms::compile(c.source).unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let out = (0..100)
            .find_map(|_| match std::process::Command::new(&path).output() {
                Err(e) if e.raw_os_error() == Some(26) => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    None
                }
                other => Some(other.unwrap()),
            })
            .expect("guest stayed busy");
        match c.expect.strip_prefix("result ") {
            Some(n) => {
                assert_eq!(out.stdout, n.parse::<i64>().unwrap().to_le_bytes(), "{}", c.name);
                assert!(out.status.success(), "{}", c.name);
            }
            None => assert_eq!(out.status.code(), Some(70), "{}", c.name),
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
