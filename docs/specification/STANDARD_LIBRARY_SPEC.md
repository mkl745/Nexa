# Nexa Standard Library Initial Specification

**Status:** API contract only; not a full implementation. Standard modules are versioned independently under `nxr-*`; profiles link only declared modules. All fallible I/O returns `Result`; absence uses `Option`; no API panics except documented precondition violations. No custom TLS/crypto primitives are permitted.

## 1. Core release subset

### `core`
Always available and allocation-free subset: `Bool`, integer/float/Char/unit, `Option<T>`, `Result<T,E>`, `Copy`, `Clone`, `Drop`, `Send`, `Sync`, `Sized`, `From`, `Into`, `Eq`, `Ord`, `Hash`, `Debug`, `Display`; `assert`, `assert_eq` in test/dev; `panic`; `mem::size_of<T>()`, `mem::replace(mut place, value)`, `mem::swap`. Contracts: assertions abort on failure; `replace` moves old value out and initializes place atomically w.r.t. ownership; no allocator dependence.

### `numeric`
Checked conversions via `TryFrom`; wrapping/saturating arithmetic methods with explicit names; `abs`, `min`, `max`, `clamp`; `F32/F64` elementary functions (`sqrt`, `sin`, `cos`, `floor`, `ceil`, `round`, `is_nan`, `is_finite`) mapped to target libm/IEEE with documented accuracy tolerances. Integer default operations checked. No implicit BigInt.

### `string`
`String::new`, `String::from(str)`, `push_str`, `as_str`, `len_bytes`, `is_empty`; `str::bytes`, `chars`, `contains`, `starts_with`, `split`; `format` only where allocation enabled. `len` counts UTF-8 bytes unless explicitly `len_chars`; no character indexing. UTF-8 validity invariant maintained by safe API.

### `collections`
`Vec<T>::new`, `with_capacity`, `push`, `pop -> Option<T>`, `len`, `get -> Option<borrow T>`, `get_mut -> Option<mut T>`, `remove`, `iter`, `iter_mut`; `HashMap<K,V>` and `HashSet<T>` behind `alloc` profile, requiring Eq+Hash; iteration order unspecified unless `BTreeMap`. Bound allocations and fallible reserve APIs return `Result<_, AllocError>`. `split_at_mut` is audited and returns two scoped disjoint views.

### `iteration`
Associated types are not used. The iteration contracts are `trait Iterator<T> { fn next(mut self) -> Option<T>; }` and `trait IntoIterator<T> { fn into_iter(take self) -> Iter<T>; }`, where `Iter<T>` is an opaque library iterator handle implementing `Iterator<T>`. `for` lowers to one `into_iter` call followed by repeated `next` calls until `None`; the loop consumes the iterator and drops it on every exit. `Range<T>` is supported for integer types and is half-open; inclusive ranges are valid only when computing the end does not overflow.

### `math`
`PI`, `TAU`, `E` constants; `sqrt`, trig, `hypot`, `powf`, `log`, `exp`. Domain-invalid results use IEEE NaN/infinity where IEEE defines; integer domain failures return Result. Accuracy and availability recorded per target; deterministic test tolerances, no bit-identical transcendental promise across targets.

### `time`
`Duration`, `Instant`, `SystemTime`; monotonic `Instant::now` for durations; wall-clock `SystemTime::now` can fail and return `Result`; arithmetic checked. Core profile may omit clock. Async timer is `nxr-async::sleep(duration)` future and cancellation-safe.

### `error`
`Error` trait with `message`/`source` contract but no dynamic reflection; concrete error enums. `From<E,F>` conversions explicit. `Result`/`Option`; diagnostic integration does not change runtime errors.

### `serialization`
Phase 1 subset: derive-generated `JsonCodec` for structs/enums with explicit field visibility policy, strict UTF-8, duplicate object-key rejection, max nesting depth 64, bounded input/output, deterministic struct field order. Decode returns `Result<T, JsonError>`; unknown fields default reject unless `#[serde(unknown = "ignore")]`-equivalent supported attribute is explicitly declared. No polymorphic dynamic object deserialization, no unsafe arbitrary constructors. JSON only first; CBOR/MessagePack/Protobuf later.

