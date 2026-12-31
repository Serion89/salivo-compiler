# SPDX-License-Identifier: FSL-1.1-ALv2
"""Writes lir_tests/*.lir and lir_tests/bad/*.lir (canonical LIR text, expectations in comments).

Expected values are computed here in Python, independently of the Salivo interpreter.
Regenerate after editing: python compiler/custom_backend_test/tools/gen_lir_tests.py
"""
import os
import struct

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "lir_tests")
BAD = os.path.join(OUT, "bad")
os.makedirs(BAD, exist_ok=True)

M64 = (1 << 64) - 1


def s64(x):
    x &= M64
    return x - (1 << 64) if x >> 63 else x


def sN(x, n):
    x &= (1 << n) - 1
    return x - (1 << n) if x >> (n - 1) else x


def f64bits(x):
    return s64(struct.unpack("<q", struct.pack("<d", x))[0])


def f32bits(x):
    return struct.unpack("<i", struct.pack("<f", x))[0]


def f32(x):
    return struct.unpack("<f", struct.pack("<f", x))[0]


def hexbits(v):
    return "0x%x" % (v & M64)


EXT = {
    "i": "extern @print_i64(i64) -> void",
    "c": "extern @print_char(i64) -> void",
    "s": "extern @print_str(ptr) -> void",
    "m": "extern @malloc(i64) -> ptr",
    "x": "extern @exit(i64) -> void",
}


def write(name, body, out=None, exit=0, trap=None, ext="ic", globals_=""):
    lines = []
    if trap:
        lines.append("; trap: " + trap)
    else:
        lines.append("; exit: %d" % exit)
    for o in out or []:
        lines.append("; out: " + str(o))
    text = "\n".join(lines) + "\n"
    if ext:
        text += "".join(EXT[k] + "\n" for k in ext) + "\n"
    if globals_:
        text += globals_.strip("\n") + "\n\n"
    text += body.strip("\n") + "\n"
    open(os.path.join(OUT, name + ".lir"), "w", newline="\n").write(text)


def bad(name, code, body):
    open(os.path.join(BAD, name + ".lir"), "w", newline="\n").write("; error: %s\n" % code + body.strip("\n") + "\n")


NL = """func @nl() -> void {
b0:
  v0 = iconst.i64 10
  call.void @print_char(v0)
  ret
}"""


def printer(vals):
    """Body lines printing each vreg in vals followed by a newline."""
    return "".join("  call.void @print_i64(%s)\n  call.void @nl()\n" % v for v in vals)


def main_fn(body, ret="v0r", slots=""):
    return "func export @main() -> i64 {\n" + slots + "b0:\n" + body + "  %s = iconst.i64 0\n  ret %s\n}" % (ret, ret)


def prog(body, slots=""):
    """main that runs body (which must not define v999), returns 0, plus @nl."""
    return NL + "\n\nfunc export @main() -> i64 {\n" + slots + "b0:\n" + body + "  v999 = iconst.i64 0\n  ret v999\n}"


# ---------------------------------------------------------------- valid programs
write("t01_ret_const", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 42
  ret v0
}""", exit=42, ext="")

# smoke test of every text form
write("t02_smoke_all", """func @add(i64, i64) -> i64 {
b0(v0: i64, v1: i64):
  v2 = add.i64 v0, v1
  ret v2
}

func export @main() -> i64 {
  slot s0 32 align 8
b0:
  v0 = iconst.i64 3
  v1 = iconst.i64 4
  v2 = call.i64 @add(v0, v1) [nounwind]
  v3 = icmp.slt.i64 v0, v1
  v4 = addr s0
  store.i64 v2, v4, 8
  v5 = load.i64 v4, 8
  cbr v3, b1(v5), b2
b1(v6: i64):
  call.void @print_i64(v6)
  switch.i64 v6, b2 [7: b3, -1: b2]
b2:
  trap
b3:
  v7 = fconst.f64 0x4045000000000000
  v8 = fptosi.i64 v7
  v9 = gep v4, v0, 8, -16
  v10 = atomic.cas.i64 v9, v0, v1
  v11 = iconst.i8 0
  memset v4, v11, v0
  v12 = add.i64 v6, v8
  ret v12
}""", out=["7"], exit=49, ext="i", globals_="""global @msg rodata align 1 = x:68690a00
global @tab data align 8 = p:@msg p:@main+8 z:16 x:0102""")

a, b = 1000003, 77
vals = [a + b, a - b, a * b, a // b, a % b]
write("t03_arith_basic", prog("""  v0 = iconst.i64 1000003
  v1 = iconst.i64 77
  v2 = add.i64 v0, v1
  v3 = sub.i64 v0, v1
  v4 = mul.i64 v0, v1
  v5 = sdiv.i64 v0, v1
  v6 = srem.i64 v0, v1
""" + printer(["v2", "v3", "v4", "v5", "v6"])), out=vals)

MAX, MIN = (1 << 63) - 1, -(1 << 63)
write("t04_wrap_i64", prog("""  v0 = iconst.i64 9223372036854775807
  v1 = iconst.i64 1
  v2 = add.i64 v0, v1
  v3 = iconst.i64 -9223372036854775808
  v4 = sub.i64 v3, v1
  v5 = iconst.i64 3
  v6 = mul.i64 v0, v5
  v7 = neg.i64 v3
