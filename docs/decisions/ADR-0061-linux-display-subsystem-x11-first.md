# ADR-0061: Linux desktop display subsystem — X11-first (core protocol + MIT-SHM blit), Wayland documented as a gated follow-up (Phase 13F)

- **Status:** **Accepted — 13F-impl-1 scope only** (2026-12-31, owner; PD-45). Scope: the 13F-impl-1 slice exactly — the X11 present path via `x11rb` (`XPutImage`; MIT-SHM deferred pending a safe-mapping mechanism or a PD-3/cap decision — never reached via FFI in this slice), core protocol events + `GetKeyboardMapping` wiring reserved for impl-3, the `runtime/nexa-desktop` crate and `nexa-desktop-verify` harness, the CI-authoritative Xvfb smoke (PD-47), and the committed FNV-1a framebuffer golden. Authorizes no window decorations decision change, no Wayland leg, no packaging, and no impl-2/3/4 work.
- **Date:** 2026-12-31 (UTC)
- **Related:** `docs/architecture/PHASE_13_13F_DESKTOP_RENDERER_DESIGN.md` (§3, §10); `PHASE_13_PLAN.md` §5.13F; ADR-0058 (second dispatcher precedent); ADR-0035 (Android reference); ADR-0024/ADR-0052 (DisplayList v2 translation/opacity scopes — axis-aligned); PD-7/PD-19/PD-38; plan non-goals (no Wayland/X11 parity claim; software framebuffer only; macOS/Windows out of scope)
- **Resolves (proposed):** which window-system protocol the v0.1 Linux desktop renderer binds to, how the framebuffer reaches the window, and what CI can verify display-less
- **Does not resolve:** GPU anything (out of scope); Wayland support (follow-up only, gated — see revisit criteria); packaging; system tray; global hotkeys; frame timing guarantees; XInput2 vs core event selection (design §8 picks core + XKB keymap, refinement at impl-1); HiDPI scaling beyond a fixed renderer-input density (OQ-RND-09 unchanged); any OPEN OQ; any acceptance of this ADR

## Context (verified on disk / observed this session)

- The 13F plan clause says the display choice ADR must pick "direct X11 via raw protocol bytes, Wayland via `libwayland` FFI, or a minimal winit-class shim — no crates are pre-authorized; every candidate needs PD-7 or zero-dep FFI". It does not choose.
- This sandbox (uid 1001, not root) cannot install anything display-related: `apt-get install xvfb` → `Could not open lock file /var/lib/dpkg/lock-frontend (13: Permission denied)`; `deb.debian.org` HTTPS fails with TLS EOF; no `Xvfb`/`weston`/`Xorg` binaries; **no** libEGL/libgbm/libwayland/libxkbcommon anywhere; **no** dev headers (`/usr/include/X11` absent). Present: `libX11.so.6` (2:1.8.4), `libxcb.so.1.1.0`, `libXext.so.6` (MIT-SHM lives in libXext), `libfontconfig`, `libfreetype`.
- CI (`ubuntu-latest`) ships Xvfb (GitHub `actions/runner-images` 24.04 image list: xvfb 2:21.1.12-1ubuntu1.8/.9; 26.04: 2:21.1.22-1ubuntu1.2 — release notes, linked in the report §4). So an Xvfb-based display-less smoke job is feasible in CI exactly the way the pixel leg is CI-authoritative in 13D (PD-38 precedent).
- Software rasterization into a memory framebuffer is trivially deterministic (verified locally: a 96×64 buffer + integer `fill_rect` + FNV-1a recompute is bit-stable; the scratch script is not committed). Window **presenting** is the only hard part and is exactly what this ADR decides.
- The DisplayList v2 scopes are axis-aligned translation + permille opacity only (ADR-0052) — no rotation/scale paths — so the software blit needs only rect-friendly operations.

## Decision (Proposed)

