//! Loopback HTTP actor interoperability. Execute with verification/mixed_width.sh.
use atto_rust::http_actor::{serialize_request, Config, DecodedRequest, HttpServer};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::time::Duration;

const INPUTS: [i64; 4] = [
    4_294_967_297,
    -4_294_967_297,
    9_007_199_254_740_993,
    -9_007_199_254_740_993,
];

fn isolated(port: u16, n: i64) -> i64 {
    let mut request = serialize_request(&DecodedRequest {
        method: "GET".into(),
        path: "/isolated".into(),
        query: vec![("n".into(), n.to_string())],
    });
    request.extend_from_slice(b" HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    stream.write_all(&request).unwrap();
    let mut response = String::new();
    stream.take(4096).read_to_string(&mut response).unwrap();
    let (header, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(header.starts_with("HTTP/1.1 200 "), "{response}");
    let actual: i64 = body.strip_prefix("isolated:").unwrap().parse().unwrap();
    assert_eq!(actual, 3 * n + 100);
    actual
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let mut config = Config::multi_threaded();
    config.upstream_delay_ms = 5;
    let server = HttpServer::start(config).unwrap();
    if args.len() == 3 && args[1] == "--arm-peer" {
        assert_eq!(usize::BITS, 32);
        assert!(!cfg!(target_has_atomic = "64"));
        let port = args[2].parse().unwrap();
        println!("{}", server.port());
        std::io::stdout().flush().unwrap();
        for n in INPUTS {
            let result = isolated(port, n);
            println!("{result}");
            std::io::stdout().flush().unwrap();
        }
        // Keep the ARM listener alive until the other peer completes.
        let mut done = [0; 1];
        std::io::stdin().read_exact(&mut done).unwrap();
        assert_eq!(done, [1]);
    } else {
        assert_eq!(usize::BITS, 64);
        assert!(cfg!(target_has_atomic = "64"));
        assert_eq!(args.len(), 2);
        let mut child = Command::new("qemu-arm")
            .args([
                "-cpu",
                "arm926",
                &args[1],
                "--arm-peer",
                &server.port().to_string(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let port: u16 = lines.next().unwrap().unwrap().parse().unwrap();
        for n in INPUTS {
            let result: i64 = lines.next().unwrap().unwrap().parse().unwrap();
            assert_eq!(result, 3 * n + 100);
            assert_eq!(isolated(port, result), 9 * n + 400);
        }
        child.stdin.take().unwrap().write_all(&[1]).unwrap();
        assert!(child.wait().unwrap().success());
    }
    let metrics = server.metrics();
    assert_eq!(metrics.suspended, INPUTS.len());
    assert_eq!(metrics.resumed, INPUTS.len());
    server.shutdown();
}
