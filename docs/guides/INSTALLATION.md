# Installation Guide

> **Status (2026-12-26):** pre-release (0.1.0). **There are no prebuilt
> binaries, packages, or installers.** Nexa is distributed as source only
> (decision PD-1, `docs/release/PHASE_12_DECISIONS.md`) — you build it from
> this repository. Every command below was executed against the repository
> at the Phase 12H head; where execution was not possible here, the step is
> labelled **illustrative**.
> **Audience:** developers who want to build the toolchain themselves.

## 1. Requirements

| Requirement | Why | Notes |
|---|---|---|
| A C11 compiler (`cc`, `gcc`, or `clang`) on `PATH` | the Backend-0 code generator emits strict C11 and invokes the system compiler | tested with gcc 12.2 on Debian 12 |
| `ar`, `strip` | static libraries, release stripping | tested |
| A Rust toolchain | Nexa itself is written in Rust | pinned **1.100.1** (`rust-toolchain.toml`; rustc `1.100.1 (20ddd0171 2026-11-25)`); MSRV floor **1.97** (`rust-version = "1.97"`) |
| `python3` | benchmark harnesses and CI gates only — not needed for `nexa` itself | 3.11 recommended |
| `git` | source checkout; `nexa` uses git for dependency pinning in NACR snapshots | any recent version |

**No** crates.io access is required: the workspace has **zero registry
dependencies** — the only external crates (`tinyvec`, `unicode-ident`,
`unicode-normalization`) are committed under `vendor/` as path dependencies
(Phase 12C verified the lockfile is deterministic under both toolchains).
Builds work fully offline (`--offline --locked`).

## 2. Getting the source

```sh
git clone https://github.com/mkl745/Nexa.git
cd Nexa
```

Or work from the release tag/commit you intend to reproduce — the
`release notes` in `CHANGELOG.md` and `docs/release/REPRODUCIBLE_BUILDS.md`
name the revision the Phase 12 evidence applies to. (Phase 12 publishes
**source only**; there is no signed binary and no public registry.)

## 3. Building the CLI

With rustup installed, the pinned toolchain is selected automatically:

```sh
cargo build --release -p nexa
```

Without rustup (offline/sandbox), see `docs/tooling/SANDBOX_RUST_SETUP.md`,
which reproduces the toolchain from PyPI wheels. In this sandbox, Rust
1.97.0 was provisioned that way and used for all Phase 12 local checks;
the pinned 1.100.1 is what CI runs (MSRV 1.97 is gated separately).

A debug build (`cargo build -p nexa`) is enough to follow every guide in
`docs/guides/`.

### Verify the installation

```sh
./target/release/nexa doctor     # or target/debug/nexa
```

Expected output ends with `doctor: all checks passed`. The checks cover the
C compiler, archiver, strip, the host target's tier (`x86_64-unknown-linux-gnu`
is the only `verified` target), the build cache and `SOURCE_DATE_EPOCH`
default. `gdb`/`lldb`/`perf` absence is reported as **optional** warnings,
not failures.

List the supported targets (nothing here is promoted silently):

```sh
./target/release/nexa targets
```

Observed at the Phase 12H head:

```
x86_64-unknown-linux-gnu     verified       System V AMD64
aarch64-unknown-linux-gnu    experimental   AAPCS64
x86_64-pc-windows-gnu        planned        Win64
x86_64-pc-windows-msvc       planned        Win64
x86_64-apple-darwin          planned        System V AMD64 (Darwin)
aarch64-apple-darwin         planned        Apple ARM64 (AAPCS64)
aarch64-linux-android        planned        AAPCS64 (Android Bionic)
```

## 4. First project

```sh
./target/release/nexa new hello
cd hello
../target/release/nexa check       # type-check only
../target/release/nexa build       # native binary via the C11 backend
../target/release/nexa test        # package test harness
../target/release/nexa run         # build + run
```

The generated binary lands under `target/debug/x86_64-unknown-linux-gnu/`.

**Verified 2026-12-26** (sandbox, debug build): `new` → `check` →
`build` → `test` all pass; `test smoke ... ok / 1 test(s) passed`.

## 5. Installing the driver on your PATH (optional)

There is no installer; copy or symlink the built binary:

```sh
sudo install -m755 target/release/nexa /usr/local/bin/nexa
nexa --help
```

or add `target/release/` to `PATH`. This step is **illustrative** (the
sandbox used the full path throughout).

## 6. What is deliberately NOT part of installation

- No Android SDK/NDK is needed to build the CLI. Cross-compiling the
  Android UI runtime is a separate, emulator-verified path — see
  `docs/guides/ANDROID_TUTORIAL.md` (emulator-only; no device claim).
- No Node/Python headers are needed except for the interop examples
  (`examples/interop/mathkit/`) — those legs skip gracefully when headers
  are absent.
- No registry access, signing identity or release credentials are needed or
  used. Phase 12 performs no publication.
- Prebuilt artifacts, checksums of *published* releases and SBOM of a
  *release* do not exist, because no release artifact has been published
  (see `docs/release/REPRODUCIBLE_BUILDS.md` for the CI-only evidence
  bundle and the exact statement of what is and is not produced).

## 7. Uninstalling

Delete the binary (if you copied one) and the build cache:

```sh
sudo rm /usr/local/bin/nexa        # if installed in §5
rm -rf ~/.cache/nexa               # build cache
```

**Unverified here** — no install step is performed by the guides, so there
is nothing to undo beyond the two lines above.

## See also

- `docs/guides/QUICK_START.md` — the five-minute tour
- `docs/guides/TROUBLESHOOTING.md` — common failures and exact messages
- `docs/tooling/CLI.md` — the full CLI reference
- `docs/release/SUPPORTED_FEATURES.md` — what the source-only RC claims
