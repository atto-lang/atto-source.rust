# Evidence ledger

Status: NOT_CERTIFIED. Stage-0 host and native tests have been executed against the exact merged tree in a same-organization CI mirror with its own runner budget; the atto-lang runner still starts zero steps. The executed run is linked from PR #2.

The native differential test executes 150 standalone ELF guests on Linux x86-64, including checked overflow and nested expressions; it compares against an independent wide-integer evaluator. Parser rejection, MIR verification and byte determinism are host tests.

CI prints the exact Git HEAD, Rust version, target, fixture and guest SHA-256; examine nonzero executed steps before recording any result. This is provisional smoke evidence, not a canonical four-state receipt emitter. No source export beyond the explicitly approved CI mirror is authorized by this file.

Consolidation adds 484 host arithmetic comparisons, 2,047 bounded MIR shape comparisons, malformed MIR negative controls, six constant CLI guest cases and negative/no-overwrite checks. These execute in the mirror run linked on PR #2.

## Checked division candidate

The next candidate adds signed truncating division and a distinct zero-divisor exit status. 199 differential guests plus 10 division order/fault-precedence guests are defined, not yet executed for the new candidate. The prior stage-0 receipt does not qualify this change. Named remainder/modulus and typed recoverable runtime errors are still unsupported. The fixture exit codes are not the canonical Atto error ABI.

## Abstract division guard verification

Local Z3 4.13.3.0 executed verification/division-guards.smt2: six UNSAT safety checks and three SAT weakened-rule/witness controls. Model Git blob 7a5a124650137b275e5d75a85a080ca9ec58ca9c. The model is QF_LIA over symbolic signed-i64 operands with explicit quotient magnitude lemmas. It establishes the abstract guard partition and quotient representability under those lemmas, not an end-to-end proof of generated x86 instructions, parser, actual quotient calculation or error propagation. No native CI is implied. The short forward branch now computes and range-checks its displacement instead of embedding a magic constant. Native execution remains required for this head.

## Named integer remainder and modulus candidate

The same draft adds exact named Integer.rem and Integer.mod in bounded scalar expressions. Zero divisor remains exit 71; MIN/-1 returns zero for remainder/modulus but division remains overflow. No raw percent operator is admitted. Added 242 boundary-pair guests and eight targeted guests (250 total additional planned cases), plus malformed-admission controls. No new native guest results claimed.

Locally executed the exact verification/remainder-modulus.smt2 model using libz3 4.13.3.0: five UNSAT and two SAT controls. Git blob 36079bbd4a5c0f042db3617447e1ddfd94f7add8. This proves the abstract correction range under truncating-remainder bounds, not generated instruction correctness, full remainder semantics, or canonical error ABI.

## Machine-word modulus correction

Local libz3 4.13.3.0 executed verification/mod-word.smt2: 3 UNSAT, 2 SAT mutation controls. Model blob e1a1d7f03b7b400775cbf15317be470f986a1de3. This QF_BV model checks sign-aware 64-bit correction against 65-bit widened arithmetic under abstract truncating remainder bounds, including MIN divisor. It does not prove actual IDIV, instruction decoding, code generation, parser correctness or runtime fault precedence. Native CI is still required.

Cross-backend parity obligations: compare checked division fault identity, truncating remainder sign, Euclidean modulus range, MIN/-1 special case, MIN divisor, and left-to-right fault precedence against each supported backend using the canonical spec and executed guests. Fixture exit statuses 70/71 are local to this backend; compare normalized semantic results, not raw exit status. All other backends remain unverified in this pass.

## Stack MIR invariant

Local libz3 4.13.3.0 executed verification/mir-stack.smt2: four UNSAT and two SAT controls. Git blob d5ef8a1faf953470b1168691bee53092d188b1b9. Abstract one-step transition preserves nonnegative bounded depth, rejects underflow and rejects an over-budget push. Induction requires an initially empty stack and a separate final-depth-one check; this does not establish actual Rust verifier or generated machine-code correctness. Added CI gate; not executed in GitHub Actions. Shared obligation for all stack-based lowerings, not a cross-backend parity receipt.

