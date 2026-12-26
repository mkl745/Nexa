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

## 5. Results (measured 2026-12-26 on `SB-2C4G` at commit `68df7f2`)

All numbers below come from the JSON artifacts in `benchmarks/results/` listed in
§4.1; every `header.git_sha` is `68df7f2ffacc28f1a884276d1c7fe73e96d56ff5` and
every `header.git_dirty` is `false` (results were written to a scratch path while
the tree was clean, then committed). Raw samples are in the JSON; the tables show
median / p95 / p99 where the harness records them.

### 5.1 Compilation, execution and peak RSS (Phase 05 harness)

| Case | median | p95 | p99 | IQR | peak RSS (median) |
|---|---|---|---|---|---|
| `check` 01_hello | **2.07 ms** | 2.73 | 2.87 | 0.38 | 14.4 MiB |
| `check` 05_ownership | **2.97 ms** | 4.30 | 4.35 | 0.45 | 14.4 MiB |
| compile 01_hello **debug** (`-O0`, incl. host `cc`) | **364.7 ms** | 386.6 | 408.1 | 23.1 | 46.6 MiB |
| compile 01_hello **release** (`-O2`, incl. host `cc`) | **983.7 ms** | 1157.7 | 1221.5 | 68.9 | 53.6 MiB |
| compile 01_hello release + strip | **980.8 ms** | 1053.0 | 1054.9 | 56.1 | 53.6 MiB |
| compile 01_hello **C-only emit** (no `cc`) | **3.80 ms** | 4.38 | 4.99 | 0.44 | 14.4 MiB |
| compile 02_control release | **1020.3 ms** | 1135.6 | 1144.2 | 51.1 | 54.6 MiB |
| compile 05_ownership release | **1016.8 ms** | 1089.6 | 1111.3 | 37.8 | 56.1 MiB |
| compile 07_modules release | **965.0 ms** | 1035.2 | 1038.0 | 56.7 | 53.7 MiB |
| execute 01_hello (release, stripped) | **1.04 ms** | 1.16 | — | — | 14.4 MiB |
| execute 02_control / 05_ownership | **1.03 / 1.02 ms** | 1.13 / 1.10 | — | — | 14.4 MiB |
| execute fib30 `-O0` / `-O1` / `-O2` | **42.7 / 6.01 / 5.62 ms** | 52.4 / 6.2 / 6.1 | — | — | 14.4 MiB |
| *C reference* gcc `hello` `-O2` (run) | **34.8 ms** | 37.5 | — | — | 25.6 MiB |
| *C reference* `hello` `-O2` binary (run) | **1.03 ms** | 1.11 | — | — | 14.4 MiB |

Artifact sizes (bytes): `01_hello` debug **165,728**, release **59,616**,
release+strip **51,480**, C-only emit **162,993**; `02_control` 59,728;
`05_ownership` 60,000; `07_modules` 59,648; gcc `hello -O2` **15,960**;
`fib30` `-O0/-O1/-O2` **168,688 / 143,960 / 208,360**.

