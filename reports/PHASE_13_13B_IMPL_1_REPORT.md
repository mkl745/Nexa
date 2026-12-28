# Phase 13B-impl-1 Report — Reactor Core + Unsafe Carve-Out

- **Date:** 2026-12-28
- **Branch:** `arena/7debe82d-nexa` (HEAD at session start: `a6f2767`)
- **PR:** #49 (open; merge = owner; never merged here)
- **Commission:** 13B-impl-1 (brief 2026-12-28). Plan-normative:
  `docs/architecture/PHASE_13_PLAN.md` §5.13B. Design-normative:
  `docs/architecture/PHASE_13_13B_DESIGN.md` + `reports/PHASE_13_13B_DESIGN_REPORT.md`
  (§"13B-impl-1"). ADR-0053 (Proposed → Accepted **for 13B-impl-1 scope
  only** this session).
- **Status:** see §15 (final status at report commit). **13B-impl-2 is NOT
  started.**

---

## 0. Pre-conditions

### 0.1 Drift recovery (incident #3, 2026-12-28)

At session start, HEAD was found at **`15229c3` (main)** with a dirty tree —
a recurrence of the external `.git` rollback class (incidents #1/#2 same
day). Recovery:

1. `git fetch origin arena/7debe82d-nexa` → `a6f2767` (as expected).
2. Backup of the dirty tree: `/tmp/nexa-13b1-backup/drift.patch`
   (347,891 B), `vs-origin.patch` (1,288,721 B), `vs-origin-files.txt`
   (89 entries), `worktree.tar` (21 MB). `/tmp` is volatile — not durable.
3. Content-equality verification: every path git reported as differing
   between worktree and origin was classified. The 89 paths in the
   vs-origin diff were all "deleted" entries = **arena-branch files left
   on disk as untracked leftovers** (not in HEAD=main); each was verified
   **byte-identical** to `origin/arena/7debe82d-nexa` via `cmp` against
   `git show`. **Zero CONTENT-DIFFERS.**
4. `git reset --hard origin/arena/7debe82d-nexa` → clean `a6f2767`.
   No force-push, no history rewrite; `recovery/13c-animations-096042d-drifted`
   untouched.

Note: after the reset, the tree is clean (`git status --short` = 0); the
untracked leftover files adopted the branch's tracked copies exactly.

### 0.2 Baselines

| Item | Result |
|---|---|
| Rust 1.100.1 (`--workspace`, doctests; bfd recipe; `--locked --offline`) | Baseline at `a6f2767` **source-identical** to `7852482` measured in 13B-design: **166 test-result lines / 1350 passed / 0 failed** (`/tmp/13b-baseline-1100.log`, `CARGO_EXIT=0`). The 13B-design commits (`2384104`, `a6f2767`) changed only Markdown; no re-run before impl. Full re-run is performed at the 13B-impl-1 head (§13). |
| Rust 1.97.0 | **CI `msrv-floor-1-97` evidence is authoritative** (owner decision, 13C-animations; PyPI has no 1.97.0 `rustc-bin` wheel — confirmed again: only 1.100.0/1.100.1/1.101.0). CI at `a6f2767`: **MSRV PASS** (2m44s). |
| CI at `a6f2767` | **Docs, Links & Phase 1-2 Spikes — FAIL (15s)** — defect introduced by the 13B-design commit (3 relative links in ADR-0053 pointing at non-existent filenames). Root-caused and **fixed in this session's docs commit** (scan now reports 0 broken relative links). MSRV and all other jobs pass. |
| Doctest path | RUSTDOCFLAGS with bfd flags per 12B recipe (13C-established); part of the 166 lines. |

Frozen parser/sema/HIR: **zero touches** in this session.

## 1. Owner decisions PD-15 … PD-19 (docs-only commit, FIRST)

Recorded in `docs/release/PHASE_13_DECISIONS.md` (new file, per brief
"or nearest equivalent per repo convention" — PHASE_12_DECISIONS.md is
Phase-12-scoped; Phase 13 gets its own record). Summary:

