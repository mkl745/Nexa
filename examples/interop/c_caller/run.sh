#!/usr/bin/env bash
# Phase 07: a plain C program calls Nexa-compiled code.
#
#   examples/interop/c_caller/run.sh
#
# Builds `src/lib.nx` as a static library (symbols `nx_u_<fn>`, C ABI) and links
# it into `caller.c`, then runs it. Requires cc/gcc and the `nexa` driver.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../../.." && pwd)
NEXA=${NEXA:-$repo/target/debug/nexa}
cc_bin=${CC:-cc}
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT

[[ -x $NEXA ]] || { echo "FAIL: nexa driver not found at $NEXA" >&2; exit 1; }

"$NEXA" build "$here" --emit staticlib -o "$out/libnexa_caller.a"
"$cc_bin" -std=c11 -Wall -Wextra -Werror -I "$here" "$here/caller.c" \
    "$out/libnexa_caller.a" -lm -o "$out/caller"
"$out/caller"