""" + printer(["v2", "v4", "v6", "v7"])), out=[s64(MAX + 1), s64(MIN - 1), s64(MAX * 3), s64(-MIN)])

write("t05_wrap_i32", prog("""  v0 = iconst.i32 2147483647
  v1 = iconst.i32 1
  v2 = add.i32 v0, v1
  v3 = iconst.i32 65536
  v4 = mul.i32 v3, v3
  v5 = iconst.i32 -2147483648
  v6 = sub.i32 v5, v1
  v7 = sext.i64 v2
  v8 = sext.i64 v4
  v9 = sext.i64 v6
""" + printer(["v7", "v8", "v9"])), out=[sN(2**31, 32), sN(2**32, 32), sN(-2**31 - 1, 32)])

write("t06_wrap_i8_i16", prog("""  v0 = iconst.i8 127
  v1 = iconst.i8 1
  v2 = add.i8 v0, v1
  v3 = iconst.i16 -32768
  v4 = iconst.i16 1
  v5 = sub.i16 v3, v4
  v6 = iconst.i8 16
  v7 = mul.i8 v6, v6
  v8 = sext.i64 v2
  v9 = sext.i64 v5
  v10 = sext.i64 v7
""" + printer(["v8", "v9", "v10"])), out=[-128, 32767, 0])

write("t07_unsigned_divrem", prog("""  v0 = iconst.i64 -1
  v1 = iconst.i64 3
  v2 = udiv.i64 v0, v1
  v3 = iconst.i64 10
  v4 = urem.i64 v0, v3
  v5 = iconst.i32 -1
  v6 = iconst.i32 2
  v7 = udiv.i32 v5, v6
  v8 = sext.i64 v7
  v9 = iconst.i64 -9223372036854775808
  v10 = iconst.i64 -3
  v11 = udiv.i64 v9, v10
  v12 = urem.i64 v9, v10
""" + printer(["v2", "v4", "v8", "v11", "v12"])),
    out=[M64 // 3, M64 % 10, 0x7FFFFFFF, (1 << 63) // (M64 - 2), s64((1 << 63) % (M64 - 2))])

write("t08_signed_divrem", prog("""  v0 = iconst.i64 -7
  v1 = iconst.i64 2
  v2 = sdiv.i64 v0, v1
  v3 = srem.i64 v0, v1
  v4 = iconst.i64 7
  v5 = iconst.i64 -2
  v6 = sdiv.i64 v4, v5
  v7 = srem.i64 v4, v5
""" + printer(["v2", "v3", "v6", "v7"])), out=[-3, -1, -3, 1])

write("t09_shifts", prog("""  v0 = iconst.i64 1
  v1 = iconst.i64 63
  v2 = shl.i64 v0, v1
  v3 = iconst.i64 -1
  v4 = iconst.i64 60
  v5 = lshr.i64 v3, v4
  v6 = iconst.i64 -16
  v7 = iconst.i64 2
  v8 = ashr.i64 v6, v7
  v9 = iconst.i64 65
  v10 = shl.i64 v0, v9
  v11 = iconst.i32 1
  v12 = iconst.i32 31
  v13 = shl.i32 v11, v12
  v14 = iconst.i32 -1
  v15 = iconst.i32 28
  v16 = lshr.i32 v14, v15
  v17 = sext.i64 v13
  v18 = sext.i64 v16
""" + printer(["v2", "v5", "v8", "v10", "v17", "v18"])), out=[MIN, 15, -4, 2, -2**31, 15])

x, y = 0x0F0F_1234, 0x00FF_0F0F
write("t10_logic", prog("""  v0 = iconst.i64 %d
  v1 = iconst.i64 %d
  v2 = and.i64 v0, v1
  v3 = or.i64 v0, v1
  v4 = xor.i64 v0, v1
  v5 = not.i64 v0
  v6 = neg.i64 v1
""" % (x, y) + printer(["v2", "v3", "v4", "v5", "v6"])), out=[x & y, x | y, x ^ y, ~x, -y])


def cmp_prog(ty, a, b, preds):
    body = "  v0 = iconst.%s %d\n  v1 = iconst.%s %d\n" % (ty, a, ty, b)
    n = 2
    names = []
    for p in preds:
        body += "  v%d = icmp.%s.%s v0, v1\n  v%d = zext.i64 v%d\n" % (n, p, ty, n + 1, n)
        names.append("v%d" % (n + 1))
        n += 2
    return prog(body + printer(names))


preds = ["eq", "ne", "slt", "sle", "sgt", "sge", "ult", "ule", "ugt", "uge"]


def cmp_expect(a, b, bits):
    ua, ub = a & ((1 << bits) - 1), b & ((1 << bits) - 1)
    r = [a == b, a != b, a < b, a <= b, a > b, a >= b, ua < ub, ua <= ub, ua > ub, ua >= ub]
    return [int(v) for v in r]


write("t11_icmp_i64", cmp_prog("i64", -1, 1, preds), out=cmp_expect(-1, 1, 64))
write("t12_icmp_i8", cmp_prog("i8", -128, 127, preds), out=cmp_expect(-128, 127, 8))
write("t13_icmp_equal", cmp_prog("i32", 5, 5, preds), out=cmp_expect(5, 5, 32))

write("t14_select", prog("""  v0 = iconst.i64 10
  v1 = iconst.i64 20
  v2 = icmp.sgt.i64 v0, v1
  v3 = select.i64 v2, v0, v1
  v4 = icmp.slt.i64 v0, v1
  v5 = select.i64 v4, v0, v1
