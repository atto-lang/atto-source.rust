# HTTP actor milestone — first end-to-end demonstration

Implements §7 of the shared ChatGPT design ("Runtime Thread Offloading",
`chatgpt.com/share/6b295566-de6c-83e8-b2fc-a70084c49a3b`): Granddad launches
actors, a nonblocking NIO reactor receives requests, codec workers
deserialize/serialize, ownership transfers as serialized bytes into a bounded
mailbox, the actor runs guest code exclusively under a generation-fenced
lease, suspends as a stackless continuation, another actor continues, a
generation-fenced completion wakes it, it resumes, the codec serializes the
response, the reactor sends it, and arenas are reclaimed.

Code: `src/http_actor.rs`, demo binary `src/bin/atto-http-demo.rs`,
integration tests `tests/http_actor_milestone.rs`.

## Actor kinds — do not conflate them

| Kind | Memory | Messages | Connections / agents | Admission |
|---|---|---|---|---|
| **Shared** | Trusted; may use an explicit shared-memory region (`SharedRegion`). Actor state holds the region. | In-process, one guest owner per exchange. | Reactor owns the socket; actor gets a capability, never a raw FD. | Pooled shared actor per route. |
| **Isolated** | No shared memory. Actor state has no field that could alias shared state. | **Copied/serialized**: encode → mailbox bytes → decode. Mutating the sender's value after enqueue cannot affect the actor (unit-tested). | **No shared TCP connections or HTTP agents.** The reactor owns the connection; the actor only ever sees serialized request bytes and returns a serialized response. Upstream work goes through the host blocking pool, not a shared agent. | Fresh actor per request, launched by Granddad. |
| **Untrusted** | Untrusted guest code. | Serialized, generation-fenced, through a trusted broker only. | No direct connections. | **Only inside a verified TenantVM** (see `atto-source.wasm/docs/TENANT_VM_NAMING_V1.md`). This host-only crate has no verified TenantVM backend, so `/untrusted` fails closed with 403 and spawns no actor. Never downgrade to an in-process actor. |

## Configurations and fault injection (all in the integration tests)

- Single-threaded (`Config::single_threaded`: 1 scheduler, codec inline) and
  multi-threaded (`Config::multi_threaded`: 4 schedulers, 3 codec workers)
  produce identical responses.
- Cancellation: `?cancel=1` sets a deadline shorter than the upstream delay;
  the completion finds the deadline passed, transitions through `Cancelling`
  to `Retired`, and returns 504 without resuming.
- Failure/restart: `/fail` faults in guest evaluation (`1 / 0`); the actor
  returns 500 and Granddad restarts it (generation bump, arena reclaimed).
- Overload: the pooled shared actor's mailbox is bounded by count *and* bytes;
  flooding it returns 503 while other requests still succeed.
- Reclamation: every actor owns an `Arena`; dropping it increments the
  reclaimed counter, asserted on shutdown.

## Evidence boundary

Host-runtime evidence only. Actor handlers evaluate guest expressions via
this crate's existing `parse`/`evaluate` front end; no `.atto` actor source
is compiled, and no TenantVM, native code generation, or cross-backend parity
is claimed. Zero-step CI proves nothing; the evidence here is local
`cargo test` execution.
