# Atto Rust

## Guest execution requirements

[Atto execution policy](https://github.com/atto-lang/atto-spec/pull/951) requires **full guest AOT** even during development and debugging. OresVM dispatches compiled entries. No Atto interpreter, first-use compilation or fallback is permitted. Reject unsupported paths before emitting executable code.

JIT may only optimize existing compiled paths or instrument authorized side effects such as logs and traces. Sealed images forbid both forms of JIT. Test the same artifact with JIT disabled first. Compare results, errors, application effects and cleanup after enabling and removing optional probes. Qualify guest and process zero-GC separately.

**Dependency linkage and call dispatch are independent.** Static linkage includes a dependency in the image. Dynamic linkage binds an authenticated, ABI-compatible precompiled module before its initializers run. Either can use a fixed call target or select among admitted compiled targets at runtime. For example, a shared library can export one fixed function, and a static executable can use a vtable. Mixed linkage chooses per dependency. Sealed builds require static guest linkage but still permit closed dynamic dispatch. Neither choice authorizes runtime compilation or live rebinding. Only actors may upgrade under the separate generation protocol. See [package linkage](https://github.com/atto-lang/atto-spec/blob/main/language/package-linkage-profiles-v1.md).

Compile cold actor handlers, stackless resumes and cancellation cleanup before launch. The granddad guest context runs under OresVM. A scalar ELF run establishes only the tested subset.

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

### A few extra threads, without shared guest mutation

The runtime should use a small number of auxiliary threads to remove work from the root (granddad) and actor execution contexts. Start with a dedicated NIO reactor and bounded worker pools; add dedicated services only when measurements justify them. These threads are not additional executors of an already-running guest context.

| Auxiliary thread or pool | Work removed from guest execution | Isolation boundary |
| --- | --- | --- |
| NIO reactor | Socket readiness, accept/connect, reads/writes, timer expiration, cancellation notifications | Owns I/O handles and transport buffers; posts completion events |
| Codec workers | Serialize outgoing values; deserialize and validate incoming bytes; compression, encryption and protocol parsing | Consume moved buffers or immutable snapshots; construct independently owned results |
| Blocking I/O pool | Filesystem operations, DNS, blocking database drivers and safe native calls | Owns request data and handles; returns results without accessing guest stacks |
| Compute pool | Explicitly delegated expensive calculations, hashing, SIMD and accelerator work | Operates on transferred or immutable inputs; returns owned results |
| Cleanup and memory service | Close detached resources, provision pages, recycle buffers, reclaim retired arenas | Reclaims only resources whose ownership has been relinquished |
| Control and observability service | Mailbox routing, lifecycle bookkeeping, metrics, logging and tracing | Owns runtime metadata; sends events to supervisors rather than invoking their guest handlers |
| Optional persistence/loader workers | WAL writes, snapshots, durable storage and hot-upgrade preparation | Consume owned records or immutable snapshots; activation occurs at safe guest boundaries |

A practical initial configuration is one reactor thread, a small codec/compute pool and a bounded blocking-I/O pool, with cleanup and control work consolidated where safe. Pools are lazy and configurable; no fixed thread count is a language requirement. A fully single-OS-thread mode must remain available.

#### Recommended initial thread configuration

| Service                      | Threads                |
| ---------------------------- | ---------------------- |
| Granddad guest executor      | 1 active executor      |
| Actor schedulers             | Configurable           |
| NIO reactor                  | 1                      |
| Shared codec/compute pool    | 2–4                    |
| Blocking I/O pool            | 2–4                    |
| Cleanup and control services | Consolidated initially |

**Count active executors separately from OS threads.** The granddad context can run on worker A for one turn and worker B for the next. Worker A must release the context before B takes over. Meanwhile, a different actor can run on worker C. An idle context occupies no active executor.

For example, with two workers in each pool, the pools and reactor together use five auxiliary threads when fully started. The codec and compute jobs share those two CPU workers. Actor scheduler threads and any dedicated hungry actor threads are counted separately. In single-OS-thread mode, the scheduler must interleave bounded work with I/O polling and guest turns on the same thread.

#### How to size the pools

Replay the same workload with two, three and four workers in one pool at a time. Keep the CPU budget, actor scheduler count, queue limits and other pool size fixed. Compare small messages, large payloads and slow blocking calls under the same offered load.

- **Codec and compute work.** Measure queue wait, CPU use and p99 time from socket readiness to handler start. For small messages, compare inline decoding with a queued handoff.
- **Blocking I/O.** Measure how long ready requests wait behind slow calls. Track timeouts and downstream saturation before increasing concurrency.
- **Guest responsiveness.** Track p99 delay from a runnable guest to its next turn, timer lateness, throughput, rejected requests and peak buffer memory. Prefer the smallest pool that meets the workload’s latency and throughput targets within the memory budget.

The [Rust host scheduler](src/runtime.rs) currently allows up to four consecutive host turns by default while a guest is waiting. **Four turns can still take arbitrarily long** if a turn blocks. The [concurrency contract](docs/AOT_AND_CONCURRENCY_SAFETY.md#host-runtime-foundation-implemented) describes the host checks. The worker counts above are design recommendations pending [guest runtime qualification](docs/roadmap.md#stage-3--ownership-and-runtime).

#### Example: receiving and sending network data

1. The reactor receives bytes into a runtime-owned buffer.
2. A codec worker takes ownership of that buffer and parses, validates and deserializes it into a transferable result. It does not allocate into or mutate the live actor heap.
3. The worker publishes the result through a bounded mailbox or completion queue. The owning guest context adopts or copies it at a safe boundary and runs its own handler or continuation.
4. For outgoing data, the guest moves a transferable value or buffer, or creates an immutable snapshot. A codec worker serializes it, and the reactor writes the resulting bytes to the socket.
5. Cancellation, errors and backpressure travel through the same explicit completion protocol. Stale completions must not access terminated or restarted contexts.

Small bounded operations may use an inline fast path when cheaper than a queue handoff; expensive serialization and deserialization must not stall the reactor. User-defined codecs, callbacks and effectful destructors remain on their owning guest context unless an explicit, verified delegation contract permits otherwise.

#### Non-interference contract

- No auxiliary thread may read or mutate live guest mutable state, access guest stacks, or retain a borrowed guest reference beyond its valid lifetime.
- Cross-thread inputs and outputs must be independently owned, explicitly transferred, or safely shared immutable data with a valid lifetime. Moving a value invalidates the sender's access until ownership is returned.
- Runtime workers may publish completion records and update their own synchronized runtime metadata, but only the owning guest executor may apply results to guest state or resume guest continuations.
- Queue publication and ownership transfer establish the required happens-before relationship. Use synchronization at boundaries, not around ordinary guest-local operations.
- Bound queues, buffer sizes and worker concurrency; apply backpressure and fairness so auxiliary work cannot starve guest execution. Avoid needless thread creation, copying and context switches.

The objective is to reduce guest-thread work and synchronization overhead, not to move arbitrary guest code onto background threads or introduce shared mutable guest heaps.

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

<!-- shared-stdlib:begin -->
## Shared core, alloc and std source

Portable library code for every Atto compiler is maintained once in
[atto-lang/atto-common-source/stdlib](https://github.com/atto-lang/atto-common-source/tree/main/stdlib).
The target is that 50–80% of each compiler's `core`, `alloc` and `std` code comes from there
([plan](https://github.com/atto-lang/atto-common-source/blob/main/docs/STDLIB_SHARING_PLAN_V1.md)).

This repository does not pin any shared unit yet. When it starts shipping library code:

* **Write portable library code in atto-common-source, not here.** That covers algorithms,
  data structures, policies, codecs and checked arithmetic written in Atto. Keep only
  compiler-specific code here: primitive bindings, runtime adapters and backend-only exports.
* **Pin shared files; never copy them by hand** or from another compiler. Pins live in
  `vendor/atto-stdlib/lock.json` and are written by the `atto-stdlib` tool.
* Use the lowest layer a unit qualifies for: `core` (no heap, no OS), then `alloc`, then `std`.
* Check that this compiler accepts a unit before pinning it. A pin records source identity; it
  does not show that the unit compiles or runs here.

For the lock format and commands, see
[shared core, alloc and std source](https://github.com/atto-lang/atto-common-source/blob/main/docs/SHARED_STDLIB.md).
<!-- shared-stdlib:end -->
