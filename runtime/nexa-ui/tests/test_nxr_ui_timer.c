/*
 * C ABI smoke for ADR-0055 (13C-pending-future-impl-1): the timer frame
 * runtime used by `nxr_async::sleep`-lowered await children.
 * Compiled and executed by `tests/timer_abi_smoke.rs` as one translation
 * unit with `nxr_core.c` and `nxr_ui.c`, under ASan + LSan.
 */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "nxr_ui.h"

static void nap_ms(long ms) {
    struct timespec ts;
    ts.tv_sec = ms / 1000;
    ts.tv_nsec = (ms % 1000) * 1000000L;
    nanosleep(&ts, NULL);
}

int main(void) {
    /* sleep(0): deadline reached immediately on first poll. */
    {
        void *frame = NULL, *out = NULL;
        nx_ui_timer_frame_create(0, &frame, &out);
        assert(frame != NULL);
        assert(out != NULL);
        assert(nx_ui_timer_poll(frame, false) == NX_UI_TASK_READY);
        nx_ui_timer_drop(frame);
        free(frame);
    }
    /* Poll quantized to the frame: long delay stays PENDING until the
     * deadline, then flips to READY; nothing fires early. */
    {
        void *frame = NULL, *out = NULL;
        nx_ui_timer_frame_create(150, &frame, &out);
        assert(nx_ui_timer_poll(frame, false) == NX_UI_TASK_PENDING);
        nap_ms(60);
        assert(nx_ui_timer_poll(frame, false) == NX_UI_TASK_PENDING);
        nap_ms(200);
        assert(nx_ui_timer_poll(frame, false) == NX_UI_TASK_READY);
        nx_ui_timer_drop(frame);
        free(frame);
    }
    /* A cancelled awaiting parent observes READY immediately. */
    {
        void *frame = NULL, *out = NULL;
        nx_ui_timer_frame_create(60000, &frame, &out);
        assert(nx_ui_timer_poll(frame, true) == NX_UI_TASK_READY);
        nx_ui_timer_drop(frame);
        free(frame);
    }
    /* Out slot is a valid unit payload address while the frame lives. */
    {
        void *frame = NULL, *out = NULL;
        nx_ui_timer_frame_create(0, &frame, &out);
        assert(nx_ui_timer_poll(frame, false) == NX_UI_TASK_READY);
        assert(*(uint64_t *)out == 0);
        nx_ui_timer_drop(frame);
        free(frame);
    }
    printf("UI_TIMER_OK\n");
    return 0;
}
