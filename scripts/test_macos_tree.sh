#!/bin/sh
# SPDX-License-Identifier: FSL-1.1-ALv2
# Builds the Stage 3 compiler of this tree with the released one and runs the tests that matter on a real Mac: TLS, HTTPS, databases,
# async I/O and cryptography (mac-tree-test.yml). Every check runs even when an earlier one failed: one paid Mac run should show
# every problem. It also runs on Linux, for a try without a Mac (Docker). Needs clang, Python 3.8 and the openssl command.
#   sh scripts/test_macos_tree.sh [LOG_DIR]
set -u
repo=$(cd "$(dirname "$0")/.." && pwd); cd "$repo" || exit 1
logs=${1:-$repo/target/mac-tree-logs}
mkdir -p "$logs" target; logs=$(cd "$logs" && pwd)
bad=0
# check NAME CMD...
check() {
    name=$1; shift; t0=$(date +%s)
    "$@" > "$logs/$name.txt" 2>&1 < /dev/null; rc=$?
    s=$(($(date +%s) - t0))
    if [ $rc -eq 0 ]; then echo "ok    $name (${s}s) $(tail -n 1 "$logs/$name.txt" | cut -c1-150)"
        grep -A1 'internet: ' "$logs/$name.txt"
    else echo "FAIL  $name (rc=$rc, ${s}s)"; grep -A3 '^FAIL' "$logs/$name.txt" | head -n 60; sed -n '/^Call graph/,/^Total number/p' "$logs/$name.txt" | head -n 150; tail -n 15 "$logs/$name.txt"; bad=$((bad + 1)); fi
}
uname -sm; clang --version | head -n 1; python3 --version; openssl version; node --version
SALIVO_STAGE3_DIR=$repo/compiler/stage3 SALIVO_STD_DIR=$repo/std SALIVO_STD_PATH=$repo/std
export SALIVO_STAGE3_DIR SALIVO_STD_DIR SALIVO_STD_PATH
seed=$(bash scripts/ci_seed.sh "$repo/target/seed" | tail -n 1)
[ -x "$seed" ] || { echo "no seed compiler"; exit 1; }
comp=$repo/target/salivoc_tree
build() { SALIVO_BACKEND=llvm SALIVO_OPT=1 SALIVO_BOOTSTRAP_SELF="$seed" SALIVO_BOOTSTRAP_OUTPUT="$comp" "$seed" && [ -x "$comp" ]; }
check compiler build
[ -x "$comp" ] || { echo "failed: no compiler"; exit 1; }

for s in tls-client tls-server docs; do check "$s" python3 tests/conformance.py --comp="$comp" $s; done
check internet python3 tests/tls/run.py --comp="$comp" --sites "internet: "
# the results, to be put into tests/conformance by hand: nothing is pushed from here
echo "---- tests/conformance of this system"; ls tests/conformance; if [ "$(uname)" = Darwin ]; then cat tests/conformance/macos-*.json; fi; echo "----"

# one BACKEND TEST: a program of tests/runtime_feat that prints "OK ..."
one() {
    exe=$logs/$2-$1.exe; rm -f "$exe"
    SALIVO_BACKEND=$1 SALIVO_RUNTIME_TEST=1 SALIVO_OVERFLOW_CHECKS=1 SALIVO_SOURCE_FILE=$repo/tests/runtime_feat/$2.sal SALIVO_BOOTSTRAP_OUTPUT=$exe "$comp" || return 1
    python3 -c '
import shutil, subprocess, sys
p = subprocess.Popen(sys.argv[1:])
try:
    sys.exit(p.wait(90))
except subprocess.TimeoutExpired:
    print("hangs; where its threads stand:", flush=True)  # sample is part of macOS
    if shutil.which("sample"): subprocess.run(["sample", str(p.pid), "1", "-mayDie"])
    p.kill(); p.wait(); print("FAIL    it did not end in 90 seconds", flush=True); sys.exit(1)' "$exe" || return 1
    rm -f "$exe" "$exe".*
}
for b in llvm kiln; do
    for t in db_reuse db_tables db_url db_changed db_wire db_diff mongo_decimal aio_diff task_diff http_diff net_handles net_close port_taken \
             web_client_cut web_error_page web_h2_table blocking_values crypto_std crypto_vectors pem_files ip_parse tls_settings tls_server second_close try_error try_errors try_std std_impls try_reserve own_error_names own_error_import; do
        check "$t-$b" one $b $t
    done
done
cp "$HOME"/Library/Logs/DiagnosticReports/*.ips "$logs/" 2>/dev/null
echo "failed: $bad"
[ $bad -eq 0 ]