""" + printer(["v3", "v5"])), out=[20, 10])

write("t15_chk_overflow", prog("""  v0 = iconst.i64 9223372036854775807
  v1 = iconst.i64 1
  v2 = chk.sadd.i64 v0, v1
  v3 = iconst.i64 2
  v4 = chk.sadd.i64 v1, v3
  v5 = iconst.i64 -9223372036854775808
  v6 = chk.ssub.i64 v5, v1
  v7 = iconst.i64 4294967296
  v8 = chk.smul.i64 v7, v7
  v9 = iconst.i64 -1
  v10 = chk.smul.i64 v9, v5
  v11 = iconst.i32 65536
  v12 = iconst.i32 32768
  v13 = chk.smul.i32 v11, v12
  v14 = iconst.i32 32767
  v15 = chk.smul.i32 v11, v14
  v16 = zext.i64 v2
  v17 = zext.i64 v4
  v18 = zext.i64 v6
  v19 = zext.i64 v8
  v20 = zext.i64 v10
  v21 = zext.i64 v13
  v22 = zext.i64 v15
""" + printer(["v16", "v17", "v18", "v19", "v20", "v21", "v22"])), out=[1, 0, 1, 1, 1, 1, 0])

write("t16_ext_trunc", prog("""  v0 = iconst.i8 -1
  v1 = zext.i64 v0
  v2 = sext.i64 v0
  v3 = iconst.i64 300
  v4 = trunc.i8 v3
  v5 = sext.i64 v4
  v6 = iconst.i64 4294967301
  v7 = trunc.i32 v6
  v8 = sext.i64 v7
  v9 = iconst.i1 1
  v10 = zext.i64 v9
  v11 = sext.i64 v9
  v12 = iconst.i16 -2
  v13 = zext.i32 v12
  v14 = zext.i64 v13
""" + printer(["v1", "v2", "v5", "v8", "v10", "v11", "v14"])), out=[255, -1, 44, 5, 1, -1, 65534])

write("t17_loop_sum", NL + """

func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  v1 = iconst.i64 0
  br b1(v0, v1)
b1(v2: i64, v3: i64):
  v4 = add.i64 v3, v2
  v5 = iconst.i64 1
  v6 = add.i64 v2, v5
  v7 = iconst.i64 100
  v8 = icmp.sle.i64 v6, v7
  cbr v8, b1(v6, v4), b2
b2:
  call.void @print_i64(v4)
  call.void @nl()
  v9 = iconst.i64 0
  ret v9
}""", out=[5050])

write("t18_factorial_rec", NL + """

func @fact(i64) -> i64 {
b0(v0: i64):
  v1 = iconst.i64 1
  v2 = icmp.sle.i64 v0, v1
  cbr v2, b1, b2
b1:
  ret v1
b2:
  v3 = sub.i64 v0, v1
  v4 = call.i64 @fact(v3)
  v5 = mul.i64 v0, v4
  ret v5
}

func export @main() -> i64 {
b0:
  v0 = iconst.i64 20
  v1 = call.i64 @fact(v0)
  call.void @print_i64(v1)
  call.void @nl()
  v2 = iconst.i64 0
  ret v2
}""", out=[2432902008176640000])

fa, fb = 0, 1
for _ in range(90):
    fa, fb = fb, fa + fb
write("t19_fib_iter", NL + """

func export @main() -> i64 {
b0:
  v0 = iconst.i64 0
  v1 = iconst.i64 1
  v2 = iconst.i64 0
  br b1(v0, v1, v2)
b1(v3: i64, v4: i64, v5: i64):
  v6 = iconst.i64 90
  v7 = icmp.slt.i64 v5, v6
  cbr v7, b2, b3
b2:
  v8 = add.i64 v3, v4
  v9 = iconst.i64 1
  v10 = add.i64 v5, v9
  br b1(v4, v8, v10)
b3:
  call.void @print_i64(v3)
  call.void @nl()
  ret v0
}""", out=[fa])

write("t20_gcd", NL + """

func @gcd(i64, i64) -> i64 {
b0(v0: i64, v1: i64):
  v2 = iconst.i64 0
  v3 = icmp.eq.i64 v1, v2
  cbr v3, b1, b2
b1:
  ret v0
b2:
  v4 = srem.i64 v0, v1
  v5 = call.i64 @gcd(v1, v4)
  ret v5
}

func export @main() -> i64 {
b0:
  v0 = iconst.i64 1071
  v1 = iconst.i64 462
  v2 = call.i64 @gcd(v0, v1)
  call.void @print_i64(v2)
  call.void @nl()
  ret v2
}""", out=[21], exit=21)

n, steps = 27, 0
while n != 1:
    n = n // 2 if n % 2 == 0 else 3 * n + 1
    steps += 1
write("t21_collatz", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 27
  v1 = iconst.i64 0
  br b1(v0, v1)
b1(v2: i64, v3: i64):
  v4 = iconst.i64 1
  v5 = icmp.eq.i64 v2, v4
  cbr v5, b4, b2
b2:
  v6 = iconst.i64 2
  v7 = srem.i64 v2, v6
  v8 = iconst.i64 0
  v9 = icmp.eq.i64 v7, v8
  v10 = sdiv.i64 v2, v6
  v11 = iconst.i64 3
  v12 = mul.i64 v2, v11
  v13 = add.i64 v12, v4
  v14 = select.i64 v9, v10, v13
  v15 = add.i64 v3, v4
  br b1(v14, v15)
b4:
  ret v3
}""", exit=steps, ext="")

