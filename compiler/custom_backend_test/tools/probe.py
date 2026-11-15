# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""The phase 4 debugger probe: three Salivo frames, then an access violation (a read of address 0)
in the innermost one. The source lives here, not as a .sal file, because a directory build of the
sandbox compiles every .sal file under it.

    python compiler/custom_backend_test/tools/probe.py OUT.sal   (writes the probe source)
"""
import sys

SOURCE = """module main;

><salivo.std.core::{outln};
><salivo.std.mem::{readi64};

func probeInner(addr: int) -> int {
    let v = readi64(addr, 0);
    return v + 1;
}

func probeMiddle(addr: int) -> int {
    let r = probeInner(addr);
    return r * 2;
}

func probeOuter(addr: int) -> int {
    let r = probeMiddle(addr);
    return r - 3;
}

func main() -> int {
    outln("probe start");
    let r = probeOuter(0);
    outln($"{r}");
    return 0;
}
"""

# the frames a debugger must show, innermost first, and the source line each one is stopped at
FRAMES = [("probeInner", 7), ("probeMiddle", 12), ("probeOuter", 17), ("main", 23)]


def write(path):
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(SOURCE)


if __name__ == "__main__":
    write(sys.argv[1])
