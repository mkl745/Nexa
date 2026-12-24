# ADR-0031: Preview Trust Model and Mandatory Mode Labelling

- **Status:** Accepted (Phase 10 W1 design decision; implementation lands in
  W2–W7)
- **Date:** 2026-12-20
- **Related:** `docs/tooling/PREVIEW_ARCHITECTURE.md` §3–§4 (normative detail);
  `docs/ui/STATE_MODEL.md` §16 (SIMULATED PREVIEW label, `[Decided]`);
  `docs/ui/LAYOUT_ENGINE.md` §8.4 (simulated metrics restriction, `[Decided]`);
  `docs/architecture/PREVIEW_ARCHITECTURE.md` §7 (Phase 01 honesty table,
  superseded-in-part); ADR-0032 (shared contract), ADR-0033 (sandbox)
- **Resolves:** the Phase 10 W1 question *"Define preview modes and their
  trust levels … Every preview must clearly identify which mode produced it"*
  (NEXA_MASTER_PROMPTS.md Phase 10 W1) — the mode taxonomy, the trust model,
  and the machine-readable labelling contract
- **Does not resolve:** OQ-UI-22 (inspector transport/authorization),
  OQ-UI-23 (fixture encoding), OQ-PRV-01 (screenshot provenance embedding),
  OQ-PRV-02 (preview state-mutation triggers) — all OPEN in
  `docs/tooling/PREVIEW_ARCHITECTURE.md` §8
- **Evidence:** `reports/PHASE_10_10A_DESIGN_REPORT.md`; Phase 10 acceptance
  criterion *"Viewer accurately labels simulated and native behavior"*

## Context

Preview outputs (TUI frames, SVG, screenshots, viewer panes, Studio panels)
mix real engine computation (parsing, typing, layout, text shaping) with
simulated behavior (fixtures, mocked I/O, logical ticks, synthetic input).
Without a mandatory, uniform labelling contract, a green preview can be — and
historically has been a risk of being — mistaken for device verification
(the Phase 09 closure limitation list names exactly this class of claim:
no on-screen pixel rendering, no TalkBack, no device CI). STATE_MODEL §16
already mandates the `SIMULATED PREVIEW` badge for fixture/mock previews, and
LAYOUT_ENGINE §8.4 restricts simulated metrics to labelled modes; what is
missing is the closed mode taxonomy and the machine-readable envelope that
every consumer must attach.

## Decision

1. **Five modes form a closed enum** — `static-analysis`, `interpreted`,
   `mocked`, `native`, `production` — with fixed trust levels:
   analysis-only / simulated / simulated-with-listed-inputs / real execution
   in a preview harness / production reference. Exactly one mode per output.
2. **Every preview artifact carries `nexa.preview.provenance/v1`**
   (PREVIEW_ARCHITECTURE §4.2): mode, human badge, `simulated_aspects`,
   `execution_divergences`, fixture/mock manifests (digests), limits profile,
   engine versions (`layout_model`, `scene`, `display_list`, `nav`,
   `metrics_id`, `subset`), viewport/dir, determinism key, `incomplete` flag.
3. **Badge rules:** `interpreted`/`mocked` render `SIMULATED PREVIEW` and list
   fixture/mock inputs (STATE_MODEL §16 verbatim); `static-analysis` claims no
   behavior at all; `native` labels `NATIVE PREVIEW — real execution, not
   device verification`; `production` carries no preview labels and previews
   must never carry production labels.
4. **Simulated metrics** (monospace/JSON stubs) appear only in simulated modes
   and in `simulated_aspects`; they never feed the normative layout result or
   a parity claim (LAYOUT_ENGINE §8.4).
5. **Execution divergences are declared**: any construct evaluated in preview
   whose native execution is currently unavailable (e.g. async handlers
   before async codegen — UI_LANGUAGE §7.4) is listed in
   `execution_divergences` and noted on the badge.

## Alternatives considered

| Option | Why rejected |
|---|---|
| Free-form textual disclaimers per consumer | Not machine-checkable; drifts between W2–W6; cannot gate tests |
| Two modes (simulated/real) | Cannot express static analysis (no behavior claim) or the production reference; loses the fixture/mock input listing requirement |
| Label only fixture/mock previews (badge alone, no envelope) | STATE_MODEL §16 mandates the badge, but acceptance requires consumers to *accurately* label simulated vs native per-aspect (§3.2 table) — that needs the structured `simulated_aspects` list |

## Consequences

- W2–W6 consumers implement one small envelope serializer and cannot omit the
  label; W7 tests assert envelope presence and badge/aspect consistency.
- Agent/CI tooling can gate on `mode`/`incomplete` instead of parsing prose.
- The envelope is additive-versioned like the inspector schema
  (STATE_MODEL §15), so v1 consumers survive later fields.
