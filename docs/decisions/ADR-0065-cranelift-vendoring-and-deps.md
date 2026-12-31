# ADR-0065: Backend-1 dependency set — GitHub codeload vendoring at pinned tags/commits; exact closure for owner PD-7 sign-off (Phase 13G, Proposed)

- **Status:** **Accepted — 13G-impl-1 scope only** (2026-12-31, owner pre-approval commission; PD-49). G5: PD-7 sign-off GRANTED for **exactly the closure tabled below** (17 internal path-vendored crates from `bytecodealliance/wasmtime` tag `v51.0.0` + 20 external pinned path entries incl. `cranelift-object`+`gimli`; 37 path entries in `Cargo.lock`, additive only, zero `source =`) **and the two `deny.toml` allow-list additions** (`Apache-2.0 WITH LLVM-exception`, `Unlicense`) — executed in the 13G-impl-1 commit. G6: `--cap-lints=warn` via `.cargo/config.toml` (assembly-only; vendored manifests keep upstream bytes). (Previously: Proposed, 2026-12-31 design session.)
- **Date:** 2026-12-31 (UTC)
- **Related:** ADR-0064 (backend choice); ADR-0066/0067; PD-7 (dependency sign-off); PD-46 (+2026-12-31 amendment) — the vendoring recipe this ADR reuses verbatim; PD-47 (CI posture); `deny.toml`; plan §9.4
- **Resolves (proposed):** the exact crate set, pins, licenses, sizes, and provenance exceptions for Backend-1
- **Does not resolve:** acceptance (G5); `deny.toml` edit mechanics (impl-1, with sign-off); any crate beyond the listed set (requires a new sign-off)

## Context

- `static.crates.io` / `index.crates.io` are **TLS-EOF/unreachable** from the build environment (re-verified 2026-12-31, empty responses); `github.com` and `codeload.github.com` return 200. The only available supply channel is GitHub codeload snapshots — exactly the PD-46 position; hence **commit/tag pins + extracted-tree digests, never a registry**.
- PD-46's provenance rules apply verbatim: for each crate, `vendor/CRANELIFT.md` (to be written at impl-1) records source URL, commit SHA or tag, download date, sha256 (informational; gzip bytes are not time-stable), extracted-tree digest, SPDX license. No new crates.io dependency exists anywhere; `Cargo.lock` gains additive workspace path entries only; **zero `source =` lines (PD-7 intact)**.
- MSRV floor is **1.97.0** (CI MSRV leg). `wasmtime v52.0.1` needs **1.98.0** ⇒ excluded. `v51.0.0` (cranelift **0.138.0**) is the proposed line (workspace `rust-version = 1.97.0`, verified by grep at `c50e7d8`). `v50.0.0` (0.137.0, also 1.97.0) is the recorded fallback.
- Licenses verified 2026-12-31 via GitHub API (`license.spdx_id`) and manifest inspection of each fetched tarball (see notes column). **Two allow-list additions are required in `deny.toml`** (gate change ⇒ owner sign-off): `Apache-2.0 WITH LLVM-exception` (all cranelift-* crates + `regalloc2`) and `Unlicense` (`memchr`; upstream expression is `Unlicense OR MIT` — MIT part already allowed; the *expression* still names Unlicense).
- `[sources]` policy (`unknown-git = "deny"`, `allow-registry = []`, `allow-git = []`) is **unchanged** — everything below arrives as path-vendored trees.

## Decision (Proposed) — exact closure

### Internal (path-vendored from `bytecodealliance/wasmtime` tag `v51.0.0`, tree commit pinned at impl-1)

