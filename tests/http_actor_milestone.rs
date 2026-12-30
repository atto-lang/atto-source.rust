//! End-to-end milestone: real TCP HTTP through reactor -> codec -> mailbox ->
//! exclusive actor -> stackless suspension -> completion -> resume -> codec ->
//! reactor, under single- and multi-threaded configurations, with
//! cancellation, failure/restart, overload and untrusted fail-closed injected.

use atto_rust::http_actor::{Config, GuestPrograms, HttpServer};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

fn get(port: u16, path: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    // SO_RCVTIMEO expiry surfaces as WouldBlock on Linux; the overload
    // flood can legitimately take longer than a few seconds to drain.
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
        .unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    let status: u16 = raw
        .split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse()
        .unwrap_or(0);
    let body = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

#[test]
fn http_responses_come_from_compiled_atto_guest_sources() {
    // The same GuestPrograms the server loads at startup produce the
    // values the HTTP tests assert over the wire.
    let guests = GuestPrograms::load().unwrap();
    assert_eq!(guests.shared.run(&[("n", 3), ("counter", 1)]).unwrap(), 4);
    assert_eq!(
        guests.isolated.run(&[("n", 3), ("upstream", 103)]).unwrap(),
        109
    );
    assert_eq!(
        guests.fail.run(&[("divisor", 0)]),
        Err(atto_rust::Error::DivisionByZero)
    );
}

#[test]
fn isolated_suspends_and_another_actor_continues() {
    let server = HttpServer::start(Config::multi_threaded()).unwrap();
    let port = server.port();
    let iso = std::thread::spawn(move || {
        let t = Instant::now();
        let r = get(port, "/isolated?n=3");
        (t.elapsed(), r)
    });
    std::thread::sleep(Duration::from_millis(20));
    let t = Instant::now();
    let shared = get(port, "/shared?n=3");
    let shared_elapsed = t.elapsed();
    let (iso_elapsed, iso_resp) = iso.join().unwrap();
    assert_eq!(shared.0, 200);
    assert_eq!(shared.1, "shared:4"); // counter 1: 3 + 1
    assert_eq!(iso_resp, (200, "isolated:109".to_string())); // 3*2 + (100+3)
    assert!(
        shared_elapsed < iso_elapsed,
        "shared actor must finish while isolated is suspended"
    );
    let m = server.metrics();
    assert!(m.suspended >= 1 && m.resumed >= 1, "{m:?}");
    server.shutdown();
    assert!(
        server.metrics().reclaimed_arenas >= 2,
        "arenas reclaimed on shutdown"
    );
}

#[test]
fn single_and_multi_threaded_are_equivalent() {
    for cfg in [Config::single_threaded(), Config::multi_threaded()] {
        let server = HttpServer::start(cfg).unwrap();
        assert_eq!(
            get(server.port(), "/isolated?n=5"),
            (200, "isolated:115".to_string())
        );
        assert_eq!(get(server.port(), "/shared?n=1").0, 200);
        server.shutdown();
    }
}

#[test]
fn cancellation_failure_restart_and_untrusted_fail_closed() {
    let server = HttpServer::start(Config::multi_threaded()).unwrap();
    let port = server.port();
    assert_eq!(
        get(port, "/isolated?n=3&cancel=1"),
        (504, "cancelled".to_string())
    );
    assert_eq!(get(port, "/fail"), (500, "actor failed".to_string()));
    assert_eq!(
        get(port, "/untrusted"),
        (
            403,
            "untrusted actor requires verified TenantVM".to_string()
        )
    );
    // After failure + restart, the next request still works.
    assert_eq!(
        get(port, "/isolated?n=2"),
        (200, "isolated:106".to_string())
    );
    let m = server.metrics();
    assert!(
        m.cancelled >= 1 && m.failures >= 1 && m.restarts >= 1 && m.untrusted_rejected >= 1,
        "{m:?}"
    );
    server.shutdown();
}

#[test]
fn overload_returns_503_from_bounded_mailbox() {
    let mut cfg = Config::multi_threaded();
    cfg.mailbox_capacity = 1;
    cfg.upstream_delay_ms = 200;
    let server = HttpServer::start(cfg).unwrap();
    let port = server.port();
    // Flood the pooled shared actor: its mailbox holds at most one envelope.
    // Whether a given envelope finds the mailbox full is a race between the
    // reactor's decode drain and the scheduler, so flood in rounds until a
    // rejection is observed (bounded; each round is 64 concurrent clients).
    let mut statuses = Vec::new();
    for _ in 0..16 {
        let mut handles = Vec::new();
        for _ in 0..64 {
            handles.push(std::thread::spawn(move || get(port, "/shared?n=1")));
        }
        for h in handles {
            statuses.push(h.join().unwrap().0);
        }
        if statuses.contains(&503) {
            break;
        }
    }
    assert!(
        statuses.contains(&503),
        "expected overload rejection, got {statuses:?}"
    );
    assert!(
        statuses.contains(&200),
        "some requests must still succeed: {statuses:?}"
    );
    assert!(server.metrics().overload_rejected >= 1);
    server.shutdown();
}

#[test]
fn retired_isolated_requests_leave_the_registry() {
    use atto_rust::http_actor::ActorKind;
    for reject in [false, true] {
        let mut config = Config::multi_threaded();
        config.upstream_delay_ms = 1;
        if reject {
            config.mailbox_byte_budget = 1;
        }
        let server = HttpServer::start(config).unwrap();
        for _ in 0..32 {
            let status = get(server.port(), "/isolated?n=3").0;
            assert_eq!(status, if reject { 503 } else { 200 });
        }
        if !reject {
            assert_eq!(get(server.port(), "/fail").0, 500);
            assert_eq!(get(server.port(), "/isolated?n=3&cancel=1").0, 504);
            assert_eq!(get(server.port(), "/missing").0, 404);
        }
        let until = Instant::now() + Duration::from_secs(3);
        while server.generation_of(ActorKind::Isolated).is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(server.generation_of(ActorKind::Isolated), None);
        server.shutdown();
    }
}
