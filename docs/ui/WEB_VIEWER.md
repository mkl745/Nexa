# Web Viewer (Workstream 5 / Phase 10 10E)

Status: implemented (Phase 10 10E). Normative sources: `PREVIEW_ARCHITECTURE.md`
§5.4 (viewer boundary), §7 W5 row, §4.2 provenance, §6 determinism;
ADR-0031/0032/0033; SECURITY_MODEL T7/T8 + §4; the 10C/10D SVG consumer
contract (`docs/ui/SVG_PREVIEW.md` §2/§8).

Implementation: `tools/nexa-preview/src/web.rs` (bundle generator +
sanitizer + local server), wired through `nexa preview --web / --web-serve`.

## 1. What the viewer is

A **read-only, local-only** HTML view of one preview session, built from the
same pipeline artifacts as `nexa preview` / `nexa screenshot` (10B engine
output, 10C/10D SVG projection, 9C layout, 10B inspector envelope) — no
parallel parser/UI semantics and no new preview semantics. Every pane is
labelled with the producing mode (`SIMULATED PREVIEW · <mode>`); the page
states that it is a simulated preview and makes **no pixel-perfect native
claim**. There are no state-mutation triggers (OQ-PRV-02 stays OPEN).

Panes (§7 W5 row): SVG canvas (the 10C/10D projection with its provenance
comment and badge preserved — never cropped), component tree, layout
hierarchy (9C LU frames), state & properties (read-only inspector),
viewport dimensions, errors & warnings, preview fixtures & mocks
(label + sha256 digest), supported-animation information (the 10B subset
manifest read-only — `async`/`nav`/`animation` are **declared empty in
preview v1**, never invented; 10F nav/animation data surfaces here when
present), provenance summary.

## 2. Deterministic bundle (the "Web output")

`nexa preview … --web` writes four byte-stable documents into the artifact
directory (identical inputs → identical bytes; golden-hash tested):

| Document      | Content                                                        |
|---------------|----------------------------------------------------------------|
| `viewer.html` | The rendered page (panels + inline sanitized SVG, script-free). |
| `viewer.json` | Canonical sorted-key `nexa.preview.web/v1` data document.      |
| `frame.svg`   | The sanitized SVG projection as standalone data.               |
| `style.css`   | Page stylesheet (external: the CSP has no inline-style grant).  |

The per-session transport token never enters these documents (tested), so
snapshots/hashes are stable. Total bundle size is bounded (64 MiB output
budget alignment).

## 3. Trust boundary (§5.4 / SECURITY_MODEL T8)

**Project content (source strings, fixtures, diagnostics, inspector values,
the SVG projection) is untrusted input.** Layered defenses:

1. **Escaping:** every untrusted string is HTML-escaped into the page and
   JSON-serialized into the data document.
2. **SVG sanitizer** (`sanitize_svg`) re-filters the pipeline SVG before it
   is embedded or served: drops `<!DOCTYPE>`/`<!ENTITY>` (XXE / billion
   laughs), `<script>`/`<foreignObject>`/`<iframe>`/`<object>`/`<embed>`/
   `<link>`/`<meta>`/`<base>`/`<form>`/media/`<animate>` elements, `on*`
   event attributes (broad heuristic; `opacity` is the sole documented
   exception), URL attributes with `javascript:`/`vbscript:`/`data:text/
   html`/`file:`/protocol-relative/`http(s):` values, and `style`
   attributes containing `url(`/`expression(`. The provenance comment and
   the `SIMULATED PREVIEW` badge always survive.
3. **Script-free page:** the viewer executes no scripts at all and performs
   no fetch/XHR; it references no external host or file resources (the only
   relative URL is the same-origin stylesheet).
4. **Strict CSP** on every response and in the page `<meta>`:
   `default-src 'self'; script-src 'self'; object-src 'none'; style-src
   'self'; img-src 'self' data:; base-uri 'none'; form-action 'none';
   frame-ancestors 'none'` (the §5.4 policy, with explicit stricter
   directives), plus `X-Content-Type-Options: nosniff`,
   `Referrer-Policy: no-referrer`, `Cache-Control: no-store`.
5. **Transport** (`nexa preview … --web-serve [--port N]`):
   - binds **`127.0.0.1` only** — never `0.0.0.0`, never a remote socket;
   - **CSPRNG per-session token** (32 bytes hex from `/dev/urandom` — the
     OS primitive, per SECURITY_MODEL §4: no custom cryptography),
     printed by the CLI as `http://127.0.0.1:<port>/?token=…`; accepted as
     query parameter, `Authorization: Bearer`, or `HttpOnly;
     SameSite=Strict` cookie; missing/wrong token → 401;
   - **fixed document allowlist** (`/`, `/viewer.html`, `/viewer.json`,
     `/frame.svg`, `/style.css`): unknown paths and traversal attempts are
     404; the server never reads host files and exposes no real I/O;
   - **HTTP hardening (T8):** GET-only (405 otherwise), header block
     capped (8 KiB), `Transfer-Encoding`/non-zero bodies rejected,
     malformed requests 400, read/write timeouts, sequential handling
     (bounded concurrency);
   - in-process/local transport only — there is no remote/attached
     transport (that question is **OQ-UI-22, OPEN**).

## 4. Inspector & fixtures scope (OPEN questions respected)

- The state/properties pane renders the **read-only**
  `nexa.ui.state-inspector/v1` envelope (STATE_MODEL §15). No edit/mutation
  triggers exist (**OQ-PRV-02 OPEN**; any future edit command needs
  explicit approval + audit).
- Fixtures are the JSON v1 `nexa.ui.state-fixture/v1` shape (STATE_MODEL
  §16) applied through `nexa preview --fixture`; the viewer lists applied
  fixture/mock inputs by label + digest. Arbitrary codecs and per-instance
  selectors are **OQ-UI-23, OPEN** — not implemented.
- Inspector transport stays in-process/local; authorization beyond the
  session token is **OQ-UI-22, OPEN**.

## 5. CLI

```
nexa preview app.nx --component Main [--device …] [--theme …] [--bounds]
    [--web]                       # write the deterministic bundle
    [--web-serve [--port N]]      # serve on 127.0.0.1 with a session token
    -o out/
```

Exit codes follow the CLI contract (`2` usage/I-O, `1` source/preview
failure). `--port` without `--web-serve` is a usage error.

## 6. Honest limitations

- The SVG canvas is the 10C vector approximation (viewer-font text, native
  slots as placeholders — `SVG_PREVIEW.md` §5); the viewer never claims
  pixel-perfect native output and never fabricates PNG.
- Supported-animation information reflects the preview subset only (v1:
  none); the viewer adds no animation semantics of its own.
- The page is deliberately script-free; interactive state editing does not
  exist (OQ-PRV-02).