write("t22_switch", NL + """

func @classify(i64) -> i64 {
b0(v0: i64):
  switch.i64 v0, b3 [1: b1, 2: b2, 100: b2]
b1:
  v1 = iconst.i64 10
  ret v1
b2:
  v2 = iconst.i64 20
  ret v2
b3:
  v3 = iconst.i64 -1
  ret v3
}

func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  v1 = call.i64 @classify(v0)
  v2 = iconst.i64 2
  v3 = call.i64 @classify(v2)
  v4 = iconst.i64 100
  v5 = call.i64 @classify(v4)
  v6 = iconst.i64 7
  v7 = call.i64 @classify(v6)
""" + printer(["v1", "v3", "v5", "v7"]) + """  v8 = iconst.i64 0
  ret v8
}""", out=[10, 20, 20, -1])

write("t23_slot_widths", prog("""  v0 = addr s0
  v1 = iconst.i32 287454020
  store.i32 v1, v0, 0
  v2 = load.i8 v0, 0
  v3 = load.i16 v0, 2
  v4 = load.i32 v0, 0
  v5 = sext.i64 v2
  v6 = sext.i64 v3
  v7 = sext.i64 v4
  v8 = iconst.i64 -2
  store.i64 v8, v0, 8
  v9 = load.i8 v0, 15
  v10 = sext.i64 v9
""" + printer(["v5", "v6", "v7", "v10"]), slots="  slot s0 16 align 8\n"), out=[0x44, 0x1122, 0x11223344, -1])

write("t24_global_data", prog("""  v0 = addr @nums
  v1 = load.i64 v0, 0
  v2 = load.i64 v0, 8
  v3 = load.i32 v0, 16
  v4 = sext.i64 v3
  v5 = addr @counter
  v6 = load.i64 v5, 0
  v7 = iconst.i64 5
  v8 = add.i64 v6, v7
  store.i64 v8, v5, 0
  v9 = load.i64 v5, 0
""" + printer(["v1", "v2", "v4", "v9"])), out=[1, 256, -1, 5],
    globals_="""global @nums rodata align 8 = x:01 z:8 x:01 z:6 x:ffffffff
global @counter bss align 8 = z:8""")

write("t25_global_reloc", prog("""  v0 = addr @table
  v1 = load.ptr v0, 8
  v2 = load.i64 v1, 0
  v3 = load.ptr v0, 0
  v4 = load.i64 v3, 8
""" + printer(["v2", "v4"])), out=[77, 99],
    globals_="""global @a data align 8 = x:4d z:15
global @b data align 8 = x:0b z:7 x:63 z:7
global @table data align 8 = p:@b p:@a""")

write("t26_gep_array", NL + """

func export @main() -> i64 {
  slot s0 80 align 8
b0:
  v0 = addr s0
  v1 = iconst.i64 0
  br b1(v1)
b1(v2: i64):
  v3 = mul.i64 v2, v2
  v4 = gep v0, v2, 8, 0
  store.i64 v3, v4, 0
  v5 = iconst.i64 1
  v6 = add.i64 v2, v5
  v7 = iconst.i64 10
  v8 = icmp.slt.i64 v6, v7
  cbr v8, b1(v6), b2(v1, v1)
b2(v9: i64, v10: i64):
  v11 = gep v0, v9, 8, 0
  v12 = load.i64 v11, 0
  v13 = add.i64 v10, v12
  v14 = iconst.i64 1
  v15 = add.i64 v9, v14
  v16 = iconst.i64 10
  v17 = icmp.slt.i64 v15, v16
  cbr v17, b2(v15, v13), b3
b3:
  call.void @print_i64(v13)
  call.void @nl()
  ret v1
}""", out=[sum(i * i for i in range(10))])

write("t27_memset_memcpy", prog("""  v0 = addr s0
  v1 = iconst.i8 -85
  v2 = iconst.i64 8
  memset v0, v1, v2
  v3 = load.i64 v0, 0
  v4 = addr s1
  memcpy v4, v0, v2
  v5 = load.i64 v4, 0
  v6 = iconst.i64 4
  v7 = iconst.i8 0
  memset v4, v7, v6
  v8 = load.i64 v4, 0
""" + printer(["v3", "v5", "v8"]), slots="  slot s0 8 align 8\n  slot s1 8 align 8\n"),
    out=[s64(0xABABABABABABABAB), s64(0xABABABABABABABAB), s64(0xABABABAB00000000)])

write("t28_memmove_overlap", prog("""  v0 = addr s0
  v1 = iconst.i64 72623859790382856
  store.i64 v1, v0, 0
  v2 = iconst.i64 1
  v3 = gep v0, v2, 1, 0
  v4 = iconst.i64 6
  memmove v3, v0, v4
  v5 = load.i64 v0, 0
""" + printer(["v5"]), slots="  slot s0 16 align 8\n"),
    out=[s64(int.from_bytes(bytes([8, 8, 7, 6, 5, 4, 3, 1]), "little"))])

write("t29_atomics", prog("""  v0 = addr s0
  v1 = iconst.i64 10
  atomic.store.i64 v1, v0
  v2 = iconst.i64 5
  v3 = atomic.add.i64 v0, v2
  v4 = atomic.load.i64 v0
  v5 = iconst.i64 15
  v6 = iconst.i64 100
  v7 = atomic.cas.i64 v0, v5, v6
  v8 = atomic.cas.i64 v0, v5, v1
  v9 = atomic.xchg.i64 v0, v2
  v10 = atomic.load.i64 v0
  fence
""" + printer(["v3", "v4", "v7", "v8", "v9", "v10"]), slots="  slot s0 8 align 8\n"), out=[10, 15, 15, 100, 100, 5])

