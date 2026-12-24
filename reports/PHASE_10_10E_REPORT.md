# PHASE 10 — 10E: Web Viewer — Implementation Report

**Workstream 5** per `docs/tooling/PREVIEW_ARCHITECTURE.md` (§5.4 boundary,
§7 W5 row), ADR-0031/0032/0033, SECURITY_MODEL T8, and the 10C/10D SVG
consumer contract (`docs/ui/SVG_PREVIEW.md` §2/§8).

## Baseline and pre-conditions

- **Pre-condition verified before any code:** the non-doc aggregate matches
  `reports/PHASE_10_10D_REPORT.md`'s final count exactly — **994/0/0 across
  79 `test result: ok` lines** (+ 30 rustdoc-limited doctest targets) from
  `cargo test --workspace --offline --no-fail-fast` at `8228ed6`.
- Toolchain: Rust 1.97.0 per the task recipe (PyPI wheels; no rustup).
- Normative reading: PREVIEW_ARCHITECTURE §5.4 (viewer boundary: strictly
  `127.0.0.1` binding, CSPRNG per-session bearer/query token printed by the
  CLI, strict CSP `default-src 'self'; script-src 'self'; object-src 'none'`,
  all user/fixture text XML/HTML-escaped, no `<script>`/`on*` content from
  project data, frames served as data), §7 W5 row (SVG canvas, component
  tree, layout hierarchy, state/properties inspector envelope, viewport
  dims, errors/warnings, fixture list, supported-animation info; label every
  pane by mode; must-not: execute project content, expose real I/O, mutate
  state — OQ-PRV-02), SECURITY_MODEL T8 (XSS/CSRF, HTTP hardening, token,
  localhost-only) + §4 (CSPRNG delegation to OS primitives; no custom
  crypto), the 10B/10C/10D reports, SVG_PREVIEW.md §2/§8.

## Architecture decision (no ambiguity stop)

The W5 row fixes *what* the viewer shows and §5.4 fixes *how* it is served;
neither fixes the CLI shape (10A left W5 as an adapter). Finalized
consistently with the existing CLI (step 2): `nexa preview … --web` writes
the deterministic viewer bundle into the artifact directory; `--web-serve
[--port N]` runs the §5.4 local server. The **bundle documents** are the
deterministic "Web output" of the MVP4 gate; the session token is a
transport secret and never enters them.

## Step 1 — Viewer bundle generator + sanitizer (`tools/nexa-preview/src/web.rs`)

**Deliverable.** `render_bundle` builds the deterministic four-document
viewer bundle (`viewer.html`, `viewer.json`, `frame.svg`, `style.css`) from
the shared pipeline artifacts — no parallel parser/UI semantics (the layout
panel runs the same 9C `layout_committed`; the SVG is the 10C/10D
projection; the inspector is the 10B read-only envelope):

- **Panels (all present, every pane labelled by mode):** SVG canvas (inline
  sanitized projection with the provenance comment and the `SIMULATED
  PREVIEW` badge preserved — never cropped), component tree (committed
  node kinds + props), layout hierarchy (9C frames in LU + dp, clips,
  overflow), state & properties (inspector envelope JSON, explicitly
  read-only — OQ-PRV-02 stays OPEN), viewport dimensions (dp + LU + theme
  + direction + bounds), errors & warnings (diagnostics + placeholders +
  incomplete/limit), preview fixtures & mocks (label + sha256 digest from
  the provenance envelope), supported-animation information (the 10B
  subset manifest read-only: `async`/`nav`/`animation` **declared empty in
  preview v1** — never invented; 10F data would surface here when
  present), provenance summary (schema/mode/badge/determinism_key/
  incomplete).
- **`viewer.json`:** canonical sorted-key data document (`nexa.preview.web/v1`)
  with the same facts plus the full provenance envelope and the sanitized
  SVG string — machine consumers get data as data.
- **Security (rule 3 / §5.4 / T8), layered:**
  1. every user/fixture/diagnostic string is HTML-escaped on output;
  2. `sanitize_svg` defensively re-filters the pipeline SVG before it is
     embedded/served: drops `<!DOCTYPE>`/`<!ENTITY>` (XXE/billion-laughs),
     `<script>`/`<foreignObject>`/`<iframe>`/`<object>`/`<embed>`/`<link>`/
     `<meta>`/`<base>`/`<form>`/media/`<animate>`, `on*` event attributes
     (broad `on`+alpha heuristic; `opacity` is the sole documented
     exception), URL attributes with `javascript:`/`vbscript:`/`data:text/
     html`/`file:`/`//`/`http(s):` schemes (no host network or file access
     from content), and `style` attributes with `url(`/`expression(`;
  3. the page itself is **script-free** and references no external
     resources (stylesheet is a same-origin bundle document — the §5.4 CSP
     has no `style-src 'unsafe-inline'`);
  4. the strict CSP is embedded as a `<meta>` policy (sent as an HTTP
     header by the step-2 server) — `default-src 'self'; script-src 'self';
     object-src 'none'` plus stricter explicit directives.
