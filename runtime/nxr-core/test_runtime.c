#include "nxr_runtime.h"
#include <assert.h>
int main(void) {
    nx_runtime_config cfg = { .max_allocation = 4096, .diagnostics = true };
    assert(nx_runtime_init(&cfg) == 0);
    assert(nx_runtime_init(&cfg) == 0);
    assert(nx_runtime_resource_acquire() == 0);
    nx_runtime_snapshot s = nx_runtime_diagnostics();
    assert(s.state == NX_RUNTIME_READY && s.live_resources == 1 && s.peak_resources == 1);
    assert(nx_runtime_shutdown() == -1);
    assert(nx_runtime_diagnostics().state == NX_RUNTIME_READY);
    nx_runtime_resource_release();
    assert(nx_runtime_shutdown() == 0);
    assert(nx_runtime_diagnostics().state == NX_RUNTIME_STOPPED);
    assert(nx_runtime_resource_acquire() == -1);
}
