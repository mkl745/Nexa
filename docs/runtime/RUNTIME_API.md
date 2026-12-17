# Runtime API (Phase 08 current surface)

Nexa's C backend currently emits direct calls to `nx_*` helpers declared in
`runtime/nxr-core/nxr_core.h`; these are mostly `static` header implementations,
not a separately linked runtime ABI. In particular, generated code uses checked
arithmetic (`nx_add_*`, `nx_div_*`), string helpers, allocators, printing, and
`nx_drop_*` functions. This contract is checked against `compiler/nexa-codegen-c`.

`nxr_runtime.h` adds explicit hosted lifecycle hooks. Call `nx_runtime_init`
from the host before creating runtime-owned services; resource adapters pair
`nx_runtime_resource_acquire`/`release`; shutdown rejects live resources rather
than silently leaking them. Initialization has no static constructor and does
not install process signal handlers. It is a small process singleton, not a
multi-runtime or restartable context. `max_allocation` and diagnostics are
reported/configured metadata today; the allocator is not yet enforcing the cap.

Compile/check the standalone lifecycle test:

```sh
cc -std=c11 -Wall -Wextra -Werror runtime/nxr-core/nxr_runtime.c \
  runtime/nxr-core/test_runtime.c -o /tmp/nxr-runtime-test
/tmp/nxr-runtime-test
```

## Current limits

There is no async executor, networking stack, server framework or database
adapter in the tree at this phase boundary. Compiler-emitted async state
machines are not present, so the runtime cannot execute them. See
`reports/PHASE_08_REPORT.md` for gaps and acceptance status.
