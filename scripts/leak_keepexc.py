# SPDX-License-Identifier: FSL-1.1-ALv2
"""Regression check for a parameter a function keeps without a copy: `setNodes(p, n)` returns a new struct holding `n`.
The callers pass a view of their own struct's field (`truncate` returns its argument) and then replace the struct, so the
callee must hold a copy. A compiler that skips that copy while the summary of the function does not say so (the
parserSetNodes crash of the self-built compiler) leaves the returned struct pointing into the destroyed one.

    python scripts/leak_keepexc.py --salivoc PATH

Compiles a small program shaped like the parser's `parsePostfix` and checks the emitted LLVM IR: `setNodes` must copy its
vector parameter. Prints OK and exits 0, or says what is missing and exits 1.
"""
import argparse
import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
PROGRAM = r"""module main;
><salivo.std.core::{outln};
><salivo.std.collections::{Vec, vecNew, push, get, veclen, truncate, HashMap, mapNew, put, has};

pub struct Token { kind: int, text: string, line: int }
pub struct AstNode { id: int, kind: int, name: string, line: int, type_name: string, val_text: string, parent_id: int, op: string, str_val: string }
pub struct Parser {
    Vec<Token> tokens;
    int cursor;
    int next_node_id;
    Vec<AstNode> nodes;
    int current_fn_id;
    HashMap<string, int> enum_discs;
}

pub func createAstNodeFull(id: int, kind: int, name: string, line: int, type_name: string, val_text: string, parent_id: int, op: string, str_val: string) -> AstNode {
    return AstNode { id: id, kind: kind, name: name, line: line, type_name: type_name, val_text: val_text, parent_id: parent_id, op: op, str_val: str_val };
}
pub func parserPeek(p: Parser) -> Token {
    let len_toks = veclen<Token>(p.tokens);
    if (p.cursor >= len_toks) { return get<Token>(p.tokens, len_toks - 1); }
    return get<Token>(p.tokens, p.cursor);
}
pub func parserIsEof(p: Parser) -> bool {
    let len_toks = veclen<Token>(p.tokens);
    if (p.cursor >= len_toks) { return true; }
    let tok = parserPeek(p);
    return tok.kind == 0;
}
pub func parserAdvance(p: Parser) -> Parser {
    return Parser { tokens: p.tokens, cursor: p.cursor + 1, next_node_id: p.next_node_id, nodes: p.nodes, current_fn_id: p.current_fn_id, enum_discs: p.enum_discs };
}
pub func parserSetNodes(p: Parser, nodes: Vec<AstNode>) -> Parser {
    return Parser { tokens: p.tokens, cursor: p.cursor, next_node_id: p.next_node_id, nodes: nodes, current_fn_id: p.current_fn_id, enum_discs: p.enum_discs };
}
pub func parserEmitNode(p: Parser, node: AstNode) -> Parser {
    return Parser { tokens: p.tokens, cursor: p.cursor, next_node_id: p.next_node_id + 1, nodes: push<AstNode>(p.nodes, node), current_fn_id: p.current_fn_id, enum_discs: p.enum_discs };
}
pub func parserEmitFull(p: Parser, kind: int, name: string, line: int, type_name: string, val: string, op: string) -> Parser {
    let node = createAstNodeFull(p.next_node_id, kind, name, line, type_name, val, p.current_fn_id, op, val);
    return parserEmitNode(p, node);
}
pub func parsePrimary(p: Parser) -> Parser {
    let mut cur_p = p;
    let tok = parserPeek(cur_p);
    cur_p = parserAdvance(cur_p);
    return parserEmitFull(cur_p, 5, tok.text, tok.line, "int", tok.text, "lit");
}
pub func parsePostfix(p: Parser) -> Parser {
    let mut cur_p = parsePrimary(p);
    while (!parserIsEof(cur_p)) {
        let tok = parserPeek(cur_p);
        if (tok.kind == 1) {
            cur_p = parserAdvance(cur_p);
            cur_p = parserEmitFull(cur_p, 6, "?", tok.line, "try", "", "");
        } else if (tok.kind == 2) {
            cur_p = parserAdvance(cur_p);
            if (!parserIsEof(cur_p) && parserPeek(cur_p).kind == 3) {
                let variant_tok = parserPeek(cur_p);
                cur_p = parserAdvance(cur_p);
                let mut enum_name = "";
                let n_count = veclen<AstNode>(cur_p.nodes);
                if (n_count > 0) {
                    let prev_node = get<AstNode>(cur_p.nodes, n_count - 1);
                    enum_name = "" + prev_node.name;
                    let trimmed_nodes = truncate<AstNode>(cur_p.nodes, n_count - 1);
                    cur_p = parserSetNodes(cur_p, trimmed_nodes);
                }
                cur_p = parserEmitFull(cur_p, 7, enum_name + "::" + variant_tok.text, variant_tok.line, enum_name, "0", "enum");
            }
        } else {
            cur_p = parserAdvance(cur_p);
        }
    }
    return cur_p;
}

func main() -> int {
    let mut toks = vecNew<Token>();
    toks = push<Token>(toks, Token { kind: 4, text: "Alpha_long_enough_name_x", line: 1 });
    for (let mut i = 0; i < 40; i = i + 1) {
        toks = push<Token>(toks, Token { kind: 2, text: "::", line: 2 });
        toks = push<Token>(toks, Token { kind: 3, text: "Variant" + intstr(i) + "_long_text_value", line: 2 });
        toks = push<Token>(toks, Token { kind: 1, text: "?", line: 3 });
    }
    toks = push<Token>(toks, Token { kind: 0, text: "eof", line: 9 });
    let p = Parser { tokens: toks, cursor: 0, next_node_id: 1, nodes: vecNew<AstNode>(), current_fn_id: 0, enum_discs: mapNew<string, int>() };
    let r = parsePostfix(p);
    let mut s = 0;
    for (let mut i = 0; i < veclen<AstNode>(r.nodes); i = i + 1) { s = s + len(get<AstNode>(r.nodes, i).name); }
    outln($"nodes={veclen<AstNode>(r.nodes)} s={s} last={get<AstNode>(r.nodes, veclen<AstNode>(r.nodes) - 1).name}");
    return 0;
}
"""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--salivoc", required=True)
    a = ap.parse_args()
    with tempfile.TemporaryDirectory() as d:
        src = os.path.join(d, "keepexc.sal")
        exe = os.path.join(d, "keepexc.exe")
        with open(src, "w", encoding="utf-8") as fh:
            fh.write(PROGRAM)
        env = dict(os.environ, SALIVO_BACKEND="llvm", SALIVO_OPT="1", SALIVO_SOURCE_FILE=src, SALIVO_BOOTSTRAP_OUTPUT=exe,
                   SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ROOT, "std"))
        r = subprocess.run([a.salivoc], env=env, capture_output=True, text=True, timeout=300)
        if not os.path.exists(exe + ".ll"):
            print("FAIL: no IR written\n" + (r.stdout + r.stderr)[-600:])
            return 1
        with open(exe + ".ll", encoding="utf-8", errors="replace") as fh:
            ir = fh.read()
        m = re.search(r"^define i64 @parserSetNodes\(.*?^}", ir, re.M | re.S)
        if not m:
            print("FAIL: parserSetNodes not found in the IR")
            return 1
        if not re.search(r"__salivo_nclone_Vec_\w*AstNode", m.group(0)):
            print("FAIL: parserSetNodes stores its vector parameter without a copy")
            return 1
        run = subprocess.run([exe], capture_output=True, text=True, timeout=60)
        if run.returncode != 0 or "nodes=41" not in run.stdout:
            print("FAIL: program output: " + run.stdout.strip()[-200:])
            return 1
    print("OK keep without copy")
    return 0


if __name__ == "__main__":
    sys.exit(main())
