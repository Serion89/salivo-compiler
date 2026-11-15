// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Async desugaring (Stage 36.1). The self-hosted compiler runs the same transformation
//! (`compiler/stage3/main.sal`, `desugarAsync`), so both compilers accept the same programs.
//!
//! Salivo tasks are stackful (each runs on its own fiber), so `async`/`await` need no state
//! machine: they are sugar over the `salivo.std.runtime` task API.
//!
//! * `await <operand>` becomes `asyncJoin(<operand>)`: wait for the task, release it, and yield
//!   `Result<int, AioError>`.
//! * `[pub] async func f(params) [-> int] { body }` is renamed in place to `fAsyncBody` (so line
//!   numbers do not move). A wrapper `f(params) -> Task` and an entry thunk `fAsyncEntry` are
//!   appended: the wrapper packs the arguments into a runtime argument block and spawns the thunk,
//!   which unpacks them, frees the block and calls the body. Parameters may be `int`, `bool` or
//!   `string` (strings are copied, so the caller's string need not outlive the call).
//! * In a file that imports `salivo.std.runtime` (or uses async), every `while`/`for` body starts
//!   with `rtaiosafepoint();`, where the runtime preempts a task whose time slice expired.
//! * The names the rewrite uses (`Task`, `asyncJoin`) are imported when the file does not already
//!   import them, on the module line, so no line numbers move.

use crate::lexer::core::Lexer;
use crate::lexer::token::{Token, TokenKind};

/// Rewrites async syntax and inserts loop safepoints. Returns the input unchanged when the file
/// neither uses async nor imports the runtime. Errors describe unsupported async signatures.
pub fn desugar_async(source: &str) -> Result<String, String> {
    let tokens = match Lexer::new(source).lex() {
        Ok(t) => t,
        Err(_) => return Ok(source.to_string()), // the real lexer pass reports it
    };
    let toks: Vec<&Token> = tokens.iter().filter(|t| t.kind != TokenKind::Eof).collect();

    let imported = runtime_imports(&toks);
    let uses_async = toks
        .iter()
        .any(|t| matches!(t.kind, TokenKind::Async | TokenKind::Await));
    if !uses_async && imported.is_none() {
        return Ok(source.to_string());
    }

    // Edits are (byte position, bytes to remove, text to insert), applied back to front.
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut appended = String::new();
    let mut need_task = false;
    let mut need_join = false;

    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        match t.kind {
            TokenKind::Await => {
                let end = operand_end(&toks, i + 1);
                if end <= i + 1 {
                    return Err(format!(
                        "line {}: `await` needs a task operand",
                        t.span.line
                    ));
                }
                need_join = true;
                edits.push((
                    t.span.start,
                    toks[i + 1].span.start - t.span.start,
                    "asyncJoin(".to_string(),
                ));
                edits.push((toks[end - 1].span.end, 0, ")".to_string()));
            }
            TokenKind::Async => {
                need_task = true;
                appended.push_str(&rewrite_async_func(&toks, i, &mut edits)?);
            }
            TokenKind::While | TokenKind::For => {
                if let Some(lbrace) = loop_body_start(&toks, i) {
                    edits.push((toks[lbrace].span.end, 0, " rtaiosafepoint();".to_string()));
                }
            }
            _ => {}
        }
        i += 1;
    }

    let imported = imported.unwrap_or_default();
    let mut missing = Vec::new();
    if need_task && !imported.iter().any(|n| n == "Task") {
        missing.push("Task");
    }
    if need_join && !imported.iter().any(|n| n == "asyncJoin") {
        missing.push("asyncJoin");
    }
    if !missing.is_empty() {
        let import = format!(" ><salivo.std.runtime::{{{}}};", missing.join(", "));
        edits.push((module_line_end(&toks), 0, import));
    }

    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = source.to_string();
    for (pos, remove, text) in edits {
        out.replace_range(pos..pos + remove, &text);
    }
    if !appended.is_empty() {
        out.push('\n');
        out.push_str(&appended);
    }
    Ok(out)
}

