# Atto Rust

**Assured native engine — Build with guarantees.**

Independent Rust-authored native compiler and actor runtime for AttoLang. Own native lowering and machine-code emission; LLVM and Cranelift are comparison backends, not mandatory code generators. Rapid and optimizing tiers share verified IR; sealed AOT never falls back to JIT or interpretation. `atto-source.rs` remains the portable Wasm compiler.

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
