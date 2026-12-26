# Nexa Plugin Security Model (Phase 11 — Workstream 9, normative)

> **Document Status:** Phase 11A normative specification (2026-12-24); Phase 11G security boundary, capability broker, pure-Rust Wasm binary validator, reference Core Wasm sandbox, 4-tier trust/revocation/audit engine, `[[build_extensions]]` guard, and optional `nexa plugin` CLI implemented (2026-12-26). **Wasmtime / WASI 0.3 execution is NOT vendored offline (`E0846 PLG_ENGINE_UNAVAILABLE`, `docs/release/WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`) and `adapters/wasm-plugin-host/adapter.toml` remains `verification = "designed"`.**
> **Decisions:** [ADR-0006](../decisions/ADR-0006-runtime-profile-architecture.md), [ADR-0007](../decisions/ADR-0007-interop-and-nidl-strategy.md), [ADR-0009](../decisions/ADR-0009-agent-safety-and-auto-recovery.md), [ADR-0010](../decisions/ADR-0010-query-based-incremental-compilation.md), [ADR-0046](../decisions/ADR-0046-plugin-sandboxing-capabilities-and-revocation.md).
> **Related Specs:** [SECURITY_MODEL.md](../specification/SECURITY_MODEL.md), [PACKAGE_MANAGER.md](PACKAGE_MANAGER.md), [REGISTRY_SECURITY.md](REGISTRY_SECURITY.md), [SEMANTIC_EDITING.md](SEMANTIC_EDITING.md), [COMPATIBILITY_STRATEGY.md](../specification/COMPATIBILITY_STRATEGY.md), [CLI.md](CLI.md).
> **Report:** `reports/PHASE_11_11A_DESIGN_REPORT.md`.

---

## 1. Scope, normative basis, and non-goals

### 1.1 What this document defines

This document specifies the **Nexa Plugin Security Model** (Phase 11 Workstream 9), covering all 7 required elements from Master Prompt Phase 11 Workstream 9:

1. Plugin taxonomy, permissions, and capability model (§2)
2. Isolation and sandboxing — including why **sandboxing alone does not eliminate every security risk** (§3)
3. Resource limits (§4)
4. Version compatibility (§5)
5. Signature and trust policy (§6)
6. Audit logs (§7)
7. Revocation behavior (§8)

Plus versioned schemas (`nexa.plugin.manifest/v1`, `nexa.plugin.audit/v1`, `nexa.plugin.revocation/v1`), honest current-state boundaries, and security test criteria (§9–§11).

### 1.2 Normative basis & honest current repository state

- **What exists today (2026-12-24):**
  - `adapters/wasm-plugin-host/adapter.toml` (`id = "wasm-plugin-host"`, `strategy = "wasm-component"`, `sandboxed = true`, `permissions = ["clock", "random"]`, `verification = "designed"` — **designed only as of 11A, and still `verification = "designed"` in 11G because Wasmtime / WASI 0.3 is not vendored offline**).
  - `nexa-adapter` (`compiler/nexa-adapter/src/lib.rs`) enforces `sandboxed = true` on `wasm-component` manifests (`ADR-0007`).
  - `Cargo.toml` currently contains **no Wasmtime dependency** (modular dependency policy, Contract §6: *"Plugin support must be optional"*).
- **What exists as of Phase 11G (2026-12-26):**
  - Optional crate `compiler/nexa-plugin` (`#![forbid(unsafe_code)]`, zero external crates.io dependencies, excluded from default `nexa`, `nexa-build`, and `nxr-core`): `nexa.plugin.manifest/v1` strict parser/validator, 7-limit `InvocationBudget`, deny-by-default `CapabilityBroker`, pure-Rust Core Wasm 1.0 / Component Model v1 structural validator (`wasm_validate.rs`), bounded fuel/memory/wall-isolated `ReferenceCoreWasmSandbox`, 4-tier trust & signature verifier, `nexa.lock` v2 digest pinning, monotonic `nexa.plugin.revocation/v1` loader, `Critical`/`High` advisory blocker, canonical secret-redacted `.nexa/audit/plugins.jsonl` logger, and `PluginSessionManager`.
  - Additive `[[build_extensions]]` manifest parser & fail-closed `E0846` build guard (`compiler/nexa-build`).
  - CLI commands `nexa plugin list|info|verify|trust|revoke` (fail-closed `E0846 PLG_PLUGIN_FEATURE_DISABLED` unless compiled with `--features plugins`) and `nexa audit --plugins --json` (`nexa.plugin.audit.summary/v1`).
