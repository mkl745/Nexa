# FAQ — Nexa, honestly

> **Status (2026-12-26):** answers reflect the tree at the Phase 12H head.
> If an answer and a spec disagree, the spec wins; if you find the answer
> stale, file an issue (see `CONTRIBUTING.md`).

**Is Nexa production-ready?** No. It is pre-release (0.1.0), Phase 12 is
the hardening/release-gate phase, and the release verdict is recorded in
`reports/PHASE_12_REPORT.md`. Read it before believing anything else.

**What can I actually use today?** The language core (Compact + Pro), the
C11 backend, the CLI, the interop boundary (C ABI, verified), the local
package manager, the LSP (L1+L2), the agent serve mode (read default), and
the headless Studio/preview surfaces — each with documented limitations.
See `docs/release/SUPPORTED_FEATURES.md` for the source-only RC scope.

**Is it memory-safe?** In the narrow sense PD-2 accepts: the
ownership/borrowing-checked safe subset is real, and fenced Core debts
(enum-match ownership P0.1, owned-event transfer P0.2, one-shot closure
environments P0.3, partial-move drop P1.1, the `E0920` gates) are explicit
non-claims with narrow-slice ADRs (0034–0040) and sanitizer evidence
(`docs/release/SANITIZER_EVIDENCE.md`). No unqualified "memory-safe" claim
is made, and Phase 12 does not remove the fences (PD-11).

**Rust-style guarantees then?** A subset — see above. Do not cite PD-2 as
"Nexa is safe"; cite it as "the checked subset plus four fenced debts".

**Which platforms work?** `x86_64-unknown-linux-gnu` is the only
`verified` host target; `aarch64-unknown-linux-gnu` is experimental;
Windows and macOS are `planned` (no runner evidence, PD-9); Android is
**emulator-verified only** (CI `android-9g.yml`), with no physical-device
claim; iOS does not exist here. `nexa targets` prints this table verbatim.

**Can I use it with Python / Node / Kotlin / Swift / WASM?** C ABI: yes,
verified. Python/Node: the mathkit examples pass; `python-embedded` is
experimental, Node support is example-grade. Kotlin/JNI, Flutter,
React Native, WASM plugin host: **designed only** — manifests validate,
nothing executes, no support claim exists for any of them.

**Is there a package registry I can publish to?** No. Local/offline
`file://` mirrors and path deps only; `OQ-REG-01/02` are OPEN. Publishing
to a public registry is out of Phase 12 scope entirely.

**WASI plugins?** Fails closed (`E0846`); the WASI 0.3 engine is not
bundled and will not be in this release (PD-4). The plugin host is a
reference sandbox, not a security boundary. `OQ-PLG-02` (OS secondary
sandbox) is open.

**Can I format my code with `nexa fmt`?** Yes, if it contains **no
comments**. Otherwise it refuses (exit 1) rather than delete them
(PD-10/`OQ-EDT-01`). Editor formatting and localized agent/LSP formatting
are comment-preserving (ADR-0042).

**Does it compile fast?** On the Phase 12F sandbox profile (`SB-2C4G`,
2 vCPU): `nexa check` ~2–3 ms on hello-scale files; synthetic 10k-line
`check` ~310 ms; cold compile of hello (incl. host gcc) ~365 ms debug.
"Incremental build" shows **no speed-up** today (recorded honestly as
12F §5.3 row 7). Numbers are profile-labelled; there is no `HW-DEV-STD`
or phone claim anywhere (PD-12, PD-9).

**Benchmarks look suspiciously consistent.** They were run twice under a
stated rerun tolerance (12F §6): macro ±10%, micro ±30%, RSS ±5%. Same
host, same binary. Cross-hardware reproducibility is not claimed.

**How do I report a bug?** With the exact command, `nexa --version`, OS,
toolchain (`rustc --version`) and the full diagnostic; see
`CONTRIBUTING.md`. Security issues: `SECURITY.md` — private reporting,
no public issue first.

**What would make 0.2 / 1.0?** That is an owner decision, not something
this repository promises. `docs/specification/COMPATIBILITY_STRATEGY.md`
defines the stability axes; `docs/specification/ROADMAP.md` records the
plan; Phase 12 closes with its report, not with a promise.

**Where is the signed installer?** Does not exist. Phase 12 produces a
source-only release candidate at most (PD-1); no binaries, no signatures,
no publication (PD-6). Build from source; see `docs/guides/INSTALLATION.md`.
