/* Node.js (N-API) addon for libmathkit.
 *
 * This file is the *only* place where JavaScript meets native code. The
 * TypeScript declarations (`mk_mathkit.d.ts`) describe this addon's surface;
 * they do not describe the C library directly. Mapping rules exercised here:
 *
 *   number      <-> int32_t / double
 *   Buffer      <-> (const uint8_t *, size_t)
 *   object      <-> repr(C) struct (field-by-field, never by memory layout)
 *   napi_value  <-> opaque Session handle (external, with a finalizer)
 *   status code -> Error with `code` and `status` properties
 *
 * Build: cc -shared -fPIC -I"$NODE_INCLUDE" -I../generated -o mathkit.node addon.c \
 *          -L. -lmathkit
 */
#include <node_api.h>

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "mk_mathkit.h"

#define NAPI_CALL(env, call)                                                 \
    do {                                                                     \
        napi_status status_ = (call);                                        \
        if (status_ != napi_ok) {                                            \
            const napi_extended_error_info *info_;                           \
            napi_get_last_error_info((env), &info_);                         \
            napi_throw_error((env), NULL,                                    \
                             info_ && info_->error_message                  \
                                 ? info_->error_message                      \
                                 : "N-API call failed");                     \
            return NULL;                                                     \
        }                                                                    \
    } while (0)

static const char *status_name(mk_mathkit_status status) {
    switch (status) {
    case Status_ok:
        return "ok";
    case Status_bad_input:
        return "bad_input";
    case Status_overflow:
        return "overflow";
    case Status_null_handle:
        return "null_handle";
    }
    return "unknown";
}

static napi_value throw_status(napi_env env, const char *what,
                               mk_mathkit_status status) {
    napi_value message, error, code;
    char buffer[128];
    snprintf(buffer, sizeof buffer, "%s failed: %s (%d)", what,
             status_name(status), (int)status);
    napi_create_string_utf8(env, buffer, NAPI_AUTO_LENGTH, &message);
    napi_create_error(env, NULL, message, &error);
    napi_create_string_utf8(env, status_name(status), NAPI_AUTO_LENGTH, &code);
    napi_set_named_property(env, error, "code", code);
    napi_value status_value;
    napi_create_int32(env, (int32_t)status, &status_value);
    napi_set_named_property(env, error, "status", status_value);
    napi_throw(env, error);
    return NULL;
}

