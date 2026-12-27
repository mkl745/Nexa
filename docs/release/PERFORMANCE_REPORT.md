# Performance Report — Phase 12 (finalized for the release decision)

> **Document status:** Created for Phase 12H (2026-12-26) from the Phase
> 12F measurement record (`reports/PHASE_12_12F_REPORT.md`, measured
> 2026-12-26 at `68df7f2` on profile **`SB-2C4G`** — 2 vCPU, ~3.9 GiB RAM,
> no KVM) and updated with the Phase 12H corrections below. Phase 12C/12G
> added CI gates but no new local numbers. **No number in this document is
> a device, `HW-DEV-STD`, `HW-DEV-LOW` or cross-hardware claim** (PD-9,
> PD-12; Master W8/W12).
> **Raw data:** `benchmarks/results/phase12f_*.json|txt` (headers carry
> `git_sha`, `git_dirty`, `toolchain`, `cpu_model`, `hardware_profile`);
> reproduction commands in `reports/PHASE_12_12F_REPORT.md` §4.1.
> **Tolerance:** same-host rerun verified — 80/80 compared metrics within
> the proposed bands (macro ±10 %, micro ±30 %, RSS ±5 %, HTTP ±30 %
> reporting-only); checker `benchmarks/compare_phase12f_runs.py`.

## 1. Contract §12 header (environment of record)

| Field | Value |
|---|---|
| Hardware profile | `SB-2C4G` substitute profile (PD-12) — **never** `HW-DEV-LOW`/`HW-DEV-STD`/`HW-MOB-LOW` |
| Host | 2 vCPU, 3.9 GiB RAM, ~20 GiB root fs, no KVM, shared/noisy (±10 % on ms-scale) |
| OS | Linux 6.1.158+ x86-64 (Debian 12) |
| Toolchains | Rust 1.97.0 / 1.100.1 (CI parity); gcc 12.2.0 |
| Build profile | `--release --locked --offline` (CI-equivalent); debug for compile cases as noted |
| Method | ≥5 warm-up + ≥30 measured iterations where the harness applies; median/p95/p99/IQR; peak RSS via `os.wait4` |
| Workloads | `benchmarks/phases/…` harnesses (Phase 05 baseline, Phase 06, Phase 10.5j UI), i18n fixtures (12G), synthetic 1k/5k/10k-line `check` probe (labelled synthetic) |
| Raw results | `benchmarks/results/phase12f_*.json`, `benchmarks/results/phase12f_http_throughput.txt` |
| Baseline | Phase 05/06 harness originals; 12F re-measured at `68df7f2`; Phase 12H re-verified tool tests only (no `.rs` change) |
| Limitations | No device, no `HW-DEV-STD`, no cross-hardware run; HTTP is in-process loopback; synthetic scale-probe is not a real project; 12F §4 method details are normative for what counts |

## 2. Results (measured, `SB-2C4G`, 2026-12-26)

### 2.1 Compile / execute / RSS (Phase 05 harness)

| Case | median | p95 | peak RSS (median) |
|---|---|---|---|
| `check` 01_hello | **2.07 ms** | 2.73 | 14.4 MiB † |
| `check` 05_ownership | **2.97 ms** | 4.30 | 14.4 MiB † |
| compile 01_hello debug (incl. host `cc`) | **364.7 ms** | 386.6 | 46.6 MiB |
| compile 01_hello release (incl. host `cc`) | **983.7 ms** | 1157.7 | 53.6 MiB |
| C-only emit (no `cc`) | **3.80 ms** | 4.38 | 14.4 MiB † |
| execute 01_hello (release, stripped) | **1.04 ms** | 1.16 | 14.4 MiB † |
| fib30 `-O0` / `-O1` / `-O2` | **42.7 / 6.01 / 5.62 ms** | — | 14.4 MiB † |
| Synthetic `nexa check` 1k / 5k / 10k lines | **~20 / ~127 / ~310 ms** | — | 14.1 / 42.3 / 79.2 MiB |

† The 14.4 MiB figure is the `os.wait4` floor of the harness (short-lived
processes), not a compiler requirement — see 12F §5.1 honest-read note.

### 2.2 CLI extras / UI runtime / interop / HTTP