- **Determinism:** identical inputs → byte-identical `html`/`json`/`svg`/
  `css` (no timestamps, no randomness in documents); total size bounded by
  `MAX_BUNDLE_BYTES` (64 MiB `output` budget alignment — bounded
  resources).
- **Honesty:** the page states it is a read-only simulated preview, no
  pixel-perfect native claim; mode labels preserved on every pane.

**Tests (7 new; nexa-preview 42 → 49 unit tests).** All required panes
render with real content (tree/layout/inspector/viewport/diagnostics/
fixtures/animation/provenance + ≥9 mode labels); hostile text is escaped on
every surface (raw `<script>`/`<img` never appear); `sanitize_svg` strips
executable/external constructs (script, handlers, `javascript:`, host/file
refs, doctype/entities, foreignObject/iframe) while keeping legitimate
content (`opacity`, shapes); sanitization preserves the generated SVG's
provenance comment + badge; the page has no scripts/handlers/external loads
and carries the CSP; bundle bytes are byte-identical across renders with a
pinned golden sha256
(`3615fc591c4d142ee5daf37535a096acc08abbb68ef04a499bbf28bab5ff011c`);
missing root renders error panels (never a crash) with labels still
surfaced.

**Suite before → after.** 994/0/0 → **1001/0/0** predicted (final count
recorded in the closeout section after the full suite run).

## Step 2 — §5.4 local server + CLI integration

**Deliverable.**

- **Local viewer server** (`ViewerServer` in `tools/nexa-preview/src/web.rs`),
  implementing the §5.4 / SECURITY_MODEL T8 boundary exactly:
  - binds **`127.0.0.1` only** (`TcpListener::bind(("127.0.0.1", port))`;
    test asserts the bound address is the IPv4 loopback);
  - **CSPRNG per-session token** (32 bytes hex) delegated to OS primitives
    (`/dev/urandom`; SECURITY_MODEL §4: no custom cryptography), accepted as
    query parameter, `Authorization: Bearer`, or `HttpOnly; SameSite=Strict`
    cookie; missing/wrong token → **401**; the CLI prints the tokenized URL
    (`http://127.0.0.1:<port>/?token=…`) on stderr (stdout stays empty per
    CLI discipline);
  - **strict CSP on every response** (§5.4 exact policy plus explicit
    stricter directives), `X-Content-Type-Options: nosniff`,
    `Referrer-Policy: no-referrer`, `Cache-Control: no-store`;
  - **fixed document allowlist** (`/`, `/viewer.html`, `/viewer.json`,
    `/frame.svg`, `/style.css`) — unknown paths and traversal attempts
    (`/etc/passwd`, `/../secret`, `/%2e%2e/x`, encoded variants) are 404:
    the server never reads host files; served bytes equal the bundle bytes;
  - **HTTP hardening (T8):** GET-only (405 + `Allow: GET` otherwise),
    header block capped at 8 KiB (oversized → 400), `Transfer-Encoding` and
    non-zero `Content-Length` rejected (400; no body parsing), malformed
    request line → 400, read/write timeouts (5 s), sequential accept loop
    (concurrency bounded at 1 — the T8 semaphore in its simplest sound
    form), clean FIN close after draining in-flight input (error responses
    are never eaten by TCP resets).
- **CLI (consistent with `nexa preview`):** `--web` writes the deterministic
  bundle (`viewer.html`, `viewer.json`, `frame.svg`, `style.css`) into the
  artifact directory beside the standard artifacts; `--web-serve [--port N]`
  generates the bundle in memory and serves it (default port 0 = ephemeral);
  `--port` without `--web-serve` and invalid ports are usage errors (exit 2).
  All parse sites updated (struct, defaults, arg loop, `=value` merge,
  `cmd_run` literal, help).

**Tests (6 new; 4 server + 2 CLI).** Server binds loopback-only with a
64-hex-char token and 401s missing/wrong tokens; serves all four documents
byte-exact with the strict CSP/nosniff headers and the session cookie;
rejects traversal/unknown paths (404), non-GET (405), bodies/transfer
encodings/malformed lines (400); caps oversized header blocks (400). CLI:
`--web` writes the bundle with all panes + ≥9 mode labels + escaped content
and byte-identical documents across runs (standard artifacts unchanged
alongside); `--port` misuse (without `--web-serve`, overflow, non-numeric,
negative) is rejected.

