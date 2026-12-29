//! Demo: `atto-http-demo [--single|--multi]`
//! Serves /shared?n=, /isolated?n=, /isolated?n=&cancel=1, /fail, /untrusted
//! on 127.0.0.1:<ephemeral>. Prints the port, then serves until Ctrl-C.

#![forbid(unsafe_code)]
use atto_rust::http_actor::{Config, HttpServer};

fn main() {
    let single = std::env::args().any(|a| a == "--single");
    let server = HttpServer::start(if single {
        Config::single_threaded()
    } else {
        Config::multi_threaded()
    })
    .expect("bind server");
    println!("atto-http-demo listening on 127.0.0.1:{}", server.port());
    println!(
        "try: curl 'http://127.0.0.1:{}/isolated?n=3'  (suspends, then resumes)",
        server.port()
    );
    println!(
        "try: curl 'http://127.0.0.1:{}/shared?n=3'    (pooled shared actor)",
        server.port()
    );
    println!(
        "try: curl 'http://127.0.0.1:{}/untrusted'     (fail-closed: no verified TenantVM)",
        server.port()
    );
    std::thread::park();
}
