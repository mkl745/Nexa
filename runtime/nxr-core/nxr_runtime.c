#include "nxr_runtime.h"
#include <stdatomic.h>

static _Atomic int state = NX_RUNTIME_COLD;
static _Atomic size_t live_resources = 0;
static _Atomic size_t peak_resources = 0;
static _Atomic size_t max_allocation = 0;
static _Atomic bool diagnostics_enabled = false;

int nx_runtime_init(const nx_runtime_config *config) {
    int expected = NX_RUNTIME_COLD;
    if (atomic_load_explicit(&state, memory_order_acquire) == NX_RUNTIME_READY) return 0;
    if (!atomic_compare_exchange_strong_explicit(&state, &expected, NX_RUNTIME_READY,
            memory_order_acq_rel, memory_order_acquire)) return -1;
    atomic_store(&max_allocation, config ? config->max_allocation : 0);
    atomic_store(&diagnostics_enabled, config && config->diagnostics);
    return 0;
}

int nx_runtime_resource_acquire(void) {
    if (atomic_load_explicit(&state, memory_order_acquire) != NX_RUNTIME_READY) return -1;
    size_t now = atomic_fetch_add_explicit(&live_resources, 1, memory_order_acq_rel) + 1;
    size_t peak = atomic_load_explicit(&peak_resources, memory_order_relaxed);
    while (now > peak && !atomic_compare_exchange_weak_explicit(&peak_resources, &peak, now,
            memory_order_relaxed, memory_order_relaxed)) { }
    if (atomic_load_explicit(&state, memory_order_acquire) != NX_RUNTIME_READY) {
        nx_runtime_resource_release();
        return -1;
    }
    return 0;
}

void nx_runtime_resource_release(void) {
    size_t n = atomic_load_explicit(&live_resources, memory_order_relaxed);
    while (n != 0 && !atomic_compare_exchange_weak_explicit(&live_resources, &n, n - 1,
            memory_order_acq_rel, memory_order_relaxed)) { }
}

int nx_runtime_shutdown(void) {
    int expected = NX_RUNTIME_READY;
    if (!atomic_compare_exchange_strong_explicit(&state, &expected, NX_RUNTIME_STOPPING,
            memory_order_acq_rel, memory_order_acquire)) return expected == NX_RUNTIME_STOPPED ? 0 : -1;
    if (atomic_load_explicit(&live_resources, memory_order_acquire) != 0) {
        atomic_store_explicit(&state, NX_RUNTIME_READY, memory_order_release);
        return -1;
    }
    atomic_store_explicit(&state, NX_RUNTIME_STOPPED, memory_order_release);
    return 0;
}

nx_runtime_snapshot nx_runtime_diagnostics(void) {
    nx_runtime_snapshot s;
    s.state = (nx_runtime_state)atomic_load_explicit(&state, memory_order_acquire);
    s.live_resources = atomic_load_explicit(&live_resources, memory_order_relaxed);
    s.peak_resources = atomic_load_explicit(&peak_resources, memory_order_relaxed);
    s.max_allocation = atomic_load_explicit(&max_allocation, memory_order_relaxed);
    (void)atomic_load_explicit(&diagnostics_enabled, memory_order_relaxed);
    return s;
}
