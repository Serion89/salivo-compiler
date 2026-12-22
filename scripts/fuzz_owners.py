# SPDX-License-Identifier: FSL-1.1-ALv2
"""Random programs for the ownership analysis: strings, vectors, maps, structs, Option and Result values shared,
returned, stored, replaced and dropped on random paths.

    python scripts/fuzz_owners.py --salivoc PATH --seeds 1-200 [--jobs N] [--keep DIR] [--backends llvm,kiln]

Every program is compiled four ways and must print the same values each time:
  keep   SALIVO_HEAP_CHECK=keep: freed blocks keep their contents and are never reused (the reference)
  check  SALIVO_HEAP_CHECK=1: freed blocks are filled with 0xDD, a second free stops the program
  llvm, kiln: normal builds, which also count what every function leaves allocated
A difference is a use after free, a double free or wrong code; a nonzero count is a leak.
"""
import argparse
import concurrent.futures as cf
import os
import random
import re
import subprocess
import sys
import tempfile

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..")).replace("\\", "/")

HEAD = """module main;
><salivo.std.core::{outln, Option, Result, some, none, ok, err};
><salivo.std.mem::{activeAllocations, alloc, readi64, writei64};
><salivo.std.text::{ord};
><salivo.std.collections::{Vec, vecNew, push, get, set, veclen, pop, remove, truncate, HashMap, mapNew, put, lookup, has, delete, maplen, HashSet, setNew, add, member, setlen, Deque, deqNew, pushBack, popFront, deqlen, deqget, vecIter, vecNext};

struct A { a: string, n: int }
struct B { v: Vec<string>, k: A, s: string }
struct C { m: HashMap<string, string>, b: B, o: Option<string> }
enum E { Leaf(string), Both(A, Vec<string>), Nil }
struct D { id: string, cell: int }
impl Drop for D { func drop(self) { writei64(self.cell, 0, readi64(self.cell, 0) + 1); } }
struct F { d: D, e: E, ma: HashMap<string, A> }
impl A { func grow(self) -> string { return self.a + "+"; } func other(self) -> A { return A { a: self.a + "o", n: self.n + 1 }; } }
impl B { func first(self) -> A { return self.k; } func all(self) -> Vec<string> { return self.v; } }
global let mut CELL = 0;
struct Tree { name: string, kids: Vec<Tree> }

func hS(s: string) -> int { let mut h = len(s) + 7; for (let mut i = 0; i < len(s); i = i + 1) { h = (h * 31 + ord(slice(s, i, i + 1))) % 1000003; } return h; }
func hVI(v: Vec<int>) -> int { let mut h = 3; for (let mut i = 0; i < veclen<int>(v); i = i + 1) { h = (h * 31 + get<int>(v, i)) % 1000003; } return h; }
func hVS(v: Vec<string>) -> int { let mut h = 5; for (let mut i = 0; i < veclen<string>(v); i = i + 1) { h = (h * 31 + hS(get<string>(v, i))) % 1000003; } return h; }
func hA(x: A) -> int { return (hS(x.a) * 31 + x.n) % 1000003; }
func hB(x: B) -> int { return (hVS(x.v) * 31 + hA(x.k) * 7 + hS(x.s)) % 1000003; }
func hOS(x: Option<string>) -> int { if (x.is_some) { return hS(x.value); } return 11; }
func hOB(x: Option<B>) -> int { if (x.is_some) { return hB(x.value); } return 13; }
func hRA(x: Result<A, string>) -> int { if (x.is_ok) { return hA(x.value); } return 17 + hS(x.error); }
func hMS(m: HashMap<string, string>) -> int {
    let mut h = maplen<string, string>(m);
    for (let mut i = 0; i < 6; i = i + 1) { h = (h * 31 + hOS(lookup<string, string>(m, "k" + intstr(i)))) % 1000003; }
    return h;
}
func hC(x: C) -> int { return (hMS(x.m) * 31 + hB(x.b) * 7 + hOS(x.o)) % 1000003; }
func hVA(v: Vec<A>) -> int { let mut h = 5; for (let mut i = 0; i < veclen<A>(v); i = i + 1) { h = (h * 31 + hA(get<A>(v, i))) % 1000003; } return h; }
func hVV(v: Vec<Vec<string>>) -> int { let mut h = 5; for (let mut i = 0; i < veclen<Vec<string>>(v); i = i + 1) { h = (h * 31 + hVS(get<Vec<string>>(v, i))) % 1000003; } return h; }
func hT(x: Tree) -> int { let mut h = hS(x.name); for (let mut i = 0; i < veclen<Tree>(x.kids); i = i + 1) { h = (h * 31 + hT(get<Tree>(x.kids, i))) % 1000003; } return h; }
func hE(x: E) -> int { return match x { E::Leaf(s) => hS(s) + 1, E::Both(a, v) => (hA(a) * 31 + hVS(v)) % 1000003, E::Nil => 19, }; }
func mkD(s: string) -> D { writei64(CELL, 8, readi64(CELL, 8) + 1); return D { id: s, cell: CELL }; }
func hD(x: D) -> int { return hS(x.id) + 3; }
func hOD(x: Option<D>) -> int { if (x.is_some) { return hD(x.value); } return 23; }
func hVD(v: Vec<D>) -> int { let mut h = 5; for (let mut i = 0; i < veclen<D>(v); i = i + 1) { h = (h * 31 + hD(get<D>(v, i))) % 1000003; } return h; }
func hOA(x: Option<A>) -> int { if (x.is_some) { return hA(x.value); } return 29; }
func hMA(m: HashMap<string, A>) -> int {
    let mut h = maplen<string, A>(m);
    for (let mut i = 0; i < 6; i = i + 1) { h = (h * 31 + hOA(lookup<string, A>(m, "k" + intstr(i)))) % 1000003; }
    return h;
}
func hF(x: F) -> int { return (hD(x.d) * 31 + hE(x.e) * 7 + hMA(x.ma)) % 1000003; }
func hHS(m: HashSet<string>) -> int { let mut h = setlen<string>(m); for (let mut i = 0; i < 6; i = i + 1) { if (member<string>(m, "k" + intstr(i))) { h = h * 2 + i; } } return h; }
func hDQ(q: Deque<string>) -> int { let mut h = 5; for (let mut i = 0; i < deqlen<string>(q); i = i + 1) { h = (h * 31 + hS(deqget<string>(q, i))) % 1000003; } return h; }
func hRV(x: Result<Vec<string>, string>) -> int { if (x.is_ok) { return hVS(x.value); } return 31 + hS(x.error); }
func hOO(x: Option<Option<string>>) -> int { if (x.is_some) { return hOS(x.value) + 1; } return 37; }
func hVO(v: Vec<Option<string>>) -> int { let mut h = 5; for (let mut i = 0; i < veclen<Option<string>>(v); i = i + 1) { h = (h * 31 + hOS(get<Option<string>>(v, i))) % 1000003; } return h; }
func joinAll(v: Vec<string>) -> string { let mut s = ""; let it = vecIter<string>(v); let mut n = vecNext<string>(it); while (n.is_some) { s = s + n.value; if (len(s) > 60) { return s; } n = vecNext<string>(it); } return s; }
func hI(x: int) -> int { return x % 1000003; }

func gVS(v: Vec<string>, i: int) -> string { if (veclen<string>(v) == 0) { return "none"; } return get<string>(v, i % veclen<string>(v)); }
func gVA(v: Vec<A>, i: int) -> A { if (veclen<A>(v) == 0) { return A { a: "none" + intstr(i), n: i }; } return get<A>(v, i % veclen<A>(v)); }
func gVV(v: Vec<Vec<string>>, i: int) -> Vec<string> { if (veclen<Vec<string>>(v) == 0) { return vecNew<string>(); } return get<Vec<string>>(v, i % veclen<Vec<string>>(v)); }
func gT(t: Tree, i: int) -> Tree { if (veclen<Tree>(t.kids) == 0) { return t; } return get<Tree>(t.kids, i % veclen<Tree>(t.kids)); }
func same<X>(x: X) -> X { return x; }
"""

