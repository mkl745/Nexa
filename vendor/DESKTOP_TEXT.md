# Vendored desktop text stack (`vendor/swash` …) — 13F-impl-2 (PD-46 amendment)

Phase 13F — the swash text stack 13F-impl-2 links as **path dependencies**. Same
conventions as `vendor/text-shaper/README.md` (09 9E-impl) and `vendor/DESKTOP_X11.md`
(13F-impl-1): pinned provenance (commit SHA or tag; never a floating branch), registry→path
wiring only, build-material dropped, no behavioral source changes, permissive licenses only,
and **the vendored tree is not workspace members** (not covered by the workspace
`unsafe_code = "forbid"` lint; ADR-0028 shaper precedent, confirmed by
`tools/security/unsafe_inventory.py` `SOURCE_ROOTS = ("compiler", "runtime", "backend", "tools")`).

`Cargo.lock` carries **workspace path entries only** (additive; zero `source =` lines added);
no build anywhere (sandbox, CI, release) fetches from crates.io or any registry.
`[workspace] exclude` lists every vendored directory below; `[workspace.dependencies]`
carries the path entries consumed by `runtime/nexa-desktop`.

## Provenance rules (owner-mandated, PD-46 amendment 2026-12-31)

For each vendored crate: source URL (exact), commit SHA **or** tag (a branch name alone is
never sufficient; snapshots pin the full commit SHA, which is immutable), download date,
sha256 of the downloaded tarball, sha256 of the vendored tree (post-extraction, post-wiring;
method below), SPDX license. Downloads: 2026-12-31 from `codeload.github.com`
(`github.com`/`api.github.com`/`codeload.github.com` reachable; crates.io and Codeberg
remain TLS-EOF/unreachable and are used nowhere).

**Codeload gzip is not byte-stable across time** (a re-download of the identical swash
snapshot on 2026-12-31 hashed `68c5c3d4…` vs `8498e70b…` recorded earlier that day), so tarball
sha256 is recorded **with its download date and is informational**; identity is pinned by
**commit SHA/tag + vendored-tree digest**. Cross-check that worked: `Lokathor/bytemuck` tag
`v1.23.2` re-downloaded 2026-12-31 hashed `b7304333667ebc62dc294f33cc0c7b6fc48735adf1d43bcf7b512ae6442afefd`,
byte-identical to the 9E record.

**Vendored-tree digest method:** `LC_ALL=C find . -type f -print0 | LC_ALL=C sort -z |
xargs -0 sha256sum | sha256sum`, run inside the crate directory (sorted file list →
per-file sha256 → digest of that stream). Deterministic across machines.

## Pinned set & provenance (fetched 2026-12-31)

