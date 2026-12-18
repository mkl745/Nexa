# Phase 09 9B.1d-probe — Option/Result non-Copy soundness

## Scope and method

Probe-only follow-up to `PHASE_09_9B1D_WORKAROUND_REPORT.md`, based at
`3437d6e`. No compiler, runtime, test, or state source was modified, and 9B.1d
was not started. The requested `Result<String, i32>` is spelled
`Result<String, I32>` in Nexa source.

All standalone sources and complete logs are in
`/tmp/nexa-option-result-probe/`. Each program creates an owned value in
`main` and lets it drop at scope end. The requested paths were separate
programs so an early double-free could not hide later paths. The default
parameter mode is a shared borrow, matching the cleanup repro.

For every source, the build and C compilation steps were:

```bash
./target/debug/nexa build /tmp/nexa-option-result-probe/PROBE.nx \
  --emit c -o /tmp/nexa-option-result-probe/PROBE.c
cc -std=c11 -Wall -Wextra -Werror \
  -Wno-unused-function -Wno-unused-label -Wno-unused-but-set-variable \
  -Wno-unused-variable -Wno-unused-parameter -fno-fast-math \
  -fsanitize=address,undefined -g /tmp/nexa-option-result-probe/PROBE.c \
  -o /tmp/nexa-option-result-probe/PROBE -lm
ASAN_OPTIONS=detect_leaks=0 /tmp/nexa-option-result-probe/PROBE
```

This is the cleanup §4 ASan/UBSan method. I also ran every binary with
`ASAN_OPTIONS=detect_leaks=1:halt_on_error=1` to detect leaks. All listed
standalone probes had `build=0` and `cc=0`; thus the results below are runtime
results, not frontend rejections.

Representative borrowed-consumption sources (the other path variants are
listed below):

```nexa
// option_borrow_consume.nx
fn consume(take s: String) -> Usize { s.len_bytes() }
fn observe(e: Option<String>) -> Usize {
    match e { Some(s) => consume(s), None => 0 }
}
fn main() -> () {
    let e: Option<String> = Some(String::from("hi"))
    let n = observe(e)
}
```

```nexa
// result_borrow_consume.nx
fn consume(take s: String) -> Usize { s.len_bytes() }
fn observe(e: Result<String, I32>) -> Usize {
    match e { Ok(s) => consume(s), Err(_) => 0 }
}
fn main() -> () {
    let e: Result<String, I32> = Ok(String::from("hi"))
    let n = observe(e)
}
```

The other programs use the same creation/drop shape with these match bodies:

| Path | Option body | Result body |
| --- | --- | --- |
| Borrowed observation | `Some(s) => s.len_bytes(), None => 0` | `Ok(s) => s.len_bytes(), Err(_) => 0` |
| Owned return | `Some(s) => s`, with `None` returning a fallback String | `Ok(s) => s`, with `Err(_)` returning a fallback String |
| Struct storage | `Some(s) => Holder { value: s }`, with a fallback `None` arm | `Ok(s) => Holder { value: s }`, with a fallback `Err(_)` arm |
| Owned wildcard (additional leak probe) | `take e`; `Some(_) => (), None => ()` | `take e`; `Ok(_) => (), Err(_) => ()` |

`Holder` is `struct Holder { value: String }`. The owned-return and
struct-storage functions retain the default shared-borrow parameter, as in
`borrow_return_owned` and `borrow_struct` in the cleanup report.

## Standalone ASan results

| Type | Create/drop control | Borrowed observation | Borrowed `take String` consumption | Owned return | Struct storage | Owned wildcard, leak checking enabled |
| --- | --- | --- | --- | --- | --- | --- |
| `Option<String>` | **Clean**: exit 0, empty ASan/LSan log | **Double-free**: exit 1 | **Double-free**: exit 1 | **Double-free**: exit 1 | **Double-free**: exit 1 | **Leak**: exit 1, 2 bytes in 1 allocation |
| `Result<String, I32>` | **Clean**: exit 0, empty ASan/LSan log | **Double-free**: exit 1 | **Double-free**: exit 1 | **Double-free**: exit 1 | **Double-free**: exit 1 | **Leak**: exit 1, 2 bytes in 1 allocation |

