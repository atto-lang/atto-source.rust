# Experimental integer actor initialization

## Backend integration

The scalar compiler now fuses one nonescaping initialized worker and one reply into its SSA pipeline. Runtime argument binding, independent values and rejection cases passed locally. The Rust suite passed 103 tests on macOS. The Linux-only ELF execution test needs Linux verification. General actor scheduling remains open.

Run from the checkout root.

```sh
cargo test --locked --test actor_init
```

## Persistent scalar host

Run `bash compiler/actor-init/native.sh`. The closed actor frontend emits
checked Rust operations on numbered slots. Each worker copies the named inputs,
reserves a bounded FIFO and checkpoints one scalar. The supervisor runs startup
again on replacement and retains the last successful value. Failed mail is
consumed once. Stale claims cannot consume queued mail.

The test builds the snapshot program and a host-driven counter. Input lines
4, 0, 2, 3, 1 produce 44, 46, 49, 50. The standalone SSA compiler still supports
only its single-turn form. This host needs the closed frontend.
