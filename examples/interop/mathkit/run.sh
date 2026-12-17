#!/usr/bin/env bash
# Phase 07 interoperability example — one command, four consumers.
#
#   examples/interop/mathkit/run.sh            # build and run everything
#   examples/interop/mathkit/run.sh --check    # also fail if generated files drift
#
# Requires: bash, cc/gcc, ar, python3, node (>= 18) with headers in
# /usr/local/include/node, and the `nexa` driver (NEXA=/path/to/nexa).
#
# What is proved here:
#   1. `nexa nidl` turns one contract into a C header, Nexa bindings, Python
#      ctypes bindings, and the JSON descriptor — deterministically.
#   2. A real, separately compiled C library is called from Nexa (static link)
#      and from Python and Node (shared object).
#   3. Nexa functions are exported to a plain C caller (static library).
#   4. Status codes, ownership rules, and struct layout agree on every side.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../../.." && pwd)
NEXA=${NEXA:-$repo/target/debug/nexa}
cc_bin=${CC:-cc}
build=$here/build
generated=$here/generated
node_include=${NODE_INCLUDE:-/usr/local/include/node}

check_drift=0
[[ ${1:-} == --check ]] && check_drift=1

fail() { echo "FAIL: $*" >&2; exit 1; }
step() { printf '\n== %s\n' "$*"; }

[[ -x $NEXA ]] || fail "nexa driver not found at $NEXA (run: cargo build -p nexa, or set NEXA=…)"
command -v "$cc_bin" >/dev/null || fail "C compiler $cc_bin not found"
command -v python3 >/dev/null || fail "python3 not found"

rm -rf "$build"
mkdir -p "$build" "$build/shared" "$generated"

step "generate bindings from mathkit.nidl"
"$NEXA" nidl check "$here/mathkit.nidl"
for target in c-header nexa python typescript wit jni json; do
    "$NEXA" nidl gen "$here/mathkit.nidl" --target "$target" --out "$generated" >/dev/null
done
# Determinism: a second run must produce byte-identical files.
tmp=$(mktemp -d)
for target in c-header nexa python typescript wit jni json; do
    "$NEXA" nidl gen "$here/mathkit.nidl" --target "$target" --out "$tmp" >/dev/null
done
if ! diff -r -x __pycache__ "$generated" "$tmp" >/dev/null; then
    rm -rf "$tmp"
    fail "generated files are not deterministic"
fi
rm -rf "$tmp"
python3 -m json.tool "$generated/mk_mathkit.contract.json" >/dev/null
echo "ok: 9 files generated, deterministic, JSON descriptor is valid"

if (( check_drift )); then
    if ! git -C "$repo" diff --quiet -- "$generated"; then
        git -C "$repo" diff --stat -- "$generated"
        fail "generated bindings are stale; commit the regenerated files"
    fi
    echo "ok: committed bindings match the contract"
fi

step "build the C library (static + shared)"
"$cc_bin" -std=c11 -Wall -Wextra -Werror -fPIC -I"$generated" \
    -c "$here/c/mathkit.c" -o "$build/mathkit.o"
ar rcs "$build/libmathkit.a" "$build/mathkit.o"
# The shared object lives in its own directory so `-L$build` resolves
# `-lmathkit` to the static archive (the Nexa demo links statically on purpose).
"$cc_bin" -shared -o "$build/shared/libmathkit.so" "$build/mathkit.o"
echo "ok: libmathkit.a + libmathkit.so"

step "Nexa -> C (static link, link metadata from #[link])"
"$NEXA" build "$here" --no-cache --link-arg "-L$build" -o "$build/mathkit_demo"
out=$("$build/mathkit_demo")
expected=$'5\n1\n6\n-8\n2282810\n0\n1'
[[ $out == "$expected" ]] || fail "unexpected Nexa output: $out"
echo "ok: Nexa called mk_add/mk_scale/mk_checksum/mk_session_*"

step "C -> Nexa (static library, nx_u_<fn> symbols)"
"$NEXA" build "$here/../c_caller" --emit staticlib -o "$build/libnexa_caller.a"
"$cc_bin" -std=c11 -Wall -Wextra -Werror -I"$here/../c_caller" \
    "$here/../c_caller/caller.c" "$build/libnexa_caller.a" -lm -o "$build/c_caller"
out=$("$build/c_caller")
expected=$'add=42\nscale=6,-8\nchecksum=2282810'
[[ $out == "$expected" ]] || fail "unexpected C caller output: $out"
echo "ok: C program called Nexa's exported functions"

step "Python -> C (ctypes, optional integration)"
# PYTHONFAULTHANDLER makes a ctypes crash report the Python line that caused
# it instead of exiting silently with SIGSEGV.
MATHPATH="$build/shared/libmathkit.so" PYTHONPATH="$generated" PYTHONFAULTHANDLER=1 \
    python3 "$here/py/test_mathkit.py"

if [[ -f $node_include/node_api.h ]] && command -v node >/dev/null; then
    step "Node -> C (N-API addon, async/promise mapping documented)"
    "$cc_bin" -std=c11 -Wall -Wextra -Werror -fPIC -I"$node_include" -I"$generated" \
        -c "$here/js/addon.c" -o "$build/addon.o"
    "$cc_bin" -shared -o "$build/mathkit.node" "$build/addon.o" -L"$build" -lmathkit
    LD_LIBRARY_PATH="$build/shared" MATHKIT_ADDON="$build/mathkit.node" \
        node "$here/js/test_mathkit.mjs"
else
    echo "SKIP: Node addon (install node headers in $node_include to run it)"
fi

step "contract compatibility self-check"
cp "$here/mathkit.nidl" "$build/next.nidl"
"$NEXA" nidl compat --old "$here/mathkit.nidl" --new "$build/next.nidl" >/dev/null
echo "ok: identical contracts are compatible"

echo
echo "ALL INTEROP CHECKS PASSED"
