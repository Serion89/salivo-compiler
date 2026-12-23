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
SEED_VERSION=1.2.32
out=${1:?usage: ci_seed.sh OUT_DIR}
mkdir -p "$out"; out=$(cd "$out" && pwd)
case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) name=salivo-sdk-$SEED_VERSION-macos-arm64.tar.gz; exe=; sha=65658f4d9615e71a2d30be35e1837f249e3838fcfd8ade1e3aeb153f9923abbc ;;
    Linux-x86_64) name=salivo-sdk-$SEED_VERSION-linux-x64.tar.gz; exe=; sha=2f55116d3dbd46a206140d4ccacf873a2d91dc4bb00f0733977105445e20f328 ;;
    Linux-aarch64) name=salivo-sdk-$SEED_VERSION-linux-arm64.tar.gz; exe=; sha=75062f46c6c89266d17000d02349177a1abb24bdaff565160e8a234610b53f3d ;;
    MINGW*|MSYS*) name=salivo-sdk-$SEED_VERSION-windows-x64.zip; exe=.exe; sha=211f6fba62839ecdc4247ddaa197ecc817bf4dcb0f9937850dfb2d0264493e77 ;;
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