| PD | Decision | Revisit |
|---|---|---|
| PD-15 | **Raw `extern "C"`** — no vendored `libc` (would break the ≤ 12-site cap) | new ADR + PD-7 if > cap FFI needed or macOS runner appears |
| PD-16 | **System OpenSSL 3** for TLS (plan-normative); vendored rustls+ring **rejected for 13B** (ring unsafe would break the cap); hermetic-TLS gap documented as limitation | hermetic-TLS proposal → separate ADR + carve-out |
| PD-17 | **Linux-only closure**; kqueue design-only/unverified (PD-9; no macOS); additive-backend API so kqueue can be added without breaking change | macOS runner availability |
| PD-18 | **≤ 12 sites / +1 crate APPROVED**; PD-3 dispositions each; zero unbounded; no blanket lift; exceed → STOP → BLOCKED | any >cap site / 2nd crate / unbounded ⇒ immediate PD-18 review |
| PD-19 | **Reactor opt-in for 13B closure**; thread-per-connection default preserved; flip requires later owner ADR + parity evidence | post-parity owner commission |

**Correction of a 13B-design CI defect (same docs commit):** ADR-0053's
relative links to ADR-0006/ADR-0016/ADR-0020 pointed at filenames that
do not exist; fixed to the actual filenames; repo-wide relative-link
scan now reports **0 broken links**. This was the cause of the Docs job
failure at `a6f2767`.

## 2. Step commits

_(one entry per commit; each pairs code/docs with its report section)_

1. `33c9520` — `13B-impl-1: PD-15..PD-19 owner decisions (docs-only)
   + fix 3 ADR-0053 relative links` (report §0–§2). Pushed.
2. `2555da3` — `13B-impl-1: ADR-0053 accepted for 13B-impl-1 scope only`
   (report §2 step 2). Status section of ADR-0053 now reads **Accepted
   for 13B-impl-1 scope only** (reactor core + carve-out); open-questions
   section marked RESOLVED via PD-15…PD-19; decisions index row updated.
   13B-impl-2…5 remain unauthorized (Proposed-derived).
3. `01239e1` — implementation (§3) + report §§3–12. Pushed.
4. `34092d2` — report §2/§10 commit hashes recorded (docs-only). Pushed.
5. `eef5f58` — MSRV fmt round 1: break long `register()`/`assert!` chains
   in `tests/reactor.rs` per CI annotations. Pushed.
6. `114e181` — MSRV fmt round 2: wrap `compile_error!` / `format!` /
   one-line `if r == 0 { Ok(()) } else { … }` chains in `src/sys_linux.rs`
   + `src/sys_stub.rs` per CI annotations. Pushed.
7. `2234039` — MSRV fmt round 3: expand struct literals above rustfmt
   `struct_lit_width` (`InterestSet::both/read/write`, register return,
   `EpollEvent` in `Reactor::new`, `out.push`, `WakeHandle`, `Slot`),
   multi-line let-else, join `writable:` line;
   `unsafe_baseline.json`/`UNSAFE_INVENTORY.md` refreshed by the tooling
   (`--emit --update` + manual `--check`/`--doc` round-trip; reactor
   line numbers shifted by the round-2 wraps). Pushed.
8. `2ecf8a2` — MSRV fmt round 4: `use std::io` import ordering. Pushed.
9. `94df93c` — clippy `wrong_self_convention`: `to_epoll_events(self)`
   (InterestSet is `Copy`). Pushed. **CI fully green at this head.**

_(subsequent sections appended by later commits; see §10)_

## 3. Implementation summary (step 3 commit)

New crate: **`runtime/nexa-reactor`** (workspace member; not a dependency
of any other crate yet — integration lands in 13B-impl-2). **10 unsafe
sites, 0 `unsafe_impl`, 0 `unsafe_fn`, 1 new `extern "C"` block.**

Files:
- `runtime/nexa-reactor/Cargo.toml` — no dependencies; `[lints.rust]
  unsafe_code = "allow"` (carve-out pattern of nexa-tls/nexa-db).
- `runtime/nexa-reactor/src/lib.rs` — crate docs: readiness-only contract,
  platform gating (Linux implemented; macOS design-only stub fail-closed;
  Windows `compile_error!`), nexa-async integration contract (additive;
  timer/`Clock` driver untouched).
- `runtime/nexa-reactor/src/sys_linux.rs` — raw `extern "C"` (no `libc`,
  PD-15): `epoll_create1`, `epoll_ctl`, `epoll_wait`, `eventfd`, `fcntl`.
  `EpollEvent = #[repr(C, packed(4))] { events: u32, data: u64 }` — the
  little-endian kernel ABI, measured on this host (`sizeof == 12`,
  `events @ 0`, `data @ 4`). Compile-time `compile_error!` for
  big-endian (uapi reverses field order there; unverified).
  Descriptors wrapped in `OwnedFd` immediately (no `close` declaration);
  wakeup channel = `eventfd(2)` read/written via safe `File`.
