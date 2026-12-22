"""Oracle for the Salivo salivo-lsp port.

Sends the same scripted LSP sessions to the Rust server (crates/salivo_cli, `salivo-lsp`) and to the
port (tools/salivo-lsp) and compares what comes back as parsed JSON:
  - responses are matched by id and compared whole;
  - publishDiagnostics notifications are compared per uri, in order: a lint diagnostic (source
    "salivolint") whole (range, severity, code, message), any other diagnostic by its start line only
    (syntax errors come from different front ends, so their messages differ);
  - workspace/symbol results are compared as multisets (the Rust server walks a HashMap).

A crash is a server that exits with a non-zero status, is killed by a signal, prints a panic, or
does not answer a request. Usage:
    python tools/salivo-lsp/tests/oracle.py --rust target/release/salivo-lsp --sut <port binary>
Prints one line per case and `TOTAL cases=N diff=D crash=C excluded=E`; exits 1 unless D = C = 0.
"""

import argparse
import json
import os
import queue
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]


def windows_working_set_kb(pid: int) -> int:
    """The working set of a process (GetProcessMemoryInfo), the Windows counterpart of VmRSS; -1 on failure"""
    try:
        import ctypes
        from ctypes import wintypes

        class Counters(ctypes.Structure):
            _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
                        ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t), ("QuotaPagedPoolUsage", ctypes.c_size_t),
                        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t), ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                        ("PagefileUsage", ctypes.c_size_t), ("PeakPagefileUsage", ctypes.c_size_t)]

        k32 = ctypes.WinDLL("kernel32", use_last_error=True)
        k32.OpenProcess.restype = wintypes.HANDLE
        k32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        k32.K32GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
        k32.CloseHandle.argtypes = [wintypes.HANDLE]
        h = k32.OpenProcess(0x1000 | 0x0010, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ
        if not h:
            return -1
        try:
            c = Counters()
            c.cb = ctypes.sizeof(Counters)
            if not k32.K32GetProcessMemoryInfo(h, ctypes.byref(c), c.cb):
                return -1
            return int(c.WorkingSetSize // 1024)
        finally:
            k32.CloseHandle(h)
    except (OSError, AttributeError, ValueError):
        return -1

# Cases whose difference is a proven Rust bug, with the proof. Empty: none needed so far.
EXCLUDED: dict[str, str] = {}


def frame(body: bytes) -> bytes:
    return b"Content-Length: " + str(len(body)).encode() + b"\r\n\r\n" + body


def msg(obj) -> bytes:
    return frame(json.dumps(obj, ensure_ascii=False).encode("utf-8"))


def req(i, method, params=None):
    m = {"jsonrpc": "2.0", "id": i, "method": method}
    if params is not None:
        m["params"] = params
    return msg(m)


def note(method, params=None):
    m = {"jsonrpc": "2.0", "method": method}
    if params is not None:
        m["params"] = params
    return msg(m)


def did_open(uri, text, version=1):
    return note("textDocument/didOpen", {"textDocument": {"uri": uri, "languageId": "salivo", "version": version, "text": text}})


def did_change(uri, text, version=2):
    return note("textDocument/didChange", {"textDocument": {"uri": uri, "version": version}, "contentChanges": [{"text": text}]})


def td(uri, line=None, character=0, **extra):
    p = {"textDocument": {"uri": uri}}
    if line is not None:
        p["position"] = {"line": line, "character": character}
    p.update(extra)
    return p


class Server:
    def __init__(self, exe: Path, cwd: Path, env: dict):
        self.proc = subprocess.Popen([str(exe)], cwd=cwd, env=env, stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.out: "queue.Queue" = queue.Queue()
        self.err = b""
        threading.Thread(target=self._read, daemon=True).start()
        threading.Thread(target=self._read_err, daemon=True).start()

    def _read(self):
        f = self.proc.stdout
        while True:
            length = None
            while True:
                line = f.readline()
                if not line:
                    self.out.put(None)
                    return
                line = line.strip()
                if not line:
                    break
                if line.lower().startswith(b"content-length:"):
                    length = int(line.split(b":", 1)[1].strip())
            body = f.read(length or 0)
            try:
                self.out.put(json.loads(body.decode("utf-8")))
            except Exception as e:  # a bad frame is a crash-class failure
                self.out.put({"__bad_frame__": repr(e), "raw": body[:200].decode("utf-8", "replace")})

    def _read_err(self):
        self.err = self.proc.stderr.read()

    def send(self, data: bytes):
        try:
            self.proc.stdin.write(data)
            self.proc.stdin.flush()
        except (BrokenPipeError, OSError):
            pass

    def rss_kb(self) -> int:
        """Resident memory of the server in kB: VmRSS on Linux, the working set on Windows; -1 when it cannot be read"""
        if os.name == "nt":
            return windows_working_set_kb(self.proc.pid)
        try:
            for line in Path(f"/proc/{self.proc.pid}/status").read_text().splitlines():
                if line.startswith("VmRSS:"):
                    return int(line.split()[1])
        except OSError:
            pass
        return -1

    def finish(self, timeout=10.0):
        try:
            self.proc.stdin.close()
        except OSError:
            pass
        try:
            code = self.proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            code = "timeout"
        msgs = []
        while True:
            try:
                m = self.out.get(timeout=2)
            except queue.Empty:
                break
            if m is None:
                break
            msgs.append(m)
        time.sleep(0.05)
        return code, msgs


def wait_for_ids(srv: Server, ids, collected, timeout=20.0):
    """Reads messages until every id in ids has a response"""
    want = set(json.dumps(i) for i in ids)
    end = time.time() + timeout
    while want and time.time() < end:
        try:
            m = srv.out.get(timeout=max(0.01, end - time.time()))
        except queue.Empty:
            break
        if m is None:
            srv.out.put(None)
            break
        collected.append(m)
        if isinstance(m, dict) and "id" in m:
            want.discard(json.dumps(m["id"]))
    return not want


def run_session(exe: Path, steps, env, measure=None):
    with tempfile.TemporaryDirectory() as d:
        srv = Server(exe, Path(d), env)
        got = []
        missing = []
        marks = {}
        for st in steps:
            kind = st[0]
            if kind == "send":
                srv.send(st[1])
            elif kind == "sleep":
                time.sleep(st[1])
            elif kind == "await":
                if not wait_for_ids(srv, st[1], got):
                    missing.extend(st[1])
            elif kind == "rss":
                marks[st[1]] = srv.rss_kb()
        code, rest = srv.finish()
        got.extend(rest)
        return {"code": code, "msgs": got, "missing": missing, "stderr": srv.err, "rss": marks}


def diag_key(x):
    if x.get("source") == "salivolint":
        return json.dumps(x, sort_keys=True)
    return json.dumps({"line": x["range"]["start"]["line"], "source": x.get("source")}, sort_keys=True)


def norm_diag_notes(msgs):
    per_uri: dict[str, list] = {}
    for m in msgs:
        if isinstance(m, dict) and m.get("method") == "textDocument/publishDiagnostics":
            p = m.get("params", {})
            diags = p.get("diagnostics", [])
            lines = sorted(diag_key(x) for x in diags)
            per_uri.setdefault(p.get("uri"), []).append(lines)
    return per_uri


def norm_responses(msgs, unordered_ids):
    out = {}
    for m in msgs:
        if isinstance(m, dict) and "id" in m and "method" not in m:
            key = json.dumps(m["id"])
            v = m
            if key in unordered_ids and isinstance(m.get("result"), list):
                v = dict(m)
                v["result"] = sorted(json.dumps(x, sort_keys=True) for x in m["result"])
            out[key] = v
    return out


def others(msgs):
    return [m for m in msgs if not (isinstance(m, dict) and ("id" in m and "method" not in m or m.get("method") == "textDocument/publishDiagnostics"))]


def compare(name, steps, rust, sut, env, unordered=(), check_exit=True):
    r = run_session(rust, steps, env)
    s = run_session(sut, steps, env)
    crash = []
    for label, res in (("rust", r), ("sut", s)):
        if check_exit and res["code"] != 0:
            crash.append(f"{label} exit={res['code']}")
        if res["missing"]:
            crash.append(f"{label} no answer to {res['missing']}")
        if b"panic" in res["stderr"]:
            crash.append(f"{label} stderr: {res['stderr'][:200]!r}")
        if any(isinstance(m, dict) and "__bad_frame__" in m for m in res["msgs"]):
            crash.append(f"{label} bad frame")
    unordered_ids = set(json.dumps(i) for i in unordered)
    diffs = []
    rr = norm_responses(r["msgs"], unordered_ids)
    ss = norm_responses(s["msgs"], unordered_ids)
    for k in sorted(set(rr) | set(ss)):
        if rr.get(k) != ss.get(k):
            diffs.append(f"id {k}: rust={json.dumps(rr.get(k))[:300]} sut={json.dumps(ss.get(k))[:300]}")
    rd = norm_diag_notes(r["msgs"])
    sd = norm_diag_notes(s["msgs"])
    if rd != sd:
        diffs.append(f"diagnostics lines: rust={json.dumps(rd)[:300]} sut={json.dumps(sd)[:300]}")
    if others(r["msgs"]) != others(s["msgs"]):
        diffs.append(f"other messages: rust={json.dumps(others(r['msgs']))[:200]} sut={json.dumps(others(s['msgs']))[:200]}")
    return diffs, crash, r, s


SAMPLE = """module demo.app;

><salivo.std.core::{outln};

pub struct Point {
    int x;
    int y;
}

enum Color {
    Red,
    Green,
}

func add(a: int, b: int) -> int {
    return a + b;
}

pub func main() -> int {
    let p = Point { x: 1, y: 2 };
    outln(str(add(p.x, p.y)));
    return 0;
}

async func later(n: int) -> int { return n; }

func generic<T>(v: Vec<T>, n: int) {
}

module demo.other;

func helper() -> string { return "x"; }
struct Pair { int a; int b; }
"""

NON_ASCII = "module café.ü;\n\n// ünïcödé comment 😀\nfunc grüße(名前: string) -> string { return \"😀\" + 名前; }\n   func 😀x() {}\nstruct Größe { int ä; }\n"


def all_requests(uri, lines, base_id=100):
    """Every text-document request, at every given line; returns (messages, ids)"""
    out = []
    ids = []
    i = base_id
    simple = ["textDocument/references", "textDocument/completion", "textDocument/semanticTokens/full",
              "textDocument/inlayHint", "textDocument/codeAction", "textDocument/foldingRange",
              "textDocument/selectionRange", "textDocument/documentSymbol", "textDocument/formatting",
              "textDocument/prepareCallHierarchy", "textDocument/prepareTypeHierarchy"]
    for m in simple:
        out.append(req(i, m, td(uri)))
        ids.append(i)
        i += 1
    for ln in lines:
        for m in ("textDocument/hover", "textDocument/definition", "textDocument/signatureHelp"):
            out.append(req(i, m, td(uri, ln)))
            ids.append(i)
            i += 1
        out.append(req(i, "textDocument/rename", td(uri, ln, newName="renamed")))
        ids.append(i)
        i += 1
    for m in ("callHierarchy/incomingCalls", "callHierarchy/outgoingCalls", "typeHierarchy/supertypes", "typeHierarchy/subtypes"):
        out.append(req(i, m, {"item": {"name": "x"}}))
        ids.append(i)
        i += 1
    return out, ids


def doc_session(uri, text, lines=None):
    if lines is None:
        lines = list(range(0, text.count("\n") + 2))
    msgs, ids = all_requests(uri, lines)
    steps = [("send", req(1, "initialize", {"capabilities": {}})), ("await", [1]),
             ("send", did_open(uri, text)), ("sleep", 0.05)]
    for m in msgs:
        steps.append(("send", m))
    steps.append(("await", ids))
    steps.append(("send", req(2, "workspace/symbol", {"query": ""})))
    steps.append(("await", [2]))
    steps.append(("send", req(3, "shutdown")))
    steps.append(("await", [3]))
    steps.append(("send", note("exit")))
    return steps, [2]


def cases(repo: Path, corpus_limit: int):
    out = []
    out.append(("sample", *doc_session("file:///w/sample.sal", SAMPLE)))
    out.append(("non_ascii", *doc_session("file:///w/u.sal", NON_ASCII)))
    out.append(("bom_crlf", *doc_session("file:///w/b.sal", "\ufeffmodule a;\r\n\r\nfunc f() -> int {\r\n    return 1;\r\n}\r\n")))
    out.append(("parse_error", *doc_session("file:///w/e.sal", "module a;\nfunc f( {\n")))
    out.append(("lex_error", *doc_session("file:///w/l.sal", "func f() { let s = \"unterminated;\n}\n")))
    out.append(("empty_doc", *doc_session("file:///w/empty.sal", "")))
    out.append(("no_module", *doc_session("file:///w/n.sal", "func a() {}\nfunc b(x: int) {}\nstruct S {}\n")))
    # robustness
    init = [("send", req(1, "initialize", {})), ("await", [1])]
    out.append(("malformed_json", init + [
        ("send", frame(b"{not json")), ("send", frame(b"\xff\xfe")), ("send", frame(b"[1,2]")),
        ("send", frame(b"{\"id\": 5}")), ("send", b"Content-Length: abc\r\n\r\n"),
        ("send", b"Content-Length: 0\r\n\r\n"), ("send", b"X-Other: 1\r\nContent-Length: 2\r\n\r\n{}"),
        ("send", frame(b'{"jsonrpc":"2.0","id":7,"method":"shutdown"}')), ("await", [7]),
        ("send", note("exit"))], []))
    out.append(("unknown_method", init + [
        ("send", req(2, "textDocument/nope", {})), ("send", req("s", "$/x")), ("send", req(None, "foo")),
        ("send", req(2.5, "shutdown")), ("send", req(4, "exit")), ("await", [2, "s", None, 2.5, 4]),
        ("send", note("unknown/notification", {})), ("send", note("exit"))], []))
    out.append(("before_initialize", [
        ("send", did_open("file:///w/x.sal", "func a() {}\n")),
        ("send", req(1, "textDocument/hover", td("file:///w/x.sal", 0))),
        ("send", req(2, "textDocument/documentSymbol", td("file:///w/x.sal"))),
        ("await", [1, 2]), ("send", req(3, "initialize", {})), ("await", [3]), ("send", note("exit"))], []))
    out.append(("shutdown_exit", init + [("send", req(2, "shutdown")), ("await", [2]), ("send", note("exit")),
                                         ("sleep", 0.2)], []))
    out.append(("eof_without_exit", init + [("send", did_change("file:///w/x.sal", "func a() {}"))], []))
    out.append(("params_edge", init + [
        ("send", did_open("file:///w/p.sal", "func a() {}\nfunc b() {}\n")),
        ("send", req(2, "textDocument/hover", {"textDocument": {"uri": "file:///w/p.sal"}, "position": {"line": 1.0}})),
        ("send", req(3, "textDocument/hover", {"textDocument": {"uri": "file:///w/p.sal"}, "position": {"line": -1}})),
        ("send", req(4, "textDocument/hover", {"textDocument": {"uri": "file:///w/p.sal"}, "position": {"line": 18446744073709551615}})),
        ("send", req(5, "textDocument/hover", {"textDocument": {"uri": 5}, "position": {"line": 0}})),
        ("send", req(6, "textDocument/rename", {"textDocument": {"uri": "file:///w/p.sal"}, "position": {"line": 1}})),
        ("send", req(7, "textDocument/rename", {"position": {"line": 1}, "newName": 3})),
        ("send", req(8, "textDocument/definition")), ("send", req(9, "textDocument/formatting", "str")),
        ("await", [2, 3, 4, 5, 6, 7, 8, 9]),
        ("send", note("textDocument/didOpen", {"textDocument": {"uri": "file:///w/q.sal", "version": 1.0, "text": "func q() {}"}})),
        ("send", note("textDocument/didOpen", {"textDocument": {"uri": "file:///w/q.sal", "version": 1}})),
        ("send", note("textDocument/didChange", {"textDocument": {"uri": "file:///w/p.sal", "version": 3}, "contentChanges": []})),
        ("send", note("textDocument/didChange", {"textDocument": {"uri": "file:///w/p.sal", "version": 3},
                                                 "contentChanges": [{"text": "func x() {}"}, {"text": "func y() {}\nfunc z() {}"}]})),
        ("sleep", 0.5), ("send", req(10, "textDocument/documentSymbol", td("file:///w/p.sal"))),
        ("send", req(11, "workspace/symbol", {})), ("await", [10, 11]),
        ("send", note("textDocument/didClose", {"textDocument": {"uri": "file:///w/p.sal"}})),
        ("send", req(12, "textDocument/documentSymbol", td("file:///w/p.sal"))),
        ("send", req(13, "textDocument/selectionRange", td("file:///w/p.sal"))), ("await", [12, 13]),
        ("send", note("exit"))], [11]))
    out.append(("debounce", init + [
        ("send", did_open("file:///w/d.sal", "func a() {}\n")),
        ("send", did_change("file:///w/d.sal", "func a( {\n", 2)),
        ("send", did_change("file:///w/d.sal", "func a() {}\n", 3)),
        ("sleep", 0.6),
        ("send", did_change("file:///w/d.sal", "func ( {\n", 4)),
        ("sleep", 0.6),
        ("send", note("textDocument/didClose", {"textDocument": {"uri": "file:///w/d.sal"}})),
        ("send", did_change("file:///w/gone.sal", "x", 1)),
        ("sleep", 0.1), ("send", note("textDocument/didClose", {"textDocument": {"uri": "file:///w/gone.sal"}})),
        ("sleep", 0.5), ("send", req(9, "shutdown")), ("await", [9]), ("send", note("exit"))], []))
    out.append(("multi_doc", init + [
        ("send", did_open("file:///w/a.sal", "func a1() {}\nfunc a2() {}\n")),
        ("send", did_open("file:///w/b.sal", "func b1() {}\n")),
        ("send", did_open("file:///w/c.sal", "func ( {\n")),
        ("send", req(2, "workspace/symbol", {"query": "a"})), ("await", [2]), ("send", note("exit"))], [2]))
    # one document changed 200 times: answers must match, and the port's memory must not grow with it
    big = SAMPLE * 40
    churn = init + [("send", did_open("file:///w/big.sal", big)), ("send", req(2, "textDocument/documentSymbol", td("file:///w/big.sal"))),
                    ("await", [2])]
    for k in range(200):
        churn.append(("send", did_change("file:///w/big.sal", big + f"\nfunc v{k}() {{}}\n", k + 2)))
        if k % 10 == 9:
            churn.append(("send", req(1000 + k, "textDocument/documentSymbol", td("file:///w/big.sal"))))
            churn.append(("await", [1000 + k]))
        if k == 49:
            churn.append(("rss", "after50"))
    churn.append(("sleep", 0.6))
    churn.append(("rss", "after200"))
    churn.append(("send", req(3, "textDocument/semanticTokens/full", td("file:///w/big.sal"))))
    churn.append(("await", [3]))
    churn.append(("send", note("exit")))
    out.append(("churn_200", churn, []))
    # repository corpus: each file opened alone, every request on every declaration line
    files = []
    for rel in ("tools/salivosyntax/src", "tools/salivofmt/src", "tools/salivo-lsp/src", "std", "tests", "examples"):
        d = repo / rel
        if d.is_dir():
            files.extend(sorted(p for p in d.rglob("*.sal") if "target" not in p.parts))
    for p in files[:corpus_limit]:
        try:
            text = p.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue
        uri = "file:///corpus/" + p.relative_to(repo).as_posix()
        lines = [i for i, l in enumerate(text.splitlines()) if any(k in l for k in ("func ", "struct ", "enum "))][:40]
        out.append(("corpus:" + p.relative_to(repo).as_posix(), *doc_session(uri, text, lines)))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rust", default=str(REPO / "target/release/salivo-lsp"))
    ap.add_argument("--sut", required=True)
    ap.add_argument("--corpus", type=int, default=60, help="how many repository .sal files to open")
    ap.add_argument("--only", default="")
    ap.add_argument("--leak-kb", type=int, default=4096, help="largest RSS growth from change 50 to 200")
    ap.add_argument("--salivofmt", default="", help="the Salivo salivofmt binary: for a difference only in formatting "
                    "results, check that the port's text is what tools/salivofmt prints (the difference is then salivofmt's)")
    a = ap.parse_args()
    env = dict(os.environ)
    env.pop("SALIVO_LSP_STAGE3_CHECK", None)
    rust, sut = Path(a.rust), Path(a.sut)
    total = diff = crash = excluded = fmt_only = 0
    for name, steps, unordered in cases(REPO, a.corpus):
        if a.only and a.only not in name:
            continue
        total += 1
        d, c, r, s = compare(name, steps, rust, sut, env, unordered)
        if name == "churn_200":
            m = s["rss"]
            grow = m.get("after200", -1) - m.get("after50", -1)
            note_rss = f" sut rss after50={m.get('after50')}kB after200={m.get('after200')}kB (rust {r['rss']})"
            if m.get("after50", -1) < 0 or m.get("after200", -1) < 0:
                # the memory of the server could not be read here: reported, not counted as a crash
                note_rss = " memory not measured (the server's resident memory could not be read on this system)"
            elif grow > a.leak_kb:
                c.append(f"leak: grew {grow} kB" + note_rss)
            print(f"  churn_200:{note_rss}")
        if name in EXCLUDED and (d or c):
            excluded += 1
            print(f"EXCLUDED {name}: {EXCLUDED[name]}")
            continue
        if c:
            crash += 1
            print(f"CRASH {name}: " + "; ".join(c))
        if d:
            diff += 1
            label = "DIFF"
            fmt_ids = ("id 104:", "id 108:")  # codeAction and formatting in doc_session
            if a.salivofmt and name.startswith("corpus:") and all(x.startswith(fmt_ids) for x in d):
                src = (REPO / name[len("corpus:"):]).read_bytes()
                want = subprocess.run([a.salivofmt, "--stdin"], input=src, capture_output=True).stdout.decode("utf-8")
                got = [m for m in s["msgs"] if isinstance(m, dict) and m.get("id") == 108]
                if got and got[0].get("result") and got[0]["result"][0].get("new_text") == want:
                    label = "DIFF(salivofmt)"
                    fmt_ids_note = "formatting only; the port's text is exactly tools/salivofmt's output"
                    d = [fmt_ids_note] + d
                    fmt_only += 1
            print(f"{label} {name}: " + " | ".join(d[:3]))
        if not c and not d:
            print(f"OK {name}")
    print(f"TOTAL cases={total} diff={diff} crash={crash} excluded={excluded}" + (f" (of the diffs, salivofmt-only={fmt_only})" if a.salivofmt else ""))
    sys.exit(0 if diff == 0 and crash == 0 else 1)


if __name__ == "__main__":
    main()
