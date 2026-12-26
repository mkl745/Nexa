# Nexa Registry Protocol & Trust Model (Phase 11 — Workstream 6, normative; local client & conformance harness implemented, no public service)

> **Document Status:** Normative protocol and trust-model specification (2026-12-24); local client & protocol conformance harness implemented in Phase 11E/11G (2026-12-26). **No public registry service exists or is operated.**
> **HONESTY BANNER:** **No public Nexa registry service has been created, deployed, operated, or authorized, and no packages have been published.** Operating a public registry or publishing public packages/services requires separate explicit authorization per Master Prompt Phase 11 Workstream 6 and Contract §9.
> **Decisions:** [ADR-0015](../decisions/ADR-0015-package-resolver-and-mirror-format.md), [ADR-0044](../decisions/ADR-0044-package-lockfile-v2-and-registry-trust-model.md).
> **Related Specs:** [PACKAGE_MANAGER.md](PACKAGE_MANAGER.md), [PLUGIN_SECURITY.md](PLUGIN_SECURITY.md), [COMPATIBILITY_STRATEGY.md](../specification/COMPATIBILITY_STRATEGY.md), [SECURITY_MODEL.md](../specification/SECURITY_MODEL.md), [MODULE_SYSTEM.md](../specification/MODULE_SYSTEM.md).
> **Report:** `reports/PHASE_11_11A_DESIGN_REPORT.md`.

---

## 1. Scope, normative basis, and non-goals

### 1.1 What this document defines

This document specifies the **Nexa Registry Protocol and Trust Model** (Phase 11 Workstream 6) *before* any public registry is ever operated, covering all 10 required elements from Master Prompt Phase 11 Workstream 6:

1. Package identity (§2)
2. Ownership (§3)
3. Publishing authorization (§4)
4. Immutable versions (§5)
5. Checksums and signatures where appropriate (§6)
6. Yank and deprecation policy (§7)
7. Vulnerability reporting (§8)
8. Mirrors and availability (§9)
9. Abuse and malware handling (§10)
10. Versioned wire schemas and client/server conformance requirements (§11–§12)

### 1.2 Normative basis

This protocol implements and refines [ADR-0015](../decisions/ADR-0015-package-resolver-and-mirror-format.md) (**`nexa-index/v1`** static, zero-database, content-addressed sparse HTTP / `file://` mirror architecture) under the threat model of [SECURITY_MODEL.md](../specification/SECURITY_MODEL.md) (Threats T2, T3, T5, T12; SLSA v1.2; Sigstore keyless OIDC; zero code execution on fetch).

### 1.3 Non-goals

- **No public service creation, hosting, DNS, domain registration, account provisioning, or package publishing.**
- No blockchain / token / decentralized-consensus registry design (rejected as unnecessary complexity violating Contract §4).
- No server-side execution of user package code during indexing, validation, or publishing.

---

## 2. Package identity

1. **Canonical identifier:** A registry package identity is the tuple `(registry_id, package_name, semver_version)`:
   - `registry_id`: canonical HTTPS origin (or `file://` root) + logical registry alias configured by the consumer (e.g., `nexa-official`, `mirror-local`).
   - `package_name`: lowercase ASCII matching `^[a-z][a-z0-9_-]{0,63}$`, preserving `-` and `_` as distinct characters (`MODULE_SYSTEM.md §2`).
   - `version`: strict SemVer 2.0.0 (`MAJOR.MINOR.PATCH[-PRERELEASE][+BUILD]`).
2. **Namespace & typosquatting defenses (Threat T2):**
   - Official / first-party standard ecosystem packages MUST reside in an explicit verified namespace or reserved prefix (e.g., `nexa-*`, `nxr-*`) protected by registry policy.
   - The registry control plane MUST reject names that collide with existing packages after normalizing `-`/`_` (e.g., `json_codec` vs `json-codec` MUST require distinct explicit ownership approval or be blocked as high-risk confusable) and MUST reject Unicode / punycode / homoglyph lookalikes (ASCII-only name grammar prevents Unicode homographs at the syntax layer!).
   - Built-in/reserved names (`std`, `core`, `nexa`, `src`, `test`, `target`, `build`) are permanently reserved.