/// Names imported from `salivo.std.runtime` (Some(empty) for a whole-module import), or None.
fn runtime_imports(toks: &[&Token]) -> Option<Vec<String>> {
    let mut found: Option<Vec<String>> = None;
    let mut i = 0;
    while i < toks.len() {
        if toks[i].kind == TokenKind::HeaderImport {
            let mut path = String::new();
            let mut j = i + 1;
            while j < toks.len() && matches!(toks[j].kind, TokenKind::Identifier | TokenKind::Dot) {
                path.push_str(toks[j].lexeme);
                j += 1;
            }
            if path == "salivo.std.runtime" {
                let names = found.get_or_insert_with(Vec::new);
                if j + 1 < toks.len()
                    && toks[j].kind == TokenKind::ColonColon
                    && toks[j + 1].kind == TokenKind::LBrace
                {
                    let mut k = j + 2;
                    while k < toks.len() && toks[k].kind != TokenKind::RBrace {
                        if toks[k].kind == TokenKind::Identifier {
                            names.push(toks[k].lexeme.to_string());
                        }
                        k += 1;
                    }
                }
            }
            i = j;
        }
        i += 1;
    }
    found
}

/// Index just past a balanced group starting at `open` (a `(` or `[` token).
fn group_end(toks: &[&Token], open: usize) -> usize {
    let (o, c) = match toks[open].kind {
        TokenKind::LBracket => (TokenKind::LBracket, TokenKind::RBracket),
        TokenKind::LBrace => (TokenKind::LBrace, TokenKind::RBrace),
        _ => (TokenKind::LParen, TokenKind::RParen),
    };
    let mut depth = 0i32;
    let mut k = open;
    while k < toks.len() {
        if toks[k].kind == o {
            depth += 1;
        } else if toks[k].kind == c {
            depth -= 1;
            if depth == 0 {
                return k + 1;
            }
        }
        k += 1;
    }
    toks.len()
}

/// End (exclusive) of the operand of `await`: a primary expression with its postfix chain.
fn operand_end(toks: &[&Token], start: usize) -> usize {
    if start >= toks.len() {
        return start;
    }
    let mut k = match toks[start].kind {
        TokenKind::LParen => group_end(toks, start),
        TokenKind::Identifier
        | TokenKind::Integer
        | TokenKind::StringLiteral
        | TokenKind::True
        | TokenKind::False => start + 1,
        _ => return start,
    };
    loop {
        if k + 1 < toks.len()
            && matches!(toks[k].kind, TokenKind::Dot | TokenKind::ColonColon)
            && toks[k + 1].kind == TokenKind::Identifier
        {
            k += 2;
        } else if k < toks.len() && matches!(toks[k].kind, TokenKind::LParen | TokenKind::LBracket)
        {
            k = group_end(toks, k);
        } else if k < toks.len()
            && toks[k].kind == TokenKind::LBrace
            && struct_literal_follows(toks, k)
        {
            k = group_end(toks, k); // `await Task { handle: h }`
        } else {
            return k;
        }
    }
}

fn struct_literal_follows(toks: &[&Token], lbrace: usize) -> bool {
    lbrace + 2 < toks.len()
        && toks[lbrace + 1].kind == TokenKind::Identifier
        && toks[lbrace + 2].kind == TokenKind::Colon
        && lbrace > 0
        && toks[lbrace - 1]
            .lexeme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase())
}

/// For a `while`/`for` token, the index of the `{` opening its body.
fn loop_body_start(toks: &[&Token], kw: usize) -> Option<usize> {
    if kw + 1 >= toks.len() || toks[kw + 1].kind != TokenKind::LParen {
        return None;
    }
    let after = group_end(toks, kw + 1);
    (after < toks.len() && toks[after].kind == TokenKind::LBrace).then_some(after)
}

