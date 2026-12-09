use std::{env,fs,io::{self,Write},process::ExitCode};
fn run() -> Result<(),String> {
    let mut a=env::args_os().skip(1);
    let first=a.next().ok_or("usage: atto-rust-stage0 FILE.atto")?;
    if a.next().is_some(){return Err("E_ARGUMENTS".into());}
    if first == "--version" { println!("attoc-rust 0.1.0 (NOT_CERTIFIED)"); return Ok(()); }
    if first == "--help" { println!("Stage-0 bootstrap; compile a bounded scalar Attolang source file to x86-64 code.\nusage: atto-rust-stage0 FILE.atto"); return Ok(()); }
    let path=first;
    let f=fs::File::open(path).map_err(|e| e.to_string())?;
    use std::io::Read;
    let mut bytes=Vec::new(); f.take(4097).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    let source=std::str::from_utf8(&bytes).map_err(|_|"E_ENCODING")?;
    let value=atto_rust_stage0::parse(source)?;
    io::stdout().lock().write_all(&atto_rust_stage0::emit_x64(value)).map_err(|e|e.to_string())?;
    Ok(())
}
fn main()->ExitCode{match run(){Ok(())=>ExitCode::SUCCESS,Err(e)=>{eprintln!("{e}");ExitCode::from(2)}}}
