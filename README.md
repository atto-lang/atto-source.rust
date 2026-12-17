# Atto Rust

**Assured native engine — Build with guarantees.**

Independent Rust-authored native compiler and actor runtime for AttoLang. Own native lowering and machine-code emission; LLVM and Cranelift are comparison backends, not mandatory code generators. Rapid and optimizing tiers share verified IR; sealed AOT never falls back to JIT or interpretation. `atto-source.rs` remains the portable Wasm compiler.

## Runtime mission: single-threaded guest execution, concurrent runtime

The key insight is that **single-threaded guest execution does not require a single-threaded runtime**.

Atto Rust aims to deliver the simplicity and low synchronization overhead of single-threaded guest execution while exploiting multicore hardware through isolated actors and concurrent runtime services.

**Single-threaded by ownership. Multithreaded by isolation. Parallel by delegation.**

### Execution model

**Per-context exclusivity, not global exclusivity, is the fundamental execution invariant.** Guest code may execute in parallel across multiple OS threads, but at most one thread may execute guest code within any given execution context at any instant.

- The root (granddad) guest context and each actor are separate execution contexts with exclusive ownership of their mutable state.
- Different contexts may execute simultaneously on different CPU cores without sharing mutable heaps or requiring guest-level mutexes for local state.
- A context may migrate between scheduler threads at safe execution-turn boundaries, provided the previous executor has relinquished ownership, the handoff establishes a happens-before relationship, and thread-affine resources are respected. No overlapping execution is permitted.
- Ordinary actors may share scheduler threads; selected hungry actors may use dedicated OS threads. Exclusive execution does not imply permanent thread affinity.
- Guest callbacks, continuations, actor state transitions and effectful destruction execute on their owning context.
- Runtime workers return results through bounded completion queues rather than executing arbitrary guest code or mutating live guest heaps.
- Ownership transfer and immutable sharing are preferred to shared mutable memory. Local allocations and exclusively owned values should avoid unnecessary atomic reference counting and mutexes.
- Runtime synchronization remains necessary at cross-thread boundaries; lock-free algorithms are not assumed to be universally faster or required.
- A fully single-OS-thread configuration remains a supported design target, with equivalent observable language semantics.

### Runtime delegation

| Service | Target responsibility |
| --- | --- |
| NIO reactor | Socket readiness, asynchronous I/O, timers and deadline notification |
| Codec workers | Serialization, deserialization, validation, compression and encryption of owned data |
| Blocking I/O workers | Filesystem, DNS, database and explicitly safe blocking FFI operations |
| Compute workers | Explicitly delegated CPU-intensive, SIMD and accelerator operations |
| Memory service | Page provisioning, buffer recycling and reclamation of relinquished regions |
| Supervisor control plane | Actor registration, lifecycle coordination, failure notification and shutdown |
| Persistence and transport | Durable snapshots, logging, distributed messaging and membership |
| Observability and loader services | Metrics, tracing and preparation of dynamic loading or hot upgrades |

These are logical services, not a requirement for one OS thread per service. Use bounded, lazily initialized pools and keep the reactor responsive; expensive codecs must not monopolize it. Offload only operations whose ownership, effects, thread affinity and cancellation contracts permit delegation.

### Correctness and performance requirements

- Prove exclusive execution for every guest context (including the root/granddad and actors), exclusive mutable ownership, and safe scheduler migration across handoffs.
- Reject access to moved values and invalid cross-thread borrows; never reclaim live guest memory.
- Verify bounded backpressure, wakeups, cancellation, stale completion rejection, shutdown and exactly-once resource destruction.
- Preserve canonical atto-spec syntax, effects, actor semantics and cross-backend conformance. Single-threaded execution alone does not guarantee deterministic external event ordering or freedom from logical races and deadlocks.
- Pursue zero-GC-capable execution and full AOT without claiming certification prematurely.
- Benchmark guest throughput, allocation cost, atomic operations, context switches, mailbox throughput, completion latency, p99 latency and memory usage against representative alternatives.

### Delivery priorities

1. Exclusive guest executor and actor ownership model.
2. Actor-local allocation, ownership transfer and bounded completion queues.
3. NIO reactor, timers, blocking I/O and codec/compute delegation.
4. Shared actor scheduler and dedicated hungry actor execution.
5. Safe detached-region reclamation, supervision and optional runtime services.
6. Formal verification, executed positive and negative conformance guests, and reproducible performance measurements.

This section defines the architectural target, not a claim of implemented or verified runtime capabilities. The evidence status below remains authoritative.

Status: **NOT_CERTIFIED**. Stage-0 candidate implements a bounded trusted scalar source-to-ELF pipeline. Exact-head host and native guest execution evidence is recorded in [docs/EVIDENCE.md](docs/EVIDENCE.md). No full-language, actor, zero-GC or parity certification.

Follow [organization AGENTS.md](https://github.com/atto-lang/.github/blob/main/AGENTS.md), [atto-spec](https://github.com/atto-lang/atto-spec), [atto-common-source](https://github.com/atto-lang/atto-common-source), [atto-target-profiles](https://github.com/atto-lang/atto-target-profiles), [atto-index.rs](https://github.com/atto-lang/atto-index.rs), [atto-platform-conformance](https://github.com/atto-lang/atto-platform-conformance) and [atto-compilers-parity-testing](https://github.com/atto-lang/atto-compilers-parity-testing). Require exact-head executed positive and negative guest receipts; distinguish passed, failed, unsupported and not executed. No private-source export without destination-specific approval.

## Bootstrap

Linux x86-64 fixture target; compiler uses Rust 1.82 and no external crates. No assembler, linker, LLVM or Cranelift in this path.

```sh
cargo test --locked --all-targets -- --nocapture
cargo build --locked --release
target/release/attoc-rust compile tests/fixtures/scalar.atto -o guest
./guest | od -An -td8
```

The guest writes one little-endian signed-i64 value to stdout; overflow exits with provisional status 70 and division by zero with provisional status 71. Unsupported constructs fail before artifact emission. This is a trusted fixture ABI, not a canonical runtime or sandbox.

See [roadmap](docs/roadmap.md), [AOT and concurrency contract](docs/AOT_AND_CONCURRENCY_SAFETY.md), [CI evidence policy](docs/CI_EVIDENCE_POLICY.md) and [evidence ledger](docs/EVIDENCE.md). The compiler-native indexing protocol is [atto-index-facts-v1](https://github.com/atto-lang/atto-index.rs/blob/main/docs/FACTS_V1.md); producer integration is planned, not implemented.

The checked arithmetic draft additionally implements `Integer.rem(a,b)` (dividend-signed) and `Integer.mod(a,b)` (Euclidean); native CI is not yet executed for this candidate. Division and named remainder/modulus reject zero distinctly. See the numeric semantics target in atto-spec. No arbitrary calls or typed recoverable-error runtime are admitted.
