# Vendored text shaper (`vendor/text-shaper`)

Phase 09 9E-followup — the delivery mechanism resolved by **OQ-TXT-02** (ADR-0028).

This directory holds the pinned, **unmodified-in-behaviour** source of the pure-Rust text
shaper stack that 9E-impl links as path dependencies. It is the only shaper that may produce
text metrics or glyph runs for the cross-host parity path (`docs/ui/GRAPHICS_TYPOGRAPHY.md`
§§3–9, `ADR-0025`).

Nothing in the shipping workspace depends on these crates yet: 9E-impl adds them to
`[workspace.dependencies]` and implements `TextMetrics`/shaping on top. The measurement
harness in `tools/oq-txt-02` is the current consumer, and both directories are `exclude`d from
the workspace so the shipping build is unchanged.

## Pinned set

| Crate | Version | Upstream | Tag | sha256 of the tarball `codeload` served |
|---|---|---|---|---|
| `rustybuzz` | 0.20.1 | `harfbuzz/rustybuzz` | `v0.20.1` | `63742aa57cf946525b5a53cb735fb3761f62c7f773e88e7f2712c349f4770553` |
| `ttf-parser` | 0.25.1 | `harfbuzz/ttf-parser` | `v0.25.1` | `9a98f3d9332b3ad4f0fc216ab2def5fd4bf2ded7688b310dc78ae89bf3c33220` |
| `bitflags` | 2.10.0 | `bitflags/bitflags` | `2.10.0` | `09a7736d7ae2f2be71f49c36e50706650fc21bda8c2b0320946902fef523cda3` |
| `bytemuck` | 1.23.2 | `Lokathor/bytemuck` | `v1.23.2` | `b7304333667ebc62dc294f33cc0c7b6fc48735adf1d43bcf7b512ae6442afefd` |
| `smallvec` | 1.13.2 | `smallvec/smallvec` | `v1.13.2` | `f7881b593da3e6e789251c749b658d9f3eb5c1e9ac589c7c656b2696340621df` |
| `log` | 0.4.35 | `rust-lang/log` | `v0.4.35` | `bb93f4f39fe6e0c6e0f4908071ae6e17de8e8fde9f0e83558146250d9efec571` |
| `libm` | 0.2.11 | `rust-lang/libm` | `rewritten-libm-v0.2.11` | `a84a6c0b5a3bf890fb7793acbef17d8f59a13cbf78e57df9db08913f684e2cd8` |
| `core_maths` | 0.1.1 | `robertbastian/core_maths` | `main` @ 2026-12-19 | `4f494d57925fda0ccf4014a3e2c3aacf6d8fec7701e2b518bf4fd8bc777ce733` |
| `unicode-bidi-mirroring` | 0.4.0 | `RazrFalcon/unicode-bidi-mirroring` | `v0.4.0` | `dffeb7144559e2f568e9038a72c9024a3fae756c34999bf4db0fc64f36710f5e` |
| `unicode-ccc` | 0.4.0 | `RazrFalcon/unicode-ccc` | `v0.4.0` | `757a2d58e52cc377c042ca9902ef7295f96224929c873ca300ffd2917b458fb7` |
| `unicode-properties` | 0.1.5 | `unicode-rs/unicode-properties` | `v0.1.5` | `c3e1a0dc2485dcf61357d1a781d981504e5555c9036993a994a7ca4f81df3f82` |
| `unicode-script` | 0.5.7 | `unicode-rs/unicode-script` | `v0.5.7` | `79b8f4663c473ea30dd4e15d085467cd48808e393413542c4f2a193483412501` |

Twelve crates, 4.5 MiB of source, 388 files, **no build script that invokes a C compiler and
no C or C++ source in any crate as built** (`ttf-parser`'s `c-api/`, `testing-tools/`, and
`benches/` are not vendored; `libm/build.rs` only sets `cfg` flags). `rustybuzz` is a
faithful port of the HarfBuzz shaping algorithm, which is what ADR-0023 decision 5 and
ADR-0025 require; it is not the C library.

## Patches applied

Only dependency wiring and the removal of build-time-only material. No shaping, metrics, or
Unicode-table code is modified.

1. **Registry → path dependencies.** Every `[dependencies]` entry that pointed at crates.io
   now points at the sibling directory (`path = "../<crate>"`), keeping the upstream feature
   sets verbatim. `core_maths` → `libm` likewise. This is the ADR-0016 vendored/std-only rule.
