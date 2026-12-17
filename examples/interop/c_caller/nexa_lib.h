/* Hand-written C view of the ABI exported by `src/lib.nx`.
 *
 * Nexa exports every `pub fn` of a `--emit staticlib` build as
 * `nx_u_<fn>` with C linkage. `take` parameters are by value, `borrow`
 * parameters are `const T *`, and `#[repr(C)]` structs are emitted verbatim.
 * `run.sh` cross-checks these declarations against `nm` before linking.
 */
#ifndef NEXA_LIB_H
#define NEXA_LIB_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct Vec2 {
    double x;
    double y;
} Vec2;

int32_t nx_u_nexa_add(int32_t a, int32_t b);
Vec2 nx_u_nexa_scale(Vec2 v, double k);
typedef struct Bytes4 {
    uint8_t a;
    uint8_t b;
    uint8_t c;
    uint8_t d;
} Bytes4;

/* Nexa 0.1 has no raw-pointer indexing/arithmetic: byte buffers cross into Nexa
 * as a `repr(C)` record. Pointers do cross, but only as opaque handles. */
uint32_t nx_u_nexa_checksum(Bytes4 bytes);

#ifdef __cplusplus
}
#endif

#endif /* NEXA_LIB_H */
