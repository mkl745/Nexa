/*
 * Nexa Runtime Core (nxr-core v0.1) implementation — ADR-0006
 */
#ifndef NXR_CORE_EMBEDDED
#include "nxr_core.h"
#endif

NXR_API NX_NORETURN void nx_panic(const char *msg, size_t len, const char *file, uint32_t line) {
    if (file != NULL && file[0] != '\0') {
        (void)fprintf(stderr, "nexa panic at %s:%" PRIu32 ": ", file, line);
    } else {
        (void)fprintf(stderr, "nexa panic: ");
    }
    if (msg != NULL && len > 0) {
        (void)fwrite(msg, 1, len, stderr);
    }
    (void)fputc('\n', stderr);
    (void)fflush(stderr);
    abort();
}

NXR_API NX_NORETURN void nx_panic_cstr(const char *msg, const char *file, uint32_t line) {
    nx_panic(msg, msg != NULL ? strlen(msg) : 0, file, line);
}

NXR_API void *nx_alloc(size_t size) {
    if (size == 0) {
        return NULL;
    }
    void *p = malloc(size);
    if (p == NULL) {
        nx_panic_cstr("out of memory", "<runtime>", 0);
    }
    return p;
}

NXR_API void *nx_realloc(void *ptr, size_t new_size) {
    if (new_size == 0) {
        free(ptr);
        return NULL;
    }
    void *p = realloc(ptr, new_size);
    if (p == NULL) {
        nx_panic_cstr("out of memory", "<runtime>", 0);
    }
    return p;
}

NXR_API void nx_free(void *ptr) {
    free(ptr);
}

NXR_API nx_string nx_string_new(void) {
    nx_string s = { NULL, 0, 0 };
    return s;
}

NXR_API nx_string nx_string_from_str(nx_str s) {
    if (s.len == 0) {
        return nx_string_new();
    }
    uint8_t *buf = (uint8_t *)nx_alloc(s.len);
    memcpy(buf, s.ptr, s.len);
    nx_string out = { buf, s.len, s.len };
    return out;
}

NXR_API void nx_string_drop(nx_string *s) {
    if (s != NULL && s->ptr != NULL) {
        free(s->ptr);
        s->ptr = NULL;
        s->len = 0;
        s->cap = 0;
    }
}

NXR_API nx_str nx_string_as_str(const nx_string *s) {
    nx_str out = { s->ptr, s->len };
    return out;
}

NXR_API void nx_string_push_str(nx_string *s, nx_str add) {
    if (add.len == 0) {
        return;
    }
    if (add.len > SIZE_MAX - s->len) {
        nx_panic_cstr("string capacity overflow", "<runtime>", 0);
    }
    size_t needed = s->len + add.len;
    if (needed > s->cap) {
        size_t new_cap = s->cap == 0 ? 16 : s->cap;
        while (new_cap < needed) {
            if (new_cap > SIZE_MAX / 2) {
                new_cap = needed;
                break;
            }
            new_cap *= 2;
        }
        /* Handle self-append safely when `add` aliases `s->ptr`. */
        uint8_t *buf = (uint8_t *)nx_alloc(new_cap);
        if (s->len > 0) {
            memcpy(buf, s->ptr, s->len);
        }
        memcpy(buf + s->len, add.ptr, add.len);
        free(s->ptr);
        s->ptr = buf;
        s->cap = new_cap;
        s->len = needed;
        return;
    }
    memmove(s->ptr + s->len, add.ptr, add.len);
    s->len = needed;
}

NXR_API bool nx_str_eq(nx_str a, nx_str b) {
    if (a.len != b.len) {
        return false;
    }
    if (a.len == 0) {
        return true;
    }
    return memcmp(a.ptr, b.ptr, a.len) == 0;
}

NXR_API int nx_str_cmp(nx_str a, nx_str b) {
    size_t min_len = a.len < b.len ? a.len : b.len;
    if (min_len > 0) {
        int r = memcmp(a.ptr, b.ptr, min_len);
        if (r != 0) {
            return r;
        }
    }
    if (a.len < b.len) return -1;
    if (a.len > b.len) return 1;
    return 0;
}