| Dimension | median | notes |
|---|---|---|
| Cold package build (debug, incl. `cc`) | **362.3 ms** | fresh cache + fresh copy per run |
| Incremental build after one-body edit | **361.8 ms** | ≈ cold — **no incremental speed-up** observed (§4.2, H-4) |
| Fully cached no-op rebuild | **4.85 ms** | cache-hit path |
| `nexa preview` (4-widget counter) | **11.09 ms** | cold process per run |
| Cache hit rate over 10 identical builds | **90 %** | reverting an edit hits again (content-addressed) |
| UI runtime host-only: to first frame | **4.51 ms** | `text_pipeline_init` 3.58 ms; host CPU, **not** a device frame claim |
| UI steady-state frame pipeline | **16.04 µs** | per-op medians in 12F §5.2 |
| Interop overhead (mathkit binding) | **3.376 ns/call** | 2M iterations; native floor ref 0.976 ns (not equal-work) |
| HTTP keep-alive (loopback) | **59,157 req/s** | p99 204 µs; 0 errors (6×2 s); ≈29.6k req/s/vCPU |
| HTTP new-connection (loopback) | **23,921 req/s** | p99 897 µs; ≈12.0k req/s/vCPU |

### 2.3 Compiler binary size

`nexa` **17,957,120 B** (17.13 MiB) release with debug info;
**14,750,480 B** (14.07 MiB) after strip; `nexa-bench` 1,199,608 B;
`nexa-ui-perf` 2,753,424 B. Per-`hello` native binaries: debug 165,728 B,
release 59,616 B, stripped 51,480 B (native stripped target **met**, §3).

## 3. Target-by-target status (`PERFORMANCE_TARGETS.md` §4, all 17 rows)

PD-12 governs: `SB-2C4G` numbers may not declare a target **met** unless
profile-independent. Rows whose quantity is profile-independent are marked
on measurement; rows needing `HW-DEV-LOW`/`STD`/`SRV-SMALL`/`MOB-LOW` are
**not declarable**; rows with no measurement or no workload are
**UNMEASURED**.

| # | Target (provisional) | Profile | Within range? | Target status |
|---|---|---|---|---|
| 1 | Compiler CLI binary 5–20 MiB stripped | x86-64 (profile-independent) | 14.07 MiB | **MET** |
| 2 | Compiler binary w/ Cranelift 15–40 MiB | — | no Cranelift backend exists | **UNMEASURED** (feature absent) |
| 3 | Peak RAM small/medium project ≤256 MiB | HW-DEV-LOW | hello compiles 46.6–56.1 MiB; synthetic 10k-line check 79.2 MiB — within range | **not declarable** (substitute profile) |
| 4 | Peak RAM large 100k LOC ≤1.0 GiB | HW-DEV-STD | no 100k-LOC project exists (tree: 1,416 lines) | **UNMEASURED** |
| 5 | Cold compile hello 100–500 ms (incl. `cc`) | HW-DEV-LOW | debug **364.7 ms** in range; release 983.7 ms out | **not declarable**; release out of range on this profile |
| 6 | Incremental `nexa check` 1-body-edit 10k LOC <100 ms | HW-DEV-LOW/STD | **workload does not exist** (H-3); synthetic full check at 10k lines = 310 ms | **UNMEASURED** (workload absent) |
| 7 | Incremental rebuild 1 body edit <500 ms | HW-DEV-STD | 361.8 ms but ≈ cold; **no incremental speed-up** (H-4) | **not declarable**; observation recorded |
| 8 | Runtime startup `nxr-core` hello <5 ms | HW-DEV-LOW | 1.02–1.04 ms | **not declarable** (profile) |
| 9 | Runtime startup `nxr-server` HTTP ready <50 ms | HW-SRV-SMALL | no harness emits time-to-ready | **UNMEASURED** |
| 10 | Runtime idle RSS `nxr-server` 5–20 MiB | HW-SRV-SMALL | not measured for server workload | **UNMEASURED** |
| 11 | Native stripped binary hello 30–250 KiB | x86-64 (profile-independent) | 51,480 B = 50.3 KiB | **MET** |
| 12 | `nxr-server` + SQLite stripped 2–8 MiB | x86-64 | not measured | **UNMEASURED** |
| 13 | Mobile `.so` per ABI 1–4 MiB | HW-MOB-LOW | no device/ABI build (PD-9) | **UNMEASURED** |
| 14 | Android cold launch → first frame ≤400–800 ms | HW-MOB-LOW | no device (W8 outstanding) | **UNMEASURED** |
| 15 | Frame budget 16.6/11.1/8.3 ms p99 | HW-MOB-LOW/MID | host headless frame 16.04 µs — not a device number | **UNMEASURED on device** |
| 16 | HTTP ≥50k req/s/vCPU (MVP floor ≥15k total) | HW-SRV-SMALL | 29.6k/vCPU keep-alive (**below** 50k/vCPU target); totals 59.2k keep-alive / 23.9k new-conn (floor met only for keep-alive total) | **not declarable**; below target per vCPU |
| 17 | Backend p99 <5 ms | HW-SRV-SMALL | p99 204 µs keep-alive; 897 µs new-connection | **not declarable** (profile) |

