# AOT and concurrency safety contract

This document states the sealed-AOT and scheduler-safety obligations for this
backend. It records checked requirements and abstract models, not a certified
runtime.

## Sealed AOT

- Compilation is whole-program and fail-closed. Unsupported syntax, types,
  literals, nesting or budgets are rejected before artifact emission; there is
  no interpreter, JIT fallback, runtime compiler or dynamic loading in the
  emitted guest.
- Every admitted source produces a Linux x86-64 `ET_EXEC` image with exactly
  one RX `PT_LOAD` segment and one non-executable `PT_GNU_STACK`. There is no
  `PT_INTERP`, `PT_DYNAMIC`, section-header table, dynamic symbol table or
  relocation dependency, so the artifact runs without a loader.
- Enforcement:
  - `native_layout_tests::every_artifact_is_static_aot_without_loader_or_dynamic_section`
    parses every lowering path (baseline, division, remainder/modulus,
    selection, runtime locals, optimized folding) and asserts the static
    layout.
  - `native.yml` re-checks the compiled fixture with `readelf` and `ldd`:
    `Type: EXEC`, no `INTERP`/`DYNAMIC` program headers, no dynamic sections,
    and no dynamic-library resolution.
- Scope: the current provisional scalar fixture ABI (eight little-endian bytes
  on stdout, exit 70/71 for checked faults). This establishes AOT for admitted
  stage-0 programs, not full-language AOT or zero-GC certification.

## Single-threaded space scheduler

At most one guest-executing OS thread may touch a mutable memory space at a
time, across ROOT, DATA, CONTROL, WAKE, tasks, callbacks and mutable guest
access. Independent private spaces may run concurrently; shared aliases
coalesce or reject. Host-only I/O may enqueue events without touching guest
storage. Execution leases are generation-fenced, and stale or wrong-owner
releases are rejected.

### Deadlock freedom

The scheduler admits no hold-and-wait: a carrier waits only while holding no
lease, and a wait is blocked only by the other carrier's lease on the same
space. Two holders, mutual wait and wait-without-holder (lost wakeup) are
forbidden. `verification/deadlock-freedom.smt2` checks four safety obligations
with two mutation controls.

### Race freedom

Guest reads and writes require the exclusive lease owner and the current
generation. Host-only access cannot write guest storage. Two guest writers on
one space must therefore be the same carrier, which is impossible while two
distinct carriers hold concurrent access. `verification/race-freedom.smt2`
checks exclusive access, stale-generation rejection, non-owner rejection and
the host-write ban, with two mutation controls.

### Starvation freedom

Admission is FIFO: each guest-service turn services one request, so a request
at position `p` is served within `p+1` guest-service turns. Host-only work is
bounded to four consecutive turns between guest turns, preventing guest
starvation by I/O or callback floods; the wall-turn bound is therefore
`5(p+1)`. `verification/starvation-freedom.smt2` checks bounded service,
bounded host runs, head-of-line progress and the no-skip invariant, with two
mutation controls.

## Host runtime foundation (implemented)

`src/runtime.rs` implements the transitions above as dependency-free host
code:

- `LeaseTable` packs owner and generation into one `AtomicU64` and admits with
  a compare-and-swap. `try_acquire` never blocks, which removes hold-and-wait
  structurally. `release` advances the generation and clears the owner in the
  same CAS, so a stale or foreign lease is rejected. At generation `u32::MAX`
  new admission fails closed and never wraps.
- `TurnScheduler` is a FIFO guest queue plus a host-job counter. While guest
  work is pending it admits at most four consecutive host-only turns, then
  forces a guest turn; with no guest work, host jobs may run.
- Unit and thread tests cover exclusive ownership under two real contending
  threads, stale/forged release rejection, generation exhaustion, FIFO order,
  the host-streak bound, a continuous host flood that cannot starve a queued
  guest, and an overridden host bound.

This is still a foundation: there are no actors, mailboxes, wakeup lists,
cancellation, blocking waits or guest-side scheduling, and no Loom model yet.
The tests exercise the atomic discipline and the deterministic policy, not a
complete executor or a memory-model proof.

## Evidence and limits

| Requirement | Evidence | Scope |
| --- | --- | --- |
| AOT, no loader/VM | ELF structural unit test; `native.yml` `readelf`/`ldd` checks; executed native guests | Admitted stage-0 scalar programs |
| No deadlock | `deadlock-freedom.smt2`, `scheduler-model.yml`; `runtime::tests` | Abstract two-carrier model plus non-blocking lease implementation |
| No data race | `race-freedom.smt2`, `scheduler-model.yml`; `runtime::tests` | Abstract exclusive-lease model plus CAS implementation with thread test |
| No starvation | `starvation-freedom.smt2`, `scheduler-model.yml`; `runtime::tests` | Abstract bounded FIFO model plus bounded-turn scheduler tests |

These are abstract, serialized models. They do not prove a real atomic
implementation, memory model, wakeup path, cancellation cleanup, generation
wrap behavior, wall-clock latency or all-backend parity. Implementing the
runtime still requires CAS/lock linearization, fail-closed generation
exhaustion, cancellation cleanup and Loom/exact-head execution evidence before
claiming parity. No claim of full-language AOT, actor support or zero-GC
certification is made here.
