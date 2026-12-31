# Nexa Package Manager Design (Phase 11 — Workstream 5, normative)

> **Document Status:** Phase 11E local client/resolver/audit/query implemented (2026-12-25); Phase 11G W6 local registry protocol conformance harness (`compiler/nexa-pkg/src/conformance.rs`) and `nexa audit --plugins` audit-log summary implemented (2026-12-26). Normative contract for Phase 11 sub-milestones 11E & 11G (`compiler/nexa-pkg` + additive `compiler/nexa-build` extensions + `nexa fetch|update|vendor|audit|query|plugin`). **No public registry deployment or remote package publishing exists.**
> **Decisions:** [ADR-0006](../decisions/ADR-0006-runtime-profile-architecture.md), [ADR-0010](../decisions/ADR-0010-query-based-incremental-compilation.md), [ADR-0015](../decisions/ADR-0015-package-resolver-and-mirror-format.md), [ADR-0044](../decisions/ADR-0044-package-lockfile-v2-and-registry-trust-model.md).
> **Related Specs:** [PROJECT_MANIFEST.md](PROJECT_MANIFEST.md), [BUILD_SYSTEM.md](BUILD_SYSTEM.md), [CACHE_DESIGN.md](CACHE_DESIGN.md), [REGISTRY_SECURITY.md](REGISTRY_SECURITY.md), [PLUGIN_SECURITY.md](PLUGIN_SECURITY.md), [MODULE_SYSTEM.md](../specification/MODULE_SYSTEM.md), [COMPATIBILITY_STRATEGY.md](../specification/COMPATIBILITY_STRATEGY.md), [SECURITY_MODEL.md](../specification/SECURITY_MODEL.md), [CLI.md](CLI.md).
> **Report:** `reports/PHASE_11_11A_DESIGN_REPORT.md`.

---

## 1. Scope, alignment, and honest current repository audit

### 1.1 What this document defines

This document specifies the **Nexa Package Manager** (Phase 11 Workstream 5), aligned with [ADR-0015](../decisions/ADR-0015-package-resolver-and-mirror-format.md), [PROJECT_MANIFEST.md](PROJECT_MANIFEST.md), [BUILD_SYSTEM.md](BUILD_SYSTEM.md), and [MODULE_SYSTEM.md](../specification/MODULE_SYSTEM.md). It defines all 11 required elements:

1. Package metadata (§2)
2. Version resolution — PubGrub CDCL solver (§3)
3. Lockfile evolution — `nexa.lock` v2 (§4)
4. Integrity and checksum validation (§5)
5. Dependency graph & introspection (§6)
6. Local package development & workspaces (§7)
7. Package features (§8)
8. Platform constraints & `cfg` dependencies (§9)
9. Optional dependencies (§10)
10. License metadata (§11)
11. Security metadata & audit (§12)

Plus CLI commands, diagnostic codes (`E0833`–`E0849`), license gate for PubGrub, and acceptance criteria (§13–§15).

### 1.2 Honest audit of current implementation in the repository (2026-12-25)