## Checked forward relocation

Local libz3 4.13.3.0 executed verification/forward-relocation.smt2: 4 UNSAT and 2 SAT mutation controls. Exact model Git blob 72de5af1c2d4c2f32dcc99985464763c55b743b4. This QF_LIA model covers the admitted offset/target/displacement relation for 64-bit usize and signed rel32, not instruction decoding or actual Rust execution. The existing relocation regression enumerates 93,611 inputs, including usize::MAX, but has not executed on this head. Native CI remains required. For other direct native emitters, compare offset bounds, signed displacement reconstruction and failure atomicity as shared obligations; no other backend execution is implied.

## Signed addition/subtraction flags

Local libz3 4.13.3.0 returned 4 UNSAT and 2 SAT on the QF_BV model verification/add-sub-overflow.smt2 (Git blob 638effc4fcc73908341f0bfddd3849e42b79c4a4). Sign-based overflow predicates agree with widened 65-bit arithmetic for every pair of 64-bit inputs. The two SAT controls expose an incorrect subtraction sign rule and omitted overflow checks. This is a mathematical flag model, not a proof of x86 instruction encoding, flag lifetime, actual Rust or generated guest execution. Added exact solver CI gate. Shared parity obligation: all backends must report checked signed add/sub overflow distinctly, including operand ordering; no other backend tested here.

Added host-reference comparisons for remainder/modulus using checked Rust operations, including explicit zero and MIN/-1 handling; not executed in Rust CI.

## Multiplication representability and mixed arithmetic parity corpus

Local libz3 4.13.3.0 actually returned 4 UNSAT and 2 SAT on verification/mul-fit.smt2, Git blob 49284eaa02e85fd4f27974e27736daf6398f0db4. This establishes the equivalence between sign extension, high-word overflow predicate and signed i64 range for an arbitrary 128-bit result; the exact operand multiplication checks are limited to 8-bit operands. This is not a 64-bit multiplier implementation proof, instruction proof or execution receipt.

Added 360 planned nested native guest comparisons across all six checked arithmetic operations, both association directions and five boundary triples, using the independent checked Rust reference and exact fault identity. Also tests deterministic emitted bytes. These Rust and guest tests are NOT_EXECUTED. The corpus is suitable for normalized cross-backend comparison (value, overflow, division-by-zero), not evidence of cross-backend execution.

## Straight-line scalar SSA admission

Compiler now routes bounded scalar AST through explicit single-definition i64 IDs before checked stack MIR lowering. Rejects forward/self references, duplicate uses, consumed values, wrong operand order, extra live values, incorrect result IDs and excess instruction count. The 125 operand/result combinations and targeted rejection tests are defined but not executed in Rust. General CFG, phi nodes, reusable SSA values, register allocation and general typed HIR remain unsupported.

Executed verification/ssa-order.smt2 locally via libz3 4.13.3.0: three UNSAT and two SAT. Exact local Git blob 3cd7bd3468734415124f1c8c64d77bf9781b7491. The abstract model assumes distinct increasing live stack IDs and checks ordered consumption; it is not a proof of the Rust implementation, CFG dominance or native lowering. No native guest execution or cross-backend parity claimed.

## Independent IR evaluation and first-fault order

Added test-only indexed SSA and stack MIR evaluators using checked Rust arithmetic rather than the AST's widened oracle. Both compare against AST evaluation on 9,000 nested expressions spanning six operations, both associations and five signed boundary values. Tests also reject malformed SSA before arithmetic evaluation and cover competing left/right faults. These Rust tests remain NOT_EXECUTED. The SSA evaluator shares the admission verifier; the two IR evaluators share the checked arithmetic reference. This is not independent verification of the verifier or native instructions.

