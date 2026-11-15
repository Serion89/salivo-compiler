// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use salivo_frontend::ast::*;
use salivo_semantic::analyzer::SemanticModel;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocConfig {
    pub theme: String,
    pub format: String,
    pub include_private: bool,
    pub output_dir: String,
}

impl Default for DocConfig {
    fn default() -> Self {
        Self {
            theme: "auto".to_string(),
            format: "all".to_string(),
            include_private: false,
            output_dir: "target/doc".to_string(),
        }
    }
}

impl DocConfig {
    pub fn load_from_file(path: &Path) -> Self {
        if path.exists() {
            if let Ok(content) = fs::read_to_string(path) {
                if let Ok(cfg) = toml::from_str::<DocConfig>(&content) {
                    return cfg;
                }
            }
        }
        DocConfig::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocSymbolKind {
    Module,
    Function,
    Struct,
    Enum,
    Trait,
    Impl,
    Constant,
    TypeAlias,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocSymbol {
    pub name: String,
    pub kind: DocSymbolKind,
    pub signature: String,
    pub doc_comment: String,
    pub is_pub: bool,
    pub line: usize,
    pub module_path: String,
    pub fields: Vec<String>,
    pub variants: Vec<String>,
    pub methods: Vec<DocSymbol>,
    pub cross_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocModule {
    pub name: String,
    pub doc_comment: String,
    pub symbols: Vec<DocSymbol>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocPackage {
    pub name: String,
    pub version: String,
    pub modules: Vec<DocModule>,
}

pub struct DocGenerator {
    pub config: DocConfig,
}

impl DocGenerator {
    pub fn new(config: DocConfig) -> Self {
        Self { config }
    }

    pub fn generate_from_program(
        &self,
        pkg_name: &str,
        program: &Program,
        source: &str,
        _model: &SemanticModel,
    ) -> Result<DocPackage, String> {
        let doc_comments = extract_all_doc_comments(source);
        let mut modules = Vec::new();

        for mod_block in &program.modules {
            let mod_name = mod_block
                .decl
                .as_ref()
                .map(|d| d.name.join("."))
                .unwrap_or_else(|| pkg_name.to_string());

            let mut symbols = Vec::new();

            for stmt in &mod_block.statements {
                if let Some(sym) = self.extract_symbol_from_stmt(stmt, &mod_name, &doc_comments) {
                    if sym.is_pub || self.config.include_private {
                        symbols.push(sym);
                    }
                }
            }

            modules.push(DocModule {
                name: mod_name,
                doc_comment: doc_comments.get(&1).cloned().unwrap_or_default(),
                symbols,
            });
        }

        Ok(DocPackage {
            name: pkg_name.to_string(),
            version: "1.0.0".to_string(),
            modules,
        })
    }

    fn extract_symbol_from_stmt(
        &self,
        stmt: &Statement,
        mod_path: &str,
        doc_map: &std::collections::HashMap<usize, String>,
    ) -> Option<DocSymbol> {
        match stmt {
            Statement::Function(f) => {
                let doc = doc_map.get(&f.span.line).cloned().unwrap_or_default();
                let params = f
                    .parameters
                    .iter()
                    .map(|p| format!("{} {}", p.ty.name, p.name))
                    .collect::<Vec<_>>()
                    .join(", ");
                let ret = f
                    .return_type
                    .as_ref()
                    .map(|r| format!(" -> {}", r.name))
                    .unwrap_or_default();
                let sig = format!("func {}({}){}", f.name, params, ret);

                Some(DocSymbol {
                    name: f.name.to_string(),
                    kind: DocSymbolKind::Function,
                    signature: sig,
                    doc_comment: doc,
                    is_pub: f.pub_span.is_some(),
                    line: f.span.line,
                    module_path: mod_path.to_string(),
                    fields: Vec::new(),
                    variants: Vec::new(),
                    methods: Vec::new(),
                    cross_refs: Vec::new(),
                })
            }
            Statement::StructDeclaration(s) => {
                let doc = doc_map.get(&s.span.line).cloned().unwrap_or_default();
                let fields = s
                    .fields
                    .iter()
                    .map(|f| format!("{} {};", f.ty.name, f.name))
                    .collect::<Vec<_>>();
                let sig = format!("struct {} {{ ... }}", s.name);

                Some(DocSymbol {
                    name: s.name.to_string(),
                    kind: DocSymbolKind::Struct,
                    signature: sig,
                    doc_comment: doc,
                    is_pub: s.pub_span.is_some(),
                    line: s.span.line,
                    module_path: mod_path.to_string(),
                    fields,
                    variants: Vec::new(),
                    methods: Vec::new(),
                    cross_refs: Vec::new(),
                })
            }
            Statement::EnumDeclaration(e) => {
                let doc = doc_map.get(&e.span.line).cloned().unwrap_or_default();
                let variants = e
                    .variants
                    .iter()
                    .map(|v| v.name.to_string())
                    .collect::<Vec<_>>();
                let sig = format!("enum {} {{ ... }}", e.name);

                Some(DocSymbol {
                    name: e.name.to_string(),
                    kind: DocSymbolKind::Enum,
                    signature: sig,
                    doc_comment: doc,
                    is_pub: e.pub_span.is_some(),
                    line: e.span.line,
                    module_path: mod_path.to_string(),
                    fields: Vec::new(),
                    variants,
                    methods: Vec::new(),
                    cross_refs: Vec::new(),
                })
            }
            Statement::TraitDeclaration(t) => {
                let doc = doc_map.get(&t.span.line).cloned().unwrap_or_default();
                let sig = format!("trait {} {{ ... }}", t.name);
                let methods = t
                    .methods
                    .iter()
                    .map(|m| DocSymbol {
                        name: m.name.to_string(),
                        kind: DocSymbolKind::Function,
                        signature: format!("func {}(...)", m.name),
                        doc_comment: String::new(),
                        is_pub: true,
                        line: m.span.line,
                        module_path: mod_path.to_string(),
                        fields: Vec::new(),
                        variants: Vec::new(),
                        methods: Vec::new(),
                        cross_refs: Vec::new(),
                    })
                    .collect();

                Some(DocSymbol {
                    name: t.name.to_string(),
                    kind: DocSymbolKind::Trait,
                    signature: sig,
                    doc_comment: doc,
                    is_pub: t.pub_span.is_some(),
                    line: t.span.line,
                    module_path: mod_path.to_string(),
                    fields: Vec::new(),
                    variants: Vec::new(),
                    methods,
                    cross_refs: Vec::new(),
                })
            }
            Statement::ConstantDeclaration(c) => {
                let doc = doc_map.get(&c.span.line).cloned().unwrap_or_default();
                let sig = format!("const {};", c.name);
                Some(DocSymbol {
                    name: c.name.to_string(),
                    kind: DocSymbolKind::Constant,
                    signature: sig,
                    doc_comment: doc,
                    is_pub: c.pub_span.is_some(),
                    line: c.span.line,
                    module_path: mod_path.to_string(),
                    fields: Vec::new(),
                    variants: Vec::new(),
                    methods: Vec::new(),
                    cross_refs: Vec::new(),
                })
            }
            _ => None,
        }
    }

    pub fn render(&self, pkg: &DocPackage, out_dir: &Path) -> Result<(), String> {
        fs::create_dir_all(out_dir).map_err(|e| format!("Failed to create output dir: {}", e))?;

        if self.config.format == "all" || self.config.format == "json" {
            self.render_json(pkg, out_dir)?;
        }
        if self.config.format == "all" || self.config.format == "markdown" {
            self.render_markdown(pkg, out_dir)?;
        }
        if self.config.format == "all" || self.config.format == "html" {
            self.render_html(pkg, out_dir)?;
        }

        Ok(())
    }

    fn render_json(&self, pkg: &DocPackage, out_dir: &Path) -> Result<(), String> {
        let json_path = out_dir.join("docs.json");
        let content =
            serde_json::to_string_pretty(pkg).map_err(|e| format!("JSON error: {}", e))?;
        fs::write(json_path, content).map_err(|e| format!("Failed to write docs.json: {}", e))
    }

    fn render_markdown(&self, pkg: &DocPackage, out_dir: &Path) -> Result<(), String> {
        let md_path = out_dir.join("API.md");
        let mut md = String::new();
        md.push_str(&format!("# {} Documentation\n\n", pkg.name));

        for m in &pkg.modules {
            md.push_str(&format!("## Module `{}`\n\n", m.name));
            if !m.doc_comment.is_empty() {
                md.push_str(&format!("{}\n\n", m.doc_comment));
            }

            for sym in &m.symbols {
                let kind_str = format!("{:?}", sym.kind);
                md.push_str(&format!("### {} `{}`\n\n", kind_str, sym.name));
                md.push_str(&format!("```salivo\n{}\n```\n\n", sym.signature));
                if !sym.doc_comment.is_empty() {
                    md.push_str(&format!("{}\n\n", sym.doc_comment));
                }
                if !sym.fields.is_empty() {
                    md.push_str("**Fields:**\n");
                    for f in &sym.fields {
                        md.push_str(&format!("- `{}`\n", f));
                    }
                    md.push('\n');
                }
                if !sym.variants.is_empty() {
                    md.push_str("**Variants:**\n");
                    for v in &sym.variants {
                        md.push_str(&format!("- `{}`\n", v));
                    }
                    md.push('\n');
                }
            }
        }

        fs::write(md_path, md).map_err(|e| format!("Failed to write API.md: {}", e))
    }

    fn render_html(&self, pkg: &DocPackage, out_dir: &Path) -> Result<(), String> {
        let index_path = out_dir.join("index.html");
        let css_path = out_dir.join("style.css");
        let search_js_path = out_dir.join("search.js");
        let search_index_path = out_dir.join("search_index.json");

        // Generate Search Index JSON
        let mut search_items = Vec::new();
        for m in &pkg.modules {
            search_items.push(serde_json::json!({
                "name": m.name,
                "kind": "Module",
                "href": format!("#module-{}", m.name),
            }));
            for sym in &m.symbols {
                search_items.push(serde_json::json!({
                    "name": sym.name,
                    "kind": format!("{:?}", sym.kind),
                    "href": format!("#sym-{}", sym.name),
                }));
            }
        }
        let search_json = serde_json::to_string_pretty(&search_items).unwrap_or_default();
        fs::write(search_index_path, search_json)
            .map_err(|e| format!("Failed to write search_index.json: {}", e))?;

        // Write CSS
        let css = r#"
:root {
    --bg-color: #ffffff;
    --text-color: #1a1a1a;
    --sidebar-bg: #f8f9fa;
    --border-color: #e9ecef;
    --code-bg: #f1f3f5;
    --link-color: #1c7ed6;
}
@media (prefers-color-scheme: dark) {
    :root {
        --bg-color: #121212;
        --text-color: #e0e0e0;
        --sidebar-bg: #1e1e1e;
        --border-color: #2d2d2d;
        --code-bg: #2b2b2b;
        --link-color: #4dabf7;
    }
}
body {
    margin: 0;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    background: var(--bg-color);
    color: var(--text-color);
    display: flex;
}
#sidebar {
    width: 280px;
    background: var(--sidebar-bg);
    border-right: 1px solid var(--border-color);
    height: 100vh;
    padding: 20px;
    box-sizing: border-box;
    overflow-y: auto;
}
#main {
    flex: 1;
    padding: 40px;
    max-width: 900px;
}
h1, h2, h3 { color: var(--text-color); }
a { color: var(--link-color); text-decoration: none; }
a:hover { text-decoration: underline; }
pre {
    background: var(--code-bg);
    padding: 12px;
    border-radius: 6px;
    overflow-x: auto;
}
.search-input {
    width: 100%;
    padding: 8px 12px;
    border-radius: 4px;
    border: 1px solid var(--border-color);
    margin-bottom: 20px;
    box-sizing: border-box;
}
"#;
        fs::write(css_path, css).map_err(|e| format!("Failed to write style.css: {}", e))?;

        // Write search.js
        let search_js = r#"
document.addEventListener("DOMContentLoaded", () => {
    const input = document.getElementById("search-input");
    const results = document.getElementById("search-results");
    if (!input || !results) return;

    fetch("search_index.json")
        .then(r => r.json())
        .then(items => {
            input.addEventListener("input", (e) => {
                const query = e.target.value.toLowerCase().trim();
                results.innerHTML = "";
                if (!query) return;
                const matched = items.filter(i => i.name.toLowerCase().includes(query));
                matched.forEach(i => {
                    const li = document.createElement("li");
                    li.innerHTML = `<a href="${i.href}">[${i.kind}] ${i.name}</a>`;
                    results.appendChild(li);
                });
            });
        });
});
"#;
        fs::write(search_js_path, search_js)
            .map_err(|e| format!("Failed to write search.js: {}", e))?;

        // Render index.html
        let mut html = String::new();
        html.push_str("<!DOCTYPE html>\n<html>\n<head>\n");
        html.push_str(&format!("<title>{} Documentation</title>\n", pkg.name));
        html.push_str("<link rel=\"stylesheet\" href=\"style.css\">\n");
        html.push_str("<script src=\"search.js\"></script>\n");
        html.push_str("</head>\n<body>\n");

        // Sidebar
        html.push_str("<div id=\"sidebar\">\n");
        html.push_str(&format!("<h2>{} v{}</h2>\n", pkg.name, pkg.version));
        html.push_str("<input type=\"text\" id=\"search-input\" class=\"search-input\" placeholder=\"Search documentation...\">\n");
        html.push_str("<ul id=\"search-results\"></ul>\n");
        html.push_str("<h3>Modules</h3>\n<ul>\n");
        for m in &pkg.modules {
            html.push_str(&format!(
                "<li><a href=\"#module-{}\">{}</a></li>\n",
                m.name, m.name
            ));
        }
        html.push_str("</ul>\n</div>\n");

        // Main content
        html.push_str("<div id=\"main\">\n");
        html.push_str(&format!("<h1>Package {}</h1>\n", pkg.name));

        for m in &pkg.modules {
            html.push_str(&format!(
                "<h2 id=\"module-{}\">Module {}</h2>\n",
                m.name, m.name
            ));
            if !m.doc_comment.is_empty() {
                html.push_str(&format!("<p>{}</p>\n", m.doc_comment));
            }

            for sym in &m.symbols {
                let kind_str = format!("{:?}", sym.kind);
                html.push_str(&format!("<div id=\"sym-{}\">\n", sym.name));
                html.push_str(&format!(
                    "<h3>{} <code>{}</code></h3>\n",
                    kind_str, sym.name
                ));
                html.push_str(&format!(
                    "<pre><code>{}</code></pre>\n",
                    html_escape(&sym.signature)
                ));
                if !sym.doc_comment.is_empty() {
                    html.push_str(&format!("<p>{}</p>\n", sym.doc_comment));
                }
                if !sym.fields.is_empty() {
                    html.push_str("<p><strong>Fields:</strong></p><ul>\n");
                    for f in &sym.fields {
                        html.push_str(&format!("<li><code>{}</code></li>\n", html_escape(f)));
                    }
                    html.push_str("</ul>\n");
                }
                if !sym.variants.is_empty() {
                    html.push_str("<p><strong>Variants:</strong></p><ul>\n");
                    for v in &sym.variants {
                        html.push_str(&format!("<li><code>{}</code></li>\n", html_escape(v)));
                    }
                    html.push_str("</ul>\n");
                }
                html.push_str("</div>\n");
            }
        }

        html.push_str("</div>\n</body>\n</html>");
        fs::write(index_path, html).map_err(|e| format!("Failed to write index.html: {}", e))
    }
}

fn extract_all_doc_comments(source: &str) -> std::collections::HashMap<usize, String> {
    let mut map = std::collections::HashMap::new();
    let lines: Vec<&str> = source.lines().collect();

    let mut i = 0;
    while i < lines.len() {
        let line_text = lines[i].trim();
        if line_text.starts_with("///") {
            let _start_line = i + 1;
            let mut comment_lines = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with("///") {
                let text = lines[i].trim().trim_start_matches("///").trim();
                comment_lines.push(text);
                i += 1;
            }
            // Target line is the next line containing declaration
            let target_line = i + 1;
            map.insert(target_line, comment_lines.join("\n"));
        } else if line_text.starts_with("/**") {
            let _start_line = i + 1;
            let mut comment_lines = Vec::new();
            while i < lines.len() {
                let text = lines[i].trim();
                comment_lines.push(text);
                i += 1;
                if text.contains("*/") {
                    break;
                }
            }
            let target_line = i + 1;
            map.insert(target_line, comment_lines.join("\n"));
        } else {
            i += 1;
        }
    }

    map
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
