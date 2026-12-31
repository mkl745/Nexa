# Performance & Resource Targets

> **Document Status:** Phase 01 provisional targets, with implementation status re-evaluated for Phase 10.5j (2026-12-19).
> **Historical status correction:** The original 2026-12-16 statement that no Nexa compiler, runtime, UI engine, or backend existed is obsolete. Nexa now has scoped compiler, backend, UI/runtime, and Android rendering implementations; their maturity and support boundaries remain partial and are recorded in the phase reports. Phase 09 and Phase 10.5j reports contain the available host-only UI measurements and Android CI correctness evidence. The target ranges in this document remain **provisional estimates**, not measured pass/fail thresholds, and the Phase 10.5j host results do not establish Android-device, Flutter, or Kotlin performance. No measurement in this document is fabricated.

---

## 1. Verified Host Baseline Probe (Not a Nexa Benchmark)

To anchor provisional budgets to real hardware rather than guesswork, the following single-run host probe was executed on 2026-12-16 inside the current sandbox:

| Probe Field | Value (Fact — Measured) |
|---|---|
| Host OS / Arch | Linux `6.1.158+` x86-64 (Debian 12) |
| CPU / Memory / Disk | 2 vCPU, 3.8 GiB RAM (0 B swap), 20 GiB free |
| `gcc --version` | GCC `12.2.0-14+deb12u1` |
| `gcc -O0 hello.c` (first run, cold cache) | Compile: `335.3 ms` \| Run: `1.50 ms` \| Binary: `15,960 B` (`14,480 B` stripped) |
| `gcc -O2 hello.c` (second run, warm cache) | Compile: `68.9 ms` \| Run: `1.31 ms` \| Binary: `15,960 B` (`14,480 B` stripped) |
| `python3` (`3.11.2`) trivial startup | `10.7 ms` |
| `node` (`v22.22.3`) trivial startup | `29.9 ms` |

*Caveat:* Single-run measurement without warm-up/repetition statistics; `-O0` was penalized by cold page cache relative to `-O2`. Formal benchmarks MUST follow Section 3 methodology.

---

## 2. Representative Hardware Profiles

All future Nexa measurements MUST record which hardware profile produced them:

| Profile ID | Description | CPU / RAM / Storage | Primary Workloads | Available in Sandbox? |
|---|---|---|---|---|
| **HW-DEV-LOW** | Constrained dev host / CI container | 2 vCPU x86-64, 4 GiB RAM, SSD | MVP 1–3 compilation, incremental check, server smoke tests | **No** — see note below (Phase 12H, 2026-12-26) |
| **HW-DEV-STD** | Modern developer laptop/workstation | 8+ cores x86-64 or ARM64, 16–32 GiB RAM, NVMe | Full compiler/LLVM builds, LSP latency, Studio preview | No (deferred to Phase 12 CI) |
| **HW-MOB-LOW** | Low-end Android device (critical emerging-market floor) | Octa-core Cortex-A55/A53-class (~2.0 GHz), **3–4 GiB RAM**, eMMC 5.1, 60 Hz display, Android 12–15 (API 31–35) | Cold app start, APK size, RSS, frame-time jank (16.6 ms budget), 16 KB page test | **No** (targets strictly provisional until physical/cloud device test) |
| **HW-MOB-MID** | Mid-range Android device | Cortex-A78/A715-class, 6–8 GiB RAM, UFS 3.1, 60/90/120 Hz, API 35–36 | Baseline 60/90 fps scrolling, Impeller/hybrid UI comparison | No |
| **HW-SRV-SMALL** | Typical small container / VPS | 1–2 vCPU, 512 MiB–2 GiB RAM, Linux x86-64 / ARM64 | `nxr-server` cold start, RSS idle/load, HTTP p50/p95/p99 | Partially (HW-DEV-LOW proxy) |

