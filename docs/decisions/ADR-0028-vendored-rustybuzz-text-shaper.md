# ADR-0028: Text Shaper Delivery — Vendored Pure-Rust `rustybuzz` (HarfBuzz Port)

- **Status:** **Proposed** — decision recorded 2026-12-19 (Phase 09 9E-followup) from a
  bounded build-and-measure experiment that is complete; acceptance pending the same user
  decision as ADR-0025. 9E-impl is not started.
- **Date:** 2026-12-19
- **Resolves:** **OQ-TXT-02** (is the shaper vendored C++ HarfBuzz plus an `unsafe` FFI
  wrapper, or a pure-Rust equivalent, and which size budget absorbs it?).
- **Related:** ADR-0023 decision 5 (production target is one shared embedded HarfBuzz),
  ADR-0025 (the shared pipeline and host-draws-measured-glyphs model this ADR delivers),
  ADR-0016 (vendored/std-only builds, no crates.io), ADR-0017 (toolchain policy),
  ADR-0018 (the libc/epoll `unsafe` exception precedent — not invoked here), ADR-0014 and
  OQ-3 (Android NDK unavailable).
- **Evidence:** `vendor/text-shaper/README.md` (pinned set, patches, licenses, `unsafe`
  audit, reproduction commands); `tools/oq-txt-02/` (the measurement harness);
  `reports/PHASE_09_9E_FOLLOWUP_REPORT.md` §3.
- **Deliverable state:** `vendor/text-shaper/` is committed and builds offline. No shipping
  crate depends on it yet; wiring it in is 9E-impl.

## Context

ADR-0025 settled *what* the text pipeline does (one shaper measures and produces drawable
glyph runs; the host draws exactly those). It left *how the shaper is delivered* open, because
four constraints collide:

1. **No crates.io** (ADR-0016): every dependency is a path dependency, either vendored in
   `vendor/` or implemented in-tree.
2. **`unsafe_code = "forbid"`** is a workspace lint (`Cargo.toml` `[workspace.lints.rust]`),
   and the project's standing rule is that first-party code contains no `unsafe`.
