#!/bin/sh
# Rebuilds the C runtime objects of a Linux sysroot from this tree's C sources, the way a compiler with runtime
# modules builds them (-DSALIVO_RT_MODULES: the C bodies ported to std/runtime are left out, D8.16).
# Docker Desktop must be running.
# usage: sh tests/runtime_feat/build_sysroot.sh [x64|a64] [TREE]   (TREE defaults to this checkout)
# The objects land in TREE/target/<arch>/ and TREE/target/<arch>/sysroot/. A compiler without runtime modules
# (an older installed salivoc) needs the objects built without -DSALIVO_RT_MODULES instead.
A=${1:-x64}
T=${2:-$(cd "$(dirname "$0")/../.." && pwd)}
if [ "$A" = a64 ]; then P=linux/arm64; I=kiln-a64:1; else P=linux/amd64; I=kiln-x64:1; fi
cat > /tmp/p8_build_rt.sh <<EOS
set -e
D=""
for n in rtpanic salivo_alloc salivo_alloc_zeroed salivo_deallocate salivo_get_active_allocations salivo_is_allocated salivo_reallocate salivo_string_new salivo_system; do D="\$D -D\$n=salivo_crt_\$n"; done
F="-O2 -w -fno-strict-aliasing -ffunction-sections -fdata-sections -DSALIVO_RT_MODULES \$D"
S=/w/crates/salivo_backend/src
cd /w/target/$A
for n in task net sys db sqlite aio; do clang \$F -c \$S/salivo_\${n}_runtime.c -o stage3_\${n}_runtime.o; cp stage3_\${n}_runtime.o sysroot/; done
clang \$F -c /w/compiler/stage3/runtime_shims.c -o stage3_runtime_shims.o; cp stage3_runtime_shims.o sysroot/
ls -la sysroot/stage3_task_runtime.o sysroot/stage3_net_runtime.o sysroot/stage3_sys_runtime.o sysroot/stage3_db_runtime.o sysroot/stage3_sqlite_runtime.o
EOS
MSYS_NO_PATHCONV=1 docker run --rm --platform $P -v "$(cygpath -w "$T"):/w" -v "$(cygpath -w /tmp/p8_build_rt.sh):/b.sh" $I sh /b.sh
