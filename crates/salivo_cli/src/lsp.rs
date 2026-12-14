// SPDX-License-Identifier: FSL-1.1-ALv2
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::formatter::{Formatter, FormatterConfig};
use crate::linter::{LintSeverity, LinterConfig, LinterEngine};
use crate::pipeline::CompilationPipeline;
use salivo_frontend::ast::*;
use salivo_semantic::analyzer::SemanticModel;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspConfig {
    pub completion_snippets: bool,
    pub semantic_tokens: bool,
    pub inlay_hints: bool,
    pub format_on_save: bool,
}

impl Default for LspConfig {
    fn default() -> Self {
        Self {
            completion_snippets: true,
            semantic_tokens: true,
            inlay_hints: true,
            format_on_save: true,
        }
    }
}

impl LspConfig {
    pub fn load_from_file(path: &Path) -> Self {
        if path.exists() {
            if let Ok(content) = fs::read_to_string(path) {
                if let Ok(cfg) = toml::from_str::<LspConfig>(&content) {
                    return cfg;
                }
            }
        }
        LspConfig::default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspPosition {
    pub line: usize,
    pub character: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspRange {
    pub start: LspPosition,
    pub end: LspPosition,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspLocation {
    pub uri: String,
    pub range: LspRange,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspDiagnostic {
    pub range: LspRange,
    pub severity: u32,
    pub code: String,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspDocumentSymbol {
    pub name: String,
    pub kind: u32,
    pub range: LspRange,
    pub selection_range: LspRange,
    pub children: Option<Vec<LspDocumentSymbol>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspTextEdit {
    pub range: LspRange,
    pub new_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspCompletionItem {
    pub label: String,
    pub kind: u32,
    pub detail: Option<String>,
    pub documentation: Option<String>,
    pub insert_text: Option<String>,
    pub insert_text_format: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspParameterInformation {
    pub label: String,
    pub documentation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspSignatureInformation {
    pub label: String,
    pub documentation: Option<String>,
    pub parameters: Vec<LspParameterInformation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspSignatureHelp {
    pub signatures: Vec<LspSignatureInformation>,
    pub active_signature: Option<u32>,
    pub active_parameter: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspInlayHint {
    pub position: LspPosition,
    pub label: String,
    pub kind: u32, // 1: Type, 2: Parameter
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspFoldingRange {
    pub start_line: usize,
    pub end_line: usize,
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspSelectionRange {
    pub range: LspRange,
    pub parent: Option<Box<LspSelectionRange>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspCodeAction {
    pub title: String,
    pub kind: String,
    pub edit: Option<LspWorkspaceEdit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspWorkspaceEdit {
    pub changes: HashMap<String, Vec<LspTextEdit>>,
}

pub struct DocumentCache {
    pub uri: String,
    pub version: i32,
    // Declared before `text`: `program` borrows `text`'s heap buffer and must drop first.
    pub program: Option<Program<'static>>,
    pub semantic_model: Option<SemanticModel>,
    pub parse_error: Option<String>,
    pub text: String,
}

pub struct CompilerService {
    pub documents: HashMap<String, DocumentCache>,
    pub config: LspConfig,
    pub linter_config: LinterConfig,
}

impl CompilerService {
    pub fn new() -> Self {
        let config = LspConfig::load_from_file(Path::new("salivo-lsp.toml"));
        let linter_config = LinterConfig::load_from_file(Path::new("salivolint.toml"));
        Self {
            documents: HashMap::new(),
            config,
            linter_config,
        }
    }

    pub fn update_document(&mut self, uri: &str, version: i32, text: &str) {
        self.documents.insert(
            uri.to_string(),
            DocumentCache {
                uri: uri.to_string(),
                version,
                text: salivo_common::source::strip_bom(text).to_string(),
                program: None,
                semantic_model: None,
                parse_error: None,
            },
        );
    }

    /// Parse and analyze `uri` once per change; handlers reuse the cached AST.
    pub fn ensure_parsed(&mut self, uri: &str) {
        let Some(doc) = self.documents.get_mut(uri) else {
            return;
        };
        if doc.program.is_some() || doc.parse_error.is_some() {
            return;
        }
        // SAFETY: the slice points into `doc.text`'s heap buffer, which is never mutated or
        // freed while `program` is alive (the whole DocumentCache is replaced on change, and
        // `program` is dropped before `text`).
        let src: &'static str =
            unsafe { std::mem::transmute::<&str, &'static str>(doc.text.as_str()) };
        let pipe = CompilationPipeline::new(src, false);
        match pipe.run_frontend() {
            Ok(p) => {
                doc.semantic_model = Some(
                    pipe.run_semantic(&p)
                        .unwrap_or_else(|_| SemanticModel::new()),
                );
                doc.program = Some(p);
            }
            Err(e) => doc.parse_error = Some(format!("{:?}", e)),
        }
    }

    pub fn ensure_all_parsed(&mut self) {
        let uris: Vec<String> = self.documents.keys().cloned().collect();
        for u in uris {
            self.ensure_parsed(&u);
        }
    }

    pub fn remove_document(&mut self, uri: &str) {
        self.documents.remove(uri);
    }
}

pub struct LspServer {
    pub service: CompilerService,
    pub pending_diagnostics: HashMap<String, std::time::Instant>,
}

impl LspServer {
    pub fn new() -> Self {
        Self {
            service: CompilerService::new(),
            pending_diagnostics: HashMap::new(),
        }
    }

    pub fn handle_request(&mut self, id: Value, method: &str, params: Value) -> Value {
        self.service.ensure_all_parsed();
        match method {
            "initialize" => self.handle_initialize(id),
            "shutdown" => serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": null }),
            "textDocument/hover" => self.handle_hover(id, params),
            "textDocument/definition" => self.handle_definition(id, params),
            "textDocument/references" => self.handle_references(id, params),
            "textDocument/completion" => self.handle_completion(id, params),
            "textDocument/signatureHelp" => self.handle_signature_help(id, params),
            "textDocument/semanticTokens/full" => self.handle_semantic_tokens(id, params),
            "textDocument/inlayHint" => self.handle_inlay_hints(id, params),
            "textDocument/rename" => self.handle_rename(id, params),
            "textDocument/codeAction" => self.handle_code_action(id, params),
            "textDocument/foldingRange" => self.handle_folding_range(id, params),
            "textDocument/selectionRange" => self.handle_selection_range(id, params),
            "textDocument/documentSymbol" => self.handle_document_symbol(id, params),
            "workspace/symbol" => self.handle_workspace_symbol(id, params),
            "textDocument/formatting" => self.handle_formatting(id, params),
            "textDocument/prepareCallHierarchy" => self.handle_prepare_call_hierarchy(id, params),
            "callHierarchy/incomingCalls" => self.handle_incoming_calls(id, params),
            "callHierarchy/outgoingCalls" => self.handle_outgoing_calls(id, params),
            "textDocument/prepareTypeHierarchy" => self.handle_prepare_type_hierarchy(id, params),
            "typeHierarchy/supertypes" => self.handle_supertypes(id, params),
            "typeHierarchy/subtypes" => self.handle_subtypes(id, params),
            _ => serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": "Method not found" }
            }),
        }
    }

    pub fn handle_notification(&mut self, method: &str, params: Value) -> Option<Value> {
        match method {
            "textDocument/didOpen" => {
                if let Some(doc) = params.get("textDocument") {
                    let uri = doc.get("uri")?.as_str()?.to_string();
                    let version = doc.get("version")?.as_i64()? as i32;
                    let text = doc.get("text")?.as_str()?.to_string();
                    self.service.update_document(&uri, version, &text);
                    return self.publish_diagnostics(&uri);
                }
            }
            "textDocument/didChange" => {
                if let Some(doc) = params.get("textDocument") {
                    let uri = doc.get("uri")?.as_str()?.to_string();
                    let version = doc.get("version")?.as_i64()? as i32;
                    if let Some(changes) = params.get("contentChanges")?.as_array() {
                        if let Some(last_change) = changes.last() {
                            if let Some(text) = last_change.get("text")?.as_str() {
                                self.service.update_document(&uri, version, text);
                                // Debounced: lsp_main publishes once typing pauses.
                                self.pending_diagnostics.insert(
                                    uri,
                                    std::time::Instant::now()
                                        + std::time::Duration::from_millis(200),
                                );
                                return None;
                            }
                        }
                    }
                }
            }
            "textDocument/didClose" => {
                if let Some(doc) = params.get("textDocument") {
                    if let Some(uri) = doc.get("uri")?.as_str() {
                        self.service.remove_document(uri);
                    }
                }
            }
            _ => {}
        }
        None
    }

    fn handle_initialize(&self, id: Value) -> Value {
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "capabilities": {
                    "textDocumentSync": 1,
                    "hoverProvider": true,
                    "definitionProvider": true,
                    "referencesProvider": true,
                    "completionProvider": { "triggerCharacters": [".", ":"] },
                    "signatureHelpProvider": { "triggerCharacters": ["(", ","] },
                    "semanticTokensProvider": {
                        "legend": {
                            "tokenTypes": ["keyword", "type", "struct", "enum", "function", "variable", "parameter", "property", "constant", "string", "number", "operator"],
                            "tokenModifiers": ["readonly", "static", "mutable"]
                        },
                        "full": true
                    },
                    "inlayHintProvider": true,
                    "renameProvider": true,
                    "codeActionProvider": true,
                    "foldingRangeProvider": true,
                    "selectionRangeProvider": true,
                    "documentSymbolProvider": true,
                    "workspaceSymbolProvider": true,
                    "documentFormattingProvider": true,
                    "callHierarchyProvider": true,
                    "typeHierarchyProvider": true
                },
                "serverInfo": {
                    "name": "salivo-lsp",
                    "version": "1.0.0"
                }
            }
        })
    }

    /// Earliest deadline of a debounced diagnostics run, if any.
    pub fn next_diagnostics_deadline(&self) -> Option<std::time::Instant> {
        self.pending_diagnostics.values().min().copied()
    }

    /// Publish diagnostics for every document whose debounce deadline has passed.
    pub fn take_due_diagnostics(&mut self) -> Vec<Value> {
        let now = std::time::Instant::now();
        let due: Vec<String> = self
            .pending_diagnostics
            .iter()
            .filter(|(_, t)| **t <= now)
            .map(|(u, _)| u.clone())
            .collect();
        let mut out = Vec::new();
        for u in due {
            self.pending_diagnostics.remove(&u);
            if let Some(v) = self.publish_diagnostics(&u) {
                out.push(v);
            }
        }
        out
    }

    fn publish_diagnostics(&mut self, uri: &str) -> Option<Value> {
        self.service.ensure_parsed(uri);
        let doc = self.service.documents.get(uri)?;
        let text = doc.text.as_str();
        let mut lsp_diags = Vec::new();

        let (program, model) = match (doc.program.as_ref(), doc.semantic_model.as_ref()) {
            (Some(p), Some(m)) => (p, m),
            _ => {
                let e = doc.parse_error.clone().unwrap_or_default();
                lsp_diags.push(LspDiagnostic {
                    range: LspRange {
                        start: LspPosition {
                            line: 0,
                            character: 0,
                        },
                        end: LspPosition {
                            line: 0,
                            character: 10,
                        },
                    },
                    severity: 1,
                    code: "syntax_error".to_string(),
                    source: "salivoc".to_string(),
                    message: e,
                });
                return Some(serde_json::json!({
                    "jsonrpc": "2.0",
                    "method": "textDocument/publishDiagnostics",
                    "params": { "uri": uri, "diagnostics": lsp_diags }
                }));
            }
        };

        let mut engine = LinterEngine::new(self.service.linter_config.clone(), text, uri);
        engine.lint(program, model);

        for diag in engine.diagnostics {
            let line = diag.line.saturating_sub(1);
            let col = diag.column.saturating_sub(1);
            let severity = match diag.severity {
                LintSeverity::Deny => 1,
                LintSeverity::Warn => 2,
                LintSeverity::Allow => 3,
            };
            lsp_diags.push(LspDiagnostic {
                range: LspRange {
                    start: LspPosition {
                        line,
                        character: col,
                    },
                    end: LspPosition {
                        line,
                        character: col + 10,
                    },
                },
                severity,
                code: diag.rule_id,
                source: "salivolint".to_string(),
                message: diag.message,
            });
        }

        Some(serde_json::json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": { "uri": uri, "diagnostics": lsp_diags }
        }))
    }

    fn handle_completion(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let mut items = Vec::new();

        // Standard Language Keywords
        let keywords = [
            "func", "let", "if", "else", "while", "for", "struct", "enum", "trait", "impl", "pub",
            "return", "match", "async", "await", "const", "import", "module",
        ];
        for kw in &keywords {
            items.push(LspCompletionItem {
                label: kw.to_string(),
                kind: 14, // Keyword
                detail: Some("Keyword".to_string()),
                documentation: None,
                insert_text: Some(kw.to_string()),
                insert_text_format: Some(1),
            });
        }

        // Builtin Types
        let types = ["int", "bool", "string", "void"];
        for ty in &types {
            items.push(LspCompletionItem {
                label: ty.to_string(),
                kind: 7, // Class/Type
                detail: Some("Primitive Type".to_string()),
                documentation: None,
                insert_text: Some(ty.to_string()),
                insert_text_format: Some(1),
            });
        }

        // Contextual Symbols from AST
        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        match stmt {
                            Statement::Function(f) => {
                                items.push(LspCompletionItem {
                                    label: f.name.to_string(),
                                    kind: 3, // Function
                                    detail: Some("Function".to_string()),
                                    documentation: None,
                                    insert_text: Some(format!("{}($1)", f.name)),
                                    insert_text_format: Some(2), // Snippet
                                });
                            }
                            Statement::StructDeclaration(s) => {
                                items.push(LspCompletionItem {
                                    label: s.name.to_string(),
                                    kind: 22, // Struct
                                    detail: Some("Struct".to_string()),
                                    documentation: None,
                                    insert_text: Some(s.name.to_string()),
                                    insert_text_format: Some(1),
                                });
                            }
                            Statement::EnumDeclaration(e) => {
                                items.push(LspCompletionItem {
                                    label: e.name.to_string(),
                                    kind: 13, // Enum
                                    detail: Some("Enum".to_string()),
                                    documentation: None,
                                    insert_text: Some(e.name.to_string()),
                                    insert_text_format: Some(1),
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": items })
    }

    fn handle_signature_help(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let pos = params.get("position");
        let req_line = pos
            .and_then(|p| p.get("line"))
            .and_then(|l| l.as_u64())
            .unwrap_or(0) as usize
            + 1;

        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        if let Statement::Function(f) = stmt {
                            if f.span.line == req_line {
                                let params_info = f
                                    .parameters
                                    .iter()
                                    .map(|p| LspParameterInformation {
                                        label: format!("{} {}", p.ty.name, p.name),
                                        documentation: None,
                                    })
                                    .collect();

                                let sig_label = format!(
                                    "func {}({})",
                                    f.name,
                                    f.parameters
                                        .iter()
                                        .map(|p| format!("{} {}", p.ty.name, p.name))
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                );
                                return serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": LspSignatureHelp {
                                        signatures: vec![LspSignatureInformation {
                                            label: sig_label,
                                            documentation: Some("Function parameter signature".to_string()),
                                            parameters: params_info,
                                        }],
                                        active_signature: Some(0),
                                        active_parameter: Some(0),
                                    }
                                });
                            }
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": null })
    }

    fn handle_semantic_tokens(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let mut data = Vec::new();

        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                let mut prev_line = 0;
                let mut prev_col = 0;

                for m in &program.modules {
                    for stmt in &m.statements {
                        if let Statement::Function(f) = stmt {
                            let line = f.span.line.saturating_sub(1);
                            let col = f.span.column.saturating_sub(1);

                            let delta_line = line - prev_line;
                            let delta_col = if delta_line == 0 {
                                col.saturating_sub(prev_col)
                            } else {
                                col
                            };

                            data.push(delta_line as u32);
                            data.push(delta_col as u32);
                            data.push(f.name.len() as u32);
                            data.push(4); // Function
                            data.push(0); // Modifiers

                            prev_line = line;
                            prev_col = col;
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": { "data": data } })
    }

    fn handle_inlay_hints(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let mut hints = Vec::new();

        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        if let Statement::Function(f) = stmt {
                            let line = f.span.line.saturating_sub(1);
                            hints.push(LspInlayHint {
                                position: LspPosition {
                                    line,
                                    character: f.span.column + f.name.len(),
                                },
                                label: format!(
                                    " -> {}",
                                    f.return_type
                                        .as_ref()
                                        .map(|r| r.name.to_string())
                                        .unwrap_or_else(|| "void".to_string())
                                ),
                                kind: 1, // Type hint
                            });
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": hints })
    }

    fn handle_rename(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let new_name = params
            .get("newName")
            .and_then(|n| n.as_str())
            .unwrap_or("renamed_symbol");
        let pos = params.get("position");
        let req_line = pos
            .and_then(|p| p.get("line"))
            .and_then(|l| l.as_u64())
            .unwrap_or(0) as usize
            + 1;

        let mut edits = Vec::new();

        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        if let Statement::Function(f) = stmt {
                            if f.span.line == req_line {
                                let line = f.span.line.saturating_sub(1);
                                edits.push(LspTextEdit {
                                    range: LspRange {
                                        start: LspPosition {
                                            line,
                                            character: f.span.column.saturating_sub(1),
                                        },
                                        end: LspPosition {
                                            line,
                                            character: f.span.column + f.name.len(),
                                        },
                                    },
                                    new_text: new_name.to_string(),
                                });
                            }
                        }
                    }
                }
            }
        }

        let mut changes = HashMap::new();
        changes.insert(uri.to_string(), edits);

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": LspWorkspaceEdit { changes } })
    }

    fn handle_code_action(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let mut actions = Vec::new();

        // 1. Format document code action
        if let Some(doc) = self.service.documents.get(uri) {
            if let Ok(formatted) = Formatter::format_source(&doc.text, FormatterConfig::default()) {
                let line_count = doc.text.lines().count();
                let mut changes = HashMap::new();
                changes.insert(
                    uri.to_string(),
                    vec![LspTextEdit {
                        range: LspRange {
                            start: LspPosition {
                                line: 0,
                                character: 0,
                            },
                            end: LspPosition {
                                line: line_count,
                                character: 0,
                            },
                        },
                        new_text: formatted,
                    }],
                );
                actions.push(LspCodeAction {
                    title: "Format Document (salivofmt)".to_string(),
                    kind: "source.fixAll".to_string(),
                    edit: Some(LspWorkspaceEdit { changes }),
                });
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": actions })
    }

    fn handle_folding_range(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let mut ranges = Vec::new();

        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        if let Statement::Function(f) = stmt {
                            let start_line = f.span.line.saturating_sub(1);
                            let end_line = start_line + 5; // Folding range block
                            ranges.push(LspFoldingRange {
                                start_line,
                                end_line,
                                kind: Some("region".to_string()),
                            });
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": ranges })
    }

    fn handle_selection_range(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let mut res = Vec::new();

        if let Some(doc) = self.service.documents.get(uri) {
            let line_count = doc.text.lines().count();
            res.push(LspSelectionRange {
                range: LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 0,
                    },
                    end: LspPosition {
                        line: line_count,
                        character: 0,
                    },
                },
                parent: None,
            });
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": res })
    }

    fn handle_hover(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let pos = params.get("position");
        let req_line = pos
            .and_then(|p| p.get("line"))
            .and_then(|l| l.as_u64())
            .unwrap_or(0) as usize
            + 1;

        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        if let Statement::Function(f) = stmt {
                            if f.span.line == req_line {
                                let params_str = f
                                    .parameters
                                    .iter()
                                    .map(|p| format!("{} {}", p.ty.name, p.name))
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                let ret_str = f
                                    .return_type
                                    .as_ref()
                                    .map(|r| format!(" -> {}", r.name))
                                    .unwrap_or_default();
                                let markdown = format!("```salivo\nfunc {}({}){}\n```\n\n*Function declaration in module `{}`*", f.name, params_str, ret_str, m.decl.as_ref().map(|d| d.name.join(".")).unwrap_or_default());
                                return serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": { "contents": { "kind": "markdown", "value": markdown } }
                                });
                            }
                        } else if let Statement::StructDeclaration(s) = stmt {
                            if s.span.line == req_line {
                                let markdown = format!("```salivo\nstruct {} {{ ... }}\n```\n\n*Struct definition in module `{}`*", s.name, m.decl.as_ref().map(|d| d.name.join(".")).unwrap_or_default());
                                return serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": { "contents": { "kind": "markdown", "value": markdown } }
                                });
                            }
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": null })
    }

    fn handle_definition(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let pos = params.get("position");
        let req_line = pos
            .and_then(|p| p.get("line"))
            .and_then(|l| l.as_u64())
            .unwrap_or(0) as usize
            + 1;

        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        if let Statement::Function(f) = stmt {
                            if f.span.line == req_line {
                                let line = f.span.line.saturating_sub(1);
                                return serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "uri": uri,
                                        "range": {
                                            "start": { "line": line, "character": f.span.column.saturating_sub(1) },
                                            "end": { "line": line, "character": f.span.column + f.name.len() }
                                        }
                                    }
                                });
                            }
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": null })
    }

    fn handle_references(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let mut locs = Vec::new();

        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        if let Statement::Function(f) = stmt {
                            let line = f.span.line.saturating_sub(1);
                            locs.push(LspLocation {
                                uri: uri.to_string(),
                                range: LspRange {
                                    start: LspPosition {
                                        line,
                                        character: f.span.column.saturating_sub(1),
                                    },
                                    end: LspPosition {
                                        line,
                                        character: f.span.column + f.name.len(),
                                    },
                                },
                            });
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": locs })
    }

    fn handle_document_symbol(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let mut symbols = Vec::new();

        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        match stmt {
                            Statement::Function(f) => {
                                let line = f.span.line.saturating_sub(1);
                                symbols.push(LspDocumentSymbol {
                                    name: f.name.to_string(),
                                    kind: 12,
                                    range: LspRange {
                                        start: LspPosition { line, character: 0 },
                                        end: LspPosition {
                                            line,
                                            character: 20,
                                        },
                                    },
                                    selection_range: LspRange {
                                        start: LspPosition { line, character: 0 },
                                        end: LspPosition {
                                            line,
                                            character: 20,
                                        },
                                    },
                                    children: None,
                                });
                            }
                            Statement::StructDeclaration(s) => {
                                let line = s.span.line.saturating_sub(1);
                                symbols.push(LspDocumentSymbol {
                                    name: s.name.to_string(),
                                    kind: 23,
                                    range: LspRange {
                                        start: LspPosition { line, character: 0 },
                                        end: LspPosition {
                                            line,
                                            character: 20,
                                        },
                                    },
                                    selection_range: LspRange {
                                        start: LspPosition { line, character: 0 },
                                        end: LspPosition {
                                            line,
                                            character: 20,
                                        },
                                    },
                                    children: None,
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": symbols })
    }

    fn handle_workspace_symbol(&self, id: Value, _params: Value) -> Value {
        let mut symbols = Vec::new();
        for (uri, doc) in &self.service.documents {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        if let Statement::Function(f) = stmt {
                            let line = f.span.line.saturating_sub(1);
                            symbols.push(serde_json::json!({
                                "name": f.name,
                                "kind": 12,
                                "location": {
                                    "uri": uri,
                                    "range": {
                                        "start": { "line": line, "character": 0 },
                                        "end": { "line": line, "character": 20 }
                                    }
                                }
                            }));
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": symbols })
    }

    fn handle_formatting(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();

        if let Some(doc) = self.service.documents.get(uri) {
            if let Ok(formatted) = Formatter::format_source(&doc.text, FormatterConfig::default()) {
                let line_count = doc.text.lines().count();
                let edits = vec![LspTextEdit {
                    range: LspRange {
                        start: LspPosition {
                            line: 0,
                            character: 0,
                        },
                        end: LspPosition {
                            line: line_count,
                            character: 0,
                        },
                    },
                    new_text: formatted,
                }];

                return serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": edits });
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": [] })
    }

    fn handle_prepare_call_hierarchy(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let mut items = Vec::new();

        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        if let Statement::Function(f) = stmt {
                            let line = f.span.line.saturating_sub(1);
                            items.push(serde_json::json!({
                                "name": f.name,
                                "kind": 12,
                                "uri": uri,
                                "range": {
                                    "start": { "line": line, "character": 0 },
                                    "end": { "line": line, "character": 20 }
                                },
                                "selectionRange": {
                                    "start": { "line": line, "character": 0 },
                                    "end": { "line": line, "character": 20 }
                                }
                            }));
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": items })
    }

    fn handle_incoming_calls(&self, id: Value, _params: Value) -> Value {
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": [] })
    }

    fn handle_outgoing_calls(&self, id: Value, _params: Value) -> Value {
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": [] })
    }

    fn handle_prepare_type_hierarchy(&self, id: Value, params: Value) -> Value {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or_default();
        let mut items = Vec::new();

        if let Some(doc) = self.service.documents.get(uri) {
            if let Some(program) = doc.program.as_ref() {
                for m in &program.modules {
                    for stmt in &m.statements {
                        if let Statement::StructDeclaration(s) = stmt {
                            let line = s.span.line.saturating_sub(1);
                            items.push(serde_json::json!({
                                "name": s.name,
                                "kind": 23,
                                "uri": uri,
                                "range": {
                                    "start": { "line": line, "character": 0 },
                                    "end": { "line": line, "character": 20 }
                                },
                                "selectionRange": {
                                    "start": { "line": line, "character": 0 },
                                    "end": { "line": line, "character": 20 }
                                }
                            }));
                        }
                    }
                }
            }
        }

        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": items })
    }

    fn handle_supertypes(&self, id: Value, _params: Value) -> Value {
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": [] })
    }

    fn handle_subtypes(&self, id: Value, _params: Value) -> Value {
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": [] })
    }
}
