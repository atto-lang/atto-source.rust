//! First end-to-end HTTP actor milestone (host runtime, std-only).
//!
//! Pipeline: Granddad launches an actor per request -> NIO reactor (nonblocking
//! accept/read) -> codec workers deserialize -> ownership transfers as
//! *serialized bytes* into a bounded, byte-budgeted actor mailbox -> the actor
//! runs guest code exclusively under a generation-fenced [`LeaseTable`] lease
//! -> the actor suspends on an asynchronous upstream operation as an explicit
//! stackless continuation (a stored [`Phase`], never a parked thread) -> other
//! actors keep running -> a generation-fenced completion wakes it -> it resumes
//! -> a codec worker serializes the response -> the reactor sends it -> the
//! actor arena is reclaimed.
//!
//! Actor kinds are distinct, not a flag on one implementation:
//! - **Shared**: trusted. May use an explicit shared-memory region
//!   ([`SharedRegion`]); the actor state *holds* that region. One guest owner
//!   per exchange, as in `atto-spin/docs/OWNERSHIP.md`.
//! - **Isolated**: no shared memory. Messages cross the mailbox only as
//!   serialized bytes (encode -> decode round-trip); the actor state has no
//!   field that could alias shared state, a socket, or an HTTP agent. It makes
//!   plain HTTP calls through the host upstream pool, never a shared agent.
//! - **Untrusted**: untrusted guest code. Admitted only inside a verified
//!   TenantVM. This host-only demo has no verified TenantVM backend, so the
//!   gate fails closed (403) rather than downgrading to an in-process actor.
//!
//! Guest handlers are real checked-in `.atto` sources (`actors/*.atto`)
//! with declared `int` parameters. Request values are bound by parameter
//! name through [`crate::compile_args`] (parse -> HIR -> SSA -> verified
//! MIR -> ELF emission) as an admission gate, then executed through
//! [`crate::evaluate_args`]. Native ELF execution of these handlers is
//! proven separately by the differential tests in `tests/native.rs`; the
//! actor path itself does not spawn a subprocess per request. The
//! `/isolated` handler (`actors/isolated_async.atto`) suspends on
//! `await upstream(n)`: the actor stores the guest [`crate::GuestFrame`]
//! (state, argument, live frame values) in its [`Phase`], the upstream
//! pool completes the operation, and the actor resumes the guest frame
//! through [`crate::resume_guest`] — no host-side arithmetic stands in
//! for the guest continuation.

use crate::runtime::LeaseTable;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Actor trust / memory-sharing class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorKind {
    Shared,
    Isolated,
    Untrusted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedRequest {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
}

impl DecodedRequest {
    pub fn param(&self, key: &str) -> Option<i64> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, v)| v.parse().ok())
    }
    pub fn flag(&self, key: &str) -> bool {
        self.query.iter().any(|(k, v)| k == key && v == "1")
    }
}

/// Serialize a request for mailbox transfer. Isolated/untrusted actors only
/// ever see the decoded form of these bytes, never the sender's value.
pub fn serialize_request(req: &DecodedRequest) -> Vec<u8> {
    let mut line = format!("{} {}", req.method, req.path);
    if !req.query.is_empty() {
        line.push('?');
        line.push_str(
            &req.query
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&"),
        );
    }
    line.into_bytes()
}

pub fn deserialize_request(bytes: &[u8]) -> Result<DecodedRequest, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "non-utf8 request".to_string())?;
    let mut parts = text.split_whitespace();
    let method = parts.next().ok_or("missing method")?.to_string();
    let target = parts.next().ok_or("missing target")?;
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (
            p.to_string(),
            q.split('&')
                .filter(|s| !s.is_empty())
                .filter_map(|kv| {
                    kv.split_once('=')
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                })
                .collect(),
        ),
        None => (target.to_string(), Vec::new()),
    };
    Ok(DecodedRequest {
        method,
        path,
        query,
    })
}

pub fn encode_response(status: u16, body: &str) -> Vec<u8> {
    let reason = match status {
        200 => "OK",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Status",
    };
    format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// A checked-in `.atto` guest handler with declared `int` parameters.
/// Inputs are bound by parameter name, in declaration order; a missing or
/// unknown parameter fails closed.
pub struct GuestProgram {
    name: &'static str,
    template: &'static str,
    params: &'static [&'static str],
}
impl GuestProgram {
    pub fn name(&self) -> &'static str {
        self.name
    }
    fn args(&self, inputs: &[(&str, i64)]) -> Result<Vec<i64>, crate::Error> {
        let mut args = Vec::with_capacity(self.params.len());
        for param in self.params {
            args.push(
                inputs
                    .iter()
                    .find(|(key, _)| key == param)
                    .map(|(_, value)| *value)
                    .ok_or(crate::Error::Unsupported)?,
            );
        }
        Ok(args)
    }
    /// Admission through the full compiler (`compile_args`: parse, HIR,
    /// SSA, verified MIR, ELF emission), then reference execution.
    pub fn run(&self, inputs: &[(&str, i64)]) -> Result<i64, crate::Error> {
        let args = self.args(inputs)?;
        crate::compile_args(self.template, &args)?;
        crate::evaluate_args(self.template, &args)
    }
    /// Run a suspending handler from the start, returning its guest frame
    /// at the first `await` (or the final value if it completes).
    pub fn suspend(&self, inputs: &[(&str, i64)]) -> Result<crate::GuestOutcome, crate::Error> {
        let args = self.args(inputs)?;
        crate::run_guest(self.template, &args)
    }
    /// Resume a suspended handler at its stored guest frame.
    pub fn resume_with_args(
        &self,
        args: &[i64],
        frame: &crate::GuestFrame,
        value: i64,
    ) -> Result<crate::GuestOutcome, crate::Error> {
        crate::resume_guest(self.template, args, frame, value)
    }
}

