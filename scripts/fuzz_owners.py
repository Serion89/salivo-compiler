# SPDX-License-Identifier: FSL-1.1-ALv2
"""Random programs for the ownership analysis: strings, vectors, maps, structs, Option and Result values shared,
returned, stored, replaced and dropped on random paths.

    python scripts/fuzz_owners.py --salivoc PATH --seeds 1-200 [--jobs N] [--keep DIR] [--backends llvm,kiln]

Every program is compiled five ways and must print the same values each time:
  keep   SALIVO_NO_DROPS=1 and SALIVO_HEAP_CHECK=keep: no value is ever destroyed, freed blocks keep their contents and
         are never reused (the reference)
  check  SALIVO_HEAP_CHECK=1: freed blocks are filled with 0xDD, a second free stops the program
  llvm, kiln: normal builds, which also count what every function leaves allocated
A difference is a use after free, a double free or wrong code; a nonzero count is a leak.
Seeds from 20001 on make other programs (Twins): one vector under two names, an element read through the first while the
second loses it, or a container in the element changed. They check themselves and print TWIN on a fault.
Seeds from 30001 on are the first kind with many second names (`let b = a;`, also in branches) and swaps; a write through
one name that does not show in the other prints TWIN.
Seeds from 40001 on are the first kind with local variables and parameters that have the name of a field (`v = b.v;`).
Seeds from 80001 on also use enums with type parameters: a text, a vector, a struct and the enum itself as payloads.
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

# enums with type parameters (seeds from 80001 on)
GENERIC = """
enum Either<L, R> { Left(L), Right(R) }
enum Nest<T> { Empty, Item(T), Many { what: T, kids: Vec<Nest<T>> } }
struct Slot { e: Either<string, A>, n: Nest<string> }
impl Either<string, A> { func text(self) -> string { return match self { Either::Left(s) => s + "l", Either::Right(a) => a.a, }; } }
func hEL(x: Either<string, A>) -> int { return match x { Either::Left(s) => hS(s) + 1, Either::Right(a) => hA(a) * 3 % 1000003, }; }
func hER(x: Either<A, string>) -> int { return match x { Either::Left(a) => hA(a) + 1, Either::Right(s) => hS(s) * 3 % 1000003, }; }
func hEV(x: Either<Vec<string>, B>) -> int { match x { Either::Left(v) => { return hVS(v); }, Either::Right(b) => { return hB(b) + 2; }, } }
func hNS(x: Nest<string>) -> int {
    match x {
        Nest::Empty => { return 41; },
        Nest::Item(s) => { return hS(s) + 5; },
        Nest::Many { what, kids } => {
            let mut h = hS(what);
            for (let mut i = 0; i < veclen<Nest<string>>(kids); i = i + 1) { h = (h * 31 + hNS(get<Nest<string>>(kids, i))) % 1000003; }
            return h;
        },
    }
}
func hVN(v: Vec<Nest<string>>) -> int { let mut h = 5; for (let mut i = 0; i < veclen<Nest<string>>(v); i = i + 1) { h = (h * 31 + hNS(get<Nest<string>>(v, i))) % 1000003; } return h; }
func hOE(x: Option<Either<string, A>>) -> int { match x { Some(Either::Left(s)) => { return hS(s) + 2; }, Some(Either::Right(a)) => { return hA(a) + 4; }, None => { return 43; }, } }
func hSL(x: Slot) -> int { return (hEL(x.e) * 31 + hNS(x.n)) % 1000003; }
func flip<X, Y>(e: Either<X, Y>) -> Either<Y, X> { match e { Either::Left(a) => { return Either::Right(a); }, Either::Right(b) => { return Either::Left(b); }, } }
func item<X>(x: X, n: Nest<X>) -> Nest<X> { return Nest::Many { what: x, kids: push<Nest<X>>(vecNew<Nest<X>>(), n) }; }
"""
# type -> its variants: (name, payload types, payload names)
VARIANTS = {"EL": [("Left", ["S"], []), ("Right", ["A"], [])], "ER": [("Left", ["A"], []), ("Right", ["S"], [])], "EV": [("Left", ["VS"], []), ("Right", ["B"], [])],
            "NS": [("Empty", [], []), ("Item", ["S"], []), ("Many", ["S", "VN"], ["what", "kids"])]}
GTY = {"EL": "Either<string, A>", "ER": "Either<A, string>", "EV": "Either<Vec<string>, B>", "NS": "Nest<string>", "VN": "Vec<Nest<string>>",
       "OE": "Option<Either<string, A>>", "SL": "Slot"}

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
TY.update(GTY)
OPT["OE"], ELEM["VN"], FIELD["SL"] = "EL", "NS", {"e": "EL", "n": "NS"}
BASE = ["I", "S", "VI", "VS", "A", "B", "C", "T", "OS", "OB", "RA", "MS", "VA", "VV"]


class Gen:
    def __init__(self, seed):
        # odd seeds use the basic types only, even ones every type
        self.wide = seed % 2 == 0
        # half of the seeds also give parameters new values, from calls and through `?`
        self.set_params = seed % 4 >= 2
        # seeds from 1001 on also read parts of an object after it let go of them, or pass them next to it
        self.alias = seed > 1000
        # seeds from 30001 on give structs second names and swap values
        self.names = seed > 30000
        # seeds from 70001 on return values built from what match arms, fields and variables name
        self.built = seed > 70000
        self.direct = False
        self.own = OWN if self.wide else [t for t in OWN if t in BASE]
        # seeds from 80001 on have enums with type parameters
        self.generic = seed > 80000
        if self.generic:
            self.own = self.own + list(GTY) * 3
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
        if t in VARIANTS:
            return self.variant(t, e)
        if t == "SL":
            return self.struct("Slot", ["e: " + e("EL"), "n: " + e("NS")])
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

    def element(self, t, env, lit=False):
        """A value for a vector that exists already. A nest could hold that very vector, and a vector in itself never ends."""
        if t == "VN":
            return "Nest::Item(%s)" % self.expr("S", env, 1)
        return self.lit(ELEM[t], env, 1) if lit else self.expr(ELEM[t], env, 1)

    def variant(self, t, e):
        """A value of an enum with type parameters, with its type arguments or without"""
        r = self.r
        if t in ("EL", "ER") and r.random() < 0.15:
            o = "ER" if t == "EL" else "EL"
            nm, pay, _ = r.choice(VARIANTS[o])
            return "flip(%s::%s(%s))" % (GTY[o], nm, e(pay[0]))
        if t == "NS" and r.random() < 0.15:
            return "item(%s, %s)" % (e("S"), e("NS"))
        nm, pay, names = r.choice(VARIANTS[t])
        head = GTY[t] if r.random() < 0.3 else GTY[t].split("<")[0]
        args = [e(q) for q in pay]
        if names:
            return "%s::%s { %s }" % (head, nm, ", ".join("%s: %s" % x for x in zip(names, args)))
        return "%s::%s%s" % (head, nm, "(%s)" % ", ".join(args) if args else "")

    def key(self):
        return self.r.choice(['"k%d"' % self.r.randint(0, 5), '"k" + intstr(i % 6)'])

    def expr(self, t, env, d):
        r = self.r
        v = self.pick(env, t)
        if self.direct and r.random() < 0.8:
            c = [q for x in env for q, qt in self.parts(env, x) if qt == t]
            if v and (not c or r.random() < 0.6):
                return v
            if c:
                return r.choice(c)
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
                    "OO": "none<Option<string>>()", "VO": "vecNew<Option<string>>()",
                    "EL": 'Either::Left("el" + intstr(i))', "ER": 'Either::Right("er" + intstr(i))', "EV": "Either::Left(vecNew<string>())", "NS": "Nest::Empty",
                    "VN": "vecNew<Nest<string>>()", "OE": "none<Either<string, A>>()", "SL": 'Slot { e: Either::Left("sl"), n: Nest::Item("n" + intstr(i)) }'}[t]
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
                if xt == "EL" and t in ("S", "ER"):
                    c.append(x + ".text()" if t == "S" else "flip(%s)" % x)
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

    def result(self, ret, env):
        """What a return hands back"""
        if not self.built or self.r.random() < 0.3:
            return self.expr(ret, env, 1)
        self.direct = True
        s = self.lit(ret, env, self.r.randint(1, 2))
        self.direct = False
        return s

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
        gone = r.choice(["%s = remove<%s>(%s, 0);" % (x, et, x), "set<%s>(%s, 0, %s);" % (et, x, self.element(t, env, True)), "%s = %s;" % (x, self.lit(t, env, 1)),
                         "let _ = pop<%s>(%s);" % (et, x)])
        return ["%sif (veclen<%s>(%s) > 0) {" % (p, et, x), "%s    let %s = get<%s>(%s, 0);" % (p, y, et, x), "%s    %s" % (p, gone),
                "%s    acc = (acc * 7 + h%s(%s)) %% 1000003;" % (p, ELEM[t], y), p + "}"]

    def second_name(self, env, p):
        """A struct under two names, one written through the other; or two variables swapped"""
        r = self.r
        if r.random() < 0.3:
            c = [(x, y, t) for x, (t, m) in env.items() for y, (u, k) in env.items() if m and k and x < y and t == u and t != "I" and x != "acc" and y != "acc"]
            if c:
                (x, y, t), z = r.choice(c), self.name("z")
                env[z] = (t, True)
                return ["%slet mut %s = %s;" % (p, z, x), "%s%s = %s;" % (p, x, y), "%s%s = %s;" % (p, y, z)]
        # (a pattern variable y.. stands for the payload itself: a second name of it is a copy, as for any field)
        c = [(x, t) for x, (t, m) in env.items() if t in ("A", "B") and x[0] != "y"]
        if not c:
            return []
        x, t = r.choice(c)
        y = r.choice([v for v, (u, m) in env.items() if m and u == t and v != x] or [""])
        s = "%s%s = %s;" % (p, y, x)
        if not y or r.random() < 0.6:
            y = self.name("z")
            s = "%slet mut %s = %s;" % (p, y, x)
            env[y] = (t, True)
        if env[x][1] and r.random() < 0.3:
            x, y = y, x
        if t == "B" or r.random() < 0.4:
            f, v = {"A": "a", "B": "s"}[t], '"w%d" + intstr(i)' % r.randint(0, 9)
        else:
            f, v = "n", "i + %d" % r.randint(10, 99)
        return [s, "%s%s.%s = %s;" % (p, y, f, v), "%sif (%s.%s != %s) { outln(\"TWIN name\"); }" % (p, x, f, v)]

    def stmt(self, env, depth, loop, ret, ind):
        r, p = self.r, "    " * ind
        if self.names and r.random() < 0.25:
            s = self.second_name(env, p)
            if s:
                return s
        if self.alias and r.random() < 0.3:
            s = self.shared(env, p)
            if s:
                return s
        k = r.random()
        if self.built and r.random() < 0.35:
            k = 0.8 if depth > 1 and r.random() < 0.5 else 0.83
        if k < 0.24:
            t, m, x = r.choice(self.own), r.random() < 0.6, self.name("v")
            s = "%slet %s%s%s = %s;" % (p, "mut " if m else "", x, ": " + TY[t] if t in GTY else "", self.expr(t, env, 2))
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
                    return ["%s%s = push<%s>(%s, %s);" % (p, x, et, x, self.element(t, env))]
                if q < 0.8:
                    e = self.element(t, env)
                    if re.search(r"\bf\d+\(", e):
                        # the called function may empty the vector (or another name of it): the length is asked after the call
                        y = self.name("w")
                        return ["%slet %s = %s;" % (p, y, e), "%sif (veclen<%s>(%s) > 0) { set<%s>(%s, 0, %s); }" % (p, et, x, et, x, y)]
                    return ["%sif (veclen<%s>(%s) > 0) { set<%s>(%s, 0, %s); }" % (p, et, x, et, x, e)]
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
                    return ["%s%s = push<%s>(%s, %s);" % (p, x, TY[ELEM[t]], x, self.element(t, env))]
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
            x = r.choice([v for v, (t, _) in env.items() if t in VARIANTS] or [None]) if self.generic else None
            if x and r.random() < 0.7:
                s = ["%smatch %s {" % (p, x)]
                for nm, pay, names in VARIANTS[env[x][0]]:
                    ys, e2 = [self.name("y") for _ in pay], dict(env)
                    e2.update({y: (q, False) for y, q in zip(ys, pay)})
                    pat = " { %s }" % ", ".join("%s: %s" % q for q in zip(names, ys)) if names else "(%s)" % ", ".join(ys) if ys else ""
                    s += ["%s    %s::%s%s => {" % (p, GTY[env[x][0]].split("<")[0], nm, pat)] + self.block(e2, depth - 1, loop, ret, ind + 2, 2) + [p + "    },"]
                return s + [p + "}"]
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
            return ["%sif (%s) { return %s; }" % (p, self.cond(env), self.result(ret, env))]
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
            out += ["    if (acc == 999999999) { outln(\"never\"); }", "    return %s;" % ((r.random() < 0.6 and self.pick(env, ret)) or self.result(ret, env)), "}"]
            self.funcs.append((nm, ps, ret))
        calls = []
        for nm, ps, ret in self.funcs:
            s = ["func run_%s(i: int) -> int {" % nm, "    let mut h = 0;"]
            save, self.funcs = self.funcs, []
            for j, t in enumerate(ps):
                s.append("    let a%d%s = %s;" % (j, ": " + TY[t] if t in GTY else "", self.expr(t, {"i": ("I", False)}, 2)))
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
        return HEAD + (GENERIC if self.generic else "") + "\n".join(out) + "\n\nfunc main() -> int {\n    let mut t = 0;\n    let mut base = 0;\n    let mut left = 0;\n    CELL = alloc(16, 8);\n    writei64(CELL, 0, 0);\n    writei64(CELL, 8, 0);\n" + "\n".join(calls) + "\n    outln(\"#drops \" + intstr(readi64(CELL, 8) - readi64(CELL, 0)));\n    outln(\"end\");\n    return 0;\n}\n"


FIELD_NAMES = ["a", "n", "v", "k", "s", "m", "b", "o", "name", "kids", "d", "e", "ma", "id", "value", "error"]


def field_names(src, seed):
    """The program with some locals of every function renamed to field names, first those that take a field of that name"""
    r = random.Random(seed)

    def one(m):
        fn = m.group(0)
        used, names = {}, set(re.findall(r"\b([a-z]+\d+)\b(?!\()", fn))
        pairs = re.findall(r"\b([a-z]+\d+) = [^;\n]*\.(%s);" % "|".join(FIELD_NAMES), fn)
        r.shuffle(pairs)
        rest = [(v, f) for v, f in zip(r.sample(sorted(names), min(5, len(names))), r.sample(FIELD_NAMES, 5))]
        for v, f in pairs + rest:
            if v in names and v not in used and f not in used.values() and not re.match(r"f\d+$|run", v):
                used[v] = f
        if not used:
            return fn
        # texts stay as they are, except for the names in the braces of a template
        return re.sub(r'"s\d"|"[^"]*"|\b[a-z]+\d+\b(?!\()', lambda t: used.get(t.group(0), t.group(0)) if t.group(0)[0] != '"' else
                      re.sub(r"\{(\w+)\}", lambda q: "{" + used.get(q.group(1), q.group(1)) + "}", t.group(0)), fn)
    return re.sub(r"(?ms)^func f\d+\(.*?^\}$", one, src)


class Twins:
    """Functions that read an element x of a vector and then destroy it through a second name for that vector (kind D: x
    must keep its value), or change a container inside x (kind M: the vector must keep its value)"""
    HELP = """
