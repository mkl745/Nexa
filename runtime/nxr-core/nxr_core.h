/*
 * Nexa Runtime Core (nxr-core v0.1) — ADR-0006
 *
 * Strictly ISO C11, zero-UB foundation linked into (or embedded in) every
 * native artifact emitted by Backend 0 (nexa-codegen-c).
 */
#ifndef NXR_CORE_H
#define NXR_CORE_H

/* 13C-pending-future (ADR-0055, impl-1): monotonic clock for timer futures.
 * Feature-test macros must be visible before the first libc include in the
 * translation unit (generated C embeds this header first). POSIX
 * clock_gettime/CLOCK_MONOTONIC is the monotonic source on Unix-likes;
 * Windows falls back to timespec_get(TIME_UTC) in nxr_ui.c. */
#if !defined(_WIN32) && !defined(_POSIX_C_SOURCE)
#define _POSIX_C_SOURCE 200809L
#endif

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <limits.h>
#include <inttypes.h>
#include <stdatomic.h>
#include <time.h>

#ifndef NXR_API
#define NXR_API static
#endif

#if defined(_WIN32) || defined(__CYGWIN__)
#define NX_EXPORT __declspec(dllexport)
#define NX_HIDDEN
#else
#define NX_EXPORT __attribute__((visibility("default")))
#define NX_HIDDEN __attribute__((visibility("hidden")))
#endif

#if defined(__GNUC__) || defined(__clang__)
#define NX_UNREACHABLE() __builtin_unreachable()
#define NX_NORETURN _Noreturn
#define NX_HAS_OVERFLOW_BUILTINS 1
__extension__ typedef __int128 nx_i128;
__extension__ typedef unsigned __int128 nx_u128;
#define NX_HAS_INT128 1
#else
#define NX_UNREACHABLE() abort()
#define NX_NORETURN _Noreturn
#define NX_HAS_OVERFLOW_BUILTINS 0
#define NX_HAS_INT128 0
#endif

/* Non-empty representation for Nexa unit `()` and ZSTs (ISO C11 forbids empty structs). */
typedef struct {
    uint8_t _zst;
} nx_unit;

/* Borrowed UTF-8 string view (`str` / `borrow str`). Never assumed NUL-terminated. */
typedef struct {
    const uint8_t *ptr;
    size_t len;
} nx_str;

/* Owned UTF-8 heap string (`String`). */
typedef struct {
    uint8_t *ptr;
    size_t len;
    size_t cap;
} nx_string;

/* Type-erased vector header embedded in typed `nx_vec_<T>` structs. */
typedef struct {
    void *ptr;
    size_t len;
    size_t cap;
} nx_vec_raw;

/* Reference-counted control header for `Shared<T>` (aligned to max_align_t). */
typedef union {
    _Atomic size_t count;
    max_align_t _align;
} nx_shared_hdr;

/* Minimal single-process mutex header for `Mutex<T>` in nxr-core v0.1. */
typedef union {
    _Atomic bool locked;
    max_align_t _align;
} nx_mutex_hdr;

NXR_API NX_NORETURN void nx_panic(const char *msg, size_t len, const char *file, uint32_t line);
NXR_API NX_NORETURN void nx_panic_cstr(const char *msg, const char *file, uint32_t line);

NXR_API void *nx_alloc(size_t size);
NXR_API void *nx_realloc(void *ptr, size_t new_size);
NXR_API void nx_free(void *ptr);

NXR_API nx_string nx_string_new(void);
NXR_API nx_string nx_string_from_str(nx_str s);
NXR_API void nx_string_drop(nx_string *s);
NXR_API nx_str nx_string_as_str(const nx_string *s);
NXR_API void nx_string_push_str(nx_string *s, nx_str add);
NXR_API bool nx_str_eq(nx_str a, nx_str b);
NXR_API int nx_str_cmp(nx_str a, nx_str b);
NXR_API bool nx_str_contains(nx_str hay, nx_str needle);
NXR_API bool nx_str_starts_with(nx_str s, nx_str prefix);

NXR_API bool nx_write_bytes(const uint8_t *ptr, size_t len);
NXR_API bool nx_write_str(nx_str s);
NXR_API bool nx_print_str(nx_str s);
NXR_API bool nx_print_bool(bool v);
NXR_API bool nx_print_i64(int64_t v);
NXR_API bool nx_print_u64(uint64_t v);
NXR_API bool nx_print_f32(float v);
NXR_API bool nx_print_f64(double v);
NXR_API bool nx_print_char(uint32_t cp);

NXR_API nx_string nx_to_string_bool(bool v);
NXR_API nx_string nx_to_string_i64(int64_t v);
NXR_API nx_string nx_to_string_u64(uint64_t v);
NXR_API nx_string nx_to_string_f32(float v);
NXR_API nx_string nx_to_string_f64(double v);
NXR_API nx_string nx_to_string_char(uint32_t cp);