---

## 3. Ownership

1. **Scoped ownership records:** Every package name has an explicit ownership list (`owners: [PrincipalId]`, minimum `1`, optional organization/team group).
2. **Initial reservation:** First authorized publish of an unclaimed valid name grants ownership to the publishing principal(s) ONLY after passing automated name-similarity screening and license/metadata validation. Confusable names (edit distance ≤ 2 to high-download packages) require manual moderation review before grant.
3. **Ownership management & transfer:**
   - Adding/removing owners or transferring package ownership MUST require multi-factor confirmation by an existing owner, emit an immutable audit event, notify existing owners, and enforce a configurable **ownership-transfer cooldown** (e.g., 72 hours) during which existing consumers and security watchers can flag hijack attempts.
   - Account recovery (lost 2FA / departed sole maintainer) MUST follow a documented, time-locked, auditable recovery procedure with a mandatory waiting period — never opaque silent takeover.
4. **Orphan / abandonment policy:** Packages whose maintainers are unresponsive MAY be adopted only after documented outreach attempts, a public waiting window, and registry administrator review; existing published versions remain immutable and unaltered.

---

## 4. Publishing authorization

1. **Human / CI authentication:**
   - Publishing to a registry requires authenticated identity with **mandatory MFA / WebAuthn hardware key** for owner accounts.
   - CI publishing SHOULD use **OIDC short-lived identity tokens** (e.g., GitHub Actions / CI OIDC bound to exact repository + workflow ref) rather than long-lived static API tokens. Scoped API tokens (if supported for private mirrors) MUST be package-scoped, expiration-bounded, hashed at rest, and revocable instantly.
2. **SLSA v1.2 provenance & isolated publishing (Threat T12, `SECURITY_MODEL.md §3`):**
   - Registry publishing endpoints MUST NOT accept arbitrary unsigned build artifacts claiming official/first-party status. Official packages SHOULD include verifiable **SLSA v1.2 build provenance attestations** (ideally Build L3 isolated signing job separate from build execution).
   - **No server-side build execution:** The registry accepts pre-built deterministic `.nxpkg` source/package archives, validates their metadata/SHA-256/license/size limits/signature, and stores them as opaque immutable blobs.
3. **Two-phase publish (staging → immutable commit):**
   - Phase 1 (Staging): Upload `.nxpkg` archive to quarantine staging area; verify archive structure (no tar-slip, bounded size, valid `nexa.toml`, valid SPDX license, valid `nexa.compat.manifest/v1`, valid SHA-256, zero path traversal, optional malware/secret scan).
   - Phase 2 (Atomic commit): If all checks pass and `(name, version)` does not already exist, atomically insert archive into content-addressed `archives/sha256/<hh>/<sha256>.nxpkg`, append JSONL line to `index/<shard>/<pkg>`, increment monotonic `index-root.json` sequence, and sign updated `index-root.json`.

---

## 5. Immutable versions

1. **Absolute immutability (`[Decided]`, ADR-0015, ADR-0044):**
   - Once `(registry_id, package_name, version)` is published, its archive bytes, `sha256` digest, manifest metadata, and dependency declarations are **PERMANENTLY IMMUTABLE**.
   - Re-uploading the same `(name, version)` — even by the original owner — MUST be rejected with HTTP `409 Conflict` (`REG_VERSION_IMMUTABLE`).
   - Corrupted, buggy, or compromised releases MUST be remediated exclusively by publishing a new SemVer patch version (e.g., `1.2.4`) and yanking (or emergency-revoking) the affected version (`1.2.3`).
2. **No deletion of published archives:** Published `.nxpkg` blobs MUST NOT be silently deleted from standard mirrors (deleting breaks reproducible historical lockfiles). Exception: court-ordered / illegal content / active malware quarantine handled via documented emergency revocation list (§10) and tombstone marker.