- **What does NOT exist today:**
  - **No Wasmtime / WASI 0.3 runtime execution in offline builds:** offline vendoring of Wasmtime is infeasible (`docs/release/WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`, `ADR-0046` Phase 11G addendum); `WasmtimeWasi03Engine` fails closed with `E0846` (`PLG_ENGINE_UNAVAILABLE`) rather than fabricating WASI 0.3 support, and `adapters/wasm-plugin-host/adapter.toml` stays `verification = "designed"`.
  - **No OS-level Landlock/seccomp secondary sandboxing yet (`OQ-PLG-02` remains OPEN).**

### 1.3 Non-goals

- **No implementation in 11A-design.**
- **No unrestricted native `.so`/`.dll` third-party plugins loaded in-process.** Untrusted third-party code MUST NEVER run in-process (`ADR-0007`, `SECURITY_MODEL.md` Threat T4/T5).
- **No assumption that WebAssembly sandboxing alone guarantees total security (§3.4).**

---

## 2. Plugin taxonomy, permissions, and capability model

### 2.1 Plugin classes (strict separation of trust boundaries)

| Plugin class | Intended host | Execution engine | Trust boundary |
|---|---|---|---|
| **1. Build extensions** (`[[build_extensions]]` in `nexa.toml`) | `nexa-build` | **Mandatory Wasm Component** (`wasm32-wasip2` / WASI 0.3 via Wasmtime) | Declared read inputs + declared write output dir ONLY; zero network, zero secret env (`ADR-0010`, `SECURITY_MODEL.md` T5, SLSA Build L3). Prefer declarative `[[nidl]]` / `[[assets]]` first! |
| **2. Tooling / Agent / LSP / Studio plugins** (`nxr-plugin`) | `nexa`, `nexa-lsp`, `nexa-agent`, Nexa Studio | **Mandatory Wasm Component** (`wasm32-wasip2` / WASI 0.3) | Deny-by-default host capability broker; untrusted plugins NEVER run in-process. |
| **3. Runtime application plugins** (`nxr-plugin` host profile) | User server/CLI apps (opt-in runtime profile, Contract §6) | Wasm Component by default; native C-ABI/NIDL plugins ONLY when explicitly compiled into a trusted application build (never dynamic dlopen of untrusted third-party binaries) | Strictly opt-in; excluded from `nxr-core`. |

### 2.2 Manifest schema (`nexa.plugin.manifest/v1`)

Every plugin MUST ship a machine-readable manifest declaring identity, compatibility, cryptographic digest, and **explicit minimal permissions** (zero implicit grants, `SECURITY_MODEL.md §1`):

```json
{
  "schema": "nexa.plugin.manifest/v1",
  "id": "org.example.nidl-codegen-extra",
  "name": "extra-nidl-target",
  "version": "0.1.0",
  "plugin_class": "build-extension",
  "host_abi": "nexa.plugin.abi/v1",
  "nexa_compat": ">=0.1.0, <0.3.0",
  "wit_world": "nexa:plugin/build-extension@0.1.0",
  "wasm_sha256": "sha256:<64-hex>",
  "permissions": {
    "fs_read": ["src/**/*.nx", "api/**/*.nidl"],
    "fs_write": ["target/generated/**"],
    "net": [],
    "env": [],
    "clock": "logical",
    "random": "seeded",
    "diagnostics": true,
    "propose_patch": false
  },
  "limits": {
    "max_memory_bytes": 67108864,
    "max_fuel": 500000000,
    "max_wall_ms": 5000,
    "max_output_bytes": 16777216,
    "max_diagnostics": 256
  }
}
```

### 2.3 Normative capability rules (`[Decided]`, ADR-0046)

1. **Deny-by-default (`SECURITY_MODEL.md §1`):** Every permission array (`fs_read`, `fs_write`, `net`, `env`) defaults to empty `[]`; `propose_patch` defaults to `false`. Any undeclared host call fails immediately with `PLG_PERMISSION_DENIED` and writes an audit log entry.
2. **Host-mediated capability broker:** Plugins NEVER receive raw OS file descriptors, raw environment maps, raw sockets, or raw memory pointers into the host process. Every host interaction crosses a narrow, validated WIT host-interface boundary (`nexa:plugin/host@0.1.0`).
3. **Path containment & symlink defense:** Host file reads/writes for a plugin MUST canonicalize every path and reject:
   - absolute paths outside workspace root,
   - `..` traversal segments,
   - symlinks escaping the declared `fs_read` / `fs_write` globs or workspace root,
   - writes outside the plugin's declared `fs_write` output directory (plugins MUST NEVER overwrite user source files directly!).