Thus both types trigger all three requested buggy paths—borrowed payload
consumption, owned return, and struct storage—and also the borrowed
observation path. The additional wildcard probes trigger the cleanup report's
leak class. With `detect_leaks=0`, the wildcard binaries exit 0 and produce no
ASan output; the leak is observed only with leak detection enabled, as
expected. The create/drop controls are clean with leak detection enabled.

Representative evidence (addresses and process IDs vary by run):

```text
# option_borrow_observe.run.log
ERROR: AddressSanitizer: attempting double-free ...
    #1 ... in nx_string_drop .../option_borrow_observe.c:341
    #2 ... in nx_drop_7 .../option_borrow_observe.c:1252
    #3 ... in nx_drop_8 .../option_borrow_observe.c:1258
SUMMARY: AddressSanitizer: double-free ... in __interceptor_free

# result_borrow_observe.run.log
ERROR: AddressSanitizer: attempting double-free ...
    #1 ... in nx_string_drop .../result_borrow_observe.c:341
    #2 ... in nx_drop_7 .../result_borrow_observe.c:1252
    #3 ... in nx_drop_9 .../result_borrow_observe.c:1258
SUMMARY: AddressSanitizer: double-free ... in __interceptor_free

# option_owned_wildcard.run.log and result_owned_wildcard.run.log
ERROR: LeakSanitizer: detected memory leaks
SUMMARY: AddressSanitizer: 2 byte(s) leaked in 1 allocation(s).
```

The clean controls have zero-byte `option_create_drop.run.log` and
`result_create_drop.run.log` with exit status 0 under
`detect_leaks=1:halt_on_error=1`; this is direct no-error evidence, not an
inference from a successful compile. Full per-path logs are named
`PROBE.run-detect0.log` (cleanup §4 setting) and `PROBE.run.log` (leak checking).

## `State::replace` end-to-end attempts

Temporary server-profile packages were created at
`/tmp/nexa-option-result-probe/state_option/` and `state_result/`. Each
component initializes its slot with an allocated String and calls `replace`
with another allocated String:

- `state value: Option<String> = Some(String::from("a"))` followed by
  `value.replace(Some(String::from("b")))`.
- `state value: Result<String, I32> = Ok(String::from("a"))` followed by
  `value.replace(Ok(String::from("b")))`.

| Probe | Sema check | C emission / build / run | ASan result |
| --- | --- | --- | --- |
| `State<Option<String>>::replace` | Passed | All stopped at **E0920**, line 6 column 31: `State::replace is only supported for Copy payloads (non-Copy payloads are deferred to 9B.1c)` | **Not reached; no binary or ASan run** |
| `State<Result<String, I32>>::replace` | Passed | All stopped at **E0920**, line 6 column 36 with the same message | **Not reached; no binary or ASan run** |

These were build/run attempts, not completed component executions: emission
failed before a C harness could be produced, and the package `main` functions
were build drivers rather than component invocations. The provisional `ui::run`
host path is not an available alternative in the current implementation.

The MIR dumps (`state_option.mir` and `state_result.mir`) contain
`UiStateReplace` and classify the payload locals as `copy=false, drop=true`.
No `state_option.c` or `state_result.c` was produced. Therefore these attempts
do **not** show that state replace is clean, and they do not measure a
state-specific double-free; the existing Copy guard prevents the experiment.
No guard was relaxed because this session prohibited code modification.

## Conclusion and implication for 9B.1d

**`Option<String>` and `Result<String, I32>` are buggy, not sound.** They share
the user-defined enum Core defect: borrowed payload observation/consumption,
owned return, and struct storage double-free, and owned wildcard matching
leaks. The previous workaround's builtin exclusion is consequently a
**confirmed soundness gap**, not a safe exemption.

Do not add `State<Option<String>>` or `State<Result<String, I32>>` to the
enabled 9B.1d `replace`/`with` runtime test list as supported cases. Their
current replace attempts are compile-time E0920 rejection probes only. After
the proper Core fix and an explicitly approved non-Copy state implementation,
add ASan/LSan coverage for creation/drop, borrowed observation and consumption,
owned return, struct storage, wildcard/remainder cleanup, and state
`replace`/`with`; until then, retain the existing E0920 expectations and keep
these types out of the passing runtime matrix.
