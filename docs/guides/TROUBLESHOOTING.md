# Troubleshooting

> **Status (2026-12-26):** every entry cites observed behavior or a recorded
> measurement. Where a fix is user-actionable it says so; where the honest
> answer is "this is deferred/blocked", it says that instead of inventing a
> workaround. Deeper detail: `docs/release/KNOWN_LIMITATIONS.md`,
> `docs/release/UNSAFE_INVENTORY.md`, `docs/release/SANITIZER_EVIDENCE.md`.

## Compiler & diagnostics

**`error[E0001]`/`E0002` on weird bytes.** The lexer never panics on
malformed/truncated input — it reports a diagnostic. Since 12D, a multi-byte
character after a backslash reports `E0001`/`E0002` (it previously panicked;
`F-12D-05`, fixed with a regression test). If you see a panic anywhere, please
file it with the input.

**Deeply nested expressions abort the process.** ~600 levels of parentheses
cause an **uncatchable stack overflow** (exit 134, SIGABRT), not a
diagnostic. Loud, not silent — but it is a crash. Fix: reduce nesting or
factor into functions. Fix requires a frozen-crate change (PD-11); tracked
as `F-12D-04` (Medium, PD-14).

**`error[E0920] 1:1: cannot build executable artifact: no `main` entry function found`.**
The file has no `fn main`. Some repository examples (`ownership.nx`,
`equivalence.nx`, `valid_core.nx`) are semantics fixtures, not programs.

**`nexa check` is slow on a huge expression.** See the nesting entry; and
note the parser has no depth limit (same item).

## Formatting

**`nexa fmt foo.nx` exits 1 and prints a refusal.** Working as designed
(PD-10): whole-file formatting would delete your comments, so it refuses.
Observed 2026-12-26: exit 1, file untouched, message names `OQ-EDT-01`.
Comment-free files format normally. Your editor's whitespace handling and
LSP/agent localized formatting (ADR-0042) are unaffected. The fix
(comment-preserving formatter) is future work; `OQ-EDT-01` stays OPEN.

## Lockfile & packaging

**`error[E0816]` under `--locked`.** The manifest changed without
`nexa update`; `nexa.lock` is authoritative for CI. Run `nexa update`
deliberately, review the diff, commit it.

**`error[E0835]` (offline).** Something you need is not in the local
CAS/vendor directory. Run `nexa fetch` (online to your internal
`file://` mirror) or `nexa vendor`.

**Feature toggling changed my lockfile?** It cannot — PD-13 makes locking
feature-invariant. If you observe it, you found a bug; report it.

## Plugins & WASI

**`error[E0846]: PLG_PLUGIN_FEATURE_DISABLED`.** You built without
`--features plugins`. That is the default, on purpose: the plugin host is
reference-only and the WASI 0.3 engine is unavailable (`wasmtime_runtime_available:
false`). Rebuilding with the feature gives you the *reference sandbox* —
there is still no WASI execution claim (PD-4).

**`error[E0847]`.** You asked for a deferred capability (heap/UI profilers,
Stage-D2 DAP). These are not functional; the diagnostic is the honest
answer, not a bug to work around.

## Interop

**`nexa adapter list` output columns look shifted.** Known cosmetic defect:
a version string like `>=21 (API level), NDK r25+` overflows the fixed-width
column and shifts the row (`A-12G-06`). Use `--json` for scripting. Not
fixed; recorded for the next cycle.

**Interop build fails to find `mk_*` symbols.** You built the wrong artifact
(`nexa build foo.nx` without `--emit staticlib`/`--emit sharedlib`); see
`docs/guides/INTEROP_GUIDE.md`.

## Android

**The emulator job failed on API 35 input again.** Known flake
(`A-12G-07`): the injected-Enter step races emulator focus. The fix is
recorded in `reports/PHASE_12_12G_REPORT.md` §7.4. App-side assertions in
that job were passing; the gate is not to be trusted blindly — watch its
history (6 of 7 observed runs green). Not fixed; handed to the next cycle.

**Where is the APK?** From CI only, as the `nexa-verify-apk` artifact of
`android-9g.yml`. There is no signed release APK and never will be in
Phase 12.

## CI & environment

**`cargo build` does nothing / picks the wrong toolchain.** The repo pins
1.100.1 via `rust-toolchain.toml`; with rustup, `cargo` honors it. Without
rustup (Arena sandbox), provision manually —
`docs/tooling/SANDBOX_RUST_SETUP.md` (and note its gotchas table).

**Doctests fail to link in the sandbox (1.100.1).** rustdoc does not
inherit `RUSTFLAGS`; export `RUSTDOCFLAGS` with the same linker override —
see `docs/tooling/SANDBOX_RUST_SETUP.md` §2 (learned the hard way in
Phase 12A).

**Disk full during `cargo test --workspace`.** The full workspace needs
~9–10 GB of target directory; this sandbox has 21 GB. Build one toolchain
at a time; `cargo clean` between; CI is the authority for both-toolchain
status anyway.

**Docs link check says broken link.** Relative links from any committed
`.md` must resolve (CI enforces it). Use repo-relative paths.

## Still stuck?

1. Read the relevant spec (`docs/specification/`) — most "bugs" are
   documented contracts.
2. Check `docs/release/KNOWN_LIMITATIONS.md` — it may be the designed answer.
3. Search `reports/` — every phase records what was measured, fixed,
   deferred and why.
4. Open an issue with the exact command, version (`nexa --version`), OS,
   and the full diagnostic. See `CONTRIBUTING.md`.