static napi_value js_add(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value argv[2];
    NAPI_CALL(env, napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
    if (argc != 2) {
        napi_throw_type_error(env, NULL, "add(a, b) takes two numbers");
        return NULL;
    }
    int32_t a = 0, b = 0;
    NAPI_CALL(env, napi_get_value_int32(env, argv[0], &a));
    NAPI_CALL(env, napi_get_value_int32(env, argv[1], &b));
    int32_t out = 0;
    mk_mathkit_status status = mk_add(a, b, &out);
    if (status != Status_ok) {
        return throw_status(env, "mk_add", status);
    }
    napi_value result;
    NAPI_CALL(env, napi_create_int32(env, out, &result));
    return result;
}

static napi_value js_scale(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value argv[2];
    NAPI_CALL(env, napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
    if (argc != 2) {
        napi_throw_type_error(env, NULL, "scale(point, factor)");
        return NULL;
    }
    napi_value xv, yv;
    NAPI_CALL(env, napi_get_named_property(env, argv[0], "x", &xv));
    NAPI_CALL(env, napi_get_named_property(env, argv[0], "y", &yv));
    double x = 0, y = 0, factor = 1;
    NAPI_CALL(env, napi_get_value_double(env, xv, &x));
    NAPI_CALL(env, napi_get_value_double(env, yv, &y));
    NAPI_CALL(env, napi_get_value_double(env, argv[1], &factor));
    struct Point scaled = mk_scale((struct Point){(float)x, (float)y}, (float)factor);
    napi_value result, rx, ry;
    NAPI_CALL(env, napi_create_object(env, &result));
    NAPI_CALL(env, napi_create_double(env, (double)scaled.x, &rx));
    NAPI_CALL(env, napi_create_double(env, (double)scaled.y, &ry));
    NAPI_CALL(env, napi_set_named_property(env, result, "x", rx));
    NAPI_CALL(env, napi_set_named_property(env, result, "y", ry));
    return result;
}

static napi_value js_checksum(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value argv[1];
    NAPI_CALL(env, napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
    void *data = NULL;
    size_t len = 0;
    if (argc != 1 ||
        napi_get_buffer_info(env, argv[0], &data, &len) != napi_ok) {
        napi_throw_type_error(env, NULL, "checksum(buffer)");
        return NULL;
    }
    uint32_t out = 0;
    mk_mathkit_status status =
        mk_checksum((const uint8_t *)data, len, &out);
    if (status != Status_ok) {
        return throw_status(env, "mk_checksum", status);
    }
    napi_value result;
    NAPI_CALL(env, napi_create_uint32(env, out, &result));
    return result;
}

typedef struct {
    struct mk_mathkit_Session *handle;
    int closed;
} session_t;

static void session_finalize(napi_env env, void *data, void *hint) {
    (void)env;
    (void)hint;
    session_t *s = data;
    if (s != NULL) {
        if (!s->closed && s->handle != NULL) {
            mk_session_close(s->handle);
            s->closed = 1;
        }
        free(s);
    }
}

static napi_value js_session_open(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value argv[1];
    NAPI_CALL(env, napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
    size_t len = 0;
    if (argc != 1 ||
        napi_get_value_string_utf8(env, argv[0], NULL, 0, &len) != napi_ok) {
        napi_throw_type_error(env, NULL, "sessionOpen(name)");
        return NULL;
    }
    char *name = calloc(len + 1, 1);
    if (name == NULL) {
        napi_throw_error(env, NULL, "out of memory");
        return NULL;
    }
    NAPI_CALL(env, napi_get_value_string_utf8(env, argv[0], name, len + 1, &len));
    int32_t status_code = 0;
    struct mk_mathkit_Session *handle =
        mk_session_open((const uint8_t *)name, len, &status_code);
    free(name);
    if (status_code != Status_ok || handle == NULL) {
        return throw_status(env, "mk_session_open", (mk_mathkit_status)status_code);
    }
    session_t *s = calloc(1, sizeof *s);
    if (s == NULL) {
        mk_session_close(handle);
        napi_throw_error(env, NULL, "out of memory");
        return NULL;
    }
    s->handle = handle;
    napi_value external;
    NAPI_CALL(env, napi_create_external(env, s, session_finalize, NULL, &external));
    return external;
}

static session_t *as_session(napi_env env, napi_value value) {
    void *data = NULL;
    if (napi_get_value_external(env, value, &data) != napi_ok || data == NULL) {
        napi_throw_type_error(env, NULL, "expected a session handle");
        return NULL;
    }
    return data;
}

static napi_value js_session_close(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value argv[1];
    NAPI_CALL(env, napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
    if (argc != 1) {
        napi_throw_type_error(env, NULL, "sessionClose(handle)");
        return NULL;
    }
    session_t *s = as_session(env, argv[0]);
    if (s == NULL) {
        return NULL;
    }
    if (s->closed) {
        napi_throw_error(env, NULL, "session already closed");
        return NULL;
    }
    mk_mathkit_status status = mk_session_close(s->handle);
    if (status != Status_ok) {
        return throw_status(env, "mk_session_close", status);
    }
    s->closed = 1;
    s->handle = NULL;
    return NULL;
}

static napi_value js_session_stats(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value argv[1];
    NAPI_CALL(env, napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
    if (argc != 1) {
        napi_throw_type_error(env, NULL, "sessionStats(handle)");
        return NULL;
    }
    session_t *s = as_session(env, argv[0]);
    if (s == NULL) {
        return NULL;
    }
    if (s->closed) {
        napi_throw_error(env, NULL, "session already closed");
        return NULL;
    }
    uint64_t calls = 0;
    double last = 0;
    mk_mathkit_status status = mk_session_stats(s->handle, &calls, &last);
    if (status != Status_ok) {
        return throw_status(env, "mk_session_stats", status);
    }
    napi_value result, rc, rl;
    NAPI_CALL(env, napi_create_object(env, &result));
    NAPI_CALL(env, napi_create_double(env, (double)calls, &rc));
    NAPI_CALL(env, napi_create_double(env, last, &rl));
    NAPI_CALL(env, napi_set_named_property(env, result, "calls", rc));
    NAPI_CALL(env, napi_set_named_property(env, result, "last", rl));
    return result;
}

NAPI_MODULE_INIT() {
    napi_value fn;
    napi_create_function(env, "add", NAPI_AUTO_LENGTH, js_add, NULL, &fn);
    napi_set_named_property(env, exports, "add", fn);
    napi_create_function(env, "scale", NAPI_AUTO_LENGTH, js_scale, NULL, &fn);
    napi_set_named_property(env, exports, "scale", fn);
    napi_create_function(env, "checksum", NAPI_AUTO_LENGTH, js_checksum, NULL, &fn);
    napi_set_named_property(env, exports, "checksum", fn);
    napi_create_function(env, "sessionOpen", NAPI_AUTO_LENGTH, js_session_open, NULL, &fn);
    napi_set_named_property(env, exports, "sessionOpen", fn);
    napi_create_function(env, "sessionClose", NAPI_AUTO_LENGTH, js_session_close, NULL, &fn);
    napi_set_named_property(env, exports, "sessionClose", fn);
    napi_create_function(env, "sessionStats", NAPI_AUTO_LENGTH, js_session_stats, NULL, &fn);
    napi_set_named_property(env, exports, "sessionStats", fn);
    return exports;
}