4. **Patch proposal instead of direct source write:** Tooling/agent plugins that wish to suggest code edits MUST return structured `nexa.semantic_edit.op/v1` proposals to the host — which are then checked against `ADR-0009` (T0–T3), `ADR-0034` (Core write gate), and Stage E (`.nexa/agent-tx/`). A plugin CANNOT bypass user approval or Tier 3 blocks!
5. **Secret redaction (Threat T6):** `env` access is always denied (`[]`) for build extensions; even for explicitly granted tooling plugins, env vars matching secret patterns (`*KEY*`, `*TOKEN*`, `*SECRET*`, `*PASSWORD*`) and `.env`/key files are unconditionally blocked and redacted as `"[REDACTED]"`.
6. **No network by default:** `net` is `[]` for all build extensions (SLSA Build L3 / `SECURITY_MODEL.md` T5). Any future network capability for tooling plugins requires explicit host allowlist (`host:port` only, HTTPS verified via host TLS, no raw sockets, no `localhost`/link-local SSRF unless explicitly granted).

---

## 3. Isolation and sandboxing (including "why sandboxing alone is insufficient")

### 3.1 WebAssembly Component Model + Wasmtime isolation (`ADR-0046`)

- **Engine:** Audited Wasmtime runtime with Component Model / WASI 0.3 (`wasm32-wasip2`) **strictly behind an optional Cargo feature flag / separate crate (`compiler/nexa-plugin`)** so the core compiler and `nxr-core` remain small and dependency-minimal (Contract §6).
- **Memory safety & isolation:** Each plugin invocation runs in a fresh isolated Wasmtime `Store` and linear memory instance with bounds-checked memory accesses, zero shared memory with the host, zero raw host pointers, and zero ambient WASI preopened directories.
- **Crash containment:** Any Wasm trap (`unreachable`, out-of-bounds memory, integer divide-by-zero, stack exhaustion, fuel exhaustion, epoch timeout) MUST terminate ONLY that plugin invocation cleanly and return a structured diagnostic (`PLG_TRAP` / `PLG_LIMIT_EXCEEDED`), NEVER panicking or crashing the host `nexa`/LSP/Studio process.
- **Single-invocation freshness:** Each invocation starts with clean linear memory (no cross-request state leakage between unrelated files or projects unless an explicit scoped session is requested).

### 3.2 Defense in depth — why sandboxing alone does NOT eliminate every security risk (`[Decided]`, Master Prompt Phase 11 W9)

Master Prompt Phase 11 Workstream 9 explicitly mandates: *"Use WebAssembly sandboxing where appropriate, but do not assume sandboxing alone eliminates every security risk."* Accordingly, Nexa documents and mitigates six residual risks that survive Wasm linear-memory isolation:

| Residual risk (outside pure Wasm memory isolation) | Concrete attack / failure mode | Mandatory mitigation in this model |
|---|---|---|
| **1. Host capability-broker bugs** | Vulnerability in Nexa's Rust host shim (path normalization, TOCTOU symlink swap, malformed UTF-8/pointer bounds when copying across WIT boundary) lets a malicious plugin escape declared globs or corrupt host memory | Minimal audited broker surface, `unsafe_code = "forbid"` in `nexa-plugin` Rust crate, strict UTF-8/length validation (`T7`), canonical root-pinned path resolution (`openat`-style / canonicalize check), negative security tests |
| **2. Compiler/build output poisoning (semantic abuse)** | A sandboxed build extension with legitimate `fs_write: ["target/generated/**"]` emits malicious/backdoored generated `.nx` source code, or injects `#[link(...)]` / `extern "C"` directives (`T5`, `T9`) | Generated output tracked explicitly in build graph + SHA-256 logged in `nexa.plugin.audit/v1`; `nexa audit --plugins` lists every active build extension; permission & digest pinned in `nexa.lock` and reviewed in PR diffs |
| **3. Supply-chain compromise of the `.wasm` binary itself** | A malicious or hijacked plugin author publishes a valid Wasm component that exfiltrates granted file contents (e.g., source code read under `fs_read`) or produces subtly backdoored code | Mandatory SHA-256 digest pinning (`nexa.lock` / `nexa.plugins.lock`), publisher signature verification (§6), strict `net: []` default (blocks exfiltration!), capability diff alerts on upgrade, revocation feed (§8) |
| **4. Side channels & resource amplification** | High-frequency host-broker calls (e.g., 100,000 filesystem stat/read calls within fuel budget), cache-timing leaks, or oversized host allocations triggered by small Wasm arguments | Per-invocation **host-call counter limit** (`max_host_calls`, default `10,000`), strict `max_output_bytes`, `max_memory_bytes`, `max_wall_ms` epoch timeout, and `max_diagnostics` (§4) |
| **5. Underlying Wasmtime / host-OS vulnerabilities** | CVE in Wasmtime JIT/runtime or OS kernel | Pin minimum patched Wasmtime release (`>= 27` per `adapters/wasm-plugin-host`, track security advisories), run Wasmtime with Cranelift bounds-checking + signal handlers enabled, keep Wasmtime optional outside compiler core |
| **6. Confused-deputy / privilege escalation via Agent/LSP** | A compromised IDE/Studio plugin tricks the user or Agent API into auto-applying a `T2`/`T3` patch or reading secrets | Plugins CANNOT invoke `patch/apply` directly; all edits flow through `ADR-0009` T0–T3 + `ADR-0034` Core gate + explicit user approval; secrets redacted at host boundary (`T6`) |