Local libz3 4.13.3.0 executed verification/fault-order.smt2: four UNSAT and two SAT mutation controls. Local Git blob 3144ba898316a3bda23f6b5a7d98a46009436bfd. The abstract three-status composition model proves left, right and parent fault precedence and associativity of ordered first-fault composition; it does not justify arithmetic reassociation or prove emitted code. Native and other backend execution remain unverified.

## Opt-in closed scalar folding

The baseline compile API and CLI remain the default. The optimized API and provisional compile --optimize flag validate source and SSA first, then replace the whole closed expression with a constant only when the widened AST evaluator and checked indexed SSA evaluator both succeed with the same value. Faults or disagreement preserve the exact baseline MIR. No speculative effect elimination, reassociation or general optimization is admitted. Added 150 planned paired native comparisons (300 guest executions), deterministic emission checks, rejection and fault-byte-identity controls. Rust tests remain NOT_EXECUTED.

Local libz3 4.13.3.0 executed verification/fold-policy.smt2: 4 UNSAT, 2 SAT. Exact local Git blob f317a6de9127ec68ca44b5db6165d10ed2105d1a. The abstract policy proves outcome preservation assuming independently computed original/candidate statuses and values; it is not a proof of evaluator correctness or machine instructions. No backend parity or performance claim.

## Typed HIR and signed integer constexpr locals

The compiler now resolves a typed i64 HIR before erasing constants and lowering SSA. Supports explicit const int and implicit type-first int declarations in the existing braced main fixture, sequential immutable constant references and checked arithmetic. Binding IDs are lexical declaration indices; unresolved, self/forward, duplicate and mismatched references fail closed. Constant faults reject compilation even for unused declarations. Runtime val/let, general const types, named constexpr calls, mutation and nested scopes remain unsupported. This narrow profile follows atto-spec language/compile-time-constants-v1.md; it is not complete const conformance. Added 14 source cases; Rust tests NOT_EXECUTED. No guest parity claim.

Local libz3 4.13.3.0 executed verification/const-order.smt2: 3 UNSAT, 2 SAT. Git blob 82d3a297a47fb9b8ff44de55a491d863c0673000. Abstract prior-index visibility and admission model assumes typed/evaluated/duplicate predicates are correctly supplied; it does not prove parser, resolution, evaluation, HIR erasure, or guest execution. Shared const parity target: explicit/implicit equivalence, forward/self reference rejection, compile-time fault rejection even when unused, and no demotion to runtime val/let. No other backend executed.

## Runtime immutable integer locals and reusable SSA

Implemented bounded explicit/inferred val locals in the braced scalar main profile. Initializers are evaluated once in declaration order including unused values; references use reusable SSA IDs. A separate verified slot lowering stores each SSA definition in an immutable indexed slot in a fixed 2048-byte stack frame, then loads the return value. Constant references remain compile-time; runtime dependencies in const initializers are rejected. The existing expression-only path retains single-use stack MIR. Runtime-local programs conservatively bypass folding. No general CFG, register allocation, shadowing, mutable bindings or effectful calls. Added 125 verifier combinations, targeted controls, 12 source cases and 8 native guest cases, all NOT_EXECUTED in Rust. The exact locally executed QF_LIA slot model returned 4 UNSAT and 2 SAT using libz3 4.13.3.0; Git blob 83096a1fa2812e79f6f4aa8b0475ba91f10dfc11. This models slot bounds, publication and no overwrite, not actual Rust or machine instructions. No cross-backend guest parity claimed.

## Bounded CFG admission foundation

Added forward-only CFG validator with typed SSA definition sites, unique IDs, checked branch targets, full reachability, predecessor-intersection dominance and local definition-before-use. Limits: 64 blocks, 256 definitions. Current compiler routes its existing scalar SSA through the single-block CFG admission adapter before MIR lowering; multi-block validation is internal only. No source conditional syntax, phi nodes, loops or native branch lowering introduced. Rust regression tests are defined but NOT_EXECUTED.

