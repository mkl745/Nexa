# SVG Preview Output (Workstream 3 / Phase 10 10C)

Status: implemented (Phase 10 10C). Normative sources: `PREVIEW_ARCHITECTURE.md`
(especially §3 modes, §4 provenance + error visualization, §6 determinism,
§7 adapter boundaries), ADR-0031, ADR-0032, ADR-0033, RENDERING_ARCHITECTURE
(stage-⑤ `paint(DisplayList, device)`), LAYOUT_ENGINE (LU units).

This document is the **consumer contract** for SVG preview artifacts
(PREVIEW_ARCHITECTURE §4.2 delegates the embedding mechanism to this
contract).

## 1. Pipeline

`Nexa UI source → UI AST → committed UI state → Layout IR (9C) → Vector
Scene Graph (9D Scene) → DisplayList (9D) → SVG XML`

Every stage is the deterministic workstream artifact — the SVG projection
adds no geometry, no layout semantics and no text re-wrapping. Text comes
from the 9E shaped glyph runs (`nexa-latin-stub` metrics family); colours
resolve through the 9F built-in theme paint tokens.

Implementation: `tools/nexa-preview/src/svg.rs`
(`render_svg`, `SvgRenderer` implementing `nexa_ui::render::Renderer`).

## 2. Provenance embedding (consumer contract, §4.2)

Every `preview.svg` carries **both** forms:

1. **Machine-readable:** the first comment after the XML declaration:
   ```
   <!-- nexa.preview.svg/v1 nexa.preview.provenance/v1 { …canonical JSON… } -->
   ```
   The JSON is the exact `nexa.preview.provenance/v1` envelope (ADR-0031 D-2),
   canonically serialized, XML-attribute-escaped (`&quot;` etc. — unescape
   before JSON-parsing). The embedded envelope records the SVG viewport
   (`viewport_width`/`viewport_height` in dp), `dir`, and engine versions
   including `svg_schema` and the exact `text_metrics` identity
   (PREVIEW_ARCHITECTURE §6.3: exact observability, no duplicated literals).
2. **Visible badge:** a rendered `SIMULATED PREVIEW · <mode>` pill (bottom
   right) whose label preserves the producing mode from the closed taxonomy
   (interpreted / recorded / real-host / mocked / …). The badge is part of the
   document (`<g id="provenance-badge">`) and can be disabled only for
   embedding consumers (`SvgOptions { badge: false }`), never for preview
   artifacts.

Mode labels and provenance are preserved on the output; nothing may drop
them (PREVIEW_ARCHITECTURE §7 must-not).

## 3. Device presets and viewport validation

`--device <preset|WIDTHxHEIGHT>` (CLI) / `ViewportSpec` (library):

| Preset id    | Size (dp)   |
|--------------|-------------|
| `phone-small`| 360 x 640   |
| `phone`      | 390 x 844   |
| `tablet`     | 800 x 1280  |
| `desktop`    | 1280 x 720  |

Custom sizes are integer dp (`360x640`), each dimension `1..=8192`.
Invalid sizes (zero, negative, non-integer, malformed, oversized) are
**rejected** — never silently coerced. The document's `width`/`height`
attributes are the exact dp values and the `viewBox` is the same size in
layout units (1 LU = 1/64 dp) with `preserveAspectRatio="none"`.

## 4. Determinism

Identical inputs (source, props, fixture, mocks, events, ticks, device,
theme, flags) produce **byte-identical** `preview.svg`:

- geometry is emitted in integer LU exactly as 9C fixed point produced it
  (never re-rounded);
- attributes are sorted; ids (`clip-0…`) are numbered in command order;
- all text is XML-escaped (`&amp; &lt; &gt; &quot; &apos;` + control refs);
- zero timestamps, no wall-clock, no environment data;
- golden snapshot tests pin a stable sha256 of the projection.

Consumers may hash `preview.svg` in snapshot/golden tests (the MVP4 gate
does).

## 5. SVG vs native rendering — honest limitations

**This is a simulated preview, not a pixel-perfect native screenshot.**
Known, deliberate differences from platform rendering:

- **Text / fonts:** glyph outlines are not embedded. Each 9E shaped run is
  drawn as a `<text>` element at the shaped line baselines and run offsets
  with the role's nominal em size (Body 16dp, Heading 24dp, Caption 14dp at
  font scale 1.0); the **SVG viewer's font substitutes shapes**. Line breaks,
  positions and widths follow the 9E bundled-metrics shaping
  (`nexa-latin-stub`), so text layout matches the deterministic preview
  pipeline but not a native platform font stack. This is a documented
  approximation (provenance `simulated_aspects` records it).
