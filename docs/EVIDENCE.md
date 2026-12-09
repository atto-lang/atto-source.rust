# Evidence ledger

Status: NOT_CERTIFIED / NOT_EXECUTED. This branch is a candidate, not a qualification receipt.
The native differential test is designed to execute 150 standalone ELF guests on Linux x86-64, including checked overflow and nested expressions; it compares against an independent wide-integer evaluator. Parser rejection and byte determinism are host tests. No local Rust toolchain was available when authored.
CI prints the exact Git HEAD, Rust version, target, fixture and guest SHA-256; examine nonzero executed steps before recording any result. This is provisional smoke evidence, not a canonical four-state receipt emitter. No mirror/export of private source is authorized by this file.

Consolidation adds 484 planned host arithmetic comparisons, 2,047 bounded MIR shape comparisons, malformed MIR negative controls, six constant CLI guest cases and negative/no-overwrite checks. No execution is claimed until current-head jobs run. Earlier PR CI showed empty steps. No local Rust toolchain available.