Executed verification/cfg-dominance.smt2 in local libz3 4.13.3.0: three UNSAT and two SAT controls. Exact locally calculated Git blob bd22f60ba9b0e3a772e8beac3624ba2344cdc9cc. Model covers abstract two-predecessor intersection and same-block ordering, not the full CFG verifier or Rust/native implementation. No cross-backend guest parity claimed.

## Initial structured conditional lowering

Implements a narrow single-expression value-if/ifnot/unless subset with Boolean literal or integer eq predicates, integer arms, mandatory else/fi, static resolution of both arms, and native forward branches with checked relocations. Whole return expressions and nested whole-arm selections are supported; selections inside arithmetic and runtime-local blocks remain unsupported. Const initializers can evaluate selected arms. Each scalar leaf passes existing single-block CFG/SSA/MIR validation; multi-block CFG-to-native equivalence is not proved, and structured branching does not yet use a general CFG join or phi. The optimizing path conservatively retains baseline selection emission. Added 14 source cases and 10 native guest cases; Rust tests NOT_EXECUTED.

Local libz3 4.13.3.0 actually returned 3 UNSAT and 2 SAT on verification/branch-selection.smt2; exact local Git blob 0d52d6aa2240cac26cce4af374ddf0c2713a8b78. A separate Python enumeration of 54 abstract predicate/arm status cases matched the expected selected outcome, exposing 6 eager-arm mutant mismatches and 12 inverted-selector mutant mismatches. Neither model proves emitted instructions or actual guest behavior. Target spec: atto-spec spec/27-value-conditionals-and-do-if.md and spec/27-conditional-expression-modes.md. No other backend tested.

## Two-edge typed phi admission

Internal forward-only CFG admits a typed phi prefix with exactly two distinct actual predecessor edges, edge-specific dominance and matching incoming types. Rejects missing, repeated or foreign predecessors, cross-arm unavailable values, wrong types and phi after ordinary instructions. Added 900 Rust operand/edge combinations and seven targeted assertions; NOT_EXECUTED. No source-to-phi lowering or native phi emission yet; structured selection remains separate.

Executed verification/phi-edge.smt2 with local libz3 4.13.3.0: four UNSAT and two SAT. Local Git blob 2782124bbde3c12131832ffa5db11364414869bd. Independently enumerated 4,800 abstract edge membership, availability and type combinations against a sorted-multiset oracle: 24 admitted, zero mismatches. This is model-level evidence only, not a Rust verifier or native instruction proof. No cross-backend execution claimed.

## Native forward CFG with phi destination slots

Selection-containing scalar programs now lower through the typed CFG builder and verifier before native emission. Supports conditional runtime initializers, arithmetic with conditional operands, nested predicates and reusable local values. Phi copies occur on predecessor jumps, with globally unique destination slots and dominating sources. Reject branch-to-phi critical edges; builder inserts explicit jump predecessors. Non-selection programs retain the existing baseline/optimized paths. Selection programs bypass optimization. No loops, general critical-edge splitting or register allocation. Eight native guests and three CFG construction tests defined, NOT_EXECUTED. Local abstract array model verification/phi-copy.smt2 returned 3 UNSAT and 1 SAT; exact Git blob 23cf46032591559f72ac30afa9e8984467c0e945. This proves two-copy noninterference under distinct source/destination assumptions, not Rust implementation or native instructions. No guest parity claimed.

## CFG interpretation and branch displacement validation

Added a test-only typed CFG interpreter using the independent checked arithmetic reference, selected-edge phi reads from a pre-join snapshot, and a bounded forward traversal. It shares the CFG verifier and builder; it does not independently verify them. Added 9,000 AST/CFG comparisons, five nested and eager-fault cases and relocation corruption controls. These Rust tests are NOT_EXECUTED. Native CFG emission now decodes its patched rel32 displacement and checks agreement with the intended explicit block/exit NOP boundary. This is targeted relocation validation, not full machine-code decoding or translation validation.