---

## 4. Resource limits (normative defaults)

Every plugin invocation MUST enforce deterministic, host-enforced limits (analogous to `ADR-0033` deterministic preview budgets):

| Resource dimension | Hard default ceiling | Violation behavior |
|---|---|---|
| Linear memory (`max_memory_bytes`) | `64 MiB` (67,108,864 bytes) | Trap cleanly (`PLG_MEMORY_LIMIT`), log audit event, abort invocation |
| Instruction fuel (`max_fuel`) | `500_000_000` Wasm instructions | Trap cleanly (`PLG_FUEL_EXCEEDED`), stop infinite loops deterministically |
| Wall-clock epoch timeout (`max_wall_ms`) | `5_000 ms` (build ext) / `2_000 ms` (LSP/Studio interactive) | Epoch interruption cancels invocation (`PLG_TIMEOUT`) — prevents host hangs even in host calls |
| Host-broker calls (`max_host_calls`) | `10_000` calls per invocation | Reject with `PLG_HOST_CALL_LIMIT` |
| Output bytes (`max_output_bytes`) | `16 MiB` (16,777,216 bytes) | Reject with `PLG_OUTPUT_TOO_LARGE` |
| Diagnostic count (`max_diagnostics`) | `256` per invocation | Truncate + emit `PLG_DIAGNOSTIC_LIMIT` |
| Nesting / payload depth across WIT | `64` levels | Reject with `PLG_INVALID_PAYLOAD` |

**Note:** Unlike deterministic preview budgets, wall-clock timeout (`max_wall_ms`) is a **security liveness guard** only and MUST NOT influence deterministic artifact content (reproducible builds require deterministic fuel + inputs, never wall-clock timestamps!).

---

## 5. Version compatibility

Aligned with [COMPATIBILITY_STRATEGY.md](../specification/COMPATIBILITY_STRATEGY.md) Axes 3–5:

1. **Host ABI (`host_abi: "nexa.plugin.abi/v1"`):** Explicit major version integer. Incompatible `host_abi` major version MUST refuse to load (`PLG_ABI_MISMATCH`).
2. **WIT interface version (`wit_world`):** Component Model imports/exports are strictly typed by WIT worlds (`nexa:plugin/<class>@<major>.<minor>`). Missing required exports or incompatible major version fail deterministically at instantiation (`PLG_WIT_MISMATCH`).
3. **Nexa compiler range (`nexa_compat`):** Plugin manifest declares supported Nexa SemVer range (e.g., `>=0.1.0, <0.3.0`). Host validates range before instantiation (`PLG_NEXA_INCOMPATIBLE`).
4. **Cross-version binary rule:** Per `COMPATIBILITY_STRATEGY.md §1 Axis 4`, Nexa internal Rust/compiler ABI is unstable across compiler versions; therefore cross-version plugins MUST use the **Wasm Component Model** (or C ABI via NIDL for trusted native libraries) — NEVER raw Rust dynamic linking!

---

## 6. Signature and trust policy

### 6.1 Closed trust tiers

Every plugin loaded by Nexa is assigned exactly one explicit trust level before instantiation:

