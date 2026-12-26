# Phase 12D Report — Security Audit, Fuzzing and Package-Lock Policy (PD-13)

> **Document status:** Phase 12D execution record (2026-12-26), built
> incrementally — one section per step commit (Hard Gate rule 5).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.3 (12D scope), §7.3 (gate
> classes), §10 (gate), §11 (handoff) — normative.
> **Decisions:** `docs/release/PHASE_12_DECISIONS.md` (PD-1 scope, PD-2 claim
> scope, **PD-13 `OQ-PKG-02`**, PD-3/PD-9 still blocked).
> **Phase 12 overall status:** `INCOMPLETE` (12E–12H not started).
> **12D primary status:** assigned in §1.

## 1. Status

**Phase 12D primary status: `PASSED_WITH_DOCUMENTED_LIMITATIONS`.**
**Phase 12 overall: `INCOMPLETE`** — 12E, 12F, 12G, 12H have not started; **no
release candidate is declared**; nothing here is a certification (§11.4).

Why not simply "PASSED": one High finding was found and fixed (F-12D-05), one
Medium finding is **deferred** because its fix needs a frozen-crate change that
PD-11 forbids (F-12D-04, parser nesting depth), and four Low/Info items are
fixed or accepted-with-owner. Every one has an owner, so the plan's gate
("no unowned finding; no open Critical; every High has a fix with regression
test") is satisfied — the limitation is F-12D-04 plus the "unverifiable here"
list in §11.3.

**Owner review (recorded 2026-12-26 in 12E, `PHASE_12_DECISIONS.md` PD-14):**
F-12D-04 was reviewed and **kept at Medium**; 12D keeps this status, PD-11 is
preserved, and the escalation below is the recorded reopen condition. The
review also corrected one premise: the front end does **not** reject deep
nesting with a diagnostic — 12E re-measured a SIGABRT (exit 134) at 600 / 2,000
/ 5,000 nesting with zero diagnostics. See `reports/PHASE_12_12E_REPORT.md`
§2.1.

**Escalation, stated plainly:** if the release owner classifies F-12D-04
(abort on ~600 nested parentheses) as **High** rather than Medium, the 12D gate
is *not* met — there is no fix (needs PD-11 freeze-lift) and no PD-3-signed
disposition — and 12D must be re-statused **BLOCKED-PD-3** until that decision
is recorded. §7.4 gives the severity argument; the call is the owner's.

## 2. Scope actually executed, and the brief's scope note

Plan §5.3 is normative for 12D and defines it as **Security audit and
fuzzing** (Master W6): unsafe/FFI inventory, boundary review, an in-tree fuzz
harness, a findings register, and workflow security. The session brief
expected "Workstream 2 (full test strategy) and/or Workstream 3 (compiler
correctness)"; the plan assigns those elsewhere:

| Workstream | Plan location | Runs in |
|---|---|---|
| WS2 Full test strategy — fuzz leg | §5.3 item 3 (R-9) | **12D (this report)** |
| WS2 Full test strategy — sanitizer matrix at scale, platform/mobile/perf legs | §5.4 (12E-1), §5.5 (12F), §5.6 (12G) | 12E/12F/12G |
| WS3 Compiler correctness, Core-debt evidence | §5.4 (12E-1; 12E-2 blocked by PD-11) | **12E** |
| WS6 Security audit (unsafe/FFI, boundaries, register, workflow security) | §5.3 items 1–5 | **12D (this report)** |

12D therefore executed plan §5.3 verbatim plus the explicitly-assigned
carry-overs: **PD-13** (`OQ-PKG-02`), the two `deny.toml` "unmaintained"
ignores, the flaky Studio localhost test, and the R-7 fuzz job that 12C routed
here. No frozen parser/sema/HIR edit, no OQ resolution other than `OQ-PKG-02`,
no new external dependency, no release declaration.

## 3. PD-13 — `OQ-PKG-02` resolved: universal optional-dependency locking

**Recorded (docs-only first commit, as instructed):**
`docs/release/PHASE_12_DECISIONS.md` **PD-13** (owner-approved, 2026-12-26)
with rationale, boundaries and revisit criteria; the register entries were
updated in place with dated notes — `docs/tooling/PACKAGE_MANAGER.md` §14 and
the §2 status row, `docs/release/KNOWN_LIMITATIONS.md` (dated 12D addendum,
superseding the Phase 11 "OPEN" wording), `docs/decisions/ADR-0044-…md`
(dated addendum; ADR status itself unchanged),
`docs/release/PUBGRUB_LICENSE_REVIEW_OQ_PKG_01.md`, and
`docs/release/SUPPORTED_FEATURES.md`. `docs/release/PHASE_12_PLAN.md` is not
edited (it is the 12A plan; the resolution is recorded in the decisions
record and the registers).

**Measured pre-decision behaviour (probe, pre-fix).** A two-run probe using
the repository's own `LocalRegistryHarness` fixture resolved a manifest with
`optdep = { registry = "local", version = "^1.0.0", optional = true }` and
`[features] extra = ["dep:optdep"]`:

| Run | Parsed lock `packages` |
|---|---|
| without features | `["app"]` |
| with `--features extra` | `["app"]` |
| "feature-invariant" | `true` — but only because the optional dependency was **never locked at all** |

**Root cause.** `compiler/nexa-pkg/src/pubgrub.rs` gates optional
dependencies on the *dependency edge's own* `features = [...]` list, not on
the active feature set: root seeding skips `dep.optional &&
dep.requested_features.is_empty()` and the transitive propagation skips
`dep.optional && !pkg_feats.contains(&dep.key)`. `requested_features` is
`dep.features` from the manifest (`lockfile_v2.rs` `collect_manifest_deps`),
so an optional dependency declared without edge features is dropped from
resolution even when its feature *is* active.

Implementation, tests and evidence follow in §4 (same milestone).

## 4. Implementation of PD-13

**Sites changed** (`compiler/nexa-pkg`, non-frozen; +16/−16 lines):

| File | Site | Change |
|---|---|---|
| `pubgrub.rs` | root seeding (`solve_pubgrub`) | removed `if dep.optional && dep.requested_features.is_empty() { continue; }` — optional root dependencies are always seeded |
| `pubgrub.rs` | transitive propagation | removed the `dep.optional && !pkg_feats.contains(key/package)` skip — optional transitive dependencies are always propagated |
| `lockfile_v2.rs` | `build_lockfile_v2` root entry | root `dependencies` now lists **all** declared dependencies (dropped `.filter(|d| !d.optional)`) |
| `lockfile_v2.rs` | `--locked` drift check (`E0816`) | `root_dep_names` includes optional dependencies, so drift detection covers the whole locked graph |

**Unchanged on purpose.** `cfg(...)`/`target_cfg` dependency gating (target
specificity is not a feature), feature *activation* math in `features.rs`
(what is compiled), the lockfile v2 format, and the public error codes
(`E0816` drift, `E0834` conflict, `E0839`). No frozen parser/sema/HIR file
touched, no new dependency.

**Regression evidence — fail-before / pass-after.**

New test file `compiler/nexa-pkg/tests/optional_dep_locking.rs` (4 tests, one
end-to-end through `resolve_project` with the repository's
`LocalRegistryHarness` fixture mirror, three at `solve_pubgrub` level):