---

## 6. Checksums and signatures where appropriate

Cryptographic verification in `nexa-index/v1` (`ADR-0015`, `SECURITY_MODEL.md §4` — never roll custom crypto):

| Artifact | Integrity / authenticity mechanism | Mandatory? | What it proves (and does NOT prove) |
|---|---|---|---|
| `.nxpkg` archive | **SHA-256 content digest** (`sha256:<64-hex>`) in index entry AND `nexa.lock` | **Mandatory** | Proves byte integrity against corruption/tampering relative to the index & lockfile. Does NOT prove author identity alone. |
| `index/<shard>/<pkg>` JSONL | **SHA-256 entry digest** + inclusion hash in signed `index-root.json` | **Mandatory** | Proves index lines have not been altered out of band. |
| `index-root.json` | **Signed envelope** (`index-root.sigstore.json` or Ed25519 offline mirror signature) with monotonic `sequence` + `expires_epoch` | **Mandatory for remote/mirror registries** (optional bypass ONLY for explicitly untrusted local `file://` dev fixtures unless `--require-signatures` set) | Proves index freshness and prevents **rollback attacks** (downgrading to an old index hiding a security advisory) and **freeze attacks** (stale expired index). |
| `.nxpkg.sigstore.json` | **Sigstore bundle** (keyless OIDC + Fulcio cert + transparency log entry) or detached Ed25519 maintainer signature | **Recommended where appropriate** (mandatory for official/first-party registry releases; optional for private/internal mirrors) | Proves *which identity/CI workflow* produced and uploaded the archive at a logged timestamp. **Does NOT prove the code is bug-free or malware-free.** |

**Honest security boundary:** Signatures establish provenance and tamper-evidence; they NEVER replace code review, capability auditing, sandboxing, or vulnerability advisories.

---

## 7. Yank and deprecation policy

1. **Yanking (`yanked: true`, `yanked_reason`, `yanked_epoch`):**
   - Any package owner MAY yank a specific version at any time (instantly reflected in `index/<shard>/<pkg>` and signed `index-root.json`).
   - **Effect of yank:** New dependency resolutions (`nexa update`, fresh `nexa build`) MUST NOT select a yanked version (`E0839`). Existing `nexa.lock` files pinning a yanked version MAY continue to build if SHA-256 passes, UNLESS blocked by an active security advisory or `--deny-yanked` (`MODULE_SYSTEM.md §6`).
   - Yanking is **reversible** by the owner (unyank allowed unless revoked for malware/security), and every yank/unyank records an auditable reason and timestamp.
2. **Package deprecation (`deprecated: { message, replacement? }`):**
   - Deprecation is **advisory, non-blocking** metadata on a package or version range. Resolving a deprecated package/version emits a structured warning (`W0844`) naming the deprecation reason and suggested replacement, without breaking builds.
3. **Emergency revocation (security/malware, §10):**
   - Distinct from owner-initiated yank. Emergency revocation is enforced via the signed advisory/revocation feed (§8) and blocks even locked consumers by default when severity is `critical`/`high` (`E0843`).

---

## 8. Vulnerability reporting and advisory feed

1. **Coordinated disclosure channel:**
   - Registries operating publicly MUST provide a private encrypted security reporting channel (e.g., `security.txt`, private advisory draft space) allowing reporters and maintainers to coordinate fixes before public disclosure.
2. **Machine-readable advisory schema (`nexa.registry.advisory/v1`):**
   Published as a signed static JSON feed (compatible with OSV field concepts, deterministic sorted keys):

```json
{
  "schema": "nexa.registry.advisory/v1",
  "advisory_id": "NXSA-2026-0001",
  "cve_id": "CVE-2026-XXXXX",
  "package": "http_client",
  "registry": "nexa-official",
  "affected_versions": "<0.2.4",
  "patched_versions": [">=0.2.4"],
  "severity": "high",
  "summary": "Header parsing memory exhaustion on malformed Content-Length",
  "published_epoch": 1798134400,
  "withdrawn": false,
  "references": ["https://example.org/advisories/NXSA-2026-0001"]
}
```

