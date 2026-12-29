//! Header-profile integration tests: generated `.atto.h` must compile
//! as both C and C++ (qualification gate 6, syntax-only form).

use std::process::Command;

const SRC: &str = "pub fnc main(n: int, upstream: int): int { return n + upstream; }";

fn compiler_available(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[test]
fn c_header_compiles_as_c_and_cpp_when_compilers_available() {
    if !compiler_available("cc") || !compiler_available("c++") {
        return;
    }
    let dir = std::env::temp_dir().join(format!("atto-header-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let header = dir.join("generated.atto.h");
    std::fs::write(&header, atto_rust::header::emit_c_header(SRC).unwrap()).unwrap();
    for (compiler, lang, std) in [("cc", "c", "c11"), ("c++", "cpp", "c++17")] {
        let output = Command::new(compiler)
            .args([
                &format!("-std={std}"),
                "-fsyntax-only",
                header.to_str().unwrap(),
            ])
            .output()
            .unwrap_or_else(|_| panic!("{compiler} failed to start"));
        assert!(
            output.status.success(),
            "{compiler} ({lang}) rejected generated header: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_emits_all_three_views() {
    let dir = std::env::temp_dir().join(format!("atto-header-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("main.atto");
    std::fs::write(&input, SRC).unwrap();
    let exe = env!("CARGO_BIN_EXE_attoc-rust");
    for (flag, needle) in [
        ("--emit-header=atto", "pub fnc main"),
        ("--emit-header=c", "int64_t atto_main"),
        ("--emit-abi", "\"symbol\":\"atto_main\""),
    ] {
        let output = Command::new(exe)
            .args([flag, input.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{flag}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(needle),
            "{flag} output missing {needle}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
