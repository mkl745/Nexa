# Phase 12G Report — Platform, UI/Mobile and Compatibility Verification

> **Document status:** Phase 12G execution record (2026-12-26), built
> incrementally — one section per step commit (Hard Gate rule 7).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.6 (12G scope), §5.7 (12H),
> §6 (unverifiable here), §7 (release criteria) — normative.
> **Decisions:** PD-6 (CI/release-machinery authorization, incl. Android
> dispatch as a 12G action), PD-9 (no device/macOS/Windows claims), PD-11
> (frozen front end), PD-12 (sandbox label), PD-14 (F-12D-04 stays Medium;
> trigger **not** fired in 12F).
> **Phase 12 overall status:** `INCOMPLETE` (12H not started; **no release
> candidate exists and none is declared here**).
> **12G primary status:** assigned in §1.

## 1. Status

**Phase 12G primary status: `PASSED_WITH_DOCUMENTED_LIMITATIONS`.**
**Phase 12 overall: `INCOMPLETE`.** No RC, no release decision, no publication.

What that means precisely:

1. Every 12G item that the plan makes decidable here **is** decided with
   evidence: the platform matrix matches `nexa targets` and
   `nexa adapter list` row-for-row and is now machine-checked; every row that
   claims `verified` carries a **CI run id**; the Android emulator matrix ran at
   the 12G head with all six jobs green and its APK artifact located; the UI
   limitation inventory exists and is checked against
   `KNOWN_LIMITATIONS.md`; the text/i18n desktop behaviour is verified for what
   the vendored shaper actually does.
2. What cannot be decided here stays **unverified and unclaimed**: physical
   Android devices, TalkBack, on-device RTL/CJK, macOS, Windows, iOS, and
   emulator *execution* inside this sandbox (no KVM). Those are plan §6
   UNVERIFIABLE-HERE and PD-9 forbids substituting anything for them.
3. **Two rows are `verified`** — `x86_64-unknown-linux-gnu` (compiler target)
   and the `c-abi` adapter — and each is backed by a CI run id **and** a local
   re-run. Nothing else was promoted, and two rows that are easy to
   mis-promote are explicitly held down: `aarch64-linux-android` (the compiler
   target stays `planned` even though the Android *runtime/UI* path is green on
   emulators) and `python-embedded` (manifest valid, no execution evidence).
4. The **12H precondition is not met**: PD-3 is still BLOCKED, so the Phase 12
   acceptance criterion "security findings have owners and dispositions" is not
   satisfiable as an owner-signed record (§11). 12G assesses this and hands it
   off; it does not resolve it.

## 2. Scope: what 12G is per the plan, and what the brief expected

Plan §5.6 is normative and defines **12G as "Platform, UI/mobile and
compatibility verification"** (Master W5, W10 Android/interop parts, Phase 11
§18), i.e. five items:

1. platform matrix from `nexa targets`, each row citing a run id or staying
   labelled as-is;
2. Android: re-run the `android-9g.yml` emulator matrix at the 12G head and
   verify the APK artifact;
3. interop: the `ci.yml` Interop job, `examples/interop/c_caller/run.sh`, and
   adapter tiers from `nexa adapter list`;
