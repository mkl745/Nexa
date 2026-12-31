# Unsafe / FFI Inventory (Phase 12D)

> **Generated file — do not edit by hand.** `python3
> tools/security/unsafe_inventory.py --doc` rewrites this document from
> `tools/security/unsafe_baseline.json`, which is the authoritative per-site
> record (one row per `unsafe` site with the reviewer classification and
> disposition). `python3 tools/security/unsafe_inventory.py --check` is the CI
> gate: it fails on any `unsafe` site that is missing from the baseline, on a
> stale baseline record whose site no longer exists, and on a
> `forbid(unsafe_code)` status change (§5.3 item 1 of
> `docs/release/PHASE_12_PLAN.md`).
>
> **Scanner note (12A overcount reconciliation).** The 12A seed counts were
> produced by textual matching (87 `unsafe {`, 28 files containing
> `extern "C"`). Those numbers include comments, doc strings and diagnostic
> fixtures. This inventory blanks comments and string/char literals first, so
> its counts are the ones to cite.
>
> **Not in scope here:** `vendor/**` (third-party code, governed by
> `deny.toml`/license review), generated files, and `unsafe` inside
> `#[cfg(test)]` test modules is counted as code (it is still `unsafe`).

## 1. Totals

- Crates scanned: **39** (`compiler`, `runtime`, `backend`, `tools` roots)
- `unsafe { }` blocks: **79**
- `unsafe fn`: **1**
- `unsafe extern "C" fn` pointer *types*: **1**
- `unsafe impl`: **4**
- `extern "C"` items: **21**
- Crates with `#![forbid(unsafe_code)]`: **16 / 39** (`compiler/nexa-adapter`, `compiler/nexa-agent`, `compiler/nexa-build`, `compiler/nexa-cbind`, `compiler/nexa-codegen`, `compiler/nexa-codegen-c`, `compiler/nexa-edit`, `compiler/nexa-ffi`, `compiler/nexa-lsp`, `compiler/nexa-pkg`, `compiler/nexa-plugin`, `compiler/nexa-recovery`, `runtime/nexa-async`, `runtime/nexa-http`, `runtime/nexa-net`, `runtime/nexa-runtime-core`)

## 2. Per-crate status