3. **Client integration:**
   - `nexa audit --deps` and the package resolver (`ADR-0015`, `PACKAGE_MANAGER.md §12`) consume signed `nexa.registry.advisory/v1` feeds, enforce `[security] advisory-policy = "deny-vulnerable"` (`E0843`), and surface exact patched versions.
   - **Honest note:** A CVE/advisory database is only as complete as reports submitted to it; absence of an advisory NEVER proves a package is vulnerability-free.

---

## 9. Mirrors and availability

Aligned with [ADR-0015](../decisions/ADR-0015-package-resolver-and-mirror-format.md):

1. **Static, zero-DB read plane:** Because `nexa-index/v1` consists exclusively of immutable content-addressed blobs (`archives/sha256/...`), append-only JSONL shard files (`index/<shard>/<pkg>`), `config.json`, and signed `index-root.json`, any static HTTP server, CDN, S3 bucket, or air-gapped `file://` directory can host a complete mirror with zero dynamic database dependency.
2. **Mirror sync & integrity verification:**
   - A mirror replicates `config.json`, signed `index-root.json` (+ `.sigstore.json`), `index/**`, `advisories/**`, and `archives/sha256/**`.
   - Clients verify signatures **end-to-end against the upstream registry's pinned root key / trust policy** even when fetching through an untrusted third-party mirror! A compromised mirror cannot forge packages or silently downgrade index sequence numbers (`E0840`).
3. **Air-gapped & degraded availability:**
   - Air-gapped environments use `nexa vendor` + `file://` mirrors with `--offline --locked --frozen`.
   - Local `pkg-cache/sha256/` allows full offline rebuilds of locked projects even when upstream registries are unreachable.

---

## 10. Abuse and malware handling

1. **Preventing install-time execution:** Because Nexa package fetch and unpack execute **zero code** (`ADR-0010`, `ADR-0015`), classic `npm postinstall` credential stealers are structurally eliminated.
2. **Publishing-time screening (automated, zero execution):**
   - Static checks on submitted `.nxpkg`: archive safety (no tar-slip/bombs), size limits, valid SPDX license, no obvious embedded private keys/credentials (secret-pattern scanner), typosquatting/confusable distance check against existing packages, permission-escalation diff alert (`[permissions]` expanded in a patch release triggers explicit review/flag!).
   - Capability auditability: Nexa packages declare `[permissions]` (`net`, `fs`, `env`); expanding permissions in an update is highlighted prominently by `nexa update --dry-run` and `nexa audit --permissions`.
3. **Malware quarantine & revocation response:**
   - Documented incident response process (takedown SLA, security team authority).
   - Compromised versions are immediately added to the signed revocation/advisory feed (`nexa.registry.advisory/v1` / `index-root.json` revocation digest) so clients fail closed (`E0843`/`E0840`).
   - Abusive accounts (malware upload, spam, typosquatting campaigns) are suspended and their tokens revoked; a public transparency log records moderation actions without exposing victim reporter identities.

---

## 11. Versioned registry protocol schemas (`nexa-index/v1`)

All files in a `nexa-index/v1` root follow deterministic canonical serialization:

### 11.1 `config.json` (`nexa.registry.config/v1`)

```json
{
  "schema": "nexa.registry.config/v1",
  "protocol": "nexa-index/v1",
  "dl": "archives/sha256/{hh}/{sha256}.nxpkg",
  "advisories": "advisories/advisories.json",
  "index_root": "index-root.json",
  "signatures": {
    "required": true,
    "root_public_keys": ["ed25519:<hex-pubkey>"],
    "sigstore_issuer": "https://token.actions.githubusercontent.com"
  }
}
```

### 11.2 `index-root.json` (`nexa.registry.root/v1`)

