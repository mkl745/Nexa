# Nexa Modules, Packages and Visibility

## 1. Source/module layout

A package root contains `nexa.toml`; default source root is `src/`. Each `.nx` file is one module. `src/main.nx` is binary root, `src/lib.nx` library root. A declaration `mod account;` loads `src/account.nx`, or `src/account/mod.nx` if both forms are not present; if both exist compilation fails as ambiguous. Inline `mod account { ... }` defines a nested module in that file. Module tree is determined by source layout/declarations, not filename guessing beyond these rules. Paths use `::`.

Modules form namespaces. Name lookup precedence: local binding, enclosing module item, explicit import, then built-in prelude (`Bool`, integer/float primitives, `Option`, `Result`, `Some`, `None`, `Ok`, `Err`). No wildcard import. `use a::b::Item as Alias;` or explicit grouped imports only. Import cycles among modules inside a package are permitted if item dependencies resolve; initialization cycles are impossible because v0.1 has no dynamic global initialization. Package dependency graph must be acyclic; path resolution/canonical package identity detects self/cyclic dependencies.

## 2. Manifest/package identity

`nexa.toml` `[package] name`, `version`, `edition`, optional `surface`, license; package name is lowercase ASCII `[a-z][a-z0-9_-]*`, canonicalized with hyphen/underscore preserved (distinct identities). Version is SemVer. Edition is `2027`. Root manifest path defines local package identity; workspace members share root lockfile. Initial Phase 6 supports path dependencies; Phase 11 registry resolution follows ADR-0015 PubGrub + `nexa-index/v1` static sparse content-addressed mirror. Sources are explicit: path, canonical registry alias, or git revision; a lockfile pins exact version/source/digest. `--locked` rejects drift; offline disables network. Package fetch/unpack executes no code. Semantic versioning follows compatibility strategy: before 1.0 breaking changes per minor with migration note; after 1.0 patch/minor preserve public API; major for breakage.

Manifest package `edition` fixes language compatibility. Compiler version, standard library version and target are separate axes. Language edition gates semantics; runtime profile selects available APIs; target triple selects ABI/platform support. No source-level ambient environment reads. `cfg` predicates come from target and explicit manifest feature set and are recorded in build key.

## 3. Visibility and re-exports

Items and modules are private by default. `pub` exposes an item from its defining module, subject to all path components being public. Struct fields/enum variants are independently private/public. Public signatures may not leak private types; private types may appear only behind opaque public handles with public API contract. No `pub(crate)` in v0.1. `pub use path::Item as Alias;` re-exports explicitly; re-export preserves identity, does not duplicate definitions. Duplicate imported name in the same scope is an error unless both resolve to same DefId. Aliases do not bypass privacy.

## 4. Cycles and initialization

Package dependency DAG is mandatory, cycle diagnostic includes shortest dependency cycle path. Module import cycles inside a package are allowed; type recursion is allowed through indirection (`Box`, pointer, `Shared`) but infinitely sized direct recursive structs are rejected. No package/module runtime initialization blocks, static constructors or order-dependent global initializers. `const` and immutable `static` use compile-time evaluation.

## 5. Conditional/platform modules

Conditional compilation uses `#[cfg(target_os = "...", target_arch = "...", feature = "...")]` with finite compiler-known keys; unsupported key/value is error. Predicate expression is conjunction/disjunction/not with parentheses. Mutually exclusive module alternatives may use same public names only if the build selects exactly one; zero or multiple selections for required module is error. Configuration is compile-time only, not runtime. Target-specific API is not available on other target unless a cross-platform facade is supplied. Conditional dependency declarations are manifest-level and resolved before source compilation.

## 6. Source resolution and SemVer

Path dependency path is relative to declaring manifest and canonicalized; escaping workspace root is allowed only by explicit path configuration. Registry identities include registry alias and package name; same name from distinct sources is distinct package. Resolver defaults to highest compatible SemVer subject to prerelease rules; `--minimal-versions` tests lowest compatible. Lock records source, version, checksum, dependency edges and optional provenance. Yanked package is rejected for new resolution but an existing lock may continue if integrity verified, unless security policy blocks it. API compatibility uses language editions, standard library SemVer and explicit NIDL/C ABI interface SemVer. Nexa internal ABI is unstable across compiler versions.

## 7. Examples

Valid:
```nx
// src/lib.nx
pub mod math;
pub use math::sum as add;
```
```nx
use app::math::sum as add;
use std::console::{print, IoError};
fn main() -> Result<(), IoError> { print(add(2, 3)) }
```
Invalid: import private item (E0112); `mod x;` with both `x.nx` and `x/mod.nx` (E0103); package dependency cycle (E0120); two glob imports are not possible because glob syntax is unsupported (E0101); public signature exposes private type (E0115).
