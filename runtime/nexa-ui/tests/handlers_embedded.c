/*
 * Single-TU build of the erased-handler ABI test.
 *
 * Generated code embeds `nxr_core.c` and `nxr_ui.c` into one translation
 * unit (they rely on `NXR_API = static` internal linkage), so this wrapper
 * reproduces that exact shape: core runtime, UI runtime, then the driver.
 */
#include "../nxr-core/nxr_core.c"
#include "../nxr_ui.c"
#include "test_nxr_ui_handlers.c"