NXR_API bool nx_str_contains(nx_str hay, nx_str needle) {
    if (needle.len == 0) {
        return true;
    }
    if (needle.len > hay.len) {
        return false;
    }
    size_t limit = hay.len - needle.len;
    for (size_t i = 0; i <= limit; i++) {
        if (memcmp(hay.ptr + i, needle.ptr, needle.len) == 0) {
            return true;
        }
    }
    return false;
}

NXR_API bool nx_str_starts_with(nx_str s, nx_str prefix) {
    if (prefix.len > s.len) {
        return false;
    }
    if (prefix.len == 0) {
        return true;
    }
    return memcmp(s.ptr, prefix.ptr, prefix.len) == 0;
}

NXR_API size_t nx_encode_utf8(uint32_t cp, uint8_t out[4]) {
    if (cp <= 0x7Fu) {
        out[0] = (uint8_t)cp;
        return 1;
    }
    if (cp <= 0x7FFu) {
        out[0] = (uint8_t)(0xC0u | (cp >> 6));
        out[1] = (uint8_t)(0x80u | (cp & 0x3Fu));
        return 2;
    }
    if (cp <= 0xFFFFu) {
        out[0] = (uint8_t)(0xE0u | (cp >> 12));
        out[1] = (uint8_t)(0x80u | ((cp >> 6) & 0x3Fu));
        out[2] = (uint8_t)(0x80u | (cp & 0x3Fu));
        return 3;
    }
    out[0] = (uint8_t)(0xF0u | (cp >> 18));
    out[1] = (uint8_t)(0x80u | ((cp >> 12) & 0x3Fu));
    out[2] = (uint8_t)(0x80u | ((cp >> 6) & 0x3Fu));
    out[3] = (uint8_t)(0x80u | (cp & 0x3Fu));
    return 4;
}

NXR_API bool nx_write_bytes(const uint8_t *ptr, size_t len) {
    if (len > 0 && fwrite(ptr, 1, len, stdout) != len) {
        return false;
    }
    return fflush(stdout) == 0;
}

NXR_API bool nx_write_str(nx_str s) {
    return nx_write_bytes(s.ptr, s.len);
}

NXR_API bool nx_print_bytes(const uint8_t *ptr, size_t len) {
    if (len > 0 && fwrite(ptr, 1, len, stdout) != len) {
        return false;
    }
    if (fputc('\n', stdout) == EOF) {
        return false;
    }
    return fflush(stdout) == 0;
}

NXR_API bool nx_print_str(nx_str s) {
    return nx_print_bytes(s.ptr, s.len);
}

NXR_API bool nx_print_bool(bool v) {
    const char *s = v ? "true" : "false";
    return nx_print_bytes((const uint8_t *)s, strlen(s));
}

NXR_API bool nx_print_i64(int64_t v) {
    char buf[32];
    int n = snprintf(buf, sizeof(buf), "%" PRId64, v);
    return n > 0 && nx_print_bytes((const uint8_t *)buf, (size_t)n);
}

NXR_API bool nx_print_u64(uint64_t v) {
    char buf[32];
    int n = snprintf(buf, sizeof(buf), "%" PRIu64, v);
    return n > 0 && nx_print_bytes((const uint8_t *)buf, (size_t)n);
}

NXR_API bool nx_print_f32(float v) {
    char buf[48];
    int n = snprintf(buf, sizeof(buf), "%.9g", (double)v);
    return n > 0 && nx_print_bytes((const uint8_t *)buf, (size_t)n);
}

NXR_API bool nx_print_f64(double v) {
    char buf[48];
    int n = snprintf(buf, sizeof(buf), "%.17g", v);
    return n > 0 && nx_print_bytes((const uint8_t *)buf, (size_t)n);
}

