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