- **Platform controls:** `PresentNativeLeaf` (text input slots) cannot host a
  platform view inside SVG; the exact engine-computed frame renders as a
  labelled dashed placeholder (`[native-slot] native:text_input`). The engine
  frame is never resized (RND-R-11).
- **Clipping:** clip regions map 1:1 to SVG `clipPath` (same rectangles as
  the 9D display list). SVG viewers may antialias clip edges differently from
  native rasterizers.
- **Colours:** resolved from the 9F built-in theme tokens (`nexa-light`,
  `nexa-dark`, `nexa-high-contrast-light`, `nexa-high-contrast-dark`;
  custom brand themes stay open under OQ-GFX-02). Unknown tokens render as
  visible magenta `#ff00ffff` — never silently.
- **Renderable failure = visible placeholder** (dashed box + label): image
  placeholders, unshaped text, native slots. **Structural failure** (invalid
  viewport/theme, 9C `LayoutError`, 9D `SceneError`) produces an error
  document with a `[structural-error]` placeholder and a non-zero exit for
  the projection (evaluation that stopped early without a tree follows the
  10B diagnostics contract and keeps the run's exit code).

## 6. Layout visualization

`--bounds` renders `<g id="layout-bounds">` with each 9D scene node's exact
frame as a dashed rect (`data-kind` attribute) plus a kind/identity label.
Off by default.

## 7. CLI

```
nexa preview app.nx --component Counter \
    [--device phone|phone-small|tablet|desktop|WxH] \
    [--theme nexa-light|nexa-dark|nexa-high-contrast-light|nexa-high-contrast-dark] \
    [--bounds] -o out/
```

writes `out/preview.svg` alongside `frame.txt`, `provenance.json`,
`inspector.json`, `diagnostics.json`.

## 8. Screenshot command (Workstream 4 / Phase 10 10D)

```
nexa screenshot app.nx --component Counter \
    [--props p.json] [--fixture f.json] [--mocks m.json] \
    [--event on_click@0,3] [--ticks n] \
    [--size WxH] [--device phone|phone-small|tablet|desktop|WxH] \
    [--theme <id>] [--bounds] [--format svg|png] [-o shot.svg]
```

`nexa screenshot` writes **one artifact**: the deterministic SVG screenshot
of the committed UI state (identical evaluation to `nexa preview`, identical
10C projection). Rules:

- **Dimensions:** `--size WxH` (integer dp) and/or `--device` (preset or
  `WxH`); both must agree. Bounds: each side `1..=8192dp`. Invalid, zero,
  negative, malformed, overflowing or oversized values are rejected
  (exit 2) — never coerced. Default: `phone` (390x844dp).
- **Output path:** must name a file (no trailing separator / `.` / `..` /
  empty), must not be an existing non-regular file, and must resolve —
  lexically **and** canonically (symlink escapes rejected) — inside the
  invocation working directory. Unbounded/unsafe paths are rejected
  (exit 2; PREVIEW_ARCHITECTURE §7 W4 must-not). Default:
  `<target-file-name>.screenshot.svg` in the working directory. Existing
  regular files are overwritten byte-identically on identical inputs.
- **Determinism:** identical inputs → byte-identical artifact (golden-hash
  tested); provenance envelope + `SIMULATED PREVIEW · <mode>` badge as in
  §2 (`engine_versions` also record `svg_schema`, `text_metrics`,
  `svg_theme`, `svg_bounds`).
- **PNG is not implemented and is never faked.** `--format png` exits 2
  with a documented rejection: honest rasterization needs a font/pixel
  rasterizer (no new external dependencies; the native host pixel renderer
  is out of scope), and the normative raster representation is the **OPEN
  question OQ-PRV-01** (PREVIEW_ARCHITECTURE §8) which stays open.
  SVG-as-screenshot is the settled embedding (§2). A screenshot is a
  simulated vector preview — never a pixel-perfect native screenshot (§5).
- **Exit codes** (PREVIEW_ARCHITECTURE §5.2): `2` usage/I-O (invalid
  size/format/theme/path), `1` source/preview failure (unreadable or
  invalid target, compile error, unknown component, projection failure),
  `0` success (including error-boundary evaluations whose placeholder
  document + diagnostics are the documented error visualization).

## Static approximations of v2 transition scopes (ADR-0052, 2026-12-26)

v2 `PushTransform`/`PopTransform` project to `<g transform="translate(dx, dy)">`
and `PushOpacity`/`PopOpacity` to `<g opacity="p/1000">`, each preceded by an
XML comment `transition: transform …` / `transition: opacity …` so the static
approximation is explicit in the document. Scopes nest in list order; v1
lists are byte-identical. The projection has no animation playback and makes
no motion or timing claim — it shows one composed frame.