| Test | Before the fix | After the fix |
|---|---|---|
| `root_optional_dependency_is_resolved_without_edge_features_or_active_features` | **FAIL** `left: []` | pass |
| `optional_and_required_dependency_lock_identically` | **FAIL** `left: []` | pass |
| `transitive_optional_dependency_is_resolved_even_when_its_feature_is_inactive` | **FAIL** `left: ["lib@1.0.0"]` (optional `deep` missing) | pass |
| `lockfile_is_invariant_across_feature_selection_and_locked_accepts_toggle` | **FAIL** `left: ["app"]` (optional dep absent from `nexa.lock`) | pass |

The fail-before run was produced by reverting exactly the four sites above in
place, running the new tests (`0 passed; 4 failed`), then re-applying the
patch. The end-to-end test additionally asserts that enabling the activating
feature under `--locked` does **not** set `lockfile_changed` (no `E0816`) and
that `Lockfile::to_toml()` is byte-identical with and without the feature —
the invariance property PD-13 requires, not just "the package appears".

**Behaviour change to note for users.** Locking every optional dependency can
surface a resolution error that was previously silent (an optional dependency
that is not actually available in the configured mirror/local index now blocks
resolution). This is the Cargo model and is reported with the existing solver
diagnostics rather than skipped.

**Verification run in this step.** `cargo test -p nexa-pkg` (1.97.0) — all
suites green (6/3/6/4/5/4/4 = 32 tests, including the 4 new ones);
`cargo test -p nexa --test pkg_cli` green (2/2); `cargo fmt -p nexa-pkg --
--check` clean; `cargo clippy -p nexa-pkg --all-targets` clean. The only
non-green line in the full `-p nexa-pkg` invocation is the *doctest* target,
which cannot run on the 1.97.0 toolchain because that provisioning has no
`rustdoc` binary (`could not execute process rustdoc … No such file or
directory`) — an environment limitation, not a code failure; doctests are
covered by the 1.100.1 leg (§10).

## 5. Unsafe / FFI inventory (plan §5.3 item 1)

### 5.1 Method, and the 12A overcount reconciliation

The 12A seed numbers came from textual matching. They are wrong in both
directions, so 12D replaced them with a scanner that first blanks comments
(nested, Rust rules) and string/char literals, and only then matches:

| Seed (12A, textual) | 12D measured | Why the difference |
|---|---|---|
| 87 `unsafe {` | **70** `unsafe { }` blocks | 16 hits are inside string literals (test fixtures, NIDL codegen templates that *emit* `unsafe { … }`, `nexa-sema` diagnostic text) and comments; 2 lines carry two blocks each |
| 1 `unsafe fn` | **1** `unsafe fn` + **1** `unsafe extern "C" fn` pointer *type* | `runtime/nexa-db/src/ffi.rs` `type Destructor = Option<unsafe extern "C" fn(*mut c_void)>` is a type, not an item |
| 28 `.rs` files with `extern "C"` | **11** `extern "C"` items in 4 files | the other 37 hits are strings/comments (`nexa-cbind`/`nexa-nidl` emit `extern "C"` as *text*, `nexa-sema` mentions it in diagnostics) |
| 18 lib crates without `forbid` | **16 / 36** crates with `forbid(unsafe_code)`, **4** with a scoped posture, **17** with none | see §5.3 |
| (not in 12A) | **4** `unsafe impl` | auto-trait assertions in `nexa-tls` (3) and `nexa-db` (1) |

Tooling (new, stdlib only, no new crate):

- `tools/security/unsafe_inventory.py` — scanner + gate (`--summary`,
  `--check`, `--emit`, `--doc`). `--check` fails on (a) any `unsafe` site
  missing from the baseline, (b) a stale baseline record whose site no longer
  exists, (c) a site without a valid class/disposition/reviewer note, (d) a
  per-crate `unsafe_code` lint status change, (e) a generated document that is
  out of date.
- `tools/security/unsafe_baseline.json` — the authoritative per-site record:
  one entry per site with `class` (`justified` / `bounded` / `unbounded`),
  `disposition` and reviewer note.
- `tools/security/test_unsafe_inventory.py` — 17 unit tests (comment nesting,
  raw/byte strings, char-literal vs lifetime, `extern "C"` inside a string,
  fn-pointer types, exact line numbers, and every `--check` failure mode,
  including stale/missing generated-document drift).
- `docs/release/UNSAFE_INVENTORY.md` — generated from the baseline (per-crate
  status + per-site table); CI regenerates and compares.
- CI: `.github/workflows/ci.yml` → `verify-specs-and-spikes` runs the self-test
  and the gate. A future `unsafe` block cannot land unowned.

### 5.2 Result: where `unsafe` actually is

All 87 sites are in **4 of 36 crates**:

| Crate | blocks | `unsafe fn` | `unsafe impl` | `extern "C"` | crate lint |
|---|---|---|---|---|---|
| `runtime/nexa-tls` (OpenSSL 3) — 48 sites | 42 | 1 | 3 | 2 | `#![allow(unsafe_code)]` (pre-existing) |
| `runtime/nexa-db` (SQLite 3) — 29 sites | 25 | 0 (1 fn-ptr type) | 1 | 2 | **`#![deny(unsafe_code)]`** + module-scoped `allow` (new) |
| `runtime/nexa-ui-android` (JNI) — 5 sites | 0 | 0 | 0 | 5 | **`#![deny(unsafe_code)]`** + per-fn `allow` (new) |
| `runtime/nexa-platform` (signals) — 5 sites | 3 | 0 | 0 | 2 | `#![allow(unsafe_code)]` (pre-existing) |

Every other crate (32) has zero sites. Crate-level lint posture across the 36
workspace members: **16 `forbid(unsafe_code)`**, **2 `allow`** it at crate level
(`nexa-tls`, `nexa-platform`), **2 `deny`** it with scoped module allows
(`nexa-db`, `nexa-ui-android` — both hardened in 12D), and **16 declare no
lint** (F-12D-03). `unsafe` is therefore *not* spread across the compiler: the frozen
front end (`nexa-parser`, `nexa-sema`, `nexa-hir`) contains none, which is
verified, not merely asserted.

### 5.3 Classification (per site, in `unsafe_baseline.json`)

| Class | Sites | Where / why |
|---|---|---|
| `justified` | 74 | thin system-API calls whose soundness argument is local and complete: live handle + non-null check + length/ownership documented at the site (`// SAFETY:` notes), buffers copied out before the pointer can be invalidated, `finalize`/`free` on every error path |
| `bounded` | 13 | sound only under a documented invariant: `unsafe impl Send/Sync` for `Ctx`/`TlsStream`/`Connection` (threading discipline of the wrapped C object), the `SQLITE_TRANSIENT` `-1` sentinel transmute (never called), `signal(2)` registration, and the 5 JNI entries (returned pointer valid until the next call on the thread; a panic aborts rather than unwinding) |
| `unbounded` | **0** | none |

No site uses `transmute` for data, `from_utf8_unchecked`, `get_unchecked`,
`set_len`, or manual `Box::from_raw` bookkeeping. Every `unsafe impl` has a
matching `// SAFETY:` argument and each wrapped type is single-owner
(`TlsStream` is `Send` but deliberately **not** `Sync`; `Connection` likewise).

### 5.4 Findings from the inventory

