/* Hosted lifecycle support for nxr-core. Does not add constructors or implicit startup. */
#ifndef NXR_RUNTIME_H
#define NXR_RUNTIME_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

typedef enum { NX_RUNTIME_COLD=0, NX_RUNTIME_READY=1, NX_RUNTIME_STOPPING=2, NX_RUNTIME_STOPPED=3 } nx_runtime_state;
typedef struct { size_t max_allocation; bool diagnostics; } nx_runtime_config;
typedef struct { nx_runtime_state state; size_t live_resources; size_t peak_resources; size_t max_allocation; } nx_runtime_snapshot;
/* Explicit process-level initialization. Repeated init while ready is idempotent. */
int nx_runtime_init(const nx_runtime_config *config);
/* Resource adapters call acquire/release exactly once for each owned resource. */
int nx_runtime_resource_acquire(void);
void nx_runtime_resource_release(void);
/* Refuses shutdown while resources remain. No implicit process termination. */
int nx_runtime_shutdown(void);
nx_runtime_snapshot nx_runtime_diagnostics(void);
#ifdef __cplusplus
}
#endif
#endif