> **Phase 12H correction (2026-12-26) — `HW-DEV-LOW` row.** The previous
> revision of this table marked `HW-DEV-LOW` as "matches current sandbox …
> **Yes** (current sandbox)". That is false under PD-12
> (`docs/release/PHASE_12_DECISIONS.md`): the Arena sandbox (2 vCPU,
> ~3.9 GiB RAM, no KVM) is labelled **`SB-2C4G`** and is never reported as
> `HW-DEV-LOW`, `HW-DEV-STD` or `HW-MOB-LOW`. `HW-DEV-LOW` remains a valid
> *target* profile for provisional budgets; it simply does not exist in
> this environment. Phase 12F/12H measurements are recorded under the
> `SB-2C4G` label in `docs/release/PERFORMANCE_REPORT.md`; no performance
> target is declared met from substitute-profile numbers.

---

## 3. Benchmark Methodology

Phase 10.5j adds a scoped headless UI/runtime harness; it does not make
all target rows measurable or validate/revise the provisional ranges.
Every published measurement—new or historical—MUST state its scope and
obey the following methodology:

1. **Reproducible Harness:** Fixed Git commit SHA, compiler flags, backend (`c`/`cranelift`/`llvm`), OS/kernel, CPU governor, RAM, and disk type recorded in JSON artifact header.
2. **Warm-up & Trials:** Minimum **5 discarded warm-up runs** followed by **≥30 measured runs** (or ≥10s steady-state for throughput). Report **median, p95, p99, IQR, and min/max** — never cherry-picked single best runs.
3. **Cold vs. Warm Distinction:** Explicitly separate cold-cache (cleared build dir, fresh process) from warm-cache (incremental edit inside 1 function body, edit to public signature, no-op rebuild).
4. **Memory Measurement:** Measure **peak RSS** (`maxrss` via `getrusage` / `/usr/bin/time -v`), not just heap live bytes. For mobile, measure **PSS** (`dumpsys meminfo`) including native `.so` + ART heap.
5. **External Reference Comparisons:** When citing external tools (e.g., CGO 2024 query backend study: Cranelift 1.07s vs LLVM-cheap 1.63s vs LLVM-opt 11.36s [1](https://home.cit.tum.de/~engelke/pubs/2403-cgo.pdf)), label them explicitly as *published third-party reference figures*, never Nexa results.
6. **Regression Gate:** CI flags >10% median regression on compilation latency or >15% peak RSS regression (noise-filtered via Mann-Whitney U or repeated runs).

---

## 4. Provisional Target Ranges (Estimates — Unmeasured)

| Metric | Target Range (Provisional Estimate) | Hardware Profile | Rationale & Notes |
|---|---|---|---|
| **Compiler CLI binary size** (`nexac` + `nexa`, C backend only, release stripped) | **5–20 MiB** | Linux x86-64 | Comparable to small Rust/C++ tools without embedded LLVM; **note:** linking LLVM statically typically adds 50–150+ MiB unless dynamically linked or shipped as optional toolchain pack |
| **Compiler binary with Cranelift** | **15–40 MiB** | Linux x86-64 | Rust + Cranelift + Salsa (`nxr-*` libs separate) |
| **Peak RAM — small/medium project** (≤20k LOC, C/Cranelift backend) | **≤256 MiB** (stretch ≤128 MiB) | HW-DEV-LOW | Keeps compiler viable in 2–4 GiB CI containers and Termux/ARM dev environments |
| **Peak RAM — large project** (100k LOC, incremental check) | **≤1.0 GiB** (target ≤768 MiB) | HW-DEV-STD | Requires interned strings, arena/compact AST IDs, and dropping parsed syntax trees when lowered |
| **Cold compile (`hello`, end-to-end incl. host `gcc`)** | **100–500 ms** | HW-DEV-LOW | Dominated by host `gcc` invocation (~70–335 ms measured in baseline probe); pure `nexa check` (no codegen) target: **<50 ms** |
| **Incremental `nexa check` (1 fn body edit, 10k LOC)** | **<100 ms** (stretch <50 ms) | HW-DEV-LOW / STD | Achieved via Salsa query firewall invariant ([ADR-0010](../decisions/ADR-0010-query-based-incremental-compilation.md)); unlocks responsive LSP & agent loops |
| **Incremental rebuild (1 fn body edit, dev backend)** | **<500 ms** | HW-DEV-STD | Depends on per-function object caching / Cranelift (per Rust 2026 goal caveat [2](https://goals.rust-lang.org/2026/improve-cg_clif-performance.html)) |
| **Runtime startup (`nxr-core` CLI hello)** | **<5 ms** (median) | HW-DEV-LOW | Host C baseline ran in `1.3–1.5 ms`; leaves ~3 ms headroom for minimal runtime init (faster than Python `10.7 ms` / Node `29.9 ms`) |
| **Runtime startup (`nxr-server` HTTP ready)** | **<50 ms** (excl. DB migrations) | HW-SRV-SMALL | Competitive with Go/Rust/NativeAOT minimal APIs (<10–50 ms) |
| **Runtime idle RSS (`nxr-server` empty HTTP service)** | **5–20 MiB** | HW-SRV-SMALL | Zero tracing GC heap reserve or JS VM baseline |
| **Native stripped binary size (`hello`, `nxr-core`, dyn libc)** | **30–250 KiB** (C backend) | Linux x86-64 | Host C baseline is `14.5 KiB`; `nxr-core` panic/UTF-8/Vec adds modest overhead if LTO/gc-sections enabled |
| **Native stripped binary size (`nxr-server` + SQLite)** | **2–8 MiB** | Linux x86-64 | SQLite amalgamation alone adds ~1–1.5 MiB |
| **Mobile native `.so` size (`nxr-mobile` core, per ABI arm64-v8a)** | **1–4 MiB** compressed in AAB (3–10 MiB uncompressed) | HW-MOB-LOW | **Excludes** Kotlin shell + optional HarfBuzz/Skia (note: bundling full Skia adds ~5–15 MiB per ABI, reinforcing hybrid Android-native Canvas/View evaluation!) **Shaper cost now Measured, still excluded (2026-12-19, ADR-0028):** the vendored pure-Rust HarfBuzz port costs **+548 KiB** of `.text` in a size-optimized profile (`opt-level="z"`, fat LTO) and **+703 KiB** in a default release profile, measured x86-64 with font bytes excluded; arm64 per-ABI and compressed sizes are 9E-impl measurements. The budget row is unchanged — the shaper is a named addition on top of it, not a silent part of it. |
| **Android cold launch → first frame (sample screen)** | **≤400–800 ms** | HW-MOB-LOW | Provisional; requires ART Baseline Profile for Kotlin host shell + minimal native init |
| **UI frame budget (60 Hz / 90 Hz / 120 Hz)** | **≤16.6 ms / ≤11.1 ms / ≤8.3 ms** (p99 <1 missed frame per 600 frames on simple list scroll) | HW-MOB-LOW (60 Hz) / MID (90 Hz+) | Never run blocking I/O or FFI calls on UI thread; diff layout incrementally |
| **Backend HTTP JSON echo throughput (plaintext / small JSON)** | **≥50k req/s per vCPU** (target MVP 3 floor: ≥15k req/s, correctness first) | HW-SRV-SMALL | Provisional; real measurement deferred to Phase 8 `wrk`/load-test harness |
| **Backend p99 latency (in-memory route, moderate concurrency)** | **<5 ms** (MVP 3 SQLite read: **<20 ms** p99) | HW-SRV-SMALL | Bound by lock contention and SQLite WAL mode |

---

## 5. Sources Referenced

1. Engelke et al., *Compile-Time Analysis of Compiler Frameworks for Query Compilation* (CGO 2024) — <https://home.cit.tum.de/~engelke/pubs/2403-cgo.pdf>
2. Rust 2026 Goal: Improve `rustc_codegen_cranelift` — <https://goals.rust-lang.org/2026/improve-cg_clif-performance.html>