| Trust level | Criteria | Default policy |
|---|---|---|
| **`trusted-first-party`** | Built-in official `nexa-*` plugin, pinned SHA-256 verified against distribution manifest | Allowed (within declared permissions) |
| **`signed-verified-publisher`** | Valid signature (Sigstore OIDC transparency log or pinned Ed25519 offline trust root) matching publisher allowlist AND exact SHA-256 digest in `nexa.lock` | Allowed within granted permissions |
| **`explicit-user-approved-local`** | Local development plugin whose exact `.wasm` SHA-256 digest was explicitly approved by the user in project/user trust config (`nexa.plugins.lock` or CLI `--trust-plugin-sha256 <hex>`) | Allowed for that exact digest & scope ONLY; invalidates if `.wasm` bytes change! |
| **`untrusted-blocked`** | Unsigned remote plugin, digest mismatch, unknown publisher, or unapproved local plugin | **BLOCKED (`PLG_UNTRUSTED`)** — never executes! |

### 6.2 Integrity pinning

1. Every external plugin MUST be pinned by exact `sha256:<64-hex>` digest in `nexa.lock` (or `nexa.plugins.lock`). Digest mismatch aborts immediately (`PLG_INTEGRITY_FAILED`).
2. Changing ANY byte of a local `.wasm` binary automatically drops it back to `untrusted-blocked` until re-verified/re-approved (prevents silent local binary swap!).
3. **No custom cryptography (`SECURITY_MODEL.md §4`):** Ed25519 / Sigstore / SHA-256 verification MUST use audited cryptographic crates or OS primitives — never hand-rolled crypto.

---

## 7. Audit logs (`nexa.plugin.audit/v1`)

Every plugin lifecycle event MUST be recorded in a deterministic, append-only structured audit log (`.nexa/audit/plugins.jsonl`, surfaced via `nexa audit --plugins --json`):

```json
{
  "schema": "nexa.plugin.audit/v1",
  "event_id": "plg-evt-00042",
  "timestamp_epoch": 1798134400,
  "plugin_id": "org.example.nidl-codegen-extra",
  "plugin_version": "0.1.0",
  "wasm_sha256": "sha256:ab...",
  "trust_level": "signed-verified-publisher",
  "signature_verified": true,
  "action": "host_fs_write",
  "target": "target/generated/api.nx",
  "decision": "allowed",
  "permissions_active": ["fs_read:src/**/*.nx", "fs_write:target/generated/**"],
  "limits_observed": {"peak_memory_bytes": 4194304, "fuel_consumed": 1200000, "host_calls": 7},
  "revocation_checked": true
}
```

Audited events MUST include:
- `plugin_load` (allowed or blocked, with digest & trust level)
- `permission_grant` / `permission_denied` (exact requested capability & target)
- `limit_exceeded` (memory, fuel, timeout, output, host calls)
- `patch_proposed` (links to `plan_id` / `tx_id` in `.nexa/agent-tx/`)
- `revocation_blocked` (exact advisory/revocation ID)

Secret values MUST NEVER appear in audit logs (`[REDACTED]` enforced).

---

## 8. Revocation behavior (`nexa.plugin.revocation/v1`)

1. **Revocation sources:**
   - Signed registry advisory / revocation feed (`nexa.registry.advisory/v1`, `REGISTRY_SECURITY.md §8`).
   - Signed local / enterprise policy revocation file (`nexa.plugin.revocation/v1`):

```json
{
  "schema": "nexa.plugin.revocation/v1",
  "sequence": 7,
  "issued_epoch": 1798134400,
  "revoked_digests": [
    {"wasm_sha256": "sha256:dead...", "reason": "NXSA-2026-0002: supply-chain backdoor", "severity": "critical"}
  ],
  "revoked_publishers": [
    {"publisher_key": "ed25519:...", "reason": "Compromised signing key", "effective_epoch": 1798130000}
  ]
}
```

2. **Fail-closed enforcement (`[Decided]`, ADR-0046):**
   - Revocation lists are checked BEFORE plugin instantiation (and re-checked by `nexa audit --plugins`).
   - Any plugin whose `wasm_sha256` appears in `revoked_digests` OR whose publisher key appears in `revoked_publishers` MUST be **immediately blocked (`PLG_REVOKED`)** with exit code `1` and an audit log entry (`revocation_blocked`).
   - **No silent bypass for critical/malware revocations:** Critical/high-severity revocations MUST NOT be silently bypassed; even in emergency local diagnostics, refusing execution fail-closed is the default. If a non-critical advisory exists, policy is configurable strictly via explicit `--allow-advisory <id>` recorded loudly in the audit log.