NXR_API bool nx_print_char(uint32_t cp) {
    uint8_t buf[4];
    size_t n = nx_encode_utf8(cp, buf);
    return nx_print_bytes(buf, n);
}

NXR_API nx_string nx_string_from_buf(const char *buf, size_t len) {
    nx_str s = { (const uint8_t *)buf, len };
    return nx_string_from_str(s);
}

NXR_API nx_string nx_to_string_bool(bool v) {
    return v ? nx_string_from_buf("true", 4) : nx_string_from_buf("false", 5);
}

NXR_API nx_string nx_to_string_i64(int64_t v) {
    char buf[32];
    int n = snprintf(buf, sizeof(buf), "%" PRId64, v);
    return nx_string_from_buf(buf, n > 0 ? (size_t)n : 0);
}

NXR_API nx_string nx_to_string_u64(uint64_t v) {
    char buf[32];
    int n = snprintf(buf, sizeof(buf), "%" PRIu64, v);
    return nx_string_from_buf(buf, n > 0 ? (size_t)n : 0);
}

NXR_API nx_string nx_to_string_f32(float v) {
    char buf[48];
    int n = snprintf(buf, sizeof(buf), "%.9g", (double)v);
    return nx_string_from_buf(buf, n > 0 ? (size_t)n : 0);
}

NXR_API nx_string nx_to_string_f64(double v) {
    char buf[48];
    int n = snprintf(buf, sizeof(buf), "%.17g", v);
    return nx_string_from_buf(buf, n > 0 ? (size_t)n : 0);
}

NXR_API nx_string nx_to_string_char(uint32_t cp) {
    uint8_t buf[4];
    size_t n = nx_encode_utf8(cp, buf);
    nx_str s = { buf, n };
    return nx_string_from_str(s);
}

#if NX_HAS_INT128
NXR_API nx_string nx_to_string_u128(nx_u128 v) {
    char buf[48];
    size_t pos = sizeof(buf);
    if (v == 0) {
        buf[--pos] = '0';
    } else {
        while (v > 0) {
            buf[--pos] = (char)('0' + (int)(v % 10));
            v /= 10;
        }
    }
    return nx_string_from_buf(buf + pos, sizeof(buf) - pos);
}

NXR_API nx_string nx_to_string_i128(nx_i128 v) {
    char buf[48];
    size_t pos = sizeof(buf);
    bool neg = v < 0;
    nx_u128 mag = neg ? ((nx_u128)0 - (nx_u128)v) : (nx_u128)v;
    if (mag == 0) {
        buf[--pos] = '0';
    } else {
        while (mag > 0) {
            buf[--pos] = (char)('0' + (int)(mag % 10));
            mag /= 10;
        }
    }
    if (neg) {
        buf[--pos] = '-';
    }
    return nx_string_from_buf(buf + pos, sizeof(buf) - pos);
}

NXR_API bool nx_print_u128(nx_u128 v) {
    nx_string s = nx_to_string_u128(v);
    bool ok = nx_print_str(nx_string_as_str(&s));
    nx_string_drop(&s);
    return ok;
}

NXR_API bool nx_print_i128(nx_i128 v) {
    nx_string s = nx_to_string_i128(v);
    bool ok = nx_print_str(nx_string_as_str(&s));
    nx_string_drop(&s);
    return ok;
}
#endif

NXR_API void nx_vec_reserve_one(nx_vec_raw *v, size_t elem_size) {
    if (v->len < v->cap) {
        return;
    }
    size_t new_cap = v->cap == 0 ? 4 : v->cap;
    if (v->cap != 0) {
        if (new_cap > SIZE_MAX / 2) {
            nx_panic_cstr("Vec capacity overflow", "<runtime>", 0);
        }
        new_cap *= 2;
    }
    if (elem_size > 0 && new_cap > SIZE_MAX / elem_size) {
        nx_panic_cstr("Vec allocation size overflow", "<runtime>", 0);
    }
    if (elem_size > 0) {
        v->ptr = nx_realloc(v->ptr, new_cap * elem_size);
    }
    v->cap = new_cap;
}
