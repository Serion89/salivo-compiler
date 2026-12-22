#!/usr/bin/env bash
# SPDX-License-Identifier: FSL-1.1-ALv2
# Makes the Stage 3 compiler a CI machine starts its bootstrap from, and prints its path on the last line.
#
#   bash scripts/ci_seed.sh OUT_DIR
#
# A runner has no Salivo installed, and the Rust pipeline no longer builds compiler/stage3. The seed is the compiler of
# the released SDK (SEED_VERSION), but it does not know the word `total` that std uses since 1.2: it first builds this
# tree's compiler against a copy of std without that word, and the result is the seed. `sf bootstrap` then builds every
# generation from the unchanged tree, and its freeze gates require them to be identical, so nothing of the old compiler
# is left in what ships.
set -euo pipefail
SEED_VERSION=1.1.29
root=$(cd "$(dirname "$0")/.." && pwd)
out=${1:?usage: ci_seed.sh OUT_DIR}
mkdir -p "$out"; out=$(cd "$out" && pwd)
case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) name=salivo-sdk-$SEED_VERSION-macos-arm64.tar.gz; exe=; sha=b201681127f1ee1d806f27a090eb94b52c2455af9e379429ee18c9dab9e9bbf8 ;;
    Linux-x86_64) name=salivo-sdk-$SEED_VERSION-linux-x64.tar.gz; exe=; sha=54620a906f467d81b5dcd97e258dcc5f1cda6f616d61ee23986b8ac444ff0f7c ;;
    Linux-aarch64) name=salivo-sdk-$SEED_VERSION-linux-arm64.tar.gz; exe=; sha=69c2ada53011f737cf18bc8c1aa35bb9a9188c4a0017c8f5f40641cbecc49211 ;;
    MINGW*|MSYS*) name=salivo-sdk-$SEED_VERSION-windows-x64.zip; exe=.exe; sha=4bbd26970af74fef2f2ca9f5e50fd3e3e190d4e39c1a067b98729e46ec404d58 ;;
    *) echo "ci_seed: no released SDK for $(uname -s) $(uname -m)" >&2; exit 1 ;;
esac
native() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s' "$1"; fi; }
if [ ! -d "$out/sdk" ]; then
    curl -fsSL --retry 3 -o "$out/$name" "https://github.com/Serion89/Salivo/releases/download/v$SEED_VERSION/$name"
    # the seed compiles the release: only the exact published file is accepted
    if command -v sha256sum >/dev/null 2>&1; then got=$(sha256sum < "$out/$name"); else got=$(shasum -a 256 < "$out/$name"); fi
    [ "${got%% *}" = "$sha" ] || { echo "ci_seed: $name has sha256 ${got%% *}, expected $sha" >&2; exit 1; }
    mkdir -p "$out/sdk"
    case "$name" in *.zip) unzip -q "$out/$name" -d "$out/sdk" ;; *) tar xzf "$out/$name" -C "$out/sdk" ;; esac
fi
old=$(find "$out/sdk" -type f -name "salivoc$exe" | head -n 1)
[ -n "$old" ] || { echo "ci_seed: no salivoc in $name" >&2; exit 1; }
chmod +x "$old"
rm -rf "$out/std"; cp -R "$root/std" "$out/std"
find "$out/std" -name '*.sal' -exec perl -pi -e 's/\btotal func\b/func/' {} +
export SALIVO_STAGE3_DIR=$(native "$root/compiler/stage3") SALIVO_STD_DIR=$(native "$out/std")
export SALIVO_BOOTSTRAP_SELF=$(native "$old") SALIVO_BOOTSTRAP_OUTPUT=$(native "$out")/salivoc_seed$exe SALIVO_OPT=1
"$old" > "$out/seed.log" 2>&1 || { tail -n 30 "$out/seed.log" >&2; exit 1; }
[ -x "$out/salivoc_seed$exe" ] || { tail -n 30 "$out/seed.log" >&2; exit 1; }
native "$out/salivoc_seed$exe"; echo
