# Security Policy

## Scope and status

Nexa is pre-release (0.1.0) and not yet production software. No security
support is claimed for any release; treat every build as experimental. The
project's threat model and trust boundaries are documented in
`docs/specification/SECURITY_MODEL.md`, with additional boundary notes in
`docs/interop/OWNERSHIP_BOUNDARIES.md` and `docs/backend/SECURITY.md`.

## Reporting a vulnerability

Report suspected vulnerabilities through GitHub's private security advisory
feature on this repository (Security → Advisories → Report a
vulnerability), or, if that is unavailable, open a private report with the
repository owner. Please include the affected component, a reproduction,
and the impact you observed. Do not open public issues for unfixed
vulnerabilities.

There is no formal SLA yet; reports are handled by the project maintainer.

## Design commitments (Contract Part I §11)

- First-party runtime and UI crates are written in safe Rust
  (`unsafe_code = "forbid"` at the workspace level). Unsafe operations in
  vendored code are audited and recorded (`vendor/text-shaper/README.md`
  carries the per-crate `unsafe` counts).
- FFI boundaries are explicit: the C ABI surface (`nxr-*` headers in
  `runtime/nxr-core`, `runtime/nexa-ui`) defines ownership contracts; foreign
  behavior is never silently converted into a claim of Nexa memory safety.
- No credentials, private signing keys, or keystores are stored in this
  repository. Android/CI signing reads `NEXA_KEYSTORE_PATH` and
  `NEXA_KEYSTORE_PASSWORD` from the environment only.
- Dependencies are vendored with pinned versions, recorded checksums, and a
  documented patch list (`vendor/text-shaper/README.md`); no build script
  invokes a C compiler in the vendored text stack.
- Generated code is subject to ownership gates (e.g. E0920 rejections for
  known-unsound shapes); the known soundness gaps are listed honestly in
  `docs/release/KNOWN_LIMITATIONS.md` and are not yet closed.

## Known security-relevant limitations

The non-Copy enum double-free and related Core ownership defects (see
`docs/release/KNOWN_LIMITATIONS.md` and `reports/PHASE_09_9B1D_CLEANUP_REPORT.md`)
mean some generated-code shapes are memory-unsafe today; they are rejected by
code-generation gates where possible, and the residual gaps are tracked as
Core debts. Do not expose Nexa-compiled artifacts to hostile input on the
strength of the safety claims alone.