| ID | Severity | Finding | Disposition |
|---|---|---|---|
| F-12D-01 | Low | `runtime/nexa-db` and `runtime/nexa-ui-android` contain `unsafe`/`extern "C"` but declared **no** `unsafe_code` lint, so a new `unsafe` anywhere in those crates was invisible to the compiler lint. | **Fixed** in this step: `#![deny(unsafe_code)]` at the crate root, `#[allow(unsafe_code)]` only on the modules/items that need it (`conn`, `ffi`; the 5 JNI entries). `nexa-db` 3+18+9 tests and `nexa-ui-android` 9 tests green; inventory status now `deny` for both. |
| F-12D-02 | Info | `compiler/nexa-ffi` (the FFI *model* crate) had no lint despite containing zero `unsafe`. | **Fixed**: `#![forbid(unsafe_code)]`; `cargo check -p nexa-ffi` green. |
| F-12D-03 | Low | 16 crates still declare no `unsafe_code` lint (all with zero `unsafe` sites today). The frozen front end (3 crates) cannot be touched (PD-11). | **Deferred** (owner: 12H security review). Mitigation already in place: the inventory gate turns any new unowned `unsafe` into a CI failure, which is the property the lint was standing in for. |

## 6. Boundary review (plan §5.3 item 2)

Each boundary the plan names, what was actually checked in this session, and
what it rests on. "Existing suite" means 12D re-ran it as part of the workspace
run (§10) rather than writing a duplicate.

### 6.1 FFI boundaries

| Boundary | Review result |
|---|---|
| `compiler/nexa-ffi` (foreign declaration model) | Zero `unsafe`, now `#![forbid(unsafe_code)]` (F-12D-02). It *describes* boundaries (ABI descriptors, ownership, threading constraints) and executes nothing. |
| `compiler/nexa-cbind` | Zero `unsafe`, `forbid(unsafe_code)` (pre-existing). Emits C headers/source as text; no FFI call sites. |
| `runtime/nexa-ui-android` (JNI bridge) | 5 `extern "C"` entries, now behind `#![deny(unsafe_code)]` + per-function `allow` (F-12D-01). Reviewed: the returned `*const c_char` points into a thread-local scratch buffer that stays valid until the next JNI entry on the same thread (Java copies it immediately with `NewStringUTF`), interior NULs are escaped, and a panic aborts inside the `extern "C"` frame rather than unwinding across it. Contract-dependence is the residual risk; per-site note in `unsafe_baseline.json`. |
| `runtime/nexa-db/src/ffi.rs` + `conn.rs` (SQLite 3) | System `libsqlite3.so.0` via `#[link(+verbatim)]` (pinned soname, recorded in crate metadata). 28 sites reviewed in §5; handles are single-owner with free-once `Drop`, `finalize` on every error path, binds use `SQLITE_TRANSIENT` so SQLite copies immediately, and column buffers are copied out inside the same `unsafe` block that reads them. |

### 6.2 HTTP / net / TLS — certificate verification defaults (explicitly required by the plan)

| Check | Result |
|---|---|
| Is OpenSSL vendored? | **No.** `runtime/nexa-tls/src/sys.rs` declares `#[link(name = "libssl.so.3")]` + `libcrypto.so.3` (`+verbatim`) — the system library, as documented. No crypto is implemented in-tree. |
| Client verification **default** | There is **no `Default` impl** for `ClientConfig`; every construction is explicit. `ClientConfig::verifying(name)` → `VerifyMode::System` (system trust store + `SSL_set1_host` SNI/hostname verification); `with_ca_file()` → `VerifyMode::CaFile`. |
| Insecure path | `ClientConfig::insecure()` → `VerifyMode::None`, documented "loopback tests only". `grep` over the whole tree finds it **only** in `runtime/nexa-tls/tests/handshake.rs` (3 call sites) — no production caller. |
| Minimum protocol version | `TlsVersion::Tls12` in both constructors; `set_min_version` is applied and its failure is fatal (`TlsError::Configuration`), so a downgrade cannot be silent. |
| Fallback behaviour | If the host lacks OpenSSL 3, every entry point returns `TlsError::Unavailable`; the crate never silently falls back to plaintext (crate doc + construction-time checks). |
| Residual limitation | No ALPN, no session resumption, no cert hot-reload (documented; unchanged). Verification of the *server* side (`require_client_cert`) requires an explicit `client_ca` and fails closed if absent. |

### 6.3 Package resolution and archive/tar defenses

`compiler/nexa-pkg/src/archive.rs` (read, plus the existing conformance suites):
digest verification **before** extraction (`E0837`), extraction into an isolated
staging directory, and hard rejection of absolute paths, `..`/tar-slip, escaping
symlinks **and** hardlinks, special files (devices/FIFOs/sockets), plus bomb
limits (64 MiB compressed / 256 MiB uncompressed / path depth). `[sources]`
denies every registry and git source; the resolver is a clean-room PubGrub
(`OQ-PKG-01`). 12D added the optional-dependency locking semantics (PD-13, §3–4)
and one honest limitation: **universal locking can now surface a resolution
error for an optional dependency that is unavailable** — intended (Cargo model),
reported with the existing `E0834`/`E0839` diagnostics instead of being skipped.
Existing suites: `registry_conformance` 4/4, `trust_audit_revocation_security`
4/4, `manifest_security` 6/6.

### 6.4 Plugin broker (`PLUGIN_SECURITY.md` §3.2 six residual risks)

The doc names six residual risks that survive Wasm memory isolation; the review
separates what is **implemented** from what is **designed**:

| # | Risk | Status in this tree |
|---|---|---|
| 1 | Host capability-broker bugs | Implemented defence: `compiler/nexa-plugin` is `forbid(unsafe_code)` (verified in the inventory) with canonical, root-pinned path resolution and strict UTF-8/length validation; negative tests in `broker_and_sandbox_security` (6/6) cover the traversal/escape cases. Residual: the broker is Rust code reviewed by hand, not fuzzed (§7.5, F-12D-06). |
| 2 | Build-output poisoning | Implemented: generated output is tracked in the build graph and digest-logged; `nexa audit --plugins` reports what is active. Patch application routes through ADR-0009 T0–T3 gates (`E0848` for T3 / Core fences, tested). |
| 3 | `.wasm` supply-chain compromise | Designed + partially implemented: digest pinning and signature verification exist for the local index path (`trust_audit_revocation_security` 4/4); `net: []` default. Plugin *execution* is unavailable, so this cannot be exercised end-to-end. |
| 4 | Side channels / resource amplification | Designed: `max_host_calls`, `max_output_bytes`, `max_memory_bytes`, `max_wall_ms`, `max_diagnostics` defaults. Not enforced today because no Wasm engine is linked (`E0846` fail-closed) — recorded as a pre-enablement requirement, not a claim. |
| 5 | Wasmtime / OS vulnerabilities | Out of scope by decision (PD-4): Wasmtime/WASI stays out of the RC; `E0846` fails closed. `OQ-PLG-02` (no OS secondary sandbox — Landlock/seccomp) remains **OPEN** and is unverifiable here. |
| 6 | Confused deputy via Agent/LSP | Implemented: plugins cannot call `patch/apply`; edits flow through ADR-0009 gates + `E0848`; secrets are redacted at the host boundary (T6) with tests. |

### 6.5 Agent redaction and write gates (ADR-0009)

