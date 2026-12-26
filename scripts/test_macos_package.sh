#!/bin/sh
# SPDX-License-Identifier: FSL-1.1-ALv2
# Installs the macOS package of a draft GitHub release into a scratch home and runs it (mac-package-test.yml).
# Every check runs even when an earlier one failed: one paid Mac run should show every problem.
#   scripts/test_macos_package.sh RELEASE_TAG
set -u
release=${1:?usage: test_macos_package.sh RELEASE_TAG}
repo=$PWD
mkdir -p mac-test/logs; cd mac-test
logs=$PWD/logs
bad=0
# check NAME WANT CMD...: exit code 0 and WANT in the output
check() {
    name=$1; want=$2; shift 2
    "$@" > "$logs/$name.txt" 2>&1 < /dev/null; rc=$?
    if [ $rc -eq 0 ] && { [ -z "$want" ] || grep -qF -- "$want" "$logs/$name.txt"; }; then echo "ok    $name"
    else echo "FAIL  $name (rc=$rc)"; tail -n 25 "$logs/$name.txt"; bad=$((bad + 1)); fi
}
sw_vers; uname -m
platform=${PLATFORM:-macos-arm64} # linux-x64 for a dry run with stand-ins for gh, codesign, otool and sw_vers
gh release download "$release" --pattern "*$platform.tar.gz" || exit 1
unset GH_TOKEN # the package under test does not need it
tar xzf ./*"$platform".tar.gz
pkg=$(ls -d salivo-sdk-*-"$platform")
version=${pkg#salivo-sdk-}; version=${version%-"$platform"}

for f in "$pkg"/bin/*; do check "codesign-$(basename "$f")" "" codesign -v --strict "$f"; done
check libraries "" sh "$repo/scripts/check_macos_libs.sh" "$pkg/bin"
# a user's Mac has Apple's clang, not Homebrew's LLVM
PATH=/usr/bin:/bin:/usr/sbin:/sbin; export PATH
SALIVO_TARGET_HOME=$PWD/home SALIVO_NO_SYSTEM_CHANGES=1; export SALIVO_TARGET_HOME SALIVO_NO_SYSTEM_CHANGES
mkdir -p home
check install "compiled with the Stage 3 compiler" sh "$pkg/install.sh"
bin=$PWD/home/.salivo/bin
HOME=$PWD/home; export HOME
PATH=$bin:$PATH

check sf-version "$version" sf --version
check spm-version "$version" spm --version
for t in salivofmt salivolint salivodoc; do check "$t-version" "" "$t" --version; done
printf 'Content-Length: 58\r\n\r\n{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' > lsp.in
check salivo-lsp '"id":1' sh -c 'perl -e "alarm 20; exec @ARGV" salivo-lsp < lsp.in | head -c 2000'

cat > prog.sal <<'S'
module prog;

><salivo.std.core::{outln};
><salivo.std.collections::{Vec, vecNew, push, get, veclen, mapNew, put, lookup};
><salivo.std.crypto::{sha256Hex};

struct Item { name: string, price: int }

func main() -> int {
    let mut v = vecNew<Item>();
    for (let mut i = 0; i < 1000; i = i + 1) { v = push<Item>(v, Item { name: "n" + (i:str), price: i }); }
    let mut sum = 0;
    for (let mut i = 0; i < veclen<Item>(v); i = i + 1) { sum = sum + get<Item>(v, i).price; }
    outln($"sum {sum}");
    outln(sha256Hex("abc"));
    return 0;
}
S
for b in llvm kiln; do
    check "run-$b-sum" "sum 499500" sf run --backend $b prog.sal
    check "run-$b-sha" "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" sf run --backend $b prog.sal
    # the repository's own programs that need only std: threads, tasks, async I/O, files, HTTP, SQLite, the web server
    for t in real_threads_test real_condvar_test fs_real_paths tcp_socket_real test_std_collections \
             aio_diff task_diff thread_diff http_diff db_diff web_core web_lifecycle test_stored_values test_total_func \
             stdlib_exec_test ident process sysinfo fs_clean fs_copymode fs_dirread fs_durable fs_kind fs_unicode fs_long \
             io_stdout global_types member_types string_free text_scale builtin_names modules nested_set; do
        src=$(find "$repo/tests" -name "$t.sal" | head -n 1)
        [ -n "$src" ] || { echo "FAIL  $t: no such test"; bad=$((bad + 1)); continue; }
        cp "$src" "$t.sal"
        check "$b-$t" "" sf run --backend $b "$t.sal"
    done
done
# sf started through a symbolic link, by its path and from another directory still finds its compiler
ln -s "$bin/sf" sf-link
check sf-symlink "sum 499500" ./sf-link run prog.sal
check sf-other-dir "sum 499500" sh -c 'mkdir -p other && cd other && sf run ../prog.sal'
# compilers that run at the same time do not disturb each other, and a read-only install (/opt/salivo) is enough
cat > parallel.sh <<'S'
chmod -R a-w "$SDK_HOME/stage3"; bad=0; pids=
for i in 1 2 3 4 5 6 7 8; do
    mkdir -p par$i; cp prog.sal par$i/par$i.sal
    (cd par$i && SALIVO_BACKEND=kiln sf build par$i.sal && ./build/par$i | grep "sum 499500") & pids="$pids $!"
done
for p in $pids; do wait $p || bad=1; done
chmod -R u+w "$SDK_HOME/stage3"; exit $bad
S
check parallel-kiln-builds "sum 499500" env SDK_HOME="$HOME/.salivo" sh parallel.sh
check fmt-lint "" sh -c 'salivofmt --check prog.sal; salivolint prog.sal'
check new-project "" sh -c 'spm new demo && cd demo && spm build && spm run'
# the compiler rebuilds itself: the largest program there is
check self-build "Native binary emitted" env SALIVO_STAGE3_DIR="$repo/compiler/stage3" SALIVO_STD_DIR="$repo/std" \
    SALIVO_BOOTSTRAP_SELF="$bin/salivoc" SALIVO_BOOTSTRAP_OUTPUT="$PWD/salivoc2" SALIVO_OPT=1 "$bin/salivoc"
cp /Users/*/Library/Logs/DiagnosticReports/*.ips "$logs/" 2>/dev/null
echo "failed: $bad"
[ $bad -eq 0 ]
