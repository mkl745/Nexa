# Package Management in Practice

> **Status (2026-12-26):** the local package manager is implemented and
> tested offline; **there is no public registry and no remote publishing**
> (PD-1, `OQ-REG-01/02` OPEN). The normative reference is
> `docs/tooling/PACKAGE_MANAGER.md`; this page is the task-oriented tour.
> `OQ-PKG-02` was **RESOLVED by PD-13** (2026-12-26): `nexa.lock` locks all
> optional dependencies unconditionally, so the lock is invariant across
> feature selection.

## 1. Create a package and build it

```sh
nexa new mylib --template lib
cd mylib
nexa check
nexa test
```

The manifest is `nexa.toml` (schema 1, additive); the lockfile is
`nexa.lock` (version 2, deterministic, byte-identical regeneration verified
in Phase 12C under both toolchains).

## 2. Add a dependency — local paths and mirrors only

There is no crates.io-style fetch from a public host. Sources:

- `path = "../mylib"` — path dependency
- `file://` — a local `nexa-index/v1` mirror fixture
- `git+<url>#<40-hex-sha>` — pinned commit (no fetch from untrusted remote
  during resolve; local fixtures only in tests)
- `[patch]` — override any source locally

```sh
nexa fetch --offline          # resolve + fetch from the declared sources
nexa fetch --locked           # verify nexa.lock is in sync (E0816 if not)
nexa vendor --out vendor      # materialize deps for fully offline builds
```

## 3. Features and optional dependencies

Features are additive and declared in `[features]`. **Locking is
feature-invariant (PD-13):** every declared optional dependency is locked
regardless of which features are active, so toggling `--features` never
changes `nexa.lock` and never trips `--locked`. Feature activation still
decides what is *compiled*; the lock only records what is *resolved*.
If an optional dependency genuinely cannot be resolved, the solver reports
`E0834`/`E0839` — loudly, not silently skipped.

```sh
nexa build --features extra
nexa build --locked          # same lock, regardless of --features
```

## 4. Audit and inspect

```sh
nexa audit --deps            # advisory report on the resolved graph
nexa audit --licenses        # SPDX expressions; venue for the license gate
nexa audit --unsafe          # unsafe-site inventory summary
nexa audit --permissions     # plugin/capability permissions
nexa query deps              # why is X in the graph
nexa query targets           # what does my target set resolve to
nexa query symbols           # symbol ownership across packages
```

All of these are local computations; none contacts a network. (`nexa audit
--deny-vulnerable` gates CI — it fails on unmet allowances.)

## 5. What will never happen

- No `publish` command exists. Pushing to a public registry is not a
  capability of this tree; asking for it is out of Phase 12 scope.
- No code execution at fetch/resolve/install time. Extraction is
  pure-Rust ustar + zstd with zero-code-execution guarantees.
- No implicit upgrades: `nexa update` is explicit, `--minimal-versions`
  and `--allow-recent` bound it; `--locked` is the CI invariant.

## 6. Migrating and compat checks (adjacent tooling)

`nexa compat check`, `nexa migrate --check|--dry-run|--apply`, and
`nexa migrate rollback` implement the Phase 11E migration machinery; see
`docs/specification/COMPATIBILITY_STRATEGY.md` and the Phase 11E reports.
Pre-1.0 (`0.x`), expect controlled breakage per minor version with
migration notes; post-1.0 the rules in that document apply.

## 7. Failure modes

- `error[E0816]` — `nexa.lock` out of sync (something changed outside
  `nexa update`). Fix: run `nexa update` deliberately, or revert the
  manifest change.
- `error[E0835]` — offline mode requested something not vendored/cached.
- `error[E0840]/[E0841]` — mirror trust/rollback/cooldown rejected a
  mirror entry.
- `error[E0837]/[E0838]` — archive rejected (ustar/zstd hardening).

| Topic | Document |
|---|---|
| Full normative reference | `docs/tooling/PACKAGE_MANAGER.md` |
| Registry trust model | `docs/tooling/REGISTRY_SECURITY.md` |
| Migration/compat | `docs/specification/COMPATIBILITY_STRATEGY.md` |
| Build system & cache | `docs/tooling/BUILD_SYSTEM.md`, `CACHE_DESIGN.md` |
| Lockfile wire format | `compiler/nexa-build/src/lockfile.rs` (v1 reader), `compiler/nexa-pkg/src/lockfile_v2.rs` (v2) |