`compiler/nexa-agent` is `forbid(unsafe_code)`. The T0–T3 gate chain, `E0848`
hard blocks for `unsafe`/FFI/auth/crypto/persistence/concurrency edits, atomic
`.nexa/agent-tx/` transactions and secret redaction (`AGT_SECRET_REDACTED`,
`-32010`) are covered by the existing `protocol_security` (4/4) and agent e2e
suites, which 12D re-ran. §6.7 records the secret scan.

### 6.6 Deserialization surfaces

| Surface | Result |
|---|---|
| JSON (`nexa_http::json`) | Explicit `MAX_DEPTH = 64` (verified by a 200-deep array **and** object probe, §7.1); 3.6 M mutated inputs, no panic; parse → serialize → parse stability asserted. |
| TOML (`nexa_build::manifest::parse_manifest`) | 3.6 M mutated manifests, no panic; errors are `BuildError`s, unknown keys ignored by design. |
| NIDL (`nexa_nidl::load`) | 3.6 M mutated contracts, no panic. |
| Nexa source lexer/parser | Found and fixed F-12D-05; F-12D-04 (depth) recorded as a known limitation. |

### 6.7 Secrets handling and secret scan (verify item)

- No credential files are tracked: `git ls-files` matches **nothing** for
  `.env`/`credential`/`secret`/`*.pem`/`*.key`/`id_rsa`.
- Pattern scan over the working tree (GitHub PATs, AWS access keys, Slack
  tokens, `sk-…` API keys, PEM private-key headers) finds **3 hits, all
  synthetic fixtures inside redaction tests**
  (`compiler/nexa-agent/src/security.rs`, `tests/protocol_security.rs`,
  `compiler/nexa/tests/agent_e2e_stdio.rs`) — they exist precisely to prove the
  redactor removes them. No real credential in the tree.
- `nexa-pkg` trust/audit paths do not read ambient credentials; nothing was
  added in 12D.

### 6.8 Vendored code (`vendor/`)

`vendor/text-shaper/{rustybuzz,ttf-parser}`, `vendor/tinyvec`,
`vendor/unicode-{ident,normalization}`, `vendor/fonts`. Byte-exact upstream
pins, no `unsafe` auditing claim is made for them (they are third-party), and
their license/advisory posture is governed by `deny.toml` (reviewed in §8.1).
They are excluded from the unsafe inventory by construction (the tool scans
workspace crates only) — stated explicitly so the 87-site number is not
misread as covering third-party code.

### 6.9 Workflow security (plan §5.3 item 5)

