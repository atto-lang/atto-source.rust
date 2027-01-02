use atto_rust::{compile, run_guest, GuestOutcome};
const SOURCE: &str = include_str!("../compiler/actor-init/native.atto");
#[test]
fn single_turn_startup() {
    assert_eq!(run_guest(SOURCE, &[]).unwrap(), GuestOutcome::Done(42));
    let param = SOURCE
        .replace("main()", "main(int input)")
        .replace("40 + 2", "input + 2");
    assert_eq!(run_guest(&param, &[47]).unwrap(), GuestOutcome::Done(49));
    let computed = param.replace("data.seed - data.step", "(data.seed - data.step) * 2 + 1");
    assert_eq!(run_guest(&computed, &[40]).unwrap(), GuestOutcome::Done(85));
    assert!(compile(&computed.replace("data.seed", "n")).is_err());
    let changed = SOURCE.replace("a.send(0)", "a.send(n)");
    assert_eq!(run_guest(&changed, &[]).unwrap(), GuestOutcome::Done(51));
    for (from, to) in [
        ("step = 2;", ""),
        ("step = 2;", "seed = 1;"),
        ("data.seed", "data.unknown"),
        ("const data", "let data"),
        ("n + 2", "true"),
        (
            "self.handle_state(critical-write",
            "val x = self.take_init(); self.handle_state(critical-write",
        ),
        (
            "self.handle_state(critical-read |s| -> s.count)",
            "self.count",
        ),
        ("critical-write", "critical-read"),
        ("s.count =", "other.count ="),
        ("set n <-", "n ="),
        ("state { let int count; }", "let int count;"),
    ] {
        assert!(SOURCE.contains(from));
        assert!(compile(&SOURCE.replace(from, to)).is_err(), "{from}");
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn execute_native_startup() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("actor-init-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("guest");
    std::fs::write(&path, compile(SOURCE).unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let output = std::process::Command::new(&path).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, 42i64.to_le_bytes());
}

#[test]
fn supervised_mailbox_restores_committed_state() {
    use atto_rust::runtime::startup::{Event::*, Failure::*, Worker};
    let start = |data: &[i64]| data[0].checked_add(data[1]);
    let receive = |state: &mut i64, n: i64| {
        if n == 0 {
            *state = 777;
            return None;
        }
        *state = state.checked_add(n)?;
        Some(*state)
    };
    let mut caller = [38, 2];
    let mut w = Worker::spawn(&caller, start, receive, 1, 4, 56).unwrap();
    caller[0] = 99;
    let mut sibling = Worker::spawn(&caller, start, receive, 0, 2, 40).unwrap();
    assert_eq!(w.reserved_bytes(), 56);
    assert!(matches!(
        Worker::spawn(&[i64::MAX, 1], start, receive, 1, 2, 40),
        Err(Startup)
    ));
    assert!(matches!(
        Worker::spawn(&caller, start, receive, 1, 4, 55),
        Err(Limit)
    ));
    for n in [4, 0, 2, 3] {
        w.send(n).unwrap();
    }
    assert_eq!(w.send(4), Err(Full));
    assert_eq!(w.step(1), Ok(Some(Reply(44))));
    assert_eq!(w.step(1), Ok(Some(Restarted(2))));
    assert_eq!(w.step(1), Err(Stale));
    w.send(1).unwrap();
    for n in [46, 49, 50] {
        assert_eq!(w.step(2), Ok(Some(Reply(n))));
    }
    sibling.send(-1).unwrap();
    assert_eq!(sibling.step(1), Ok(Some(Reply(100))));
    w.send(0).unwrap();
    assert_eq!(w.step(2), Err(Exhausted));
    assert_eq!(w.reserved_bytes(), 0);
    assert_eq!(w.send(1), Err(Retired));
}