| Path | Crate | Version | Upstream pin | Source URL | Tarball sha256 (downloaded 2026-12-31) | Vendored-tree digest | License |
|---|---|---|---|---|---|---|---|
| `vendor/swash` | `swash` | 0.2.11 | commit `4c467b703f42968ff7a5297c288a5fcba7a95e37` (branch `main`; **no tags beyond v0.2.6 exist upstream**) | `https://codeload.github.com/dfrg/swash/tar.gz/4c467b703f42968ff7a5297c288a5fcba7a95e37` | `68c5c3d4ca693f197d97bd2b22d08d9e94678ce4810bbf0cb240104d7c34b0c5` | `ae12866c9438a8fd7a2798384131c43e6bec755cd7e24b86cad829593efa1a45` | Apache-2.0 OR MIT |
| `vendor/zeno` | `zeno` | 0.3.3 | commit `334a74a79a7ea67f5cf4bbda6479e199f21b08b6` (branch `main`; no tags upstream) | `https://codeload.github.com/dfrg/zeno/tar.gz/334a74a79a7ea67f5cf4bbda6479e199f21b08b6` | `f12a6d2d47e694d116109d48a77e458a6282f70566e3743d12b7e8565e4b5b88` | `d3f094ea2d68d59a3a051e24fca14c08a49f00092c604afcbb763502fd09fffd` | Apache-2.0 OR MIT |
| `vendor/yazi` | `yazi` | 0.2.2 | commit `e5af2b6218ad549fdf0ba9d780075c671dea01bb` (branch `main`; no tags upstream) | `https://codeload.github.com/dfrg/yazi/tar.gz/e5af2b6218ad549fdf0ba9d780075c671dea01bb` | `d73fd89c94d2601123786bbb31428a12619e9d63ec3c9ec83e8506555a66a11e` | `b30a5f721f2d9ee5dbb4fbe5d05f4f0ad7528a942f63b969d9eeb653738bbb5d` | Apache-2.0 OR MIT |
| `vendor/skrifa` | `skrifa` (incl. `generated/` verbatim) | 0.50.0 | tag `skrifa-v0.50.0` → commit `73fab6938e44c6bd9f3afe2f4eda1cd66a603eec` (`googlefonts/fontations`) | `https://codeload.github.com/googlefonts/fontations/tar.gz/refs/tags/skrifa-v0.50.0` | `e5b3ded258a6ee832b00bc3a9e2321b7983260a5eed39651866a02f942a95d12` | `b729ac036e5e6fa2acdffe0a7940c56e017f9218b3de97e30247f19ab96e0366` | MIT OR Apache-2.0 |
| `vendor/read-fonts` | `read-fonts` | 0.47.0 | (same tag, same tarball — `read-fonts/` subtree + `generated/` + `data/` kept verbatim; `include!()` targets) | (same) | (same) | `47812275a9561fa334b52707558eab71fe2f710165f204015595d0b92ad06045` | MIT OR Apache-2.0 |
| `vendor/font-types` | `font-types` | 0.12.7 | (same tag, same tarball — `font-types/` subtree) | (same) | (same) | `fd7507cdb0cb215e5e85ae171e61e11f51dc504f6a0788d95f4ae8f179ab900c` | MIT OR Apache-2.0 |
| `vendor/yoke` | `yoke` | 0.8.4 | commit `6628de5c83dedb5251493d4699743412700073e3` (`unicode-org/icu4x` `main`; `utils/yoke/` subtree) | `https://codeload.github.com/unicode-org/icu4x/tar.gz/6628de5c83dedb5251493d4699743412700073e3` | `216524324199ac1e833f66f0ba40707ab2f340ed3beb1d675ede469641493c7b` | `797d43fb4117ee7142b32958035c3b6b249fc376bda0f08d86677dbb313e9f25` | Unicode-3.0 |
| `vendor/yoke-derive` | `yoke-derive` | 0.8.4 | (same commit, same tarball — `utils/yoke/derive/` subtree) | (same) | (same) | `9c9faea6747bd40dd15fda8a2888dcf54dd306450e4bfce1cd7ad851bcbd91d2` | Unicode-3.0 |
| `vendor/zerofrom` | `zerofrom` | 0.1.8 | (same commit, same tarball — `utils/zerofrom/` subtree) | (same) | (same) | `422a597607d3688db05f0baa5b796c871bae48aa5afbda94af9943480c91d783` | Unicode-3.0 |
| `vendor/zerofrom-derive` | `zerofrom-derive` | 0.1.8 | (same commit, same tarball — `utils/zerofrom/derive/` subtree) | (same) | (same) | `11b58523f13218aa22271cff366aef7691637be4a4c82b313893cf12f8f0bba4` | Unicode-3.0 |
| `vendor/stable_deref_trait` | `stable_deref_trait` | 1.2.0 | tag `1.2.0` → commit `66f9d8a15b7209c45f58edee6c1b6bb497b7bd31` | `https://codeload.github.com/Storyyeller/stable_deref_trait/tar.gz/refs/tags/1.2.0` | `b33b27cfba7c14b8f6579a37a463ad68bc8d8b1906744a0010f441b712820903` | `b25931d8b44e7545a4a94c8b9ede70c4c1eae2eab0b99ca307618816e4ce9968` | MIT OR Apache-2.0 |
| `vendor/synstructure` | `synstructure` | 0.14.0 | commit `30cfafe36e42405e717a8e55da042a2835a698d7` (`mystor/synstructure` `main` == `version_0.14`; no tags upstream) | `https://codeload.github.com/mystor/synstructure/tar.gz/30cfafe36e42405e717a8e55da042a2835a698d7` | `23e715ce9e58297aa0ba1e6a05c4ff5fb1ab34e8e4df8100a92883790850d866` | `29a387ec37fdfb2e89c41fc4107c324482f69ec96fc189e49bcec932c5067518` | MIT |
| `vendor/proc-macro2` | `proc-macro2` | 1.0.113 | tag `1.0.113` | `https://codeload.github.com/dtolnay/proc-macro2/tar.gz/refs/tags/1.0.113` | `7cde755eb651d630794f4a41c7b11dbdc927d3e78951fa63429ecf926e904da6` | `72522ab300877e5e4209612865e8ed93a6616326f8ad47cf503b83795370326c` | MIT OR Apache-2.0 |
| `vendor/quote` | `quote` | 1.0.47 | tag `1.0.47` | `https://codeload.github.com/dtolnay/quote/tar.gz/refs/tags/1.0.47` | `1802670ff3f948750ac2c0ae235cff5ba89599ca4b5a1bd0b1896073dc0d7f6c` | `8bb08af55241da3a8a7d125f22ce3914350646c6fa365b86372dc0525d7709b9` | MIT OR Apache-2.0 |
| `vendor/syn` | `syn` | 3.0.14 | tag `3.0.14` | `https://codeload.github.com/dtolnay/syn/tar.gz/refs/tags/3.0.14` | `d66a9126359163be3d745b91e3990cb4a0d671009a636406578d069401402b99` | `9e400a21c888e169a73ac02afdaf7a75b8ca0c8ec31d8acfc2028c2c9e5ce3ff` | MIT OR Apache-2.0 |
| `vendor/syn-2` | `syn` | 2.0.119 | tag `2.0.119` (bytemuck_derive's floor is `syn 2.0.1`; the icu4x line uses syn 3 — both are carried, distinct lock entries) | `https://codeload.github.com/dtolnay/syn/tar.gz/refs/tags/2.0.119` | `78ca3ac05ace2c8259e2d6471df35bd3a82f04ca298ed31ffbf040944818d879` | `f398d6d5db2c25a1bd5eeeff67a92213729633f8d5dd5c8b16b27f4272fe072c` | MIT OR Apache-2.0 |
| `vendor/foldhash` | `foldhash` | 0.2.0 | tag `v0.2.0` | `https://codeload.github.com/orlp/foldhash/tar.gz/refs/tags/v0.2.0` | `99de2b5cd5f9f4886e0efa5f16dd315421d4890aa7c410afb2320b24858e2df6` | `839cd91ee8542f46eb6e69a160ca4e1c8f8d7d619b9fd28ce6948515d2d5eabc` | Zlib |
| `vendor/once_cell` | `once_cell` | 1.21.4 | tag `v1.21.4` | `https://codeload.github.com/matklad/once_cell/tar.gz/refs/tags/v1.21.4` | `1e95519b6f94480397134ccee47f1b74df0ee5136164ea9c1645613e5c164db1` | `43830be056dc112b0cfd5eb076b85bf2afd25a069aa26685007dff14f69d64ef` | MIT OR Apache-2.0 |
| `vendor/text-shaper/bytemuck/derive` | `bytemuck_derive` | 1.10.1 | tag `v1.23.2` (same tarball as the 9E `bytemuck 1.23.2` vendor; `derive/` member **added verbatim**, see patches) | (same as `vendor/text-shaper/README.md`) | `b7304333667ebc62dc294f33cc0c7b6fc48735adf1d43bcf7b512ae6442afefd` | `2ea22a6e544cfd5ca021c5dad77b44571f845cf2ba77fea89da5b7bb80864b2c` | Zlib OR Apache-2.0 OR MIT |

Consumed from the pre-existing vendored trees unchanged: `smallvec 1.13.2`, `bytemuck 1.23.2`,
`core_maths 0.1.1`, `libm 0.2.11`, `unicode-ident 1.0.12` (all `vendor/text-shaper/` /
`vendor/unicode-ident/`; see `vendor/text-shaper/README.md`).

All licenses permissive; **no copyleft anywhere in the set**. Unicode-3.0 (icu4x line) and Zlib
(`foldhash`) were accepted by the owner 2026-12-31 (PD-46 amendment).

## Assembly-only patches applied (no behavioral/source changes)

Same rules as `vendor/DESKTOP_X11.md` (registry→path wiring only; build-material dropped):

1. **Registry → path dependencies** everywhere in the set; feature sets verbatim except as
   written below (`swash` keeps default `std`+`scale`+`render`; `zeno` keeps `eval`+`std`;
   `syn` keeps default + `fold`/`visit` where the derives request them; `bytemuck` keeps the
   9E manifest untouched; `bytemuck_derive` keeps `Zlib OR Apache-2.0 OR MIT` verbatim).
2. **Build/dev material dropped:** `[dev-dependencies]`, `[[bench]]`/`[[example]]`/`[[test]]`
   sections and their directories, fuzz/codegen/dev tooling subtrees, nested `[workspace]`
   tables (syn, quote, proc-macro2, once_cell, synstructure), `[lints] workspace = true`
   (icu4x crates), `[package.metadata.{playground,cargo-all-features}]`, `[patch.crates-io]`
   (proc-macro2), `[profile.release]` (foldhash), `[target.'cfg(not(miri))'.dev-dependencies]`
   (syn ×2), `cfg(wasm)` dev-deps (yazi), `cfg(windows)`/wasi/hermit dependency sections were
   not present in this set (none carried them).
3. **Workspace-inherited manifest keys resolved** to upstream-workspace concrete values:
   icu4x (`license = "Unicode-3.0"`, `repository = "https://github.com/unicode-org/icu4x"`,
   `authors = ["The ICU4X Project Developers"]` where inherited); fontations
   (`rust-version = "1.85"`, `edition = "2021"`, `license = "MIT OR Apache-2.0"`,
   `repository = "https://github.com/googlefonts/fontations"`).
4. **Registry deps that cannot resolve offline were not carried**: `serde`/`serde_derive`
   (font-types, read-fonts — `serde` feature dropped with the dep), `serde_json`,
   `parking_lot_core`/`portable-atomic`/`critical-section` + the matching once_cell features
   (`parking_lot`, `portable-atomic`, `critical-section`, `atomic-polyfill`),
   `syn-test-suite` (syn `test` feature dropped), `criterion`/`hashbrown`/`uuid`/`rand`
   (foldhash dev). None of these is reachable from the enabled feature set; Linux path only.
5. **`vendor/text-shaper/bytemuck/derive/` added** — assembly completion of the 9E
   `bytemuck 1.23.2` vendor, which had omitted upstream's `derive/` member. The member is
   copied verbatim from the same `v1.23.2` tarball (sha256 above); no file of the existing
   bytemuck tree is altered. `font-types`' `bytemuck = ["dep:bytemuck"]` path enables
   `bytemuck` with `derive`+`min_const_generics`, which requires it.
6. **Two `syn` copies** (`vendor/syn` = 3.0.14, `vendor/syn-2` = 2.0.119) are both required:
   the icu4x line (`yoke-derive`, `zerofrom-derive`, `synstructure`) uses syn 3;
   `bytemuck_derive 1.10.1` floors at syn `2.0.1`. Distinct lock entries; both wired by path.
7. **Feature sets verbatim** except: `once_cell` drops the `parking_lot`/`portable-atomic`/
   `critical-section`/`atomic-polyfill` features (deps removed per item 4); `read-fonts`
   drops `serde` (per item 4); `font-types` drops `serde` (same).
8. **No build script invokes a C compiler** (proc-macro2/quote/syn ship build.rs for cfg
   detection only); no C/C++ is built anywhere in this set.

**Verification at pin (1.97.0 PyPI wheels, `--offline`):** `cargo check --offline -p nexa-desktop`
resolves the closure with zero network access; `cargo tree --offline -p nexa-desktop` reproduces
exactly the set above plus the pre-existing 9E/x11 trees; `tools/security/unsafe_inventory.py
--check` unchanged (106 sites / 39 crates; `vendor/` not a scanned root).

## What this README does NOT claim

No performance or size claim; **no pixel-parity or text-rasterization parity claim of any kind**
(ADR-0063/PD-38: ink does not match Android/web); no complex-script (Arabic/Devanagari/Thai/
Hebrew) support (F3 default: labelled placeholder); no BiDi/RTL claim; no emoji/CJK claim;
no AT-SPI/ATK claim; no font-substitution posture of any kind (missing/drifted face ⇒ startup
error). The `metrics_id`/`ShapedText` machinery is unchanged (ADR-0063 §9).

## Revisit criterion (owner-mandated, PD-46 amendment)

If a crates.io-capable environment exists later, verify the pinned `swash` snapshot commit
against the crates.io-published `swash 0.2.11` (and `zeno 0.3.3`/`yazi 0.2.2` likewise) or
record the divergence in `docs/release/PHASE_13_DECISIONS.md`; until then this GitHub pin stands.

## Re-vendoring

Fetch the pinned URLs above (never a floating branch — snapshot URLs carry the full commit
SHA), apply exactly the patches enumerated here, recompute the vendored-tree digests with the
method above, and update both tables plus `docs/release/PHASE_13_DECISIONS.md` (PD-46). The
vendored tree must never be edited for engine behavior; any needed upstream fix goes upstream
first.