4. the UI capability inventory (W5 "document unsupported platform APIs and UI
   behavior") with owners and the preview-only restriction;
5. text/i18n: verify only what the vendored shaper path actually does, on
   desktop, with `OQ-TXT-03/04/05` staying open.

The session brief described 12G as *"Documentation, Release Gates, Reproducible
Builds & Hand-off to 12H"* (WS9/WS10/WS11). **That is plan §5.7 — 12H.** The
brief itself says to read the plan on disk and not to substitute or invent, so
12G follows §5.6 and records the mapping rather than executing 12H's work early:

| Brief's expected 12G content | Plan location | Executed in |
|---|---|---|
| Reproducible builds / release artifacts (checksums, SBOM, provenance) | §5.7 item 4 + existing Release Gates jobs (12C) | **12H** — *not* done here; see §11.2 |
| Documentation and onboarding (WS10) | §5.7 item 2 | **12H** — *not* done here |
| GitHub Actions release-gate finalization (WS11) | §5.7 + 12C delivery | **12H** for finalization; 12G supplies run ids (§8) |
| Platform/UI/mobile/compat verification (W5/W10) | §5.6 items 1–5 | **12G (this report)** |
| Hand-off to 12H | §11 | **12G (this report)** |

This is the same reconciliation pattern 12B–12F used: the plan wins, and the
difference is stated rather than silently absorbed. **No 12H work was done in
12G**; §11.2 names exactly which items a reader might expect here and where they
belong.

Constraints honoured: frozen `nexa-parser`/`nexa-sema`/`nexa-hir` untouched; no
OQ resolved; no new crates.io dependency; no test weakened or deleted; no
release declaration, no comparative claim (nothing here compares Nexa to
Flutter/Kotlin — the `flutter` adapter row is a *design-only manifest*, not a
comparison); PD-9 limits preserved.

## 3. Baseline verification and drift recovery

### 3.1 Checkout drift (recovered safely)

The session started on a **stale checkout**: `HEAD = 15229c3` (the Phase 12
base) with 20 modified and 26 untracked files — i.e. the 12B–12F content
present as *uncommitted* files while the remote already had it committed.

Recovery, without force-push and without discarding anything:

1. backed up the local delta (`git diff` → `/tmp/12g_local.patch`, 1,609 lines;
   untracked list → `/tmp/12g_untracked.tgz`, 32 files);
2. `git fetch origin arena/7debe82d-nexa` → `0180b75`;
3. `git reset --hard origin/arena/7debe82d-nexa` → **HEAD `0180b75`, tree
   clean, 0 dirty entries**;
4. verified the 12F report and artifacts are present in the commit (not just in
   the working tree).

No history was rewritten; the remote branch was already correct.

### 3.2 Toolchains (plan §0 recipe)

| Toolchain | Provisioning | Verified |
|---|---|---|
| Rust 1.97.0 (primary, MSRV) | `arena-rust-toolchain[all]==1.97.0` PyPI wheels, parts concatenated + zstd-extracted to `/tmp/arena-rust-installed/prefix` | `rustc 1.97.0 (2d8144b78 2026-07-07)`, `cargo 1.97.0`, `rustfmt 1.9.0-stable`, `clippy 0.1.97` |
| Rust 1.100.1 (CI parity + doctests) | `rustc-bin`/`-driver`/`-llvm` 1.100.1 wheels via `pip install --target /tmp/rust100` | `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1`, `rustdoc 1.100.1` |
| Linker override (1.100.1 only) | `RUSTFLAGS` **and** `RUSTDOCFLAGS` = `-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd` | doctests link; the 12B recipe's `RUSTDOCFLAGS` requirement is what makes them pass |

### 3.3 Test baselines vs the 12F report

| Suite | 12F report (12E + 12F) | 12G re-measurement | Delta |
|---|---|---|---|
| `cargo test --offline --locked --lib --tests` (1.97.0) | 1,248 passed / 0 failed / 128 targets | **1,248 / 0 / 128 test targets** | none |
| `cargo test --offline --locked --workspace` (1.100.1, incl. doctests) | 1,318 passed / 0 failed / 164 targets | **1,318 / 0 / 164 test targets** | none |

**Match — precondition satisfied.** Two notes that matter for anyone re-running
this:

* **A terminology defect in the 12F report is corrected here.** The 12F report
  wrote the third number as "ignored"; it is the count of *test targets*
  (`test result:` lines per binary), and the real `ignored` count is **0** in
  both suites. The numbers themselves were right; only the label was wrong.
  `reports/PHASE_12_12F_REPORT.md` now carries the corrected label plus a dated
  correction note, and §12 records this as a 12G audit finding with its
  disposition. The parse rule is mechanical: sum the `passed` / `failed` /
  `ignored` fields of every `test result:` line and count the lines for targets.
* **Environment limit hit and worked around:** the first 1.100.1 workspace run
  died at link time with `ld.bfd: final link failed: No space left on device`
  (a 7.6 GB target dir plus an 8.9 GB 1.97.0 target dir on a 21 GB disk; 12A hit
  the same ceiling). Clearing the download/extraction scratch space and
  `target/debug`, then running with `-j 2`, reproduced the baseline exactly. This
  is an environment limitation, **not** a test or code failure.

## 4. Method

* **Evidence first, prose second.** Claims in this report are produced by
  commands or CI runs; where a claim is mechanical it is also *checked*
  mechanically (`tools/release/platform_matrix.py`, §5), so it cannot rot
  silently.
* **No promotion without CI.** The matrix checker refuses a `verified` row
  unless it has a CI entry with a run id and `observed_status: success` — a
  local measurement, however green, can never verify a row.
* **Run ids or "unobserved".** Every CI claim in §8 carries the run id, the head
  SHA and the job name, read from the GitHub API; anything not observed is
  labelled `unobserved` rather than inferred. Where a plan item asks for "a run
  id at the RC head" and no RC head exists, the report says so and cites the
  head that actually ran (§3.1, §8).
* **Device claims stay unmade.** Emulator ≠ device, and this report never
  converts one into the other (§7.3, §10).