| Capability | Implemented in Phase 11E (verified) | Remaining boundaries / non-goals |
|---|---|---|
| Manifest parsing (`nexa.toml`) | `compiler/nexa-build/src/manifest.rs`: additive schema-1 extensions (`license` / `license-file`, `repository`, `authors`, `description`, `nexa-compat`, `min-publish-age`, `[target.'cfg(...)'.dependencies]`, `[patch]`, `[registries]`, `[permissions]`, `[security]`), diagnostic codes `E0833`–`E0849` | Frozen front-end (`nexa-parser`, `nexa-sema`, `nexa-hir`) unmodified |
| Package graph & cycles | `compiler/nexa-build/src/graph.rs` + `compiler/nexa-pkg/src/git.rs`: multi-source DAG (local `path`, local `file://` `nexa-index/v1` mirror, pinned `git+...#<40-hex>` commit SHA, `[patch]` overrides) | No live git clone subprocess execution during resolve/fetch |
| Registry resolution | `compiler/nexa-pkg/src/pubgrub.rs`, `registry.rs`, `archive.rs`, `lockfile_v2.rs`: clean-room CDCL PubGrub solver (`OQ-PKG-01` license gate completed in `docs/release/PUBGRUB_LICENSE_REVIEW_OQ_PKG_01.md`), `nexa-index/v1` local `file://` mirror & trust/rollback/cooldown (`E0840`, `E0841`), hardened ustar + zstd `.nxpkg` (`E0837`/`E0838`), `nexa fetch|update|vendor` | **No public registry service or remote publishing**; `OQ-REG-01/02` remain explicitly OPEN. `OQ-PKG-02` was **RESOLVED by PD-13** (2026-12-26, universal optional-dependency locking — see §14) |
| Lockfile (`nexa.lock`) | `compiler/nexa-build/src/lockfile.rs` + `compiler/nexa-pkg/src/lockfile_v2.rs`: `version = 1` backward-compatible reader & `version = 2` deterministic writer, `--locked` (`E0816`), `--offline` (`E0835`), `--frozen`, atomic writes | Legacy v1 lockfiles upgrade deterministically on non-locked `nexa fetch`/`update` |
| Content-addressed cache (CAS) | `compiler/nexa-build/src/cas.rs` + `target/nexa/pkg-cache/sha256/<hh>/<digest>/` with zero-code-execution extraction | Pure-Rust ustar + zstd raw/RLE decoder (no external tar/zstd process execution) |
| Security, license audit & query | `compiler/nexa-pkg/src/{spdx,audit,query,conformance}.rs` + `nexa audit --deps|--unsafe|--licenses|--permissions|--plugins [--deny-vulnerable] [--json]` (`nexa.audit.report/v1`, `nexa.audit.licenses/v1`, `nexa.plugin.audit.summary/v1`, `E0842`/`E0843`) and `nexa query deps|targets|symbols [--json]` (`nexa.query.{deps,targets,symbols}/v1`) | Phase 11G wires `.nexa/audit/plugins.jsonl` summaries into `nexa audit --plugins --json` and adds local `file://` + strictly `127.0.0.1:0` loopback W6 protocol conformance (`nexa-pkg/src/conformance.rs`); no public registry deployed, `OQ-REG-02` remains OPEN |

### 1.3 Non-goals

- **No public registry deployment or package publishing.** Phase 11E implements the package manager client, resolver, lockfile v2, and local `file://` mirror conformance fixtures ONLY. See [REGISTRY_SECURITY.md](REGISTRY_SECURITY.md).
- **No arbitrary install-time code execution.** Fetching, resolving, mirroring, and unpacking packages MUST execute **zero code** (`ADR-0010`, `ADR-0015`, `SECURITY_MODEL.md §1`).

---

## 2. Package metadata (`nexa.toml` & archive metadata)

### 2.1 Manifest schema evolution (`schema = 1` additive)

The existing `nexa.toml` format (`PROJECT_MANIFEST.md`) remains backward-compatible. Phase 11 extends `[package]` with explicit ecosystem metadata:

```toml
[package]
name = "http_client"
version = "0.2.0"
edition = "2027"
surface = "compact"              # optional advisory default: "compact" | "pro" | "mixed"
license = "Apache-2.0"           # SPDX license expression (required for registry packages)
license-file = "LICENSE"         # optional relative path inside package root
description = "Bounded HTTP/1.1 client for Nexa"
repository = "https://example.org/http_client"
nexa = ">=0.1.0, <0.3.0"         # compatible Nexa compiler version range (SemVer)

[targets]
lib = { path = "src/lib.nx", crate_types = ["staticlib", "cdylib"] }
bin = [{ name = "http_client_cli", path = "src/main.nx" }]

[runtime]
profile = "server"               # "core" | "async" | "server" | "mobile" | "dev"

[dependencies]
json_codec = "^1.2.0"            # SemVer range against configured registry
local_util = { path = "../local_util" }
pinned_dep = { git = "https://example.org/dep.git", rev = "<40-hex-sha1>" } # rev required, never floating branch!

[dependencies.metrics]
version = "^0.3.0"
optional = true                 # implicitly defines feature `metrics`
default-features = false
features = ["prom"]

[target.'cfg(target_os = "android")'.dependencies]
android_log = "^0.1.0"

[features]
default = ["tls"]
tls = []
tracing = ["metrics"]

[patch]
"file://./local-mirror" = { debug_log = { path = "../debug_log" } }

[permissions]
net = ["connect:443"]
fs = ["read:./certs"]

[security]
advisory-policy = "deny-vulnerable" # "warn" | "deny-vulnerable" (default: "deny-vulnerable" for high/critical)
min-publish-age = "0d"              # optional cooldown override; default policy configurable in CLI/config
```