TY = {"I": "int", "S": "string", "VI": "Vec<int>", "VS": "Vec<string>", "A": "A", "B": "B", "C": "C", "T": "Tree",
      "OS": "Option<string>", "OB": "Option<B>", "RA": "Result<A, string>", "MS": "HashMap<string, string>",
      "VA": "Vec<A>", "VV": "Vec<Vec<string>>", "E": "E", "D": "D", "F": "F", "OD": "Option<D>", "VD": "Vec<D>", "OA": "Option<A>",
      "MA": "HashMap<string, A>", "HS": "HashSet<string>", "DQ": "Deque<string>", "RV": "Result<Vec<string>, string>", "OO": "Option<Option<string>>",
      "VO": "Vec<Option<string>>"}
MAPV = {"MS": "S", "MA": "A"}
OPT = {"OS": "S", "OB": "B", "OD": "D", "OA": "A", "OO": "OS"}
OWN = [t for t in TY if t != "I"]
ELEM = {"VI": "I", "VS": "S", "VA": "A", "VV": "VS", "VD": "D", "VO": "OS"}
FIELD = {"A": {"a": "S", "n": "I"}, "B": {"v": "VS", "k": "A", "s": "S"}, "C": {"m": "MS", "b": "B", "o": "OS"}, "T": {"name": "S"}, "F": {"d": "D", "e": "E", "ma": "MA"}}
BASE = ["I", "S", "VI", "VS", "A", "B", "C", "T", "OS", "OB", "RA", "MS", "VA", "VV"]


