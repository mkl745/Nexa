# Phase 12F Report — Performance and Low-Resource Measurement

> **Document status:** Phase 12F execution record (2026-12-26), built
> incrementally — one section per step commit (Hard Gate rule 5).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.5 (12F scope), §7.3 (gate
> classes), §10 (gate), §11 (handoff) — normative.
> **Contract:** `docs/specification/PERFORMANCE_TARGETS.md` §3 (methodology) and
> `docs/specification/NON_FUNCTIONAL_REQUIREMENTS.md`; Contract §12 header
> fields per plan §5.5 item 1.
> **Decisions:** PD-12 (sandbox profile is never `HW-DEV-STD`), PD-14 (F-12D-04
> severity + escalation trigger), PD-3/PD-9/PD-11 still blocked.
> **Phase 12 overall status:** `INCOMPLETE` (12G, 12H not started).
> **12F primary status:** assigned in §1.

## 1. Status

**Phase 12F primary status: `PASSED_WITH_DOCUMENTED_LIMITATIONS`.**
**Phase 12 overall: `INCOMPLETE`** — 12G, 12H have not started; **no release
candidate is declared**; **no performance target is claimed met without a
measurement** and **no comparative claim is made** (no Flutter/Kotlin number
exists anywhere in this report).

Why not simply "PASSED":

1. Every 12F gate that can be met here **is** met: all three plan-mandated
   harnesses re-ran with complete Contract §12 headers, the nine dimensions are
   measured or explicitly marked unmeasured, the hardware label is honest
   (`SB-2C4G`), and the rerun tolerance is now defined and verified (§6).
2. **`HW-MOB-LOW` is unavailable**, so the whole low-resource (W8) leg —
   device cold start, APK size on device, PSS, frame jank — is recorded as
   **outstanding** (§8). PD-9 unchanged: no device claim.
3. **`HW-DEV-STD` is unavailable.** Every number here is `SB-2C4G`, which PD-12
   forbids presenting as `HW-DEV-STD` or `HW-MOB-LOW`.
4. Several provisional targets are **not met** on the workloads that can be
   measured here, and one target's stated workload (10k-LOC project) **does not
   exist in the tree**. Each is recorded as not met / unmeasured rather than
   quietly dropped (§5.3).

## 2. Scope: what 12F is, and what the brief expected

Plan §5.5 is normative and defines 12F as **"Performance and low-resource
measurement"** (Master W7, W8):

> Re-run the existing harnesses on a recorded hardware profile … dimensions …
> hardware label … targets marked met / not met / unmeasured … low-resource
> (W8) … no comparisons.

The session brief described 12F as "Security audit + Performance audit +
Low-Resource Verification (Workstreams 6/7/8)". **Workstream 6 (security audit)
is not 12F's scope in the plan** — it is plan §5.3, delivered in **12D**
(`reports/PHASE_12_12D_REPORT.md`: unsafe inventory, boundary review, fuzz
harness, findings register, workflow security). Re-doing it here would duplicate
12D and would contradict the plan.

| Workstream | Plan location | Delivered in |
|---|---|---|
| WS6 Security audit | §5.3 | **12D** (unchanged; re-verified below) |
| WS7 Performance audit | §5.5 items 1–4, 6 | **12F (this report)** |
| WS8 Low-resource verification | §5.5 item 5 | **12F — outstanding (`HW-MOB-LOW` absent)** |

12F therefore does two things: it executes plan §5.5 verbatim, and it
**re-verifies** that the 12D security gates still hold at the 12F head (they are
the "security audit" the brief asked about) — §9.3. No new security audit was
invented, and no 12D finding was re-litigated.