### 2.2 Normative package identity rules (`MODULE_SYSTEM.md §2`, `ADR-0044`)

- **Name:** Lowercase ASCII `[a-z][a-z0-9_-]*`, max length `64`, hyphen/underscore preserved as distinct canonical identities. Reserved names (`test`, `src`, `target`, `build`, `std`, `core`, `nexa`) rejected (`E0805`).
- **Version:** Strict SemVer 2.0.0 (`MAJOR.MINOR.PATCH[-PRERELEASE][+BUILD]`), no leading `v` (`E0806`).
- **Edition:** Explicit string matching supported language editions (`"2027"` currently, `E0807`).
- **Source kinds (closed v1 enum):**
  1. `path` (local filesystem, canonicalized relative to declaring manifest)
  2. `registry` (canonical registry alias from `[registries]` / configured mirror)
  3. `git` (MUST specify immutable 40-char `rev` commit SHA; floating branches/tags without `rev` are rejected with `E0836` per `SECURITY_MODEL.md` T2!)
- **Identity separation (`MODULE_SYSTEM.md §6`):** `(registry_canonical_id, package_name)` is distinct from local `path` identity. Same package name from two distinct sources without an explicit `[patch]` or alias MUST fail with `E0828` / `E0833`.

---

## 3. Version resolution (ADR-0015 alignment)

Phase 11 implements the resolver decision of [ADR-0015](../decisions/ADR-0015-package-resolver-and-mirror-format.md) verbatim:

1. **Algorithm:** **PubGrub** CDCL SAT-based SemVer dependency solver producing human-readable **derivation-tree conflict explanations** (e.g., *"`app` requires `http_client ^0.2`, `tls_bridge 1.1.0` requires `http_client <0.2`, so no compatible version of `http_client` exists"*). MVS alone is NOT used as default because native/FFI/pre-1.0 packages require upper bounds and conflict exclusions.
2. **License gate (`[OPEN OQ-PKG-01]` / ADR-0015):** The upstream Rust `pubgrub` crate is dual-licensed `MIT OR Apache-2.0` or `MPL-2.0` depending on version/dependencies — ADR-0015 explicitly requires verifying the exact crate/transitive license set before linking or vendoring into Nexa. Phase 11E MUST complete a formal license review (recorded in `docs/release/` / ADR addendum) BEFORE adding any external resolver dependency to `Cargo.toml` / `vendor/`. No external crate may be added offline without explicit license + dual-toolchain (1.97.0 & 1.100.1) review (`ADR-0017`).
3. **Selection modes:**
   - **Default (`latest-compatible`):** Selects highest non-yanked SemVer compatible with all constraints, respecting prerelease rules (prereleases selected ONLY if explicitly requested by range `^1.0.0-alpha.1` or `allow-prerelease`).
   - **Supply-chain cooldown (`min-publish-age`):** Optional policy (e.g., `min-publish-age = "7d"`) excludes versions published more recently than the cooldown window unless already pinned in `nexa.lock` or explicitly overridden via CLI `--allow-recent`. Uses registry `published_epoch` from `nexa-index/v1` metadata.
   - **Minimal versions (`--minimal-versions`):** Pluggable solver strategy selecting lowest compatible versions (for library CI compatibility testing per `MODULE_SYSTEM.md §6`).
4. **Yanked versions (`MODULE_SYSTEM.md §6`, `ADR-0015`):** Yanked versions MUST be rejected for new dependency resolution (`E0839`), while an existing `nexa.lock` pin pointing to a yanked version MAY continue to build if SHA-256 integrity passes, UNLESS an active `security.advisory-policy` block or `--deny-yanked` flag rejects it.
5. **Strict DAG & cycle rejection:** Resolved package graph MUST be acyclic. Any cycle fails with `E0120` including the shortest dependency cycle trace.
6. **Offline mode (`--offline` / `--frozen`):** `--offline` forbids all network I/O and resolves strictly from `nexa.lock` + local path deps + local `pkg-cache`/mirror; `--frozen` implies `--offline` AND `--locked`.