#if NX_HAS_INT128
NXR_API nx_string nx_to_string_u128(nx_u128 v);
NXR_API nx_string nx_to_string_i128(nx_i128 v);
NXR_API bool nx_print_u128(nx_u128 v);
NXR_API bool nx_print_i128(nx_i128 v);
#endif

NXR_API void nx_vec_reserve_one(nx_vec_raw *v, size_t elem_size);

/* Checked integer operation generators (zero signed overflow UB). */
#define NX_DEF_SIGNED_OPS(SFX, ST, UT, SMIN, BITS) \
    NXR_API ST nx_add_##SFX(ST a, ST b, const char *f, uint32_t l) { \
        ST out = 0; \
        if (__builtin_add_overflow(a, b, &out)) nx_panic_cstr("attempt to add with overflow", f, l); \
        return out; \
    } \
    NXR_API ST nx_wadd_##SFX(ST a, ST b) { \
        return (ST)((UT)a + (UT)b); \
    } \
    NXR_API ST nx_sub_##SFX(ST a, ST b, const char *f, uint32_t l) { \
        ST out = 0; \
        if (__builtin_sub_overflow(a, b, &out)) nx_panic_cstr("attempt to subtract with overflow", f, l); \
        return out; \
    } \
    NXR_API ST nx_wsub_##SFX(ST a, ST b) { \
        return (ST)((UT)a - (UT)b); \
    } \
    NXR_API ST nx_mul_##SFX(ST a, ST b, const char *f, uint32_t l) { \
        ST out = 0; \
        if (__builtin_mul_overflow(a, b, &out)) nx_panic_cstr("attempt to multiply with overflow", f, l); \
        return out; \
    } \
    NXR_API ST nx_wmul_##SFX(ST a, ST b) { \
        return (ST)((UT)a * (UT)b); \
    } \
    NXR_API ST nx_neg_##SFX(ST a, const char *f, uint32_t l) { \
        ST out = 0; \
        if (__builtin_sub_overflow((ST)0, a, &out)) nx_panic_cstr("attempt to negate with overflow", f, l); \
        return out; \
    } \
    NXR_API ST nx_wneg_##SFX(ST a) { \
        return (ST)((UT)0 - (UT)a); \
    } \
    NXR_API ST nx_div_##SFX(ST a, ST b, const char *f, uint32_t l) { \
        if (b == 0) nx_panic_cstr("attempt to divide by zero", f, l); \
        if (a == (SMIN) && b == (ST)-1) nx_panic_cstr("attempt to divide with overflow", f, l); \
        return (ST)(a / b); \
    } \
    NXR_API ST nx_rem_##SFX(ST a, ST b, const char *f, uint32_t l) { \
        if (b == 0) nx_panic_cstr("attempt to calculate remainder with a divisor of zero", f, l); \
        if (a == (SMIN) && b == (ST)-1) nx_panic_cstr("attempt to calculate remainder with overflow", f, l); \
        return (ST)(a % b); \
    } \
    NXR_API ST nx_shl_##SFX(ST a, ST b, const char *f, uint32_t l) { \
        if (b < 0 || (UT)b >= (UT)(BITS)) nx_panic_cstr("attempt to shift left with overflow", f, l); \
        return (ST)(((UT)a) << (unsigned)b); \
    } \
    NXR_API ST nx_shr_##SFX(ST a, ST b, const char *f, uint32_t l) { \
        if (b < 0 || (UT)b >= (UT)(BITS)) nx_panic_cstr("attempt to shift right with overflow", f, l); \
        unsigned s = (unsigned)b; \
        if (a < 0) return (ST)(~((UT)(~((UT)a) >> s))); \
        return (ST)(((UT)a) >> s); \
    }

#define NX_DEF_UNSIGNED_OPS(SFX, UT, BITS) \
    NXR_API UT nx_add_##SFX(UT a, UT b, const char *f, uint32_t l) { \
        UT out = 0; \
        if (__builtin_add_overflow(a, b, &out)) nx_panic_cstr("attempt to add with overflow", f, l); \
        return out; \
    } \
    NXR_API UT nx_wadd_##SFX(UT a, UT b) { return (UT)(a + b); } \
    NXR_API UT nx_sub_##SFX(UT a, UT b, const char *f, uint32_t l) { \
        UT out = 0; \
        if (__builtin_sub_overflow(a, b, &out)) nx_panic_cstr("attempt to subtract with overflow", f, l); \
        return out; \
    } \
    NXR_API UT nx_wsub_##SFX(UT a, UT b) { return (UT)(a - b); } \
    NXR_API UT nx_mul_##SFX(UT a, UT b, const char *f, uint32_t l) { \
        UT out = 0; \
        if (__builtin_mul_overflow(a, b, &out)) nx_panic_cstr("attempt to multiply with overflow", f, l); \
        return out; \
    } \
    NXR_API UT nx_wmul_##SFX(UT a, UT b) { return (UT)(a * b); } \
    NXR_API UT nx_div_##SFX(UT a, UT b, const char *f, uint32_t l) { \
        if (b == 0) nx_panic_cstr("attempt to divide by zero", f, l); \
        return (UT)(a / b); \
    } \
    NXR_API UT nx_rem_##SFX(UT a, UT b, const char *f, uint32_t l) { \
        if (b == 0) nx_panic_cstr("attempt to calculate remainder with a divisor of zero", f, l); \
        return (UT)(a % b); \
    } \
    NXR_API UT nx_shl_##SFX(UT a, UT b, const char *f, uint32_t l) { \
        if (b >= (UT)(BITS)) nx_panic_cstr("attempt to shift left with overflow", f, l); \
        return (UT)(a << (unsigned)b); \
    } \
    NXR_API UT nx_shr_##SFX(UT a, UT b, const char *f, uint32_t l) { \
        if (b >= (UT)(BITS)) nx_panic_cstr("attempt to shift right with overflow", f, l); \
        return (UT)(a >> (unsigned)b); \
    }