# the narrow types and the logical operations: what was there before, and what is there after the last one
narrow = ""
want = []
for q, (t, b) in enumerate((("i8", 8), ("i16", 16), ("i32", 32), ("i64", 64))):
    v = "v%d" % (20 * q)
    n = lambda k: "v%d" % (20 * q + k)
    narrow += """  %s = addr s%d
  %s = iconst.%s 90
  %s = iconst.%s -4
  %s = iconst.%s 51
  %s = iconst.%s 7
  atomic.store.%s %s, %s
""" % (n(0), q, n(1), t, n(2), t, n(3), t, n(4), t, t, n(1), n(0))
    x = 90
    for k, (op, r, c) in enumerate((("and", 2, -4), ("xor", 3, 51), ("or", 4, 7), ("add", 2, -4), ("xchg", 3, 51), ("xor", 2, -4))):
        narrow += "  %s = atomic.%s.%s %s, %s\n" % (n(5 + k), op, t, n(0), n(r))
        want.append(x)
        x = {"and": x & c, "xor": x ^ c, "or": x | c, "add": x + c, "xchg": c}[op]
    narrow += "  %s = atomic.cas.%s %s, %s, %s\n  %s = atomic.cas.%s %s, %s, %s\n  %s = atomic.load.%s %s\n" % (n(11), t, n(0), n(1), n(3), n(12), t, n(0), n(11), n(4), n(13), t, n(0))
    want += [x, x, 7]
    if t != "i64":
        for k in range(5, 14):
            narrow += "  v%d = sext.i64 %s\n" % (100 + 20 * q + k, n(k))
shown = ["v%d" % ((100 if q < 3 else 0) + 20 * q + k) for q in range(4) for k in range(5, 14)]
write("t56_atomics_narrow", prog(narrow + printer(shown), slots="".join("  slot s%d 8 align 8\n" % q for q in range(4))), out=want)

write("t30_call_ind", NL + """

func @double(i64) -> i64 {
b0(v0: i64):
  v1 = add.i64 v0, v0
  ret v1
}

func @square(i64) -> i64 {
b0(v0: i64):
  v1 = mul.i64 v0, v0
  ret v1
}

func export @main() -> i64 {
b0:
  v0 = addr @double
  v1 = addr @square
  v2 = iconst.i64 9
  v3 = call_ind.i64 v0(v2)
  v4 = call_ind.i64 v1(v2)
""" + printer(["v3", "v4"]) + """  v5 = iconst.i64 0
  ret v5
}""", out=[18, 81])

write("t31_mutual_recursion", """func @even(i64) -> i64 {
b0(v0: i64):
  v1 = iconst.i64 0
  v2 = icmp.eq.i64 v0, v1
  cbr v2, b1, b2
b1:
  v3 = iconst.i64 1
  ret v3
b2:
  v4 = iconst.i64 1
  v5 = sub.i64 v0, v4
  v6 = call.i64 @odd(v5)
  ret v6
}

func @odd(i64) -> i64 {
b0(v0: i64):
  v1 = iconst.i64 0
  v2 = icmp.eq.i64 v0, v1
  cbr v2, b1, b2
b1:
  ret v1
b2:
  v3 = iconst.i64 1
  v4 = sub.i64 v0, v3
  v5 = call.i64 @even(v4)
  ret v5
}

func export @main() -> i64 {
b0:
  v0 = iconst.i64 101
  v1 = call.i64 @odd(v0)
  v2 = iconst.i64 10
  v3 = mul.i64 v1, v2
  v4 = call.i64 @even(v2)
  v5 = add.i64 v3, v4
  ret v5
}""", exit=11, ext="")

write("t32_print_str", """func export @main() -> i64 {
b0:
  v0 = addr @msg
  call.void @print_str(v0)
  v1 = iconst.i64 0
  ret v1
}""", out=["hello, lir"], ext="s", globals_="global @msg rodata align 1 = x:68656c6c6f2c206c69720a00")

write("t33_heap_list", NL + """

func export @main() -> i64 {
b0:
  v0 = iconst.i64 0
  v1 = iconst.i64 1
  v30 = iconst.ptr 0
  br b1(v1, v30)
b1(v2: i64, v3: ptr):
  v4 = iconst.i64 16
  v5 = call.ptr @malloc(v4)
  store.i64 v2, v5, 0
  store.ptr v3, v5, 8
  v6 = iconst.i64 1
  v7 = add.i64 v2, v6
  v8 = iconst.i64 10
  v9 = icmp.sle.i64 v7, v8
  cbr v9, b1(v7, v5), b2(v5, v0)
b2(v10: ptr, v11: i64):
  v12 = load.i64 v10, 0
  v13 = add.i64 v11, v12
  v14 = load.ptr v10, 8
  v16 = icmp.eq.ptr v14, v30
  cbr v16, b3, b2(v14, v13)
b3:
  call.void @print_i64(v13)
  call.void @nl()
  ret v0
}""", out=[55], ext="icm")

write("t34_tls_global", prog("""  v0 = tls_addr @tcount
  v1 = load.i64 v0, 0
  v2 = iconst.i64 41
  v3 = add.i64 v1, v2
  store.i64 v3, v0, 0
  v4 = tls_addr @tcount
  v5 = load.i64 v4, 0
""" + printer(["v5"])), out=[42], globals_="global @tcount tls align 8 = x:01 z:7")

