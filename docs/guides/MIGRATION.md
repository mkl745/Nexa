# Migration and Versioning Guide

> **Status (2026-12-26):** Nexa is `0.1.0` — pre-release. This document
> explains **how versions, editions and migrations work in Nexa** and what
> you must do when you move between them. It is not a promise that any
> specific future version exists; the compatibility axes below are the
> contract that future versions must honor.
> Normative reference: `docs/specification/COMPATIBILITY_STRATEGY.md`.
> Related: `CHANGELOG.md`, `docs/tooling/PACKAGE_MANAGER.md`,
> `docs/release/KNOWN_LIMITATIONS.md`.

## 1. The six compatibility axes

Nexa versions six independent things; moving one never silently breaks
the others:

1. **Language edition** (`2027`, `2030`, …) — declared per package in
   `nexa.toml` (`edition`). Within `1.x`, older editions keep compiling on
   newer compilers. Breaking syntax/semantic changes enter **only** via a
   new opt-in edition.
2. **Compiler & CLI SemVer** (`0.y.z` pre-1.0; `1.y.z` post-1.0) — CLI
   flags and exit codes follow a deprecation window (warn ≥2 minor
   releases before removal post-1.0).
3. **Standard/runtime libraries** (`nxr-*`) — SemVer, coupled to the
   release train initially, decoupled later.
4. **Native ABI** — **unstable**, pinned to compiler hash + target triple.
   Never link against it across compiler versions. Use C ABI via NIDL
   (or, later, Wasm components) for binary interop.
5. **NIDL / C ABI contracts** — explicit interface SemVer
   (`package foo:bar@1.2.0`), enforced by generated `_Static_assert`
   checks. Additive changes are minor; reorders/removals are major.
6. **Programmatic/agent/diagnostic JSON schemas** — integer
   `schema_version`; additive changes are minor; removals/renames are a
   schema major bump.

## 2. Upgrading the compiler

1. **Read the changelog entry** for the version you are moving to —
   breaking changes are recorded there with the migration note.
2. **Rebuild from a clean target dir** if generated artifacts look odd:
   `nexa clean --all && cargo build` (or your package's equivalent).
3. **Re-resolve dependencies deliberately:** `nexa update` — never
   hand-edit `nexa.lock`. `--locked` in CI then proves the graph is the
   reviewed one.
4. **Run the checks:** `nexa check`, `nexa test`, and (if you ship
   bindings) `nexa nidl compat <old> <new>`.
5. **Edition migrations are explicit:** `nexa migrate --check` reports
   what would change; `nexa migrate --dry-run` prints the plan;
   `nexa migrate --apply --approve` applies it; `nexa migrate rollback
   <tx_id>` undoes an applied migration. Never run `--apply` without
   `--dry-run` first on a tree you care about.

## 3. Upgrading packages

Lockfiles are the contract. The flow is always: edit `nexa.toml` →
`nexa update` → review the lock diff → commit both. Locking is
feature-invariant (PD-13), so `--features` toggles cannot drift the lock.
`nexa fetch --frozen` is the strictest consumption mode: lockfile,
manifest and CAS must all agree, no re-resolution permitted.

`nexa.lock` v1 → v2 is upgraded deterministically on non-locked
`nexa fetch`/`update`; there is no manual step. The v2 writer is
byte-deterministic (verified 12C under both toolchains).

## 4. Moving between editions

Editions are per package: a workspace may mix `2027` and `2030` packages
freely. The rules:

- Older editions **must** keep compiling on newer compilers within the
  same major version.
- Migrating edition is a deliberate act:
  `nexa migrate --to-edition 2030 --check`, then `--dry-run`, then
  `--apply --approve`. The tool is conservative; anything it cannot prove
  mechanical becomes a diagnostic, not a guess (`OQ-CMP-01/02` remain
  OPEN; the migration surface is bounded T1 only).
- Formatters exist for edition parity (`nexa fmt --surface compact|pro`),
  but whole-file formatting of commented files is refused by design
  (`OQ-EDT-01`, PD-10) — localized formatting preserves comments.

## 5. What to do when things break

| Symptom | Likely axis | Action |
|---|---|---|
| `nexa check` fails on code that compiled before | language/edition axis | read the changelog entry; run `nexa migrate --check` |
| CLI flag no longer recognized | compiler SemVer axis | see the deprecation window in the changelog |
| `nexa build` fails at link with missing `nx_u_*` | ABI axis | rebuild from scratch with the same compiler; do not mix compilers across the boundary |
| `nidl compat` reports breaking changes | NIDL axis | bump the interface major version; regenerate; update `_Static_assert` |
| Agent/LSP JSON changed shape | schema axis | check `schema_version`; additive-only consumers are unaffected |

## 6. Pre-1.0 expectations (read this twice)

Phases 01–12 are `0.x`: rapid iteration is allowed, **but** breaking
changes still require an ADR, a changelog migration note, and in-repo
example/test updates in the same commit (that is the standing rule in
`COMPATIBILITY_STRATEGY.md` §2, not a courtesy). The source-only RC
(PD-1) is not a stability promise: pin the exact commit/tag you build,
keep your lockfile committed, and re-run the full matrix when moving.

**Post-1.0**, the rules tighten per that document: additive minors,
deprecation windows, edition trains with automated migration. None of
those post-1.0 guarantees applies yet — anyone telling you otherwise is
selling something.

## 7. Rollback

Every `nexa migrate --apply` is transactional (`tx_id`) with
`nexa migrate rollback` as the inverse. For compiler upgrades there is no
binary rollback story — you rebuild from source at the revision you want
(that is the point of source-only distribution, PD-1).
