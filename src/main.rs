#![forbid(unsafe_code)]
use std::io::{Read, Write};
use std::path::Path;
use std::{fs, process::ExitCode};

#[cfg(all(feature = "native-session-v1", target_os = "linux", target_arch = "x86_64"))]
mod native_session;
#[cfg(all(feature = "native-buffer-v1", target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
mod native_buffer;
#[cfg(all(
    target_os = "linux",
    any(
        all(feature = "native-session-v1", target_arch = "x86_64"),
        all(feature = "native-buffer-v1", any(target_arch = "x86_64", target_arch = "aarch64"))
    )
))]
mod native_object;

fn run() -> Result<(), String> {
    let a: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(all(feature = "native-buffer-v1", target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    if a.first().is_some_and(|s| s == "--native-dep-v1") {
        return native_buffer::run(&a);
    }
    #[cfg(all(feature = "native-session-v1", target_os = "linux", target_arch = "x86_64"))]
    if a.first().is_some_and(|s| s == "--native-session-v1") {
        let asm = native_session::emit(&a)?;
        return std::io::stdout().lock().write_all(&asm).map_err(|e|e.to_string());
    }
    if a.len() == 1 && a[0] == "--version" {
        println!("attoc-rust {} (NOT_CERTIFIED)", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if a.len() == 1 && a[0] == "--help" {
        println!("attoc-rust --check FILE | attoc-rust compile FILE -o OUTPUT | attoc-rust compile --optimize FILE -o OUTPUT | attoc-rust --emit-header=atto FILE | attoc-rust --emit-header=c FILE | attoc-rust --emit-abi FILE | attoc-rust --select-arms-v1 --check FILE | attoc-rust --select-arms-v1 compile FILE -o OUTPUT");
        return Ok(());
    }
    if a.first().is_some_and(|s| s == "--select-arms-v1") {
        return select_arms(&a[1..]);
    }
    if a.len() == 2
        && (a[0] == "--emit-header=atto" || a[0] == "--emit-header=c" || a[0] == "--emit-abi")
    {
        let mut source = String::new();
        fs::File::open(&a[1])
            .map_err(|e| e.to_string())?
            .take((atto_rust::MAX_SOURCE + 1) as u64)
            .read_to_string(&mut source)
            .map_err(|e| e.to_string())?;
        let text = if a[0] == "--emit-header=atto" {
            atto_rust::header::emit_attoh(&source)
        } else if a[0] == "--emit-header=c" {
            atto_rust::header::emit_c_header(&source)
        } else {
            atto_rust::header::emit_abi(&source)
        }
        .map_err(|e| format!("E_{e:?}").to_uppercase())?;
        print!("{text}");
        return Ok(());
    }
    let (input, output, folding) = if a.len() == 2 && a[0] == "--check" {
        (&a[1], None, false)
    } else if a.len() == 4 && a[0] == "compile" && a[2] == "-o" {
        (&a[1], Some(&a[3]), false)
    } else if a.len() == 5 && a[0] == "compile" && a[1] == "--optimize" && a[3] == "-o" {
        (&a[2], Some(&a[4]), true)
    } else {
        return Err("E_USAGE".into());
    };
    let mut source = String::new();
    fs::File::open(input)
        .map_err(|e| e.to_string())?
        .take((atto_rust::MAX_SOURCE + 1) as u64)
        .read_to_string(&mut source)
        .map_err(|e| e.to_string())?;
    let artifact = (if folding {
        atto_rust::compile_optimized(&source)
    } else {
        atto_rust::compile(&source)
    })
    .map_err(|e| match e {
        atto_rust::Error::Callback(reason) => format!("E_CALLBACK_{reason}"),
        atto_rust::Error::Module(code) => code.into(),
        atto_rust::Error::ConstOverflow => "E_CONST_OVERFLOW".into(),
        atto_rust::Error::ConstDivisionByZero => "E_CONST_DIVISION_BY_ZERO".into(),
        atto_rust::Error::UnknownName => "E_UNKNOWN_NAME".into(),
        atto_rust::Error::DuplicateBinding => "E_DUPLICATE_BINDING".into(),
        atto_rust::Error::IntDivision => "E_INT_DIVISION: '/' on two integers gives a double, which this compiler does not support here; use Integer.div_trunc(a, b) for whole-number division".into(),
        other => format!("E_{other:?}").to_uppercase(),
    })?;
    if let Some(output) = output {
        write_new(Path::new(output), &artifact)?;
    }
    Ok(())
}
fn select_arms(a: &[std::ffi::OsString]) -> Result<(), String> {
    let (input, output) = if a.len() == 2 && a[0] == "--check" {
        (&a[1], None)
    } else if a.len() == 4 && a[0] == "compile" && a[2] == "-o" {
        (&a[1], Some(&a[3]))
    } else {
        return Err("E_USAGE".into());
    };
    let mut source = String::new();
    fs::File::open(input)
        .map_err(|e| e.to_string())?
        .take((atto_rust::select_arms::MAX_SELECT_SOURCE + 1) as u64)
        .read_to_string(&mut source)
        .map_err(|e| e.to_string())?;
    let artifact = atto_rust::select_arms::compile(&source)?;
    match output {
        Some(output) => write_new(Path::new(output), &artifact),
        None => Ok(()),
    }
}
#[cfg(unix)]
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(path)
        .map_err(|e| e.to_string())?;
    if let Err(e) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(e.to_string());
    }
    Ok(())
}
#[cfg(not(unix))]
fn write_new(_path: &Path, _bytes: &[u8]) -> Result<(), String> {
    Err("E_UNSUPPORTED_HOST".into())
}
mod machine_v1;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--machine-v1") {
        return machine_v1::run(&args);
    }

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
