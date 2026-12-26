# Rust in the Arena sandbox (no rustup, no crates.io)

This is the reproducible recipe for getting a working Rust toolchain inside the
Arena sandbox, where:

* `rustup` is **not** installed and `static.rust-lang.org` is **blocked**;
* `crates.io` and `github.com` release assets are blocked (only `github.com`,
  `codeload.github.com`, `api.github.com`, `registry.npmjs.org`, `pypi.org` and
  `files.pythonhosted.org` are reachable);
* `/tmp` is **not persisted** between chats — repeat this setup at the start of
  every new session.

The toolchains come from **PyPI wheels**. Two are available and they are
complementary:

| Option | Source | Has | Missing | Use it for |
|---|---|---|---|---|
| **1.97.0** (primary) | `arena-rust-toolchain[all]==1.97.0` | `cargo`, `rustc`, `rustfmt`, `clippy`, bundled `lld` | `rustdoc` | build, test, `cargo fmt`, `cargo clippy` |
| **1.100.1** (CI parity) | `rustc-bin==1.100.1` (+ driver/llvm wheels) | `cargo`, `rustc`, `rustdoc` | `rustfmt`, `clippy`, bundled `lld` | doctests, `cargo test` (full), matching `rust-toolchain.toml` |

Neither ships rustup, so `rust-toolchain.toml` (which pins `1.100.1`) has no
effect: cargo never switches versions by itself. Put the toolchain you want
first on `PATH`.

This repository has **zero registry dependencies** — the only external crates
(`tinyvec`, `unicode-ident`, `unicode-normalization`) are committed under
`vendor/` and referenced as path dependencies — so `cargo --offline` and even a
completely empty `CARGO_HOME` are enough. No vendoring step is needed.

---

## 1. Quick copy-paste setup (1.97.0, the one used for development)

```bash
set -euo pipefail
mkdir -p /tmp/rust-dl /tmp/arena-rust-installed /tmp/cargo-home

# 1. Fetch the toolchain wheels (≈296 MB total) from PyPI.
#    No --no-deps here: data1..data3 are extras, i.e. dependencies.
python3 -m pip download -d /tmp/rust-dl "arena-rust-toolchain[all]==1.97.0"

# 2. Unpack them; the payload is split across arena_rust_toolchain_data{1,2,3}.
cd /tmp/rust-dl
python3 -m zipfile -e arena_rust_toolchain-1.97.0-py3-none-any.whl .
python3 -m zipfile -e arena_rust_toolchain_data1-1.97.0-py3-none-any.whl .
python3 -m zipfile -e arena_rust_toolchain_data2-1.97.0-py3-none-any.whl .
python3 -m zipfile -e arena_rust_toolchain_data3-1.97.0-py3-none-any.whl .

# 3. Concatenate the parts and extract the tar.zst.
#    The payload in this sandbox is split across the data1..3 wheels above.
python3 -m pip install -q --target /tmp/pyzstd zstandard   # no system zstd here
PYTHONPATH=/tmp/pyzstd python3 - <<'PY'
import tarfile, zstandard
from pathlib import Path
parts = [f"/tmp/rust-dl/arena_rust_toolchain_data{i}/part_{i}" for i in (1, 2, 3)]
combined = Path("/tmp/combined.tar.zst")
with open(combined, "wb") as out:
    for p in parts:
        with open(p, "rb") as f:
            while chunk := f.read(1 << 20):
                out.write(chunk)
with open(combined, "rb") as f, zstandard.ZstdDecompressor().stream_reader(f) as r:
    with tarfile.open(fileobj=r, mode="r|") as t:
        t.extractall("/tmp/arena-rust-installed")
print("extracted")
PY

# 4. The payload's root directory is `prefix`.
export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH
export CARGO_HOME=/tmp/cargo-home

rustc --version    # rustc 1.97.0 (2d8144b78 2026-07-07)
cargo --version
rustfmt --version  # rustfmt 1.9.0-stable
cargo clippy --version
```

The package also ships an installer (`arena_rust_toolchain._install.install`),
but **do not rely on it for 1.97.0**: it insists on a `arena-rust-toolchain-data4`
distribution, and PyPI only publishes `data1`–`data3`, so it fails with
`Missing arena_rust_toolchain_data4`. It also needs a real `zstd` binary on
`PATH`, which this image does not have. The manual concatenation above is the
path that works; `extract.py`-style scripts and the snippet above are
equivalent.

## 2. Quick copy-paste setup (1.100.1, CI parity + doctests)

```bash
set -euo pipefail
mkdir -p /tmp/rust-dl /tmp/rust100 /tmp/cargo-home100

python3 -m pip download --no-deps -d /tmp/rust-dl \
  "rustc-bin==1.100.1" "rustc-bin-driver==1.100.1" "rustc-bin-llvm==1.100.1"

# pip install (not `zipfile -e`) because it preserves the executable bit.
python3 -m pip install -q --no-deps --target /tmp/rust100 /tmp/rust-dl/rustc_bin-1.100.1-*.whl \
  /tmp/rust-dl/rustc_bin_driver-1.100.1-*.whl /tmp/rust-dl/rustc_bin_llvm-1.100.1-*.whl

export PATH=/tmp/rust100/rust/bin:$PATH
export CARGO_HOME=/tmp/cargo-home100
# This toolchain has no bundled lld, so force the system ld.
export RUSTFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"
# REQUIRED too: rustdoc compiles doctests WITHOUT inheriting RUSTFLAGS, so
# the same linker override must be exported via RUSTDOCFLAGS or every
# doctest that links fails with "the self-contained linker was requested,
# but it wasn't found" (observed in Phase 12A on runtime/nexa-async).
export RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"

rustc --version    # rustc 1.100.1 (20ddd0171 2026-11-25)
rustdoc --version
```