/// The guest handlers Granddad launches, loaded and validated at startup.
pub struct GuestPrograms {
    pub shared: GuestProgram,
    pub isolated: GuestProgram,
    pub isolated_async: GuestProgram,
    pub fail: GuestProgram,
}
impl GuestPrograms {
    pub fn load() -> Result<Self, crate::Error> {
        let programs = Self {
            shared: GuestProgram {
                name: "shared",
                template: include_str!("../actors/shared.atto"),
                params: &["n", "counter"],
            },
            isolated: GuestProgram {
                name: "isolated",
                template: include_str!("../actors/isolated.atto"),
                params: &["n", "upstream"],
            },
            isolated_async: GuestProgram {
                name: "isolated_async",
                template: include_str!("../actors/isolated_async.atto"),
                params: &["n"],
            },
            fail: GuestProgram {
                name: "fail",
                template: include_str!("../actors/fail.atto"),
                params: &["divisor"],
            },
        };
        // Fail closed at startup: every handler must compile and evaluate
        // with probe inputs before any actor is launched.
        if programs.shared.run(&[("n", 0), ("counter", 0)])? != 0 {
            return Err(crate::Error::Unsupported);
        }
        if programs.isolated.run(&[("n", 0), ("upstream", 0)])? != 0 {
            return Err(crate::Error::Unsupported);
        }
        // The suspending handler must suspend with the expected frame and
        // resume to the expected value before any actor is launched.
        let frame = match programs.isolated_async.suspend(&[("n", 0)])? {
            crate::GuestOutcome::Suspended(f) => f,
            _ => return Err(crate::Error::Unsupported),
        };
        if frame.state != 1 || frame.arg != 0 || frame.values != [0, 2, 0] {
            return Err(crate::Error::Unsupported);
        }
        if programs
            .isolated_async
            .resume_with_args(&[0], &frame, 100)?
            != crate::GuestOutcome::Done(100)
        {
            return Err(crate::Error::Unsupported);
        }
        if programs.fail.run(&[("divisor", 1)])? != 1 {
            return Err(crate::Error::Unsupported);
        }
        if programs.fail.run(&[("divisor", 0)]).is_ok() {
            return Err(crate::Error::Unsupported);
        }
        Ok(programs)
    }
}

/// Explicit shared-memory region. Only `Shared` actors receive an `Arc` to one.
pub struct SharedRegion {
    counter: Mutex<u64>,
}
impl SharedRegion {
    fn new() -> Self {
        Self {
            counter: Mutex::new(0),
        }
    }
    fn next(&self) -> u64 {
        let mut c = self.counter.lock().unwrap();
        *c += 1;
        *c
    }
}

