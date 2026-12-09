# Implementation and qualification roadmap

## Stage 0 — direct native scalar bootstrap
Linux x86-64, trusted source only. Bounded ASCII parser; typed signed-i64 expression tree; direct checked add/sub/mul; minimal standalone ELF fixture ABI. No third-party codegen, linker, compiler or runtime in the guest. Guest stdout is eight little-endian bytes, not a stable public Atto ABI; exit 70 is the provisional overflow sentinel. This does not establish canonical panic semantics, process zero-GC certification, or sandboxing. Division, calls, control flow, actors and full language support are not admitted. Exact-head CI is NOT_EXECUTED until actual jobs run.

## Stage 1 — two native tiers
Verified typed HIR, MIR/SSA, explicit error and cleanup edges, native object output with platform ABI, independent reference semantics, rapid instruction selection, then optimizing tier with translation validation. Both tiers must preserve checked overflow and evaluation order; compare with independently pinned LLVM and Cranelift guests. Native AOT first, optional separately governed JIT later; no fallback from sealed AOT.

## Stage 2 — semantic indexing and incremental build
Use the normative atto-index-facts-v1 unit protocol, not a second database or regex scanner. Implement compiler-issued checked sites, resolved symbols, typed binding/call/flow/guard records, explicit coverage gaps, exact source hash and compiler identity. Integrate --check FILE --index OUT --index-unit PATH. Add versioned extensions in coordination with index consumers for SSA, actor heap/ownership edges, explicit normal and exceptional paths, defer/recover cleanup and proof references. Distinguish structural paths from proven feasibility. Track private body changes as well as exported ABI, imports and inlined dependencies; clean-build equivalence is mandatory. Publish transactionally with invalidation. No claimed facts producer yet.

## Stage 3 — ownership and runtime
Use typestate and capability handles in a safe Rust core; separately review any unsafe/FFI boundaries. Verify actor generation, heap isolation, Sendable transfer, leases, cancellation, exactly-once cleanup and bounded mailboxes. Rust Send alone is not proof of guest isolation. Untrusted native execution requires an independent safety boundary or process isolation.

## Stage 4 — verification and parity
Use Rust tests, Kani (bounded), Loom (modeled concurrency), Miri (exercised Rust paths), SMT bit vectors, and machine-checked refinement as applicable. Require positive and negative actual guest tests with exact source/compiler/fixture/artifact/toolchain pins. Register producer and runner with atto-platform-conformance and atto-compilers-parity-testing only after their schema is checked. Distinguish passed, failed, unsupported and not executed; do not claim tests as formal proofs. ARM64 follows qualified Linux x86-64.

## Competing bootstrap integration
PR #1 provides direct constant leaf emission and negative admission; retain literal endpoints and fail-closed checks in standalone ELF path. PRs #3/#4 provide checked arithmetic host-reference boundary cases and division fault distinction; add independent checked-method comparisons and keep division unsupported in source until native lowering and canonical diagnostics are qualified. Compiler facts remain compiler-owned; indexer owns SQLite/AQL/MCP. Track actor heap live/reserved bytes, high-water marks, allocation failures, cleanup, generation and quotas without unbounded per-event telemetry. No host test certifies guest behavior. Preserve the competing PRs until unique changes and executed evidence are verified.