3. **The mobile `.so` budget excludes the shaper** (`PERFORMANCE_TARGETS.md` §4:
   1–4 MiB compressed per ABI for the `nxr-mobile` core, "excludes Kotlin shell + optional
   HarfBuzz/Skia"). The shaper's cost therefore has to be *measured and recorded*, not
   assumed to be inside an existing number.
4. **No Android NDK and no Android target in the build environment** (ADR-0014, OQ-3), so a
   C-based shaper cannot be cross-compiled or sized here at all.

The question was which of three delivery paths to take, and it had to be answered with
evidence rather than preference, because the answer decides whether NFR-LAY-01/NFR-LAY-02 can
be honoured at all (parity requires one shared shaper; platform text stacks cannot provide
it).

## Options considered

**A. Vendor a pure-Rust shaper (`rustybuzz`, a HarfBuzz port) under `vendor/` as path
dependencies.** No C toolchain, no `unsafe` in first-party code, buildable offline.

**B. Vendor C/C++ HarfBuzz plus a narrowly scoped `unsafe` FFI wrapper** (the shape ADR-0018
used for libc/epoll): a `build.rs` driving `cc`, one audited `unsafe` module, Android/iOS
build integration.

**C. Ship no shared shaper and revise NFR-LAY-02** with a documented scope reduction (for
example parity only for the Latin subset measured by the 9C stub).

**D. Use platform text stacks (Minikin/`StaticLayout`, CoreText).** Excluded without further
work: NFR-LAY-01 requires bit-identical text geometry across hosts, and platform shapers
differ in shaping, metrics, and fallback (ADR-0023, ADR-0025). Recorded for completeness only.

## Decision

**Adopt A.** The parity path's shaper is the vendored pure-Rust HarfBuzz port `rustybuzz`
0.20.1 with its pinned dependency closure (12 crates, listed with tarball digests in
`vendor/text-shaper/README.md`), consumed as path dependencies.

Details that are part of the decision:

1. **The port, not the C library, satisfies "embedded HarfBuzz".** ADR-0023 decision 5 names
   HarfBuzz as the *algorithm*; `rustybuzz` is a faithful port of it and provides the same
   OpenType shaping, so no ADR-0023 amendment is needed. ADR-0025's drawing obligation is
   unchanged.
2. **`unsafe_code = "forbid"` stays as it is, and its scope is stated honestly.** The lint
   applies to workspace members; path dependencies are outside it. The vendored closure
   contains **400** third-party `unsafe` items (bytemuck 294, smallvec 63, libm 21, rustybuzz
   14 `unsafe impl bytemuck::{Pod, Zeroable}` for glyph buffers, log 6, bitflags 2) and
   `ttf-parser` declares `#![forbid(unsafe_code)]`. No first-party `unsafe` is added and the
   ADR-0018 exception is **not** invoked; instead the audit obligation is pinned bytes,
   no local patches to shaping code, and review focused on the 14 `rustybuzz` impls.
3. **No feature sub-setting.** `ttf-parser` keeps `opentype-layout`, `apple-layout`,
   `variable-fonts`, `glyph-names`, `no-std-float`: dropping any of them fails to compile
   against `rustybuzz` 0.20.1 (2, 18, 21 and 38 errors respectively), so trimming is a source
   patch that would have to be maintained. Revisit on a port upgrade.
4. **The shaper does not enter the shipping workspace yet.** `vendor/text-shaper` and
   `tools/oq-txt-02` are `exclude`d from the workspace, so this decision changes no shipping
   byte until 9E-impl adds the dependency and its `TextMetrics`/shaping implementation.
5. **The shaper's bytes are part of `MetricsId`.** `GRAPHICS_TYPOGRAPHY.md` §10 requires the
   metrics identity to change whenever any input that can change a measurement changes;
   vendored crate versions and font bytes are such inputs, so 9E-impl's digest covers them.

## Why not B

Not because it is wrong in principle, but because nothing about it can be established here
and one requirement it was supposed to help with is already met:

- It **cannot be built or measured** in this environment: no NDK, no Android target in the
  toolchain, and no C HarfBuzz source available offline. Choosing it would mean recording a
  size claim nobody measured — the failure mode the `.so` budget note exists to prevent.
- It **moves `unsafe` into first-party code** (an FFI layer whose soundness must be audited
  forever), whereas A keeps the lint meaningful for every crate the project owns.
- It **buys no size relief**: the mobile budget **excludes** HarfBuzz in either case, so B
  does not make the `.so` smaller — it makes the payload larger (C objects + FFI shims +
  the same shaping code).
- The portability evidence runs the other way: the closure builds for
  `wasm32-unknown-unknown` and contains no C sources, so a cross target needs std for that
  target, not an NDK.

## Why not C

C was the fallback if the shaper did not fit. It fits: **+548 KiB** of `.text` in the
size-optimized profile a mobile build uses (`.text` 839,160 vs 278,028 for an I/O-identical
control), or **+703 KiB** in a default release profile. That is a recordable cost, not a
parity-breaking one, and NFR-LAY-02 is left untouched.

## Measurements (2026-12-19, x86-64 host, Rust 1.97.0)

Harness `tools/oq-txt-02`, `panic = "abort"`, Noto Sans Regular (font bytes not embedded), both
binaries producing the same output shape:

| Profile | `shape` `.text` | `control` `.text` | Δ `.text` | Δ file |
|---|---|---|---|---|
| `opt-level = "z"`, fat LTO, 1 CGU | 839,160 | 278,028 | **+561,132 (+548 KiB)** | +715,064 (+698 KiB) |
| `opt-level = 3`, no LTO, 16 CGU | 1,049,192 | 329,207 | **+719,985 (+703 KiB)** | +870,792 (+850 KiB) |

Other verified properties:

| Check | Result |
|---|---|
| Build offline from `vendor/` only | **Pass** — `cargo build --release --offline` with no registry access |
| `unsafe_code = "forbid"` on the consuming crate | **Pass** — the harness sets the lint and compiles with the shaper linked |
| No NDK / no native toolchain for the shaper | **Pass (proxy)** — builds for `wasm32-unknown-unknown`; no build script invokes a C compiler; no C/C++ source in any crate as built. A real `aarch64-linux-android`/iOS build is not possible in this sandbox (host + wasm32 std only) and is **9E-impl verification**, not claimed here |
| Deterministic output | **Pass** — identical glyph dump across 5 runs (`sha256 1dfade08…`, `glyphs=45 advance=21940`) |
| Complex/RTL shaping present | **Pass** — Arabic string shapes to 18 glyphs with the Arabic face, RTL buffer |

**Not measured, and not claimed:** arm64/iOS binary size, per-ABI compression, runtime shaping
performance, and cross-host bit-identity of shaped output. Those require 9E-impl and real
targets (iOS is Tier 3 per NFR-LAY-01).

## Consequences

Positive:

- The shaper is buildable, testable, and sizeable **today**, offline, with no C toolchain, so
  the parity requirement is not blocked on toolchain provisioning.
- `unsafe_code = "forbid"` remains meaningful for every first-party crate.
- The shaper's cost is a recorded number (548–703 KiB `.text`) instead of an unverified
  "excluded from the budget" assumption.
- The port carries HarfBuzz's shaping behaviour, so the design's invariants (TXT-INV-5,
  shaped metrics == measured metrics) are testable against one implementation.

Negative / accepted costs:

- **4.5 MiB of vendored third-party source** (388 files, 12 crates) that must be re-pinned
  deliberately, with digests recorded, and whose `unsafe` is outside the workspace lint.
  Mitigation: `vendor/text-shaper/README.md` records the exact pins, patches, and audit.
- **Feature trimming is unavailable** without source patches (see decision 3), so the shaper
  is larger than a hand-trimmed HarfBuzz build would be.
- **Upgrades are manual**: no registry, no semver resolution. A port upgrade changes shaping
  bytes and therefore `MetricsId`, invalidating cached measurements.
- Android/iOS build integration, per-ABI size, and cross-host verification remain unknown
  until 9E-impl runs on real targets.

## Follow-ups (owned by 9E-impl, not this ADR)

1. Add the closure to `[workspace.dependencies]`, implement `TextMetrics` and shaped output on
   top of it (`GRAPHICS_TYPOGRAPHY.md` §§8–10).
2. Define the `MetricsId` digest over crate versions + font bytes + shaper configuration.
3. Measure the arm64 `.so` delta per ABI and record it against `PERFORMANCE_TARGETS.md` §4.
4. Decide the bundled font stack, including the emoji/CJK question (OQ-TXT-03), and add the
   TXT-INV-5 / cross-host determinism tests.
5. Re-check feature sub-setting on the next port upgrade; if it becomes cheap, shrink the
   payload.
