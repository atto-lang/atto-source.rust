# Architecture and scope

Rapid AOT and optimizing AOT use independent direct code generation; optional JIT is separate. Cranelift and LLVM are differential comparators, not dependencies. Start with Linux x86-64; ARM64 follows.

Source -> typed HIR -> verified MIR -> machine IR -> native emission. Use safe Rust by default; isolate and audit any unsafe boundary. Sealed AOT has no runtime compiler, interpreter or fallback. Zero guest tracing GC and process zero-GC are separate evidence gates.

Fast and optimizing native tiers share typed, verified IR. The baseline tier prioritizes compilation latency; the optimizing tier must validate transformations against the same semantics. Linux x86-64 ELF object emission comes first, then AArch64. Sealed AOT never falls back to JIT; optional JIT is a separate profile.

## Agent-first semantic index

Export versioned compiler facts to atto-index.rs: stable symbol identity plus revision, symbols, exact spans, resolved imports and reexports, module/namespace resolution, typed call and pipeline edges, SSA def-use, ownership and heap scope, actor heap crossings, effects, normal and exceptional CFG edges, defer/recover cleanup, ABI fingerprints, proof references and feature status. Never present syntax-only facts as verified, and never infer a verified fact from parser admission. Recompute changed local bodies even when public interfaces are stable; invalidate transitive dependents when their consumed facts change. Include source/compiler/spec/schema identity and explicit incomplete states. Use transactional generation publication. The index is not a compiler authority.

Reuse atto-index-facts-v1, `--index` and `--index-unit` after checking the actual producer schema. Emit exact resolved spans, binding IDs, call and value-flow edges, effects and coverage gaps. Future actor facts include heap boundaries, ownership transfer, suspension, cleanup and recovery. Never label inferred edges EXACT. The compiler owns facts; atto-index.rs owns SQLite, AQL, MCP and context retrieval. Invalidate dependents on semantic changes, including private body changes relevant to callers, not only signature changes. Compare incremental results to clean rebuilds.

Agent queries: resolve_symbol, actor_crossing_audit, pipeline_slice, impact_and_parity_slice. Distinguish normal, recoverable error and panic paths. Throw/raise must be handled or propagated to a statically verified handler; panic follows its separate contract. Indexing is not a substitute for verification.

## Verification

Host Rust safety does not establish guest memory safety. Track checked arithmetic, ownership conservation, cleanup on every exit, actor quota and generation invariants, mailbox linearizability and unsafe obligations. Require executed exact-head guest receipts and negative controls; distinguish passed, failed, unsupported and not executed. Use Rust tests, Kani bounded proofs, Loom modeled concurrency and independently checked SMT obligations. Record proof scope and negative controls. No unsupported feature is silently admitted. No claims of full AOT or zero GC before evidence.

Sealed AOT is checked structurally: every admitted source must emit a static `ET_EXEC` image with no interpreter, dynamic section or loader dependency, and CI verifies this with `readelf`/`ldd` in addition to executing the guest. Scheduler safety has dedicated abstract obligations for race freedom, deadlock freedom and starvation freedom alongside the generation-fenced lease models; see [AOT_AND_CONCURRENCY_SAFETY.md](AOT_AND_CONCURRENCY_SAFETY.md). A host-side foundation now implements the lease CAS and bounded-turn scheduler with unit and real-thread tests, but there is no actor runtime, mailbox, cancellation path or guest scheduler yet. These are models, stage-0 artifact checks and host tests, not runtime certification.

## Milestones

0. Checked scalar host reference, bounded parser, typed IR, direct x86-64 native object emission, positive/negative native guests.
1. Typed CFG, calls, modules, namespaces, pipelines, error cleanup, optimization, incremental interface fingerprints and clean-build equivalence.
2. Ownership, lifetime and actor heap isolation with bounded mailboxes, cancellation, mailbox linearizability and exactly-once cleanup.
3. Parallel compilation, optional JIT, translation validation and broader parity.
4. AArch64, supervision and deployment profiles.

All milestones beyond the bootstrap are not executed. No claims of full AOT or zero GC before evidence.