Local libz3 4.13.3.0 actually executed verification/cfg-progress.smt2: four UNSAT and two SAT. Exact Git blob 54519051076909db3c4eaa3864ba5944ac433302. The model covers a forward-edge progress bound and two-way selected-source publication under distinct IDs, with self-edge and wrong-source mutation witnesses. No Rust implementation, native execution or cross-backend parity claimed.

## Conditional CLI observation corpus

Standalone Python harness exports 22 identical source cases and expected observations for reuse by other backends (10 values, 4 overflow, 4 division-by-zero, 4 compile rejection). The Rust-specific adapter checks exact signed little-endian output or fault exit identity and rejects malformed envelopes, stale artifacts on compile rejection and unexpected diagnostics. Baseline and optimized modes give 44 planned compile attempts, including 36 native guest runs if accepted as expected. Local Python self-test actually passed 8 positive and 11 negative envelope checks; no compiler or guest executed in self-test. Exact committed script Git blob caab46ecfa79ecb7df5a82f015a0b43bb0d2169a; re-executed locally after matching the committed bytes (one extra blank line). SHA-256 35b9efbaa13a3f068eeab8f5f093c77070f0846b23d193c1b5df0ca3f2843712; exported corpus SHA-256 8e7a1d2d28802bbbd4ba91f863f6c388395f9701e38bb930ff7194306d051331. CI records exact head/tree and compiler/corpus hashes before running candidate. Other backends need their own normalized diagnostics and ABI adapters; no cross-backend execution claimed. This harness is not an independent runner attestation, and is not a sandbox for untrusted compilers.

## Forge and Cranelift conditional corpus adapters (preview)

Added an opt-in adapter for trusted local compiler binaries. Forge uses the actual scalar frontend's source-to-C++ CLI (reviewed at cfea2ffc8c969f8784a9e2afb23cf030abffc188), then C++20 native compilation and execution at O0/O2. Cranelift uses emit-object and the documented oreslang_scalar_entry ABI (reviewed at 402a798216a0f725ff7b4a9d9d555ae8957968cd), links an independent C driver and executes it at both host link/driver optimization levels. The latter does not imply two Cranelift optimization modes. Both adapters preserve identical source and normalize exact signed decimal values and separate overflow/division-by-zero status. Unqualified rejection is never counted as diagnostic parity; generic frontend errors, unsupported features, crashes and link failures do not establish a match. No actual Forge/Cranelift binary was available here. The adapter self-test ran locally with GCC and Clang: 32 envelope/classification checks and 20 real synthetic native ABI-stub executions; zero Atto guest executions. Local Git blob 7fcf3f7d40f24c8f621691453438683ad0851584, SHA256 bbd81e42c11b5f96e87f83596ed9978b00a3912c220d9672d5fcd4bab71a1ae0. The script does not fetch private code or credentials, attest runner identity or sandbox untrusted binaries. Actual compiler/guest comparisons and reviewed rejection mapping remain NOT_EXECUTED. Use conditional_corpus.py --list to export the case JSON; then backend_adapters.py --backend forge --compiler /absolute/forge_scalar --cc /absolute/g++ --include /absolute/forge/include --corpus /absolute/cases.json, or --backend cranelift --compiler /absolute/orescranelift --cc /absolute/gcc --corpus /absolute/cases.json. Keep these experimental adapters in the existing draft until shared harness integration/overlap review is complete.

## Fail-closed corpus identity and complete coverage

