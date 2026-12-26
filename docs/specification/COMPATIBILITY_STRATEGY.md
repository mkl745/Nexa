# Versioning, Editions & Compatibility Strategy

> **Document Status:** Phase 01 Baseline (2026-12-16), extended additively in **Phase 11A-design** (2026-12-24, Workstream 8 — Compatibility & Migration Tools).  
> **Reference Precedent:** Rust 6-week train + opt-in Editions [1](https://devopen.io/rust-release-date/), Cargo SemVer & lockfiles [2](https://doc.rust-lang.org/cargo/reference/resolver.html), Android API/page-size policies [3](https://developer.android.com/guide/practices/page-sizes).
> **Related ADRs & Phase 11 Contracts:** [ADR-0002](../decisions/ADR-0002-dual-surface-syntax-model.md), [ADR-0007](../decisions/ADR-0007-interop-and-nidl-strategy.md), [ADR-0009](../decisions/ADR-0009-agent-safety-and-auto-recovery.md), [ADR-0034](../decisions/ADR-0034-core-ownership-debt-before-semantic-editing.md), [ADR-0042](../decisions/ADR-0042-semantic-editing-and-source-preservation.md), [ADR-0043](../decisions/ADR-0043-nacr-stages-partial-builds-and-repair-audit.md), [PACKAGE_MANAGER.md](../tooling/PACKAGE_MANAGER.md), [SEMANTIC_EDITING.md](../tooling/SEMANTIC_EDITING.md), [RECOVERY_ENGINE.md](../compiler/RECOVERY_ENGINE.md), [PLUGIN_SECURITY.md](../tooling/PLUGIN_SECURITY.md).
> **Report:** `reports/PHASE_11_11A_DESIGN_REPORT.md`.

---

## 1. Compatibility Axes

Nexa separates **six independent compatibility axes** so evolving one does not silently break the others:

| Axis | Versioning Scheme | Compatibility Promise |
|---|---|---|
| **1. Language Syntax & Semantics** | **Editions** (e.g., `2027`, `2030`) declared per-package in `nexa.toml` | Within `1.x`, older editions MUST keep compiling on newer compilers. Breaking surface/semantic changes only enter via opt-in new editions. Pre-1.0 (`0.x`) allows controlled breakage per minor version with migration guides & `nexa fix --edition`. |
| **2. Compiler & CLI (`nexac` / `nexa`)** | **SemVer** (`0.y.z` pre-1.0; `1.y.z` post-1.0) | CLI flags & exit codes follow SemVer deprecation windows (warn ≥2 minor releases before removal post-1.0). |
| **3. Standard / Runtime Libraries (`nxr-*`)** | **SemVer** (coupled to release train initially, decoupled later) | Public API breakage forbidden in patch/minor releases post-1.0. Experimental APIs sit behind explicit `#[unstable]` feature gates. |
| **4. Nexa Native ABI (internal)** | **Unstable** (pinned to compiler hash + target triple) | No stable Rust-like internal ABI promise between different Nexa compiler versions. Cross-version binary plugins MUST use **C ABI via NIDL** or **Wasm Component Model**. |
| **5. NIDL / C ABI Contracts** | **Explicit interface SemVer** (`package foo:bar@1.2.0`) | Struct layout, enum discriminants, calling conventions, and error tags validated by generated `_Static_assert` checks. Additive changes (new functions / optional trailing fields only via explicit versioned struct size) preserve minor compat; field reorders/removals require major bump. |
| **6. Programmatic / Agent / Diagnostic Schemas** | **Schema version integer** (`"schema_version": 1`) | Additive optional JSON fields allowed in minor revisions; removing/renaming fields or error codes requires schema major bump (learned from TypeScript 7.0's programmatic API break). |

---

## 2. Pre-1.0 vs. Post-1.0 Stability Policy

- **Phases 01–12 (`0.x.y`):** Rapid iteration allowed. Breaking changes require: (a) ADR update, (b) migration note in changelog, and (c) updating all in-repo examples and tests in the same commit.
- **Post-1.0 (`1.x.y`):**
  - Additive features ship backward-compatibly in minor releases.
  - Security/soundness bugfixes may break code that previously relied on a compiler unsoundness bug (documented prominently, minimized impact).
  - Edition migrations ship with automated `nexa fix --migrate-edition` covering mechanical syntax transforms; Compact↔Pro formatters guarantee edition parity.

---

## 3. Platform Support Tiers

A platform is only promoted to a higher tier when **automated CI** builds and executes the tier's test suite on it — never by assumption.

| Tier | Target Triple / Platform | Expected Status | Verification Requirement |
|---|---|---|---|
| **Tier 1 (Guaranteed)** | `x86_64-unknown-linux-gnu` | MVP 1 target (Phase 5+) | Every PR builds, passes tests, ASan/UBSan clean |
| **Tier 2 (Supported w/ CI)** | `aarch64-unknown-linux-gnu` | Phase 6–8 | Build + test in CI/QEMU or native ARM64 runner |
| **Tier 2 (Mobile MVP)** | `aarch64-linux-android` (API 35/36, NDK r28+/r30+, **16 KB page aligned**) | Phase 9+ | `readelf -l` alignment gate + emulator/device instrumentation test |
| **Tier 3 (Experimental / Planned)** | `x86_64-linux-android` (emulator), `wasm32-wasip2/p3`, `aarch64-apple-darwin`, `aarch64-apple-ios`, `x86_64-pc-windows-msvc` | Post-MVP / conditional on SDKs & runners | Best-effort; **explicitly labeled untested** until CI runner exists |

*Note on `x86_64-unknown-linux-musl`:* Static musl target is a strong Phase 8+ server deployment candidate (tiny `scratch`/Alpine containers) once validated against C backend & SQLite.

---

## 4. Compact ↔ Pro Forward & Backward Compatibility

1. Every language feature added in an edition MUST define **both** its Compact and Pro representations (or explicitly document why it is Pro-only, e.g., `unsafe` low-level ABI layout attributes).
2. Packages may mix Compact and Pro files inside one module tree (or migrate file-by-file via `nexa fmt --surface pro`), because compilation uses the identical semantic model.
3. Public documentation generators (`nexa doc`) render signatures canonically (defaulting to Pro view with optional toggle to Compact) so library consumers always see unambiguous types and ownership modes.

---

## 5. Compatibility Registry (Long-Term Ecosystem, Phase 11–12+)

To avoid Kotlin/Compose/Gradle-style opaque version conflicts, Nexa defines a machine-readable **Compatibility Registry** JSON index (`nexa.compat.registry/v1`, §8) mapping:
- Nexa compiler version ↔ supported Editions
- `nxr-*` runtime profile versions ↔ minimum OS / Android API / NDK versions
- Adapter pack versions ↔ target foreign runtime versions (e.g., Python 3.12–3.15 limited ABI, OpenJDK 25 FFM, WASI 0.3.0/0.3.1, SQLite 3.x)
- Known breaking CVEs / yanked packages (consumed by `nexa audit` / resolver warnings).

---

## 6. Phase 11 Compatibility & Migration Tools (Workstream 8, normative)

> **Status:** Phase 11A design (2026-12-24); compatibility & migration tools implemented in 11E (`nexa compat`, `nexa migrate`; see `reports/PHASE_11_11E_REPORT.md`). **12B reconciliation (2026-12-25):** the original “design-only / not implemented yet” banner predated implementation and is superseded by this note; normative text below is unchanged. `OQ-CMP-01/02` remain OPEN.

Phase 11 Workstream 8 operationalizes the six compatibility axes of §1 through concrete, auditable tools covering all six required elements: language version compatibility checks, package compatibility metadata, adapter compatibility, migration diagnostics, deprecation warnings, and deterministic reversible automated migration.

### 6.1 Language version and edition compatibility checks (`nexa compat check`)

1. **Compatibility axes verified explicitly (never conflated):**
   - **Language edition (`edition = "2027"`):** Fixed per package in `nexa.toml`; determines syntax and semantic rules (`LANGUAGE_SPEC.md §2.1`). Compiler MUST reject unknown/unsupported editions with `E0807` and record supported editions in machine-readable metadata (`ArtifactMetadata`, `nexa doctor`, `nexa compat check`).
   - **Compiler version (`0.x.y` / `1.y.z`):** Reported in `nexa --version`, `ArtifactMetadata::compiler_version`, and `nexa.lock` v2. Pre-1.0 breaking changes require ADR + changelog migration note (`§2`).
   - **Surface syntax (`compact`, `pro`, `mixed`):** Both surfaces MUST lower to identical canonical typed HIR/MIR (`ADR-0002`, `COMPACT_PRO_EQUIVALENCE.md §1`). Compatibility checks MUST verify Compact/Pro surface parity for every supported construct.
   - **Runtime profile (`core`, `async`, `server`, `mobile`, `dev`):** Verified against `[runtime] profile` and target availability (e.g., `E0801` for `ui` in `core` profile per X-27).
   - **Target triple & verification tier (`nexa targets`):** Explicitly reports `tier-1-verified` vs `unverified` vs `planned` (`§3`), never claiming Tier 1 support for unverified targets.
2. **CLI & Agent API entry points:**
   - CLI: `nexa compat check [path] [--target-edition <ed>] [--target-compiler <ver>] [--json]`
   - Agent API: `compat/check` (`nexa.agent.compat/v1`, `docs/tooling/AGENT_API.md §4.12`).

### 6.2 Package compatibility metadata (`nexa.compat.manifest/v1`)

Every package archive prepared for local mirror / registry distribution ([PACKAGE_MANAGER.md](../tooling/PACKAGE_MANAGER.md), [REGISTRY_SECURITY.md](../tooling/REGISTRY_SECURITY.md)) carries machine-readable compatibility metadata:

```json
{
  "schema": "nexa.compat.manifest/v1",
  "package_name": "http_client",
  "package_version": "0.2.0",
  "edition": "2027",
  "nexa_version_range": ">=0.1.0, <0.3.0",
  "surfaces": ["compact", "pro"],
  "runtime_profiles": ["server", "dev"],
  "targets_declared": ["x86_64-unknown-linux-gnu"],
  "targets_verified": ["x86_64-unknown-linux-gnu"],
  "nidl_interfaces": [],
  "deprecated_apis": []
}
```

Normative rules:
1. Resolver and `nexa compat check` validate `nexa_version_range`, `edition`, and `runtime_profiles` against the active compiler and package manifest BEFORE compilation, emitting clear structured diagnostics (`E0807` / `E084x` / `E0843` family) instead of obscure downstream type errors.
2. `targets_declared` vs `targets_verified` MUST remain distinct (Contract §2 honesty invariant); a package MUST NOT claim a target verified unless CI verified it.

### 6.3 Adapter compatibility (`nexa adapter compat`)

Building on the implemented `compiler/nexa-adapter` crate (`adapters/*/adapter.toml`, codes `A0001`–`A0005`, `nexa adapter validate|list --verify`):

1. **Current honest status in repository (verified 2026-12-24):**
   - `c-abi`: `verified`
   - `python-embedded`: `experimental`
   - `android-jni`, `flutter`, `kotlin-jvm`, `react-native`, `wasm-plugin-host`: `designed`
2. **Phase 11 extensions to `nexa-adapter` (without fabricating new verified claims):**
   - Parse and validate `nexa_version` range and `framework_versions` SemVer range against the active Nexa compiler version and declared target framework version (`nexa adapter compat <dir> --target-nexa <ver> [--framework-ver <v>] [--json]`).
   - Require every compatible adapter claim to preserve explicit `unsupported_apis`, `semantic_differences`, `permissions`, and `verification` (`verified | experimental | designed`) — an adapter with `verification != "verified"` MUST NEVER be reported as verified-compatible!
   - Preserve `ADR-0007` C-ABI-first boundary: adapters cannot claim native execution of languages lacking a C ABI or sandboxed Wasm component host.
3. **Compatibility Registry schema (`nexa.compat.registry/v1`):**

```json
{
  "schema": "nexa.compat.registry/v1",
  "generated_epoch": 1798134400,
  "entries": [
    {
      "axis": "adapter",
      "id": "c-abi",
      "nexa_range": ">=0.1, <0.2",
      "foreign_range": "C11, SysV x86_64",
      "platforms": ["linux-x86_64"],
      "verification": "verified",
      "known_limitations": ["variadic C functions unsupported", "C function pointers as values unsupported"]
    }
  ]
}
```

### 6.4 Deprecation warnings (`#[deprecated]`)

1. **Normative attribute contract (future additive language/compiler spec, does not modify frozen crates in 11A-design):**
   - `#[deprecated]` or `#[deprecated(since = "0.2.0", note = "Use `new_fn` instead", replacement = "new_fn")]` on functions, methods, structs, enums, traits, type aliases, constants, and UI components.
   - Emits a structured warning (`W0801`, severity `warning`, configurable to `deny` via manifest `[lints] deprecated = "deny"` or `--deny-warnings`) at call/reference sites — NEVER silently changes behavior or removes the symbol within the same major/edition.
   - Diagnostic includes exact `since`, `note`, and optional structured `replacement` (consumed by migration tools only when deterministic).
2. **CLI flag deprecation (`§1 Axis 2`):** Deprecated CLI flags emit a structured warning to stderr naming the replacement flag and removal release (minimum 2 minor releases post-1.0) while continuing to work during the deprecation window.

### 6.5 Migration diagnostics

Stable diagnostic codes for compatibility & migration checks (allocated without colliding with `nexa-diag` `E0001`–`E0921`, `nexa-build` `E0802`–`E0832`, `nexa-nidl`, or `nexa-adapter` `A0001`–`A0005`):

| Code | Severity | Meaning |
|---|---|---|
| `W0801` | Warning | Deprecated symbol/API/flag used (includes `since`, `note`, optional `replacement`) |
| `W0802` | Warning | Adapter or dependency version near end of declared compatibility range |
| `W0803` | Warning | Surface/edition idiom deprecation (e.g., deprecated alias in future edition) |
| `I0801` | Info | Deterministic reversible migration available (emitted by `nexa compat check` / `nexa migrate --check`) |
| `E0848` | Error | Compatibility / edition / registry protocol violation (`PACKAGE_MANAGER.md`, `REGISTRY_SECURITY.md`) |

*(Note: `E0848` coordinates registry protocol/compat boundary cleanly; edition mismatch continues to use existing `E0807`.)*

### 6.6 Deterministic, reversible automated migration (`nexa migrate`)

Automated migration is governed strictly by Contract §13 (source preservation), ADR-0009 (T1–T3 repair policy), ADR-0034 (Core ownership gates), and ADR-0042/0043:

1. **Eligibility criteria — automated disk apply is permitted ONLY when ALL 5 conditions hold:**
   1. **Mechanically deterministic (`T1`, `confidence >= 0.95`):** exact AST/syntactic equivalence proven (e.g., known keyword/alias replacement, unambiguous deprecated symbol rename where `replacement` resolves cleanly and uniquely across workspace, `nexa.toml` manifest schema key upgrade, `nexa.lock` v1→v2 non-breaking format upgrade).
   2. **Byte-reversible:** pre-image snapshot stored in `.nexa/agent-tx/` with verified `preimage_sha256`, plus explicit `inverse_operation`; `nexa repair rollback <tx_id>` MUST restore 100% byte-identical original source.
   3. **Comment-preserving:** uses `nexa-edit`'s trivia-preserving localized patcher (`SEMANTIC_EDITING.md §2`); zero comment loss and zero collateral reformatting.
   4. **Semantically verified:** re-parses and re-checks every modified file via `nexa-parser`/`nexa-sema` with zero new errors and zero new warnings of higher severity; NEVER alters auth, authorization, crypto, payments, persistence, concurrency, `unsafe`, or FFI ABI (`T3` hard-blocked!).
   5. **Audited:** writes complete `nexa.nacr.audit/v1` record to `.nexa/agent-tx/audit.jsonl`.
2. **Hard exclusions (MUST NOT auto-migrate):**
   - Any heuristic or ambiguous API migration (`T2`) → emits `W0801` + migration guide reference ONLY; requires explicit human review and edit.
   - Any change to C ABI / NIDL interfaces (`T3`) → hard-blocked.
   - Whole-file Compact↔Pro formatting migration over files containing comments until `nexa-format` itself preserves comments (`SEMANTIC_EDITING.md §1.2`, `OQ-EDT-01`).
   - Any edit touching retained `ADR-0034` Core ownership fences (`E0920`, `E0601`, `E0603`, non-Copy `State`).
3. **CLI contract:**
   - `nexa migrate [path] --check [--to-edition <ed>] [--target <triple>] [--json]` — read-only compatibility & migration diagnostic report (exit `0` if clean / no migrations needed, `1` if breaking incompatibilities exist, `2` if breaking-free deterministic `T1` migrations are available).
   - `nexa migrate [path] --dry-run [--to-edition <ed>] [--target <triple>] [--json]` — previews deterministic unified diff without touching disk (exit `0` if breaking-free, `1` if breaking incompatibilities exist).
   - `nexa migrate [path] --apply [--approve] [--to-edition <ed>] [--target <triple>] [--json]` — applies ONLY eligible deterministic reversible `T1` migrations atomically via `.nexa/agent-tx/` with 100% comment conservation and `nexa.nacr.audit/v1` logging (`T2` without unique replacement held for manual review; `T3` / FFI / `unsafe` / security-sensitive and `ADR-0034` Core fences hard-blocked even with `--approve`).
   - `nexa migrate rollback <tx_id> [path] [--json]` — restores 100% byte-identical pre-image bytes via `nexa-edit::rollback_workspace_transaction`.

### 6.7 Phase 11E W8 Implementation Status (2026-12-24)

Implemented in `compiler/nexa-adapter/src/compat.rs`, `compiler/nexa-pkg/src/{compat,migrate}.rs`, `compiler/nexa/src/{interop_cli,pkg_cli,main}.rs` with frozen `compiler/nexa-{parser,sema,hir}` untouched:

- **Package & language compatibility (`nexa compat check|manifest`):** emits `nexa.compat.check/v1` and `nexa.compat.manifest/v1` (`--emit-manifest`), validates edition (`E0807`), compiler version range (`E0848` / `W0802`), Compact/Pro surface detection, runtime profile, target triple & honest `targets_declared` vs `targets_verified` tiers, `nexa.lock` version, path dependency manifests, optional `--adapters <dir>`, and read-only `#[deprecated(...)]` AST scanning (`W0801` / `W0803` / `I0801`).
- **Adapter compatibility (`nexa adapter compat`):** emits `nexa.adapter.compat/v1` and `nexa.compat.registry/v1`, validates `nexa_version` and `framework_versions` SemVer ranges (`W0802` near upper bound, `E0848` out-of-range / invalid), enforces `ADR-0007` C-ABI-first & sandboxed Wasm invariants, preserves explicit `unsupported_apis` / `semantic_differences` / `permissions`, enforces `--require-verified` without ever reporting `experimental` or `designed` adapters as `verified_compatible`.
- **Deterministic reversible migration (`nexa migrate`):** enforces all 5 `§6.6.1` rules via `nexa-edit` (`LosslessSourceIndex`, `apply_byte_patches`, `verify_comment_conservation`, `apply_edit_plan_to_workspace`, `rollback_workspace_transaction`) and `.nexa/agent-tx/` (`nexa.nacr.audit/v1`); hard-blocks `T3` (`unsafe`/`extern`/FFI/ABI/security-sensitive), `ADR-0034` Core fences (`State<...>`/`component`), and holds heuristic `T2` items for manual review.
- **Honest remaining scope (`OQ-CMP-01`, `OQ-CMP-02` remain OPEN):** `#[deprecated]` checking is implemented read-only in `nexa-pkg` without modifying frozen `nexa-sema`; `W0803` currently covers deprecated surface/edition pragmas (`// nexa:surface=legacy`, `// nexa:edition=2025`) and legacy `nexa.lock` v1; automated `--apply` currently covers unambiguous `T1` deprecated renames and `nexa.lock` v1→v2 upgrades only.

---

## 7. Preserved and newly recorded OPEN questions

**Preserved OPEN:** `OQ-UI-21`, `OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01`..`OQ-PRV-04`, `OQ-GFX-02/03`, `OQ-RND-04/05/10`, `OQ-A11Y-05`, `OQ-LAY-06/07/08/11/12`, `OQ-TXT-01/03`.

**New OPEN questions surfaced by Phase 11A-design Workstream 8:**

| ID | Exact question | Constraints in this design | Owner / when |
|---|---|---|---|
| **OQ-CMP-01** | Should `#[deprecated(since = "...", note = "...", replacement = "...")]` be added to `nexa-sema` in a future authorized freeze-lift ADR, or initially supported via package/manifest compatibility tables (`nexa.compat.manifest/v1`) + `nexa-edit` read-only comment/attribute scanning? | Frozen `nexa-sema` MUST NOT be modified without explicit freeze-lift approval; manifest-level and tooling-level compat checks (`§6.1`–`§6.3`) are unblocked in 11E without touching frozen crates. | Phase 11E / separate freeze-lift decision |
| **OQ-CMP-02** | What is the exact SemVer range syntax adopted across `nexa.toml` (`nexa`, dependency versions) and `adapter.toml` (`nexa_version`) — standard Cargo SemVer (`^1.2`, `>=0.1, <0.2`) unified across both? | Design uses standard SemVer 2.0 range comparisons (`>=0.1.0, <0.3.0` / `^1.2.0`) consistently; exact grammar table to be locked in 11E alongside PubGrub license review (`OQ-PKG-01`). | Phase 11E |

---

## 8. Phase 11A-design Workstream 8 acceptance mapping

- Language version compatibility checks, package compatibility metadata, adapter compatibility, migration diagnostics, deprecation warnings, and deterministic reversible automated migration are all normatively specified (`§6.1`–`§6.6`).
- Preserves all existing Phase 01 baseline sections (`§1`–`§5`) without regression.
- Honest alignment with actual repository state (`c-abi` verified, `python-embedded` experimental, remaining adapters designed; frozen `nexa-sema` untouched; no fake migration claims).

---

## 9. Sources

1. Rust Release Timeline & Editions — <https://devopen.io/rust-release-date/>
2. Cargo Dependency Resolution & Lockfiles — <https://doc.rust-lang.org/cargo/reference/resolver.html>
3. Android 16 KB Page Sizes Mandate — <https://developer.android.com/guide/practices/page-sizes>
