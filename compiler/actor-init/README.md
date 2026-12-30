# Experimental integer actor initialization

## Backend integration

The scalar compiler now fuses one nonescaping initialized worker and one reply into its SSA pipeline. Runtime argument binding, independent values and rejection cases passed locally. The Rust suite passed 103 tests on macOS. The Linux-only ELF execution test needs Linux verification. General actor scheduling remains open.

Run from the checkout root.

```sh
cargo test --locked --test actor_init
```

## Initial experimental runner

Generated Rust drives run_guest and exclusive leases on a serial schedule. The driver resets the counter on zero. This exercises the scalar machine only.

From the repository root, run these commands with Node.js.

```sh
node compiler/actor-init/check.mjs
node compiler/actor-init/compile.mjs compiler/actor-init/snapshot.atto /tmp/worker-output
```

The output must be a new path. This emits intermediate source. Use the parity runner to compile, link and execute it. For restart.atto supply a third path containing a supervisor snapshot such as `{"seed":"40"}`.

The opt-in frontend accepts one schema with 1–256 required int fields, one immutable startup take, a single scalar assignment with up to 64 projections and up to 16 closed spawn sites. The caller supplies integer literals or statically known locals. The String message is unobserved. The second supported shape is the linked counter in restart.atto. No ambient inheritance, general closures, arbitrary handlers or production isolation guarantees. The default compiler entry point is unchanged. Isolated actors are unsupported.

See [the proposed contract](https://github.com/atto-lang/atto-spec/pull/1181) and [shared cases](https://github.com/atto-lang/atto-spec/pull/1182). The matching branch in atto-lang/atto-compilers-parity-testing is `feature/actor-init-int-v1`. Run `python3 actor-init/verify.py --targets rust` from that checkout with sibling repositories. The runner checks shared files for drift.
