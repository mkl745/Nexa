/* mathkit — a real, separately compiled C library used by the Phase 07
 * interoperability examples. It implements exactly the ABI declared by
 * `mathkit.nidl` (see `generated/mk_mathkit.h`, which is generated from it).
 *
 * Build:
 *   cc -std=c11 -Wall -Wextra -Werror -fPIC -Igenerated -c mathkit.c -o mathkit.o
 *   ar rcs libmathkit.a mathkit.o
 *   cc -shared -o libmathkit.so mathkit.o
 */
#include "mk_mathkit.h"

#include <stdlib.h>
#include <string.h>

#define MK_MAX_NAME 31

struct mk_mathkit_Session {
    char name[MK_MAX_NAME + 1];
    uint32_t pumps;
    mk_mathkit_on_progress_fn watch;
    void *watch_user_data;
};

static mk_mathkit_status last_status = Status_ok;

mk_mathkit_status mk_add(int32_t a, int32_t b, int32_t *out) {
    if (out == NULL) {
        return Status_bad_input;
    }
    int32_t sum = 0;
    if (__builtin_add_overflow(a, b, &sum)) {
        return Status_overflow;
    }
    *out = sum;
    return Status_ok;
}

struct Point mk_scale(struct Point p, float factor) {
    struct Point scaled = {p.x * factor, p.y * factor};
    return scaled;
}

mk_mathkit_status mk_checksum(const uint8_t *data_ptr, size_t data_len, uint32_t *out) {
    if (out == NULL || (data_ptr == NULL && data_len != 0)) {
        return Status_bad_input;
    }
    if (data_len == 0) {
        return Status_bad_input;
    }
    uint32_t sum = 0;
    for (size_t i = 0; i < data_len; i++) {
        sum = sum * 131u + data_ptr[i];
    }
    *out = sum;
    return Status_ok;
}

struct mk_mathkit_Session *mk_session_open(const uint8_t *name_ptr, size_t name_len,
                                           int32_t *status) {
    if (status == NULL) {
        return NULL;
    }
    *status = Status_bad_input;
    if (name_ptr == NULL || name_len == 0 || name_len > MK_MAX_NAME) {
        return NULL;
    }
    struct mk_mathkit_Session *session = calloc(1, sizeof *session);
    if (session == NULL) {
        return NULL;
    }
    memcpy(session->name, name_ptr, name_len);
    session->name[name_len] = '\0';
    *status = Status_ok;
    return session;
}

mk_mathkit_status mk_session_close(struct mk_mathkit_Session *session) {
    if (session == NULL) {
        return Status_null_handle;
    }
    free(session);
    return Status_ok;
}

mk_mathkit_status mk_session_stats(const struct mk_mathkit_Session *session, uint64_t *calls,
                                   double *last) {
    if (session == NULL || calls == NULL || last == NULL) {
        return Status_null_handle;
    }
    *calls = session->pumps;
    *last = (double)(session->pumps == 0 ? 0 : session->pumps);
    return Status_ok;
}

mk_mathkit_status mk_session_watch(const struct mk_mathkit_Session *session,
                                   mk_mathkit_on_progress_fn on_progress,
                                   void *on_progress_user_data) {
    /* The handle is opaque and `borrow` on the NIDL side means "const pointer"
     * in C. Mutating the session behind a borrowed handle is exactly the case
     * NIDL documents as a *semantic difference*: the ownership qualifier
     * constrains the caller, not the library. */
    struct mk_mathkit_Session *s = (struct mk_mathkit_Session *)(void *)session;
    if (s == NULL) {
        return Status_null_handle;
    }
    if (on_progress == NULL) {
        return Status_bad_input;
    }
    s->watch = on_progress;
    s->watch_user_data = on_progress_user_data;
    return Status_ok;
}

mk_mathkit_status mk_session_pump(const struct mk_mathkit_Session *session, uint32_t steps,
                                  uint32_t *out) {
    struct mk_mathkit_Session *s = (struct mk_mathkit_Session *)(void *)session;
    if (s == NULL) {
        return Status_null_handle;
    }
    if (out == NULL || steps == 0) {
        return Status_bad_input;
    }
    for (uint32_t i = 1; i <= steps; i++) {
        if (s->watch != NULL) {
            s->watch(i, steps, s->watch_user_data);
        }
    }
    s->pumps += steps;
    *out = steps;
    last_status = Status_ok;
    return last_status;
}