| Crate | Ver. | License | Note |
|---|---|---|---|
| cranelift-codegen | 0.138.0 | Apache-2.0 WITH LLVM-exception | `rust-version = 1.97.0`; needs `Libm::roundeven` ⇒ libm ≥ 0.2.12 |
| cranelift-codegen-meta *(build)* | 0.138.0 | Apache-2.0 WITH LLVM-exception | |
| cranelift-codegen-shared | 0.138.0 | Apache-2.0 WITH LLVM-exception | |
| cranelift-srcgen *(build)* | 0.138.0 | Apache-2.0 WITH LLVM-exception | |
| cranelift-isle *(build)* | 0.138.0 | Apache-2.0 WITH LLVM-exception | `cranelift-codegen` build-dep; no external closure |
| cranelift-assembler-x64(+meta) *(build)* | 0.138.0 | Apache-2.0 WITH LLVM-exception | x64 ISA lowering |
| cranelift-entity | 0.138.0 | Apache-2.0 WITH LLVM-exception | |
| cranelift-bitset | 0.138.0 | Apache-2.0 WITH LLVM-exception | |
| cranelift-bforest | 0.138.0 | Apache-2.0 WITH LLVM-exception | |
| cranelift-control | 0.138.0 | Apache-2.0 WITH LLVM-exception | **depend with `default-features = false`** to drop `fuzz` (drops `arbitrary` from the closure) |
| cranelift-frontend | 0.138.0 | Apache-2.0 WITH LLVM-exception | `FunctionBuilder` |
| cranelift-module | 0.138.0 | Apache-2.0 WITH LLVM-exception | `Module`/`Linkage` |
| cranelift-jit | 0.138.0 | Apache-2.0 WITH LLVM-exception | JIT path (differential harness) |
| cranelift-native | 0.138.0 | Apache-2.0 WITH LLVM-exception | host ISA detection |
| cranelift-object | 0.138.0 | Apache-2.0 WITH LLVM-exception | AOT path (subprocess differential); `unwind` default ⇒ gimli |
| cranelift-interpreter *(opt-out)* | 0.138.0 | Apache-2.0 WITH LLVM-exception | **not vendored** (tests only) |
| cranelift-reader *(opt-out)* | 0.138.0 | Apache-2.0 WITH LLVM-exception | **not vendored** (filetests only) |

### External registry crates (each fetched 2026-12-31 via codeload)