Fixed a vacuous-pass bug in backend_adapters.py: an empty or substituted input corpus could previously return success without matching the intended cases. Bounded JSON admission now rejects duplicate keys and compares the exact ordered canonical case structure, including types, sources and expected observations, against the checked-in generator. Hash the bytes actually admitted; require every one of 44 case/mode pairs exactly once with MATCH, rejecting duplicates, foreign pairs and unqualified rejection. Locally executed gate checks: 3 positives, 22 negative controls. Re-executed adapter self-tests: 32 envelope/classification checks and 20 synthetic ABI executions under GCC/Clang; no Atto guests. Git blobs for local files: corpus_gate.py df87546c47bf25ad6a974e5b37906ebbe97a91da; backend_adapters.py 4927cf50d555c12c469d1786e41e6be769baebc7. Executed abstract coverage SMT model under libz3 4.13.3.0: 4 UNSAT, 2 SAT, local Git blob a46669382f327b1a517dcad32a6915b93a7dd262. Count model assumes unique eligible records are correctly counted, not a proof of the Python implementation or compiler. No parity certification or native compiler execution claimed.

## Sequential phi prefix induction model

The existing two-copy model is extended with a symbolic one-copy induction step for arbitrary-length edge-local phi prefixes. Under unique destination slots, source/destination disjointness, and the induction invariant that unread sources retain their original contents, each copy publishes its selected pre-prefix value and preserves prior publications and untouched slots. Two SAT mutation controls demonstrate failure with repeated destinations and destination/future-source aliasing. The current forward CFG verifier checks unique definition IDs and predecessor dominance; the proof assumes those conditions and does not establish verifier correctness, native instruction correctness, or compiler parity.

Local libz3 4.13.3.0 executed the exact model: four UNSAT, two SAT. Git blob a851b216a2e656b06ea34434b53ef5ca80908aa0; SHA-256 32f2fe8a5fb426cdad8d60199e4b0936558a9f0e822a14553008c6a887e057f2. CI adds an exact-output check. Rust compilation, native guests and other backends remain NOT_EXECUTED for this change.

## Sealed AOT artifact gate

`native_layout_tests::every_artifact_is_static_aot_without_loader_or_dynamic_section` parses the emitted image for every lowering path (literal, checked arithmetic, division, named remainder/modulus, selection, runtime locals and optimized folding) and asserts the sealed-AOT shape: `ET_EXEC`, x86-64, no section headers, one RX `PT_LOAD` covering the whole file, one non-executable `PT_GNU_STACK`, and no `PT_INTERP`/`PT_DYNAMIC`. `native.yml` additionally requires `readelf -hW` type `EXEC`, rejects `INTERP`/`DYNAMIC` program headers and dynamic section names, and rejects any dynamically resolved library via `ldd`. This is a structural AOT property of the stage-0 scalar artifacts, not full-language AOT, zero-GC or sandbox certification. Locally executed on macOS with Rust 1.85.1: 2 layout tests passed (30 lib tests total in the host suite). Exact-head Linux execution is recorded by the mirror CI run linked below.

## Race, deadlock and starvation obligations

Three abstract single-space scheduler models were added and executed locally with `z3 5.4.2`:

- `verification/race-freedom.smt2` — exclusive guest lease ownership, current-generation admission, non-owner rejection and the host-write ban; two mutation controls (dropped exclusivity, dropped generation fence). Transcript: four UNSAT, two SAT. Git blob `91a6783b4063b85b6b568776c4aad5dcddcfcf1f`; SHA-256 `6989299009a7855e22e770fdb719e1b94935a00a635ccab8c33b99c3c4eaa1c1`.
- `verification/deadlock-freedom.smt2` — no hold-and-wait, single holder, mutual wait and lost-wakeup exclusion; two mutation controls (hold-and-wait cycle, wait without holder). Transcript: four UNSAT, two SAT. Git blob `925be6cf24acb483ec6d607cda6c7c5ca5fbc18f`; SHA-256 `432c3205bab5a6952a3031b5f7ad2f70eb562529136efd428ec16d8aa6f3d6b4`.
- `verification/starvation-freedom.smt2` — FIFO service each pending turn, bounded four-turn host-only runs, head-of-line progress and no-skip; two mutation controls (skipped service, unbounded host run). Transcript: four UNSAT, two SAT. Git blob `409f3e89196d0ff9ff3e943d2c3f4fe831a61213`; SHA-256 `dde43ae4778bc6445813f15ec12c054596103d4f2bbc406e333a5cc0ebaa16cc`.

