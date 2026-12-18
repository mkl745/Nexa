# Nexa Phase 09 9B.1d-cleanup Report — Enum Double-Free Fix

## 1. Executive Summary

Step 0 reproduced the Core non-Copy enum double-free on the unmodified
baseline with a standalone program containing no UI or state operations. Root
cause analysis, fix, and regression tests are in progress. No state operation,
Copy guard, or conflicting state test has been touched.

## 2. Session Status

INCOMPLETE — Step 0 reproduction committed; Steps 1–4 pending.

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: passed before any repository edit.
- `cargo test --workspace --lib --tests`: **620 passed / 0 failed**, 57 test
  binaries, before any repository edit.
- Baseline verified (620/0): **yes**. The prescribed PyPI wheels were
  provisioned; `reports/PHASE_09_9B1D_REPORT.md` and
  `docs/ui/STATE_MODEL.md` are present.

## 4. Step 0 — Reproduction

- Nexa source (minimal repro), `/tmp/nexa-enum-cleanup/repro.nx`:

  ```nexa
  enum E {
      A(String),
      B(I32),
  }

  fn observe(e: E) -> Usize {
      match e {
          E::A(s) => s.len_bytes(),
          E::B(_) => 0,
      }
  }

  fn main() -> () {
      let e = E::A(String::from("hi"))
      let observed = observe(e)
  }
  ```

  The omitted parameter mode is a shared borrow. Thus `observe` receives
  `borrow E`; the match must inspect the payload by borrow, not consume it.

- Emitted C excerpts from `/tmp/nexa-enum-cleanup/repro.c` (each statement is
  verbatim; unrelated statements and lines are omitted):

  ```c
  struct nx_t_E_0 {
      uint32_t tag;
      union {
          struct { nx_string f0; } v0;
          struct { int32_t f0; } v1;
      } data;
  };

  static size_t nx_u_observe(const nx_t_E_0 *);

  static void nx_drop_9(nx_t_E_0 *p) {
      if (p == NULL) return;
      switch (p->tag) {
          case 0u:
              nx_drop_7(&p->data.v0.f0);
              break;
          default: break;
      }
  }

  ...
  _l2 = ((nx_t_E_0){ .tag = 0u, .data = { .v0 = { .f0 = _l1 } } });
  _l3 = _l2;
  _l5 = (&(_l3));
  const nx_t_E_0 * _a1 = _l5;
  _l6 = nx_u_observe(_a1);
  nx_drop_9(&(_l3));

  ...
  static size_t nx_u_observe(const nx_t_E_0 * _l1) {
      nx_string _l5 = {0};
      _l5 = ((*(_l2))).data.v0.f0;
      _l7 = (&(_l5));
      const nx_string * _a4 = _l7;
      _l8 = (_a4)->len;
      nx_drop_7(&(_l5));
  }
  ```

  The corresponding MIR is explicit:

  ```text
  let _1: &E;                         // e
  let _5: String; [copy=false, drop=true] // s
  _2 = copy _1;
  _4 = discriminant((*_2));
  _5 = move (*_2)@v0.0;
  _7 = &_5;
  _8 = rt::StringLenBytes(copy _7) -> bb5;
  bb5: {
      _3 = copy _8;
      drop(_5);
  }
  ```

