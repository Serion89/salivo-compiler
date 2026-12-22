#!/bin/sh
# SPDX-License-Identifier: FSL-1.1-ALv2
# Fails when a binary in the given directory loads a dylib a user's Mac does not have. Only the OS's own
# libraries (/usr/lib, /System) may be named: /opt/homebrew, /usr/local and @rpath mean the build machine's
# Homebrew LLVM (or anything else) got linked in, and the tool would stop at launch with "Library not loaded".
# Usage: scripts/check_macos_libs.sh dist/salivo-sdk-<version>-macos-arm64/bin
set -eu
dir=${1:?usage: check_macos_libs.sh <bin dir>}
bad=0
for f in "$dir"/*; do
    [ -f "$f" ] || continue
    # the first line of `otool -L` is the file itself; each following line is "<path> (compatibility version ...)"
    # otool runs on its own so that a failure of it stops the script: in a pipeline it would be hidden by `|| true`
    out=$(otool -L "$f")
    refs=$(echo "$out" | tail -n +2 | awk '{print $1}' | grep -v -E '^(/usr/lib/|/System/)' || true)
    if [ -n "$refs" ]; then
        echo "FAIL $f links libraries outside /usr/lib and /System:" >&2
        echo "$refs" | sed 's/^/    /' >&2
        bad=1
    else
        echo "ok   $f"
    fi
done
exit $bad