3. **Mid-session revocation & clean teardown:**
   - In long-lived `nexa lsp` / `nexa agent` sessions, reloading the revocation list or receiving an updated advisory feed MUST immediately drop active Wasmtime `Store` instances for revoked plugins and refuse subsequent invocations until the plugin is upgraded to a non-revoked digest.

---

## 9. Diagnostic codes (`E0844` / `PLG*` family)

Phase 11 allocates stable plugin security diagnostics in the unused `E0844`–`E0849` build/tooling range (`PACKAGE_MANAGER.md`) and plugin namespace:

| Code | Meaning |
|---|---|
| `E0844` | Plugin permission denied (undeclared `fs_read`, `fs_write`, `net`, `env`, or `propose_patch` capability) |
| `E0845` | Plugin resource limit exceeded (memory, fuel, wall timeout, host-call cap, output cap) |
| `E0846` | Plugin trust / signature / ABI mismatch or revoked (see disjoint table below) |

**Disjoint Phase 11E/11F/11G tooling code allocation (`E0844`–`E0849`):**
- `E0844` — Plugin capability / permission denied (`PLUGIN_SECURITY.md`)
- `E0845` — Plugin resource limit exceeded (`PLUGIN_SECURITY.md`)
- `E0846` — Plugin trust / signature / ABI mismatch or revoked (`PLUGIN_SECURITY.md`)
- `E0847` — Native CPU/memory profiling unavailable on host (`LSP_DEBUGGER_PROFILER.md`)
- `E0848` — Registry protocol / index rollback / freeze violation (`REGISTRY_SECURITY.md`)
- `E0849` — Reserved for Phase 11 tooling

---

## 10. OPEN questions (recorded, not resolved here)

| ID | Exact question | Constraints in this design | Owner / when |
|---|---|---|---|
| **OQ-PLG-01** | Should `nexa-plugin` vendor Wasmtime (matching `ADR-0028` offline vendoring pattern for `rustybuzz`) or keep Wasmtime behind an opt-in non-default Cargo feature / separate workspace crate (`exclude` or `--features plugins`) so default offline compiler builds remain zero-Wasmtime? | Contract §6 mandates plugin support MUST be optional and excluded from minimal builds; `Cargo.toml` currently has no Wasmtime dependency. Keeping `nexa-plugin` optional isolates default build time and binary size. **12B reconciliation note:** the feasibility decision is recorded (do not vendor; optional feature only — `docs/release/WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md` §3) and PD-4 keeps Wasmtime out of the RC. Register status stays OPEN pending an owner register update; execution remains unavailable (`E0846`). | Phase 11G architecture spike & offline wheel/vendor feasibility check |
| **OQ-PLG-02** | How should OS-level secondary sandboxing (Linux Landlock / seccomp-bpf / non-root container) combine with Wasmtime on Tier 1 Linux hosts (defense-in-depth `SECURITY_MODEL.md` T11)? | Wasmtime linear memory + capability broker are mandatory; Landlock/seccomp is additive defense-in-depth on Linux, not a cross-platform replacement for Wasmtime. | Phase 11G / Phase 12 security hardening |

---

## 11. Acceptance criteria for Phase 11G implementation

1. **Capability enforcement:** Negative security tests prove a Wasm plugin attempting undeclared `fs_read`, `fs_write`, `../` traversal, symlink escape, `env` secret read, or `net` socket fails cleanly with `E0844` and records a `permission_denied` audit event.
2. **Resource limit containment:** Negative security tests prove an infinite-loop Wasm plugin traps cleanly on fuel exhaustion, an OOM allocation traps cleanly on `max_memory_bytes`, and a wall-hanging host call triggers epoch timeout (`E0845`) without crashing the host process.
3. **Trust & integrity:** Negative tests prove untrusted/unsigned plugins and digest-mismatched plugins are blocked (`E0846`) without execution.
4. **Revocation:** Negative test proves adding a loaded plugin's `wasm_sha256` to `nexa.plugin.revocation/v1` immediately blocks loading (`PLG_REVOKED`) and tears down active session instances.
5. **Audit completeness:** `nexa audit --plugins --json` emits valid `nexa.plugin.audit/v1` entries with zero secret leakage and verifies every active plugin digest and permission set.