- ASan output (full, from `ASAN_OPTIONS=detect_leaks=0 ...`; addresses are
  process-specific):

  ```text
  =================================================================
  ==20995==ERROR: AddressSanitizer: attempting double-free on 0x602000000010 in thread T0:
      #0 0x7fbf234b76a8 in __interceptor_free ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:52
      #1 0x55757d9502ff in nx_string_drop /tmp/nexa-enum-cleanup/repro.c:341
      #2 0x55757d958cf2 in nx_drop_7 /tmp/nexa-enum-cleanup/repro.c:1252
      #3 0x55757d958dcb in nx_drop_9 /tmp/nexa-enum-cleanup/repro.c:1258
      #4 0x55757d95908c in nx_u_main /tmp/nexa-enum-cleanup/repro.nx:13
      #5 0x55757d959670 in main /tmp/nexa-enum-cleanup/repro.nx:17
      #6 0x7fbf22a45249  (/lib/x86_64-linux-gnu/libc.so.6+0x27249)
      #7 0x7fbf22a45304 in __libc_start_main (/lib/x86_64-linux-gnu/libc.so.6+0x27304)
      #8 0x55757d948370 in _start (/tmp/nexa-enum-cleanup/repro+0xf370)

  0x602000000010 is located 0 bytes inside of 2-byte region [0x602000000010,0x602000000012)
  freed by thread T0 here:
      #0 0x7fbf234b76a8 in __interceptor_free ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:52
      #1 0x55757d9502ff in nx_string_drop /tmp/nexa-enum-cleanup/repro.c:341
      #2 0x55757d958cf2 in nx_drop_7 /tmp/nexa-enum-cleanup/repro.c:1252
      #3 0x55757d9595ca in nx_u_observe /tmp/nexa-enum-cleanup/repro.nx:18
      #4 0x55757d95906a in nx_u_main /tmp/nexa-enum-cleanup/repro.nx:17
      #5 0x55757d959670 in main /tmp/nexa-enum-cleanup/repro.nx:17
      #6 0x7fbf22a45249  (/lib/x86_64-linux-gnu/libc.so.6+0x27249)

  previously allocated by thread T0 here:
      #0 0x7fbf234b89cf in __interceptor_malloc ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:69
      #1 0x55757d94fe0f in nx_alloc /tmp/nexa-enum-cleanup/repro.c:301
      #2 0x55757d950113 in nx_string_from_str /tmp/nexa-enum-cleanup/repro.c:333
      #3 0x55757d958ff2 in nx_u_main /tmp/nexa-enum-cleanup/repro.nx:15
      #4 0x55757d959670 in main /tmp/nexa-enum-cleanup/repro.nx:17
      #5 0x7fbf22a45249  (/lib/x86_64-linux-gnu/libc.so.6+0x27249)

  SUMMARY: AddressSanitizer: double-free ../../../../src/libsanitizer/asan/asan_malloc_linux.cpp:52 in __interceptor_free
  ==20995==ABORTING
  ```

- Command used:

  ```bash
  ./target/debug/nexa build /tmp/nexa-enum-cleanup/repro.nx \
    --emit c -o /tmp/nexa-enum-cleanup/repro.c
  cc -std=c11 -Wall -Wextra -Werror \
    -Wno-unused-function -Wno-unused-label -Wno-unused-but-set-variable \
    -Wno-unused-variable -Wno-unused-parameter -fno-fast-math \
    -fsanitize=address,undefined -g /tmp/nexa-enum-cleanup/repro.c \
    -o /tmp/nexa-enum-cleanup/repro -lm
  ASAN_OPTIONS=detect_leaks=0 /tmp/nexa-enum-cleanup/repro
  ```

- Reproduced on baseline: **yes**, exit status 1 with ASan double-free.
- Any deviation from 9B.1d report: the prior reproduction used a component and
  helper; this uses a standalone Core `main`, with no UI import or state. The
  failing mechanism and ASan trace are the same. The emitted signature confirms
  that the prior helper's omitted parameter mode was `borrow`, not `take`.

## 5. Step 1 — Root Cause

Pending detailed ownership-path analysis and fix selection.

## 6. Step 2 — Fix

Pending. No fix has been applied.

## 7. Step 3 — Tests

Pending. Baseline remains 620/0; no repository tests added yet.

## 8. Spec Corrections Made

None.

## 9. Commits Created

- Step 0 reproduction report: this commit (hash recorded in the final report).

## 10. What Was NOT Done

Root-cause fix, lifecycle regression tests, and final verification are pending.
No 9B.1d state work was performed.

## 11. Remaining Open Items for 9B.1d

Pending this Core cleanup. The three conflicting state tests remain untouched.

## 12. Next Session Handoff (9B.1d)

Pending successful Core fix and ASan-clean lifecycle coverage.

## 13. Final Honest Assessment

The baseline failure is reliably reproduced and preserved above. No success is
claimed until the ownership-preserving fix and lifecycle tests pass.