| Check | Result |
|---|---|
| `permissions:` least privilege | Top-level `contents: read` in all three workflows (`ci.yml`, `release-gates.yml`, `android-9g.yml`); no `write` scope anywhere. |
| SHA-pinned actions | `.github/scripts/check_workflow_pinning.py` → **PASS: 0 violations, 39 SHA-pinned references, 0 local actions** (re-run in 12D). |
| `pull_request_target` misuse | Absent (the only textual occurrence is the checker's own explanatory comment). |
| Artifact handling | `release-gates.yml` uploads exactly `target/release/nexa`, `Cargo.lock`, `sbom.cdx.json`, `SHA256SUMS`, `build-info.txt` (retention 30 days) — no workspace-wide globs, so no `.env`/key material or full source tarball is published. `android-9g.yml` uploads a Gradle log, the debug APK and evidence dirs. |
| 12D addition | The docs job now also runs the unsafe-inventory self-test + gate (§5.1); no permission or trigger change was needed. |

### 6.10 Question confirmations the plan assigned to 12D

| Question | 12D finding |
|---|---|
| **`OQ-PRV-04`** — native-preview default capability grants (plan L-16: "confirm no default grant") | **Confirmed: deny-all by default.** `tools/nexa-preview/src/mocks.rs` states and implements deny-by-default: `interpreted` mode answers every external call with `UnsupportedInPreview`; `mocked` mode answers only manifest-declared mocks and otherwise returns `MockNotConfigured` — it never falls through to real I/O; `env` reads are limited to declared entries (T6). Existing tests assert both paths (`tools/nexa-preview/tests/engine_session.rs:329` `UnsupportedInPreview`, `:191` `MockNotConfigured`, `interp_core.rs:243`). No default grant exists, so the RC claim needs no change; `OQ-PRV-04` remains **OPEN** as a documentation question only (nobody wrote the default into a normative table). |
| **`OQ-PLG-02`** — OS secondary sandbox | Unchanged and unverifiable here: no Landlock/seccomp implementation exists and none is claimed; plugin execution is fail-closed (`E0846`). Recorded in the register, **OPEN**. |
| **12A `nexa fmt` comment loss** | Register entry with severity **High / RC-BLOCKER** as recorded in **PD-10**, and its 12B fix (fail-closed refusal on commented input, non-zero exit, file untouched) is the current behaviour; the comment-preserving formatter remains future work (`OQ-EDT-01` OPEN). Not re-litigated in 12D. |

## 7. Fuzzing (plan §5.3 item 3 / R-9)

### 7.1 Harness, and why it is not `cargo-fuzz`

Plan §5.3 item 3 prefers `cargo-fuzz` with a nightly CI job. Neither is
available or permissible here: no nightly toolchain is provisioned, and
`libfuzzer-sys`/`arbitrary` would be two new crates.io dependencies (forbidden;
the workspace has **zero** registry-sourced crates and builds `--offline
--locked`). 12D therefore implements the plan's stated fallback: a
**deterministic in-tree mutation harness** on stable, with no new dependency.

`compiler/nexa/tests/fuzz_mutation.rs`:

- **Deterministic** splitmix64 PRNG, fixed seeds per `(target, seed_index)`, so
  every run explores exactly the same inputs on 1.97.0 and 1.100.1.
- **6 targets** — lexer, parser, TOML manifest, NIDL, JSON, HTTP — with an
  embedded corpus and 7 mutators (byte set, insert, delete, chunk duplicate,
  truncate, whitespace, newline) plus an interesting-character alphabet
  (brackets, quotes, backslash, NUL, control chars, `é`, `🚀`).
- **Invariants, not just "does not panic":** exactly one trailing `EOF` token
  from the lexer, lexer/parser determinism across repeated parses, JSON
  round-trip stability (`parse → to_json_string → parse`), and no panic from
  HTTP query/header/body handling on arbitrary text.
- **Recorded counts:** each target prints
  `FUZZ target=… iterations=… seeds=… crashes=… skipped_deep_nesting=…` (the
  `crashes=0` field is printed only on the success path — any panic propagates
  out of the test first — so it cannot overstate a clean run); the
  default is 400 iterations × 6 seed indices × 6 targets = **14,400 cases**
  (CI cost ≈ 0.2 s), raisable with `NEXA_FUZZ_ITERS`.
- **Reproducible failures:** a crash reports `target`, `seed_index`,
  `iteration` and the exact input string.

Coverage boundary (honest): the public parse entry points are fuzzed. The HTTP
*server wire path* (`nexa_http::server::read_request`, a `BufRead` state
machine) is exercised by its integration suite, not by this loop, because it is
private and socket-driven; wiring it into a fuzz loop needs an API change that
is out of 12D scope. `unsafe`-heavy crates (`nexa-tls`, `nexa-db`) are **not**
fuzzed at all — see §6 and F-12D-06.

### 7.2 Runs recorded

| Run | Cases | Crashes | Notes |
|---|---|---|---|
| Default (`NEXA_FUZZ_ITERS=400`) | 14,400 | 0 | the CI configuration |
| `NEXA_FUZZ_ITERS=5000` | 180,000 | 0 | 2.9 s |
| `NEXA_FUZZ_ITERS=100000` (first) | 3,600,000 attempted | **1 crash found at case 87391 of seed_index 2 (lexer)** | F-12D-05, see §7.3 |
| `NEXA_FUZZ_ITERS=100000` (after the fix) | 3,600,000 | 0 | 58 s |

Both long runs were local (not CI); the numbers are reproducible by re-running
the same command, because the PRNG and corpus are fixed.

### 7.3 F-12D-05 — lexer panic on a multi-byte character after a backslash (High, **fixed**)

**Reproducer (7 bytes of payload):** the source `"unterminated str\é g`
(i.e. an unterminated string containing a backslash followed by `é`).

**Pre-fix behaviour:** process abort. The lexer's unknown-escape arm did
`self.position += 1` — one *byte* — so after a backslash the cursor stopped
inside `é` (bytes 18..20) and the panic message was:

```
thread '…' panicked at compiler/nexa-lexer/src/lib.rs:557:25:
end byte index 19 is not a char boundary; it is inside 'é' (bytes 18..20 of string)
```

**Root cause:** byte-granular cursor advance over a multi-byte scalar in
`Lexer::consume_escape`'s default arm, followed by a direct
`&self.source[start..self.position]` slice.

**Severity: High.** It violates the Phase-03 exit criterion recorded in
`docs/specification/ROADMAP.md` ("error-recovery suite never panics on
malformed/truncated inputs"), it is reachable from any source file (including
`nexa check`, `nexa build`, `nexa-lsp`), and the input is *smaller than a
one-line file*. It is not memory-unsafe and not silent, which is why it is not
Critical.

**Fix (`compiler/nexa-lexer`, not frozen):**
1. the default escape arm now advances a whole UTF-8 scalar
   (`Lexer::advance_char`);
2. every lexer slice goes through a free function `text_at(source, start, end)`
   that clamps both ends to character boundaries, so a future mid-character
   cursor bug degrades to a wrong token text instead of a crash;
3. `span()` gained a `debug_assert!` that spans land on character boundaries.

**Regression test (fail-before / pass-after):**
`nexa-lexer` unit test `multibyte_character_after_a_backslash_does_not_panic`
covers six inputs (`"…\é`, `"esc\é"`, `'\é'`, `"\\é"`, `"\λ"`, `"\🚀"`) and
asserts, for each, EOF termination, the expected diagnostic presence, and that
**every emitted span is a UTF-8 character boundary**. Run against the pre-fix
lexer it fails with exactly the panic above (verified by reverting the two
source changes and re-running); against the fixed lexer 8/8 lexer tests pass.
The three crashing inputs were also added to the fuzz corpus so the class stays
covered, and `nexa check` on such a file now reports
`E0001 unknown string escape` / `E0002 unterminated string literal` and exits
with diagnostics.

### 7.4 F-12D-04 — unbounded parser recursion aborts the compiler (Medium, deferred)

Found by direct probing (not by the mutation loop, which caps nesting depth —
see below): `nexa_parser` has **no nesting-depth limit**, so a deeply nested
expression overflows the stack, which aborts the process (not a catchable
panic).

**Reproducer:** a 1.2 KB file
`fn f() -> I32 { ((((…1…)))) }` with 600 nested parentheses; `nexa check`
prints `thread 'main' has overflowed its stack / fatal runtime error: stack
overflow, aborting`. Measured thresholds (debug build, parse **and** AST drop):

| Stack | Parses | Aborts |
|---|---|---|
| 2 MiB (Rust test thread default) | 128 levels | 160 levels |
| 8 MiB (process main thread) | 512 levels | 640 levels |

For comparison, the JSON parser in the same tree bounds nesting at
`MAX_DEPTH = 64` precisely to stop stack-exhaustion attacks, and the fuzz suite
verifies that bound (§7.1).

**Severity: Medium, and why not High.** Impact is availability only — an
abort, no memory unsafety, no data corruption, no secret disclosure; the input
must be crafted or machine-generated; and Nexa ships **no** service that
compiles untrusted source (PD-1 source-only). It does not falsify the Phase-03
"malformed/truncated input" criterion because 600-level nesting is *well
formed*. If the release owner classifies it as High, the 12D gate
("every High has a fix with regression test, or a PD-3-signed disposition")
applies and 12D must be re-statused to BLOCKED pending that decision — this is
called out explicitly in §11.

**Why it is not fixed here:** the fix is a depth counter with a diagnostic
inside `compiler/nexa-parser`, a **frozen** crate. PD-11 forbids frozen-stage
edits in Phase 12 without a separate freeze-lift ADR, and the 12D brief
repeats that. Disposition: **deferred**, owner **12E** (with a freeze-lift ADR,
same vehicle as the 12E-2 Core-debt work), recorded in
`docs/release/KNOWN_LIMITATIONS.md`. Interim mitigation for the *test suite*
only: the fuzz harness refuses to feed inputs nested deeper than 48 levels to
the Nexa targets, so a 0-crash run stays meaningful instead of aborting the
test binary (the skip counter is printed every run; it is 0 in all recorded
runs, because the mutators do not reach that depth).

### 7.5 F-12D-06 — `unsafe`-heavy crates are not fuzzed (Info, deferred)

`nexa-tls` (48 sites) and `nexa-db` (29 sites) are FFI wrappers whose bugs would
be memory-safety bugs, and they are exactly the code a fuzzer should hit. They
are not covered here: driving OpenSSL/SQLite through the public API needs a
live server/certificate fixture and a database file, and the harness must stay
hermetic and dependency-free. Disposition: **deferred**, owner 12H/12E —
`cargo-fuzz` targets for `nexa-tls`/`nexa-db` with a nightly runner, plus the
ASan/UBSan leg the plan already wants in 12E-1. Their current safety evidence
is §5.3 (per-site review) and their own integration suites.

## 8. 12B leftovers assigned to 12D

Plan §5.3 and the 12C report hand off exactly two items; both are closed here.

### 8.1 `deny.toml`: the two informational "unmaintained" ignores **kept with expiry** (reviewed)

The entries (`RUSTSEC-2026-0206` rustybuzz, `RUSTSEC-2026-0192` ttf-parser,
expiry `2027-12-25`) were reviewed rather than renewed by default:

| Question | Answer (verified in-tree) |
|---|---|
| Is a vulnerability attached? | No — `unmaintained` class only, no patched release upstream. |
| Are the crates fetched? | No. They are byte-exact vendored pins under `vendor/text-shaper/`; `[sources]` denies every registry and git source, and `Cargo.lock` has zero `source =` lines (12B/12C evidence). |
| Who depends on them? | `nexa-ui` only (`cargo tree -i rustybuzz` / `-i ttf-parser`), i.e. text shaping over fonts that ship in this repository. No untrusted font input reaches them in any build path. |
| Does `ignore` hide *future* advisories? | No. `ignore` is per advisory **id**: a new advisory for either crate still fails the gate. |
| Is the expiry real? | Yes — `cargo deny` fails once the date passes, which forces the re-review. |
| Upgrade path | `harfrust` (shaping) + `skrifa`/`read-fonts` (font parsing), both actively maintained. Recorded in `deny.toml`. |

**Disposition: accepted (keep + expiry), reviewed 2026-12-26.** The comment
block in `deny.toml` now records this review, the reasoning and the upgrade
path. Nothing was deleted and no expiry was extended.

*Limitation, stated honestly:* `cargo deny` itself is **not installed** in this
sandbox and the RustSec database is not reachable, so this review is
evidence-based (vendoring, dependency surface, per-id scoping, expiry
semantics) rather than a fresh advisory-DB run. CI's `release-gates.yml`
pinned `cargo-deny 0.22.3` job remains the executing check; `deny.toml` was
verified to parse (TOML) after the edit.

### 8.2 Flaky Studio localhost test — **root cause fixed on the test side**

12C left
`studio_l3_serve_enforces_localhost_token_csp_and_token_secrecy`
(`compiler/nexa/tests/studio_l3_cli.rs`) as flaky (25/25 passes in 12C, root
cause not yet fixed).

**Root cause (test-side, not product-side).** The wait loop accepted the first
stderr buffer that merely *contained* `http://127.0.0.1:`. A pipe read can stop
mid-line, so on a slow spawn the buffer ended inside the port number:

| Buffer fragment the loop accepted | Then |
|---|---|
| `… http://127.0.0.1:43` | `port_str.parse::<u16>()` yields **43** (valid!) → connect to port 43 → refused → panic |
| `… http://127.0.0.1:` | `port_str.parse().unwrap()` panics on `""` |

Two secondary defects made it worse: `Ok(0)` (child exited) was treated as
"read again", so a failed spawn burned the whole 5 s budget and then failed with
a misleading message; and the `KillOnDrop` guard was created *after* the loop,
so any panic in the loop leaked a live listener into the rest of the test
binary (a genuine cross-test flake amplifier).

**Fix (no assertion weakened, no product code touched):**

1. `read_studio_url_line` accepts only a **newline-terminated** line that
   carries a numeric, `u16`-parsable port *and* a non-empty token
   (`is_complete_studio_url_line`);
2. `Ok(0)` (EOF) now fails immediately with the captured stderr; `Interrupted`
   is retried; the deadline rose 5 s → 10 s only as a safety margin for the new
   "wait for the whole line" semantics;
3. `KillOnDrop` is armed before the wait, so no exit path leaks the server;
4. all five security assertions (401 without token, 200 + strict CSP with
   token, token absent from every bundle document, traversal → 404, localhost
   binding) are unchanged.

**Regression tests (fail-before / pass-after), deterministic, no sockets:**

- `studio_url_wait_ignores_a_partial_line` — feeds the same chunk sequence
  through the **pre-fix** logic (replicated inline) and the new helper: the
  old logic yields port `43` (the wrong port) and `None` when the split falls
  before the digits; the new helper yields `43210` from the complete line.
- `studio_url_wait_fails_fast_on_early_exit` — a truncated announcement
  followed by EOF must fail with "exited before announcing" instead of burning
  the timeout.

**Stability evidence:** the full `studio_l3_cli` suite (5 tests) run 20
consecutive times → 20/20 green (12C's 25/25 measurement is superseded but
consistent).

### 8.3 R-7 fuzz job routing (12C → 12D)

12C routed R-7's fuzz leg here; §7 records the harness, the four recorded runs
(14.4 k / 180 k / 3.6 M / 3.6 M cases), the one crash found and fixed
(F-12D-05) and the coverage boundary. No `cargo-fuzz` nightly job exists, and
none is claimed: R-7's fuzz item is closed as *in-tree deterministic harness
with recorded runs*, and the nightly/`cargo-fuzz` variant is the deferred
F-12D-06 item.

## 9. Findings register (12H will lift this into `docs/release/SECURITY_REVIEW.md`)

Columns follow plan §5.3 item 4: id, component, severity, impact, disposition,
owner, regression evidence. Severity vocabulary is the plan's own (compare
PD-10: "silent data loss in a user-facing command" = High / RC-BLOCKER).