```json
{
  "schema": "nexa.registry.root/v1",
  "registry_id": "mirror-local",
  "sequence": 42,
  "generated_epoch": 1798134400,
  "expires_epoch": 1798220800,
  "index_tree_sha256": "sha256:<hex-of-sorted-index-shards>",
  "advisories_sha256": "sha256:<hex-of-advisories-feed>"
}
```

### 11.3 `index/<shard>/<pkg>` JSONL entry (`nexa.registry.entry/v1`)

One compact JSON object per line, one line per published SemVer version in ascending version order:

```json
{
  "schema": "nexa.registry.entry/v1",
  "name": "http_client",
  "version": "0.2.0",
  "edition": "2027",
  "nexa_compat": ">=0.1.0, <0.3.0",
  "license": "Apache-2.0",
  "published_epoch": 1798000000,
  "yanked": false,
  "yanked_reason": null,
  "deprecated": null,
  "sha256": "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
  "size_bytes": 18432,
  "features": {"default": ["tls"], "tls": [], "tracing": ["metrics"]},
  "dependencies": [
    {"name": "json_codec", "req": "^1.2.0", "optional": false, "default_features": true, "features": [], "target": null}
  ],
  "permissions": {"net": ["connect:443"], "fs": ["read:./certs"], "env": []},
  "sigstore_sha256": "sha256:<optional-digest>"
}
```

---

## 12. OPEN questions (recorded, not resolved here)

| ID | Exact question | Constraints in this design | Owner / when |
|---|---|---|---|
| **OQ-REG-01** | Which concrete transparency log & Sigstore trust root should an official public Nexa registry publish its signing policy under when one is eventually authorized? | v1 supports pluggable `root_public_keys` (Ed25519) and Sigstore OIDC verification in `config.json`; no public trust root is provisioned in 11A-design. | Separate registry-authorization milestone (post-Phase 11) |
| **OQ-REG-02** | Should package namespaces (e.g., `@org/pkg` vs flat lowercase `pkg` with org-verified prefixes `org-pkg`) be adopted for multi-organization disambiguation? | `MODULE_SYSTEM.md §2` currently specifies flat lowercase `[a-z][a-z0-9_-]*`; introducing `@org/pkg` would require a `MODULE_SYSTEM.md` grammar update. | Ecosystem design review before any public registry launch |

---

## 13. Conformance verification (without operating a public registry)

Phase 11E/11G implement a **local conformance harness** (`compiler/nexa-pkg/src/conformance.rs`, exercised by `compiler/nexa-pkg/tests/registry_conformance.rs`) covering:
- Flat lowercase package name grammar (`^[a-z][a-z0-9_-]{0,63}$`, reserved name rejection, keeping `OQ-REG-02` namespace policy explicitly **OPEN**).
- Local `file://` mirror verification (`config.json`, `index-root.json`, `index/<shard>/<pkg>` JSONL, content-addressed `.nxpkg` SHA-256) and ephemeral loopback HTTP/1.1 conformance harness bound **strictly to `127.0.0.1:0`** (loopback only, never `0.0.0.0`, never public).
- Negative conformance verification rejecting sequence rollback (`E0840`), expired/frozen `index-root.json` (`E0840`), tampered detached signatures (`E0840`), tampered `.nxpkg` digests (`E0837`) and archives (`E0838`), and yanked versions (`E0839`), plus advisory feed blocking (`E0843`).

**It NEVER binds `0.0.0.0`, deploys a public server, registers domains, or publishes real packages.**

---

## 14. Design-level acceptance mapping

- All 10 Master Prompt Phase 11 Workstream 6 elements are normatively specified with versioned schemas (`§2`–`§11`).
- Full alignment with `ADR-0015` (`nexa-index/v1`) and `SECURITY_MODEL.md` (T2, T3, T5, T12).
- Explicit honesty: **no public registry service exists or is authorized** (the protocol/trust specification governs any future public registry; Phase 11E/11G implement strictly local `file://` and loopback `127.0.0.1:0` conformance only).