NX_DEF_SIGNED_OPS(i8, int8_t, uint8_t, INT8_MIN, 8)
NX_DEF_SIGNED_OPS(i16, int16_t, uint16_t, INT16_MIN, 16)
NX_DEF_SIGNED_OPS(i32, int32_t, uint32_t, INT32_MIN, 32)
NX_DEF_SIGNED_OPS(i64, int64_t, uint64_t, INT64_MIN, 64)
NX_DEF_SIGNED_OPS(isize, ptrdiff_t, size_t, PTRDIFF_MIN, sizeof(ptrdiff_t) * 8)

NX_DEF_UNSIGNED_OPS(u8, uint8_t, 8)
NX_DEF_UNSIGNED_OPS(u16, uint16_t, 16)
NX_DEF_UNSIGNED_OPS(u32, uint32_t, 32)
NX_DEF_UNSIGNED_OPS(u64, uint64_t, 64)
NX_DEF_UNSIGNED_OPS(usize, size_t, sizeof(size_t) * 8)

#if NX_HAS_INT128
#define NX_I128_MIN ((nx_i128)((nx_u128)1 << 127))
NX_DEF_SIGNED_OPS(i128, nx_i128, nx_u128, NX_I128_MIN, 128)
NX_DEF_UNSIGNED_OPS(u128, nx_u128, 128)
#endif

/* Checked float -> integer casts (reject NaN, Inf, and out-of-range values). */
#define NX_DEF_F2I(SFX, FT, IT, LO_INCL, HI_EXCL) \
    NXR_API IT nx_f2i_##SFX(FT v, const char *f, uint32_t l) { \
        if (!isfinite(v) || v < (FT)(LO_INCL) || v >= (FT)(HI_EXCL)) { \
            nx_panic_cstr("float-to-integer conversion out of range", f, l); \
        } \
        return (IT)v; \
    }

NX_DEF_F2I(f64_i8, double, int8_t, -128.0, 128.0)
NX_DEF_F2I(f64_i16, double, int16_t, -32768.0, 32768.0)
NX_DEF_F2I(f64_i32, double, int32_t, -2147483648.0, 2147483648.0)
NX_DEF_F2I(f64_i64, double, int64_t, -9223372036854775808.0, 9223372036854775808.0)
NX_DEF_F2I(f64_isize, double, ptrdiff_t, -9223372036854775808.0, 9223372036854775808.0)
NX_DEF_F2I(f64_u8, double, uint8_t, 0.0, 256.0)
NX_DEF_F2I(f64_u16, double, uint16_t, 0.0, 65536.0)
NX_DEF_F2I(f64_u32, double, uint32_t, 0.0, 4294967296.0)
NX_DEF_F2I(f64_u64, double, uint64_t, 0.0, 18446744073709551616.0)
NX_DEF_F2I(f64_usize, double, size_t, 0.0, 18446744073709551616.0)

NX_DEF_F2I(f32_i8, float, int8_t, -128.0f, 128.0f)
NX_DEF_F2I(f32_i16, float, int16_t, -32768.0f, 32768.0f)
NX_DEF_F2I(f32_i32, float, int32_t, -2147483648.0f, 2147483648.0f)
NX_DEF_F2I(f32_i64, float, int64_t, -9223372036854775808.0f, 9223372036854775808.0f)
NX_DEF_F2I(f32_isize, float, ptrdiff_t, -9223372036854775808.0f, 9223372036854775808.0f)
NX_DEF_F2I(f32_u8, float, uint8_t, 0.0f, 256.0f)
NX_DEF_F2I(f32_u16, float, uint16_t, 0.0f, 65536.0f)
NX_DEF_F2I(f32_u32, float, uint32_t, 0.0f, 4294967296.0f)
NX_DEF_F2I(f32_u64, float, uint64_t, 0.0f, 18446744073709551616.0f)
NX_DEF_F2I(f32_usize, float, size_t, 0.0f, 18446744073709551616.0f)

#endif /* NXR_CORE_H */