- `runtime/nexa-reactor/src/sys_stub.rs` — macOS/others design-only stub,
  fail-closed `io::ErrorKind::Unsupported`; **no `unsafe`** (PD-17).
- `runtime/nexa-reactor/src/reactor.rs` — **safe code**: `Reactor`,
  `InterestId { slot: u32, generation: u32 }`, `InterestSet`,
  `Readiness`, `ReactorError`, `WakeHandle` (eventfd dup via safe
  `File::try_clone` — enables the cross-thread wake pattern without any
  additional unsafe). Level-triggered (`EPOLLIN|EPOLLOUT|EPOLLRDHUP` +
  always `EPOLLERR|EPOLLHUP`); **no `EPOLLET`**. Tokens encoded as
  `(generation << 32) | slot` into `epoll_event.data`; stale events are
  dropped fail-closed (slot freed/generation mismatch). Slot table is a
  safe `Vec<Slot>` with a free list; slot cap `u32::MAX - 1` reserves the
  `u64::MAX` wake sentinel. `Reactor: Send` (auto — `OwnedFd`/`File` are
  Send), **`Sync` deliberately denied** via `PhantomData<Cell<()>>`,
  zero `unsafe impl`. EINTR retried; wake events drained and never
  surfaced; level-triggered semantics require callers to loop I/O until
  `WouldBlock` (documented).
- `runtime/nexa-reactor/tests/reactor.rs` — 10 functional tests on Linux
  (readiness on data/writable, level-trigger persistence until drain,
  `modify`, `EmptyInterest` rejection, stale-token fail-closed after
  deregister + slot reuse generation bump, hang-up on peer close,
  posted-wake unblocks `wait` and sentinel never surfaces, cross-thread
  `WakeHandle` aborts indefinite `wait`, timeout expiry, `Send` bound).
- `Cargo.toml` (+ member), `Cargo.lock` (+4 lines: new path package;
  **zero `source =` entries**; PD-7 untouched).

Bugs found and fixed during development (before any commit):
1. `epoll_event` is **packed(4) (12 bytes) on x86_64** — measured with a C
   probe (`sizeof=12`, `events@0`, `data@4`). First cut used un-packed
   `repr(C)` (16 bytes); every readiness event was misdecoded
   (`data` read as 0). Fixed with `#[repr(C, packed(4))]` on all Linux
   targets; big-endian rejected at compile time.
2. `Reactor::wake` could not be used from another thread (`wait` holds
   `&mut self`). Fixed by adding `WakeHandle` (safe `File::try_clone` of
   the eventfd) — the cross-thread wake used by the server shutdown path.
3. `unsafe extern "C"` required since Rust 2024 for FFI blocks (compile
   error on 1.100.1) — fixed.

## 4. Unsafe inventory delta (before → after)

| | sites | crates | unsafe_block | unsafe_fn | unsafe_impl | extern_c |
|---|---|---|---|---|---|---|
| Before (a6f2767) | **87** | **36** | 70 | 1 | 4 | 11 |
| After (this head) | **97** | **37** | 79 | 1 | 4 | 12 |

- New sites: **10** (1 `extern_c` + 9 `unsafe_block`), all classified
  `justified` (5) or `bounded` (5), disposition `accepted`, with
  per-call-site reviewer notes in `tools/security/unsafe_baseline.json`.
  **Zero `unbounded`.** Cap ≤ 12 / +1 crate (PD-18): **within cap**
  (≤ 99 sites / 37 crates); **2 sites remain** for the whole of
  13B-impl-2…5 (e.g. the ≤ 2 `bounded` SHA-1 sites planned for the
  WebSocket handshake in impl-4 — must fit the remaining headroom or
  stop and re-open PD-18).
- `unsafe_inventory.py --check`: **green** (97/37, all classified +
  dispositioned). `docs/release/UNSAFE_INVENTORY.md` regenerated via
  `--doc` (never hand-edited); `runtime/nexa-reactor` row shows `allow`
  lint status with this ADR/PD as justification (F-12D-03 obligation
  file-by-file: every unsafe file carries the justification header).
- No 3-crate policy blanket lift; no other crate touched; nexa-async,
  nexa-http, nexa-net remain `forbid(unsafe_code)` and untouched.
- PD-2 wording preserved (documented C-layer exception, not a core-language
  claim); PD-11 preserved; PD-14 preserved (F-12D-04 stays Medium).

