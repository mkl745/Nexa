# Vendored desktop X11/display stack (`vendor/x11rb` …) — 13F-impl-1 (PD-46)

Phase 13F — the Linux/X11 display stack 13F-impl-1 links as **path dependencies**.
Same conventions as `vendor/text-shaper/README.md` (09 9E-impl): pinned provenance by
tarball sha256, registry→path wiring only, build-material dropped, no behavioral
source changes, permissive licenses only, and **the vendored tree is not workspace
members** (not covered by the workspace `unsafe_code = "forbid"` lint; ADR-0028 records
the posture for the shaper — identical here).

`Cargo.lock` carries **workspace path entries only**; no build anywhere (sandbox, CI,
release) fetches from crates.io. `[workspace] exclude` lists every vendored directory
below; `[workspace.dependencies]` carries the path entries consumed by
`runtime/nexa-desktop`.

## Pinned set & provenance (fetched 2026-12-31, `codeload.github.com/<owner>/<repo>/tar.gz/refs/tags/<tag>`)

| Path | Crate | Version | Upstream tag | sha256 of tarball | License |
|---|---|---|---|---|---|
| `vendor/x11rb` | `x11rb` | 0.14.0 | `v0.14.0` @ `psychon/x11rb` (e215c90b) | `f2213c5d19c7aae7c26cdcda713b55ff56bdb7bd2288dcbd4b6ff604d875cf05` | MIT OR Apache-2.0 |
| `vendor/x11rb-protocol` | `x11rb-protocol` | 0.14.0 | (same tarball) | (same) | MIT OR Apache-2.0 |
| `vendor/rustix` | `rustix` | 1.0.8 | `v1.0.8` @ `bytecodealliance/rustix` | `e37252aae81ccf4da2934e89954ef414db1395732f0ae563e53302283e348ce5` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| `vendor/linux-raw-sys` | `linux-raw-sys` | 0.9.4 | `v0.9.4` @ `sunfishcode/linux-raw-sys` | `1bce6ee20062984b775c9f289a992d76945643b5fa56f323e3750ae371466118` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| `vendor/libc` | `libc` | 0.2.168 | `0.2.168` @ `rust-lang/libc` | `6b48fe3c9edc24db64545c32b02e28b3a17b1c799e3b0c70f046481bfbd28bd4` | MIT OR Apache-2.0 |
| `vendor/errno` | `errno` | 0.3.10 | `v0.3.10` @ `lambda-fairy/rust-errno` | `9d65bd25e4e31062c494bd5e70ffd5158db55995759bfbd9f6554f560b1511cd` | MIT OR Apache-2.0 |
| `vendor/gethostname` | `gethostname` (in-tree shim) | 1.0.0 | n/a — see §Shim | n/a | MIT OR Apache-2.0 |
| `vendor/text-shaper/bitflags` | `bitflags` | 2.10.0 | (see `vendor/text-shaper/README.md`) | (see same) | MIT OR Apache-2.0 |

All permissive; no copyleft anywhere in the set. `rustix`/`linux-raw-sys` carry the
LLVM-exception branch of the Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT OR set —
same license family already accepted for the Rust compiler's own bundled crates; not a
change for this workspace's license (`MIT OR Apache-2.0`).

## Assembly-only patches applied (no behavioral/source changes)

1. **Registry → path dependencies** everywhere in the set (mirrored from the shaper's
   patch 1): x11rb's `x11rb-protocol` (already `../x11rb-protocol`), `rustix` (`../rustix`),
   `gethostname` (`../gethostname`); rustix's `bitflags` (`../text-shaper/bitflags`),
   `linux-raw-sys` (`../linux-raw-sys`, both target sections), `libc` (both target
   sections), `errno` (both target sections + the Windows-target section, now removed);
   errno's `libc`; bitflags reused verbatim.
2. **Build/dev material dropped:** `rustix` `[dev-dependencies]` removed;
   `rustix`/`errno`/`x11rb` example/bench/test/example sections removed together with the
   corresponding directories; repo-root packaging files that upstream ships in the
   shallow-cloned tarballs (`.github`, `generator`, `xcbgen-rs`, `extract-generated-code-doc`,
   `x11rb-async`, `cairo-example`, `xtrace-example`, `xkbcommon-example` for x11rb only) are
   not vendored. x11rb's own `examples/`/`tests/` and x11rb-protocol's `examples/`/`tests/`/`benches/`
   are dropped with their `[[example]]`-style manifest sections.
3. **`[build-target]` scope cut to Linux-first v1** (documented, re-addable from pinned
   upstream when porting): the `cfg(windows)` sections of `rustix` (`windows-sys` + the
   Windows `errno` entry) and the `cfg(windows)`/`cfg(wasi)`/`cfg(hermit)` sections of
   `errno` were removed so the *resolution* graph stays offline and Linux-only.
2'. **`libc`: unmodified upstream** (its own manifest is untouched; its `[dev-dependencies]`
   are not resolved because `libc` is not a workspace member).
4. **Feature sets verbatim** except as written: x11rb = default (none beyond mandatory
   deps) **+ `shm`** (F4/PD-46: the MIT-SHM *request* code paths are compiled, but impl-1
   never presents via MIT-SHM — see PD-45 item 3; `shm` is kept only so the `x11rb::protocol::shm`
   types exist for the impl-2+ owner disposition). rustix = `std, event, fs, net, system`
   (the blocking `poll` path x11rb uses; **`mm` is not enabled**).
5. **Monorepo-root LICENSE files** (`x11rb`/`x11rb-protocol`): upstream ships these crates as a
   monorepo whose member `LICENSE-*` files are **symlinks** to the repo-root license texts.
   We vendor only the member subtrees, so the four symlinks were replaced by **copies** of the
   repo-root texts (byte-identical to upstream; sha256 `cfc7749b…7233d30` APACHE,
   `a72561f4…74add5b` MIT). No wording change.
   `rustix/test-crates/` (standalone CI helper crates) was removed (build-material rule).
6. **`Cargo.lock`:** unchanged in this commit; the vendored tree enters the lock with its
   first consumer (`runtime/nexa-desktop`) in the impl slice commit — additive **path**
   entries only, zero `source =` lines added or removed.

## In-tree `gethostname` shim (documented deviation — not silent)

`x11rb` (unconditionally) requires `gethostname`. Upstream is `swsnr/gethostname.rs` on
**Codeberg** — TLS EOF from this sandbox (egress allowlist class shared with `deb.debian.org`);
crates.io is unreachable (TLS EOF); GitHub has no canonical mirror with the tags. Fetching
it was therefore **impossible**, and silently substituting was not an option.
`vendor/gethostname/` is a minimal in-tree Linux implementation of exactly the one
function `x11rb` calls: `gethostname() -> OsString`, read from
`/proc/sys/kernel/hostname` (trailing newline/NUL trimmed; `"localhost"` fallback).
Zero `unsafe`, zero network, no dependencies. Revisit (PD-46): replace with byte-identical
upstream + sha256 when a networked build or a reachable mirror exists; until then this
file is the recorded deviation for the whole 13F stack.

## What this README does NOT claim

No performance or size claim; no MIT-SHM runtime verification (not presented in impl-1);
no cross-distro claim; no Wayland claim; no text claim (PD-46: swash 0.2.11 unfetchable —
see report §F4); no a11y claim (PD-45/F6). `MetricsId` inputs (fonts/shaper) are untouched.

## Re-vendoring

Fetch the pinned tags via the URLs above, apply exactly the patches enumerated here,
`sha256sum` each tarball, and update both tables. The vendored tree must never be edited
for engine behavior; any needed upstream fix goes to upstream first.