Constraints honoured: no frozen `nexa-parser`/`nexa-sema`/`nexa-hir` edit; no
new external crates.io dependency; no OQ resolved; no existing test weakened or
deleted; no Android-emulator work (12G's flake); no RC claim.

## 3. Measured hardware and toolchain (Contract §12 header)

| Field | Value |
|---|---|
| Hardware profile label | **`SB-2C4G`** (sandbox: 2 vCPU, 3.85 GiB RAM, no KVM, shared host) — *not* `HW-DEV-STD`, *not* `HW-DEV-LOW`, *not* `HW-MOB-LOW` |
| CPU | Intel Xeon (Skylake-class server vCPU) @ 2.60 GHz, **2** logical CPUs |
| RAM | 4,131,278,848 B (3.85 GiB), no swap |
| OS / kernel | Linux `6.1.158+` x86-64 (Debian 12, glibc 2.36) |
| Rust toolchain | `rustc 1.97.0 (2d8144b78 2026-07-07)`; `cargo 1.97.0`; CI-parity checks also on `1.100.1` |
| C toolchain | `cc (Debian 12.2.0-14+deb12u1) 12.2.0` |
| Backend / profile | C11 backend (`-O0` debug / `-O2` release per case), runtime profile `core` (packages) and host UI for preview/UI cases |
| Target | `x86_64-unknown-linux-gnu` (only fresh-verified host target) |
| Commit under measurement | recorded in every JSON header (`git_sha`, `git_dirty`) |
| Repo state at measurement | clean tree; results written to a scratch path first, then committed (so `git_dirty=false` in the headers) |

## 4. Method (and what it deliberately does not do)

Per `PERFORMANCE_TARGETS.md` §3:

* **Warm-up / trials:** ≥5 discarded warm-up runs, ≥30 measured runs per case
  (throughput: six 2-second samples, matching the Phase 08 protocol).
* **Statistics:** min, median, p95, p99/IQR where the harness supplies them,
  **and every raw sample** kept in the JSON. No cherry-picked best run.
* **Cold vs warm distinction:** explicit. "Cold" = fresh build cache *and* fresh
  package copy per run; "incremental" = one function-body edit in an existing
  package; "no-op" = fully cached rebuild. Page cache cannot be dropped without
  root, so "cold" never means cold page cache — the Phase 05 harness already
  records this caveat and 12F keeps it.
* **Memory:** peak RSS via `os.wait4` (`ru_maxrss`), not heap live bytes.
* **Hostile-to-easy-conclusions choices:**
  * the synthetic scale probe (§5.3) is labelled **synthetic** everywhere,
    because the repository holds **1,416 lines** of Nexa in total and the plan's
    "10k LOC" workloads therefore have no in-tree representative;
  * the interop harness reports the pure-Nexa loop as a **reference floor**, not
    an equal-work baseline (`gcc` may inline or close-form it);
  * no measurement is turned into a target claim it does not support.

### 4.1 Harnesses used (commands are the reproduction recipe)

| Harness | Command |
|---|---|
| Phase 05 compile/execute baseline | `python3 benchmarks/run_phase05_baseline.py --warmup 5 --runs 30 --output benchmarks/results/phase12f_phase05_baseline.json` |
| Phase 06 CLI microbenchmarks (**gained a Contract §12 header in 12F**) | `python3 benchmarks/run_phase06_benchmarks.py --nexa target/release/nexa --warmups 5 --runs 30 --output benchmarks/results/phase12f_phase06.json` |
| Phase 10.5j headless UI/runtime | `python3 benchmarks/run_phase10_5j.py --repetitions 30 --warmup 5 --iterations 100 --skip-build --output benchmarks/results/phase12f_phase10_5j_ui_runtime.json` |
| **New:** CLI extras (preview, cold/incremental build, cache hits, synthetic scale) | `python3 benchmarks/run_phase12f_cli_extras.py --nexa target/release/nexa --output benchmarks/results/phase12f_cli_extras.json` |
| **New:** interop overhead | `python3 benchmarks/run_phase12f_interop.py --nexa target/release/nexa --iterations 2000000 --output benchmarks/results/phase12f_interop_overhead.json` |
| HTTP throughput (6 × 2 s, Phase 08 methodology) | `cargo build --release -p nexa-bench` then `./target/release/nexa-bench http --seconds 2 --clients 8 --workers 4` ×6 |
| Harness self-tests | `python3 -m unittest discover -s benchmarks/tests -v` (12 tests) |
| Output-contract test | `cargo test --offline --locked -p nexa-ui --test phase10_5j_perf_contract` |

Two harness gaps were found and closed in 12F rather than worked around:

1. `run_phase06_benchmarks.py` emitted **no header at all** — no commit, no
   toolchain, no hardware label — which fails the plan's "each benchmark JSON
   has a complete header" gate. It now emits one and can write to `--output`.
2. **Interop overhead and preview generation had no harness** — the plan lists
   both dimensions. Both now have dedicated runners (§5.2) with the same header
   and protocol.