`scheduler-model.yml` now gates all three with exact transcripts next to the generation-fenced lease models. The models assume serialized atomic transitions and one mutable space with two carriers; they do not prove the atomic implementation, memory model, wakeup path, cancellation cleanup, generation wrap, wall-clock latency, actor execution or cross-backend parity. See [AOT_AND_CONCURRENCY_SAFETY.md](AOT_AND_CONCURRENCY_SAFETY.md).

## Host runtime foundation: generation-fenced leases and bounded-turn scheduler

`src/runtime.rs` now implements the transitions described by the race, deadlock and starvation models as dependency-free host code (no unsafe, no external crates):

- `LeaseTable` packs owner and generation into one `AtomicU64`. Admission is a compare-and-swap that returns `Busy` instead of blocking, so callers cannot hold one lease while waiting for another. Release advances the generation and clears the owner in the same CAS; wrong owner and stale generation are rejected. At generation `u32::MAX`, admission fails closed and never wraps.
- `TurnScheduler` provides FIFO guest admission and admits at most four consecutive host-only turns while guest work is pending, then forces a guest turn. With no pending guest, host work may run.

Locally executed host tests with Rust 1.85.1: 39 lib tests and 8 integration tests passed. The eight runtime tests exercise two real contending threads with exclusive critical sections (zero overlaps across 40,000 acquisition attempts), stale and forged release rejection, fail-closed exhaustion, FIFO order, the host-streak bound, a continuous host flood that still services the queued guest within the bound, and an overridden host bound. Git blob `3fb5b20825086a47849c5830f974f822aa8bf7d7`; SHA-256 `80b6c1608a2cdd894b8928556e13bc93723db24be65654c5554a61d898419f84`.

Not implemented or proven: actors, mailboxes, wakeup lists, blocking waits, cancellation cleanup, guest-side scheduling, Loom/model checking of the atomics, and cross-backend parity. The thread tests exercise the atomic discipline, not a complete executor or memory-model refinement. The new [CI evidence policy](CI_EVIDENCE_POLICY.md) records exact-tree mirror execution, zero-step classification and claim boundaries.

## Canonical unsigned 32-bit byte lanes and checked shifts

The native Rust bootstrap admits `core.u32_endian` from the canonical
common-source revision `879c6b45309a144a115f7e81b001749b5c51248e` through a
registered namespace import. Its flat functions are linked through the
existing lexical module resolver and callable lowering. The six exports
implement byte extraction and little- and big-endian packing with integer
AND and the two logical shifts. Invalid runtime shift counts have a distinct
fixture exit status of 75. Invalid constant declarations fail admission.

Local Unicorn 2.1.4 x86-64 execution used the actual ELF artifacts from both
public compiler tiers. The 3,082 imported byte-lane and pack vectors per tier
(6,164 total), 32 direct bitwise and first-fault cases across both tiers, 20
previous identity and probe-ID cases, and four state-machine start/resume
cases passed. Six additional CLI-produced guest comparisons passed. Fault
cases had the expected exit status and empty stdout. The state-machine test
checked both successful and invalid-distance resumption. The Linux-native
integration tests compile with Rust 1.82.0 for x86-64 Linux, with origin
execution still pending for this candidate.

The updated abstract fault-order, folding and branch-selection models include
shift-range faults. Local Z3 5.4.2 produced their expected transcripts. The
new `verification/shift-guards.smt2` model produced three UNSAT safety checks
and two SAT mutation witnesses, with Git blob
`2a8ee7c7d111b40cb0fc6b1cc19a52fc76026cb7`. The proof establishes the abstract
count-range and hardware mask relationships. Executed native ELF receipts
provide the separate instruction-level evidence.