---

## 4. Lockfile (`nexa.lock` v2)

### 4.1 Schema evolution from current `nexa.lock` v1

The repository currently parses `nexa.lock` `version = 1` (`compiler/nexa-build/src/lockfile.rs`). Phase 11E specifies **`nexa.lock` `version = 2`** (`ADR-0044`), preserving full deterministic serialization and backward-compatible v1 reading:

```toml
# Generated by Nexa. Do not edit manually.
version = 2
nexa_version = "0.1.0"

[[package]]
name = "http_client"
version = "0.2.0"
source = "registry:mirror-local"
registry_url = "file://./fixtures/mirror"
checksum = "sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
features = ["default", "tls"]
dependencies = [
    "json_codec 1.2.3",
    "local_util 0.1.0 (path:../local_util)",
]
provenance_sigstore_sha256 = "sha256:optional-digest-when-present"
```

### 4.2 Normative lockfile invariants

1. **Deterministic ordering:** `[[package]]` entries MUST be sorted canonically by `(name, version, source)`; `features` and `dependencies` arrays MUST be sorted lexicographically.
2. **Path-only projects remain clean:** Local-only path dependencies continue to work without requiring a remote registry (preserving 100% of Phase 06 behavior and tests!).
3. **Strict integrity (`E0816`/`E0817`/`E0837`):**
   - Every non-path resolved package MUST have a valid `sha256:<64-hex>` archive checksum.
   - `--locked` MUST fail immediately on any drift between `nexa.toml` dependency requirements and `nexa.lock` (missing dep, changed feature/platform set, changed source/digest, or unpinned git rev).
   - `--frozen` MUST enforce both `--locked` and `--offline`.
4. **Backward compatibility:** Readers in Phase 11E MUST continue to parse `version = 1` lockfiles seamlessly (upgrading to `version = 2` only when registry/provenance fields are written and `--locked` is not active). Unknown future lockfile `version >= 3` MUST fail cleanly with `E0817` rather than silently misparsing.
5. **Atomic writes:** `nexa.lock` updates MUST write to a temp file and atomically rename, never truncating an existing valid lockfile on solver failure.

---

## 5. Integrity and checksum validation (Threat T2, T3, T7)

1. **Mandatory SHA-256 verification:** Every downloaded or mirrored `.nxpkg` archive MUST be hashed locally over raw bytes and compared against BOTH the `nexa-index/v1` metadata `sha256` AND the `nexa.lock` pinned `checksum` before unpacking (`E0837` on mismatch).
2. **Zero code execution on fetch/unpack (`ADR-0010`, `SECURITY_MODEL.md §1`):** Package acquisition MUST NEVER invoke compilers, build scripts, shell hooks, or `build.rs`-like host executables.
3. **Archive extraction hardening (Threat T7, `SECURITY_MODEL.md`):**
   - Canonical `.nxpkg` format: deterministic `tar` compressed with `zstd` (`ADR-0015`).
   - Extraction MUST run in an isolated staging directory and reject:
     - Absolute member paths (`/etc/...`, `C:\...`)
     - Path traversal segments (`..`) / tar-slip (`E0838`)
     - Symlinks or hardlinks pointing outside the extraction root
     - Special files (devices, FIFOs, sockets)
     - Decompression bombs: hard ceilings on compressed size (default `64 MiB`), total uncompressed size (default `256 MiB`), file count (default `10,000`), and path depth (default `32`).
   - Only after full validation and SHA-256 verification does the staging directory atomically move into the content-addressed `pkg-cache/sha256/<hh>/<digest>/`.
4. **Optional signature verification (`ADR-0015`, `REGISTRY_SECURITY.md §5`):** When `index-root.json.sigstore.json` or `.nxpkg.sigstore.json` is configured/required by trust policy, signature verification runs before resolution/use; policy failure aborts with `E0840`.

---

## 6. Dependency graph and introspection

