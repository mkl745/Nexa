# TUI preview (`nexa preview`) — tooling guide

Status: implemented in Phase 10 10B (Workstream 2). Normative design:
`docs/tooling/PREVIEW_ARCHITECTURE.md`, ADR-0031/0032/0033. This page is the
operator-facing guide.

## What it is

`nexa preview` drives the deterministic preview evaluator
(`nexa-preview::engine`): a bounded MIR interpreter standing in for codegen
(ADR-0032) running **schedule-compute/execute** on the real `nexa-ui` runtime
— **never `ui::run`**. Every run produces artifacts under
`nexa.preview.provenance/v1` with closed trust/mode badges
(`SIMULATED PREVIEW`); identical inputs produce byte-identical outputs
(`determinism_key`).

## Usage

```text
nexa preview <file.nx> --component <name> [OPTIONS]
  --component <name>                Root component to preview (required)
  --props <path.json>               Root props as a JSON object (STATE_MODEL §16 codec)
  --fixture <path.json>             State fixture (nexa.ui.state-fixture/v1)
  --mocks <path.json>               Mock manifest (nexa.preview.mocks/v1; deny-by-default)
  --event <kind@targets>            Dispatch one event (repeatable)
  --ticks <n>                       Frame ticks after the initial render (default 1)
  --viewport <WxH>                  TUI viewport in cells (default 80x24)
  -o, --output <dir>                Artifact directory (default <file>.preview/)
  --diagnostic-format <text|json>   Diagnostic output format
```

stdout stays empty on success (CLI discipline R-006); diagnostics go to
stderr. Exit codes follow the CLI policy: 0 = artifacts written (including
runs with simulation diagnostics — those are part of the error visualization),
1 = compile/fixture/mock/IO failure, 2 = usage error.

### Event targets

`--event kind@target[,target…]` addresses element context paths built from
child slots and keys:

- bare `slot` — unkeyed child (`Key::none()`), e.g. `on_click@0,3`;
- `slot:i<n>` — loop-counter key (`Key::index(n)`);
- `slot:n<v>` — integer key (`Key::from_i64(v)`);
- `slot:s<text>` — string key (`Key::from_str(text)`);
- `slot:-` — explicit none key.

The payload is the empty record `[]` (event payload dialects beyond the v1
record codec stay OQ-PRV territory).

## Artifacts

| File | Contents |
|---|---|
| `frame.txt` | Deterministic TUI frame (fixed `W×H` cells; LTR/RTL row mirroring; placeholder footer for gaps) |
| `provenance.json` | `nexa.preview.provenance/v1`: mode + badges, viewport/dir, limits profile, engine versions, `incomplete`, limit detail, fixture inputs, `determinism_key` |
| `inspector.json` | `nexa.ui.state-inspector/v1` read-only snapshot: component instances, state members (declaration order), JSON v1 values |
| `diagnostics.json` | Preview diagnostics as nexa-diag projections (`UnsupportedInPreview`, `MockNotConfigured`, `PreviewLimitExceeded`, `NotFixtureable`, …) |

## Determinism

Frames, provenance, inspector snapshots, and diagnostics are pure functions of
the inputs (source, root + props, fixture, mocks, viewport, dir, ticks, event
sequence, budgets). Wall-clock time never enters outputs; the `clock` mock
provider is a logical counter and `random` is a seeded LCG. Re-running the same
command yields byte-identical artifact files.

## Budgets (deterministic)

Steps 10M / heap 64 MiB / frames 1 000 / events 10 000 / mock-calls 10 000 /
depth 64 / value size 1 MiB / output 64 MiB (see
`nexa-preview::limits::DEFAULT_BUDGETS`). A trip yields
`PreviewLimitExceeded` with the category + consumed amount, `incomplete:true`
in provenance, and a visible placeholder in the frame.

## Fixtures and mocks

- State fixtures are STATE_MODEL §16 JSON v1 only
  (`nexa.ui.state-fixture/v1`): `{ "schema": …, "component": "Counter",
  "states": { "count": 10 } }`. Targets are the AST state member names in
  declaration order. Values outside the JSON v1 codec report
  `NotFixtureable` (arbitrary-type codecs and per-instance selectors stay
  OQ-UI-23, OPEN).
- Mocks are deny-by-default (`nexa.preview.mocks/v1`); unmocked externs fail
  with `MockNotConfigured` and a rendered placeholder — never silent.

## Boundaries (v1)

- TUI v1 async/nav/animation are declared empty in the subset manifest and
  evaluate to `UnsupportedInPreview` + placeholder.
- View-position `for`-loop children do not survive MIR lowering today
  (front-end boundary, recorded in KNOWN_LIMITATIONS): dynamic keyed lists
  render when the MIR carries keyed contexts, which today means
  fixed/conditional children and `Vec<Node>` composition.
- The inspector transport is in-process/CLI-local (OQ-UI-22 OPEN); this tool
  does not resolve it.
- On-screen host rendering of Scene/DisplayList, screenshots, SVG (10C), web
  viewer, Studio, hot-reload (OQ-PRV-03), and native-execution sandbox claims
  are out of scope (ADR-0031/0033).

## Transition annotation (ADR-0052, 2026-12-26)

`render_frame_annotated` accepts an optional caller-supplied transition
annotation (e.g. `Some("slide-horizontal p=500")`) and appends exactly one
`[transition: …]` footer line marked `(static projection, not animated)`.
`render_frame` (unchanged signature) is byte-identical to pre-v2 output;
passing `None` to `render_frame_annotated` is byte-identical too. The TUI
preview remains a Node-tree projection — v2 DisplayList composition is not
browsed here.