Two details that cost time if you get them wrong:

* `python3 -m zipfile -e` **drops the executable bit**; use `pip install
  --target` or `chmod +x /tmp/rust100/rust/bin/*`.
* Without `RUSTFLAGS` above, linking fails with
  `the self-contained linker was requested, but it wasn't found` and then
  `collect2: fatal error: cannot find 'ld'`. The 1.97.0 package bundles `lld`
  (`prefix/lib/rustlib/x86_64-unknown-linux-gnu/bin/`), the 1.100.1 package
  does not.

## 3. Daily driver: which command to run

```bash
# Primary toolchain: build, test, format, lint (no rustdoc → no doctests).
export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH CARGO_HOME=/tmp/cargo-home
cargo build -p nexa --offline
cargo test --workspace --lib --tests          # skip doctests on purpose
cargo fmt --all -- --check
cargo clippy --workspace --all-targets
```

`cargo test --workspace` **fails** on 1.97.0 with

```
error: could not execute process `rustdoc ...`
```

because the package has no `rustdoc`. Use `--lib --tests`, or run the doc step
with the 1.100.1 toolchain (`cargo test --workspace --doc`), which is what CI
does anyway.

CI parity check (formatting and lints must be clean under 1.100.1 too):

```bash
export PATH=/tmp/rust100/rust/bin:$PATH CARGO_HOME=/tmp/cargo-home100
export RUSTFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"
export RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"
cargo build --offline -p nexa
cargo test --offline --workspace --doc
```

`rustfmt`/`clippy` are **not** part of the 1.100.1 package, so run those two with
1.97.0. The two versions agree on this workspace; if they ever disagree, CI
(1.100.1 + rustup-installed rustfmt/clippy) is the authority.

## 4. Verify the setup end to end

```bash
export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH CARGO_HOME=/tmp/cargo-home

cargo --version && rustc --version
cargo test --workspace --lib --tests      # expect: 220 tests, 0 failed
cargo build -p nexa
./examples/interop/mathkit/run.sh --check # expect: ALL INTEROP CHECKS PASSED
```

The interop example needs the system toolchain as well (all present in the
sandbox image): `cc`/`gcc` 12.2, GNU `ar`, `python3` 3.11, and `node` 22 with
headers at `/usr/local/include/node` (override with `NODE_INCLUDE=…`; the Node
leg is skipped with a note if headers are missing). No `javac`, no Android NDK,
no `wasm-tools` — that is why the JNI/Android/WASM adapters are `designed` in
`docs/interop/LANGUAGE_SUPPORT_MATRIX.md`.

## 5. Gotchas and failure modes

| Symptom | Cause | Fix |
|---|---|---|
| `error: could not execute process 'rustdoc'` | 1.97.0 package has no rustdoc | `cargo test --lib --tests`, or use 1.100.1 for doctests |
| `the self-contained linker was requested…` | 1.100.1 package has no `lld` | `RUSTFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"` |
| `error: no such command: fmt` / `clippy` | 1.100.1 package ships neither | use the 1.97.0 `PATH` for `cargo fmt`/`cargo clippy` |
| `failed to download from crates.io` | registry blocked | this repo needs none; keep `--offline` and path dependencies in `vendor/` |
| `cargo` aborts mentioning a workspace member | a member `Cargo.toml` has no `src/lib.rs` | add/fix the member before running any cargo command |
| `Permission denied` on `/tmp/rust100/rust/bin/rustc` | wheel extracted with `zipfile -e` | `chmod +x /tmp/rust100/rust/bin/*` |
| `pip: command not found` | `python3 -m pip` is always available | use `python3 -m pip …` |
| `pip download --no-deps` fetches only one small wheel | `data1..3` are *extras*, which `--no-deps` skips | download without `--no-deps`, or list all four packages |
| `unknown lint: clippy::…` under 1.97 | lint added after 1.97 | harmless locally; CI's 1.100.1 knows it |

`rustc` invoked directly (not via cargo) also needs the explicit linker flags:

```bash
rustc --edition 2024 -C link-self-contained=no -C linker=cc \
      -C link-arg=-fuse-ld=bfd hello.rs -o /tmp/hello
```

When building an archive/`staticlib` there is nothing to link, so the flags are
irrelevant there.

## 6. What is *not* installed

* `rustup`, `rustup component add`, `cargo install`, `cargo doc` (no rustdoc on
  1.97), `rust-analyzer`, `miri`;
* any crate from `crates.io` (add a dependency only by vendoring it into
  `vendor/` and referencing it as a path dependency, exactly like
  `unicode-normalization`).

## 7. Sanity checklist for a new chat

```bash
# 1. is a toolchain there at all?
ls /tmp/arena-rust-installed/prefix/bin 2>/dev/null | head

# 2. if not, run §1, then:
export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH CARGO_HOME=/tmp/cargo-home
cargo run -q -p nexa -- --version

# 3. the phase gate:
cargo test --workspace --lib --tests
cargo fmt --all -- --check && cargo clippy --workspace --all-targets
./examples/interop/mathkit/run.sh --check
```

If `/tmp` was wiped, the repository itself is still intact: `Cargo.lock`,
`vendor/`, and the examples are committed, so only the toolchain needs to be
re-provisioned.