1. **Explicit DAG (`BUILD_ARCHITECTURE.md §1`):** Resolved graph is a deterministic DAG over `(PackageId, Target, Features, TargetTriple, CfgFlags)`.
2. **Diagnostic clarity:** Cycles emit `E0120` with exact dependency path. Feature/target conflicts emit exact PubGrub derivation tree.
3. **Introspection CLI & Agent API (`BUILD_SYSTEM.md §2, §6`, `AGENT_API.md §4.5`):**
   - `nexa query deps [--features <list>] [--target <triple>] [--json]` outputs deterministic package DAG + resolved versions + sources + SHA-256 digests.
   - `nexa query targets [--json]` outputs buildable targets (`lib`, `bin`, `test`) and their feature/platform conditions.
   - `nexa query symbols [--path <file>] [--json]` outputs symbol outline (context-efficient).
   - Agent API `deps/graph` and `deps/slice` project this exact same graph without duplicating resolution logic.

---

## 7. Local package development and workspaces

1. **Workspaces (`PROJECT_MANIFEST.md`):** Root `[workspace] members = ["crates/*"]` shares one root `nexa.lock`. Duplicate package identities across members fail with `E0828`.
2. **Local path development:** `{ path = "../foo" }` overrides registry lookup locally without mutating global cache; path identity is recorded explicitly in `nexa.lock`.
3. **`[patch]` overrides:** Allows substituting a single package from a specific registry with a local `path` (or alternate pinned source) during local development (e.g. debugging an upstream dep). Patches MUST be visibly reported in `nexa query deps` and `nexa audit` (never silently hidden in release audits).
4. **Vendoring (`nexa vendor [--out <dir>] [--locked]`):** Copies all locked external dependencies (`.nxpkg` unpacked + `nexa-index/v1` local mirror layout + checksums) into a local directory for air-gapped / offline builds (`--offline` with `file://` mirror). Executes zero package code.

---

## 8. Package features

Aligned with `BUILD_SYSTEM.md` and Cargo-style additive union semantics (`ADR-0044`):

1. **Additive union semantics:** Enabling feature `foo` MUST ONLY add items/dependencies/cfg flags — features MUST NOT be mutually exclusive for the same package within one target build (conflicting selections for a required conditional module remain an error per `MODULE_SYSTEM.md §5`).
2. **Default features:** `[features] default = [...]` enabled unless `default-features = false` on the dependency declaration.
3. **Dependency feature activation:** `dep_name/feat_name` activates a feature on dependency `dep_name` (and implicitly enables `dep_name` if optional); `dep_name?/feat_name` activates `feat_name` ONLY if optional dependency `dep_name` is otherwise enabled (weak dependency feature, avoiding accidental activation!).
4. **Cycle detection:** Cyclic feature references (`a = ["b"]`, `b = ["a"]`) are rejected at manifest validation (`E0815`).
5. **Explicit build-key inclusion:** Active feature set and resolved dependency feature set MUST fold into the `nexa-build` CAS cache key (`CACHE_DESIGN.md`) and `ArtifactMetadata` JSON.

---

## 9. Platform constraints (`[target.<cfg>.dependencies]`)

1. **Syntax:** Conditional dependencies declared via `[target.'cfg(...)'.dependencies]` in `nexa.toml`, sharing the exact finite `cfg` predicate grammar of `LANGUAGE_SPEC.md` / `MODULE_SYSTEM.md §5` (`target_os`, `target_arch`, `target_env`, `target_abi`, `feature`, `all(...)`, `any(...)`, `not(...)`).
2. **Finite key validation:** Unknown `cfg` keys or invalid predicate syntax are rejected at manifest parse time (`E0818` / `E0841`), never silently ignored.
3. **Resolution before compilation:** Target-specific dependencies are resolved against the selected target triple (`--target <triple>` or host triple) and explicit active features BEFORE source compilation, and recorded in `nexa.lock` (all target constraints recorded cleanly so one lockfile stays portable across host & cross targets!).
4. **Honest target tiering:** Platform constraints do NOT imply verified platform support; target verification tiers remain strictly governed by `nexa targets` and `COMPATIBILITY_STRATEGY.md §3`.

