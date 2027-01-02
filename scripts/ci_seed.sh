#!/usr/bin/env bash
# SPDX-License-Identifier: FSL-1.1-ALv2
# Fetches the Stage 3 compiler a CI machine starts its bootstrap from, and prints its path on the last line.
#
#   bash scripts/ci_seed.sh OUT_DIR
#
# A runner has no Salivo installed, and the Rust pipeline does not build compiler/stage3. The seed is the compiler of
# the released SDK. `sf bootstrap` builds every generation from the tree, and its freeze gates require them to be
# identical, so nothing of the released compiler is left in what ships.
#
# After a release, set SEED_VERSION and the four checksums (SHA256SUMS.txt of that release). An older seed fails as
# soon as compiler/stage3 or std uses a language feature that it does not know.
set -euo pipefail
SEED_VERSION=1.3.35
out=${1:?usage: ci_seed.sh OUT_DIR}
mkdir -p "$out"; out=$(cd "$out" && pwd)
case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) name=salivo-sdk-$SEED_VERSION-macos-arm64.tar.gz; exe=; sha=0249eb1fe099225865f80c4a7392df91331398b6942a9f387daba7525edbcb29 ;;
    Linux-x86_64) name=salivo-sdk-$SEED_VERSION-linux-x64.tar.gz; exe=; sha=5c8090b68f165c1b54f87ce4b12f122c636c69e03ef64aa8b12e7a3d385c1551 ;;
    Linux-aarch64) name=salivo-sdk-$SEED_VERSION-linux-arm64.tar.gz; exe=; sha=69b6b104ee8657ed0689690655620c1c47b0ffa923fcd45e0718e5ece8a52381 ;;
    MINGW*|MSYS*) name=salivo-sdk-$SEED_VERSION-windows-x64.zip; exe=.exe; sha=8a0df8b6e1bc763a73e028f060550b5f785f1cf7aa06802f9786342f398d91fb ;;
    *) echo "ci_seed: no released SDK for $(uname -s) $(uname -m)" >&2; exit 1 ;;
esac
native() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s' "$1"; fi; }
if [ ! -d "$out/sdk" ]; then
    curl -fsSL --retry 3 -o "$out/$name" "https://github.com/Serion89/Salivo/releases/download/v$SEED_VERSION/$name"
    # the seed compiles the release: only the exact published file is accepted
    if command -v sha256sum >/dev/null 2>&1; then got=$(sha256sum < "$out/$name"); else got=$(shasum -a 256 < "$out/$name"); fi
    [ "${got%% *}" = "$sha" ] || { echo "ci_seed: $name has sha256 ${got%% *}, expected $sha" >&2; exit 1; }
    mkdir -p "$out/sdk"
    # Windows' own tar reads zip files; the runner's Git Bash has no unzip
    case "$name" in *.zip) "$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" -xf "$(native "$out/$name")" -C "$(native "$out/sdk")" ;; *) tar xzf "$out/$name" -C "$out/sdk" ;; esac
fi
seed=$(find "$out/sdk" -type f -name "salivoc$exe" | head -n 1)
[ -n "$seed" ] || { echo "ci_seed: no salivoc in $name" >&2; exit 1; }
chmod +x "$seed"
printf '%s\n' "$(native "$seed")"
