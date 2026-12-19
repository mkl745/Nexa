# Non-Functional Requirements (NFRs)

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Note:** Performance-specific quantitative budgets and benchmark methodology live in [PERFORMANCE_TARGETS.md](PERFORMANCE_TARGETS.md). Security threat models and trust boundaries live in [SECURITY_MODEL.md](SECURITY_MODEL.md).

---

## 1. Correctness & Determinism

- **NFR-COR-01 (No Silent Semantic Drift):** Compact and Pro surfaces MUST compile to identical canonical HIR semantics for every construct in the shared language core.
- **NFR-COR-02 (No Compiler Panics on Invalid Input):** Lexer, parser, resolver, typechecker, and NIDL generator MUST return structured diagnostics rather than crashing, aborting, or asserting on malformed, truncated, or adversarial source files.
- **NFR-COR-03 (Deterministic Output):** Given identical source files, lockfile, compiler version, target triple, flags, and `SOURCE_DATE_EPOCH`, emitted AST/HIR/MIR/C/NIDL outputs MUST be byte-for-byte identical (no hash-map iteration ordering leaks, embedded absolute build paths, or wall-clock timestamps).
- **NFR-COR-04 (Memory Safety in Safe Subset):** Valid safe Nexa code (containing no `unsafe` block and linking only sound runtime/NIDL bindings) MUST be free of use-after-free, double-free, buffer overflows, and uninitialized reads. Verified continuously with ASan/UBSan in CI.
- **NFR-COR-05 (Honest Error Reporting):** No feature may be documented, advertised, or reported as supported unless backed by executable automated tests on the stated platform.

---

## 2. Reliability & Fault Isolation

- **NFR-REL-01 (Partial Failure Isolation):** Syntax errors in one function or module MUST be contained via `Error` AST/CST nodes so sibling functions and unaffected modules continue to typecheck, emit diagnostics, and support preview/IDE features.
- **NFR-REL-02 (Bounded Resource Usage):** Compilers, NIDL parsers, JSON codecs, and HTTP servers MUST enforce explicit configurable limits on nesting depth, macro/generic instantiation recursion, header sizes, body sizes, and queued tasks to prevent stack overflow or OOM DoS.
- **NFR-REL-03 (Safe Rollback):** Agent-assisted or auto-recovery patch transactions MUST verify SHA-256 pre-images before writing and guarantee 100% byte-for-byte reversibility via emitted inverse patches.
- **NFR-REL-04 (Explicit Unrecoverable Traps):** Division by zero (configurable), out-of-bounds indexing, integer overflow in debug builds (and defined semantics in release builds), and `panic()` MUST trap deterministically rather than invoking undefined behavior.

---

## 3. Portability & Platform Support Discipline

- **NFR-PRT-01 (Explicit Platform Support Tiers):** See [COMPATIBILITY_STRATEGY.md](COMPATIBILITY_STRATEGY.md) — Tier 1 (Linux x86-64 host/target), Tier 2 (Android ARM64 API 35+/16 KB aligned, Linux ARM64), Tier 3 (macOS/iOS, Windows, Wasm32-WASI 0.3 — experimental/unverified until CI runners exist).
- **NFR-PRT-02 (Page-Size Agnosticism):** All runtime allocators, memory-mapped file utilities, and ELF linker rules MUST support **both 4 KB and 16 KB (and up to 64 KB)** memory page sizes without hardcoding `4096`. (Hard mandate for Android 15+ Google Play updates starting 2027-02-01.)
- **NFR-PRT-03 (UTF-8 First):** All Nexa source files, `str` values, diagnostic messages, JSON-RPC Agent API payloads, and NIDL strings are valid UTF-8. Invalid UTF-8 at OS/FFI boundaries MUST be surfaced explicitly via `Result` or lossy conversion opt-in (`ByteStr`/bytes).
- **NFR-PRT-04 (Offline-First Builds):** Local builds with a populated cache/`nexa.lock` MUST succeed with zero network connectivity. No hidden telemetry or phone-home calls during compilation or runtime.

---

## 4. Maintainability & API Stability