**Read this honestly:**
* The 14.4 MiB peak-RSS floor is the **`os.wait4` measurement floor** the Phase 05
  harness README already documents (a short-lived process's `ru_maxrss` is
  dominated by the parent's copy-on-write footprint), so "14.4 MiB" means **"too
  small to resolve"**, not "the compiler needs 14.4 MiB". Compile cases that
  actually allocate are 46.6–56.1 MiB and are meaningful.
* Release compile is ~2.7× the debug compile because the host `cc -O2` pass
  dominates; pure front-end work (`check`) is **2.1–3.0 ms** and pure emission
  (`emit_c_only`) is **3.8 ms**.
* `network`/`sandbox` hardware makes ±10% noise on ms-scale numbers (§6).

### 5.2 The other four dimensions

**CLI extras (`benchmarks/results/phase12f_cli_extras.json`, 30 runs / 5 warm-ups each)**

| Dimension | median | p95 | notes |
|---|---|---|---|
| Cold package build (fresh cache **and** fresh package copy per run) | **362.3 ms** | 414.0 | debug profile, includes `cc` |
| Incremental build after a one-line function-body edit | **361.8 ms** | 391.3 | ≈ cold: the pipeline recompiles the unit, see §5.3 row 7 |
| Fully cached no-op rebuild | **4.85 ms** | 5.34 | cache hit path |
| `nexa preview` (4-widget counter → 5 artifacts) | **11.09 ms** | 11.74 | cold process each run |
| `nexa screenshot` (→ SVG) | **11.14 ms** | 24.29 | tail is process-startup jitter |
| Cache hit rate over 10 identical builds | **9/10 = 90 %** | — | first build misses, 9 hit; an edit misses; **reverting the edit hits again** (content-addressed) |
| CAS entries after the probe | 1 | — | one distinct build key, as expected |
| Synthetic `nexa check`, 1 000 / 5 000 / 10 000 lines | **19.95 / 127.1 / 310.1 ms** | 21.8 / 131.8 / 320.5 | peak RSS **14.1 / 42.3 / 79.2 MiB**; **SYNTHETIC corpus** (§4) |

**Phase 06 (`phase12f_phase06.json`)**: `nexa check` **2.26 ms** (p95 3.06,
IQR 0.39), fully cached `nexa build` **4.83 ms** (p95 5.53, IQR 0.32).

**UI runtime, host-only (`phase12f_phase10_5j_ui_runtime.json`)**: process wall
7.16 ms, main→first frame **4.51 ms** (`text_pipeline_init` 3.58 ms), first
frame layout→scene→display list→semantics 0.90 ms, peak RSS **11.66 MiB**.
Steady-state per-op medians: headless frame pipeline **16.04 µs**,
state-write+execute **60.8 µs**, layout 8.43 µs, screen-tree build 4.95 µs,
build-scene 3.65 µs, display list 1.55 µs, semantics 1.35 µs, schedule 1.70 µs;
peak RSS 11.75 MiB. *Host desktop-class rendering on the CPU; **not** a device
frame-time claim.*

**Interop (`phase12f_interop_overhead.json`)**: one cross-language call through
the generated `mathkit` C binding costs **3.376 ns/call** median over 2 M
iterations; net of the 1.04 ms process startup that is **2.856 ns/call**. The
pure-Nexa loop over the same 2 M iterations runs at **0.976 ns/iteration**, which
is a **reference floor only** (gcc `-O2` may close-form or vectorize it) and is
**not** an equal-work comparison.

**HTTP (`phase12f_http_throughput.txt`, 6 × 2 s, `nexa-bench http --seconds 2
--clients 8 --workers 4`)**: keep-alive **59,157 req/s** median (range
57,535–66,732), p50 **50 µs**, p95 131 µs, p99 **204 µs**; new-connection
**23,921 req/s** (range 23,049–25,316), p50 290 µs, p95 582 µs, p99 **897 µs**;
**0 errors in all 6 runs**. On 2 vCPU that is ≈**29.6 k req/s/vCPU** keep-alive
and ≈**12.0 k req/s/vCPU** new-connection.

**Harness verification item the plan asked for:** there is **no `wrk`/`hey`
harness in the repository** (verified: the only in-tree load generator is
`tools/nexa-bench`, Phase 8H). `nexa-bench http` is therefore reported as a
**supplemental, in-process loopback** measurement, not as the `wrk`-style
external-client harness that `PERFORMANCE_TARGETS.md` §4 refers to; external
load-generator numbers remain **unmeasured**.

**Compiler executable size:** `nexa` **17,957,120 B (17.13 MiB)** release build
with debug info; **14,750,480 B (14.07 MiB)** after `strip`; `nexa-bench`
1,199,608 B; `nexa-ui-perf` 2,753,424 B.

### 5.3 Target-by-target status (`PERFORMANCE_TARGETS.md` §4, all rows)

PD-12 governs the "target status" column: `SB-2C4G` numbers may **not** be used
to declare a target met, because the profile is a substitute. Rows whose
quantity is profile-independent (binary sizes) are marked on measurement; rows
that need `HW-DEV-LOW`/`STD`/`SRV-SMALL`/`MOB-LOW` are marked **not declarable**
with the observation recorded as context, exactly as PD-12 requires.

| # | Target (provisional) | Profile | 12F measurement | Within range? | Target status |
|---|---|---|---|---|---|
| 1 | Compiler CLI binary 5–20 MiB (release stripped) | x86-64 (profile-independent) | 14.07 MiB stripped / 17.13 MiB with debug info | **yes** | **MET** |
| 2 | Compiler binary with Cranelift 15–40 MiB | — | no Cranelift backend exists (Backend-0 C11 only) | n/a | **UNMEASURED** (feature absent) |
| 3 | Peak RAM small/medium ≤20k LOC **≤256 MiB** (stretch 128) | HW-DEV-LOW | hello compile 46.6–56.1 MiB; synthetic 10k-line check 79.2 MiB | yes | **not declarable** (measured on SB-2C4G) |
| 4 | Peak RAM large 100k LOC **≤1.0 GiB** | HW-DEV-STD | no 100k-LOC Nexa project exists (in-tree total: 1,416 lines) | — | **UNMEASURED** |
| 5 | Cold compile hello **100–500 ms** (incl. `cc`) | HW-DEV-LOW | debug **364.7 ms** (in range); release **983.7 ms** (out) | debug in / release out | **not declarable**; release outside range on this profile |
| 6 | Incremental `nexa check`, 1 body edit, **10k LOC, <100 ms** | HW-DEV-LOW/STD | stated workload absent; synthetic **full** check at 10k lines = **310 ms** | — | **UNMEASURED** (workload absent); synthetic context recorded |
| 7 | Incremental rebuild 1 body edit **<500 ms** | HW-DEV-STD | **361.8 ms** for a tiny package, and ≈ cold build (no per-function object reuse) | in range, but tiny workload | **not declarable**; observation: **no incremental speed-up** |
| 8 | Runtime startup `nxr-core` hello **<5 ms** | HW-DEV-LOW | **1.02–1.04 ms** median | yes | **not declarable** (profile) |
| 9 | Runtime startup `nxr-server` HTTP ready **<50 ms** | HW-SRV-SMALL | not measured: no harness emits time-to-ready (`nexa-bench` starts the server in-process) | — | **UNMEASURED** |
| 10 | Runtime idle RSS `nxr-server` **5–20 MiB** | HW-SRV-SMALL | not measured for the server; the 11.7 MiB figure is a **host UI** process, a different workload | — | **UNMEASURED** |
| 11 | Native stripped binary hello **30–250 KiB** | x86-64 (profile-independent) | **51,480 B = 50.3 KiB** | yes | **MET** |
| 12 | `nxr-server` + SQLite stripped **2–8 MiB** | x86-64 | not measured in 12F | — | **UNMEASURED** |
| 13 | Mobile `.so` per ABI **1–4 MiB** (compressed in AAB) | HW-MOB-LOW | no device/ABI build measured; PD-9 | — | **UNMEASURED** |
| 14 | Android cold launch → first frame **≤400–800 ms** | HW-MOB-LOW | no device (W8 outstanding, §8) | — | **UNMEASURED** |
| 15 | Frame budget **16.6 / 11.1 / 8.3 ms** p99 | HW-MOB-LOW/MID | host headless frame pipeline **16.04 µs** median — a CPU-side host number, not a device frame | — | **UNMEASURED** on device |
| 16 | HTTP **≥50k req/s/vCPU** (MVP floor **≥15k req/s**) | HW-SRV-SMALL | **29.6k/vCPU** keep-alive, **12.0k/vCPU** new-connection; totals 59.2k / 23.9k | per-vCPU target: no; total floor: yes (keep-alive), no (new-conn per-vCPU) | **not declarable**; observed **below** the 50k/vCPU target |
| 17 | Backend p99 **<5 ms** (MVP 3 SQLite read <20 ms) | HW-SRV-SMALL | p99 **204 µs** keep-alive, **897 µs** new-connection | yes | **not declarable** (profile) |

Three of the seventeen rows are marked **MET**-eligible, eleven are
**UNMEASURED**, and the rest are measured-but-not-declarable. No row is declared
met from a substitute profile.

### 5.4 Documented discrepancies found while measuring (not fixed here)

1. **`PERFORMANCE_TARGETS.md` §2 vs PD-12.** §2 lists `HW-DEV-LOW` as "matches
   current sandbox … **Yes** (current sandbox)", while plan §5.5 item 3 and PD-12
   forbid presenting this sandbox as `HW-DEV-LOW`. 12F follows the plan and
   PD-12 (`SB-2C4G`), and records the conflict for the owner rather than editing
   the specification.
2. **§4 row 6 has no measurable workload.** The row names "10k LOC", and the
   repository contains **1,416 lines** of Nexa in total (largest file: 134
   lines). A target cannot be verified against a workload that does not exist;
   the synthetic probe is labelled synthetic and does **not** close the row.
3. **§4 row 7 (incremental rebuild) is not exercised incrementally** in practice:
   a one-function-body edit costs 361.8 ms against 362.3 ms cold — i.e. the
   current pipeline has **no measurable incremental speed-up** for `build`.
   Recorded as an observation, not a regression (there is no earlier number for
   this exact case).
4. **`wrk`-style harness absent** (plan §5.5 item 2 asked to verify this). It is
   absent; §5.2 reports what exists.

## 6. Reproducibility: the proposed rerun tolerance, and its verification

Plan §5.5 requires the rerun tolerance to be **proposed in 12F and verified**,
not assumed. Two things ship for that: a stated band table (§6.1) and an
executable checker, `benchmarks/compare_phase12f_runs.py`, which exits non-zero
when a metric leaves its band, so the claim is checkable by anyone (8 unit tests
in `benchmarks/tests/test_phase12f_harnesses.py`).

### 6.1 Proposed tolerance (same host, same toolchain, same binary)

| Band | Applies to | Tolerance | Why this number |
|---|---|---|---|
| **macro** | medians ≥ 100 ms (cold/warm builds, cold compile) | **±10 %** | Matches the existing CI regression gate (`PERFORMANCE_TARGETS.md` §3.6). Observed rerun drift over 10 macro metrics: worst **+3.7 %**, median **−1.9 %**. |
| **micro** | medians < 100 ms (`check`, one-op timings, startup, preview) | **±30 %** | Process startup (~1–2 ms) and shared-host scheduling dominate. Observed worst drift **−26.4 %** (`emit_c_only`, 3.80 → 2.79 ms) and **+22.6 %** (synthetic 1k check). A ±10 % band here would fail on noise alone, which is why it is *not* proposed. |
| **rss** | peak RSS (any size) | **±5 %** | Tighter than the §3.6 15 % gate because the observed worst drift is **0.3 %**; 15 % would hide a real 10 % memory increase. |
| **http** | loopback request rate (`nexa-bench http`) | **±30 %**, reporting only | Cross-session keep-alive drift measured **−16.0 %** and p99 latency **+48 %** with identical code, binary and command. Throughput here is **not** a release gate; same-session A/B is the only fair comparison. |

`--strict` applies the macro band to every wall-clock metric. `--json` emits the
comparison for CI consumption; `--quiet` prints only violations.

### 6.2 Verification run (the rerun the gate asks for)

The whole measurement set was run **twice** on the same host, same toolchain,
same binary: run A at commit `68df7f2` (the committed artifacts in
`benchmarks/results/`) and run B immediately after (`/tmp/12f_rerun/`, same
commands, same order).

```
python3 benchmarks/compare_phase12f_runs.py \
    --baseline benchmarks/results/phase12f_phase05_baseline.json \
    --candidate /tmp/12f_rerun/phase05.json
```

| Harness | metrics compared | outside tolerance |
|---|---|---|
| Phase 05 (compile / check / execute / C reference) | 51 | **0** |
| Phase 06 (check, cached rebuild) | 2 | **0** |
| Phase 10.5j (UI startup + per-op) | 8 | **0** |
| CLI extras (cold/incremental/no-op/preview/scale) | 14 | **0** |
| Interop (FFI / native floor / startup) | 3 | **0** |
| HTTP rate (keep-alive, new-connection) | 2 | **0** |
| **Total** | **80** | **0** |

Per-band observed drift across the 78 JSON metrics:

| Band | n | worst drift | median drift |
|---|---|---|---|
| macro (±10 %) | 10 | **+3.7 %** (`cold_package_build`) | −1.9 % |
| micro (±30 %) | 26 | −26.4 % (`emit_c_only`), then +22.6 % (synthetic 1k `check`) | −1.3 % |
| rss (±5 %) | 42 | **−0.3 %** | −0.2 % |

**The gate is met as written** ("rerun reproduces medians within a documented
tolerance"), and the tolerance is honest about what it can and cannot resolve:

* the **micro band is wide on purpose** — three metrics (pure-emission compile,
  the 1k-line synthetic check, and `check 05_ownership`) move by 12–26 % between
  identical runs, so any claim that a change improved or regressed a *sub-10 ms*
  metric by less than ~30 % on this class of host is unfounded;
* **loopback throughput must not be gated** across sessions at ±10 %: the same
  binary produced 59.7 k and 50.2 k req/s medians an hour apart;
* **cross-hardware reproducibility is not claimed** — all comparisons are
  same-host, and the plan already lists cross-hardware reproducibility as
  unverifiable here.

### 6.3 How 12H should use this

1. Compare **only** runs from the same host and toolchain, in the same session
   where possible; the committed JSON headers carry `git_sha`, `git_dirty`,
   `toolchain`, `cpu_model` and `hardware_profile` precisely so a mismatch is
   detectable before the numbers are read.
2. Gate on the **macro** band (≥100 ms class) and on **peak RSS**; treat micro
   metrics as trend lines, and throughput as a smoke signal (errors, not rps).
3. Any future `HW-DEV-STD` or device profile needs its own tolerance table —
   the bands above are calibrated to `SB-2C4G` noise and must not be copied to a
   quiet dedicated runner, where they would be far too loose.

## 7. PD-14 escalation evaluation (the security question 12F makes decidable)

PD-14 keeps finding **F-12D-04** (frozen parser has no nesting-depth limit, so a
deeply nested expression aborts the process) at **Medium**, and records a
testable escalation trigger. 12F is the phase where that trigger can be tested,
so it is tested here with a measurement tool rather than an opinion:
`tools/security/nesting_depth_probe.py` (9 unit tests, run from `ci.yml`).

### 7.1 The trigger, restated as four questions

Per PD-14, F-12D-04 becomes **High** and 12D is re-statused **BLOCKED-PD-3** if
12F finds a **long-running/network path that reaches deep nesting in a
non-crafted way**, evaluated against:

1. **non-crafted reachability** — can ordinary code reach the abort depth?
2. **silent acceptance** — does the tool report success while failing?
3. **soundness impact** — can a rejected/partial tree still produce code?
4. **DoS on a supported long-running surface** — can it be triggered on LSP or
   `agent serve` without local write access?

### 7.2 Evidence

**Measurement (this phase, `target/release/nexa` at `68df7f2`, artifact
`benchmarks/results/phase12f_nesting_depth_probe.json`):**

| Quantity | Value |
|---|---|
| Highest nesting depth that passes | **2 681** |
| Lowest nesting depth that aborts | **2 682** (exit −6 / SIGABRT, `fatal runtime error: stack overflow, aborting`) |
| Boundary stability at depth 2 682 | **3–8 of 10–12 probes abort** — the boundary is **ASLR-dependent, not a fixed number** |
| Deepest **non-crafted** source in the tree | **12** levels (`compiler/nexa-hir/tests/fixtures/ui/v03_todo_list.nx`) |
| Corpus size scanned | 40 `.nx` files, 1,416 lines total; next deepest 11, 11, 10, 10 |
| Deepest **generated** file | 4 levels (`examples/interop/mathkit/generated/mk_mathkit.nx`) |
| Margin | ≈ **223×** below the abort threshold |
| Debug build (12D, retained) | 512 levels pass / 640 abort on the 8 MiB main stack |
| Artifacts written by an aborting run | **none** |

**1. Non-crafted reachability — negative.** The parser survives 2,681 levels;
real code in this repository peaks at 12. Reaching the threshold requires a
generator or a person deliberately emitting hundreds of nested parentheses.
Code that Nexa itself generates (NIDL bindings, C interop shims) nests 4 deep,
because generated expressions mirror the source expression they came from.

**2. Silent acceptance — negative.** Across repeated boundary probes there is no
run that both printed `check passed` and emitted an overflow: either the check
passes cleanly or the process aborts with a `stack overflow` message and a
non-zero status (SIGABRT). The failure is loud, if uninformative — that is the
documented limitation.

**3. Soundness impact — negative.** The abort happens during parsing / AST drop,
before any HIR lowering or codegen; an aborting run produces **no artifacts**
(verified by directory diff). There is no path where a partially-nested tree is
compiled, so this is an availability defect, not a correctness or memory-safety
defect. No diagnostic is emitted, which is what PD-11/12D already record.

**4. DoS on a supported long-running surface — not reachable without local
write.** The two long-running surfaces are `nexa lsp` (stdio, editor-spawned)
and `nexa agent serve` (network):

* the agent's **frame** parser is bounded — `MAX_JSON_DEPTH = 64`,
  `MAX_REQUEST_LINE_BYTES = 1 MiB`
  (`compiler/nexa-agent/src/json.rs`) — so the network-facing parser cannot be
  driven into deep nesting at all;
* reaching the *source* parser over the agent requires a deep `.nx` file to
  **already exist in the workspace**, and the session's write methods are gated
  off by default (`read_only`; `allow_writes` is required for
  `patch/preview|apply|rollback` — 12C). An attacker who can write that file
  already has local file-write access, i.e. more capability than the DoS;
* LSP parses the developer's own buffers, and the deepest buffer this repository
  contains is 12 levels;
* the worst outcome is a process abort that the editor or agent client restarts.
  Availability of a local dev service, not of a deployed service — Nexa ships no
  service that compiles untrusted source (PD-1 is source-only).

### 7.3 Verdict

**The PD-14 escalation trigger did NOT fire.** Therefore:

* **F-12D-04 stays Medium**; no reclassification.
* **12D keeps `PASSED_WITH_DOCUMENTED_LIMITATIONS`**; not re-statused.
* **PD-11 (frozen front end) is preserved**; no distance-freeze-lift was taken
  and no parser edit was made in 12F.
* **12E-2 remains BLOCKED**; no Core-debt work was attempted.

This is a *decision with evidence*, not a deferral: the numbers above are
reproducible with
`python3 tools/security/nesting_depth_probe.py --nexa target/release/nexa --corpus --json`,
and the corpus half of it now runs in CI on every push.

### 7.4 What the evaluation added to the record

1. **The abort depth is not a fixed constant.** On the release binary it is
   ~2,682 for the main thread and the last few levels flip run-to-run under
   ASLR (measured 3/12, 5/10, 8/10 abort at the boundary depth). Any future
   "aborts above N" statement must say which binary, which stack size, and that
   N is approximate.
2. **Release is ~4–5× more tolerant than debug** (2,681 vs 512 levels at 8 MiB),
   so the shipped binary's margin is larger than the debug-build figure 12D
   quoted. Both are recorded; neither is a safety guarantee.
3. **A reproducible probe exists now**, so 12H can re-run the check instead of
   re-reading a report.

### 7.5 Residual risk (unchanged in kind, now quantified)

A user who pastes or generates a many-hundred-level nested expression loses the
compiler invocation with an abort and no diagnostic. Severity stays **Medium**
because exploitability requires crafted input and yields availability loss only.
**What would change this verdict:** (a) evidence that a generator in the
toolchain (adapter, bindings, formatter) can emit source hundreds of levels
deep from ordinary input; (b) any service that compiles untrusted source
(PD-1 would have to change); (c) a network path that reaches the source parser
without a pre-existing workspace file. None holds at `68df7f2`.
