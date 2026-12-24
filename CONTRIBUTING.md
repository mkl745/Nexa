# Contributing to Nexa

Nexa is built by an engineering process that values correctness and honest
reporting over speed of appearance. The governing document is
`docs/NEXA_MASTER_PROMPTS.md` (Permanent Project Contract, Part I). The rules
below summarize what matters day to day.

## Ground rules (Contract Part I)

1. **Honesty first.** Never mark a feature complete when it is partial, never
   claim a command or workflow succeeded unless its result was observed, and
   never replace a real implementation with a mock and describe it as
   production functionality. Temporary workarounds must be explicit, bounded,
   tested, and carry an expiration/removal condition.
2. **Status vocabulary.** Phase reports use exactly one primary status:
   `PASSED`, `PASSED_WITH_DOCUMENTED_LIMITATIONS`, `INCOMPLETE`, or
   `BLOCKED`. Prefer this vocabulary in sub-session reports too.
3. **Specification-first.** New subsystems get boundaries, APIs, error
   behavior, and acceptance criteria before implementation; code/spec
   divergence must be resolved deliberately, in the spec or in the code.
4. **Frozen stages.** `nexa-parser`, `nexa-sema`, and HIR lowering
   (`nexa-hir`) are currently frozen. Do not edit them without an explicit,
   recorded exception (this includes drive-by lint or format fixes).
5. **Tests.** Positive and negative tests for every feature; regression tests
   for fixed defects; deterministic where practical, with environment limits
   recorded (`docs/testing/TESTING.md`).
6. **Secrets.** Never commit credentials, keys, keystores, or tokens. Signing
   integrates through environment variables only (e.g. `NEXA_KEYSTORE_*`).

## Development setup

See `docs/guides/GETTING_STARTED.md`. Short version: a pinned Rust toolchain
(`rust-toolchain.toml`, 1.100.1; MSRV 1.97) plus a C11 compiler
(`cc`/`gcc`/`clang`) for the native backend.

## Workflow

- Branch from `main`, work on the session branch, and merge through a pull
  request (the project's history is all PR merges).
- Keep commits focused and messages factual ("fix", "feat", "docs", "style",
  "test" scopes; reference the report or finding id when applicable).
- Before opening a PR, run at minimum:

  ```sh
  cargo build --workspace
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  # fmt gate is scoped to first-party, non-frozen crates (see
  # docs/release/KNOWN_LIMITATIONS.md "CI fmt gate scope"):
  cargo fmt -p nexa -p nexa-adapter -p nexa-ast -p nexa-async -p nexa-bench \
    -p nexa-build -p nexa-cbind -p nexa-codegen -p nexa-codegen-c -p nexa-db \
    -p nexa-diag -p nexa-ffi -p nexa-format -p nexa-http -p nexa-lexer \
    -p nexa-mir -p nexa-net -p nexa-nidl -p nexa-platform -p nexa-runtime-core \
    -p nexa-server -p nexa-source -p nexa-tls -p nexa-token -p nexa-ui -- --check
  ```

  (`cargo fmt --all -- --check` is intentionally not the gate: vendored
  sources stay byte-exact and the frozen front-end crates carry pre-existing
  rustfmt drift by policy.)

  Record anything that cannot pass in the PR description rather than
  weakening the check.

## Reports

Phase and sub-session work is recorded in `reports/` using the Master Prompt
Part V structure (executive summary, status, baseline, objectives vs
criteria, work completed, ADRs, repo changes, build/test results, CI,
performance, security, issues found/fixed/deferred, debt, compatibility
matrix, reproduction instructions, handoff, final honest assessment). A
different agent must be able to continue from the report alone.

## Licensing

By contributing you agree that your contributions are dual-licensed under
MIT OR Apache-2.0 (see `LICENSE` and the license decision in
`CHANGELOG.md`).