func churn(i: int) -> int { let mut n = 0; for (let mut q = 0; q < 12; q = q + 1) { let s = "zzzz" + intstr(q + i); let b = mkB(q + 90); n = n + len(s) + b.k.n; } return n; }
func mkA(i: int) -> A { return A { a: "a" + intstr(i), n: i }; }
func mkVS(i: int) -> Vec<string> { let mut v = vecNew<string>(); for (let mut q = 0; q <= i % 3; q = q + 1) { v = push<string>(v, "t" + intstr(i + q)); } return v; }
func mkB(i: int) -> B { return B { v: mkVS(i), k: mkA(i + 1), s: "b" + intstr(i) }; }
func mkC(i: int) -> C { return C { m: put<string, string>(mapNew<string, string>(), "k" + intstr(i % 6), "m" + intstr(i)), b: mkB(i), o: some<string>("o" + intstr(i)) }; }
func mkT(i: int) -> Tree { let mut t = vecNew<Tree>(); if (i % 2 == 0) { t = push<Tree>(t, Tree { name: "kid" + intstr(i), kids: vecNew<Tree>() }); } return Tree { name: "tree" + intstr(i), kids: t }; }
func addText(v: Vec<string>) { let _ = push<string>(v, "more"); }
func setText(v: Vec<string>) { if (veclen<string>(v) > 0) { set<string>(v, 0, "changed"); } }
func dropText(v: Vec<string>) { let _ = pop<string>(v); }
func addToB(x: B) { let _ = push<string>(x.v, "more"); }
func addKid(x: Tree) { let _ = push<Tree>(x.kids, mkT(5)); }
"""
    # element type -> (hash, constructor)
    T = {"A": ("hA", "mkA"), "B": ("hB", "mkB"), "C": ("hC", "mkC"), "Tree": ("hT", "mkT"), "Vec<string>": ("hVS", "mkVS")}
    INNER = {"B": ["let _ = push<string>(x.v, \"more\");", "addText(x.v);", "setText(x.v);", "dropText(x.v);", "addToB(x);", "let t = x.v; let _ = push<string>(t, \"more\");",
                   "let t = x.v; setText(t);", "if (veclen<string>(x.v) > 0) { set<string>(x.v, 0, \"changed\"); }", "let _ = pop<string>(x.v);"],
             "Tree": ["let _ = push<Tree>(x.kids, mkT(4));", "addKid(x);", "let t = x.kids; let _ = push<Tree>(t, mkT(4));", "let _ = pop<Tree>(x.kids);"]}

    def __init__(self, seed):
        self.r = random.Random(seed)

    def lose(self, t, nm, hold, deep):
        """A statement that makes the vector `b` (or b.items) lose elements"""
        r, v, mk = self.r, "b.items" if hold else "b", self.T[t][1]
        c = ["if (veclen<%s>(%s) > 0) { set<%s>(%s, 0, %s(i + 7)); }" % (t, v, t, v, mk), "let _ = pop<%s>(%s);" % (t, v), "while (veclen<%s>(%s) > 0) { let _ = pop<%s>(%s); }" % (t, v, t, v),
             "if (veclen<%s>(%s) > 0) { let _ = remove<%s>(%s, 0); }" % (t, v, t, v), "let _ = truncate<%s>(%s, 0);" % (t, v),
             "for (let mut q = 0; q < veclen<%s>(%s); q = q + 1) { set<%s>(%s, q, %s(q + 8)); }" % (t, v, t, v, mk)]
        if hold:
            c += ["b.items = vecNew<%s>();" % t, "b.items = push<%s>(vecNew<%s>(), %s(i));" % (t, t, mk)] * 2
        if deep:
            c = c + ["%s(b, i);" % n for n, h in deep if h == hold] * 4
        return r.choice(c)

    def wrap(self, s):
        k = self.r.random()
        if k < 0.6:
            return ["    " + s]
        if k < 0.8:
            return ["    if (i % 2 == 0) {", "        " + s, "    }"]
        return ["    for (let mut z = 0; z < 2; z = z + 1) {", "        " + s, "    }"]

    def program(self, nf=10):
        r, out, calls = self.r, [self.HELP], []
        for k, t in enumerate(self.T):
            out.append("struct Hold%d { items: Vec<%s>, n: int }" % (k, t))
        ts = list(self.T)
        for n in range(nf):
            t, hold = r.choice(ts), r.random() < 0.5
            k, (h, mk) = ts.index(t), self.T[t]
            bt = "Hold%d" % k if hold else "Vec<%s>" % t
            nm = "f%d" % n
            deep = []
            for j in range(r.randint(1, 3)):
                out += ["func %sd%d(b: %s, i: int) {" % (nm, j, bt)] + self.wrap(self.lose(t, nm, hold, deep)) + ["}"]
                deep.append(("%sd%d" % (nm, j), hold))
            inner = t in self.INNER and r.random() < 0.4
            read = "let x = get<%s>(a, i %% veclen<%s>(a));" % (t, t)
            if hold and r.random() < 0.4:
                read = "let v = b.items; let x = get<%s>(v, i %% veclen<%s>(v));" % (t, t)
            bad = 'outln("TWIN %s");' % nm
            if inner:
                b = ["    " + read] + self.wrap(r.choice(self.INNER[t])) + ["    return churn(i) + %s(x);" % h]
            else:
                see = "%s(x)" % h
                part = {"B": ["hVS(x.v)", "hA(x.k)", "hS(x.s)"], "C": ["hMS(x.m)", "hB(x.b)", "hVS(x.b.v)"], "A": ["hS(x.a)"], "Tree": ["hS(x.name)"]}.get(t, [])
                if part and r.random() < 0.4:
                    see = r.choice(part)
                b = ["    " + read, "    let first = %s;" % see]
                for _ in range(r.randint(1, 3)):
                    b += self.wrap(self.lose(t, nm, hold, deep))
                    b += ["    let _ = churn(i);", "    if (%s != first) { %s }" % (see, bad)]
                if r.random() < 0.4:
                    # the view and the vector go to one function
                    out += ["func %su(x: %s, b: %s, i: int) {" % (nm, t, bt), "    let first = %s;" % see] + self.wrap(self.lose(t, nm, hold, deep)) + [
                        "    let _ = churn(i);", "    if (%s != first) { %s }" % (see, bad), "}"]
                    b.insert(r.choice([1, len(b)]), "    %su(x, b, i);" % nm)
                b.append("    return %s;" % see)
            out += ["func %s(i: int, a: Vec<%s>, b: %s) -> int {" % (nm, t, bt)] + b + ["}"]
            s = ["func run_%s(i: int) -> int {" % nm, "    let mut v = vecNew<%s>();" % t, "    for (let mut q = 0; q <= i %% 3; q = q + 1) { v = push<%s>(v, %s(i * 3 + q)); }" % (t, mk)]
            one, two = "v", "v"
            if hold:
                s.append("    let o = Hold%d { items: v, n: i };" % k)
                one, two = "o.items", "o"
                if r.random() < 0.5:
                    s.append("    let w = o.items;")
                    one = "w"
            s.append("    let mut before = 0;")
            s.append("    for (let mut q = 0; q < veclen<%s>(%s); q = q + 1) { before = (before * 31 + %s(get<%s>(%s, q))) %% 1000003; }" % (t, one, h, t, one))
            s.append("    let x = %s(i, %s, %s);" % (nm, one, two))
            if inner:
                s += ["    let mut after = 0;", "    for (let mut q = 0; q < veclen<%s>(%s); q = q + 1) { after = (after * 31 + %s(get<%s>(%s, q))) %% 1000003; }" % (t, one, h, t, one),
                      "    if (after != before) { %s }" % bad]
            out += s + ["    return (x + before) % 1000003;", "}"]
            calls.append("""    t = 0;
    for (let mut i = 0; i < 6; i = i + 1) { t = (t * 31 + run_%s(i)) %% 1000003; }
    base = activeAllocations();
    for (let mut i = 0; i < 6; i = i + 1) { t = (t * 31 + run_%s(i)) %% 1000003; }
    left = activeAllocations() - base;
    outln("%s " + intstr(t));
    outln("#%s " + intstr(left));""" % (nm, nm, nm, nm))
        return HEAD + "\n".join(out) + "\n\nfunc main() -> int {\n    let mut t = 0;\n    let mut base = 0;\n    let mut left = 0;\n    CELL = alloc(16, 8);\n" + "\n".join(calls) + "\n    outln(\"end\");\n    return 0;\n}\n"


def build_run(a, d, sal, tag, backend, check):
    exe = os.path.join(d, tag + ".exe")
    env = dict(os.environ, SALIVO_BACKEND=backend, SALIVO_SOURCE_FILE=sal, SALIVO_BOOTSTRAP_OUTPUT=exe.replace("\\", "/"), SALIVO_OPT="1",
               SALIVO_STAGE3_DIR=ROOT + "/compiler/stage3", SALIVO_STD_DIR=ROOT + "/std")
    env.pop("SALIVO_HEAP_CHECK", None)
    env.pop("SALIVO_NO_DROPS", None)
    if check:
        env["SALIVO_HEAP_CHECK"] = check
    if check == "keep":
        env["SALIVO_NO_DROPS"] = "1"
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
    bad = ["TWIN %s" % " ".join(sorted({l.split()[1] for l in ref.splitlines() if l.startswith("TWIN")}))] if "TWIN" in ref else []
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
        text = (Twins if 20000 < seed <= 30000 else Gen)(seed).program(a.funcs)
        fh.write(field_names(text, seed) if seed > 40000 else text)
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
            n += 1 if bad else 0
    print("%d of %d programs bad (%s)" % (n, int(hi) - int(lo) + 1, work))
    return 1 if n else 0


if __name__ == "__main__":
    sys.exit(main())
