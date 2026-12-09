# Milestones

0. Bootstrap host arithmetic reference; bounded canonical scalar parser; typed MIR verifier; direct x86-64 emitter and ELF object; execute positive and negative guests. No compiler certification until guest execution.
1. Calls, modules/namespaces, pipeline lowering, defer/recover, index facts-v1 integration and parity registration.
2. Ownership/lifetimes, deterministic cleanup, actor-local arenas, quotas, generation-safe mailboxes, cancellation and telemetry.
3. Optimizing tier, function-level incremental compilation, semantic index invalidation, translation validation.
4. AArch64, separately admitted JIT and deployment profiles.

All milestones not executed at bootstrap. Unsupported claims must be backed by actual rejection tests.