| Crate | unsafe blocks | unsafe fn | unsafe impl | extern "C" | `unsafe_code` lint |
|---|---|---|---|---|---|
| `backend/nexa-server` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa-adapter` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-agent` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-ast` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa-build` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-cbind` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-codegen` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-codegen-c` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-diag` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa-edit` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-ffi` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-format` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa-hir` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa-lexer` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa-lsp` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-mir` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa-nidl` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa-parser` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa-pkg` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-plugin` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-recovery` | 0 | 0 | 0 | 0 | forbid |
| `compiler/nexa-sema` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa-source` | 0 | 0 | 0 | 0 | none |
| `compiler/nexa-token` | 0 | 0 | 0 | 0 | none |
| `runtime/nexa-async` | 0 | 0 | 0 | 0 | forbid |
| `runtime/nexa-db` | 25 | 0 | 1 | 2 | deny |
| `runtime/nexa-desktop` | 0 | 0 | 0 | 0 | none |
| `runtime/nexa-http` | 0 | 0 | 0 | 0 | forbid |
| `runtime/nexa-net` | 0 | 0 | 0 | 0 | forbid |
| `runtime/nexa-platform` | 3 | 0 | 0 | 2 | allow |
| `runtime/nexa-reactor` | 9 | 0 | 0 | 1 | allow |
| `runtime/nexa-runtime-core` | 0 | 0 | 0 | 0 | forbid |
| `runtime/nexa-tls` | 42 | 1 | 3 | 2 | allow |
| `runtime/nexa-ui` | 0 | 0 | 0 | 0 | none |
| `runtime/nexa-ui-android` | 0 | 0 | 0 | 5 | deny |
| `runtime/nxr-web` | 0 | 0 | 0 | 9 | deny |
| `tools/nexa-bench` | 0 | 0 | 0 | 0 | none |
| `tools/nexa-preview` | 0 | 0 | 0 | 0 | none |

## 3. Per-site records

| Site | Class | Disposition | Reviewer note |
|---|---|---|---|
| `runtime/nexa-db/src/conn.rs:69` (unsafe_block) | justified | accepted | `sqlite3_libversion` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:75` (unsafe_block) | justified | accepted | `CStr` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:86` (unsafe_block) | justified | accepted | call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:95` (unsafe_block) | justified | accepted | `sqlite3_extended_errcode` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:122` (unsafe_impl) | bounded | accepted | `Send for Connection`: sound because SQLite is opened with `SQLITE_OPEN_FULLMUTEX` (serialised mode) and `Connection` is deliberately not `Sync`, so `&Connection` never crosses threads. |
| `runtime/nexa-db/src/conn.rs:158` (unsafe_block) | justified | accepted | `sqlite3_open_v2` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:163` (unsafe_block) | justified | accepted | `sqlite3_close_v2` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:174` (unsafe_block) | justified | accepted | `sqlite3_busy_timeout` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:201` (unsafe_block) | justified | accepted | `sqlite3_changes` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:207` (unsafe_block) | justified | accepted | `sqlite3_last_insert_rowid` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:218` (unsafe_block) | justified | accepted | call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:232` (unsafe_block) | justified | accepted | `CStr` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:236` (unsafe_block) | justified | accepted | `sqlite3_free` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:341` (unsafe_block) | justified | accepted | `sqlite3_close_v2` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:374` (unsafe_block) | justified | accepted | call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:386` (unsafe_block) | justified | accepted | `sqlite3_finalize` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:404` (unsafe_block) | justified | accepted | `sqlite3_finalize` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:414` (unsafe_block) | justified | accepted | call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:424` (unsafe_block) | justified | accepted | call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:468` (unsafe_block) | justified | accepted | call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:517` (unsafe_block) | justified | accepted | `sqlite3_step` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:527` (unsafe_block) | justified | accepted | `sqlite3_clear_bindings` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:532` (unsafe_block) | justified | accepted | `sqlite3_reset` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:550` (unsafe_block) | justified | accepted | call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/conn.rs:589` (unsafe_block) | justified | accepted | `sqlite3_finalize` call; SQLite wrapper: handles owned by `Connection`/`Statement` (closed once in Drop), buffers copied out immediately, parameter indices validated. |
| `runtime/nexa-db/src/ffi.rs:24` (extern_c) | justified | accepted | extern declaration of a reviewed system C API; no Rust memory is passed across the boundary except owned buffers with explicit lengths. |
| `runtime/nexa-db/src/ffi.rs:24` (fn_ptr_type) | bounded | accepted | `Destructor` alias is the SQLite destructor-callback type; only `SQLITE_TRANSIENT` (see line 33) or a real `extern "C"` fn may be passed. |
| `runtime/nexa-db/src/ffi.rs:33` (unsafe_block) | bounded | accepted | `SQLITE_TRANSIENT` sentinel: `transmute::<isize, Option<unsafe extern "C" fn(..)>>(-1)` is SQLite's documented value for this argument and is only compared by SQLite, never called (the value is not a valid function pointer). |
| `runtime/nexa-db/src/ffi.rs:72` (extern_c) | justified | accepted | Mechanical SQLite 3 C-API declarations, linked from the system `libsqlite3.so.0` via `#[link(+verbatim)]`; signatures transcribed from the stable API. |
| `runtime/nexa-platform/src/signals.rs:30` (extern_c) | justified | accepted | extern declaration of a reviewed system C API; no Rust memory is passed across the boundary except owned buffers with explicit lengths. |
| `runtime/nexa-platform/src/signals.rs:39` (extern_c) | bounded | accepted | `extern "C" fn handle(signum: i32)` is installed as a signal handler: it performs only two atomic stores (async-signal-safe), and the signature must stay `extern "C" fn(i32)`. |
| `runtime/nexa-platform/src/signals.rs:51` (unsafe_block) | bounded | accepted | `signal(2)` registration: relies on POSIX `signal` semantics and on `handle` remaining async-signal-safe; Linux-only, not claimed portable. `sigaction` with explicit flags would be the hardening step if signals are ever used for anything but a cooperative flag. |
| `runtime/nexa-platform/src/signals.rs:82` (unsafe_block) | justified | accepted | `raise` call; POSIX call with primitives only (no memory transfer). |
| `runtime/nexa-platform/src/signals.rs:99` (unsafe_block) | justified | accepted | `kill` call; POSIX call with primitives only (no memory transfer). |
| `runtime/nexa-reactor/src/sys_linux.rs:56` (extern_c) | justified | accepted | Mechanical declarations of the Linux epoll/eventfd/fcntl uapi (epoll_create1/epoll_ctl/epoll_wait/eventfd/fcntl), transcribed from the man pages; `EpollEvent` is `#[repr(C, packed(4))]` matching the measured little-endian ABI (sizeof=12); no Rust memory crosses the boundary. |
| `runtime/nexa-reactor/src/sys_linux.rs:73` (unsafe_block) | justified | accepted | `OwnedFd::from_raw_fd` for a fresh fd returned by `epoll_create1`/`eventfd` in this crate; unique ownership, no other references exist; sole entry point wrapping raw creator returns. |
| `runtime/nexa-reactor/src/sys_linux.rs:81` (unsafe_block) | justified | accepted | `epoll_create1(EPOLL_CLOEXEC)` — no pointer arguments; returns fd >= 0 or -1; error mapped via `io::Error::last_os_error()` before any ownership is assumed. |
| `runtime/nexa-reactor/src/sys_linux.rs:88` (unsafe_block) | justified | accepted | `eventfd(0, EFD_CLOEXEC\|EFD_NONBLOCK)` — no pointer arguments; returns fd >= 0 or -1; error mapped via `io::Error::last_os_error()` before any ownership is assumed. |
| `runtime/nexa-reactor/src/sys_linux.rs:96` (unsafe_block) | bounded | accepted | `epoll_ctl(ADD)`: `event` points to a caller-owned `#[repr(C, packed(4))] EpollEvent` valid for the call duration; fds are live and owned by the caller at the call site; O_NONBLOCK is set beforehand by the safe layer. |
| `runtime/nexa-reactor/src/sys_linux.rs:106` (unsafe_block) | bounded | accepted | `epoll_ctl(MOD)`: same argument-validity contract as ADD; the interest token was already validated by the safe registry before this call. |
| `runtime/nexa-reactor/src/sys_linux.rs:117` (unsafe_block) | bounded | accepted | `epoll_ctl(DEL)`: Linux >= 2.6.9 ignores the `event` argument; NULL is passed and never dereferenced; fds are live at the call site (or already gone, in which case the kernel returns an error which the safe layer handles by freeing the slot regardless). |
| `runtime/nexa-reactor/src/sys_linux.rs:137` (unsafe_block) | bounded | accepted | `epoll_wait` writes at most `MAX_EVENTS` `EpollEvent` (12 bytes, packed(4)) into a stack buffer sized exactly for them; the kernel cannot write past the buffer; `n < 0` mapped to `io::Error`; `EINTR` retried by the safe layer. |
| `runtime/nexa-reactor/src/sys_linux.rs:149` (unsafe_block) | justified | accepted | `fcntl(F_GETFL)` with no variadic argument; fd is live at the call site; negative return mapped to `io::Error`. |
| `runtime/nexa-reactor/src/sys_linux.rs:156` (unsafe_block) | bounded | accepted | `fcntl(F_SETFL, flags \| O_NONBLOCK)`: variadic argument passed as c_int matching the kernel ABI for F_SETFL; fd is live at the call site; preserves existing flag bits. |
| `runtime/nexa-tls/src/lib.rs:244` (unsafe_impl) | bounded | accepted | auto-trait assertion; relies on the documented threading discipline of the wrapped C object (see crate module docs). |
| `runtime/nexa-tls/src/lib.rs:246` (unsafe_impl) | bounded | accepted | auto-trait assertion; relies on the documented threading discipline of the wrapped C object (see crate module docs). |
| `runtime/nexa-tls/src/lib.rs:251` (unsafe_block) | justified | accepted | `SSL_CTX_free` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:258` (unsafe_block) | justified | accepted | `ERR_get_error` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:263` (unsafe_block) | justified | accepted | `ERR_error_string_n` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:265` (unsafe_block) | justified | accepted | `CStr` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:278` (unsafe_block) | justified | accepted | call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:293` (unsafe_block) | justified | accepted | `SSL_CTX_set_options` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:306` (unsafe_block) | justified | accepted | call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:315` (unsafe_block) | justified | accepted | `TLS_server_method` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:317` (unsafe_block) | justified | accepted | `SSL_CTX_new` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:329` (unsafe_block) | justified | accepted | call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:356` (unsafe_block) | justified | accepted | `SSL_CTX_load_verify_locations` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:368` (unsafe_block) | justified | accepted | call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:383` (unsafe_block) | justified | accepted | `TLS_client_method` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:385` (unsafe_block) | justified | accepted | `SSL_CTX_new` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:404` (unsafe_block) | justified | accepted | `SSL_CTX_set_verify` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:408` (unsafe_block) | justified | accepted | call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:411` (unsafe_block) | justified | accepted | `SSL_CTX_set_default_verify_paths` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:425` (unsafe_block) | justified | accepted | call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:542` (unsafe_impl) | bounded | accepted | auto-trait assertion; relies on the documented threading discipline of the wrapped C object (see crate module docs). |
| `runtime/nexa-tls/src/lib.rs:548` (unsafe_block) | justified | accepted | `SSL_new` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:555` (unsafe_block) | justified | accepted | call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:564` (unsafe_block) | justified | accepted | `Self` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:565` (unsafe_block) | justified | accepted | `SSL_free` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:569` (unsafe_block) | justified | accepted | call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:606` (unsafe_block) | justified | accepted | `SSL_new` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:611` (unsafe_block) | justified | accepted | call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:623` (unsafe_block) | justified | accepted | `Self` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:624` (unsafe_block) | justified | accepted | `SSL_free` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:629` (unsafe_block) | justified | accepted | `SSL_set_fd` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:631` (unsafe_block) | justified | accepted | `Self` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:632` (unsafe_block) | justified | accepted | `SSL_free` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:638` (unsafe_block) | justified | accepted | `SSL_get_verify_result` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:640` (unsafe_block) | justified | accepted | `SSL_free` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:647` (unsafe_block) | justified | accepted | call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:678` (unsafe_fn) | justified | accepted | `unsafe fn error_for`: caller must pass a live `SSL` pointer; the function only reads OpenSSL error state and copies messages into an owned `String`. |
| `runtime/nexa-tls/src/lib.rs:680` (unsafe_block) | justified | accepted | `SSL_get_error` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:706` (unsafe_block) | justified | accepted | `ERR_get_error` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:711` (unsafe_block) | justified | accepted | `ERR_error_string_n` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:713` (unsafe_block) | justified | accepted | `CStr` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:731` (unsafe_block) | justified | accepted | `SSL_read` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:736` (unsafe_block) | justified | accepted | `SSL_get_error` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:760` (unsafe_block) | justified | accepted | `SSL_write` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:765` (unsafe_block) | justified | accepted | `SSL_get_error` call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/lib.rs:787` (unsafe_block) | justified | accepted | call; OpenSSL 3 wrapper: every pointer is non-null-checked and owned by `Ctx`/`TlsStream` (freed once in Drop); no pointer escapes the module. |
| `runtime/nexa-tls/src/sys.rs:80` (extern_c) | justified | accepted | extern declaration of a reviewed system C API; no Rust memory is passed across the boundary except owned buffers with explicit lengths. |
| `runtime/nexa-tls/src/sys.rs:99` (extern_c) | justified | accepted | extern declaration of a reviewed system C API; no Rust memory is passed across the boundary except owned buffers with explicit lengths. |
| `runtime/nexa-ui-android/src/lib.rs:444` (extern_c) | bounded | accepted | JNI entry point: the returned `*const c_char` is valid only until the next call on the same thread; a panic inside would abort the process (Rust's `extern "C"` panic rule), which is the intended fail-closed behaviour. |
| `runtime/nexa-ui-android/src/lib.rs:459` (extern_c) | bounded | accepted | JNI entry point: the returned `*const c_char` is valid only until the next call on the same thread; a panic inside would abort the process (Rust's `extern "C"` panic rule), which is the intended fail-closed behaviour. |
| `runtime/nexa-ui-android/src/lib.rs:477` (extern_c) | bounded | accepted | JNI entry point: the returned `*const c_char` is valid only until the next call on the same thread; a panic inside would abort the process (Rust's `extern "C"` panic rule), which is the intended fail-closed behaviour. |
| `runtime/nexa-ui-android/src/lib.rs:494` (extern_c) | bounded | accepted | JNI entry point: the returned `*const c_char` is valid only until the next call on the same thread; a panic inside would abort the process (Rust's `extern "C"` panic rule), which is the intended fail-closed behaviour. |
| `runtime/nexa-ui-android/src/lib.rs:509` (extern_c) | bounded | accepted | JNI entry point: the returned `*const c_char` is valid only until the next call on the same thread; a panic inside would abort the process (Rust's `extern "C"` panic rule), which is the intended fail-closed behaviour. |
| `runtime/nxr-web/src/ffi.rs:18` (extern_c) | bounded | accepted | nxr_web_set_scenario — FFI export (PD-41): #[unsafe(no_mangle)] pub extern "C" fn, safe body, no unsafe operations; host pulls bytes before the next export call; no retained pointers; consistent with nexa-ui-android precedent. Revisit: host contract changes (retained pointers / streaming with held references) ⇒ re-classify before merge. |
| `runtime/nxr-web/src/ffi.rs:27` (extern_c) | bounded | accepted | nxr_web_frame — FFI export (PD-41): #[unsafe(no_mangle)] pub extern "C" fn, safe body, no unsafe operations; rAF-floored host milliseconds; host pulls the artifact bytes before the next export call; no retained pointers; consistent with nexa-ui-android precedent. Revisit: host contract changes ⇒ re-classify before merge. |
| `runtime/nxr-web/src/ffi.rs:34` (extern_c) | bounded | accepted | nxr_web_artifact_len — FFI export (PD-41): #[unsafe(no_mangle)] pub extern "C" fn, safe body, no unsafe operations; returns a length, transfers no unsafe data; consistent with nexa-ui-android precedent. Revisit: host contract changes ⇒ re-classify before merge. |
| `runtime/nxr-web/src/ffi.rs:41` (extern_c) | bounded | accepted | nxr_web_artifact_ptr — FFI export (PD-41): #[unsafe(no_mangle)] pub extern "C" fn, safe body, no unsafe operations; returns an offset into the single exported memory consumed immediately by the host (bytes copied out before the next call); no retained pointers; consistent with nexa-ui-android precedent. Revisit: host contract changes ⇒ re-classify before merge. |
| `runtime/nxr-web/src/ffi.rs:48` (extern_c) | bounded | accepted | nxr_web_frame_sequence — FFI export (PD-41): #[unsafe(no_mangle)] pub extern "C" fn, safe body, no unsafe operations; returns a monotonically increasing frame counter; no memory transferred; consistent with nexa-ui-android precedent. Revisit: host contract changes ⇒ re-classify before merge. |
| `runtime/nxr-web/src/ffi.rs:55` (extern_c) | bounded | accepted | nxr_web_error_len — FFI export (PD-41): #[unsafe(no_mangle)] pub extern "C" fn, safe body, no unsafe operations; returns a length; consistent with nexa-ui-android precedent. Revisit: host contract changes ⇒ re-classify before merge. |
| `runtime/nxr-web/src/ffi.rs:62` (extern_c) | bounded | accepted | nxr_web_error_ptr — FFI export (PD-41): #[unsafe(no_mangle)] pub extern "C" fn, safe body, no unsafe operations; returns an offset into the single exported memory consumed immediately by the host (bytes copied out before the next call); no retained pointers; consistent with nexa-ui-android precedent. Revisit: host contract changes ⇒ re-classify before merge. |
| `runtime/nxr-web/src/ffi.rs:74` (extern_c) | bounded | accepted | nxr_web_event_reserve — FFI export (PD-44): #[unsafe(no_mangle)] pub extern "C" fn, safe body, no unsafe operations; returns the offset of the thread-local event-staging buffer (fixed 64 KiB, allocated once) or 0 when len is unusable; host writes the event JSON at the offset before the next export call; no pointer argument crosses; no retained pointers; consistent with nexa-ui-android + PD-40/PD-41 precedent. Revisit: host contract changes (retained pointers / streaming with held references) ⇒ re-classify before merge. |
| `runtime/nxr-web/src/ffi.rs:87` (extern_c) | bounded | accepted | nxr_web_dispatch_event — FFI export (PD-44): #[unsafe(no_mangle)] pub extern "C" fn, safe body, no unsafe operations; consumes the first len bytes of the thread-local staging buffer as event JSON (click\|text_edit\|submit\|focus\|key); no pointer argument crosses; Rust reads only its own staging buffer; dispatch_input enforces ADR-0051 write-then-dispatch (ValueNotWritten ⇒ outcome 4); stale-target discard ⇒ outcome 3; disabled ⇒ outcome 2; no retained pointers; consistent with nexa-ui-android + PD-40/PD-41 precedent. Revisit: host contract changes ⇒ re-classify before merge. |
