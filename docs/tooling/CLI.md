# Nexa CLI

`nexa` supports package workflows and legacy single-file workflows. Run `nexa --help` for the current flag list.

## Commands

- `nexa new <dir> [--template cli|lib] [--surface compact|pro]` creates a project. `server` is intentionally not available until its runtime/profile exists.
- `nexa init [dir]` initializes a project in an existing directory.
- `nexa check [path] [--diagnostic-format text|json]` checks a package or a `.nx` file without emitting native code.
- `nexa build [path] [OPTIONS]` builds declared targets. Progress/status messages go to stderr; successful builds leave stdout empty.
- `nexa run [path] [OPTIONS] [-- <args...>]` builds and runs the selected binary.
- `nexa test [path] [--lib|--bin <name>] [--filter <substring>]` builds and runs a test harness. The CLI reports the aggregate summary.
- `nexa fmt [--surface compact|pro|mixed] [--check|--stdout] <file.nx>` formats in place by default, checks formatting, or prints formatted output.
- `nexa clean [path] [--all]` removes the project's `target/`; `--all` additionally clears the Nexa CAS.
- `nexa doctor [--cc <path>] [--target <triple>]` checks the native toolchain and cache setup.
- `nexa targets` lists supported targets; `nexa tokens` and `nexa parse` provide frontend inspection.

A positional `.nx` path preserves single-file behavior (for example, `nexa build main.nx`). A directory, manifest path, or no path selects package mode. `--` separates compiler options from runtime arguments.

## Build options

Common options include `-o/--output`, `--emit bin|obj|staticlib|dylib|hir|mir|c`, `--emit-meta`, `--release`, `--profile`, `--opt-level`, `--overflow`, `--sanitize`, `--strip`, `--target`, `--cc`, `--link-arg`, `--surface`, `--features`, `--all-features`, `--locked`, and `--no-cache`. `--emit hir|mir|c` writes text and bypasses the artifact cache. `--locked` rejects missing or stale lockfiles. Diagnostics can be emitted as text or JSON.

Exit codes: 0 success, 1 source/build/test failure, 2 usage or I/O failure, 101 assertion/panic termination, and 126 failure to execute a generated program.

## Examples

```sh
nexa new hello
cd hello
nexa check
nexa build --release --locked
nexa run -- --version
nexa test --filter smoke
nexa clean
```
