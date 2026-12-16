# Versioning, Editions & Compatibility Strategy

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Reference Precedent:** Rust 6-week train + opt-in Editions [1](https://devopen.io/rust-release-date/), Cargo SemVer & lockfiles [2](https://doc.rust-lang.org/cargo/reference/resolver.html), Android API/page-size policies [3](https://developer.android.com/guide/practices/page-sizes).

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

To avoid Kotlin/Compose/Gradle-style opaque version conflicts, Nexa plans a machine-readable **Compatibility Registry** JSON index mapping:
- Nexa compiler version ↔ supported Editions
- `nxr-*` runtime profile versions ↔ minimum OS / Android API / NDK versions
- Adapter pack versions ↔ target foreign runtime versions (e.g., Python 3.12–3.15 limited ABI, OpenJDK 25 FFM, WASI 0.3.0/0.3.1, SQLite 3.x)
- Known breaking CVEs / yanked packages (consumed by `nexa audit` / resolver warnings).

---

## 6. Sources

1. Rust Release Timeline & Editions — <https://devopen.io/rust-release-date/>
2. Cargo Dependency Resolution & Lockfiles — <https://doc.rust-lang.org/cargo/reference/resolver.html>
3. Android 16 KB Page Sizes Mandate — <https://developer.android.com/guide/practices/page-sizes>