class Gen:
    def __init__(self, seed):
        # odd seeds use the basic types only, even ones every type
        self.wide = seed % 2 == 0
        # half of the seeds also give parameters new values, from calls and through `?`
        self.set_params = seed % 4 >= 2
        # seeds from 1001 on also read parts of an object after it let go of them, or pass them next to it
        self.alias = seed > 1000
        self.own = OWN if self.wide else [t for t in OWN if t in BASE]
        self.r = random.Random(seed)
        self.funcs = []  # (name, param types, result)
        self.n = 0

    def name(self, p):
        self.n += 1
        return p + str(self.n)

    def pick(self, env, t, mut=False):
        c = [v for v, (vt, m) in env.items() if vt == t and (m or not mut)]
        return self.r.choice(c) if c else None

    def struct(self, name, fields):
        if self.r.random() < 0.3:
            self.r.shuffle(fields)
        return "%s { %s }" % (name, ", ".join(fields))

    def lit(self, t, env, d):
        r, e = self.r, lambda x: self.expr(x, env, d - 1)
        if t == "I":
            return r.choice([str(r.randint(0, 9)), "i"])
        if t == "S":
            return r.choice(['"s%d"' % r.randint(0, 9), 'intstr(%s)' % e("I"), '"p" + intstr(%s)' % e("I"), '""',
                             '(%s + %s)' % (e("S"), e("S")), '$"<{%s}>"' % (self.pick(env, "S") or "i"), "upper(%s)" % e("S")])
        if t in ELEM:
            el, ty = e(ELEM[t]), TY[ELEM[t]]
            return r.choice(["vecNew<%s>()" % ty, "push<%s>(vecNew<%s>(), %s)" % (ty, ty, el), "push<%s>(vecNew<%s>(), %s)" % (ty, ty, el)])
        if t == "A":
            return self.struct("A", ["a: " + e("S"), "n: " + e("I")])
        if t == "B":
            return self.struct("B", ["v: " + e("VS"), "k: " + e("A"), "s: " + e("S")])
        if t == "C":
            return self.struct("C", ["m: " + e("MS"), "b: " + e("B"), "o: " + e("OS")])
        if t == "T":
            return "Tree { name: %s, kids: %s }" % (e("S"), r.choice(["vecNew<Tree>()", "push<Tree>(vecNew<Tree>(), %s)" % e("T")]) if d > 0 else "vecNew<Tree>()")
        if t in OPT:
            ty = TY[OPT[t]]
            c = ["some<%s>(%s)" % (ty, e(OPT[t])), "some<%s>(%s)" % (ty, e(OPT[t])), "none<%s>()" % ty]
            for m, mv in MAPV.items():
                if mv == OPT[t]:
                    c.append("lookup<string, %s>(%s, %s)" % (ty, e(m), self.key()))
            return r.choice(c)
        if t == "E":
            return r.choice(["E::Leaf(%s)" % e("S"), "E::Both(%s, %s)" % (e("A"), e("VS")), "E::Nil"])
        if t == "D":
            return "mkD(%s)" % e("S")
        if t == "F":
            return self.struct("F", ["d: " + e("D"), "e: " + e("E"), "ma: " + e("MA")])
        if t == "MA":
            return r.choice(["mapNew<string, A>()", "put<string, A>(mapNew<string, A>(), %s, %s)" % (self.key(), e("A"))])
        if t == "HS":
            return r.choice(["setNew<string>()", "add<string>(setNew<string>(), %s)" % self.key()])
        if t == "DQ":
            return r.choice(["deqNew<string>()", "pushBack<string>(deqNew<string>(), %s)" % e("S")])
        if t == "RV":
            return r.choice(["ok<Vec<string>, string>(%s)" % e("VS"), "err<Vec<string>, string>(%s)" % e("S")])
        if t == "RA":
            return r.choice(["ok<A, string>(%s)" % e("A"), "err<A, string>(%s)" % e("S")])
        if t == "MS":
            return r.choice(["mapNew<string, string>()", "put<string, string>(mapNew<string, string>(), %s, %s)" % (self.key(), e("S"))])

    def key(self):
        return self.r.choice(['"k%d"' % self.r.randint(0, 5), '"k" + intstr(i % 6)'])

    def expr(self, t, env, d):
        r = self.r
        v = self.pick(env, t)
        if d <= 0:
            if v and r.random() < 0.8:
                return v
            return {"I": "i", "S": '"z"', "VI": "vecNew<int>()", "VS": "vecNew<string>()", "OS": "none<string>()", "OB": "none<B>()",
                    "A": 'A { a: "q" + intstr(i), n: i }', "B": 'B { v: vecNew<string>(), k: A { a: "r", n: 1 }, s: "t" + intstr(i) }',
                    "C": 'C { m: mapNew<string, string>(), b: B { v: vecNew<string>(), k: A { a: "r", n: 1 }, s: "t" }, o: none<string>() }',
                    "T": 'Tree { name: "l" + intstr(i), kids: vecNew<Tree>() }', "RA": 'err<A, string>("e" + intstr(i))',
                    "MS": "mapNew<string, string>()", "VA": "vecNew<A>()", "VV": "vecNew<Vec<string>>()",
                    "E": "E::Nil", "D": 'mkD("d" + intstr(i))', "F": 'F { d: mkD("f"), e: E::Leaf("lf" + intstr(i)), ma: mapNew<string, A>() }', "OD": "none<D>()", "VD": "vecNew<D>()",
                    "OA": "none<A>()", "MA": "mapNew<string, A>()", "HS": "setNew<string>()", "DQ": "deqNew<string>()", "RV": 'err<Vec<string>, string>("v" + intstr(i))',
                    "OO": "none<Option<string>>()", "VO": "vecNew<Option<string>>()"}[t]
        k = r.random()
        if v and k < 0.35:
            return v
        if k < 0.55:  # a part of another value
            c = []
            for x, (xt, _) in env.items():
                for f, ft in FIELD.get(xt, {}).items():
                    if ft == t:
                        c.append("%s.%s" % (x, f))
                    for f2, ft2 in FIELD.get(ft, {}).items():
                        if ft2 == t:
                            c.append("%s.%s.%s" % (x, f, f2))
                if xt == "T" and t == "T":
                    c.append("gT(%s, %s)" % (x, self.expr("I", env, 0)))
                if ELEM.get(xt) == t and "g" + xt in ("gVS", "gVA", "gVV"):
                    c.append("g%s(%s, %s)" % (xt, x, self.expr("I", env, 0)))
                if self.wide:
                    c += {("A", "S"): [x + ".grow()"], ("A", "A"): [x + ".other()"], ("B", "A"): [x + ".first()"], ("B", "VS"): [x + ".all()"],
                          ("VS", "S"): ["joinAll(%s)" % x]}.get((xt, t), [])
                if t == "I":
                    c.append("h%s(%s)" % (xt, x))
            if c:
                return r.choice(c)
        if k < 0.8:
            c = [f for f in self.funcs if f[2] == t]
            if c:
                f = r.choice(c)
                return "%s(%s)" % (f[0], ", ".join(["(%s) %% 5" % self.expr("I", env, 0)] + [self.expr(p, env, d - 1) for p in f[1]]))
        if k < 0.84 and t != "I":
            return "same<%s>(%s)" % (TY[t], self.expr(t, env, d - 1))
        return self.lit(t, env, d)

    def cond(self, env):
        r = self.r
        c = ["i %% %d == %d" % (r.randint(2, 3), r.randint(0, 1)), "i > %d" % r.randint(0, 3), "acc %% 2 == %d" % r.randint(0, 1)]
        for x, (t, _) in env.items():
            if t in OPT:
                c.append(x + ".is_some")
            if t in ("RA", "RV"):
                c.append(x + ".is_ok")
            if t in ELEM:
                c.append("veclen<%s>(%s) > 1" % (TY[ELEM[t]], x))
        return r.choice(c)

    def block(self, env, depth, loop, ret, ind, n):
        out, env = [], dict(env)
        for _ in range(n):
            out += self.stmt(env, depth, loop, ret, ind)
        return out

    def parts(self, env, x):
        """(expression, type) of what the object x holds"""
        t = env[x][0]
        out = [("%s.%s" % (x, f), ft) for f, ft in FIELD.get(t, {}).items()]
        return out + [("%s.%s.%s" % (x, f, g), gt) for f, ft in FIELD.get(t, {}).items() for g, gt in FIELD.get(ft, {}).items()]

    def shared(self, env, p):
        """A part of an object still read after the object let go of it, or passed next to the object"""
        r = self.r
        if r.random() < 0.5:
            c = [(f, x, q) for f in self.funcs for x in env for q in self.parts(env, x)
                 if env[x][0] in f[1] and any(t == q[1] for n, t in enumerate(f[1]) if n != f[1].index(env[x][0]))]
            if c:
                f, x, q = r.choice(c)
                at = f[1].index(env[x][0])
                to = next(n for n, t in enumerate(f[1]) if t == q[1] and n != at)
                args = [x if n == at else q[0] if n == to else self.expr(t, env, 0) for n, t in enumerate(f[1])]
                return ["%sacc = (acc * 7 + h%s(%s((%s) %% 5, %s))) %% 1000003;" % (p, f[2], f[0], self.expr("I", env, 0), ", ".join(args))]
        c = [(x, t) for x, (t, m) in env.items() if m and t in ELEM]
        if not c:
            return []
        x, t = r.choice(c)
        et, y = TY[ELEM[t]], self.name("s")
        gone = r.choice(["%s = remove<%s>(%s, 0);" % (x, et, x), "set<%s>(%s, 0, %s);" % (et, x, self.lit(ELEM[t], env, 1)), "%s = %s;" % (x, self.lit(t, env, 1)),
                         "let _ = pop<%s>(%s);" % (et, x)])
        return ["%sif (veclen<%s>(%s) > 0) {" % (p, et, x), "%s    let %s = get<%s>(%s, 0);" % (p, y, et, x), "%s    %s" % (p, gone),
                "%s    acc = (acc * 7 + h%s(%s)) %% 1000003;" % (p, ELEM[t], y), p + "}"]

    def stmt(self, env, depth, loop, ret, ind):
        r, p = self.r, "    " * ind
        if self.alias and r.random() < 0.3:
            s = self.shared(env, p)
            if s:
                return s
        k = r.random()
        if k < 0.24:
            t, m, x = r.choice(self.own), r.random() < 0.6, self.name("v")
            s = "%slet %s%s = %s;" % (p, "mut " if m else "", x, self.expr(t, env, 2))
            env[x] = (t, m)
            return [s]
        if k < 0.36:
            c = [(x, t) for x, (t, m) in env.items() if m and x != "acc"]
            if c:
                x, t = r.choice(c)
                return ["%s%s = %s;" % (p, x, self.expr(t, env, 2))]
        if k < 0.46:
            c = [(x, t) for x, (t, m) in env.items() if m and t in ELEM]
            if c:
                x, t = r.choice(c)
                et = TY[ELEM[t]]
                q = r.random()
                if q < 0.7:
                    return ["%s%s = push<%s>(%s, %s);" % (p, x, et, x, self.expr(ELEM[t], env, 1))]
                if q < 0.8:
                    return ["%sif (veclen<%s>(%s) > 0) { set<%s>(%s, 0, %s); }" % (p, et, x, et, x, self.expr(ELEM[t], env, 1))]
                if q < 0.9:
                    return ["%sif (veclen<%s>(%s) > 0) { %s = remove<%s>(%s, 0); }" % (p, et, x, x, et, x)]
                y = self.name("w")
                return ["%slet %s = pop<%s>(%s);" % (p, y, et, x), "%sif (%s.is_some) { acc = acc + h%s(%s.value); }" % (p, y, ELEM[t], y)]
        if k < 0.52:
            c = [(x, t) for x, (t, m) in env.items() if m and t in ("MS", "MA", "HS", "DQ")]
            if c:
                x, t = r.choice(c)
                if t == "HS":
                    return ["%s%s = add<string>(%s, %s);" % (p, x, x, self.key())]
                if t == "DQ":
                    if r.random() < 0.6:
                        return ["%s%s = pushBack<string>(%s, %s);" % (p, x, x, self.expr("S", env, 1))]
                    y = self.name("w")
                    return ["%slet %s = popFront<string>(%s);" % (p, y, x), "%sif (%s.is_some) { acc = acc + hS(%s.value); }" % (p, y, y)]
                ty = TY[MAPV[t]]
                if r.random() < 0.75:
                    return ["%s%s = put<string, %s>(%s, %s, %s);" % (p, x, ty, x, self.key(), self.expr(MAPV[t], env, 1))]
                return ["%s%s = delete<string, %s>(%s, %s);" % (p, x, ty, x, self.key())]
        if k < 0.62:  # fields
            c = [(x + "." + f, ft) for x, (t, m) in env.items() if m or x[0] == "p" for f, ft in FIELD.get(t, {}).items()]
            c += [(x + "." + f + "." + g, gt) for x, (t, m) in env.items() if m or x[0] == "p" for f, ft in FIELD.get(t, {}).items() for g, gt in FIELD.get(ft, {}).items()]
            if c:
                x, t = r.choice(c)
                if t in ELEM and r.random() < 0.5:
                    return ["%s%s = push<%s>(%s, %s);" % (p, x, TY[ELEM[t]], x, self.expr(ELEM[t], env, 1))]
                return ["%s%s = %s;" % (p, x, self.expr(t, env, 1))]
        if k < 0.70 and depth > 0:
            s = ["%sif (%s) {" % (p, self.cond(env))] + self.block(env, depth - 1, loop, ret, ind + 1, r.randint(1, 3))
            if r.random() < 0.5:
                s += [p + "} else {"] + self.block(env, depth - 1, loop, ret, ind + 1, r.randint(1, 2))
            return s + [p + "}"]
        if k < 0.76 and depth > 0 and loop < 2:
            q = self.name("q")
            e2 = dict(env)
            e2[q] = ("I", False)
            return ["%sfor (let mut %s = 0; %s < %d; %s = %s + 1) {" % (p, q, q, r.randint(2, 3), q, q)] + self.block(e2, depth - 1, loop + 1, ret, ind + 1, r.randint(1, 4)) + [p + "}"]
        if k < 0.82 and depth > 0:
            x = self.pick(env, "E")
            if x and r.random() < 0.5:
                y, z, w = self.name("y"), self.name("y"), self.name("y")
                e2, e3 = dict(env), dict(env)
                e2[y], e3[z], e3[w] = ("S", False), ("A", False), ("VS", False)
                return ["%smatch %s {" % (p, x), "%s    E::Leaf(%s) => {" % (p, y)] + self.block(e2, depth - 1, loop, ret, ind + 2, 2) + [
                    p + "    },", "%s    E::Both(%s, %s) => {" % (p, z, w)] + self.block(e3, depth - 1, loop, ret, ind + 2, 2) + [p + "    },", p + "    E::Nil => { acc = acc + 1; },", p + "}"]
            x = r.choice([v for v, (t, _) in env.items() if t in OPT] or [None])
            if x and r.random() < 0.6:
                y, e2 = self.name("y"), dict(env)
                e2[y] = (OPT[env[x][0]], False)
                return ["%smatch %s {" % (p, x), "%s    Option::Some(%s) => {" % (p, y)] + self.block(e2, depth - 1, loop, ret, ind + 2, 2) + [
                    p + "    },", p + "    Option::None => {"] + self.block(env, depth - 1, loop, ret, ind + 2, 1) + [p + "    },", p + "}"]
            return ["%smatch i %% 3 {" % p, p + "    0 => {"] + self.block(env, depth - 1, loop, ret, ind + 2, 1) + [p + "    },", p + "    _ => {"] + self.block(env, depth - 1, loop, ret, ind + 2, 2) + [p + "    },", p + "}"]
        if k < 0.86 and depth < 3:
            return ["%sif (%s) { return %s; }" % (p, self.cond(env), self.expr(ret, env, 1))]
        if k < 0.89 and loop:
            return ["%sif (%s) { %s; }" % (p, self.cond(env), r.choice(["break", "continue"]))]
        if k < 0.92 and self.funcs:
            f = r.choice(self.funcs)
            return ["%s%s%s(%s);" % (p, r.choice(["let _ = ", ""]), f[0], ", ".join(["(%s) %% 5" % self.expr("I", env, 0)] + [self.expr(t, env, 1) for t in f[1]]))]
        if self.set_params and ret in ("RA", "RV") and k < 0.945:
            src = r.choice(["RA", "RV"] if self.wide else ["RA"])
            x = self.pick(env, {"RA": "A", "RV": "VS"}[src], True)
            if x:
                return ["%s%s = %s?;" % (p, x, self.expr(src, env, 2))]
        if ret == "RA" and k < 0.95:
            x = self.name("t")
            s = "%slet %s = %s?;" % (p, x, self.expr("RA", env, 1))
            env[x] = ("A", False)
            return [s]
        t = r.choice([v[0] for v in env.values()])
        return ["%sacc = (acc * 7 + h%s(%s)) %% 1000003;" % (p, t, self.expr(t, env, 1))]

    def program(self, nf=10):
        r, out = self.r, []
        for _ in range(nf):
            nm, ps, ret = self.name("f"), [r.choice(self.own) for _ in range(r.randint(1, 3))], r.choice(self.own)
            env = {"i": ("I", False), "acc": ("I", True)}
            sig = ["i: int"]
            for j, t in enumerate(ps):
                env["p%d" % j] = (t, self.set_params)
                sig.append("p%d: %s" % (j, TY[t]))
            b = []
            for _ in range(r.randint(4, 9)):
                b += self.stmt(env, 3, 0, ret, 1)
            out += ["func %s(%s) -> %s {" % (nm, ", ".join(sig), TY[ret]), "    let mut acc = i;"] + b
            out += ["    if (acc == 999999999) { outln(\"never\"); }", "    return %s;" % ((r.random() < 0.6 and self.pick(env, ret)) or self.expr(ret, env, 1)), "}"]
            self.funcs.append((nm, ps, ret))
        calls = []
        for nm, ps, ret in self.funcs:
            s = ["func run_%s(i: int) -> int {" % nm, "    let mut h = 0;"]
            save, self.funcs = self.funcs, []
            for j, t in enumerate(ps):
                s.append("    let a%d = %s;" % (j, self.expr(t, {"i": ("I", False)}, 2)))
            self.funcs = save
            s.append("    let x = %s(%s);" % (nm, ", ".join(["i"] + ["a%d" % j for j in range(len(ps))])))
            s.append("    h = h%s(x);" % ret)
            for j, t in enumerate(ps):
                s.append("    h = (h * 31 + h%s(a%d)) %% 1000003;" % (t, j))
            out += s + ["    return h;", "}"]
            calls.append("""    t = 0;
    for (let mut i = 0; i < 6; i = i + 1) { t = (t * 31 + run_%s(i)) %% 1000003; }
    base = activeAllocations();
    for (let mut i = 0; i < 6; i = i + 1) { t = (t * 31 + run_%s(i)) %% 1000003; }
    left = activeAllocations() - base;
    outln("%s " + intstr(t));
    outln("#%s " + intstr(left));""" % (nm, nm, nm, nm))
        return HEAD + "\n".join(out) + "\n\nfunc main() -> int {\n    let mut t = 0;\n    let mut base = 0;\n    let mut left = 0;\n    CELL = alloc(16, 8);\n    writei64(CELL, 0, 0);\n    writei64(CELL, 8, 0);\n" + "\n".join(calls) + "\n    outln(\"#drops \" + intstr(readi64(CELL, 8) - readi64(CELL, 0)));\n    outln(\"end\");\n    return 0;\n}\n"


