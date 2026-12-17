# ADR-0017: Toolchain policy — pinned channel 1.100.1, MSRV floor 1.97, dual-toolchain CI

- **Status:** Accepted
- **Date:** 2026-12-17
- **Related:** ADR-0001 (implementation language), ADR-0013 (toolchain
  provisioning), ADR-0016 (Phase 08 deviations)
- **Supersedes:** nothing. **Clarifies:** what `rust-toolchain.toml` and
  `[workspace.package] rust-version` each mean.

## Context

Phase 08 was implemented in a sandbox whose only obtainable toolchain was
`rustc 1.97.0`, while the repository pins `1.100.1` in `rust-toolchain.toml` and
declares `rust-version = "1.97"` in `Cargo.toml`. Every Phase 08 test and
benchmark therefore ran on 1.97.0, and two artefacts of that gap were visible:

1. `cargo clippy --workspace --all-targets -- -D warnings` **failed** on 1.97.0:

   ```text
   error: unknown lint: `clippy::chunks_exact_to_as_chunks`
      --> compiler/nexa-codegen/src/sha256.rs:199:17
       |
   199 |         #[allow(clippy::chunks_exact_to_as_chunks)]
       |                 ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
       = note: `-D unknown-lints` implied by `-D warnings`
       = help: to override `-D warnings` add `#[allow(unknown_lints)]`
   ```

2. `cargo test --doc` cannot run at all: the 1.97.0 installation in the sandbox
   has no `rustdoc` binary (`/tmp/arena-rust-installed/prefix/bin` contains
   `cargo`, `cargo-clippy`, `cargo-fmt`, `clippy-driver`, `rustc`, `rustfmt`).

Evidence that the lint is real on the pinned toolchain: in
`rust-lang/rust` at tag `1.100.1`,
`src/tools/clippy/clippy_lints/src/methods/mod.rs` declares
`pub CHUNKS_EXACT_TO_AS_CHUNKS` (group `style`, message *"using `chunks_exact`
with constant when `as_chunks` is more ergonomic"*) and
`src/tools/clippy/clippy_lints/src/methods/chunks_exact_to_as_chunks.rs`
implements it. Because it is a `style` lint it is on by default, so the two
`#[allow]`s in `compiler/nexa-build/src/lockfile.rs:386` and
`compiler/nexa-codegen/src/sha256.rs:199` are meaningful there, not cargo-cult.

## Decision

1. **`rust-toolchain.toml` stays pinned to `1.100.1`. It is the source of truth.**
   The file is how developers, CI and `rustup` select the compiler; CI already
   asserts `rustc --version | grep -q 1.100.1`. The pin is not lowered to match a
   constrained environment.

2. **`rust-version = "1.97"` is the MSRV floor, a different concept.** The code
   must also build and lint cleanly on 1.97.0, because that is the oldest
   compiler the project claims to support. Phase 08 code was written to that
   floor: no 1.98–1.100 language features, no dependency on newer lints.

3. **CI runs both toolchains** (see "CI impact"). Full surface, including
   doc-tests, runs on 1.100.1; fmt + `clippy -D warnings` + unit/integration
   tests run on 1.97.0.

4. **Both `#[allow]`s get an `#[allow(unknown_lints)]` companion.** `rustc`
   itself recommends this in the error above. The pair is correct on both ends of
   the range:

   | Toolchain | `clippy::chunks_exact_to_as_chunks` | Result |
   | --- | --- | --- |
   | 1.100.1 (pinned) | exists, `style`, on by default | suppressed by the second `#[allow]` |
   | 1.97.0 (MSRV) | unknown | the `unknown_lints` warning is suppressed by the first `#[allow]` |

   No `#[cfg_attr]` version gate is possible or needed: Rust has no stable
   `cfg` for the compiler version, and a `rustversion`-style proc macro is not
   available offline. The two-attribute form is the whole fix.

   After the change, `cargo clippy --offline --workspace --all-targets -- -D warnings`
   on 1.97.0 exits 0 (verified in this session).