PD-3 dispositions for the 10 new sites (mirrors baseline records;
line numbers reflect the post-fmt final tree — sites shifted when
`src/sys_linux.rs` was wrapped for the MSRV fmt gate):

| Site | Class | Disposition | JD-note (abbreviated) |
|---|---|---|---|
| `sys_linux.rs:56` `extern_c` | justified | accepted | mechanical uapi decls (epoll_create1/epoll_ctl/epoll_wait/eventfd/fcntl); no Rust memory crosses; `EpollEvent` packed(4) sized 12 |
| `sys_linux.rs:73` `unsafe_block` | justified | accepted | `OwnedFd::from_raw_fd` of fresh create-call fds; unique ownership |
| `sys_linux.rs:81` `unsafe_block` | justified | accepted | `epoll_create1(EPOLL_CLOEXEC)`; no pointer args; -1 → io error |
| `sys_linux.rs:88` `unsafe_block` | justified | accepted | `eventfd(EFD_CLOEXEC\|EFD_NONBLOCK)`; no pointer args |
| `sys_linux.rs:96` `unsafe_block` | bounded | accepted | `epoll_ctl(ADD)`: caller-owned packed(4) event, live fds, O_NONBLOCK preset |
| `sys_linux.rs:106` `unsafe_block` | bounded | accepted | `epoll_ctl(MOD)`: same contract; token pre-validated by safe registry |
| `sys_linux.rs:117` `unsafe_block` | bounded | accepted | `epoll_ctl(DEL)`: NULL event never dereferenced; slot freed regardless of kernel result |
| `sys_linux.rs:137` `unsafe_block` | bounded | accepted | `epoll_wait`: fixed stack buffer exactly `MAX_EVENTS`×12 B; `n<0` → io error; EINTR retried by safe layer |
| `sys_linux.rs:149` `unsafe_block` | justified | accepted | `fcntl(F_GETFL)`: no variadic arg; live fd |
| `sys_linux.rs:156` `unsafe_block` | bounded | accepted | `fcntl(F_SETFL, flags\|O_NONBLOCK)`: variadic c_int per ABI; flag-preserving |

## 5. Tests (before → after)

Fail-before evidence (development, pre-commit): the first runnable cut of
the reactor **failed 5 of 10 functional tests** (`register_reports_*`,
`modify_*`, `deregister_*`, `hangup_*` — zero readiness events observed),
rooted to the `epoll_event` layout error (Bug 1, §3); after the
`packed(4)` fix and `WakeHandle` addition: **10/10 pass**
(`cargo test -p nexa-reactor`: `test result: ok. 10 passed; 0 failed`).

Full workspace at the impl head (doctests included; bfd recipe;
`--locked --offline -j 2`; `CARGO_TARGET_DIR=/tmp/target-1100-13b`):

| Metric | Result |
|---|---|
| `test result:` lines | **169** (baseline 166; +3 = nexa-reactor lib/integration/doctest targets) |
| passed | **1360** (baseline 1350; +10 = nexa-reactor functional tests) |
| failed | **0** |
| `CARGO_EXIT` | **0** (log: `/tmp/13b1-fullsuite3.log`) |
| Delta vs baseline | exactly the new reactor suite; no other suite changed |
| nexa-reactor in isolation (final tree, post-formatting) | **10/10 pass** (`cargo test -p nexa-reactor`) |
| Full workspace `cargo test --workspace --lib --tests` under **1.97.0** (MSRV CI) | **green** at `94df93c` (3m9s) |
| Full workspace clippy `-D warnings` under **1.97.0** and **1.100.1** (MSRV/OQ-1 CI) | **green** at `94df93c` |

## 6. Gates narrowed / removed / retained

- **Behavioral gates:** none narrowed or removed. Thread-per-connection
  path untouched; no existing test weakened or deleted (0 lines removed
  from existing tests).
- **Inventory gate:** extended, not weakened — `--check` stays green;
  CI gate applies to the +10 sites.
- **New blocking gate:** `unsafe_inventory.py --check` green at this
  head (97/37).
- **Retained:** frozen-stage fences (parser/sema/HIR zero touches);
  PD-14; E0910; B-1; PD-11.

## 7. Platform coverage honesty

Linux epoll: implemented and functionally tested. **macOS kqueue:
design-only, NOT implemented, NOT verified** (PD-17; no macOS host).
Windows: `compile_error!` at compile time. Big-endian Linux:
`compile_error!` (uapi field order differs; unverified). 32-bit ARM
little-endian: layout matches `packed(4)` (same packed 4-byte ABI) but
is **unverified** (no target/runner); noted for future work. Rust MSRV
1.97.0: only CI `msrv-floor-1-97` is evidence (local PyPI wheels stop
at 1.100.0) — green at `a6f2767` (2m44s); must be re-observed at this
head.