The six Phase 11 plugin risks are covered in §6.4, `OQ-PLG-02` and `OQ-PRV-04`
in §6.10, and the 12A `nexa fmt` finding (PD-10, High/RC-BLOCKER, fixed in 12B
as fail-closed) is referenced rather than duplicated.

| ID | Component | Severity | Impact | Disposition | Owner | Regression evidence |
|---|---|---|---|---|---|---|
| **F-12D-05** | `compiler/nexa-lexer` | **High** | Process abort (panic) on a 20-byte source with a multi-byte character after a backslash; violates the Phase-03 "never panics on malformed/truncated input" criterion; reachable from `nexa check`/`build`/`lsp` | **Fixed** (12D) | 12D | `multibyte_character_after_a_backslash_does_not_panic` (fails on the pre-fix lexer with the exact panic, passes after); inputs added to the fuzz corpus; `nexa check` now emits `E0001`/`E0002` |
| **F-12D-04** | `compiler/nexa-parser` (frozen) | **Medium** | Stack-overflow **abort** on deeply nested expressions (~1 KB of `(`); availability only, no memory unsafety; fix needs a frozen-crate change | **Deferred** — recorded in `KNOWN_LIMITATIONS.md`; needs a PD-11 freeze-lift ADR | 12E | Measured thresholds (128/160 levels @2 MiB, 512/640 @8 MiB) + reproducer in §7.4; harness caps depth at 48 and prints the skip count |
| **F-12D-01** | `runtime/nexa-db`, `runtime/nexa-ui-android` | Low | `unsafe`/`extern "C"` without any crate-level `unsafe_code` lint, so a new block was invisible to the compiler | **Fixed** (12D) | 12D | `#![deny(unsafe_code)]` + scoped `allow`; 30 tests green; inventory status now `deny` and gate-enforced |
| **F-12D-02** | `compiler/nexa-ffi` | Info | FFI *model* crate had no lint despite containing zero `unsafe` | **Fixed** (12D) | 12D | `#![forbid(unsafe_code)]`; `cargo check -p nexa-ffi` |
| **F-12D-03** | 16 crates (3 frozen) | Low | No `unsafe_code` lint declared (all currently zero-site) | **Deferred** | 12H | Mitigated now by the inventory gate: an unowned `unsafe` fails CI |
| **F-12D-06** | `runtime/nexa-tls`, `runtime/nexa-db` | Info | The two `unsafe`-heavy FFI crates are not fuzzed; a memory-safety bug there would be found only by review | **Deferred** | 12E/12H | Needs `cargo-fuzz` + nightly plus the 12E-1 ASan/UBSan leg; current evidence is §5.3 + integration suites |
| **F-12D-07** | `runtime/nexa-db` (`Statement::prepare`) | Info | `&sql[consumed..]` slices a byte offset derived from SQLite's tail pointer; a non-char-boundary offset would panic rather than error. Unreachable in practice (SQLite only stops at ASCII statement terminators) and it would be a panic, not UB | **Accepted** (no change) | 12E (if the parser path is ever fed non-ASCII SQL prefixes) | Rationale recorded here; the char-boundary-safe pattern applied to the lexer (F-12D-05) is the template if it is ever touched |
| **F-12D-08** | `deny.toml` ignores | Info | Two unmaintained vendored text crates | **Accepted with expiry** (reviewed) | 12H | §8.1 |