## Alternatives considered

* **Lower the pin to 1.97.0.** Rejected: it would drop the compiler CI is
  verified against and silently remove every lint added in 1.98–1.100, and it
  would make the sandbox's limitation into a project-wide ceiling. A constrained
  development environment should not downgrade the project.
* **Raise `rust-version` to 1.100.1 (single toolchain).** Rejected for now:
  Phase 08 code demonstrably builds on 1.97.0, and raising the floor forces every
  downstream user onto a newer compiler for no benefit. Revisit if a future
  phase genuinely needs a 1.98+ feature.
* **Single toolchain: 1.97.0 everywhere.** Rejected: loses doc-tests entirely in
  this environment and contradicts the pin.
* **`#[cfg_attr(<version>)]` gating of the lint attribute.** Rejected: no stable
  version `cfg` exists; the two-`allow` form is simpler and provably works on
  both ends.
* **Delete the `#[allow]`s.** Rejected: the lint fires on 1.100.1 and would turn
  the pinned CI red.

## CI impact

`.github/workflows/ci.yml` gains one job and one explicit step:

```yaml
  msrv-floor-1.97:
    name: MSRV floor (1.97.0): fmt, clippy -D warnings, unit+integration tests
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@master
        with:
          toolchain: "1.97.0"
          components: rustfmt, clippy
      - name: Verify MSRV toolchain
        run: rustc --version | grep -q "1.97.0"
      - name: Format, lint and test on the MSRV floor
        run: |
          cargo fmt --all -- --check
          cargo clippy --workspace --all-targets -- -D warnings
          cargo test --workspace --lib --tests
```

and the existing `rust-toolchain-gate` (1.100.1) job keeps
`cargo test --workspace` but makes the doc-test requirement explicit:

```yaml
      - name: Doc-tests (pinned toolchain has rustdoc)
        run: cargo test --workspace --doc
```

Rationale for `--lib --tests` in the MSRV job: doc-tests are a documentation
contract checked where `rustdoc` exists (the pinned toolchain). Running them in
both jobs doubles the wall time for no extra signal.

## Doc-test carry-over

* **Command:** `cargo test --workspace --doc` (CI: 1.100.1 job, step above).
* **Why it is a carry-over:** `rustdoc` is absent from the 1.97.0 sandbox, so in
  this workspace `cargo test --doc` errors out before compiling anything.
* **Inventory (workspace crates, not `vendor/`):** exactly two Rust doctests
  exist — `runtime/nexa-runtime-core/src/lib.rs:30-43` and
  `runtime/nexa-async/src/lib.rs:41-54`. Every other fenced block in a doc
  comment is tagged `text`, `toml` or `nx` and is not compiled by `rustdoc`.
* **Expected failures: none.** Both examples are mirrored verbatim as
  integration tests (`runtime/nexa-runtime-core/tests/doc_example.rs`,
  `runtime/nexa-async/tests/doc_example.rs`) and both pass, so the doctests are
  expected to pass on 1.100.1 as well. If they ever diverge, the mirror is what
  fails first, in this environment.
* **Sub-milestones affected:** 8A (`nexa-runtime-core`) and 8B (`nexa-async`).
  8C–8H contribute zero doctests.

## Revisit criteria

* A phase needs a language/library feature stabilised after 1.97 → raise
  `rust-version` and drop the MSRV job (and the `unknown_lints` companions).
* The pinned channel moves (e.g. 1.101+) → re-verify both jobs and re-check
  whether `chunks_exact_to_as_chunks` still exists; if it is removed, delete both
  attributes.
* `rustdoc` becomes available in the development sandbox → run
  `cargo test --workspace --doc` locally and delete the mirror tests if they
  prove redundant.
* A second toolchain pin appears (e.g. a nightly-only experiment) → extend this
  ADR rather than adding a third silently.
