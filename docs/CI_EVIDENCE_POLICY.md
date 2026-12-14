# CI evidence policy

This repository distinguishes what actually ran from what was merely queued or
skipped. The policy applies to every candidate, including mirror runs.

## Classification

- **PASS** — the named workflow completed with all steps successful on the
  exact candidate commit/tree.
- **FAIL** — the workflow completed and at least one executed step failed.
- **NOT_EXECUTED** — the job had zero steps, never acquired a runner, or the
  run is queued/cancelled. A zero-step job is never a pass or a failure of the
  code under test.
- **UNSUPPORTED** — the candidate or platform is intentionally outside the
  admitted scope.

Record the classification alongside the run id; do not summarize a
`NOT_EXECUTED` run as green.

## Source-repo limitation

`atto-lang` Actions can fail to start jobs for account billing reasons. When
that happens the job annotation states the cause and all jobs report zero
steps. This is an infrastructure limitation, not candidate evidence.

## Mirror execution

Until the source account can run Actions, execute the candidate in a test
organization with available capacity:

1. Export the exact tree with `git archive <commit>`; do not copy the working
   directory, untracked files, caches or `.git`.
2. Commit the archive as a parentless snapshot on a temporary branch named for
   the candidate. Record the source commit and tree in the commit message.
3. Verify the mirror tree hash equals the source tree hash before running.
4. Use only the mirror repository's own token/capacity. No source-org
   credentials, PATs, cross-org checkout, secrets or private-source export
   without destination-specific approval.
5. Require the same pinned toolchain, workflow bytes and test steps as the
   source workflows.
6. Record workflow names, run ids, mirror branch, mirror commit/tree, source
   commit/tree and per-test counts in the pull request and
   [EVIDENCE.md](EVIDENCE.md).
7. Keep the temporary branch and logs only as long as needed for review
   (target: seven days), then delete the ref. GitHub may retain unreachable
   objects per platform policy.

The mirror proves that the exact tree passes the checked-in workflows. It does
not attest runner identity, sandbox the compiler, or authorize any other
transfer.

## Required gates

Every candidate that touches the compiler or verifier must run, at minimum:

- `cargo test --locked --all-targets -- --nocapture` on the pinned Rust
  version;
- release build plus standalone guest execution and the static-AOT checks;
- every SMT transcript gate, including the lease, race, deadlock and
  starvation models;
- the conditional corpus and receipt gates when the CLI is affected.

A change that cannot run these gates is `NOT_EXECUTED`, not approved.

## Claim boundaries

Host Rust tests, SMT models and mirror runs do not certify guest semantics,
full-language AOT, zero-GC, actors, parity or sandboxing. Claims must cite the
executed artifact, commit/tree and scope, and must state the unverified parts.
