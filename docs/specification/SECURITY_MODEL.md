# Nexa Security Model & Threat Analysis

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Standards Referenced:** **SLSA v1.2** (2025-11-24 Build + Source tracks) [1](https://socket.dev/glossary/supply-chain-levels-for-software-artifacts), **Sigstore** keyless OIDC signing [2](https://nhimg.org/slsa-and-build-provenance-guide), **Reproducible Builds** (`SOURCE_DATE_EPOCH`) [2](https://nhimg.org/slsa-and-build-provenance-guide), WASI Capability Security [3](https://bytecodealliance.org/articles/WASI-0.3), Android NDK/JNI boundary hardening.

---

## 1. Security Principles

1. **Secure by Default, Explicit Escape Hatches:** Safe Nexa forbids raw pointer dereferencing, unchecked casts, and foreign ABI calls outside explicit `unsafe` blocks or audited NIDL wrappers.
2. **Least Privilege & Capability Gating:** Plugins, build extensions, and agent tools receive zero implicit filesystem/network/env capabilities; access must be explicitly granted (inspired by Deno/Node `--permission` and WASI capabilities).
3. **No Implicit Arbitrary Code Execution at Build or Fetch Time:** Unlike `npm postinstall` or unconstrained `build.rs`, fetching/resolving a dependency MUST NEVER execute package code.
4. **Defense in Depth at Every Boundary:** Even internal compiler/server inputs (source files, NIDL files, JSON, HTTP headers, DB parameters) are treated as untrusted byte streams.
5. **Auditability Over Magic:** Every auto-recovery patch, FFI binding, dependency checksum, and build attestation is inspectable and verifiable.

---

## 2. Trust Boundaries

```text
  [Untrusted External Sources]
     │  • Third-party source code / packages / registry metadata
     │  • Foreign libraries (C/C++/Python/JVM/JS) & plugins (WASM)
     │  • Network clients (HTTP/JSON/headers/cookies) & DB inputs
     │  • AI Agent / LSP client JSON-RPC payloads
     ▼
  ═══ TRUST BOUNDARY 1: Parse / Validate / Capability Gate ═══
     • Lexer/Parser/NIDL bounds & depth checks
     • Lockfile SHA-256 + signature verification
     • HTTP framing/size/rate limits; parameterized SQL only
     • Agent API patch tier policy (blocks Tier 3 auto-apply)
     ▼
  [Nexa Compiler / Build / Server Core (Trusted Computing Base)]
     │
     ▼
  ═══ TRUST BOUNDARY 2: Execution / FFI / Sandbox Boundary ═══
     • `unsafe` block review boundary (auditable via `nexa audit --unsafe`)
     • NIDL wrapper validation (null, length, UTF-8, handle generation/owner)
     • Wasmtime/WASI 0.3 linear-memory isolation for `nxr-plugin`
     • Non-root container / Android SELinux sandbox
     ▼
  [Host OS / Hardware / Secrets Store / Persistent Storage]
```

---

## 3. Comprehensive Threat Matrix (12 Threat Classes)

| # | Threat Class | Attack Vector / Impact | Primary Mitigations | Verification Plan |
|---|---|---|---|---|
| **T1** | **Unsafe FFI** | Buffer over-read, use-after-free, null deref, ABI mismatch, dangling borrowed slice across C/JNI/Python | Explicit `unsafe` required; NIDL generates `_Static_assert` on `sizeof`/`offsetof`, null checks, length-bounded slices, explicit ownership transfer (`take` vs `borrow`), opaque handle validation, forbid unwinding across C ABI | ASan/UBSan/MSan harness; 10k-iter handle stress tests; ABI header mismatch negative tests |
| **T2** | **Dependency Compromise** | Compromised upstream package steals secrets or injects backdoors; typosquatting; dependency confusion | Mandatory `nexa.lock` with SHA-256 content digests; `--locked` CI default; namespace-scoped package names; Sigstore provenance verification (note: npm provenance alone is SLSA L2, not L3 [1](https://socket.dev/glossary/supply-chain-levels-for-software-artifacts) — aim for L3 isolated signing jobs for official packages); pin git commits, never floating branches | Lockfile tamper test; offline mirror rebuild test; registry namespace collision test |
| **T3** | **Malicious Packages** | Code execution on install, credential exfiltration at build or runtime | Zero post-install hooks; capability declarations in `nexa.toml` (`[permissions]`) surfaced in diff/review; optional `nexa audit --unsafe` counts & lists every `unsafe`/FFI usage across dep tree | Attempted `fs`/`net` access inside sandboxed dep test fails cleanly |
| **T4** | **Plugin Execution** | Untrusted IDE/Studio/runtime plugin reads `~/.ssh`, corrupts host heap, or spins CPU forever | Run plugins inside **Wasmtime / WASI 0.3** (`nxr-plugin`) with zero default preopened dirs/sockets, memory caps, and fuel/epoch execution timeouts | Sandbox escape negative tests (path traversal, infinite loop timeout, OOM cap) |
| **T5** | **Build Scripts** | Arbitrary shell commands during `nexa build` read signing keys or poison shared build caches | No Turing-complete arbitrary host `build.rs` by default. Declarative build rules first; exceptional custom generators run as **sandboxed Wasm tasks** with declared inputs/outputs and zero network/secret env vars (SLSA Build L3 rule: signing material MUST NOT be accessible to user build steps [1](https://socket.dev/glossary/supply-chain-levels-for-software-artifacts)) | Build-step env leak test (dummy secret not visible to build task); cache poisoning isolation test |
| **T6** | **Secret Leakage** | API keys/DB passwords printed in logs, compiler diagnostics, crash dumps, preview fixtures, or committed accidentally | `Secret<T>` wrapper type redacts in `Debug`/`Display`/JSON serialization; preview fixtures reject non-mocked env vars; CI secret scanning; LSP/Agent API redacts `.env`/secret-marked values from context slices | Unit test verifying `Secret("abc")` formats as `[REDACTED]` across logs, errors, traces |
| **T7** | **Deserialization** | Deeply nested JSON/NIDL causes stack overflow, billion-laughs expansion, integer truncation, or gadget RCE | Zero polymorphic/class-instantiating deserialization (compile-time typed codecs only); mandatory max nesting depth (e.g., 64), max string/array bytes, strict UTF-8 & duplicate-key policy, exact integer range checks | Fuzz target (`cargo-fuzz`/libFuzzer/AFL++) against JSON, TOML, NIDL, HTTP parsers |
| **T8** | **Network Services** | Request smuggling, slowloris, oversized body OOM, header injection, SSRF, SQLi, XSS in Web Viewer | Strict RFC-compliant HTTP/1.1 parser rejecting ambiguous `Content-Length`/`Transfer-Encoding`; read/header/body/idle timeouts; concurrency semaphore; parameterized SQL ONLY (no raw format-string query APIs in safe surface); CSP headers + localhost-only binding + random token on local preview Web Viewer | HTTP smuggling corpus tests, SQLi negative tests, timeout/body-limit tests, XSS audit on Web Viewer |
| **T9** | **Code Generation (C Emitter / NIDL / Codecs)** | C emitter injects UB (signed overflow, strict-aliasing violation, uninit var, identifier collision with C keyword/macro) or codegen path traversal | Prefix/mangle all generated C identifiers (`nx_u_...`); compile emitted C with `-Wall -Wextra -Werror -fwrapv` (or explicit overflow intrinsics); reject `..`/absolute paths in codegen output targets | Differential tests + UBSan/ASan + adversarial identifier test (`int`, `sizeof`, `__asm__`, `POSIX` macros) |
| **T10** | **Source Transformers & Auto-Recovery** | Formatter, edition migrator, or AI agent patch silently alters semantics, weakens auth checks, or introduces backdoors | Tier 0–3 policy ([ADR-0009](../decisions/ADR-0009-agent-safety-and-auto-recovery.md)): auto-recovery strictly forbidden from Tier 3 behavior-altering edits; mandatory pre-image SHA-256 check, unified diff, reversible inverse patch, audit trail | Policy gate tests verifying Tier 2/3 never return `auto_apply: true`; byte-exact rollback tests |
| **T11** | **Runtime Permissions** | Over-privileged server/CLI/mobile binary accesses unintended files, sockets, or Android hardware APIs | Android runtime permission prompts + minimal `AndroidManifest.xml`; Linux non-root container + seccomp/Landlock optional profile; `--permission` capability flags planned for `nxr-dev` & `nxr-plugin` | Container runs as UID 65532; manifest permission diff check in CI |
| **T12** | **Supply Chain (Compiler & Releases)** | Compromised CI runner poisons released `nexac` binary or registry index | **SLSA v1.2** separated build vs. signing jobs; **Sigstore** keyless OIDC + Fulcio short-lived cert + transparency log; `SOURCE_DATE_EPOCH` deterministic builds; **independent second-builder rebuild verification** (only control detecting a compromised builder signing valid provenance [2](https://nhimg.org/slsa-and-build-provenance-guide)) | Two-builder SHA-256 comparison prior to each tagged release; `gh attestation verify` |

---

## 4. Cryptography & Secrets Hygiene Policy

- **Never roll custom cryptography.** Delegate TLS, CSPRNG, password hashing (Argon2id), AEAD (AES-256-GCM / ChaCha20-Poly1305), and SHA-256 to audited standard libraries/OS primitives (e.g., BoringSSL/rustls/libsodium/OpenSSL 3).
- **CSPRNG Only** for tokens, request nonces, Web Viewer auth tokens, and temp file names.
- **LSP & DAP Trust Note:** Per protocol specs, LSP and DAP have **no built-in authentication or encryption** [4](https://safeguard.sh/resources/blog/language-server-protocol-lsp-explained-json-rpc-and-editor-trust); Nexa LSP/DAP/Agent APIs MUST communicate over **stdio** (or Unix domain socket `0600`) by default — never bind unauthenticated TCP `0.0.0.0`.

---

## 5. Security Verification Roadmap

- **Phase 05–06:** Mandatory ASan/UBSan CI runs on all generated C code; safe identifier mangling; path-traversal tests on `nexa new`/`build`.
- **Phase 07:** NIDL ABI static-assert fuzzing & handle lifetime stress tests.
- **Phase 08:** HTTP smuggling, SQLi, header/body cap, and secret-redaction test suites.
- **Phase 11:** Patch-policy boundary tests + Wasmtime plugin escape tests + CSP/token tests on Web Viewer.
- **Phase 12:** Continuous fuzzing (lexer, parser, TOML, NIDL, JSON, HTTP), full dependency audit, external security review before `v1.0`, SLSA/Sigstore + independent rebuild verification.

---

## 6. Sources

1. SLSA v1.2 Glossary / Analysis — <https://socket.dev/glossary/supply-chain-levels-for-software-artifacts>
2. SLSA & Sigstore Provenance Guide & Reproducible Builds — <https://nhimg.org/slsa-and-build-provenance-guide>
3. Bytecode Alliance, *WASI 0.3 Launched* — <https://bytecodealliance.org/articles/WASI-0.3>
4. LSP 3.18 & DAP Security Properties — <https://safeguard.sh/resources/blog/language-server-protocol-lsp-explained-json-rpc-and-editor-trust>

---

## 7. Memory-Safety Claim Scope (Phase 12 decision PD-2, 2026-12-25)

Recorded in `docs/release/PHASE_12_DECISIONS.md` (PD-2). The release
candidate may claim an **ownership/borrowing checked safe-subset** only.
That claim covers programs inside the checked ownership/borrowing rules
as enforced by the (frozen) semantic checker and the documented fail-closed
gates. It explicitly **does not** claim Rust-equivalent full memory
safety: the fenced Core debts — non-Copy enum-match ownership (P0.1),
owned event transfer on dispatch (P0.2), one-shot closure environments
(P0.3), partial-move drop state (P1.1), and the retained `E0920` gates for
interior-mutability / recursive-enum `State` shapes — remain fenced
(`E0920` and related diagnostics) and are outside the claim until each is
closed with regression + ASan/UBSan/LSan and exact-drop evidence under a
PD-11 freeze-lift. No document may upgrade this scoped wording to an
unqualified “memory-safe language” claim for the RC. Threat rows T9/T10
above (codegen UB, transformer safety) are unaffected by this scoping.
