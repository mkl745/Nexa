# Interop Guide: calling C from Nexa and Nexa from C

> **Status (2026-12-26):** both end-to-end paths below were executed against
> the Phase 12H head and pass. The only **verified** adapter is `c-abi`
> (SysV x86_64 scope). Everything beyond it — Python-embedded (experimental),
> JNI/Kotlin/Flutter/React-Native/WASM-plugin-host (designed) — carries no
> support claim; see `docs/interop/LANGUAGE_SUPPORT_MATRIX.md` and
> `docs/release/COMPATIBILITY_MATRIX.md`.

## 0. The three pieces

1. **NIDL** (`.nidl`) — the single source of truth describing the contract:
   functions, types, error mapping, ownership transfer.
2. **nexa-nidl** (via the CLI) — checks a contract (`nexa nidl check`),
   generates bindings (`nexa nidl gen`), and answers compatibility
   (`nexa nidl compat`).
3. **Adapters** (`adapters/*/adapter.toml`) — per-framework metadata with a
   `verification` tier. Only `c-abi` is `verified`.

## 1. Nexa → C: link against a C library

The `examples/interop/mathkit/` contract (`mathkit.nidl`) declares the
library; bindings live in `mathkit/generated/`. Build the static/shared
library and call it from Nexa:

```sh
NEXA=/path/to/nexa ./examples/interop/mathkit/run.sh --check
```

Observed 2026-12-26 (tail):

```
ok: libmathkit.a + libmathkit.so
built bin:mathkit_demo -> .../mathkit/build/mathkit_demo
ok: Nexa called mk_add/mk_scale/mk_checksum/mk_session_*
```

What happened under the hood: `#[link("mathkit")]` on the Nexa side names
the library; the linker resolves `mk_add` etc. against `libmathkit.a`.

## 2. C → Nexa: export Nexa functions to C

```sh
NEXA=/path/to/nexa ./examples/interop/c_caller/run.sh
```

Nexa functions export as `nx_u_<fn>` symbols with the C ABI; a static
library is produced and linked into a plain C program. Observed 2026-12-26:

```
add=42
scale=6,-8
checksum=2282810
```

The generated header is `examples/interop/c_caller/nexa_lib.h`; the caller
is `caller.c`. The NIDL compatibility gate (`nexa nidl compat`) rejects a
drift between the committed bindings and the contract.

## 3. Python and Node (same contract, same generated bindings)

`run.sh --check` also exercises:

- **Python ctypes** over `libmathkit.so` — `python: ok`
- **Node N-API** addon over the same bindings — `node: ok`

Neither is a support claim: `python-embedded` is *experimental* and the
Node path is example-grade. They are evidence the contract model works,
not a promise of maintained Python/Node bindings.

## 4. NIDL in five minutes

```sh
nexa nidl check examples/interop/mathkit/mathkit.nidl   # validate
nexa nidl gen   examples/interop/mathkit/mathkit.nidl   # emit bindings
nexa nidl compat <old> <new>                            # breaking-change check
```

NIDL expresses: scalar/struct/enum types, `borrow` vs `take` (ownership
transfer at the boundary), error enums, and `#[link]` metadata. Ownership
rules at the boundary are documented in
`docs/interop/OWNERSHIP_BOUNDARIES.md` — the important one: **a pointer
passed across the boundary has a documented owner**; leaking across it is a
contract violation, not a runtime error.

## 5. Adapter tiers (do not misread these)

| Adapter | Tier | What it means |
|---|---|---|
| `c-abi` | **verified** | tested end-to-end (CI Interop job + the two runs above); SysV x86_64 only |
| `python-embedded` | experimental | manifest valid; no execution evidence claimed |
| `android-jni`, `flutter`, `kotlin-jvm`, `react-native`, `wasm-plugin-host` | designed | schema passes validation; **nothing executes** |

`nexa adapter validate … --verify` enforces the boundary; `nexa adapter compat
--require-verified` refuses promotion. Manifest normalization traps to avoid:
`nexa adapter list` prints versions in a fixed-width field that can overflow
(recorded as A-12G-06, not fixed) — prefer `--json` when scripting.

## 6. Failure modes you will meet

- Symbol not found at link time → you built the wrong profile or forgot
  `--emit staticlib`; check `docs/tooling/CLI.md`.
- `nexa nidl check` fails → the contract names a type the generators do not
  support; the matrix in `docs/interop/LANGUAGE_SUPPORT_MATRIX.md` lists the
  supported subset.
- Mismatched bindings after editing `.nidl` → regenerate (`nidl gen`); the
  committed bindings are byte-compared by CI (`ok: committed bindings match
  the contract`).

## 7. Non-claims

No cross-language memory-safety guarantee exists at the boundary — the C
side is C. No WASI/plugin execution claim (`E0846` fail-closed; PD-4). No
registry-published adapters (no public registry exists; PD-1). No Windows
(x86_64-windows-*) or Apple interop evidence (PD-9).

| Topic | Document |
|---|---|
| The NIDL language | `docs/interop/NIDL.md` |
| ABI details | `docs/interop/ABI.md` |
| Adapter manifests | `docs/interop/ADAPTERS.md` |
| Ownership at boundaries | `docs/interop/OWNERSHIP_BOUNDARIES.md` |
| Support matrix | `docs/interop/LANGUAGE_SUPPORT_MATRIX.md` |
| CI job | `.github/workflows/ci.yml` → `Interop example (C, Python, Node)` |
