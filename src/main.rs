#![forbid(unsafe_code)]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--version" {
        println!("attoc-rust 0.1.0 (NOT_CERTIFIED)");
    } else if args.len() == 1 && args[0] == "--help" {
        println!("Stage-0 bootstrap; no source compilation supported.");
    } else {
        eprintln!("E_UNSUPPORTED: source compilation is not implemented");
        std::process::exit(2);
    }
}