**Gate check (plan §5.3):** no unowned finding (every row has an owner) · no
open Critical (none found) · every **High** has a fix **with** a regression
test (F-12D-05) · fuzz results recorded (§7.2) · secret scan clean (§6.7) · no
certification claim (§11.4).

## 10. Tests before → after, commits, gates

### 10.1 Baseline and final counts (same commands, same machine)

| Run | Command | Baseline (12C handoff) | 12D final | Delta |
|---|---|---|---|---|
| 1.97.0 | `cargo test --workspace --lib --tests --offline --locked` | **1,236 / 0 failed / 124 suites** | **1,245 / 0 failed / 126 suites** | +9 tests, +2 suites |
| 1.100.1 | `cargo test --workspace --offline --locked` (adds doctests) | 1,306 / 0 failed | see §10.2 | — |

The 1.97.0 baseline was re-measured at the start of 12D on a pristine
`5fee742` tree before any change, and matched the 12C number exactly
(`/tmp/base197.log`, `exit=0`).

The +9 tests are fully accounted for:

| New tests | Count | Where |
|---|---|---|
| PD-13 optional-dependency locking | 4 | `compiler/nexa-pkg/tests/optional_dep_locking.rs` (+1 suite) |
| Fuzz harness (mutation loop + JSON nesting bound) | 2 | `compiler/nexa/tests/fuzz_mutation.rs` (+1 suite) |
| F-12D-05 lexer regression | 1 | `nexa-lexer` unit test |
| Studio flake regression (partial line, early exit) | 2 | `compiler/nexa/tests/studio_l3_cli.rs` |

