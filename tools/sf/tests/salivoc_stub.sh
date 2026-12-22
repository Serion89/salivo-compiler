#!/bin/sh
# Stands in for salivoc until unit F7 adds SALIVO_CHECK_ONLY and SALIVO_DUMP to it (#13). Point sf at it with
# SALIVO_STAGE3_COMPILER=tools/sf/tests/salivoc_stub.sh and SALIVO_STUB_REAL=<a real salivoc>.
#   SALIVO_CHECK_ONLY=1: runs the real salivoc into a temporary output, prints only its
#     "[Stage 3 <Syntax|Semantic> Error] CODE: message (line N, column M)" lines, writes nothing, exits 0 or 1
#   SALIVO_DUMP=<name>: prints "stub dump <name>: <source>" on stdout, writes nothing, exits 0 (1 when the source is missing)
#   otherwise: runs the real salivoc unchanged
real="${SALIVO_STUB_REAL:?set SALIVO_STUB_REAL to a real salivoc}"
if [ -n "$SALIVO_DUMP" ]; then
    [ -f "$SALIVO_SOURCE_FILE" ] || { echo "[Stage 3 Self-Hosted Compiler] Fatal Error: cannot read $SALIVO_SOURCE_FILE"; exit 1; }
    echo "stub dump $SALIVO_DUMP: $SALIVO_SOURCE_FILE"
    exit 0
fi
if [ "$SALIVO_CHECK_ONLY" = "1" ]; then
    tmp=$(mktemp -d)
    out=$(SALIVO_CHECK_ONLY= SALIVO_BOOTSTRAP_OUTPUT="$tmp/check_out" "$real" 2>&1)
    rm -rf "$tmp"
    errs=$(printf '%s\n' "$out" | grep -E '^\[Stage 3 (Syntax|Semantic) Error\]')
    if [ -n "$errs" ]; then printf '%s\n' "$errs"; exit 1; fi
    exit 0
fi
exec "$real"