| Crate | Pin | License (SPDX as shipped) | MSRV | Note |
|---|---|---|---|---|
| regalloc2 | tag `v0.15.2` (`bytecodealliance/regalloc2`) | Apache-2.0 WITH LLVM-exception | 2018 ed. | requires `allocator-api2 ^0.2.18` |
| allocator-api2 | tag `v0.2.21` (`zakarumych/allocator-api2`) | Apache-2.0 (manifest) | 1.63 | edition 2018; **path-vendored builds need `--cap-lints=warn`** (registry builds are auto-capped); impl-1 applies cap at `.cargo/config.toml` or manifest `[lints]` assembly — assembly-only, no source edits |
| target-lexicon | tag `v0.13.5` (`bytecodealliance/target-lexicon`) | Apache-2.0 WITH LLVM-exception | n/a (2021 ed.) | ISA names for `cranelift-native` |
| bumpalo | tag `v3.20.2` (`fitzgen/bumpalo`) | MIT OR Apache-2.0 | 1.7x | arena for codegen |
| hashbrown | tag `v0.17.0` **and** tag `v0.16.0` (`rust-lang/hashbrown`) | MIT OR Apache-2.0 | 1.7x | codegen (^0.17) + gimli (^0.16) |
| rustc-hash | tag `v2.1.1` (`rust-lang/rustc-hash`) | Apache-2.0 OR MIT | 1.7x | FxHash |
| log | tag `0.4.28` (`rust-lang/log`) | MIT OR Apache-2.0 | 1.6x | |
| smallvec | tag `v1.15.1` (`servo/rust-smallvec`) | MIT OR Apache-2.0 | 1.6x | in-tree 1.13.2 insufficient (`^1.15.1`) |
| libm | **commit `dfd2203a4d6110820ad7bb65cafe1bf331a03a3d`** (`rust-lang/compiler-builtins`, subtree `libm/`, tag `libm-v0.2.16` → annotated tag object `fab222923c2144369d480aec162a8dc62c775c79`) | MIT | 1.63 (manifest) | **`Libm::roundeven` required by cranelift-codegen 0.138**; NOT available in `rust-lang/libm` (max tag `rewritten-libm-v0.2.11`); subtree extraction only |
| gimli | tag `0.33.0` (`gimli-rs/gimli`) | MIT OR Apache-2.0 | 1.88 | `unwind`/eh_frame for `cranelift-object`; **defer-able** if owner defers AOT-unwind (then `cranelift-object` with `default-features = false` drops it and the DWARF slice re-proposes) |
| fnv | tag `v1.0.7` (`servo/rust-fnv`) | Apache-2.0 | 1.x | gimli `write` feature |
| indexmap | tag `2.15.0` (`indexmap-rs/indexmap`) | Apache-2.0 OR MIT | 1.85 | gimli `write` feature |
| equivalent | tag `v1.0.3` (`indexmap-rs/equivalent`) | Apache-2.0 | 1.x | indexmap dep |
| object | tag `v0.40.0` (`gimli-rs/object`) | Apache-2.0 OR MIT | 1.85 | AOT object emission (`write`, `std`) |
| memchr | tag `2.7.6` (`BurntSushi/memchr`) | **Unlicense OR MIT** | 1.61 | object's non-optional dep; **deny.toml allow-list lacks `Unlicense` ⇒ required addition** |
| crc32fast | tag `v1.5.6` (`srijs/rust-crc32fast`) | Apache-2.0 | 1.63 | object (optional `crc32`; resolved anyway) |
| cfg-if | tag `v1.0.5` (`rust-lang/cfg-if`) | Apache-2.0 | 1.32 | crc32fast dep |
| anyhow | tag `1.0.105` (`dtolnay/anyhow`) | MIT OR Apache-2.0 | 1.6x | `-jit`/`-object`/`-module` error type |
| libc | tag `0.2.190` (`rust-lang/libc`) | MIT OR Apache-2.0 | 1.7x | `-jit` (+`-native` on riscv64); in-tree 0.2.168 insufficient |
| memmap2 | tag `v0.9.11` (`RazrFalcon/memmap2-rs`) | MIT OR Apache-2.0 (manifest) | 1.65 | `-jit` final-artifact mapping; **upstream org gone; pin is the maintained home — provenance caveat** |
| region | tag `v3.0.2` (`darfink/region-rs`) | MIT | 2018 ed. | `-jit` executable-memory regions; cfg(windows)/cfg(macos) target-dep sections dropped (assembly-only) |
| bitflags | tag `1.3.2` (`rust-lang/bitflags`) | `MIT/Apache-2.0` (deprecated expression; same situation as the in-tree unicode-bidi crates — no clarify entry proposed; cargo-deny prints hashes if needed) | 1.x | region's dep; in-tree 2.10.0 insufficient (`^1.0`) |
| serde + serde_core + serde_derive | tag `v1.0.228` (`serde-rs/serde`) | MIT OR Apache-2.0 | 1.61 | optional in cranelift-codegen (`serde` feature, off) **but required for offline resolution**; resolved with default-features off |
| proc-macro2 / quote / syn 2 / unicode-ident | existing in-tree pins (1.0.113 / 1.0.47 / 2.0.119 / 1.0.12) | MIT/Apache-2.0 family | — | reused unchanged (serde_derive closure) |

