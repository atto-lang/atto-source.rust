#![cfg(all(target_os="linux",target_arch="x86_64"))]
use std::{fs,process::Command};
#[test]
fn native_guest() {
    let dir=std::env::temp_dir().join(format!("atto-native-{}",std::process::id()));
    fs::create_dir(&dir).unwrap();
    for x in [i64::MIN,-1,0,1,42,i64::MAX] {
        let source=format!("pub fnc main(): int {{ return {x}; }}");
        fs::write(dir.join("guest.atto"),source).unwrap();
        let out=Command::new(env!("CARGO_BIN_EXE_atto-rust-stage0")).arg(dir.join("guest.atto")).output().unwrap();
        assert!(out.status.success()); assert_eq!(out.stdout.len(),11);
        fs::write(dir.join("guest.bin"),out.stdout).unwrap();
        fs::write(dir.join("guest.S"),".text\n.globl atto_guest\n.type atto_guest,@function\natto_guest:\n.incbin \"guest.bin\"\n.section .note.GNU-stack,\"\",@progbits\n").unwrap();
        fs::write(dir.join("host.rs"),format!("extern \"C\" {{ fn atto_guest() -> i64; }} fn main() {{ assert_eq!(unsafe {{ atto_guest() }}, {x}i64); }}")).unwrap();
        assert!(Command::new("cc").current_dir(&dir).args(["-c","guest.S","-o","guest.o"]).status().unwrap().success());
        assert!(Command::new("rustc").current_dir(&dir).args(["host.rs","-C","link-arg=guest.o","-o","guest"]).status().unwrap().success());
        assert!(Command::new(dir.join("guest")).status().unwrap().success());
    }
    fs::write(dir.join("guest.atto"),"actor A {}").unwrap();
    let out=Command::new(env!("CARGO_BIN_EXE_atto-rust-stage0")).arg(dir.join("guest.atto")).output().unwrap();
    assert!(!out.status.success()); assert!(out.stdout.is_empty());
    fs::remove_dir_all(dir).unwrap();
}