---

## 10. Optional dependencies

1. Declared via `dep = { version = "^1.0", optional = true }` (or `{ path = "...", optional = true }`).
2. Unless explicitly activated by a feature or CLI flag, optional dependencies are excluded from compilation, linking, and runtime profiles (Contract §6 modularity invariant!).
3. Optional dependency `foo` implicitly defines a feature `foo` unless suppressed by explicit `foo = ["dep:foo", ...]` syntax in `[features]` (allowing a feature of the same name without enabling `dep:foo`).
4. Lockfile records resolved metadata for optional deps when activated, ensuring deterministic `--locked` builds across feature combinations.

---

## 11. License metadata

1. **SPDX expressions:** `[package] license` accepts standard SPDX license expressions (e.g., `Apache-2.0`, `MIT OR Apache-2.0`, `Apache-2.0 WITH LLVM-exception`) OR `license-file` for custom/proprietary packages. Invalid SPDX syntax produces `E0842`.
2. **Registry requirement:** Any package prepared for a registry mirror (`nexa pkg pack` / mirror validation) MUST declare either `license` or `license-file` (`E0842` if absent).
3. **Auditability:** `nexa audit --licenses` walks the resolved dependency graph (including `vendor/` packages and vendored Rust crates like `vendor/text-shaper`) and emits a deterministic `nexa.audit.licenses/v1` report flagging missing or disallowed licenses (configurable allowlist/denylist in `[security] allow-licenses` / `deny-licenses`).

---

## 12. Security metadata & `nexa audit`

1. **Declared permissions (`[permissions]`):** Packages MUST explicitly declare required capabilities (`net`, `fs`, `env`) in `nexa.toml` (`PROJECT_MANIFEST.md`, `SECURITY_MODEL.md` T3/T11). Default is empty (zero ambient network/fs permissions). `nexa audit --permissions` computes the transitive permission union across all resolved dependencies and highlights newly introduced permissions on upgrades.
2. **Unsafe / FFI summary:** `nexa audit --unsafe` walks the resolved dependency graph using `nexa-parser`/`nexa-sema` (read-only) and reports every `unsafe` block, `extern` block, `#[link]` directive, and NIDL binding per dependency.
3. **Security advisories:** `nexa audit --deps` cross-checks `nexa.lock` against configured `nexa-index/v1` advisory feed (`nexa.registry.advisory/v1`, [REGISTRY_SECURITY.md](REGISTRY_SECURITY.md) §8) and reports CVE/advisory ID, affected SemVer range, patched versions, and severity (`low|medium|high|critical`). High/critical advisories fail `nexa audit --deny-vulnerable` (exit `1`).
4. **Supply-chain visibility:** Reports `[patch]` overrides, `git` sources (with commit SHA), `min-publish-age` exceptions, and signature verification status (`verified | unsigned-allowed | unsigned-rejected`).

---

## 13. CLI contract & diagnostic code allocation

### 13.1 CLI commands (aligned with `docs/tooling/CLI.md` & `BUILD_SYSTEM.md §6`)

| Command | Normative behavior | Exit code |
|---|---|---|
| `nexa fetch [--locked\|--offline\|--frozen]` | Resolves and downloads/verifies locked `.nxpkg` archives into local `pkg-cache/` without executing any code. | `0` ok, `1` resolve/integrity error, `2` usage |
| `nexa update [pkg] [--dry-run] [--minimal-versions]` | Re-runs PubGrub solver and updates `nexa.lock` atomically; `--dry-run` prints planned version & permission diff. | `0` ok, `1` conflict/error |
| `nexa vendor [--out <dir>] [--locked]` | Materializes an offline self-contained mirror of locked dependencies + checksums. | `0` ok, `1` error |
| `nexa audit [--deps] [--unsafe] [--licenses] [--permissions] [--plugins] [--json]` | Runs supply-chain, unsafe/FFI, SPDX license, capability, advisory, and plugin audit (`nexa.audit.report/v1`). | `0` clean, `1` policy violation |
| `nexa query deps\|targets\|symbols [--json]` | Deterministic DAG / target / symbol introspection for CI, editors, and agents. | `0` ok, `1` error |