- **NFR-MNT-01 (Programmatic Compiler API Stability):** Learn from TypeScript 7.0's breakage — the JSON diagnostic schema, AST/HIR node IDs, and Agent/LSP query boundaries MUST be versioned independently of internal compiler refactors.
- **NFR-MNT-02 (Layered Acyclic Architecture):** Core language crates/modules (`nexa-syntax`, `nexa-hir`, `nexa-ty`, `nexa-mir`) MUST NOT depend on build-system specifics (`nexa.toml`), CLI formatting, UI rendering, HTTP, or external SDKs.
- **NFR-MNT-03 (Diagnostic Quality):** Every user-facing error MUST include: stable error code (`E####`), primary source span (file, byte offset, 1-based line/col), plain-language summary, optional secondary labels ("defined here", "moved here"), and — where unambiguous — a typed fix suggestion tagged with repair tier (`T0`–`T3`).
- **NFR-MNT-04 (Self-Contained Testing):** Core compiler tests MUST execute locally without Docker, cloud accounts, or proprietary SDKs. Platform-specific tests (Android emulator, PostgreSQL) live behind explicit opt-in CI labels.

---

## 5. Accessibility, Localization & RTL (UI & Tooling Layers)

- **NFR-A11Y-01 (Screen Reader Semantics):** Every interactive UI node MUST carry optional/defaulted semantic role, label, state (`checked`/`disabled`/`expanded`), and focus order, in a Semantics IR keyed by that node's Layout IR identity — mapped to Android `AccessibilityNodeInfo` / `contentDescription` on mobile and ARIA attributes in the Web Viewer. *(Wording revised 2026-12-19, Phase 09 9E-design: the original text said the data must live "in Layout IR", but the 9C v1 Layout IR is a geometry-only schema with no such fields, and OQ-LAY-15 makes 9C the schema owner while 9D/Phase 10 consume it losslessly. The requirement's substance is unchanged — completeness of role/label/state/focus order and the platform mapping are still mandatory; only the data's location is now explicit. Design: `docs/ui/ACCESSIBILITY.md`; decision: ADR-0027. A future Layout IR v2 may absorb the data; that would not weaken this requirement.)*
- **NFR-A11Y-02 (No Color-Only Diagnostics):** CLI diagnostics, TUI previews, and Studio views MUST pair ANSI color with ASCII/Unicode glyphs/labels (`error[E0102]:`, `^~~~`) and respect `NO_COLOR`.
- **NFR-I18N-01 (BiDi & Complex Scripts):** UI text measurement and shaping MUST support RTL scripts (Arabic, Hebrew, Persian) and complex shaping (Devanagari, Thai, CJK) via platform text stacks or HarfBuzz — never naive ASCII glyph-width × char-count outside the TUI monospace preview. **Additive 9E scope note (2026-12-19):** for UI text in the cross-host parity path, one shared shaper (embedded HarfBuzz, ADR-0025) both measures and draws; platform text stacks remain permitted only where NFR-LAY-01 does not apply — inside a native platform leaf's own editing surface, in the monospace TUI preview, and in any mode explicitly labelled non-parity. This narrows where the platform-stack option is used; it removes neither allowed mechanism from this requirement.
- **NFR-I18N-02 (Logical Layout Properties):** Layout IR MUST use direction-aware logical properties (`start`/`end` padding/alignment) in addition to physical coordinates so RTL mirroring works automatically when `dir = rtl`.
- **NFR-LAY-01 (Cross-Host Layout Parity — Structural):** For identical committed trees, root viewport, text-metrics table, and `dir`, the layout geometry (every box `frame`, `clip`, and `overflow` value in the Layout IR output) MUST be bit-identical on Android and iOS hosts. This is structural parity (same engine, same inputs, same measured text), not pixel parity (ADR-0008 decision 3; `PRODUCT_VISION.md` §4). iOS verification is Tier 3 and is deferred until an iOS runner exists (`COMPATIBILITY_STRATEGY.md` §3). Design: `docs/ui/LAYOUT_ENGINE.md`; decision: ADR-0023 (Accepted). Status: the box-model parity requirement applies unconditionally in 9C; implementation and verification evidence is recorded in `reports/PHASE_09_9C_IMPL_REPORT.md`. Production text geometry is tracked separately by the NFR-LAY-02 9E status note below.
- **NFR-LAY-02 (Layout Purity and Platform Independence):** The layout pass MUST be a pure function of its inputs: it MUST NOT call a platform layout or text-layout API (Android `StaticLayout`/`Paint`/`ConstraintLayout`, iOS CoreText/Auto Layout) to compute geometry, and it MUST NOT read clocks, locale, or device configuration. Platform text stacks remain permitted for *rendering* glyphs (NFR-I18N-01); they MUST NOT produce layout measurements. Design: `docs/ui/LAYOUT_ENGINE.md` §§2, 8, 11 (LAY-R-01, LAY-R-03, INV-1, INV-10). **Additive 9C/9E status note:** purity and platform independence apply in 9C. The bit-identical *production text-geometry* portion is **pending 9E**, which owns the embedded HarfBuzz implementation; the deterministic Latin-only 9C stub does not claim production text-geometry parity. **Update 2026-12-19 (9E-design):** the metrics source is now decided — one embedded HarfBuzz pipeline with a bundled font stack, a digest-based `MetricsId`, and host-drawn engine glyph runs (ADR-0025; `docs/ui/GRAPHICS_TYPOGRAPHY.md`). OQ-LAY-02 is resolved in favour of the host drawing what the engine measured. The parity requirement itself is unchanged; implementation and cross-host verification remain pending 9E-impl, and no text-geometry parity is claimed yet. **Update 2026-12-19 (9E-followup):** the shaper's delivery is decided — the vendored pure-Rust HarfBuzz port (`rustybuzz` 0.20.1 + pinned closure, `vendor/text-shaper`, ADR-0028), which needs no NDK and no C toolchain and keeps `unsafe_code = "forbid"` for every first-party crate; measured +548 KiB `.text` (size-optimized) / +703 KiB (default release) with font bytes excluded. This update resolves the delivery question only: parity is still unverified, and arm64/iOS sizes and cross-host bit-identity are 9E-impl evidence.
- **9D rendering parity constraint (not a design decision):** 9D's later choice among custom, native, or hybrid rendering MUST preserve the iOS/Android parity constraints in NFR-LAY-01 and NFR-LAY-02. Native controls whose platform layout or text metrics determine geometry would break those requirements even when a shared layout engine is used. This is a constraint note only; 9D architecture remains undecided until Phase 09 9D.