/// Byte offset right after `module x.y;` (or 0 when the file has no module line).
fn module_line_end(toks: &[&Token]) -> usize {
    if let Some(m) = toks.iter().position(|t| t.kind == TokenKind::Module) {
        if let Some(semi) = toks[m..]
            .iter()
            .position(|t| t.kind == TokenKind::Semicolon)
        {
            return toks[m + semi].span.end;
        }
    }
    0
}

struct AsyncParam {
    name: String,
    ty: String,
}

/// Handles `[pub] async func NAME(params) [-> int] {`; `at` indexes the `async` token.
fn rewrite_async_func(
    toks: &[&Token],
    at: usize,
    edits: &mut Vec<(usize, usize, String)>,
) -> Result<String, String> {
    let line = toks[at].span.line;
    let is_pub = at > 0 && toks[at - 1].kind == TokenKind::Pub;
    if at + 2 >= toks.len()
        || toks[at + 1].kind != TokenKind::Func
        || toks[at + 2].kind != TokenKind::Identifier
    {
        return Err(format!(
            "line {}: `async` must be followed by `func <name>`",
            line
        ));
    }
    let name = toks[at + 2].lexeme.to_string();
    let open = at + 3;
    if open >= toks.len() || toks[open].kind != TokenKind::LParen {
        return Err(format!(
            "line {}: async func `{}` has no parameter list",
            line, name
        ));
    }
    let close = group_end(toks, open) - 1;

    // Parameters: `name: type` or `type name`, separated by commas.
    let mut params = Vec::new();
    let mut k = open + 1;
    while k < close {
        let mut e = k;
        while e < close && toks[e].kind != TokenKind::Comma {
            e += 1;
        }
        let seg = &toks[k..e];
        let (pname, pty) = if seg.len() == 3 && seg[1].kind == TokenKind::Colon {
            (seg[0].lexeme, seg[2].lexeme)
        } else if seg.len() == 2 {
            (seg[1].lexeme, seg[0].lexeme)
        } else {
            return Err(format!(
                "line {}: async func `{}`: unsupported parameter",
                line, name
            ));
        };
        if !matches!(pty, "int" | "bool" | "string") {
            return Err(format!(
                "line {}: async func `{}`: parameter `{}` has type `{}`; async parameters must be int, bool or string",
                line, name, pname, pty
            ));
        }
        params.push(AsyncParam {
            name: pname.to_string(),
            ty: pty.to_string(),
        });
        k = e + 1;
    }

    let mut body_brace = close + 1;
    let mut returns_int = false;
    if body_brace < toks.len() && toks[body_brace].kind == TokenKind::Arrow {
        if body_brace + 1 < toks.len() && toks[body_brace + 1].kind == TokenKind::Int {
            returns_int = true;
            body_brace += 2;
        } else {
            return Err(format!(
                "line {}: async func `{}` must return int (or nothing)",
                line, name
            ));
        }
    }
    if body_brace >= toks.len() || toks[body_brace].kind != TokenKind::LBrace {
        return Err(format!("line {}: async func `{}` has no body", line, name));
    }

    // In place: drop `async`, rename the function to its body name.
    edits.push((
        toks[at].span.start,
        toks[at + 1].span.start - toks[at].span.start,
        String::new(),
    ));
    edits.push((
        toks[at + 2].span.start,
        toks[at + 2].span.end - toks[at + 2].span.start,
        format!("{}AsyncBody", name),
    ));

    let sig: Vec<String> = params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty))
        .collect();
    let args: Vec<String> = params.iter().map(|p| p.name.clone()).collect();
    let mut wrapper = format!(
        "{}func {}({}) -> Task {{ let asyncArgs = ",
        if is_pub { "pub " } else { "" },
        name,
        sig.join(", ")
    );
    let mut entry = format!("func {}AsyncEntry(asyncArgs: int) -> int {{ ", name);
    if params.is_empty() {
        wrapper.push_str("0; ");
    } else {
        wrapper.push_str(&format!("rtaioargnew({}); ", params.len()));
        for (idx, p) in params.iter().enumerate() {
            match p.ty.as_str() {
                "string" => {
                    wrapper.push_str(&format!(
                        "rtaioargsettext(asyncArgs, {}, {}); ",
                        idx, p.name
                    ));
                    entry.push_str(&format!(
                        "let {} = rtaioargstr(asyncArgs, {}); ",
                        p.name, idx
                    ));
                }
                "bool" => {
                    wrapper.push_str(&format!(
                        "let mut asyncFlag{} = 0; if ({}) {{ asyncFlag{} = 1; }} rtaioargsetint(asyncArgs, {}, asyncFlag{}); ",
                        idx, p.name, idx, idx, idx
                    ));
                    entry.push_str(&format!(
                        "let {} = rtaioargint(asyncArgs, {}) != 0; ",
                        p.name, idx
                    ));
                }
                _ => {
                    wrapper.push_str(&format!("rtaioargsetint(asyncArgs, {}, {}); ", idx, p.name));
                    entry.push_str(&format!(
                        "let {} = rtaioargint(asyncArgs, {}); ",
                        p.name, idx
                    ));
                }
            }
        }
        entry.push_str("rtaioargfree(asyncArgs); ");
    }
    wrapper.push_str(&format!(
        "let asyncHandle = rtaiospawn({}AsyncEntry, asyncArgs); ",
        name
    ));
    if !params.is_empty() {
        wrapper.push_str("if (asyncHandle < 0) { rtaioargfree(asyncArgs); } ");
    }
    wrapper.push_str("return Task { handle: asyncHandle }; }\n");
    if returns_int {
        entry.push_str(&format!(
            "return {}AsyncBody({}); }}\n",
            name,
            args.join(", ")
        ));
    } else {
        entry.push_str(&format!(
            "{}AsyncBody({}); return 0; }}\n",
            name,
            args.join(", ")
        ));
    }
    Ok(format!("{}{}", wrapper, entry))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untouched_without_runtime() {
        let src = "module main;\npub func main() -> int { while (true) { } return 0; }\n";
        assert_eq!(desugar_async(src).unwrap(), src);
    }

    #[test]
    fn await_and_async_func() {
        let src = "module main;\n><salivo.std.runtime::{Task};\nasync func work(n: int, label: string) -> int {\n    return n;\n}\npub func main() -> int {\n    let r = await work(1, \"a\");\n    return 0;\n}\n";
        let out = desugar_async(src).unwrap();
        assert!(out.contains("func workAsyncBody(n: int, label: string) -> int"));
        assert!(out.contains("let r = asyncJoin(work(1, \"a\"));"));
        assert!(out.contains("func work(n: int, label: string) -> Task"));
        assert!(out.contains("rtaioargsettext(asyncArgs, 1, label);"));
        assert!(out.contains("module main; ><salivo.std.runtime::{asyncJoin};"));
        // lines of the original program do not move
        assert_eq!(
            out.lines().nth(6).unwrap(),
            "    let r = asyncJoin(work(1, \"a\"));"
        );
    }

    #[test]
    fn safepoints_in_runtime_programs() {
        let src = "module main;\n><salivo.std.runtime::{sleep};\npub func main() -> int { let mut i = 0; while (i < 3) { i = i + 1; } for (let mut j = 0; j < 2; j = j + 1) { } return 0; }\n";
        let out = desugar_async(src).unwrap();
        assert_eq!(out.matches("rtaiosafepoint();").count(), 2);
    }

    #[test]
    fn rejects_unsupported_parameter() {
        let src = "module main;\nasync func f(v: Vec<int>) -> int { return 0; }\n";
        assert!(desugar_async(src).is_err());
    }
}