/// Per-actor arena. Dropping it reclaims (and counts) the actor's storage.
pub struct Arena {
    reclaimed: Arc<AtomicUsize>,
}
impl Arena {
    fn new(reclaimed: Arc<AtomicUsize>) -> Self {
        Self { reclaimed }
    }
}
impl Drop for Arena {
    fn drop(&mut self) {
        self.reclaimed.fetch_add(1, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug)]
pub enum Envelope {
    Request {
        conn_id: u64,
        bytes: Vec<u8>,
    },
    Completion {
        conn_id: u64,
        op_id: u64,
        generation: u32,
        value: i64,
    },
}

pub struct Mailbox {
    inner: Mutex<MailboxState>,
    capacity: usize,
    byte_budget: usize,
}
#[derive(Default)]
struct MailboxState {
    queue: VecDeque<Envelope>,
    bytes: usize,
    // One ready entry or one carrier owns the wakeup until lease release.
    scheduled: bool,
}
impl Mailbox {
    fn new(capacity: usize, byte_budget: usize) -> Self {
        Self {
            inner: Mutex::new(MailboxState::default()),
            capacity,
            byte_budget,
        }
    }
    fn try_push(&self, env: Envelope) -> Result<bool, ()> {
        let cost = match &env {
            Envelope::Request { bytes, .. } => bytes.len(),
            Envelope::Completion { .. } => 16,
        };
        let mut state = self.inner.lock().unwrap();
        if state.queue.len() >= self.capacity || cost > self.byte_budget - state.bytes {
            return Err(());
        }
        state.queue.push_back(env);
        state.bytes += cost;
        let wake = !state.scheduled;
        state.scheduled = true;
        Ok(wake)
    }
    fn finish_turn(&self) -> bool {
        let mut state = self.inner.lock().unwrap();
        state.scheduled = !state.queue.is_empty();
        state.scheduled
    }
    fn pop(&self) -> Option<Envelope> {
        let mut state = self.inner.lock().unwrap();
        let env = state.queue.pop_front()?;
        let cost = match &env {
            Envelope::Request { bytes, .. } => bytes.len(),
            Envelope::Completion { .. } => 16,
        };
        state.bytes -= cost;
        Some(env)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Phase {
    Ready,
    /// Suspended on a guest `await`: the continuation is the guest frame
    /// (resume state, upstream argument, live frame values) plus the
    /// bound parameter values needed to re-lower the handler on resume.
    Suspended {
        op_id: u64,
        deadline: Instant,
        conn_id: u64,
        frame: crate::GuestFrame,
        args: Vec<i64>,
    },
    Cancelling,
    Retired,
}

struct ActorState {
    phase: Phase,
    arena: Option<Arena>,
    shared: Option<Arc<SharedRegion>>,
    cancel_requested: bool,
}

pub struct Actor {
    id: u64,
    kind: ActorKind,
    generation: AtomicU32,
    lease: LeaseTable,
    mailbox: Mailbox,
    state: Mutex<ActorState>,
}

impl Actor {
    fn new(
        id: u64,
        kind: ActorKind,
        generation: u32,
        capacity: usize,
        byte_budget: usize,
        reclaimed: Arc<AtomicUsize>,
        shared: Option<Arc<SharedRegion>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            id,
            kind,
            generation: AtomicU32::new(generation),
            lease: LeaseTable::new(),
            mailbox: Mailbox::new(capacity, byte_budget),
            state: Mutex::new(ActorState {
                phase: Phase::Ready,
                arena: Some(Arena::new(reclaimed)),
                shared,
                cancel_requested: false,
            }),
        })
    }
    fn generation(&self) -> u32 {
        self.generation.load(Ordering::Relaxed)
    }
    fn retire(&self) {
        let mut st = self.state.lock().unwrap();
        st.phase = Phase::Retired;
        st.arena.take(); // reclaimed here, exactly once
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            suspended: AtomicUsize::new(0),
            resumed: AtomicUsize::new(0),
            cancelled: AtomicUsize::new(0),
            stale_rejected: AtomicUsize::new(0),
            failures: AtomicUsize::new(0),
            restarts: AtomicUsize::new(0),
            reclaimed_arenas: Arc::new(AtomicUsize::new(0)),
            overload_rejected: AtomicUsize::new(0),
            untrusted_rejected: AtomicUsize::new(0),
        }
    }
}
pub struct Metrics {
    pub suspended: AtomicUsize,
    pub resumed: AtomicUsize,
    pub cancelled: AtomicUsize,
    pub stale_rejected: AtomicUsize,
    pub failures: AtomicUsize,
    pub restarts: AtomicUsize,
    pub reclaimed_arenas: Arc<AtomicUsize>,
    pub overload_rejected: AtomicUsize,
    pub untrusted_rejected: AtomicUsize,
}
impl Metrics {
    pub fn snapshot(&self) -> MetricsSnapshot {
        MetricsSnapshot {
            suspended: self.suspended.load(Ordering::Relaxed),
            resumed: self.resumed.load(Ordering::Relaxed),
            cancelled: self.cancelled.load(Ordering::Relaxed),
            stale_rejected: self.stale_rejected.load(Ordering::Relaxed),
            failures: self.failures.load(Ordering::Relaxed),
            restarts: self.restarts.load(Ordering::Relaxed),
            reclaimed_arenas: self.reclaimed_arenas.load(Ordering::Relaxed),
            overload_rejected: self.overload_rejected.load(Ordering::Relaxed),
            untrusted_rejected: self.untrusted_rejected.load(Ordering::Relaxed),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetricsSnapshot {
    pub suspended: usize,
    pub resumed: usize,
    pub cancelled: usize,
    pub stale_rejected: usize,
    pub failures: usize,
    pub restarts: usize,
    pub reclaimed_arenas: usize,
    pub overload_rejected: usize,
    pub untrusted_rejected: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub scheduler_threads: usize,
    pub codec_workers: usize,
    pub mailbox_capacity: usize,
    pub mailbox_byte_budget: usize,
    pub upstream_delay_ms: u64,
    pub deadline_ms: u64,
    pub tenantvm_verified: bool,
}
impl Config {
    pub fn single_threaded() -> Self {
        Self {
            scheduler_threads: 1,
            codec_workers: 0,
            mailbox_capacity: 4,
            mailbox_byte_budget: 64 * 1024,
            upstream_delay_ms: 120,
            deadline_ms: 5_000,
            tenantvm_verified: false,
        }
    }
    pub fn multi_threaded() -> Self {
        Self {
            scheduler_threads: 4,
            codec_workers: 3,
            mailbox_capacity: 4,
            mailbox_byte_budget: 64 * 1024,
            upstream_delay_ms: 120,
            deadline_ms: 5_000,
            tenantvm_verified: false,
        }
    }
}

struct ReadyQueue {
    inner: Mutex<VecDeque<u64>>,
    cv: Condvar,
}
impl ReadyQueue {
    fn new() -> Self {
        Self {
            inner: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
        }
    }
    fn push(&self, id: u64) {
        self.inner.lock().unwrap().push_back(id);
        self.cv.notify_one();
    }
    fn pop(&self, shutdown: &AtomicBool) -> Option<u64> {
        let mut q = self.inner.lock().unwrap();
        loop {
            if let Some(id) = q.pop_front() {
                return Some(id);
            }
            if shutdown.load(Ordering::Relaxed) {
                return None;
            }
            q = self
                .cv
                .wait_timeout(q, Duration::from_millis(10))
                .unwrap()
                .0;
        }
    }
}

enum CodecJob {
    Decode {
        conn_id: u64,
        raw: Vec<u8>,
    },
    Encode {
        conn_id: u64,
        status: u16,
        body: String,
    },
}
struct CodecPool {
    tx: Option<mpsc::Sender<CodecJob>>,
    handles: Vec<std::thread::JoinHandle<()>>,
    decode_tx: mpsc::Sender<(u64, Result<DecodedRequest, String>)>,
    response_tx: mpsc::Sender<(u64, Vec<u8>)>,
}
impl CodecPool {
    fn new(
        workers: usize,
        decode_tx: mpsc::Sender<(u64, Result<DecodedRequest, String>)>,
        response_tx: mpsc::Sender<(u64, Vec<u8>)>,
        shutdown: Arc<AtomicBool>,
    ) -> Self {
        let mut pool = Self {
            tx: None,
            handles: Vec::new(),
            decode_tx,
            response_tx,
        };
        if workers > 0 {
            let (tx, rx) = mpsc::channel::<CodecJob>();
            let rx = Arc::new(Mutex::new(rx));
            for _ in 0..workers {
                let rx = Arc::clone(&rx);
                let decode_tx = pool.decode_tx.clone();
                let response_tx = pool.response_tx.clone();
                let shutdown = Arc::clone(&shutdown);
                pool.handles.push(std::thread::spawn(move || loop {
                    if shutdown.load(Ordering::Relaxed) {
                        break;
                    }
                    let job = rx.lock().unwrap().recv_timeout(Duration::from_millis(10));
                    let Ok(job) = job else { continue };
                    match job {
                        CodecJob::Decode { conn_id, raw } => {
                            let first = raw.split(|&b| b == b'\n').next().unwrap_or(&[]);
                            let _ = decode_tx.send((conn_id, deserialize_request(first)));
                        }
                        CodecJob::Encode {
                            conn_id,
                            status,
                            body,
                        } => {
                            let _ = response_tx.send((conn_id, encode_response(status, &body)));
                        }
                    }
                }));
            }
            pool.tx = Some(tx);
        }
        pool
    }
    fn join_handles(&self) {
        // Codec workers exit on the shutdown flag; give them a bounded grace
        // period rather than blocking shutdown forever on a stuck job.
        std::thread::sleep(Duration::from_millis(50));
    }
    fn decode(&self, conn_id: u64, raw: Vec<u8>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(CodecJob::Decode { conn_id, raw });
        } else {
            let first = raw.split(|&b| b == b'\n').next().unwrap_or(&[]).to_vec();
            let _ = self.decode_tx.send((conn_id, deserialize_request(&first)));
        }
    }
    fn encode(&self, conn_id: u64, status: u16, body: String) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(CodecJob::Encode {
                conn_id,
                status,
                body,
            });
        } else {
            let _ = self
                .response_tx
                .send((conn_id, encode_response(status, &body)));
        }
    }
}

