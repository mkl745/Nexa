# Build system

`nexa-build` is the package orchestration layer. It parses manifests, resolves workspace/path-dependency graphs, loads source units and modules, applies cfg/features, validates tests, invokes the compiler pipeline, and coordinates artifact/cache writes.

Artifacts are placed under `target/<profile>/<target-triple>/`. Default builds compile each declared target; library targets use their natural library artifact while binary targets produce executables. `run` selects a binary only. `test` defaults to the library if present, otherwise the default binary; `--lib` and `--bin <name>` select explicitly.

The build graph is deterministic and rejects dependency cycles. There are no build scripts or arbitrary build-time command hooks. The default backend is the C11 backend and requires a compatible C compiler and archiver. `nexa doctor` reports discovered tools and the target support tier: x86_64 Linux GNU is Verified, aarch64 Linux GNU is Experimental, other triples are Planned unless implementation support advances.

The check request stops after semantic analysis. Textual HIR/MIR/C requests bypass artifact caching. Native builds use reproducible code generation by default; `--no-reproducible` is an explicit opt-out. `SOURCE_DATE_EPOCH` defaults to zero for reproducible output unless overridden.