fa_, fb_ = 1.5, 2.25
write("t35_f64_arith", prog("""  v0 = fconst.f64 %s
  v1 = fconst.f64 %s
  v2 = fadd.f64 v0, v1
  v3 = fsub.f64 v0, v1
  v4 = fmul.f64 v0, v1
  v5 = fdiv.f64 v0, v1
  v6 = bitcast.i64 v2
  v7 = bitcast.i64 v3
  v8 = bitcast.i64 v4
  v9 = bitcast.i64 v5
""" % (hexbits(f64bits(fa_)), hexbits(f64bits(fb_))) + printer(["v6", "v7", "v8", "v9"])),
    out=[f64bits(fa_ + fb_), f64bits(fa_ - fb_), f64bits(fa_ * fb_), f64bits(fa_ / fb_)])

p1, p2 = f32(0.1), f32(0.2)
write("t36_f32_arith", prog("""  v0 = fconst.f32 %s
  v1 = fconst.f32 %s
  v2 = fadd.f32 v0, v1
  v3 = fmul.f32 v0, v1
  v4 = fdiv.f32 v0, v1
  v5 = bitcast.i32 v2
  v6 = bitcast.i32 v3
  v7 = bitcast.i32 v4
  v8 = sext.i64 v5
  v9 = sext.i64 v6
  v10 = sext.i64 v7
""" % (hex(f32bits(p1)), hex(f32bits(p2))) + printer(["v8", "v9", "v10"])),
    out=[f32bits(p1 + p2), f32bits(p1 * p2), f32bits(p1 / p2)])

fpreds = ["oeq", "one", "olt", "ole", "ogt", "oge", "uno", "une"]


def fcmp_prog(a_bits, b_bits):
    body = "  v0 = fconst.f64 %s\n  v1 = fconst.f64 %s\n" % (hexbits(a_bits), hexbits(b_bits))
    n, names = 2, []
    for p in fpreds:
        body += "  v%d = fcmp.%s.f64 v0, v1\n  v%d = zext.i64 v%d\n" % (n, p, n + 1, n)
        names.append("v%d" % (n + 1))
        n += 2
    return prog(body + printer(names))


NAN = 0x7FF8000000000000
write("t37_fcmp_nan", fcmp_prog(NAN, f64bits(1.0)), out=[0, 0, 0, 0, 0, 0, 1, 1])
write("t38_fcmp_order", fcmp_prog(f64bits(1.0), f64bits(2.0)), out=[0, 1, 1, 1, 0, 0, 0, 1])

write("t39_fp_int_convert", prog("""  v0 = iconst.i64 -3
  v1 = sitofp.f64 v0
  v2 = bitcast.i64 v1
  v3 = fconst.f64 %s
  v4 = fptosi.i64 v3
  v5 = fconst.f64 %s
  v6 = fptosi.i64 v5
  v7 = iconst.i64 -1
  v8 = uitofp.f64 v7
  v9 = bitcast.i64 v8
  v10 = fconst.f64 %s
  v11 = fptoui.i64 v10
  v12 = fptosi.i32 v3
  v13 = sext.i64 v12
""" % (hexbits(f64bits(3.99)), hexbits(f64bits(-3.99)), hexbits(f64bits(1.8e19))) + printer(["v2", "v4", "v6", "v9", "v11", "v13"])),
    out=[f64bits(-3.0), 3, -3, f64bits(float(M64)), s64(int(1.8e19)), 3])

third = f32(1.0 / 3.0)
write("t40_fpext_fptrunc", prog("""  v0 = fconst.f32 %s
  v1 = fpext.f64 v0
  v2 = bitcast.i64 v1
  v3 = fconst.f64 %s
  v4 = fptrunc.f32 v3
  v5 = bitcast.i32 v4
  v6 = sext.i64 v5
  v7 = fconst.f64 %s
  v8 = fptrunc.f32 v7
  v9 = bitcast.i32 v8
  v10 = sext.i64 v9
""" % (hex(f32bits(third)), hexbits(f64bits(0.1)), hexbits(f64bits(1e300))) + printer(["v2", "v6", "v10"])),
    out=[f64bits(third), f32bits(0.1), 0x7F800000])

write("t41_fsqrt_fneg", prog("""  v0 = fconst.f64 %s
  v1 = fsqrt.f64 v0
  v2 = bitcast.i64 v1
  v3 = fconst.f64 0x0
  v4 = fneg.f64 v3
  v5 = bitcast.i64 v4
""" % hexbits(f64bits(2.0)) + printer(["v2", "v5"])), out=[f64bits(2.0 ** 0.5), MIN])

write("t42_trap_div_zero", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  v1 = iconst.i64 0
  v2 = sdiv.i64 v0, v1
  ret v2
}""", trap="integer division by zero", ext="")

write("t43_trap_instruction", """func export @main() -> i64 {
b0:
  trap
}""", trap="trap instruction", ext="")

write("t44_trap_null_load", """func export @main() -> i64 {
b0:
  v0 = iconst.ptr 0
  v1 = load.i64 v0, 0
  ret v1
}""", trap="memory access out of bounds", ext="")

write("t45_exit_host", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 5
  call.void @print_i64(v0)
  v1 = iconst.i64 7
  call.void @exit(v1)
  v2 = iconst.i64 1
  ret v2
}""", out=["5"], exit=7, ext="ix")