def build_run(a, d, sal, tag, backend, check):
    exe = os.path.join(d, tag + ".exe")
    env = dict(os.environ, SALIVO_BACKEND=backend, SALIVO_SOURCE_FILE=sal, SALIVO_BOOTSTRAP_OUTPUT=exe.replace("\\", "/"), SALIVO_OPT="1",
               SALIVO_STAGE3_DIR=ROOT + "/compiler/stage3", SALIVO_STD_DIR=ROOT + "/std")
    env.pop("SALIVO_HEAP_CHECK", None)
    if check:
        env["SALIVO_HEAP_CHECK"] = check
    if os.path.exists(exe):
        os.remove(exe)
    try:
        c = subprocess.run([a.salivoc], env=env, capture_output=True, timeout=300, stdin=subprocess.DEVNULL)
        if not os.path.exists(exe):
            return "nocompile", (c.stdout + c.stderr).decode("utf-8", "replace")[-600:], ""
        r = subprocess.run([exe], env=env, capture_output=True, timeout=30, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        return "timeout", "", ""
    finally:
        for x in (exe + ".ll",):
            if os.path.exists(x) and not a.keep:
                os.remove(x)
    o = r.stdout.decode("utf-8", "replace").splitlines()
    return r.returncode, "\n".join(l for l in o if not l.startswith("#")), " ".join(l[1:] for l in o if l.startswith("#") and not l.endswith(" 0"))


def judge(a, d, sal, only=""):
    """The faults of one program, each as a line whose first two words name the kind"""
    if only[:2] in ("LE", "WR"):
        # the reducer asks for one fault: most candidates are settled by the build that shows it
        tag, _, ck = only.split()[1].partition("+")
        rc, o, leak = build_run(a, d, sal, tag + ck, tag, "1" if ck else "")
        if only[0] == "L":
            return ["LEAK %s %s" % (tag, leak)] if rc == 0 and o.endswith("end") and leak else []
        if rc in ("nocompile", "timeout"):
            return []
        rc2, ref, _ = build_run(a, d, sal, "keep", "llvm", "keep")
        return ["WRONG %s" % only.split()[1]] if rc2 == 0 and ref.endswith("end") and (rc != 0 or o != ref) else []
    rc, ref, _ = build_run(a, d, sal, "keep", "llvm", "keep")
    if rc == "nocompile":
        m = re.search(r"\b(?:SYN|SEM|OWN|BE)\d+", ref)
        return ["NOCOMPILE %s %s" % (m.group(0) if m else "?", ref.replace("\n", " | "))]
    if rc != 0 or not ref.endswith("end"):
        return ["REFERENCE rc=%s after %s" % (rc, ref.splitlines()[-1:] or "")]
    bad = []
    for tag in a.backends.split(","):
        for ck in ("1", ""):
            nm = tag + ("+check" if ck else "")
            rc, o, leak = build_run(a, d, sal, tag + ck, tag, ck)
            if rc != 0 or o != ref:
                x, y = ref.splitlines(), o.splitlines()
                w = next((l.split()[0] for i, l in enumerate(x) if i >= len(y) or y[i] != l), "?")
                bad.append("WRONG %s rc=%s first at %s%s" % (nm, rc, w, " (freed twice)" if "freed twice" in o else ""))
            elif leak and not ck:
                bad.append("LEAK %s %s" % (nm, leak))
    return bad


def one(a, seed, work):
    d = os.path.join(work, "s%d" % seed)
    os.makedirs(d, exist_ok=True)
    sal = os.path.join(d, "p.sal").replace("\\", "/")
    with open(sal, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(Gen(seed).program(a.funcs))
    return seed, judge(a, d, sal)


def reduce(a, path, work):
    """Removes lines and brace blocks while the first fault of the program stays of the same kind"""
    lines = open(path, encoding="utf-8").read().splitlines()
    found = judge(a, work, path)
    if not found:
        print("no fault")
        return
    kind = " ".join(found[0].split()[:2])
    print("reducing for", kind, flush=True)
    a.backends = "kiln" if "kiln" in kind else "llvm"

    def fails(k, cand):
        d = os.path.join(work, "r%d" % k)
        os.makedirs(d, exist_ok=True)
        sal = os.path.join(d, "p.sal").replace("\\", "/")
        with open(sal, "w", encoding="utf-8", newline="\n") as fh:
            fh.write("\n".join(cand) + "\n")
        return any(" ".join(b.split()[:2]) == kind for b in judge(a, d, sal, kind if kind[:2] in ("WR", "LE") else ""))

    def units(ls):
        """(first, last) of every removable piece: a line without braces to match, or a whole block"""
        out, stack = [], []
        for i, l in enumerate(ls):
            t = l.strip()
            o, c = t.count("{"), t.count("}")
            if o == c:
                out.append((i, i))
            elif o > c:
                stack.append(i)
            elif stack:
                out.append((stack.pop(), i))
        return sorted(out, key=lambda u: u[0] - u[1])

    out = path[:-4] + ".min.sal"
    tried = set()
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        while True:
            # the biggest pieces first; pieces that can go one by one usually can go together
            batch = []
            for u in units(lines):
                key = "\n".join(lines[:u[0]] + ["@"] + lines[u[1] + 1:])
                inside = any(b[0][0] <= u[0] and u[1] <= b[0][1] for b in batch)
                if key not in tried and not inside and len(batch) < a.jobs:
                    tried.add(key)
                    batch.append((u, [l for n, l in enumerate(lines) if not u[0] <= n <= u[1]]))
            if not batch:
                break
            good = [u for (u, _), ok in zip(batch, ex.map(lambda q: fails(q[0], q[1][1]), enumerate(batch))) if ok]
            if not good:
                continue
            dead = {n for x, y in good for n in range(x, y + 1)}
            both = [l for n, l in enumerate(lines) if n not in dead]
            lines = both if len(good) == 1 or fails(0, both) else [l for n, l in enumerate(lines) if not good[0][0] <= n <= good[0][1]]
            with open(out, "w", encoding="utf-8", newline="\n") as fh:
                fh.write("\n".join(lines) + "\n")
    with open(out, "w", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(lines) + "\n")
    print(out, len(lines), "lines")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--salivoc", required=True)
    p.add_argument("--seeds", default="1-20")
    p.add_argument("--step", type=int, default=1)
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--keep", default="")
    p.add_argument("--backends", default="llvm,kiln")
    p.add_argument("--funcs", type=int, default=10, help="functions in each program")
    p.add_argument("--reduce", default="", help="shrink this program instead of generating any")
    a = p.parse_args()
    a.salivoc = os.path.abspath(a.salivoc)
    lo, hi = (a.seeds.split("-") * 2)[:2]
    work = a.keep or tempfile.mkdtemp(prefix="fuzz_owners_")
    os.makedirs(work, exist_ok=True)
    if a.reduce:
        return reduce(a, a.reduce, work)
    n = 0
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for seed, bad in ex.map(lambda s: one(a, s, work), range(int(lo), int(hi) + 1, a.step)):
            for b in bad:
                print("seed %d: %s" % (seed, b), flush=True)
            # OWN001 is the language's move rule (`let b = a;` moves a), which a generated program can break: listed, not a fault
            n += 1 if [b for b in bad if not b.startswith("NOCOMPILE OWN001")] else 0
    print("%d of %d programs bad (%s)" % (n, int(hi) - int(lo) + 1, work))
    return 1 if n else 0


if __name__ == "__main__":
    sys.exit(main())
