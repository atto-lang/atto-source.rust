# Implementation and qualification roadmap

## Milestones at a glance

0. Bootstrap checked scalar host reference; bounded canonical scalar parser; typed MIR verifier; direct x86-64 emitter and standalone ELF object; execute positive and negative guests. No compiler certification until guest execution.
1. Calls, modules/namespaces, pipeline lowering, defer/recover, index facts-v1 integration and parity registration.
2. Ownership/lifetimes, deterministic cleanup, actor-local arenas, quotas, generation-safe mailboxes, cancellation and telemetry.
3. Optimizing tier, function-level incremental compilation, semantic index invalidation, translation validation.
4. AArch64, separately admitted JIT and deployment profiles.

All milestones not executed at bootstrap. Unsupported claims must be backed by actual rejection tests.

## Stage 0 — direct native scalar bootstrap

Linux x86-64, trusted source only. Bounded ASCII parser; typed signed-i64 expression tree; direct checked add/sub/mul; minimal standalone ELF fixture ABI. No third-party codegen, linker, compiler or runtime in the guest. Guest stdout is eight little-endian bytes, not a stable public Atto ABI; exit 70 is the provisional overflow sentinel. This does not establish canonical panic semantics, process zero-GC certification, or sandboxing. Division, calls, control flow, actors and full language support are not admitted. Exact-head stage-0 execution evidence is recorded in [EVIDENCE.md](EVIDENCE.md).

## Stage 1 — two native tiers

Verified typed HIR, MIR/SSA, explicit error and cleanup edges, native object output with platform ABI, independent reference semantics, rapid instruction selection, then optimizing tier with translation validation. Both tiers must preserve checked overflow and evaluation order; compare with independently pinned LLVM and Cranelift guests. Native AOT first, optional separately governed JIT later; no fallback from sealed AOT.

## Stage 2 — semantic indexing and incremental build

Use the normative atto-index-facts-v1 unit protocol, not a second database or regex scanner. Implement compiler-issued checked sites, resolved symbols, typed binding/call/flow/guard records, explicit coverage gaps, exact source hash and compiler identity. Integrate --check FILE --index OUT --index-unit PATH. Add versioned extensions in coordination with index consumers for SSA, actor heap/ownership edges, explicit normal and exceptional paths, defer/recover cleanup and proof references. Distinguish structural paths from proven feasibility. Track private body changes as well as exported ABI, imports and inlined dependencies; clean-build equivalence is mandatory. Publish transactionally with invalidation. No claimed facts producer yet.

## Stage 3 — ownership and runtime

Use typestate and capability handles in a safe Rust core; separately review any unsafe/FFI boundaries. Verify actor generation, heap isolation, Sendable transfer, leases, cancellation, exactly-once cleanup and bounded mailboxes. Rust Send alone is not proof of guest isolation. Untrusted native execution requires an independent safety boundary or process isolation. The single-threaded-per-space target additionally requires checked deadlock, race and starvation obligations; the abstract models and gates are recorded in [AOT_AND_CONCURRENCY_SAFETY.md](AOT_AND_CONCURRENCY_SAFETY.md). A dependency-free host foundation now implements the generation-fenced lease (`try_acquire`/`release`, fail-closed exhaustion, stale rejection) and a FIFO scheduler with a bounded host-only streak, covered by unit and real-thread tests. Actors, mailboxes, wakeup lists, cancellation and guest-side scheduling remain unimplemented and unverified.

Sealed AOT is part of the admission contract at every stage: a source that cannot be compiled whole-program to a static loader-free image must fail closed before emission, never fall back to an interpreter or JIT. Stage-0 checks enforce the static ELF shape; broader language AOT remains unproven.

## Stage 4 — verification and parity

Use Rust tests, Kani (bounded), Loom (modeled concurrency), Miri (exercised Rust paths), SMT bit vectors, and machine-checked refinement as applicable. Require positive and negative actual guest tests with exact source/compiler/fixture/artifact/toolchain pins. Register producer and runner with atto-platform-conformance and atto-compilers-parity-testing only after their schema is checked. Distinguish passed, failed, unsupported and not executed; do not claim tests as formal proofs. ARM64 follows qualified Linux x86-64.

## Competing bootstrap integration

PR #1 provides direct constant leaf emission and negative admission; retain literal endpoints and fail-closed checks in the standalone ELF path. PRs #3/#4 provide checked arithmetic host-reference boundary cases and division fault distinction; add independent checked-method comparisons and keep division unsupported in source until native lowering and canonical diagnostics are qualified. Compiler facts remain compiler-owned; indexer owns SQLite/AQL/MCP. Track actor heap live/reserved bytes, high-water marks, allocation failures, cleanup, generation and quotas without unbounded per-event telemetry. No host test certifies guest behavior.

## Consolidated architecture (PRs #1, #3, #4)

The scalar compiler now routes codegen through a private checked stack MIR with a single-result structural verifier. This is not CFG/SSA or an unbounded proof. Negative controls and exhaustive instruction-shape tests cover lengths 0–10. The 484-case widened host corpus includes division, which remains unsupported by the native compiler. CLI constant guests and negative no-artifact/overwrite checks preserve #1's semantic intent; the old raw leaf ABI and conflicting standalone CLI are not retained.

Compiler facts must distinguish stable symbol identity from source revision, exact resolved edges from inference, and structural CFG from path feasibility. Index publication belongs to atto-index.rs (SQLite/AQL/MCP); the compiler producer owns checked facts. Preserve panic versus recoverable errors, actor quotas and memory telemetry, and invalidation on consumed private facts. No index implementation or formal proof is claimed.

## Current checked-arithmetic draft

PR #5 extends the trusted fixture path with checked division and named remainder/modulus. Source division and named arithmetic admission are candidates, not certified capabilities. Do not confuse this fixture error channel with the canonical typed error contract. Preserve independent source-to-native and model checks before moving to SSA, index export and actor support.
