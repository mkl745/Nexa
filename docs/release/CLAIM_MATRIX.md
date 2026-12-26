# W1 Claim Matrix — Advertised Claims vs Observed Behaviour (Phase 12B)

> **Document status:** Phase 12B Workstream-1 audit (2026-12-25), per
> `docs/release/PHASE_12_PLAN.md` §5.1 item 1. Sources audited: `README.md`,
> `nexa --help` text (`compiler/nexa/src/main.rs`), `nexa targets`,
> `nexa adapter list`, `docs/release/KNOWN_LIMITATIONS.md`,
> `docs/tooling/*.md`, `docs/specification/LANGUAGE_SPEC.md` §2.5,
> `docs/specification/ROADMAP.md`.
> **Categories** are Contract §3: Implemented / Partially implemented /
> Prototype / Planned / Unsupported / Blocked. “Correction” records the
> 12B disposition; no OPEN question is resolved by this matrix.

| ID | Claim (short) | Source | Observed (command/evidence) | Category | Correction |
|---|---|---|---|---|---|
| C-01 | Nexa targets desktop + mobile apps | `README.md` ¶1 | `nexa targets`: only `x86_64-unknown-linux-gnu` verified; mobile = Android emulator Canvas only, no native renderer/device | Partially implemented | Qualified by PD-1 scope in `SUPPORTED_FEATURES.md`; README ¶1 kept as product intent, status ¶ corrected (C-02) |
| C-02 | “Phase 9 INCOMPLETE; Phase 10 not started; ADR-0001…0029” (2026-12-19) | `README.md` Status | Phase 10+11 merged (PR #47 head includes 11H); ADRs now to 0046 | Unsupported (stale) | **Fixed in 12B**: status paragraph + ADR range updated |
| C-03 | Quick start: `cargo build -p nexa` → `new/check/build/test` | `README.md` | CI smoke flow runs exactly this (`ci.yml` rust-toolchain-gate) green at base | Implemented | None |
| C-04 | `--help` USAGE + FMT OPTIONS (`--check`, `--stdout`) | `nexa --help` (`main.rs` help text) | Every listed subcommand exists; fmt behaviour constrained by PD-10 | Implemented | Refusal behaviour documented in `CLI.md` + error text; help text unchanged in 12B |
| C-05 | `nexa targets` tiers (verified/experimental/planned) | `nexa targets` | Matches `known_targets()` in `nexa-codegen/src/target.rs` row-for-row | Implemented (as labelled) | Mirrored in `COMPATIBILITY_MATRIX.md` §1 |
| C-06 | `nexa adapter list` verification tiers | `adapters/*/adapter.toml` | c-abi verified; python-embedded experimental; five designed — matches manifests | Implemented (as labelled) | Mirrored in `COMPATIBILITY_MATRIX.md` §2 |
| C-07 | doctor: “Primary verified host target in Phase 05 (gcc 12 / glibc, ASan+UBSan tested)” | `nexa doctor` check 2 ← `target.rs` notes | Historically accurate for Phase 05 (Phase 05 report); **not** current-head evidence | Partially implemented (dated claim) | Evidence cited here + 12B baseline §2; rewording routed to 12H (code untouched in 12B except PD-10) |
| C-08 | doctor: “SOURCE_DATE_EPOCH unset (reproducible builds default to 0)” | `nexa doctor` check 5 (`nexa-build/sdk.rs`) | Informational check; effective epoch defaults to 0 in `nexa-build/system.rs` | Implemented (scoped) | Scope note: Backend-0 outputs; independent rebuild **not** claimed (R3) |
| C-09 | `nexa fmt` “formats in place … checks … or prints” | `docs/tooling/CLI.md` | Pre-fix: exit 0, deletes all comments (reproduced 12B, report §5) | Partially implemented → defect | **Fixed in 12B (PD-10)**: fail-closed refusal on commented input, all modes; `CLI.md` updated |
| C-10 | “Formatter does not alter comments or literal contents” | `LANGUAGE_SPEC.md` §2.5 | False for whole-file `nexa fmt` pre-fix (comments are AST-external trivia); true for localized editing | Unsupported (whole-file) | **Corrected in 12B**: §2.5 qualifier — whole-file fmt refuses commented files; localized formatting preserves comments |
| C-11 | Whole-file fmt drops comments; localized editing safe | `KNOWN_LIMITATIONS.md` (11D) | Confirmed by reproduction; `format_affected_region` comment-conservation tests green | Implemented (as limitation) | 12B addendum: CLI now refuses; printer unchanged; `OQ-EDT-01` OPEN |
| C-12 | LSP formatting is trivia-preserving | `CLI.md` Stage L2; `nexa-lsp` | Backed by `nexa-edit::format_affected_region`; never calls whole-file printer (ADR-0042) | Implemented | None |
| C-13 | Agent API 21 methods, write-gated (`--allow-writes`) | `AGENT_API.md`; `nexa agent serve` | E2E stdio suites green at baseline | Implemented (bounded) | `OQ-AGT-01/02/03` preserved OPEN; wording divergence vs 11A table recorded in §7 of 12B report |
| C-14 | “No public registry exists/operated” | `REGISTRY_SECURITY.md` honesty banner | No service code/config; local fixtures only | Implemented (honest non-claim) | Title “Design-Only” corrected in 12B (local harness implemented) |
| C-15 | Wasmtime unavailable: `E0846`, `wasmtime_runtime_available: false` | `nexa-plugin` status surfaces | Flags false by construction; reference sandbox only | Unsupported (correctly labelled) | PD-4 keeps out of RC; no claim added anywhere |
| C-16 | PNG screenshot honest exit-2 | `nexa screenshot --format png` path | Exits 2 with limitation message (SVG_PREVIEW refs) | Implemented (as limitation) | `OQ-PRV-01` OPEN preserved |
| C-17 | Android verification (emulator CI) | `android-9g.yml` | Runs 51644164709 etc. SUCCESS at older heads; skipped/manual at base | Partially implemented | Labelled emulator-only/older-head in both matrices; RC-head re-run = 12G |
| C-18 | ROADMAP Phase 12 includes LLVM backend + SLSA pipeline | `docs/specification/ROADMAP.md` Phase 12 row/diagram | No LLVM SDK/code; Master Phase 12 has no LLVM item | Unsupported (aspirational) | **Corrected in 12B (PD-5)**: LLVM post-RC, C11 is RC backend |
| C-19 | Sandbox doctest setup (linker flags) | `docs/tooling/SANDBOX_RUST_SETUP.md` | 12A observed doctest link failure with `RUSTFLAGS` only | Implemented after fix | **Fixed in 12B**: `RUSTDOCFLAGS` required (§2/§3/§5) |
| C-20 | Unqualified “memory-safe / production-ready / release-ready” | Searched `README.md`, `CLI.md`, guides | No such unqualified claim found; README states pre-release 0.1.0 | — (absent) | PD-2 wording adopted; guard: no future doc may add the unqualified claim |
| C-21 | Quantitative performance claims | `README.md`, `PERFORMANCE_TARGETS.md` | Targets labelled provisional; no README numbers | Planned / unmeasured | PD-12 labels; 12F measures or stays silent |
| C-22 | NACR / compat CLI existence | `RECOVERY_ENGINE.md`, `COMPATIBILITY_STRATEGY.md` banners | 11C/11D/11E implemented them; banners say “not implemented” | Implemented (stale banners) | **Banners corrected in 12B** (dated status notes) |

## Defects found by this audit

1. **B-2 / PD-10 (High):** whole-file `nexa fmt` silently deletes comments —
   root cause and fix in 12B report §5.
2. **Stale status surfaces (Medium):** README status (C-02), ROADMAP LLVM
   (C-18), RECOVERY_ENGINE / COMPATIBILITY_STRATEGY banners (C-22),
   REGISTRY_SECURITY title (C-14) — all corrected in 12B docs commit.
3. **Dated doctor note (Low):** C-07 scoped to Phase 05 evidence; fresh
   evidence lives in the matrices/baseline, rewording queued for 12H.

## OQ wording reconciliations recorded (no OQ resolved)

- **OQ-UI-16:** design-level resolution by ADR-0020 (`STATE_MODEL.md` §14)
  vs native Backend-0 ABI still open (`UI_LANGUAGE.md` §12, Phase 11 plan).
  Both levels named wherever cited in 12B docs; status preserved OPEN.
- **OQ-PKG-01 / OQ-PLG-01:** formal review records exist
  (`PUBGRUB_LICENSE_REVIEW_OQ_PKG_01.md`,
  `WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md` §3); older tables still say
  OPEN. Pointer notes added; questions stay OPEN (Phase 11 §15 register is
  authoritative until owners update it).
- **OQ-AGT-02/03:** `AGENT_API.md` register wording vs 11A plan table
  wording differ in emphasis (stable `symbol_id` syntax; unsaved-buffer
  pre-image interaction). Both wordings cited in 12B report §7; no
  protocol change made.
- **OQ-ALLOC-01:** authoritative entry created in `KNOWN_LIMITATIONS.md`
  (12B) — `nexa profile heap` → `E0847`, deferred, runtime-profiler owner.
  Status invented: none (remains deferred/OPEN-family).
- **ADR-0035 ×2:** full filenames mandatory in citations (PD-8); no
  renumbering.
- **11E/11F counts:** no logs in repo; 11E exact final total =
  unrecoverable gap; 11F +27/+5 delta stands as recorded (PD-8).
