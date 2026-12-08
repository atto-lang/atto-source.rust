# Architecture and scope

Rapid AOT and optimizing AOT use independent direct code generation; optional JIT is separate. Cranelift and LLVM are differential comparators, not dependencies. Start with Linux x86-64; ARM64 follows.

Source -> typed HIR -> verified MIR -> machine IR -> native emission. Use safe Rust by default; isolate and audit any unsafe boundary. Sealed AOT has no runtime compiler, interpreter or fallback. Zero guest tracing GC and process zero-GC are separate evidence gates.

## Agent-first semantic index
Export versioned compiler facts to atto-index.rs: symbols, exact spans, resolved imports, SSA def-use, actor heap crossings, effects, normal and exceptional CFG edges, defer/recover cleanup, ABI fingerprints, proof references and feature status. Never present syntax-only facts as verified. Recompute changed local bodies even when public interfaces are stable; invalidate transitive dependents when their consumed facts change. Include source/compiler/schema identity and explicit incomplete states. Index is not a compiler authority.

## Milestones
1. Checked scalar source-to-native execution and negative admission.
2. Typed CFG, calls, modules, namespaces, pipelines and error cleanup.
3. Ownership, lifetime and actor heap isolation with bounded mailboxes.
4. Optimizing tier, incremental package interfaces, parallel codegen, translation validation.
5. ARM64, optional JIT, supervision and broader parity.