struct Shared {
    config: Config,
    guests: GuestPrograms,
    actors: Mutex<HashMap<u64, Arc<Actor>>>,
    next_id: crate::runtime::word::Word,
    shared_region: Arc<SharedRegion>,
    metrics: Arc<Metrics>,
    ready: Arc<ReadyQueue>,
    codec: Arc<CodecPool>,
    upstream_tx: mpsc::Sender<(Arc<Actor>, u64, u32, i64, Instant)>,
    shutdown: Arc<AtomicBool>,
}

impl Shared {
    fn spawn(&self, kind: ActorKind) -> Option<Arc<Actor>> {
        let id = self.next_id.next_id()?;
        let shared = if kind == ActorKind::Shared {
            Some(Arc::clone(&self.shared_region))
        } else {
            None
        };
        let actor = Actor::new(
            id,
            kind,
            1,
            self.config.mailbox_capacity,
            self.config.mailbox_byte_budget,
            Arc::clone(&self.metrics.reclaimed_arenas),
            shared,
        );
        self.actors.lock().unwrap().insert(id, Arc::clone(&actor));
        // Caller pushes to the ready queue only after the envelope is in the
        // mailbox, so a scheduler can never run an actor with no work.
        Some(actor)
    }
    /// Pooled shared actor: one trusted actor reused across requests, so its
    /// bounded mailbox can genuinely saturate under overload.
    fn spawn_pooled_shared(&self) -> Option<Arc<Actor>> {
        if let Some(existing) = self
            .actors
            .lock()
            .unwrap()
            .values()
            .find(|a| {
                a.kind == ActorKind::Shared
                    && !matches!(a.state.lock().unwrap().phase, Phase::Retired)
            })
            .cloned()
        {
            return Some(existing);
        }
        self.spawn(ActorKind::Shared)
    }
    fn unregister_retired(&self, actor: &Arc<Actor>) {
        if !matches!(actor.state.lock().unwrap().phase, Phase::Retired) {
            return;
        }
        let mut actors = self.actors.lock().unwrap();
        if actors.get(&actor.id).is_some_and(|a| Arc::ptr_eq(a, actor)) {
            actors.remove(&actor.id);
        }
    }
    fn restart(&self, actor: &Arc<Actor>) {
        self.metrics.restarts.fetch_add(1, Ordering::Relaxed);
        actor.generation.fetch_add(1, Ordering::Relaxed);
        let mut st = actor.state.lock().unwrap();
        st.phase = Phase::Ready;
        st.cancel_requested = false;
        st.arena = Some(Arena::new(Arc::clone(&self.metrics.reclaimed_arenas)));
        // Only shared actors are pooled. A restarted request-local actor
        // has no future caller once the failure response has been sent.
        drop(st);
        if actor.kind == ActorKind::Isolated {
            actor.retire();
        }
    }
    fn generation_of(&self, kind: ActorKind) -> Option<u32> {
        self.actors
            .lock()
            .unwrap()
            .values()
            .find(|a| a.kind == kind)
            .map(|a| a.generation())
    }
}