write("t46_nested_loops", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 0
  br b1(v0, v0)
b1(v1: i64, v2: i64):
  br b2(v0, v2)
b2(v3: i64, v4: i64):
  v5 = mul.i64 v1, v3
  v6 = add.i64 v4, v5
  v7 = iconst.i64 1
  v8 = add.i64 v3, v7
  v9 = iconst.i64 10
  v10 = icmp.slt.i64 v8, v9
  cbr v10, b2(v8, v6), b3
b3:
  v11 = iconst.i64 1
  v12 = add.i64 v1, v11
  v13 = iconst.i64 10
  v14 = icmp.slt.i64 v12, v13
  cbr v14, b1(v12, v6), b4
b4:
  v15 = iconst.i64 100
  v16 = srem.i64 v6, v15
  ret v16
}""", exit=sum(i * j for i in range(10) for j in range(10)) % 100, ext="")

arr = [5, -2, 9, 0, 3, 3, -7, 1]
store_lines = "".join("  v%d = iconst.i64 %d\n  store.i64 v%d, v0, %d\n" % (100 + k, v, 100 + k, 8 * k) for k, v in enumerate(arr))
write("t47_bubble_sort", NL + """

func export @main() -> i64 {
  slot s0 64 align 8
b0:
  v0 = addr s0
""" + store_lines + """  v1 = iconst.i64 0
  v2 = iconst.i64 8
  br b1(v1)
b1(v3: i64):
  v4 = icmp.slt.i64 v3, v2
  cbr v4, b2(v1), b5(v1)
b2(v5: i64):
  v6 = iconst.i64 1
  v7 = add.i64 v5, v6
  v8 = icmp.slt.i64 v7, v2
  cbr v8, b3, b4
b3:
  v9 = gep v0, v5, 8, 0
  v10 = load.i64 v9, 0
  v11 = load.i64 v9, 8
  v12 = icmp.sgt.i64 v10, v11
  v13 = select.i64 v12, v11, v10
  v14 = select.i64 v12, v10, v11
  store.i64 v13, v9, 0
  store.i64 v14, v9, 8
  br b2(v7)
b4:
  v15 = iconst.i64 1
  v16 = add.i64 v3, v15
  br b1(v16)
b5(v17: i64):
  v18 = icmp.slt.i64 v17, v2
  cbr v18, b6, b7
b6:
  v19 = gep v0, v17, 8, 0
  v20 = load.i64 v19, 0
  call.void @print_i64(v20)
  call.void @nl()
  v21 = iconst.i64 1
  v22 = add.i64 v17, v21
  br b5(v22)
b7:
  ret v1
}""", out=sorted(arr))

N = 1000
primes = sum(1 for k in range(2, N) if all(k % d for d in range(2, int(k ** 0.5) + 1)))
write("t48_sieve", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1000
  v1 = call.ptr @malloc(v0)
  v2 = iconst.i8 1
  memset v1, v2, v0
  v3 = iconst.i64 2
  br b1(v3)
b1(v4: i64):
  v5 = mul.i64 v4, v4
  v6 = icmp.slt.i64 v5, v0
  cbr v6, b2, b5
b2:
  v7 = gep v1, v4, 1, 0
  v8 = load.i8 v7, 0
  v9 = iconst.i8 0
  v10 = icmp.eq.i8 v8, v9
  cbr v10, b4, b3(v5)
b3(v11: i64):
  v12 = icmp.slt.i64 v11, v0
  cbr v12, b6, b4
b6:
  v13 = gep v1, v11, 1, 0
  v14 = iconst.i8 0
  store.i8 v14, v13, 0
  v15 = add.i64 v11, v4
  br b3(v15)
b4:
  v16 = iconst.i64 1
  v17 = add.i64 v4, v16
  br b1(v17)
b5:
  v18 = iconst.i64 0
  br b7(v3, v18)
b7(v19: i64, v20: i64):
  v21 = icmp.slt.i64 v19, v0
  cbr v21, b8, b9
b8:
  v22 = gep v1, v19, 1, 0
  v23 = load.i8 v22, 0
  v24 = zext.i64 v23
  v25 = add.i64 v20, v24
  v26 = iconst.i64 1
  v27 = add.i64 v19, v26
  br b7(v27, v25)
b9:
  ret v20
}""", exit=primes, ext="m")

write("t49_string_reverse", """func export @main() -> i64 {
  slot s0 16 align 1
b0:
  v0 = addr @src
  v1 = addr s0
  v2 = iconst.i64 6
  v3 = iconst.i64 0
  br b1(v3)
b1(v4: i64):
  v5 = icmp.slt.i64 v4, v2
  cbr v5, b2, b3
b2:
  v6 = gep v0, v4, 1, 0
  v7 = load.i8 v6, 0
  v8 = iconst.i64 5
  v9 = sub.i64 v8, v4
  v10 = gep v1, v9, 1, 0
  store.i8 v7, v10, 0
  v11 = iconst.i64 1
  v12 = add.i64 v4, v11
  br b1(v12)
b3:
  v13 = iconst.i8 0
  store.i8 v13, v1, 6
  call.void @print_str(v1)
  ret v3
}""", out=["fedcba"], ext="s", globals_="global @src rodata align 1 = x:61626364656600")

write("t50_unreachable", """func export @main() -> i64 {
b0:
  unreachable
}""", trap="unreachable executed", ext="")

write("t51_sdiv_overflow", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 -9223372036854775808
  v1 = iconst.i64 -1
  v2 = sdiv.i64 v0, v1
  ret v2
}""", trap="integer division overflow", ext="")

write("t52_cbr_args_both", """func @max(i64, i64) -> i64 {
b0(v0: i64, v1: i64):
  v2 = icmp.sgt.i64 v0, v1
  cbr v2, b1(v0, v1), b1(v1, v0)
b1(v3: i64, v4: i64):
  v5 = sub.i64 v3, v4
  ret v5
}