- **9D rendering parity scope note (additive, Phase 09 9D design, 2026-12-19):** The 9D design (`docs/ui/RENDERING_ARCHITECTURE.md`, ADR-0024 Proposed) keeps the two parity requirements unchanged and records what they do and do not cover. (a) Layout geometry parity (NFR-LAY-01) is unchanged and remains required; no 9D stage may compute geometry, so parity is preserved by construction rather than by testing. (b) NFR-LAY-02 applies to every rendering stage: neither scene construction nor any platform renderer may call a platform layout or text-layout API, and platform text stacks remain permitted for *drawing* glyphs only (NFR-I18N-01). (c) **Visual and pixel parity are not claimed** (ADR-0008 decision 3). (d) Native presentation leaves are outside visual parity by definition and may not determine geometry. (e) Text-bearing rendering, and therefore any text-geometry parity, is **deferred to 9E**; OQ-LAY-02 remains OPEN, and text frames carry no parity claim until it is resolved. (f) A change of device density, font scale, or high-contrast mode must not silently change geometry: density is a renderer input only, and a font-scale change selects a different metrics table so that any parity claim names the metrics identity it used (OQ-RND-09 tracks the policy). This note scopes claims; it does not resolve any open question. **9E-design follow-up (2026-12-19):** paint values come from a runtime theme table with no source-level style syntax (ADR-0026), so no style property can silently alter geometry; a font-scale change selects a different metrics table and therefore relays out, while a theme or contrast change is paint-only (ADR-0025, ADR-0027).

- **NFR-I18N-03 (Externalized Strings):** UI component specs encourage keyed message catalogs with ICU-style plural/locale formatting hooks (long-term Phase 9+/10+).

---

## 6. Observability & Diagnostics

- **NFR-OBS-01 (Compiler Self-Timing):** `nexa build --timings` emits per-stage wall time, query cache hit/miss counts, and peak RSS in JSON so performance claims are always evidence-backed.
- **NFR-OBS-02 (Runtime Structured Telemetry):** `nxr-server` emits structured JSON logs with correlation/request IDs and exposes OpenTelemetry-compatible trace/metric hooks (zero overhead when disabled).
- **NFR-OBS-03 (No Secret Leakage):** Config structs tagged `Secret<T>` redact values in `Debug`/`Display`, crash dumps, and structured logs by default.
