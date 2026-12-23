# Async guest syntax — design proposal (not implemented)

Status: **partially implemented**. Parser, HIR (`HirKind::Suspend`), the
reference evaluator (`evaluate_args_with_upstream`, host-supplied `upstream`),
SSA lowering (`Ssa::Suspend`, with `suspension_frame` computing the live
frame at each suspension point), and state-machine codegen
(`ssa_to_state_machine` / `emit_state_machine`: entry dispatches on
`argv[1]` resume state, `Suspend` writes a frame record and exits 72,
resume segments restore frame slots then the resume value from stdin)
support `await upstream(n)`. The synchronous MIR paths still reject
`Suspend` (`Unsupported`). The HTTP actor milestone still suspends on a
host-side `Phase::Suspended` continuation. This document specifies what
remains. It builds on
[`stackless-continuation-safety.md`](stackless-continuation-safety.md) and
`atto-source.wasm/contracts/v1/NIO_ACTOR_EXECUTION_V1.md`.

## 1. Goal

Let a guest handler suspend on an asynchronous operation and resume as a
stackless continuation, so the actor's scheduler thread is freed while the
operation is pending — the same shape the host runtime already demonstrates,
but expressed in guest code instead of host `Phase` state.

## 2. Syntax (proposed, minimal)

```atto
pub fnc main(n: int): int {
    val upstream = await upstream(n);
    return n * 2 + upstream;
}
```

- `await` applies to a call to a **declared async operation**. The first
  profile admits exactly one operation kind: `upstream(n)`, supplied by the
  host through the actor's capability (never a shared agent or connection).
- `await` is an expression producing the operation's `int` result. It may
  appear only in a `val` initializer or the `return` expression — the same
  straight-line positions the current profile admits. No loops, no nested
  `await` inside arithmetic, no `await` inside `if` arms in v1.
- An async function is marked explicitly, e.g. `pub async fnc main(...)`.
  A synchronous `fnc` containing `await` is rejected before codegen.

## 3. Continuation representation

- Suspension lowers to an explicit **resume state**: a small integer state
  id plus the live `val` slots, stored in the actor's frame — never a parked
  thread or a native stack reference (per
  `stackless-continuation-safety.md` P0).
- The frame is charged (count and bytes) before allocation, with
  overflow-safe accounting and rollback; exhaustion is a defined supervised
  failure that reclaims exactly once and preserves healthy siblings.
- Resume is **exclusive and generation-fenced**: a completion carries
  `(op_id, generation)`; the actor resumes only if the generation matches
  the current one and the deadline has not passed. Stale completions are
  rejected and counted, never resumed.
- Cancellation transitions the frame through a `Cancelling` state to
  `Retired` exactly once; a cancelled continuation never resumes.

## 4. Lowering plan (in order; steps 1–3 are done)

1. **HIR** ✅: `await` is a suspension node (`HirKind::Suspend`) with the
   operation and its argument; only `upstream` is admitted, and `await` in
   a `const` initializer is rejected.
2. **Reference evaluator** ✅: `evaluate_args_with_upstream` resolves
   `await upstream(n)` through a host-supplied function; without one it
   fails closed with `Unsupported`.
3. **SSA** ✅: `await` lowers to `Ssa::Suspend { arg }` with the argument
   lowered first; `suspension_frame` computes the exact live pre-suspension
   definitions (the future frame) at each suspension point, stopping at
   suspension boundaries. MIR lowering (`ssa_to_stack`/`ssa_to_slots`),
   `cfg::validate_scalar`, and `checked_ssa_value` still reject `Suspend`.
4. **Codegen** ✅: `ssa_to_state_machine` splits SSA at suspension points
   into verified segments (resume segments restore `suspension_frame`
   slots, then the resume value); `emit_state_machine` dispatches on the
   `argv[1]` resume state and writes the frame record on suspension.
   Exercised by the Linux differential test
   `suspending_guest_resumes_from_frame_record` (not yet executed on
   Linux — GitHub `native.yml` is zero-step).
5. **Runtime**: replace the host `Phase::Suspended` bookkeeping with the
   guest frame; the completion envelope already carries `op_id` and
   `generation`, so the wakeup path is unchanged in shape.

## 5. Fail-closed boundaries

- Unknown async operations, `await` in unsupported positions, async
  functions calling async functions (nested suspension), and any construct
  outside the straight-line profile are rejected **before** codegen.
- No GC, no shared-memory access from isolated guests, no direct
  connections: `upstream` goes through the host blocking pool only.
- Single- and multi-threaded configurations must produce identical
  results; polling vs. direct resume is an implementation choice, not a
  semantic one.

## 6. Qualification (required before any claim)

Compile real positive/negative `.atto` guests: ready and pending `await`,
deep nested suspension, cancellation/completion races, stale wakeups,
quota exhaustion, sibling and supervisor survival on one worker, low
native stack, cleanup exactly once. Record exact head/tree, target, mode,
executed steps and outputs. Host models and zero-step CI are not evidence.