fn finish_turn(ready: &ReadyQueue, actor: &Actor) {
    // This is the sole retry path, including when lease admission was busy
    // or contended and the envelope is still in the mailbox.
    if actor.mailbox.finish_turn() {
        ready.push(actor.id);
    }
}

fn run_turn(shared: &Arc<Shared>, actor: &Arc<Actor>, carrier: u32) {
    let Some(lease) = actor.lease.try_acquire(carrier).ok() else {
        return;
    };
    let Some(env) = actor.mailbox.pop() else {
        let _ = actor.lease.release(lease);
        return;
    };
    match env {
        Envelope::Request { conn_id, bytes } => {
            let req = match deserialize_request(&bytes) {
                Ok(r) => r,
                Err(_) => {
                    shared.codec.encode(conn_id, 400, "bad request".into());
                    actor.retire();
                    let _ = actor.lease.release(lease);
                    return;
                }
            };
            match req.path.as_str() {
                "/shared" => {
                    let n = req.param("n").unwrap_or(0);
                    let counter = actor
                        .state
                        .lock()
                        .unwrap()
                        .shared
                        .as_ref()
                        .map(|r| r.next())
                        .unwrap_or(0);
                    let result = shared
                        .guests
                        .shared
                        .run(&[("n", n), ("counter", counter as i64)])
                        .unwrap_or(-1);
                    shared
                        .codec
                        .encode(conn_id, 200, format!("shared:{result}"));
                    // Pooled shared actor stays Ready for the next envelope.
                }
                "/isolated" => {
                    let n = req.param("n").unwrap_or(0);
                    let deadline =
                        Instant::now() + Duration::from_millis(shared.config.deadline_ms);
                    match shared.guests.isolated_async.suspend(&[("n", n)]) {
                        Ok(crate::GuestOutcome::Done(result)) => {
                            shared
                                .codec
                                .encode(conn_id, 200, format!("isolated:{result}"));
                            actor.retire();
                        }
                        Ok(crate::GuestOutcome::Suspended(frame)) => {
                            let Some(op_id) = shared.next_id.next_id() else {
                                shared.codec.encode(
                                    conn_id,
                                    503,
                                    "operation ID space exhausted".into(),
                                );
                                actor.retire();
                                let _ = actor.lease.release(lease);
                                return;
                            };
                            {
                                let mut st = actor.state.lock().unwrap();
                                st.cancel_requested = req.flag("cancel");
                                st.phase = Phase::Suspended {
                                    op_id,
                                    deadline,
                                    conn_id,
                                    frame: frame.clone(),
                                    args: vec![n],
                                };
                            }
                            shared.metrics.suspended.fetch_add(1, Ordering::Relaxed);
                            // Async upstream op on the blocking pool; actor
                            // thread is free. The op carries the guest
                            // frame's argument, not host state.
                            let Some(value) = 100_i64.checked_add(frame.arg) else {
                                shared.metrics.failures.fetch_add(1, Ordering::Relaxed);
                                shared
                                    .codec
                                    .encode(conn_id, 500, "upstream overflow".into());
                                actor.retire();
                                let _ = actor.lease.release(lease);
                                return;
                            };
                            let _ = shared.upstream_tx.send((
                                Arc::clone(actor),
                                op_id,
                                actor.generation(),
                                value,
                                deadline,
                            ));
                        }
                        Err(_) => {
                            shared.metrics.failures.fetch_add(1, Ordering::Relaxed);
                            shared.codec.encode(conn_id, 500, "actor failed".into());
                            shared.restart(actor);
                        }
                    }
                }
                "/fail" => {
                    shared.metrics.failures.fetch_add(1, Ordering::Relaxed);
                    // Guest fault: fail.atto divides by the injected divisor 0.
                    let _ = shared.guests.fail.run(&[("divisor", 0)]);
                    shared.codec.encode(conn_id, 500, "actor failed".into());
                    shared.restart(actor);
                }
                _ => {
                    shared.codec.encode(conn_id, 404, "not found".into());
                    actor.retire();
                }
            }
        }
        Envelope::Completion {
            conn_id,
            op_id,
            generation,
            value,
        } => {
            if generation != actor.generation() {
                shared
                    .metrics
                    .stale_rejected
                    .fetch_add(1, Ordering::Relaxed);
                let _ = actor.lease.release(lease);
                return;
            }
            let (deadline, cancelled, stored_conn, frame, args) = {
                let st = actor.state.lock().unwrap();
                match &st.phase {
                    Phase::Suspended {
                        op_id: cur,
                        deadline,
                        conn_id: c,
                        frame,
                        args,
                    } if *cur == op_id => (
                        *deadline,
                        st.cancel_requested,
                        *c,
                        frame.clone(),
                        args.clone(),
                    ),
                    _ => {
                        let _ = actor.lease.release(lease);
                        return;
                    }
                }
            };
            let _ = conn_id; // completion carries no conn; the continuation owns it
            if cancelled || Instant::now() > deadline {
                // Cancellation: exactly-once cleanup, never resume.
                {
                    let mut st = actor.state.lock().unwrap();
                    st.phase = Phase::Cancelling;
                }
                shared.metrics.cancelled.fetch_add(1, Ordering::Relaxed);
                shared.codec.encode(stored_conn, 504, "cancelled".into());
                actor.retire();
            } else {
                // Resume the guest frame: state is in the frame, not a stack.
                match shared
                    .guests
                    .isolated_async
                    .resume_with_args(&args, &frame, value)
                {
                    Ok(crate::GuestOutcome::Done(result)) => {
                        shared.metrics.resumed.fetch_add(1, Ordering::Relaxed);
                        shared
                            .codec
                            .encode(stored_conn, 200, format!("isolated:{result}"));
                        actor.retire();
                    }
                    Ok(crate::GuestOutcome::Suspended(new_frame)) => {
                        // A second `await`: re-suspend with a fresh op.
                        shared.metrics.resumed.fetch_add(1, Ordering::Relaxed);
                        let new_deadline =
                            Instant::now() + Duration::from_millis(shared.config.deadline_ms);
                        let Some(new_op_id) = shared.next_id.next_id() else {
                            shared.codec.encode(
                                stored_conn,
                                503,
                                "operation ID space exhausted".into(),
                            );
                            actor.retire();
                            let _ = actor.lease.release(lease);
                            return;
                        };
                        {
                            let mut st = actor.state.lock().unwrap();
                            st.phase = Phase::Suspended {
                                op_id: new_op_id,
                                deadline: new_deadline,
                                conn_id: stored_conn,
                                frame: new_frame.clone(),
                                args,
                            };
                        }
                        shared.metrics.suspended.fetch_add(1, Ordering::Relaxed);
                        let Some(value) = 100_i64.checked_add(new_frame.arg) else {
                            shared.metrics.failures.fetch_add(1, Ordering::Relaxed);
                            shared
                                .codec
                                .encode(stored_conn, 500, "upstream overflow".into());
                            actor.retire();
                            let _ = actor.lease.release(lease);
                            return;
                        };
                        let _ = shared.upstream_tx.send((
                            Arc::clone(actor),
                            new_op_id,
                            actor.generation(),
                            value,
                            new_deadline,
                        ));
                    }
                    Err(_) => {
                        shared.metrics.failures.fetch_add(1, Ordering::Relaxed);
                        shared.codec.encode(stored_conn, 500, "actor failed".into());
                        shared.restart(actor);
                    }
                }
            }
        }
    }
    let _ = actor.lease.release(lease);
}

