# Phase 12H Report — Release Readiness Matrix, Final Release Decision and Phase 12 Closure

> **Document status:** Phase 12H execution record (2026-12-26), built
> incrementally — one section per step commit (Hard Gate rule 7).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.7 (12H scope), §6
> (unverifiable here), §7 (release-readiness decision criteria) — normative.
> **Brief:** Phase 12H session brief (Master Prompt Phase 12 Workstreams
> 10–12 + acceptance criteria), including the release-owner **PD-3 sign-off
> (2026-12-26)** executed in this session.
> **Decisions:** `docs/release/PHASE_12_DECISIONS.md` — PD-1 … PD-14, with the
> **PD-3 addendum (12H)** recorded in this session's first commit.
> **Phase 12 overall status after this phase:** assigned in §1 and in the
> closure report `reports/PHASE_12_REPORT.md`.
> **12H primary status:** assigned in §1 at completion.

## 1. Status

**Phase 12H is in progress** as this report is built section-by-section; this
section is finalised at the closing commit. The final verdict is recorded in
`reports/PHASE_12_REPORT.md` §2 and in the Phase 12 closure summary here.

## 2. Preconditions: checkout drift, toolchains, baselines

### 2.1 Checkout drift (found and recovered safely)

The session opened on branch `arena/7debe82d-nexa` with `HEAD` at the base
commit `15229c3` and the entire 12B–12G work present only as **uncommitted
working-tree modifications and untracked files** — the branch pointer had
regressed to the base. Recovery, without force-push, rewrite, or any history
change:

1. `git fetch origin` → the remote branch existed and its tip was `217d9e9`
   (the 12G final head, matching the brief's recorded 12G history).
2. Content identity was verified **before** touching anything:
   `git add -A && git diff --cached origin/arena/7debe82d-nexa` → **0 lines of
   difference** — the working tree was byte-identical to the remote tip.
3. `git reset -q && git reset --hard origin/arena/7debe82d-nexa` → branch
   restored to `217d9e9`; `git status` clean; nothing was lost and no file on
   disk changed (content was already identical).

No unrelated dirty files existed (the tree was clean after alignment). Remote
reachable; plain `git push` used for all 12H commits.

### 2.2 Toolchains (plan §0 recipe)

Both toolchains re-provisioned from PyPI wheels this session (the sandbox
`/tmp` is not persisted across sessions): 1.97.0
(`rustc 1.97.0 (2d8144b78 2026-07-07)`, cargo 1.97.0, rustfmt 1.9.0-stable) and
1.100.1 with `RUSTFLAGS` **and** `RUSTDOCFLAGS` linker overrides per the 12B
recipe (`rustc 1.100.1 (20ddd0171 2026-11-25)`, includes rustdoc).

### 2.3 Baselines re-verified at the 12G head, before any 12H change

| Command | Expected (12G report §12.1) | Observed | Verdict |
|---|---|---|---|
| 1.97.0 `cargo test --offline --locked --lib --tests -j 4` | 1,248 passed / 0 failed / 128 targets | **1,248 / 0 / 128** | exact match |
| 1.100.1 `cargo test --workspace --offline --locked -j 2` (incl. doctests; `RUSTFLAGS`+`RUSTDOCFLAGS` override) | 1,318 passed / 0 failed / 164 targets | **1,318 / 0 / 164** | exact match |
| `python3 -m unittest discover -s benchmarks/tests` | 20 | **Ran 20 — OK** | match |
| `python3 -m unittest tools.security.test_nesting_depth_probe` | 9 | **9 — OK** | match |
| `python3 -m unittest tools.security.test_unsafe_inventory` | 17 | **17 — OK** | match |
| `python3 -m unittest tools.verify.test_sanitizer_evidence` | 9 | **9 — OK** | match |
| `python3 -m unittest tools.release.test_platform_matrix` | 18 | **18 — OK** | match |
| `python3 -m unittest tools.release.test_ui_inventory_check` | 11 | **11 — OK** | match |
| `python3 -m unittest tools.release.test_text_shape_probe` | 11 | **11 — OK** | match |
| `python3 .github/scripts/test_check_workflow_pinning.py` | 9 | **9 — OK** | match |

Disk: the 21 GB sandbox cannot hold two full builds; the 1.97.0 target dir
(8.9 GB) was removed after its count was recorded, then the 1.100.1 suite ran
green. No `.rs` file changes are part of this phase (docs and Python tooling
only), so the gate re-verified at the closing head stands on these runs.

## 3. PD-3 sign-off (precondition to the release decision)

**Executed as the first 12H act, as the session brief requires.** The release
owner signed the security-disposition standard; the signed record and its full
text live in `docs/release/PHASE_12_DECISIONS.md` — see the section
"PD-3 Addendum (Phase 12H, 2026-12-26): PD-3 signed" (verbatim standard,
consequences, authority line). The original `BLOCKED-PD-3` text is preserved,
annotated as superseded; the summary-table row and the section title were
annotated explicitly — no silent edit.

What this changes:

| Question | Before (12G §11) | After (12H) |
|---|---|---|
| Is plan §7.1 criterion 5 ("security register complete; every finding has owner and disposition") satisfiable? | Not by construction (`BLOCKED-PD-3`) | **Yes — decidable on evidence** (audit result in §Security review) |
| Is `BLOCKED-PD-3` still open? | Yes, carried | **No — closed by the owner's signature, 2026-12-26** |
| Does the signature auto-accept any Critical/High residual risk? | n/a | **No.** No Critical/High finding stands as "Accepted residual risk" in the current register, so no `Owner-approved PD-3-R<N>` line is required — and none is fabricated |

What it does not change: `BLOCKED-PD-9`, `BLOCKED-PD-11`, `12E-2` (still
blocked), `F-12D-04` (Medium, PD-14), `OQ-EDT-01` (OPEN), `OQ-TXT-03/04/05`
(OPEN). No release is declared by the sign-off itself; the release decision is
made on evidence in the closing sections of this report and in
`reports/PHASE_12_REPORT.md`.

*(Subsequent sections are appended in the order the steps are executed;
Hard Gate rule 7 — each step carries code/tests/docs plus its report section
in one commit.)*

## 4. WS10 — Documentation and onboarding verification (plan §5.7 item 2, R-12)

### 4.1 What was missing and what was created

`docs/guides/` contained only `GETTING_STARTED.md`. The W10 list in the
Master Prompt and plan §5.7 item 2 requires the set below; it now exists.
Every document carries a dated status header; every command block is either
**executed at the Phase 12H head** (marked inline) or explicitly
**illustrative** (Android steps 2–5; one install line; PATH install;
`cargo run -p nexa-server`).

| W10 requirement | Delivered at | Evidence / label |
|---|---|---|
| Installation guide | `docs/guides/INSTALLATION.md` | build steps executed (nexa binary built and run); PATH install marked illustrative |
| Quick start | `docs/guides/QUICK_START.md` | `nexa new → check → build → test` executed 2026-12-26 (observed output quoted); the three `nexa run` examples executed |
| Language tutorial | `docs/guides/LANGUAGE_TUTORIAL.md` | snippets taken from `examples/language/` and `valid_core.nx`; `errors.nx` executed (exit 0) |
| Compact/Pro comparison | `docs/guides/COMPACT_VS_PRO.md` | both hello files executed; normative ref `COMPACT_PRO_EQUIVALENCE.md` |
| Compiler architecture | `docs/architecture/COMPILER_ARCHITECTURE.md` (exists, Phase 01 baseline — retained; describes frozen design) | spot-checked; statements remain accurate (design doc, not behaviour claim) |
| Runtime documentation | `docs/runtime/RUNTIME_API.md`, `PROFILES.md`, `ASYNC_MODEL.md` (exist) | spot-checked; its limits section is current (pending futures unsupported) |
| Backend tutorial | `docs/guides/BACKEND_TUTORIAL.md` | `nexa build --emit c` executed (4,439-line C11 out); `nexa-server` sample documented with its non-executed commands marked as such |
| Android tutorial | `docs/guides/ANDROID_TUTORIAL.md` | generator step **executed** (`gen_android_app` → 21-file scaffold listed); cross-compile/APK/emulator marked CI-only; no device claim |
| Interop guide | `docs/guides/INTEROP_GUIDE.md` | `mathkit/run.sh --check` re-run at the 12H head: `ALL INTEROP CHECKS PASSED`; `c_caller/run.sh` re-run: `add=42, scale=6,-8, checksum=2282810` — identical to 12G |
| Package management | `docs/guides/PACKAGE_MANAGEMENT.md` | task-oriented; normative ref `docs/tooling/PACKAGE_MANAGER.md`; PD-13 (OQ-PKG-02 resolved) stated |
| Troubleshooting | `docs/guides/TROUBLESHOOTING.md` | fmt refusal **executed** (exit 1, untouched file); plugin `E0846` **executed**; `E0920` on no-main fixture **executed**; rest cited from 12D/12E/12F records |
| FAQ | `docs/guides/FAQ.md` | no executable claims; links verified by the docs link gate (273 md / 0 broken) |
| Migration/versioning guide | `docs/guides/MIGRATION.md` | aligns with `COMPATIBILITY_STRATEGY.md` §2; migrate CLI surface checked against `nexa --help` |
| Contribution guide | `CONTRIBUTING.md` (exists, retained) | — |
| Security policy | `SECURITY.md` (exists, retained) | — |

### 4.2 Examples: tested vs labelled illustrative (the W10 rule)

Executed 2026-12-26 at the 12H start commit (Rust 1.97.0 debug build;
commands quoted in the guides):

- `nexa new hello` → `check` → `build` → `test` → `run` — green; binary
  under `target/debug/x86_64-unknown-linux-gnu/hello`
- `nexa run examples/language/hello_compact.nx` / `hello_pro.nx` — both print `Nexa`
- `nexa run examples/native/01_hello.nx` — prints `Hello from native Nexa!`
- `examples/interop/mathkit/run.sh --check` — ALL INTEROP CHECKS PASSED
- `examples/interop/c_caller/run.sh` (`NEXA=…`) — `add=42`, `scale=6,-8`, `checksum=2282810`
- `nexa build … --emit c` — Backend-0 emission verified
- `nexa fmt` on a commented file — refusal, exit 1 (PD-10 behaviour)
- `nexa plugin list` (default features) — `E0846` fail-closed
- `nexa new` output tree + `nexa doctor` — all checks passed (gdb/perf absences reported as optional)
- `gen_android_app` example — 21-file Android scaffold generated and listed
- `nexa targets` / `nexa --help` — outputs quoted verbatim in the guides

Labelled illustrative (never executed here, marked in-document): PATH
install line in INSTALLATION.md; `cargo run -p nexa-server -- …` lines
(sample documented from source; tests run in CI); Android tutorial steps
2–5 (no SDK/NDK/KVM); `cargo run` commands that need a phone/emulator.

### 4.3 Documentation defects found and fixed in this step

| ID | Severity | Finding | Disposition |
|---|---|---|---|
| **12H-D-01** | Low (claim accuracy) | `docs/specification/PERFORMANCE_TARGETS.md` §2 marked `HW-DEV-LOW` as "matches current sandbox … **Yes**" — false under PD-12 (sandbox is `SB-2C4G`); the 12F/12G handoff H-2 | **Fixed** — row corrected; dated correction note added below the table; no other §2/§4 rows changed |
| **12H-D-02** | Info | README "Documentation map" omitted the new guides and said "ADR-0029" while the tree holds ADR-0046 | **Fixed** — map rewritten (guides, support-scope pointer, ADR range) |
| **12H-D-03** | Info | README quick-start pointed only at `GETTING_STARTED.md`; no installation guide existed | **Fixed** — quick start now points at QUICK_START/INSTALLATION; README Status paragraph intentionally deferred to the closing step (it must state the final verdict) |
| **12H-D-04** | Info | CHANGELOG had no record of the onboarding set | **Fixed** — `[Unreleased] Added` entry added (verdict-independent) |

### 4.4 Explicit non-claims

No guide claims physical-device Android, macOS, Windows, iOS, WASI
execution, a public registry, signed binaries, or cross-hardware
reproducibility. `docs/guides/ANDROID_TUTORIAL.md` and
`INSTALLATION.md` say "no publication" in terms. The Android compiler
target stays `planned`.

Docs gate re-run locally before this commit: **273 markdown files,
0 broken relative links** (the `ci.yml` link check logic, unmodified).
