# Assured native engine

Two independent native tiers share checked typed MIR. The baseline tier prioritizes compilation latency; the optimizing tier must validate transformations against the same semantics. LLVM and Cranelift are differential oracles only. Linux x86-64 ELF first; AArch64 later. Sealed AOT never falls back to JIT. Optional JIT is a separate profile.

## Index contract
Reuse atto-index-facts-v1, --index and --index-unit after checking the actual producer schema. Emit exact resolved spans, binding IDs, call and value-flow edges, effects and coverage gaps. Future actor facts include heap boundaries, ownership transfer, suspension, cleanup and recovery. Never label inferred edges EXACT. Compiler owns facts; atto-index.rs owns SQLite, AQL, MCP and context retrieval. Invalidate dependents on semantic changes, including private body changes relevant to callers, not only signature changes. Compare incremental results to clean rebuilds.

## Verification
Host Rust safety does not establish guest memory safety. Track checked arithmetic, ownership conservation, cleanup on every exit, actor quota and generation invariants, mailbox linearizability and unsafe obligations. Require executed exact-head guest receipts and negative controls. Initial state NOT_CERTIFIED.
