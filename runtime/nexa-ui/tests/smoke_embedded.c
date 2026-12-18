/*
 * Single-TU build of the UI runtime smoke test.
 *
 * Generated code embeds `nxr_core.c` and `nxr_ui.c` into one translation
 * unit (they rely on `NXR_API = static` internal linkage, which cannot
 * cross TUs), so this wrapper reproduces that exact shape for the C ABI
 * smoke test: core runtime, UI runtime, then the driver.
 */
#include "../nxr-core/nxr_core.c"
#include "../nxr_ui.c"
#include "test_nxr_ui.c"
