# Assured native engine: staged architecture

Fast and optimizing direct native tiers share typed, verified IR. Begin with Linux x86-64 ELF object emission, then AArch64. Use LLVM and Cranelift only as comparison peers, not required code generators. Separate optional JIT from sealed AOT. Rust host safety does not prove guest safety.

## Semantic indexing contract (design only)
Export versioned, deterministic compiler facts to atto-index.rs: stable symbol identity plus revision, exact spans, imports/reexports, module/namespace resolution, typed call and pipeline edges, SSA def/use, ownership and heap scope, actor crossings, effects, exceptional successors, defer/recover and cleanup obligations. Track unresolved or unsupported facts explicitly; never infer a verified fact from parser admission. Include compiler/source/spec/schema pins and fact completeness. Use transactional generation publication and invalidate private body changes locally even when public ABI is unchanged; invalidate dependents when consumed interfaces, effects, inlining or proof dependencies change.

Agent queries: resolve_symbol, actor_crossing_audit, pipeline_slice, impact_and_parity_slice. Distinguish normal, recoverable error and panic paths. Throw/raise must be handled or propagated to a statically verified handler; panic follows its separate contract. Indexing is not a substitute for verification.

## Milestones
0: checked scalar host reference, bounded parser, typed IR, direct native object emission, positive/negative native guests.
1: calls, modules, pipelines, error paths, optimization, incremental interface fingerprints and clean-build equivalence.
2: ownership and lifetime verification, actor isolation, cancellation, mailbox linearizability and exactly-once cleanup.
3: parallel compilation, optional JIT, additional targets and translation validation.

Use Rust tests, Kani bounded proofs, Loom modeled concurrency and independently checked SMT obligations. Record proof scope and negative controls. No unsupported feature is silently admitted. No claims of full AOT or zero GC before evidence.