### 13.2 Diagnostic code family (extending `compiler/nexa-build/src/codes.rs` `E0800`–`E0899`)

Existing codes `E0802`–`E0832` and `E0120` remain unchanged. Phase 11 allocates cleanly in the unused range `E0833`–`E0849`:

| Code | Category | Meaning |
|---|---|---|
| `E0833` | Package identity conflict | Same package name from conflicting sources without `[patch]` or alias |
| `E0834` | PubGrub resolution conflict | No compatible SemVer assignment (includes derivation-tree explanation) |
| `E0835` | Offline resolution failure | Required package/index missing under `--offline` / `--frozen` |
| `E0836` | Unpinned git dependency | Git dependency missing immutable 40-hex `rev` commit SHA |
| `E0837` | Integrity / checksum mismatch | Archive SHA-256 does not match index or `nexa.lock` digest |
| `E0838` | Archive security violation | Tar-slip, absolute path, escaping symlink, special file, or decompression limit exceeded |
| `E0839` | Yanked package rejected | New resolution attempted to select a yanked package version |
| `E0840` | Signature / trust policy failure | Required `nexa-index/v1` signature missing, invalid, rolled back, or expired |
| `E0841` | Invalid platform / `cfg` dependency | Unknown `cfg` key or malformed `[target.'cfg(...)'.dependencies]` predicate |
| `E0842` | License metadata error | Invalid SPDX expression, or missing required license on registry package |
| `E0843` | Security advisory violation | Locked dependency matches blocked high/critical advisory or disallowed license |

---

## 14. OPEN questions (recorded, not resolved here)

| ID | Exact question | Constraints in this design | Owner / when |
|---|---|---|---|
| **OQ-PKG-01** | Does the chosen PubGrub implementation (`pubgrub` Rust crate version / transitive deps) clear Nexa's repository license policy (`ADR-0015` MPL-2.0 review gate), or should Nexa implement a clean-room CDCL PubGrub solver in `nexa-pkg`? | No external crate may be added to `Cargo.toml`/`vendor/` before completing the license & offline dual-toolchain (`1.97.0` / `1.100.1`) review required by `ADR-0015` and `ADR-0017`. **12B reconciliation note:** the formal review is complete — clean-room solver approved, external `pubgrub` crate rejected (`docs/release/PUBGRUB_LICENSE_REVIEW_OQ_PKG_01.md`). Register status stays OPEN pending an owner register update; 12B resolves nothing here. | Pre-implementation gate of Phase 11E |
| **OQ-PKG-02** — **RESOLVED 2026-12-26 by PD-13** (Phase 12D) | Should `nexa.lock` v2 resolve optional dependencies for *all* declared features at lock time (Cargo-style universal lockfile) or only the currently active target/feature closure? | **Decision (PD-13):** universal locking — `nexa.lock` records **all** optional dependencies unconditionally (Cargo model), so the lockfile is invariant across feature selection; features are a build-time concern. Target-specific `cfg(...)` gating is unchanged. See `docs/release/PHASE_12_DECISIONS.md` PD-13, including the revisit criteria (revisit only with measured build-perf data for large optional graphs). | Resolved by the release owner in Phase 12D |

---

## 15. Acceptance criteria for Phase 11E implementation

1. **Local mirror round-trip:** Resolving, locking (`nexa.lock` v2), building `--locked --offline`, and running `nexa vendor` against a local `file://` `nexa-index/v1` fixture mirror passes deterministically with zero network access and zero code execution during fetch/unpack.
2. **Conflict explanation:** Unsatisfiable version constraints produce `E0834` with a human-readable PubGrub derivation tree.
3. **Tamper & extraction security:** Negative tests prove tampered `.nxpkg` SHA-256 (`E0837`), tar-slip `../` path traversal (`E0838`), escaping symlink (`E0838`), unpinned git dep (`E0836`), and lockfile drift under `--locked` (`E0816`) are all rejected.
4. **Backward compatibility:** All existing Phase 06 path-only manifest, lockfile v1, workspace, and CAS tests pass unchanged.
5. **No public registry claim:** Tests run strictly against local `file://` fixtures and local ephemeral loopback mock servers; no public registry service exists or is claimed.
