# mathkit — one contract, four consumers

This is the end-to-end proof for Phase 07. One NIDL contract describes a small
math library; the generators emit the bindings; four different languages talk
to the same C ABI.

```
mathkit.nidl ──nexa nidl──▶ generated/
                             ├── mk_mathkit.h            C ABI (+ _Static_assert layout checks)
                             ├── mk_mathkit_callback_shim.c  callback trampolines
                             ├── mk_mathkit.nx           Nexa wrappers returning Result
                             ├── mk_mathkit.py           ctypes module
                             ├── mk_mathkit.d.ts         typed surface for the N-API addon
                             ├── mk_mathkit.wit          WASI 0.3 component interface
                             ├── mk_mathkit_jni.c        JNI glue (not compiled here)
                             ├── MkMathkit.java          JVM class (not compiled here)
                             └── mk_mathkit.contract.json ABI descriptor + encoding rules
```

```
c/mathkit.c ──cc──▶ libmathkit.a ──link──▶ src/main.nx (Nexa demo)
                 └▶ libmathkit.so ──ctypes──▶ py/test_mathkit.py
                              └────N-API────▶ js/addon.c + js/test_mathkit.mjs
```

## Run everything

```bash
cargo build -p nexa
./examples/interop/mathkit/run.sh --check
```

`--check` additionally fails if the committed files in `generated/` differ from
what the current generator produces (drift detection).

## What each leg proves

| Leg | Command inside the script | Proves |
|---|---|---|
| generation | `nexa nidl gen … --target all` (7 targets) | determinism, 9 files, valid JSON |
| C build | `gcc -Wall -Wextra -Werror` | the generated header is a real, warning-free C API |
| Nexa → C | `nexa build src/main.nx --link-arg -Lbuild` | `#[link]` metadata drives the link line; `take`/`borrow`/`out` work |
| C → Nexa | `nexa build --emit staticlib` + `gcc caller.c` | Nexa exports `nx_u_<fn>` with the C ABI |
| Python → C | `python3 py/test_mathkit.py` | ctypes surface, `IntEnum` statuses, typed exceptions, callbacks, out-params |
| Node → C | `node js/test_mathkit.mjs` | N-API addon: numbers, `Buffer`, `repr(C)` object, external handle + finalizer |
| compat | `nexa nidl compat --old … --new …` | identical contracts are compatible |

Expected tail:

```
ALL INTEROP CHECKS PASSED
```

## Requirements

* `cc`/`gcc`, `ar`, `python3` — always needed;
* `node` with `node_api.h` (default `/usr/local/include/node`, override with
  `NODE_INCLUDE=…`) — the Node leg is skipped with a note if missing;
* the `nexa` driver (`NEXA=/path/to/nexa`).

No package is installed, no network access is used, and nothing here is added
to the Nexa runtime.

## Layout

| Path | What it is |
|---|---|
| `mathkit.nidl` | the contract (the only hand-written interface) |
| `c/mathkit.c` | the C library (`mk_add`, `mk_scale`, `mk_checksum`, session handle) |
| `src/main.nx` | Nexa demo: calls the C library through the generated bindings |
| `src/mk_mathkit.nx` | generated (committed) Nexa bindings |
| `py/test_mathkit.py` | Python consumer + assertions |
| `js/addon.c`, `js/test_mathkit.mjs` | N-API addon and its consumer + assertions |
| `generated/` | every generated artifact, committed so drift is detectable |
| `build/` | scratch output (git-ignored) |

## Notes and limits

* The C library really does mutate the session through a `const` handle; that
  is a documented hazard, not a generator bug (`docs/interop/OWNERSHIP_BOUNDARIES.md`).
* `session_watch` (callback registration) is omitted from the Nexa target: Nexa
  0.1 cannot construct a C function pointer. Python and C *can* register, and
  both tests do.
* `run.sh` builds the demo with `--no-cache`: a cached binary can keep a
  `NEEDED libmathkit.so` entry after the shared object moves, which would fail
  only at run time.