## 8. Preserved state / non-claims

- RC tag `v0.1.0-rc.1` (`9d9814b`) untouched. PR #49 open, unmerged.
- `recovery/13c-animations-096042d-drifted` local-only, untouched.
- PD-2 wording preserved (runtime C-layer exception, not a core claim);
  PD-11 preserved (zero frozen-stage edits; MIR untouched); PD-14
  preserved (F-12D-04 stays Medium); PD-3 dispositions recorded for all
  10 new unsafe sites; PD-15…PD-19 recorded and applied; E0910, B-1,
  X-29, 13C-pending-future unchanged (13B-impl-1 resolves no OPEN OQ —
  none assigned; 13C-pending-future's 13B dependency now exists but the
  flag stays OPEN).
- OQ-RND-05 / OQ-ANI-03 remain RESOLVED (not re-litigated).
- No release/marketing/performance claims. No throughput superiority
  claim (13H method required). Thread-per-connection remains the
  **default**; reactor is opt-in infrastructure only; no behavior change
  for existing users/configs.
- `SECURITY_REVIEW.md` **not edited** in this session (its boundary-table
  row is a 13B-impl-5 exit gate).
- `docs/release/KNOWN_LIMITATIONS.md` F-12D-03 bullet updated **in
  place** with the new 97/37 numbers (documentation accuracy, not a
  re-disposition); the 16 unlint-gated zero-site crates remain Deferred
  (F-12D-03 unchanged).
- Unverified 13C report claim ("PR-body trail") not repeated.
- Open incident family: this is the **third** external `.git` rollback
  today (recovery §0). Risk recorded; the recovery playbook
  (backup → content-equality check → `reset --hard origin/<branch>`)
  worked again; no history rewritten, nothing force-pushed.

## 9. Handoff to 13B-impl-2 (not started)

Per the design's order and the brief, the next step is **13B-impl-2:
TLS termination** (owner decision #2: **system OpenSSL** — not vendored
rustls) — i.e. `nexa-http`'s `tls` feature becomes real: `with_tls`
server config (explicit cert/key paths, TLS ≥ 1.2 fatal-fail floor, no
ALPN/tickets/resumption, fail-closed startup) + e2e tests (loopback TLS
with test CA, `VerifyMode::System` sanity, wrong-cert fail,
missing-OpenSSL fail-closed). The reactor→HTTP transport wiring
(`TransportKind::{Blocking(default), Reactor}`, accept→wake→worker path,
soak parity) is **13B-impl-2 or -impl-3 depending on owner sequencing**
— the plan allows either order; the brief assigns TLS as the likely next
step. Either way: **do not start without a commission.**

Inventory headroom for impl-2…5: **2 sites** (97 → cap 99). If any step
needs more, STOP → BLOCKED with enumeration (PD-18).

## 10. Commit record

1. `33c9520` — PD-15…PD-19 (docs-only) + ADR-0053 link fixes (§1).
2. `2555da3` — ADR-0053 Accepted for 13B-impl-1 scope only (§2 step 2).
3. `01239e1` — `13B-impl-1: reactor core + unsafe carve-out
   (runtime/nexa-reactor)` — implementation + inventory extension + tests
   + report §§3–12. Pushed (`a6f2767..01239e1`).
4. `34092d2` — report §2/§10 commit-hash record (docs-only). Pushed.
5. `eef5f58` — MSRV fmt round 1 (`tests/reactor.rs`). Pushed.
6. `114e181` — MSRV fmt round 2 (`src/sys_linux.rs`, `src/sys_stub.rs`). Pushed.
7. `2234039` — MSRV fmt round 3 (`src/reactor.rs` struct literals / let-else)
   + unsafe-baseline line-number refresh via tooling. Pushed.
8. `2ecf8a2` — MSRV fmt round 4 (import ordering). Pushed.
9. `94df93c` — clippy `wrong_self_convention` (`to_epoll_events(self)`).
   Pushed (`2234039..94df93c`). **CI fully green at `94df93c` — see §11.**


## 11. Verification performed this session

- **Drift incident #3 recovery** (§0.1): backup → content-equality check
  (86 file-class diffs all proved byte-identical to origin; the 89
  vs-origin paths were arena-branch files present as worktree leftovers,
  adopted cleanly by the reset) → `reset --hard origin/arena/7debe82d-nexa`.
  No force-push; no history rewrite; recovery branch untouched. Third
  external `.git` rollback today — recorded.