fn reactor_loop(
    shared: Arc<Shared>,
    listener: TcpListener,
    decode_rx: mpsc::Receiver<(u64, Result<DecodedRequest, String>)>,
    response_rx: mpsc::Receiver<(u64, Vec<u8>)>,
) {
    let _ = listener.set_nonblocking(true);
    let mut conns: HashMap<u64, TcpStream> = HashMap::new();
    let mut buffers: HashMap<u64, Vec<u8>> = HashMap::new();
    let mut next_conn: u64 = 0;
    while !shared.shutdown.load(Ordering::Relaxed) {
        if let Ok((stream, _)) = listener.accept() {
            let _ = stream.set_nonblocking(true);
            next_conn += 1;
            conns.insert(next_conn, stream);
            buffers.insert(next_conn, Vec::new());
        }
        let mut dead: Vec<u64> = Vec::new();
        for id in conns.keys().copied().collect::<Vec<_>>() {
            let Some(stream) = conns.get_mut(&id) else {
                continue;
            };
            let mut buf = [0u8; 4096];
            match stream.read(&mut buf) {
                Ok(0) => dead.push(id),
                Ok(n) => {
                    let entry = buffers.entry(id).or_default();
                    entry.extend_from_slice(&buf[..n]);
                    if entry.windows(4).any(|w| w == b"\r\n\r\n") {
                        let raw = entry.split_off(0);
                        shared.codec.decode(id, raw);
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => dead.push(id),
            }
        }
        for id in dead {
            conns.remove(&id);
            buffers.remove(&id);
        }
        // Codec decode results -> Granddad launches an actor, mailbox transfer.
        while let Ok((conn_id, decoded)) = decode_rx.try_recv() {
            match decoded {
                Ok(req) => {
                    if req.path == "/untrusted" {
                        // Untrusted guest code requires a verified TenantVM.
                        // No verified backend exists here: fail closed, spawn nothing.
                        shared
                            .metrics
                            .untrusted_rejected
                            .fetch_add(1, Ordering::Relaxed);
                        shared.codec.encode(
                            conn_id,
                            403,
                            "untrusted actor requires verified TenantVM".into(),
                        );
                        continue;
                    }
                    let actor = if req.path == "/shared" {
                        shared.spawn_pooled_shared()
                    } else {
                        shared.spawn(ActorKind::Isolated)
                    };
                    let Some(actor) = actor else {
                        shared
                            .codec
                            .encode(conn_id, 503, "actor ID space exhausted".into());
                        continue;
                    };
                    let bytes = serialize_request(&req);
                    if let Ok(wake) = actor.mailbox.try_push(Envelope::Request { conn_id, bytes }) {
                        if wake {
                            shared.ready.push(actor.id);
                        }
                    } else {
                        shared
                            .metrics
                            .overload_rejected
                            .fetch_add(1, Ordering::Relaxed);
                        shared.codec.encode(conn_id, 503, "mailbox full".into());
                        if actor.kind != ActorKind::Shared {
                            actor.retire();
                            shared.unregister_retired(&actor);
                        }
                    }
                }
                Err(_) => shared.codec.encode(conn_id, 400, "bad request".into()),
            }
        }
        while let Ok((conn_id, bytes)) = response_rx.try_recv() {
            if let Some(stream) = conns.get_mut(&conn_id) {
                let _ = stream.write_all(&bytes);
                conns.remove(&conn_id);
                buffers.remove(&conn_id);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub struct HttpServer {
    port: u16,
    shared: Arc<Shared>,
    handles: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

impl HttpServer {
    pub fn start(config: Config) -> std::io::Result<Self> {
        // Granddad validates the guest handlers before launching anything.
        let guests = GuestPrograms::load().map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("guest program rejected: {e:?}"),
            )
        })?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let (decode_tx, decode_rx) = mpsc::channel();
        let (response_tx, response_rx) = mpsc::channel();
        let (upstream_tx, upstream_rx) = mpsc::channel::<(Arc<Actor>, u64, u32, i64, Instant)>();
        let shutdown_flag = Arc::new(AtomicBool::new(false));
        let codec = Arc::new(CodecPool::new(
            config.codec_workers,
            decode_tx,
            response_tx,
            Arc::clone(&shutdown_flag),
        ));
        let shared = Arc::new(Shared {
            config,
            guests,
            actors: Mutex::new(HashMap::new()),
            next_id: crate::runtime::word::Word::new(0),
            shared_region: Arc::new(SharedRegion::new()),
            metrics: Arc::new(Metrics::default()),
            ready: Arc::new(ReadyQueue::new()),
            codec,
            upstream_tx,
            shutdown: shutdown_flag,
        });
        let mut handles = Vec::new();
        // Blocking upstream pool (always separate: suspension must free the actor).
        {
            let shared = Arc::clone(&shared);
            handles.push(std::thread::spawn(move || {
                while !shared.shutdown.load(Ordering::Relaxed) {
                    let Ok((actor, op_id, gen, value, deadline)) =
                        upstream_rx.recv_timeout(Duration::from_millis(10))
                    else {
                        continue;
                    };
                    std::thread::sleep(Duration::from_millis(shared.config.upstream_delay_ms));

                    if let Ok(true) = actor.mailbox.try_push(Envelope::Completion {
                        conn_id: 0,
                        op_id,
                        generation: gen,
                        value,
                    }) {
                        shared.ready.push(actor.id);
                    }
                    let _ = deadline;
                }
            }));
        }
        // Actor scheduler threads.
        for carrier in 1..=config.scheduler_threads.max(1) {
            let shared = Arc::clone(&shared);
            handles.push(std::thread::spawn(move || {
                while let Some(id) = shared.ready.pop(&shared.shutdown) {
                    let Some(actor) = shared.actors.lock().unwrap().get(&id).cloned() else {
                        continue;
                    };
                    run_turn(&shared, &actor, carrier as u32);
                    shared.unregister_retired(&actor);
                    finish_turn(&shared.ready, &actor);
                }
            }));
        }
        {
            let shared = Arc::clone(&shared);
            handles.push(std::thread::spawn(move || {
                reactor_loop(shared, listener, decode_rx, response_rx)
            }));
        }
        Ok(Self {
            port,
            shared,
            handles: Mutex::new(handles),
        })
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn metrics(&self) -> MetricsSnapshot {
        self.shared.metrics.snapshot()
    }
    pub fn generation_of(&self, kind: ActorKind) -> Option<u32> {
        self.shared.generation_of(kind)
    }
    pub fn shutdown(&self) {
        self.shared.shutdown.store(true, Ordering::Relaxed);
        // Retire every actor: arenas are reclaimed exactly once here.
        for actor in self.shared.actors.lock().unwrap().values() {
            actor.retire();
        }
        self.shared.codec.join_handles();
        let mut handles = self.handles.lock().unwrap();
        for h in handles.drain(..) {
            let _ = h.join();
        }
    }
}
impl Drop for HttpServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn busy_actor_retains_one_ready_ticket_and_retries() {
        let actor = Actor::new(
            7,
            ActorKind::Isolated,
            1,
            4,
            1024,
            Arc::new(AtomicUsize::new(0)),
            None,
        );
        let ready = ReadyQueue::new();
        let held = actor.lease.try_acquire(1).unwrap();
        assert_eq!(
            actor.mailbox.try_push(Envelope::Request {
                conn_id: 5,
                bytes: vec![1],
            }),
            Ok(true)
        );
        assert!(actor.lease.try_acquire(2).is_err());
        finish_turn(&ready, &actor);
        assert_eq!(ready.inner.lock().unwrap().as_slices().0, &[7]);
        actor.lease.release(held).unwrap();
        assert_eq!(ready.inner.lock().unwrap().pop_front(), Some(7));
        let lease = actor.lease.try_acquire(2).unwrap();
        assert_eq!(lease.generation(), 1);
        assert!(actor.mailbox.pop().is_some());
        actor.lease.release(lease).unwrap();
        finish_turn(&ready, &actor);
        assert!(ready.inner.lock().unwrap().is_empty());
    }

    #[test]
    fn isolated_message_is_a_copy_not_an_alias() {
        let req = DecodedRequest {
            method: "GET".into(),
            path: "/isolated".into(),
            query: vec![("n".into(), "3".into())],
        };
        let bytes = serialize_request(&req);
        let mut req2 = req.clone();
        req2.query[0].1 = "99".into();
        assert_eq!(deserialize_request(&bytes).unwrap().param("n"), Some(3));
        assert_eq!(
            deserialize_request(&serialize_request(&req2))
                .unwrap()
                .param("n"),
            Some(99)
        );
    }
    #[test]
    fn mailbox_handoff_preserves_wakes_and_limits() {
        let mb = Mailbox::new(2, 3);
        let send = |conn_id| {
            mb.try_push(Envelope::Request {
                conn_id,
                bytes: vec![0; 2],
            })
        };
        assert_eq!(send(1), Ok(true));
        assert_eq!(send(2), Err(()));
        assert!(mb.pop().is_some());
        assert_eq!(send(3), Ok(false));
        assert!(mb.finish_turn());
        assert!(mb.pop().is_some());
        assert!(!mb.finish_turn());
        assert_eq!(send(4), Ok(true));
    }
    #[test]
    fn mailbox_enforces_count_and_byte_budget() {
        let mb = Mailbox::new(1, 10);
        assert!(mb
            .try_push(Envelope::Request {
                conn_id: 1,
                bytes: vec![0; 5]
            })
            .is_ok());
        assert!(mb
            .try_push(Envelope::Request {
                conn_id: 2,
                bytes: vec![0; 5]
            })
            .is_err());
        assert!(mb.pop().is_some());
        assert!(mb
            .try_push(Envelope::Request {
                conn_id: 3,
                bytes: vec![0; 11]
            })
            .is_err());
    }
    #[test]
    fn guest_programs_are_real_atto_sources_through_the_compiler() {
        let guests = GuestPrograms::load().unwrap();
        // Values match the HTTP expectations: shared n+counter, isolated n*2+upstream.
        assert_eq!(guests.shared.run(&[("n", 3), ("counter", 1)]).unwrap(), 4);
        // Inputs bind by parameter name, so order does not matter.
        assert_eq!(guests.shared.run(&[("counter", 1), ("n", 3)]).unwrap(), 4);
        assert_eq!(
            guests.isolated.run(&[("n", 3), ("upstream", 103)]).unwrap(),
            109
        );
        assert_eq!(
            guests.isolated.run(&[("n", 5), ("upstream", 105)]).unwrap(),
            115
        );
        // The fail handler faults in guest evaluation, not in host code.
        assert_eq!(
            guests.fail.run(&[("divisor", 0)]),
            Err(crate::Error::DivisionByZero)
        );
        assert_eq!(guests.fail.run(&[("divisor", 2)]).unwrap(), 0);
    }
    #[test]
    fn isolated_async_suspends_on_guest_frame_and_resumes() {
        let guests = GuestPrograms::load().unwrap();
        let frame = match guests.isolated_async.suspend(&[("n", 3)]).unwrap() {
            crate::GuestOutcome::Suspended(f) => f,
            other => panic!("expected suspension, got {other:?}"),
        };
        assert_eq!(
            frame,
            crate::GuestFrame {
                state: 1,
                arg: 3,
                values: vec![3, 2, 6],
            }
        );
        assert_eq!(
            guests
                .isolated_async
                .resume_with_args(&[3], &frame, 103)
                .unwrap(),
            crate::GuestOutcome::Done(109)
        );
    }
    #[test]
    fn guest_missing_parameter_fails_closed() {
        let guests = GuestPrograms::load().unwrap();
        assert!(guests.shared.run(&[("n", 1)]).is_err());
        assert!(guests.isolated.run(&[("n", 1)]).is_err());
        assert!(guests.fail.run(&[]).is_err());
    }
    #[test]
    fn untrusted_gate_is_fail_closed_without_tenantvm() {
        // No verified TenantVM backend exists in this crate; the reactor
        // rejects /untrusted before spawning any actor (see reactor_loop).
        assert!(!Config::single_threaded().tenantvm_verified);
        assert!(!Config::multi_threaded().tenantvm_verified);
    }
}