### `console`
Hosted/dev profiles provide `print<T: Display>(borrow value: T) -> Result<(), IoError>` and `write(borrow text: str) -> Result<(), IoError>`. Output is UTF-8 to standard output; write failures are returned, never silently discarded. No console API is available in bare-metal/core-only profiles. These are ordinary library calls (not language intrinsics); examples import them explicitly or use a test harness that supplies the same contract.

### `filesystem`
`Path`, `File`, `read`, `write`, `open`, `metadata`, `create_dir`, `remove`; all APIs take explicit path and return `Result`; no ambient permission sandbox assumed for native hosted profile, while Wasm/plugin capabilities enforced by runtime. File owns OS handle and closes on drop; explicit `close(mut self) -> Result<(), IoError>` reports close failure. Symlink-follow behavior documented per method. Async operations in async profile; sync APIs clearly sync/blocking.

### `networking`
`SocketAddr`, TCP/UDP, `TcpListener::bind`, `accept`, `TcpStream::connect`, `read`, `write`, DNS lookup. Native server profile only initially. All network operations return Result; address/permission errors are explicit. TLS is delegated to reviewed rustls/BoringSSL/OpenSSL adapter with pinned/version-audited dependencies; no custom crypto/TLS. HTTP framework is separate `nxr-server`.

### `concurrency`
Async profile: `Future<T> { fn poll(mut self, cx: mut Context) -> Poll<T>; }`, `Poll<T> = Pending | Ready(T)`, `TaskScope`, `Task<T>`, `CancellationToken`, bounded MPSC `channel<T>(capacity)`, async mutex, blocking pool and executor entry `block_on(take future) -> Result<T, RunError>`. `TaskScope::spawn(take future) -> Task<T>` is callable only on a live scope; awaiting a task returns `Result<T, JoinError>`. Scope cancellation and join follow CONCURRENCY_MODEL; no detached spawn. `Mutex` poisoning is absent due abort panic policy; lock APIs reflect cancellation/deadline. `Atomic*` wrappers exist only for target-supported atomic widths and documented memory orderings.

### `testing`
`#[test]` functions return `()` or `Result<(), E>`; runner reports pass/fail/panic, deterministic per-test process/worker isolation where supported. `assert`, `assert_eq`, `expect_snapshot` dev-only. Test fixtures inject Clock/Random/Fs/HttpClient interfaces. No test-only behavior in release builds except compile-time cfg.

### `crypto`
Interface module only. Hashing (SHA-256/SHA-512/BLAKE3 where approved), HMAC, constant-time compare, secure random, AEAD and signature APIs route to reviewed, maintained implementations selected by target. Key material uses zeroize-on-drop owned type where platform can guarantee; compiler makes no guarantee for copies/register spills. No custom algorithms; no insecure defaults; algorithm agility and deprecation notices required. Crypto availability requires profile target audit and dependency/license review.

### `platform`
`target`, environment, process, signals, permissions/capabilities, UI dispatcher/thread-affinity APIs. APIs are target-gated and explicit. No implicit environment lookup in const/build. Platform handles are RAII and may be `!Send`/`!Sync`.

## 2. Profiles and first release

`core`: language primitives, core traits, no allocator promise. `async`: core + executor/tasks/time/channels. `server`: async + networking/filesystem/crypto adapters. `mobile`: core + Android/iOS bridge interfaces and UI-thread dispatcher; platform-dependent capabilities. `dev`: testing/diagnostics/preview. Each module is linked only when referenced and allowed by profile. MVP 1 implementation target: core subset (Option/Result, assertions, minimal String/Vec as needed), native sync CLI and tests. Phase 8+ adds async and network. Phase 9 adds mobile. Phase 11 adds stable resolver and serialization expansion.

## 3. API compatibility rules

Public APIs follow SemVer/edition strategy in `COMPATIBILITY_STRATEGY.md`; unstable APIs require `#[unstable(feature = "...")]` and explicit opt-in. Error enum additions can break exhaustive matches and thus require major version or non-exhaustive attribute (not in v0.1). Runtime profile availability is compile-time. API docs must state allocation, blocking, panic, cancellation, thread-affinity, ownership and platform support.
