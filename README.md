# Atto Rust

**Assured native engine — Build with guarantees.**

Independent Rust-authored native compiler and actor runtime for AttoLang. Own native lowering and machine-code emission; LLVM and Cranelift are comparison backends, not mandatory code generators. Rapid and optimizing tiers share verified IR; sealed AOT never falls back to JIT or interpretation. `atto-source.rs` remains the portable Wasm compiler.

Status: **NOT_CERTIFIED**. No implementation, guest execution, zero-GC or parity is implied by this initial charter.

Follow [organization AGENTS.md](https://github.com/atto-lang/.github/blob/main/AGENTS.md), [atto-spec](https://github.com/atto-lang/atto-spec), [atto-common-source](https://github.com/atto-lang/atto-common-source), [atto-target-profiles](https://github.com/atto-lang/atto-target-profiles), [atto-index.rs](https://github.com/atto-lang/atto-index.rs), [atto-platform-conformance](https://github.com/atto-lang/atto-platform-conformance) and [atto-compilers-parity-testing](https://github.com/atto-lang/atto-compilers-parity-testing). Require exact-head executed positive and negative guest receipts; distinguish passed, failed, unsupported and not executed. No private-source export without destination-specific approval.