No test was deleted, skipped, or weakened; no `#[ignore]` was added. The
unsafe-inventory suite is Python (`tools/security/test_unsafe_inventory.py`,
17 tests, run by CI's docs job) and the Studio suite was run 20× consecutively
(20/20 green, §8.2).

### 10.2 1.100.1 leg

`cargo test --workspace --offline --locked` with the sandbox linker recipe
(`RUSTFLAGS` **and** `RUSTDOCFLAGS` = `-C link-self-contained=no -C linker=cc
-C link-arg=-fuse-ld=bfd`, per `docs/tooling/SANDBOX_RUST_SETUP.md` — without
the `RUSTDOCFLAGS` half the run dies building `libm` with "the self-contained
linker was requested"):

| Run | Result |
|---|---|
| 1.100.1 final | **1,315 passed / 0 failed / 162 test targets** (`exit=0`) |
| 1.100.1 baseline (12C handoff) | 1,306 / 0 failed |
| Delta | **+9** — exactly the nine new tests in §10.1; doctest counts unchanged |

Lint/format gates re-run after the last code change, with the CI scoping:

| Gate | Command | Result |
|---|---|---|
| fmt (scoped, CI policy) | `cargo fmt` over the 33 non-frozen, non-vendored crates `-- --check` | **clean** (`cargo fmt --all` is *not* clean — vendored sources stay byte-exact and the frozen front end is not rustfmt-clean by design; that is the documented 12B policy and why CI scopes the gate) |
| clippy | `cargo clippy --workspace --all-targets --offline --locked -- -D warnings` | **clean** |
| unsafe inventory | `python3 tools/security/unsafe_inventory.py --check` | **green** (87 sites, 36 crates) |
| inventory self-test | `python3 tools/security/test_unsafe_inventory.py` | **17/17** |
| `Cargo.lock` / `Cargo.toml` | `git diff` over the 12D range | **unchanged** — no new dependency, PD-7 normality preserved |

### 10.3 Commits (all on `arena/7debe82d-nexa`, pushed)

| Commit | Step | Content |
|---|---|---|
| `e46e5ee` | 1 | PD-13 decision record + register updates + report skeleton (docs only) |
| `312490f` | 2 | PD-13 implementation (universal optional-dependency locking) + 4 tests |
| `4cf15a0` | 3 | Unsafe/FFI inventory tool, baseline, generated doc, CI gate, F-12D-01/02 fixes |
| `751ef9e` | 4 | Fuzz harness (R-9) + F-12D-05 lexer fix with regression test |
| `386bd3d` | 5 | 12B leftovers: `deny.toml` review + Studio flake fix |
| `642c1b2` | 6 | Boundary review + workflow security + OQ-PRV-04 confirmation |
| `5720bac` | 7 | Register (§9), counts (§10), handoff (§11), clippy fixes in the fuzz harness |
| `debc055` | 7b | Report arithmetic corrected against `unsafe_baseline.json` (class split, per-crate totals, lint posture) |

No force-push, no history rewrite, no frozen-stage edit, no new dependency
(`Cargo.lock` unchanged — verified by `git diff --stat` on the three commits
that touch Rust code).

### 10.4 CI evidence (GitHub Actions on this branch)

| Workflow | Head | Result |
|---|---|---|
| Nexa CI (`ci.yml`: docs+links+unsafe-inventory gate, MSRV 1.97.0 fmt/clippy/tests, OQ-1 1.100.1 build/fmt/clippy/tests/doctests, interop) | `5720bac` | **success** |
| Android 9G Integration | `5720bac` | **success** (this is the head that contains **every** 12D code change) |
| Nexa Release Gates (audit, `cargo deny` with the reviewed `deny.toml`, SBOM, checksum, reproducibility) | `5720bac` | success |
| Nexa CI on `751ef9e` (step 4) | `751ef9e` | **failure** — clippy `-D warnings` on the new harness (dead helper, `manual_is_multiple_of`, unused counter); fixed in `5720bac`, re-verified green. Recorded here rather than quietly dropped. |

The docs job now executes `python3 tools/security/test_unsafe_inventory.py`
and `... --check`, so the inventory gate is live on every push and PR.

**Android 9G anomaly, resolved as a flake.** Three Android 9G runs on the
same APK sources (every one of them is a docs-only delta from `5720bac`, which
carries all 12D code):

| Run | Head | Result |
|---|---|---|
| `51914490364` | `c55b151` | **success** |
| `51914936884` | `6206a07` | **failure** |
| `51915796460` | `56bbb3b` | **success** |

The failing run stopped at "Boot emulator, install APK, launch and verify" with
`Enter did not dispatch a focused 9D on_click`, while its own log shows
`NEXA_UI_OK … focus_cmds=1` and `NEXA_PIXEL_OK api=35 … visible_pixels=3956`
(app launched, rendered, focus dispatched); the APK-build jobs and the API
26/30/31 jobs stayed green, and the identical sources passed both before and
after. Verdict: an `adb`-input **timing flake in the emulator step**, not a 12D
regression — 12D's only `nexa-ui-android` change is a semantically no-op lint
attribute pair, present in all three runs.

The run could not be re-run in place (`gh run rerun` refused it; `gh workflow
run` returns 403 for this token), so the confirmation above comes from a fresh
push rather than a retry of the red run. Handed to **12G** (owner of platform
evidence; PD-9 still blocks any device claim) as a flake-stability item. 12D
makes **no** Android claim.

Each docs-only follow-up commit on this branch (`debc055`, `c55b151`, and the
commits after them) re-ran the same workflows; Nexa CI and Release Gates were
green each time. Per-commit evidence is the Actions history for the branch.
Release Gates is where the reviewed `deny.toml` (kept ignores + expiry) is
executed against the live RustSec database — it passed, which is the executing
half of §8.1's evidence-based review.

### 10.5 Gate table (plan §5.3 "Verify")

| Verify item | Status |
|---|---|
| Inventory complete for every crate in `Cargo.toml` | **Done** — 36/36 workspace members, per-crate lint status, `--check` green |
| Each `unsafe` item has a disposition | **Done** — 87/87 sites classified + dispositioned + noted |
| Fuzz harness executed with recorded counts | **Done** — 4 runs, 14.4 k → 3.6 M cases |
| Every crash has a regression test | **Done** — the one crash (F-12D-05) has a fail-before/pass-after test; F-12D-04 is a *known limit* (abort-class, cannot be a unit test) recorded with its reproducer and thresholds |
| Secret scan over the repository | **Done** — no credential files, 3 synthetic fixtures only |
| Existing security suites re-run | **Done** — green in the workspace runs (broker 6/6, manifest 6/6, trust/audit 4/4, protocol 4/4, registry conformance 4/4, audit/query 3/3) |

## 11. Preserved OPEN questions, limits and handoff to 12E

### 11.1 Open questions: what changed and what did not

| Question | Before 12D | After 12D |
|---|---|---|
| **`OQ-PKG-02`** optional-dependency locking | OPEN | **RESOLVED by PD-13** (owner decision), recorded in `PHASE_12_DECISIONS.md`, `PACKAGE_MANAGER.md` §14, `KNOWN_LIMITATIONS.md` (dated addendum), `ADR-0044` (dated addendum, ADR status unchanged), `PUBGRUB_LICENSE_REVIEW_OQ_PKG_01.md`, `SUPPORTED_FEATURES.md` |
| `OQ-PKG-01` (PubGrub license gate) | review complete, register note | unchanged |
| `OQ-PLG-01` (Wasmtime feasibility) | reconciled in 12B | unchanged |
| `OQ-PLG-02` (OS secondary sandbox) | OPEN | OPEN — no implementation, none claimed (§6.4) |
| `OQ-PRV-04` (native-preview default grants) | OPEN, "confirm in 12D" | **confirmed deny-all by default** with test evidence (§6.10); the *documentation* question stays OPEN, no claim change needed |
| `OQ-EDT-01` (`nexa fmt` comment preservation) | OPEN (mitigated by PD-10 fail-closed) | unchanged |
| `OQ-REG-01`, `OQ-REG-02`, `OQ-ALLOC-01`, `OQ-CMP-01/02`, `OQ-AGT-02/03`, `OQ-UI-16` | OPEN | untouched |
| **PD-3 / PD-9** | BLOCKED | **still BLOCKED** — nothing in 12D resolves them; PD-3 is exactly what F-12D-04 would need if reclassified High |

### 11.2 Deferred work created by 12D (owner assignment)

| Item | Owner | Trigger |
|---|---|---|
| F-12D-04 parser nesting depth limit (+ regression test at the new limit) | 12E | needs a freeze-lift ADR (PD-11) |
| F-12D-03 `unsafe_code` lint on the remaining 16 crates (3 frozen) | 12H | when SECURITY_REVIEW is written; the inventory gate already blocks unowned unsafe |
| F-12D-06 `cargo-fuzz` targets for `nexa-tls`/`nexa-db` (+ nightly runner) | 12E/12H | with the 12E-1 ASan/UBSan leg |
| F-12D-07 defensive char-boundary slicing in `nexa-db::Statement::prepare` | 12E | only if that path is ever touched |
| F-12D-08 expiry re-review of the two `deny.toml` ignores | 12H | **2027-12-25** (cargo-deny fails automatically) |
| `nexa_http::server::read_request` in the fuzz loop | 12E | needs a test-visible parse entry point |
| Android 9G API-35 "Enter did not dispatch a focused 9D on_click" flake | 12G | 1 red / 2 green on identical sources (runs `51914936884`, `51914490364`, `51915796460`); the emulator input step needs a retry or a focus-settle wait — see §10.4 |

### 11.3 What 12D could **not** verify in this environment (do not claim it)

- **Independent external security review** — not available; nothing here is a
  third-party audit.
- **ASan/UBSan at scale** — no clang-based sanitizer run was performed; the
  plan assigns that to 12E-1.
- **Wasmtime/WASI execution** — not linked, `E0846` fail-closed (PD-4).
- **OS secondary sandbox** (`OQ-PLG-02`, Landlock/seccomp) — not implemented.
- **`cargo deny` / RustSec DB execution** — cargo-deny is not installed and the
  advisory DB is unreachable; §8.1 is an evidence-based review.
- **Android device / iOS / macOS / Windows** behaviour — unchanged from 12C
  (`BLOCKED-PD-9`).
- **`cargo-fuzz`, nightly toolchain** — not provisioned (F-12D-06).
- Any **formal certification** — none exists and none is claimed.

### 11.4 Release-claim boundaries after 12D

- 12D does **not** certify the code base. It adds: a per-site `unsafe`
  inventory with a CI gate, a deterministic fuzz harness with recorded runs, a
  findings register with owners, a reviewed `deny.toml` posture, a
  non-flaky Studio security test, and PD-13's lock semantics.
- **PD-2 wording still applies**: the claim is an ownership/borrowing checked
  safe-subset; fenced Core debts (P0.1–P1.1, `E0920`) remain explicit
  non-claims.
- The **87-site inventory is about first-party crates only**; `vendor/**` is
  third-party code governed by `deny.toml`/license review, not by this audit.
- **No performance, platform, registry, WASI, native-pixel or Android claim**
  gains evidence from 12D.

### 11.5 Handoff to 12E (compiler & runtime correctness; Core-debt verification)

1. **Reuse, do not rebuild:** `tools/security/unsafe_inventory.py --check` is
   already a CI gate; new `unsafe` needs a classified baseline entry. The fuzz
   harness (`compiler/nexa/tests/fuzz_mutation.rs`) accepts
   `NEXA_FUZZ_ITERS` for deeper local runs; add targets rather than new
   harnesses, and lift the 48-level nesting cap **only** after F-12D-04 is
   fixed.
2. **F-12D-04 is 12E's first security item.** A depth counter + diagnostic in
   the frozen parser behind a freeze-lift ADR, mirroring the JSON `MAX_DEPTH =
   64` design, then a fail-before/pass-after test at the new limit and removal
   of the harness cap.
3. **12E-1's sanitizer leg should run the same corpus.** The mutation loop is
   deterministic, so an ASan/UBSan build can replay exactly the inputs
   recorded here.
4. **`nexa-db`/`nexa-tls` need fuzz + sanitizer coverage** (F-12D-06) before any
   claim that FFI wrappers are hardened.
5. **PD-13 needs a build-perf check** whenever projects with large optional
   graphs appear: universal locking resolves every optional dependency, and the
   revisit criterion in PD-13 is measured resolution time, nothing else.
6. **Do not re-litigate PD-10's `nexa fmt` decision or resolve `OQ-EDT-01`**
   without a new owner decision; 12D recorded the finding, 12B fixed the
   behaviour (fail-closed).
7. 12H will lift §9 into `docs/release/SECURITY_REVIEW.md`; **keep the IDs
   stable** so Phase 11 findings and 12D findings can be cross-referenced, and
   keep F-12D-04's severity decision visible in the review's header.

---

*End of Phase 12D report. Phase 12 remains `INCOMPLETE`; the next milestone is
12E. No release candidate is declared.*
