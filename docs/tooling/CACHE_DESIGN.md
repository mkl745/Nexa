# Build cache design

Nexa uses a local content-addressed store (CAS) under `~/.cache/nexa/cas/` by default. `NEXA_CACHE_DIR` overrides the cache root. The project-local `target/` tree contains user-facing artifacts; the CAS stores immutable outputs and build metadata. `--no-cache` bypasses lookup and writes. Textual emits and non-reproducible/test builds are not reused as normal cached artifacts.

A cache key is SHA-256 over length-delimited deterministic fields: compiler version hash, backend/toolchain identity, target triple, profile and code-generation flags, package/target identity, source-content hashes, dependency interface hashes, NIDL hashes, and the permitted environment allowlist. Feature selection and enabled dependency features are part of the key because cfg filtering changes compiled output. The current implementation conservatively hashes package source content; it does not claim fine-grained incremental compilation.

Writes use temporary files and atomic replacement to avoid exposing partial artifacts. Cache hits are verified against recorded output digests before reuse. `nexa clean` removes only project `target/`; `nexa clean --all` additionally clears the Nexa CAS. It never removes source files or clears the cache by default.

Reproducible native builds normalize compiler cwd, source filenames, locale, `SOURCE_DATE_EPOCH`, and archive metadata (`ar rcsD` where available, with `ZERO_AR_DATE` fallback). Absolute source paths in diagnostics/line directives may still be observable when callers provide absolute paths; package builds use normalized source-relative paths where possible.