1. **v0.1 binds to X11.** Window creation, an event loop on the X11 connection fd, and presentation of a CPU framebuffer via **MIT-SHM** (`XShmPutImage` equivalent) when the extension is present, with an automatic **XPutImage-over-socket fallback** when it is not (both paths are specified in one code path; MIT-SHM is an optimization, not a semantic difference — the fallback keeps correctness on servers without it).
2. **Client library: `x11rb` (0.14.0, 2026-07-16; pure-Rust; no C FFI; MIT/Apache-2.0)** — proposed for owner sign-off under PD-7. `x11rb-protocol` ships the MIT-SHM extension (`x11rb::protocol::shm`). Zero new unsafe sites are required by our crate (the crate's API is safe); workspace `unsafe_code = "forbid"` is respected. *If the owner declines the dependency, the fallback is a raw-protocol minimal X11 client written in-tree (core handshake + CreateWindow + PutImage + XPutImage fallback, ~600–900 lines, zero deps, higher impl cost and audit surface) — recorded as the zero-dep alternative, not pre-commissioned.*
3. **Headless verification path = Xvfb (CI-authoritative, PD-38 pattern).** The smoke test opens an `:N` display on Xvfb (`xvfb-run -a`), creates a window, paints a deterministic scenario set, captures the framebuffer (via MIT-SHM readback or a second `XGetImage`), hashes it (FNV-1a/SHA-256), and compares against a committed golden. No pixel/text-rasterization parity is claimed anywhere; the golden pins only this host+build. Never `continue-on-error`; failure = gate unmet (PD-38-style wording applies).
4. **Keyboard: core protocol events + `GetKeyboardMapping` keymap** (no `libxkbcommon` C dependency; no `XKB` extension FFI in v0.1). Modifier translation for the smoke set (Tab/Shift-Tab/Enter/Space/Escape/arrows) uses the 8 base modifiers from the core keymap. Pointer: `ButtonPress/ButtonRelease/MotionNotify`. Resize: `ConfigureNotify` ⇒ relayout (design §7). Focus: `FocusIn/FocusOut`.
5. **Wayland is documented, not shipped, in v0.1.** A Wayland leg would need `wayland-client` + `wayland-sys` (FFI to system `libwayland`; dev headers at build time) or a hand-rolled `wl_shm` protocol client (zero-dep but large), and a headless compositor in CI (`weston --backend=headless` via `apt install weston` — available with sudo in CI but not in this sandbox; unverified). It is deferred to its own ADR with revisit criteria (§Revisit). Nothing in this ADR claims Wayland works or is broken — it was not testable here; only Xvfb-class X11 is claimed CI-feasible.
6. **Window decoration and WM behavior are a documented non-claim.** v0.1 renders into its own window; title bar/borders (if any) are the host WM's; the app never draws chrome. No `_NET_WM` hint negotiation beyond a sane default class. No `_NET_WM_ICON` v0.1.
7. **Frozen allowlist: NONE.** No parser/sema/HIR/MIR edits; the work is entirely in a new `runtime/` crate plus CI YAML (impl-1, not this slice). **Unsafe: Δ0 expected** (x11rb is safe; our code stays safe; no FFI if x11rb is chosen).
8. **PD-7:** the proposal adds `x11rb` (+ its locked closure) to the lockfile **only if the owner signs off** (F2/F4). The zero-dep raw-protocol fallback is pre-written into the design so a decline costs nothing architectural — only impl effort. `x11rb-protocol` is a default-feature member; the proposal uses default features (MIT-SHM included), `x11rb::connection::Connection` (blocking), no async.

## Alternatives considered

(A) **Wayland via `libwayland` FFI (wl_shm) first** — rejected for v0.1: needs system `libwayland-client` + headers in CI and dev machines; two protocol families to support for the same result; headless compositor in CI is `weston` (installable but unverified here); X11 serves both the target (Linux desktop v1) and the CI constraint with one protocol. Kept as documented follow-up (§Revisit), not abandoned.
(B) **Surfaceless EGL (`EGL_MESA_platform_surfaceless` / `EGL_PLATFORM_SURFACELESS_MESA`)** — rejected: it is the GPU-adjacent path (the plan forbids a GPU claim for 13F v1; software framebuffer only); requires `libEGL` at runtime (absent here); ties headless CI to an EGL driver stack for zero benefit over MIT-SHM; Android/web paths never used EGL. Revisit only if a GPU renderer is ever commissioned — at which point it is a different sub-milestone.
(C) **`winit`-class minimal shim** — rejected: pulls a large dependency tree (windowing + event loop + HiDPI + IME + accessibility hooks transitively); violates the plan's "no crates are pre-authorized" and the minimal-PD-7 posture; duplicates what ~1k lines of X11 code do; adds review surface without a gate that needs it.
(D) **Raw-protocol X11 client, fully in-tree, zero deps** — *kept as the owner's zero-dep escape hatch (§Decision 2)*, not the default: roughly doubles impl-1 audit/implementation surface vs x11rb; the handshake, atom interning, event parsing and MIT-SHM extension each become hand-written. Owner's call.
(E) **xcb via direct FFI** — rejected: system libxcb/libXext FFI + unsafe (violates "zero new unsafe" posture for this crate family and PD-3 dispositions for no upside vs x11rb); also C headers at build time.
(F) **GLX/EGL windowed** — rejected with (B).

## Revisit criteria

- Ubuntu/GitHub runner images drop X11 libraries or Xvfb (the 2026 runner transition toward Ubuntu 26.04 as `ubuntu-latest` is already underway — actions/runner-images announced ubuntu-latest → 26.04 in Nov 2026; Xvfb is present in both lists today — revisit if it disappears).
- Any owner commission for Wayland support (then ADR-0061 amendment + `weston --backend=headless` CI leg + smoke; `wayland-client` dep proposal under PD-7).
- MIT-SHM missing on a target we care about and XPutImage fallback measured unacceptably slow (then and only then revisit presentation, not protocol).
- 13F field feedback that X11 porting to target distros fails (Wayland-only distros without Xwayland).
- Plan change to allow a GPU backend (reopens (B)/(F) — new ADR, not an amendment).

## Consequences

- impl-1 can proceed (after owner ratification of this ADR + F2/F4/F5) with a small, pure-Rust, MIT-SHM-presenting software renderer and a CI leg that runs display-less.
- The desktop track reuses the 9C/9D/9E/9F pipeline verbatim (design §4) — the X11 client never interprets DisplayList semantics; it only creates a window, presents a buffer, and forwards events.
- If MIT-SHM is absent the fallback path is correct but slower; both paths present the same bytes (one buffer, two transports).
- No AT-SPI/a11y claim (ADR-0063 / design §11). The X11 window is not reachable by Linux screen readers in v0.1.

## Frozen allowlist

**NONE.** No frozen-stage files; runtime/client-layer only; CI YAML at impl time. The X11 keymap path explicitly avoids the `XKB` extension and `libxkbcommon`.