**Two of seventeen rows MET (rows 1 and 11); nine UNMEASURED (rows 2, 4,
6, 9, 10, 12, 13, 14, 15); the remainder measured-but-not-declarable.** No row is declared met from a
substitute profile. There is **no `wrk`-style external load harness in the
repository** (verified); HTTP numbers are in-process loopback
(`nexa-bench`) — the external-harness row (H-5) stays open.

## 4. Reproducibility and the handoff items

### 4.1 Reproducibility status (feeds plan §7.1 criterion 8)

12F ran the full measurement set **twice** (run A committed at `68df7f2`;
run B identical commands after) and checked 80 metrics: **0 outside the
proposed tolerance** (macro worst +3.7 %, micro worst −26.4 % within the
deliberate ±30 % band, RSS worst −0.3 %). The committed JSON headers carry
`git_sha`/`git_dirty` so a mismatched rerun is detectable before numbers
are read. Cross-hardware reproducibility: **not claimed, not possible
here** (plan E16). Same-host, same-binary, same-session: **reproducible**.

### 4.2 H-2 / H-3 / H-4 / H-5 (the 12F handoffs)

- **H-2 — RESOLVED (12H).** `docs/specification/PERFORMANCE_TARGETS.md`
  §2 no longer marks `HW-DEV-LOW` as "matches current sandbox (Yes)";
  dated correction added; sandbox labelled `SB-2C4G` per PD-12.
- **H-3 — UNRESOLVED (carried).** The 10k-LOC incremental-check target row
  has no corresponding 10k-LOC Nexa workload (in-tree total: 1,416 lines;
  largest file 134 lines). A synthetic scale probe is recorded as context
  only and is **not** presented as closing the row. Next action: author a
  genuine 10k-LOC corpus or reword the row — owner decision (post-RC).
- **H-4 — UNRESOLVED (documented finding).** `nexa build` shows **no
  incremental speed-up** for a one-body edit (361.8 ms ≈ 362.3 ms cold).
  Not a regression with a prior baseline — an observed design gap
  (recompilation granularity). Next action: incremental object caching
  design (ADR-0010 scope) — post-RC.
- **H-5 — UNRESOLVED (documented limitation).** No external HTTP
  load-generator harness exists; `nexa-bench http` is the in-tree
  loopback tool and is labelled as such everywhere it is cited. Next
  action: vendor or script an external generator (wrk/hey-like) or reword
  the PERFORMANCE_TARGETS §4 HTTP row — owner decision (post-RC).
- **H-1 (carried via 12G) — A-12G-07:** documented, required change
  recorded; not re-opened here.

## 5. Performance claims the RC may make (and may not)

**May:**
- "Compiler binary ≈ 14 MiB stripped (met, profile-independent)."
- "Native hello binaries ≈ 50 KiB stripped (met, profile-independent)."
- "On the `SB-2C4G` sandbox profile, cold debug compile ≈ 365 ms and
  `nexa check` ≈ 2–3 ms (context, not a target)."
- "Benchmark data is reproducible same-host/same-binary within a documented
  rerun tolerance; raw artifacts and checker are committed."

**May not:** any `HW-DEV-STD`, `HW-DEV-LOW`, `HW-MOB-LOW` attainment claim;
any device frame/startup/battery claim; any cross-hardware reproducibility
claim; "Nexa is faster than X"; any number not in §2 above; closing of
H-3/H-4/H-5 by language instead of measurement.

## 6. Where the numbers live

`benchmarks/results/phase12f_{phase05_baseline,phase06,phase10_5j_ui_runtime,cli_extras,interop_overhead,nesting_depth_probe}.json`,
`benchmarks/results/phase12f_http_throughput.txt`,
`benchmarks/compare_phase12f_runs.py`,
`benchmarks/tests/test_phase12f_harnesses.py` (20 tests green in 12H),
`reports/PHASE_12_12F_REPORT.md` (method, §6 tolerance verification),
`docs/release/REPRODUCIBLE_BUILDS.md` (binary digests).
