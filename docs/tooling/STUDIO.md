# Nexa Studio (Workstream 6 / Phase 10 10F + Stage L3 Phase 11F)

Status: staged implementation (Phase 10 10F + Stage L3 Phase 11F). Normative sources:
`PREVIEW_ARCHITECTURE.md` §4 (shared preview contract), §5 (sandbox),
§5.4 (viewer boundary), §7 W6 row; `LSP_DEBUGGER_PROFILER.md` §3.4;
the 10A design contract (D-10 + handoff); ADR-0031/0032/0033/0043/0045;
`docs/ui/WEB_VIEWER.md` §3 (trust boundary + server hardening).

Implementation: `tools/nexa-preview/src/studio.rs` (bundle generator) +
`compiler/nexa/src/file_mode.rs::cmd_studio` (session assembly) +
the 10E `ViewerServer` (transport).

## 1. What Studio is

A **web-based, read-only, local-only** staged developer interface: one
page with the Workstream-6 panels, built strictly on the surfaces
unblocked by 10B–10E and the 10A contract. It never links parser/sema/
HIR as UI internals and never re-implements parsing/analysis (§7 W6 row):
every panel consumes pre-serialized *structured surfaces* the CLI
assembles from existing pipelines. Every pane is labelled with the
session's mode badge (`SIMULATED PREVIEW` / `STATIC ANALYSIS` / … per
ADR-0031); the page makes no pixel-perfect native claim and offers no
state-mutation triggers (OQ-PRV-02 OPEN).

## 2. Panels and their structured feeds

| Panel | Feed (existing surface) |
|---|---|
| Project explorer | `nexa.studio.project/v1` — `nexa_build::manifest` (package identity, bin/lib targets, dependency-graph edges, features, workspace members) + source inventory (path/bytes/sha256) |
| Code view (read-only) | Source text + `nexa.studio.outline/v1` symbol outline (projection of the frozen parser's item list: kind/name/line) |
| Diagnostics | The exact `nexa check --diagnostic-format json` array of stable `nexa-diag` envelopes — the same diagnostic list the CLI emits, never re-worded or re-coded (§4.4) |
| Build status + logs | The session's recorded steps (load source / parse / check / manifest / preview evaluate / svg projection) with existing CLI output details |
| Preview panel | 10B TUI frame + 10C/10D SVG side by side |
| Component inspector | `nexa.ui.state-inspector/v1` component projection (read-only) |
| State inspector | `nexa.ui.state-inspector/v1` state entries (read-only; session-local snapshots only — no network inspector protocol) |
| TUI output viewer | `frame.txt` (10B frame text) |
| SVG viewer | The 10E consumer contract (sanitized SVG; provenance comment + mode badge preserved) |
| Recovery history | `nexa.studio.recovery/v1` (Stage L3) — real `nexa.nacr.audit/v1` records read from `.nexa/agent-tx/audit.jsonl` (read-only, HTML-escaped, bounded to last 128 entries); renders an honest empty state when absent or empty and never fabricates entries |
| Editor (LSP) | `nexa.studio.lsp/v1` (Stage L3) — real Stage L1+L2 capability matrix projected from `nexa-lsp::LspServer::build_capabilities_json()` (`nexa lsp` over `stdio`, no TCP, `dap_server: false`); the Studio code view remains strictly read-only (`OQ-UI-22`, `OQ-PRV-02` OPEN) |
| Provenance & open items | The `nexa.preview.provenance/v1` envelope + the OPEN-question register |

## 3. CLI

```
nexa studio <file.nx> --component <name>
    [--device …] [--theme …] [--bounds] [--props …] [--fixture …] [--mocks …]
    [--event …] [--ticks …] [--viewport …] [--surface …]
    -o <dir>                       # artifact directory (all five documents)
    [--serve [--port N]]           # §5.4 local server + session token
    [--manifest <path>]            # project manifest (default: nexa.toml beside the source)
```

The deterministic bundle: `studio.html`, `studio.json`
(`nexa.studio.session/v1`), `frame.svg`, `frame.txt`, `style.css` —
byte-stable for identical inputs (golden-tested); the session token never
enters document bytes.

Exit codes follow the CLI contract: `2` usage/I-O (missing source,
missing `-o`, `--port` without `--serve`, invalid port), `1` source/
parse/check/preview failure (the bundle is still written — the problems
view is the point), `0` success.

## 4. Trust boundary (identical to 10E — do not weaken)

Project content (source text, names, diagnostics, fixture values, the SVG
projection) is **untrusted**: everything is HTML-escaped; the SVG passes
`sanitize_svg`; the page is script-free with no external loads and a
strict CSP (`default-src 'self'; script-src 'self'; object-src 'none'` +
stricter); the server binds `127.0.0.1` only, authenticates a
CSPRNG per-session token (printed by the CLI; query/bearer/`HttpOnly;
SameSite=Strict` cookie; never in document bytes), serves only the fixed
document allowlist (no host file access, traversal → 404), GET-only with
header caps, body/`Transfer-Encoding` rejection, timeouts and bounded
concurrency. See `docs/ui/WEB_VIEWER.md` §3 for the layered details.

## 5. Mode honesty (ADR-0031)

- With `--component` and successful evaluation: `Mode::Interpreted` (or
  `Mocked` with fixtures) — panes labelled `SIMULATED PREVIEW`.
- Without `--component`, or when preview evaluation fails: the session is
  `Mode::StaticAnalysis` — panes labelled `STATIC ANALYSIS`, and the
  provenance states "no behavioral claim". The badge always follows the
  session mode; a static session never claims simulated execution.
- Supported-animation information stays the preview subset manifest's
  (v1: declared empty, never invented). No PNG anywhere (OQ-PRV-01).

## 6. Deferred and OPEN (recorded, not resolved)

- **Stage L3 delivered (Phase 11F):** Recovery History reads real `.nexa/agent-tx/audit.jsonl` (`nexa.nacr.audit/v1`) with an honest empty state when absent (never fabricated); Editor (LSP) projects the real Stage L1+L2 `nexa lsp` capability matrix over `nexa.studio.lsp/v1`. In-browser code mutation, network inspector endpoints, DAP (Stage D2), and live UI state debugging remain explicitly unimplemented (`ADR-0045`).
- **OPEN OQs (unchanged):** OQ-UI-21 (workflow), OQ-UI-22 (inspector
  transport/authorization — Studio stays session-local; no Studio
  endpoint protocol is chosen), OQ-UI-23 (fixture codecs/selectors —
  JSON v1 only), OQ-PRV-01 (PNG), OQ-PRV-02 (mutation triggers), OQ-PRV-03
  (hot reload), OQ-PRV-04 (native harness grants).