- **Baseline at clean `a6f2767`**: source-identical to the measured
  `7852482` baseline (13B-design report: 166 suites / 1350 / 0);
  CI `msrv-floor-1-97` green at `a6f2767` (2m44s; the run also surfaced
  the Docs/link failure my 13B-design commit introduced → fixed in
  `33c9520`).
- **Full workspace 1.100.1 suite at the impl head** (doctests; bfd recipe;
  `--locked --offline -j 2`; `CARGO_TARGET_DIR=/tmp/target-1100-13b`):
  results in §5 — `CARGO_EXIT` recorded there. Counts include the new
  `nexa-reactor` integration suite (+1 target, +10 tests).
- **`nexa-reactor` in isolation**: `cargo test -p nexa-reactor` —
  **10/10 functional tests pass** (level-triggered readiness, hang-up,
  stale-token fail-closed, cross-thread wake, sentinel filtering).
- **Fail-before evidence**: pre-fix tree failed 5/10 tests (root-caused
  to `epoll_event` layout; fixed with `#[repr(C, packed(4))]` after
  measuring `sizeof == 12` via a C probe on x86_64).
- **Stub path (macOS/others)**: scratch-verified — crate compiles with
  only the stub backend and fails closed at `Reactor::new()` with
  `ReactorError::UnsupportedPlatform` (no macOS, PD-17; NOT claimed as
  verification of kqueue).
- **Inventory gate**: `unsafe_inventory.py --check` → **OK: 97 sites /
  37 crates, all classified and dispositioned**; doc regenerated via
  `--doc`.
- **Lockfile**: `Cargo.lock` +4 lines (new path package only); **zero
  `source =` entries**; PD-7 untouched; `--locked --offline` green.
- **Frozen stages**: `git diff --stat` over `compiler/nexa-parser`,
  `compiler/nexa-sema`, `compiler/nexa-hir`, `compiler/nexa-mir` →
  **empty**.
- **CI at the final head `94df93c` — all jobs green** (queried via
  `gh pr checks 49` + commit check-runs API):
  - `MSRV floor (1.97.0)` — **pass** 3m9s (fmt scoped gate, workspace
    `clippy --all-targets -D warnings`, `cargo test --workspace --lib
    --tests`);
  - `OQ-1 Rust Toolchain Provisioning Gate (1.100.1)` — **pass** 2m28s;
  - `Docs, Links & Phase 1-2 Spikes` — **pass** 15–17s (after the
    `unsafe_inventory.py --check` line-number refresh in `2234039`;
    an intermediate failure of exactly that gate was root-caused to the
    round-2 `sys_linux.rs` wraps and fixed by tooling);
  - `Supply chain (cargo audit + cargo deny)` — **pass** 4m1s;
  - `Reproducibility (two clean builds, hash compare)` — **pass** 2m26s;
  - `Sanitizers` — **pass** 1m30s; `SBOM + checksum manifest` — **pass**;
  - Android jobs — **pass** (API 26/30/31/35 Canvas/text, UI build,
    debug APK); `Workflow supply-chain hygiene` — **pass** 6s;
    `Interop example` — **pass**; `OQ-3` — skipping (manual/opt-in,
    expected).
  fmt/clippy regressions between `34092d2` and `94df93c` were fixed in
  rounds 1–4 + the clippy signature change (§2); no test was weakened or
  deleted; the full-suite count in §5 remains the `01239e1` measurement,
  and the post-fmt tree is CI-verified on 1.97.0 and 1.100.1.

## 12. Exact unsafe-site accounting against the cap (PD-18)

| Bucket | Before | After | Cap |
|---|---|---|---|
| Total sites | 87 | **97** | ≤ 99 (+12) |
| `extern_c` | 11 | 12 | — |
| `unsafe_block` | 70 | 79 | — |
| `unsafe_fn` | 1 | 1 (unchanged) | — |
| `unsafe_impl` | 4 | 4 (unchanged; reactor adds **0**) | — |
| Crates | 36 | **37** (+1: `nexa-reactor`) | ≤ 37 |
| `unbounded` sites | 0 | **0** | 0 |
| Headroom for 13B-impl-2..5 | — | **2 sites** | — |

If any later step needs more than 2 new sites: **STOP → BLOCKED**,
exact enumeration, owner question (PD-18).