2. **Build-only material dropped.** `tests/`, `benches/`, `examples/`, `docs/`, `.github/`,
   `fuzz/`, `scripts/`, `c-api/`, `testing-tools/` and changelogs are not vendored; `LICENSE*`
   files are kept.
3. **`rustybuzz` dev/material dependencies dropped.** `[dev-dependencies]` (`pico-args`,
   `libc`) removed, and the optional `wasm-shaper` feature plus `src/hb/shape_wasm.rs` (which
   needs the unvendored `wasmi`) removed. Upstream defaults (`std`) are unchanged.
4. **No feature trimming.** `ttf-parser` keeps `opentype-layout`, `apple-layout`,
   `variable-fonts`, `glyph-names`, and `no-std-float`: dropping any of them does not compile
   against `rustybuzz` 0.20.1 (`glyph-names` alone: 2 errors; `apple-layout`: 18; `variable-fonts`:
   21; all three: 38), so sub-setting the features is a source patch, not a build option.
   Recorded in ADR-0028; re-check when the port is upgraded.

Re-vendoring is a deliberate act: fetch the pinned tag, apply exactly the patches above, and
update the table. `MetricsId` digests (9E) must change whenever any of these bytes change.

## Licenses

All permissive, no copyleft: `rustybuzz` MIT, `ttf-parser` MIT OR Apache-2.0, `bitflags`
MIT OR Apache-2.0, `bytemuck` Zlib OR Apache-2.0 OR MIT, `smallvec` MIT OR Apache-2.0, `log`
MIT OR Apache-2.0, `libm` MIT AND (MIT OR Apache-2.0), `core_maths` MIT,
`unicode-bidi-mirroring` MIT/Apache-2.0, `unicode-ccc` MIT/Apache-2.0, `unicode-properties`
(MIT OR Apache-2.0) AND Unicode-3.0, `unicode-script` MIT OR Apache-2.0. The Unicode-3.0
component is a data-table license, compatible with the workspace's `MIT OR Apache-2.0`.

## `unsafe` audit scope

`unsafe_code = "forbid"` is a **workspace lint**: it applies to workspace members that opt in
(`[lints] workspace = true`), not to path dependencies. The vendored tree therefore is not
covered by it, and ADR-0028 records that explicitly rather than implying otherwise. Real
`unsafe` items in `src/` (comment lines excluded) at this pin:

| Crate | `unsafe` items | Nature |
|---|---|---|
| `bytemuck` | 294 | its purpose: checked POD casts, `unsafe` trait impls for primitive types |
| `smallvec` | 63 | inline storage, `MaybeUninit` handling |
| `libm` | 21 | float bit manipulation |
| `rustybuzz` | 14 | `unsafe impl bytemuck::{Pod, Zeroable}` for the glyph buffers |
| `log` | 6 | statics |
| `bitflags` | 2 | generated `unsafe impl`s (behind the `bytemuck` feature) |
| `core_maths`, `ttf-parser`, `unicode-*` | 0 | `ttf-parser` declares `#![forbid(unsafe_code)]` |

That is 400 third-party items, which is why the exception is recorded in an ADR and scoped to
"pinned, unpatched, upstream-reviewed crates" instead of being described as safe code.

## Reproducing the OQ-TXT-02 measurements

```sh
# size: shaper vs no shaper, same I/O
cd tools/oq-txt-02
cargo build --release --offline --bin shape --bin control
size target/release/shape target/release/control     # text/data/bss columns

# determinism: identical glyph dump across runs
cargo build --release --offline --bin dump
for i in 1 2 3 4 5; do ./target/release/dump /path/to/font.ttf | sha256sum; done

# no native toolchain / NDK needed
cargo build --offline --target wasm32-unknown-unknown --bin shape
```

Measured on 2026-12-19 (x86-64 host, Rust 1.97.0, `panic = "abort"`, Noto Sans Regular from
the rustybuzz bench corpus, font bytes not embedded):

| Profile | `shape` `.text` | `control` `.text` | Δ `.text` | Δ file |
|---|---|---|---|---|
| `opt-level = "z"`, fat LTO, 1 CGU | 839,160 | 278,028 | **+561,132 (+548 KiB)** | +715,064 (+698 KiB) |
| `opt-level = 3`, no LTO, 16 CGU | 1,049,192 | 329,207 | **+719,985 (+703 KiB)** | +870,792 (+850 KiB) |

See `reports/PHASE_09_9E_FOLLOWUP_REPORT.md` §3 for the decision, the alternatives, and what
this does and does not prove.