func export @main() -> i64 {
b0:
  v0 = iconst.i64 3
  v1 = iconst.i64 10
  v2 = call.i64 @max(v0, v1)
  v3 = call.i64 @max(v1, v0)
  v4 = add.i64 v2, v3
  ret v4
}""", exit=14, ext="")

write("t53_clz_export", prog("""  v0 = iconst.i64 1
  v1 = clz.i64 v0
  v2 = iconst.i64 0
  v3 = clz.i64 v2
  v4 = iconst.i32 65535
  v5 = clz.i32 v4
  v6 = sext.i64 v5
  v7 = addr @shared
  v8 = load.i64 v7, 0
""" + printer(["v1", "v3", "v6", "v8"])), out=[63, 64, 16, 9], globals_="global export @shared data align 8 = x:09 z:7")

# (1 + 2^-30) (1 - 2^-30) = 1 - 2^-60, which a double cannot hold: one rounding keeps the rest
write("t55_fma", prog("""  v0 = fconst.f64 %s
  v1 = fconst.f64 %s
  v2 = fconst.f64 %s
  v3 = fma.f64 v0, v1, v2, 0
  v4 = bitcast.i64 v3
  v5 = fma.f64 v0, v1, v2, 1
  v6 = bitcast.i64 v5
  v7 = fconst.f64 %s
  v8 = fma.f64 v0, v1, v7, 2
  v9 = bitcast.i64 v8
  v10 = fma.f64 v0, v1, v2, 3
  v11 = bitcast.i64 v10
""" % tuple(hexbits(f64bits(x)) for x in (1 + 2.0 ** -30, 1 - 2.0 ** -30, -1.0, 1.0)) + printer(["v4", "v6", "v9", "v11"])),
    out=[f64bits(-(2.0 ** -60)), f64bits(-2.0), f64bits(-(2.0 ** -60)), f64bits(2.0 ** -60)])

# ---------------------------------------------------------------- malformed programs
bad("b01_missing_brace", "LIR001", """func export @main() -> i64
b0:
  v0 = iconst.i64 1
  ret v0
}""")
bad("b02_unknown_opcode", "LIR002", """func export @main() -> i64 {
b0:
  v0 = frobnicate.i64 1
  ret v0
}""")
bad("b03_defined_twice", "LIR003", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  v0 = iconst.i64 2
  ret v0
}""")
bad("b04_undefined_use", "LIR004", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  v1 = add.i64 v0, v7
  ret v1
}""")
bad("b05_use_before_def", "LIR005", """func export @main() -> i64 {
b0:
  v1 = add.i64 v0, v0
  v0 = iconst.i64 1
  ret v1
}""")
bad("b06_not_dominated", "LIR005", """func export @main() -> i64 {
b0:
  v0 = iconst.i1 1
  cbr v0, b1, b2
b1:
  v1 = iconst.i64 1
  br b3
b2:
  br b3
b3:
  ret v1
}""")
bad("b07_no_terminator", "LIR006", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
}""")
bad("b08_after_terminator", "LIR007", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  ret v0
  v1 = iconst.i64 2
}""")
bad("b09_missing_block", "LIR008", """func export @main() -> i64 {
b0:
  br b5
}""")
bad("b10_branch_args", "LIR009", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  br b1(v0, v0)
b1(v1: i64):
  ret v1
}""")
bad("b11_type_mismatch", "LIR010", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  v1 = iconst.i32 2
  v2 = add.i64 v0, v1
  ret v2
}""")
bad("b12_ret_type", "LIR011", """func export @main() -> i64 {
b0:
  v0 = iconst.i32 1
  ret v0
}""")
bad("b13_entry_params", "LIR012", """func @f(i64) -> i64 {
b0:
  v0 = iconst.i64 1
  ret v0
}

func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  ret v0
}""")
bad("b14_unknown_callee", "LIR013", """func export @main() -> i64 {
b0:
  v0 = call.i64 @nowhere()
  ret v0
}""")
bad("b15_call_arg_type", "LIR014", """extern @print_i64(i64) -> void

func export @main() -> i64 {
b0:
  v0 = iconst.i32 1
  call.void @print_i64(v0)
  v1 = iconst.i64 0
  ret v1
}""")
bad("b16_fadd_on_int", "LIR015", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  v1 = fadd.i64 v0, v0
  ret v1
}""")
bad("b17_unknown_slot", "LIR016", """func export @main() -> i64 {
b0:
  v0 = addr s3
  v1 = load.i64 v0, 0
  ret v1
}""")
bad("b18_cbr_not_i1", "LIR017", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  cbr v0, b1, b2
b1:
  ret v0
b2:
  ret v0
}""")
bad("b19_duplicate_symbol", "LIR018", """global @main data align 8 = z:8

func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  ret v0
}""")
bad("b20_branch_to_entry", "LIR019", """func export @main() -> i64 {
b0:
  br b0
}""")
bad("b21_tls_on_data", "LIR020", """global @g data align 8 = z:8

func export @main() -> i64 {
b0:
  v0 = tls_addr @g
  v1 = load.i64 v0, 0
  ret v1
}""")
bad("b22_sext_narrower", "LIR021", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  v1 = sext.i32 v0
  v2 = sext.i64 v1
  ret v2
}""")
bad("b23_duplicate_case", "LIR022", """func export @main() -> i64 {
b0:
  v0 = iconst.i64 1
  switch.i64 v0, b1 [1: b1, 1: b2]
b1:
  ret v0
b2:
  ret v0
}""")
bad("b24_operand_count", "LIR023", """func export @main() -> i64 {
b0:
  v0 = iconst.i1 1
  v1 = iconst.i64 1
  v2 = select.i64 v0, v1
  ret v2
}""")
print("written")
