# Evidence ledger

Status: NOT_CERTIFIED. Stage-0 host and native tests have been executed against the exact merged tree in a same-organization CI mirror with its own runner budget; the atto-lang runner still starts zero steps. The executed run is linked from PR #2.

The native differential test executes 150 standalone ELF guests on Linux x86-64, including checked overflow and nested expressions; it compares against an independent wide-integer evaluator. Parser rejection, MIR verification and byte determinism are host tests.

CI prints the exact Git HEAD, Rust version, target, fixture and guest SHA-256; examine nonzero executed steps before recording any result. This is provisional smoke evidence, not a canonical four-state receipt emitter. No source export beyond the explicitly approved CI mirror is authorized by this file.

Consolidation adds 484 host arithmetic comparisons, 2,047 bounded MIR shape comparisons, malformed MIR negative controls, six constant CLI guest cases and negative/no-overwrite checks. These execute in the mirror run linked on PR #2.

## Checked division candidate

The next candidate adds signed truncating division and a distinct zero-divisor exit status. 199 differential guests plus 10 division order/fault-precedence guests are defined, not yet executed for the new candidate. The prior stage-0 receipt does not qualify this change. Named remainder/modulus and typed recoverable runtime errors are still unsupported. The fixture exit codes are not the canonical Atto error ABI.
