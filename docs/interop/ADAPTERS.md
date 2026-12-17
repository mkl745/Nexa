# Framework Adapter Engine (Phase 07)

Status: **manifest schema, registry, validation rules, and CLI implemented**
(`compiler/nexa-adapter`, `nexa adapter validate|list`). Seven manifests live in
`adapters/`. One of them (`c-abi`) is *verified*; the rest are `designed` or
`experimental` and say so in the manifest itself.

An adapter manifest is a machine-checkable claim. It answers: which framework
and versions, which platforms, which strategy, which runtime dependencies and
permissions, which APIs are supported, which are deliberately unsupported, what
differs semantically, and how the claim was verified.

## 1. Manifest schema

```toml
schema = 1
id = "react-native"                     # stable id, unique in the registry
framework = "React Native"
framework_versions = ">=0.72, <0.78"
nexa_version = ">=0.1, <0.2"
platforms = ["android", "ios"]          # required, non-empty
language = "typescript"
strategy = "binding-generator"          # see §2
parser = "swc"                          # required for source-transformer
boundary = "in-process"                 # required for runtime-bridge
sandboxed = true                        # required for wasm-component
entry_points = ["…"]                    # files that implement the adapter
dependencies = ["…"]                    # runtime libs / SDKs / interpreters
permissions = ["INTERNET"]              # platform permissions
semantic_differences = ["…"]            # required in practice (warning if empty)
unsupported_apis = ["…"]                # required key (empty array = full coverage)
verification = "verified"               # verified | experimental | designed

[[apis]]
name = "NativeModule"
mapping = "nexa:interop/napi"
note = "only string/byte payloads in 0.1"

[[tests]]
name = "node_addon"
path = "relative/to/manifest/test.mjs"
verified = true
```

Parsing is a small TOML reader (tables, arrays of tables, multi-line arrays,
strings with escapes, integers, booleans). Unknown keys are ignored by design in
0.1 but required keys are enforced.

## 2. Strategies

| Strategy | Promise | Additional requirement |
|---|---|---|
| `direct` | Nexa emits the framework's artifact; no translation layer | — |
| `binding-generator` | NIDL generates typed bindings for the foreign runtime | — |
| `source-transformer` | a **real parser/AST** rewrites foreign source into Nexa | `parser = "<real parser>"`; regex names are rejected |
| `runtime-bridge` | each side keeps its runtime; calls cross an explicit boundary | `boundary = in-process|service`, ≥1 runtime dependency; service needs permissions |
| `wasm-component` | Nexa compiles to a WASM component in a sandbox | `sandboxed = true` |

## 3. Validation rules

Errors (manifest unusable):

* missing required key, empty `platforms`, or missing `unsupported_apis` key;
* `source-transformer` without `parser`;
* `runtime-bridge` without `boundary`;
* `wasm-component` without `sandboxed = true`.

Warnings (claim too strong, must be resolved or accepted explicitly):

* `verification = "verified"` with no `verified = true` test;
* `parser` that looks like a pattern matcher (`regex`, `regexp`);
* `runtime-bridge` with no runtime dependencies listed;
* a service boundary with no permissions;
* no `semantic_differences` declared.

Registry-level checks (`nexa adapter list <dir> --verify`):

* duplicate adapter ids;
* two adapters claiming the same framework + platform + version range;
* every `tests[].path` exists relative to the manifest;
* a `verified` claim is backed by at least one verified test.

`--verify` exits `1` when any check fails. That is the CI gate.

## 4. Registry

`Registry::load_dir` recursively finds `*.toml` files that contain `id =` and
returns manifests sorted by id. `Registry::verify` produces the report above;
`Registry::conflicts` produces the cross-manifest conflicts;
`Registry::language_support_matrix` renders the Markdown table used in
`docs/interop/LANGUAGE_SUPPORT_MATRIX.md`.

There is no network access and no framework installation: a manifest is a
description, and verification is limited to what this repository can run.

## 5. The manifests

| id | Framework | Strategy | Verification |
|---|---|---|---|
| `c-abi` | C11 libraries (SysV AMD64) | binding-generator | **verified** (`examples/interop/mathkit/run.sh`) |
| `android-jni` | Android SDK/NDK | direct | designed — no JDK/NDK in the reference environment |
| `kotlin-jvm` | Kotlin/JVM | source-transformer (PSI) | designed |
| `flutter` | Flutter | runtime-bridge (in-process) | designed |
| `react-native` | React Native | binding-generator | designed — but the N-API addon it names *runs* (JS test passes) |
| `python-embedded` | CPython | runtime-bridge (in-process) | experimental — `ctypes` path runs, embedded interpreter does not |
| `wasm-plugin-host` | WASI 0.3 component model | wasm-component | designed |

Honesty rules applied to those rows:

* `android-jni` and `kotlin-jvm` generate JNI/Java *skeletons* only; they are not
  compiled anywhere and their manifests say `designed`.
* `react-native` is `designed` even though the underlying N-API addon is tested,
  because nothing here runs React Native itself.
* `python-embedded` is `experimental`: the ctypes module is tested; embedding
  CPython inside a Nexa process is not implemented.
* `wasm-plugin-host` has a WIT file but no component toolchain, so it stays
  `designed` and its manifest requires `sandboxed = true`.

## 6. Adding an adapter

1. Copy an existing manifest, pick a unique `id`, and fill **every** key.
2. List the unsupported APIs. An empty array is allowed only if the adapter
   really covers the whole surface.
3. Write at least one reproducible test and reference it from `[[tests]]`.
4. Only then set `verification = "verified"`.
5. Run `nexa adapter list adapters --verify`; fix warnings or document why they
   are acceptable in the manifest's `semantic_differences`.

## 7. What is *not* claimed

* No framework is installed, so no adapter is asserted to work end-to-end with
  its framework.
* `source-transformer` adapters name a real parser API but the transformation
  itself is Phase 08+ work; the manifest records the requirement so it cannot be
  quietly downgraded to regex substitution.
* The registry is not a package manager: it does not resolve, download, or pin
  foreign dependencies.