**Count:** 17 internal (incl. 4 build-time-only; interpreter/reader opt-out) + 20 external paths = **37 path entries** if `cranelift-object`+`gimli` are included; **33** if the AOT/unwind leg is deferred; **2 existing in-tree crates** reused; **~25–30 MB** uncompressed (excluding `memchr`'s test corpus, which is not vendored).

## deny.toml additions (owner sign-off required, part of G5)

```toml
[licenses]
allow = [ …existing…, "Apache-2.0 WITH LLVM-exception", "Unlicense" ]
```

No clarification entries proposed; if cargo-deny rejects any expression above, the impl-1 session adds the minimal `clarify` block with hashes printed by the tool (never guessed) — same protocol as the shaper note in `deny.toml`.

## Provenance exceptions (recorded, per PD-46 rules)

1. **`libm 0.2.16` lives in `rust-lang/compiler-builtins`** (`libm/` subtree) — the historical `rust-lang/libm` is stale (no 0.2.12+ tags; master still `0.2.11`). Pin = annotated tag `libm-v0.2.16` → commit `dfd2203a4d6110820ad7bb65cafe1bf331a03a3d`. Subtree-only extraction (bytemuck-member precedent).
2. **`heck 0.5.0` has no tags** anywhere reachable — pin = commit `070693322aee7c5c7fbee7c9964bf8d7d3a29c96` ("Publish v0.5.0", `withoutboats/heck`). Build-time only.
3. **`memmap2`** — upstream `memmap2-rs` GitHub org no longer exists; pin = tag `v0.9.11` on `RazrFalcon/memmap2-rs` (Apache-2.0; actively maintained; 672★ at fetch time). This is a *substitute-home* pin, not the historical upstream — explicitly flagged for owner awareness.
4. **`allocator-api2 ≥ 0.2.18`** trips deny-by-default `dangerous_implicit_autorefs` on crates.io-frozen edition-2018 code when path-vendored; `--cap-lints=warn` is the sanctioned remedy (lint cap ≠ source change); the alternative (`[lints]` assembly in the vendored manifest) is an assembly-only manifest edit under the PD-46 recipe — owner picks (G6).
5. **gzip tarball bytes are not time-stable** (PD-46 finding); identity = commit/tag + extracted-tree digest recorded in `vendor/CRANELIFT.md` at impl-1.

## Alternatives considered

(A) **Wait for crates.io availability** — rejected: unknown timeline; blocks the milestone; the pinned-GitHub route is already the PD-46-sanctioned channel.
(B) **Vendor the older, already-tagged-everywhere set (e.g. wasmtime v36.0.0 / cranelift-codegen 0.123.0, MSRV 1.86, libm 0.2.7)** — workable but a worse toolchain (older egraph pipeline, 2+ years of Cranelift fixes missing) and *still* needs the same two `deny.toml` allow-list additions (cranelift-* license unchanged) plus the same `smallvec`/`libc` bumps; rejected in favor of v51.0.0.
(C) **Drop `cranelift-object`/gimli now; JIT-only Backend-1** — *explicitly offered to the owner* (G4/G5 scope split): removes `object`, `memchr`, `crc32fast`, `cfg-if`, `indexmap`, `equivalent`, `fnv`, `gimli`, `hashbrown-0.16` → smaller closure (~29 entries) and smaller attack surface; defers AOT differential and .eh_frame. Recommended: **keep** object (AOT differential needs no in-process `unsafe`, keeps G4 at Δ0) — owner decision.
(D) **Keep `arbitrary` (fuzz default feature)** — rejected; `default-features = false` drops it; fuzzing Cranelift is not 13G scope.

## Revisit criteria

- Any crate in the closure is re-homed, deleted, or advisory-flagged → impl halts; pin re-verified; owner re-signs (G5 amended).
- `bincode`/`postcard`-class additions creep in via feature activation → not authorized; needs new sign-off.
- `wasmtime` 0.139+ (Rust 1.98) desired → separate floor-raise PD; not this ADR.
- Owner rejects the two deny.toml allow-list additions → Backend-1 cannot be vendored legally under current policy → BLOCKED; record, stop, ask.

## Frozen allowlist

**NONE** (vendor + `deny.toml` allow-list + new crate — nothing frozen).

## Unsafe delta

**Δ0** for `compiler`/`runtime`/`backend`/`tools` roots (vendor excluded, PD-46). The single JIT-invocation transmute site is **not** part of this closure; it is G4's business (ADR-0066 §7).