**Suite before → after (step 2).** nexa-preview 49 → 55 unit tests (11 web);
nexa CLI tests 19 → 21. Final aggregate recorded below.

## Step 3 — Docs, trust-boundary invariant test, closeout

**Docs.** New `docs/ui/WEB_VIEWER.md` (the W5 consumer contract: bundle
documents, panes, the §5.4/T8 trust boundary in full, transport rules,
inspector/fixture OPEN-question scope, CLI, honest limitations);
`docs/release/KNOWN_LIMITATIONS.md` gains the 10E section (read-only
local-only viewer; OQ-UI-22/23/OQ-PRV-01/02 OPEN; subset-only animation
info; no PNG; simulated-not-pixel-perfect).

**Additional test (step 3).** `session_token_never_leaks_into_served_documents`:
the transport secret appears in no served body on any path (determinism
invariant — bundle bytes are session-independent), verified against the
live server.

## Final verification

- Full suite `cargo test --workspace --offline --no-fail-fast` at the 10E
  head: **1008/0/0 across 79 `test result: ok` lines + 30 doctest targets**
  (30 = rustdoc-missing toolchain artifact, recorded since 10B; baseline
  994 → +14 new tests exactly). No regression in any existing suite
  (screenshot/preview goldens intact).
- `cargo clippy --workspace --all-targets --offline -- -D warnings`: clean.
- `cargo fmt` policy: no change to the known record-only
  `nexa-ui-android`/vendor formatting output; 10E files rustfmt-clean.
- Manual smoke: `nexa preview … --web` bundle correct; `--web-serve`
  tokenized URL printed on stderr; `--port` misuse exit 2.

## Commits

| Commit | Step |
|---|---|
| `8ec5f57` | s1: viewer bundle generator + untrusted-content sanitizer + 7 tests |
| `bb8051a` | s2: §5.4 local server + CLI integration + 6 tests |
| `0b9e7ad` | s3: docs + trust-boundary invariant test + this closeout |
| `634de35` | fix: rustfmt the s2 post-clippy `Debug` impl (fmt gate) |

CI at the final head `634de35` is green on all gates — MSRV floor
(1.97.0: fmt scoped, clippy `-D warnings`, tests), the OQ-1 Rust
Toolchain Provisioning Gate (1.100.1), Interop, Docs/Links, and the
Android 9G integration workflow (push `50664563153`, pull_request
`50664568134`, Android `50664568071`).

## Security boundary and limitations (summary)

Trust boundary = everything project-derived (strings, fixtures, diagnostics,
inspector values, the SVG) is untrusted and is escaped/sanitized (script
elements, event handlers, URL/`style`-based loaders, doctype/entities all
stripped; provenance comment + badge preserved). The page is script-free
with no external loads; the server is `127.0.0.1`-only with a CSPRNG
per-session token (never in document bytes), strict CSP + nosniff +
no-referrer + no-store, a fixed document allowlist (no host file access),
GET-only with header caps, body/transfer-encoding rejection, timeouts and
bounded concurrency. Limitations: read-only (no mutation, OQ-PRV-02),
in-process/local transport only (OQ-UI-22), JSON-v1 fixtures only
(OQ-UI-23), subset-only animation info, SVG projection honesty (no PNG,
no pixel-perfect native claim).

## OPEN items — deliberately still OPEN

OQ-UI-21 (workflow), **OQ-UI-22 (inspector transport/authorization)**,
**OQ-UI-23 (fixture codec/selectors)**, OQ-PRV-01 (PNG), OQ-PRV-02
(mutation triggers), OQ-PRV-03 (native comparison), OQ-PRV-04 (consumers).
None were resolved or worked around.

## Handoff

- **Is 10F Studio unblocked?** W5's viewer is complete and its surface is
  the settled 10C/10D contract + the `nexa.preview.web/v1` bundle; 10F
  (Studio TUI) is unblocked *within the 10A/10B read-only inspector and
  the 10E bundle/server surfaces* — its UI must not introduce state-editing
  or a second transport (OQ-PRV-02 / OQ-UI-22 remain OPEN). 10F
  nav/animation handling must follow the subset manifest contract (declare
  empty in v1, surface per-evidence when present).
- **Blocked on OQ-UI-22:** any inspector access outside the in-process
  read-only envelope (remote/attached transport, authz model).
- **Blocked on OQ-UI-23:** any fixture beyond the JSON v1
  `nexa.ui.state-fixture/v1` shape, and per-instance selectors.

**Status: 10E complete — stopping here per the task ("do NOT start 10F").**
