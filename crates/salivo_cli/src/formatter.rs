// SPDX-License-Identifier: FSL-1.1-ALv2
use salivo_common::span::Span;
use salivo_frontend::ast::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormatterConfig {
    pub indent_width: usize,
    pub use_tabs: bool,
    pub max_line_length: usize,
    pub trailing_commas: bool,
    pub sort_imports: bool,
}

impl Default for FormatterConfig {
    fn default() -> Self {
        Self {
            indent_width: 4,
            use_tabs: false,
            max_line_length: 100,
            trailing_commas: true,
            // Import order is significant (a name resolves to its earliest declaration)
            sort_imports: false,
        }
    }
}

impl FormatterConfig {
    pub fn load_from_file(path: &Path) -> Self {
        if path.exists() {
            if let Ok(content) = fs::read_to_string(path) {
                if let Ok(cfg) = toml::from_str::<FormatterConfig>(&content) {
                    return cfg;
                }
            }
        }
        FormatterConfig::default()
    }
}

/// A comment extracted from the source text.
#[derive(Debug, Clone)]
pub struct Comment {
    pub line: usize,
    pub text: String,
    pub is_block: bool,
    /// Code precedes the comment on its line (`x = 1; // why`)
    pub trailing: bool,
}

/// True when the text before byte i on its line is not all whitespace
fn after_code(source: &str, i: usize) -> bool {
    let line_start = source[..i].rfind('\n').map_or(0, |n| n + 1);
    !source[line_start..i].trim().is_empty()
}

/// Extract comments from raw Salivo source text.
pub fn extract_comments(source: &str) -> Vec<Comment> {
    let mut comments = Vec::new();
    let mut chars = source.char_indices().peekable();
    let mut line = 1;
    let mut in_string = false;
    let mut in_char = false;

    while let Some(&(i, c)) = chars.peek() {
        if in_string {
            chars.next();
            if c == '\\' {
                chars.next();
            } else if c == '"' {
                in_string = false;
            }
            if c == '\n' {
                line += 1;
            }
            continue;
        }
        if in_char {
            chars.next();
            if c == '\\' {
                chars.next();
            } else if c == '\'' {
                in_char = false;
            }
            continue;
        }

        match c {
            '"' => {
                in_string = true;
                chars.next();
            }
            '\'' => {
                in_char = true;
                chars.next();
            }
            '/' => {
                chars.next();
                if let Some(&(_, next_c)) = chars.peek() {
                    if next_c == '/' {
                        // Line comment
                        chars.next();
                        let start = if i + 2 < source.len() {
                            i + 2
                        } else {
                            source.len()
                        };
                        let mut end = start;
                        while let Some(&(j, cc)) = chars.peek() {
                            if cc == '\n' {
                                break;
                            }
                            end = j + cc.len_utf8();
                            chars.next();
                        }
                        let text = source[i..end].to_string();
                        comments.push(Comment {
                            line,
                            text,
                            is_block: false,
                            trailing: after_code(source, i),
                        });
                    } else if next_c == '*' {
                        // Block comment
                        chars.next();
                        let start_line = line;
                        let start_i = i;
                        let mut end = i + 2;
                        loop {
                            match chars.next() {
                                Some((j, '*')) => {
                                    if let Some(&(j2, '/')) = chars.peek() {
                                        end = j2 + 1;
                                        chars.next();
                                        break;
                                    }
                                    end = j + 1;
                                }
                                Some((j, '\n')) => {
                                    line += 1;
                                    end = j + 1;
                                }
                                Some((j, cc)) => {
                                    end = j + cc.len_utf8();
                                }
                                None => break,
                            }
                        }
                        let text = source[start_i..end].to_string();
                        comments.push(Comment {
                            line: start_line,
                            text,
                            is_block: true,
                            trailing: after_code(source, start_i),
                        });
                    }
                }
            }
            '\n' => {
                line += 1;
                chars.next();
            }
            _ => {
                chars.next();
            }
        }
    }
    comments
}

pub struct Formatter {
    pub config: FormatterConfig,
    output: String,
    indent_level: usize,
    /// Source text, for constructs printed verbatim (templates, interpolated strings, imports)
    source: String,
    /// Comments of the source, emitted in order next to the statements they precede or follow
    comments: Vec<Comment>,
    next_comment: usize,
}

impl Formatter {
    pub fn new(config: FormatterConfig) -> Self {
        Self {
            config,
            output: String::new(),
            indent_level: 0,
            source: String::new(),
            comments: Vec::new(),
            next_comment: 0,
        }
    }

    pub fn format_source(source: &str, config: FormatterConfig) -> Result<String, String> {
        let lexer = salivo_frontend::lexer::Lexer::new(source);
        let tokens = lexer.lex().map_err(|e| format!("Lex error: {:?}", e))?;
        let mut parser = salivo_frontend::parser::Parser::new(tokens);
        let program = parser
            .parse()
            .map_err(|e| format!("Parse error: {:?}", e))?;

        let mut formatter = Formatter::new(config);
        formatter.source = source.to_string();
        formatter.comments = extract_comments(source);
        formatter.format_program(&program);
        Ok(formatter.output)
    }

    /// The source of a template (`<div>...</div>`): the parser lowers it to salivo.std.ui builder
    /// calls whose outermost span is the template text, which is kept as written
    fn template_text(&self, call: &FunctionCall) -> Option<&str> {
        let name = match call.callee.as_ref() {
            Expression::Identifier(id) => id.name,
            _ => return None,
        };
        let builder = matches!(
            name,
            "uiEl" | "uiAttr" | "uiBind" | "uiOn" | "uiText" | "uiAdd" | "uiAddIf" | "uiComp"
        );
        let text = self.source.get(call.span.start..call.span.end)?;
        (builder && text.starts_with('<') && text.ends_with('>')).then_some(text)
    }

    fn indent(&self) -> String {
        if self.config.use_tabs {
            "\t".repeat(self.indent_level)
        } else {
            " ".repeat(self.indent_level * self.config.indent_width)
        }
    }

    fn write(&mut self, s: &str) {
        self.output.push_str(s);
    }

    fn writeln(&mut self, s: &str) {
        self.output.push_str(&self.indent());
        self.output.push_str(s);
        self.output.push('\n');
    }

    fn newline(&mut self) {
        self.output.push('\n');
    }

    fn format_program(&mut self, program: &Program) {
        for module in &program.modules {
            self.format_module(module);
        }
        // Comments after the last statement
        self.leading_comments(usize::MAX);
    }

    /// 1-based source line of a byte offset
    fn line_of(&self, offset: usize) -> usize {
        let end = offset.min(self.source.len());
        self.source.as_bytes()[..end]
            .iter()
            .filter(|&&b| b == b'\n')
            .count()
            + 1
    }

    /// Writes the comments that stand on their own lines before `line`
    fn leading_comments(&mut self, line: usize) {
        while let Some(c) = self.comments.get(self.next_comment) {
            if c.line > line || (c.line == line && c.trailing) {
                break;
            }
            let text = c.text.clone();
            self.writeln(&text);
            self.next_comment += 1;
        }
    }

    /// Appends the comments that followed code on lines up to `line` to the last line written
    fn trailing_comments(&mut self, line: usize) {
        while let Some(c) = self.comments.get(self.next_comment) {
            if c.line > line || !c.trailing {
                break;
            }
            let text = c.text.clone();
            if self.output.ends_with('\n') {
                self.output.pop();
            }
            self.output.push(' ');
            self.output.push_str(&text);
            self.output.push('\n');
            self.next_comment += 1;
        }
    }

    fn stmt_span(stmt: &Statement) -> Span {
        match stmt {
            Statement::Function(f) => f.pub_span.unwrap_or(f.span).merge(f.span),
            Statement::VariableDeclaration(v) => v.pub_span.unwrap_or(v.span).merge(v.span),
            Statement::ConstantDeclaration(c) => c.pub_span.unwrap_or(c.span).merge(c.span),
            Statement::StructDeclaration(s) => s.span,
            Statement::EnumDeclaration(e) => e.span,
            Statement::TypeAliasDeclaration(t) => t.span,
            Statement::TraitDeclaration(t) => t.span,
            Statement::ImplDeclaration(i) => i.span,
            Statement::If(i) => i.span,
            Statement::While(w) => w.span,
            Statement::For(f) => f.span,
            Statement::Return(r) => r.span,
            Statement::Break(s) | Statement::Continue(s) => *s,
            Statement::Expression(e) => e.span(),
            Statement::Block(b) => b.span,
        }
    }

    /// The statements of a block, then the comments that stand before its closing brace
    fn format_body(&mut self, block: &Block) {
        for stmt in &block.statements {
            self.format_statement(stmt);
        }
        let close = self.line_of(block.span.end.saturating_sub(1));
        self.leading_comments(close.saturating_sub(1));
    }

    /// One import statement as written: `><a.b::{x, y};` declares several imports with one span
    fn import_text(&self, import: &ImportDecl) -> String {
        let text = self
            .source
            .get(import.span.start..import.span.end)
            .unwrap_or("");
        // As written apart from whitespace (an import without `;` stays without one)
        text.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace("{ ", "{")
            .replace(" }", "}")
    }

    fn format_module(&mut self, module: &ModuleBlock) {
        if let Some(decl) = &module.decl {
            self.leading_comments(decl.span.line);
            self.writeln(&format!("module {};", decl.name.join(".")));
            self.newline();
        }

        // Each import statement once, as written (a grouped `::{..}` import is not split)
        let mut imports: Vec<(usize, String)> = Vec::new();
        for import in &module.imports {
            let text = self.import_text(import);
            if !imports.iter().any(|(_, t)| *t == text) {
                imports.push((import.span.line, text));
            }
        }
        if self.config.sort_imports {
            imports.sort_by(|a, b| a.1.cmp(&b.1));
        }
        for (line, text) in &imports {
            self.leading_comments(*line);
            self.writeln(text);
        }

        if !imports.is_empty() {
            self.newline();
        }

        for (i, stmt) in module.statements.iter().enumerate() {
            self.format_statement(stmt);
            let Some(next) = module.statements.get(i + 1) else {
                continue;
            };
            // Blank line after declarations, and wherever the source had one
            let end = self.line_of(Self::stmt_span(stmt).end.saturating_sub(1));
            let mut next_line = Self::stmt_span(next).line;
            if let Some(c) = self.comments.get(self.next_comment) {
                next_line = next_line.min(c.line);
            }
            let declaration = matches!(
                stmt,
                Statement::Function(_)
                    | Statement::StructDeclaration(_)
                    | Statement::EnumDeclaration(_)
                    | Statement::TraitDeclaration(_)
                    | Statement::ImplDeclaration(_)
                    | Statement::TypeAliasDeclaration(_)
            );
            if declaration || next_line > end + 1 {
                self.newline();
            }
        }
    }

    fn format_statement(&mut self, stmt: &Statement) {
        let span = Self::stmt_span(stmt);
        self.leading_comments(span.line);
        let last = self.line_of(span.end.saturating_sub(1));
        // A statement without a body may be re-flowed onto fewer lines: comments that ended its
        // inner lines go above it, each on its own line, instead of piling onto its last line
        if matches!(
            stmt,
            Statement::Expression(_)
                | Statement::VariableDeclaration(_)
                | Statement::ConstantDeclaration(_)
                | Statement::Return(_)
        ) {
            while let Some(c) = self.comments.get(self.next_comment) {
                if c.line >= last {
                    break;
                }
                let text = c.text.clone();
                self.writeln(&text);
                self.next_comment += 1;
            }
        }
        self.format_statement_inner(stmt);
        self.trailing_comments(last);
    }

    fn format_statement_inner(&mut self, stmt: &Statement) {
        match stmt {
            Statement::Function(f) => self.format_function(f),
            Statement::VariableDeclaration(v) => self.format_var_decl(v),
            Statement::ConstantDeclaration(c) => self.format_const_decl(c),
            Statement::StructDeclaration(s) => self.format_struct_decl(s),
            Statement::EnumDeclaration(e) => self.format_enum_decl(e),
            Statement::TypeAliasDeclaration(t) => self.format_type_alias(t),
            Statement::TraitDeclaration(t) => self.format_trait_decl(t),
            Statement::ImplDeclaration(imp) => self.format_impl_decl(imp),
            Statement::If(if_stmt) => self.format_if(if_stmt),
            Statement::While(w) => self.format_while(w),
            Statement::For(f) => self.format_for(f),
            Statement::Return(r) => self.format_return(r),
            Statement::Break(_) => self.writeln("break;"),
            Statement::Continue(_) => self.writeln("continue;"),
            Statement::Expression(expr) => {
                let s = self.format_expr(expr);
                self.writeln(&format!("{};", s));
            }
            Statement::Block(block) => self.format_block(block),
        }
    }

    fn format_function(&mut self, f: &Function) {
        let mut sig = String::new();
        if f.pub_span.is_some() {
            sig.push_str("pub ");
        }
        if f.is_async {
            sig.push_str("async ");
        }
        sig.push_str("func ");
        sig.push_str(f.name);
        if !f.type_parameters.is_empty() {
            sig.push('<');
            sig.push_str(
                &f.type_parameters
                    .iter()
                    .map(|tp| {
                        let mut s = tp.name.to_string();
                        if !tp.constraints.is_empty() {
                            s.push_str(": ");
                            s.push_str(&tp.constraints.join(" + "));
                        }
                        s
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            sig.push('>');
        }
        sig.push('(');
        sig.push_str(
            &f.parameters
                .iter()
                .map(|p| format!("{} {}", self.format_type(&p.ty), p.name))
                .collect::<Vec<_>>()
                .join(", "),
        );
        sig.push(')');
        if let Some(ret) = &f.return_type {
            sig.push_str(" -> ");
            sig.push_str(&self.format_type(ret));
        }
        sig.push_str(" {");
        self.writeln(&sig);
        self.indent_level += 1;
        self.format_body(&f.body);
        self.indent_level -= 1;
        self.writeln("}");
    }

    fn format_var_decl(&mut self, v: &VariableDeclaration) {
        let mut s = String::new();
        if v.pub_span.is_some() {
            s.push_str("pub ");
        }
        if v.is_global {
            s.push_str("global ");
        }
        s.push_str("let ");
        if v.is_mut {
            s.push_str("mut ");
        }
        s.push_str(v.name);
        if let Some(ty) = &v.ty {
            s.push_str(": ");
            s.push_str(&self.format_type(ty));
        }
        if let Some(init) = &v.initializer {
            s.push_str(" = ");
            s.push_str(&self.format_expr(init));
        }
        s.push(';');
        self.writeln(&s);
    }

    fn format_const_decl(&mut self, c: &ConstantDeclaration) {
        let mut s = String::new();
        if c.pub_span.is_some() {
            s.push_str("pub ");
        }
        s.push_str("const ");
        s.push_str(c.name);
        if let Some(ty) = &c.ty {
            s.push_str(": ");
            s.push_str(&self.format_type(ty));
        }
        s.push_str(" = ");
        s.push_str(&self.format_expr(&c.initializer));
        s.push(';');
        self.writeln(&s);
    }

    fn format_struct_decl(&mut self, s: &StructDeclaration) {
        let mut header = String::new();
        if s.pub_span.is_some() {
            header.push_str("pub ");
        }
        header.push_str("struct ");
        header.push_str(s.name);
        if !s.type_parameters.is_empty() {
            header.push('<');
            header.push_str(
                &s.type_parameters
                    .iter()
                    .map(|tp| tp.name.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            header.push('>');
        }
        header.push_str(" {");
        self.writeln(&header);
        self.indent_level += 1;
        for field in &s.fields {
            let line = format!("{} {};", self.format_type(&field.ty), field.name);
            self.writeln(&line);
        }
        self.indent_level -= 1;
        self.writeln("}");
    }

    fn format_enum_decl(&mut self, e: &EnumDeclaration) {
        let mut header = String::new();
        if e.pub_span.is_some() {
            header.push_str("pub ");
        }
        header.push_str("enum ");
        header.push_str(e.name);
        if !e.type_parameters.is_empty() {
            header.push('<');
            header.push_str(
                &e.type_parameters
                    .iter()
                    .map(|tp| tp.name.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            header.push('>');
        }
        header.push_str(" {");
        self.writeln(&header);
        self.indent_level += 1;
        for variant in &e.variants {
            let mut line = variant.name.to_string();
            if let Some(payload) = &variant.payload {
                match payload {
                    VariantPayload::Tuple(types) => {
                        line.push('(');
                        line.push_str(
                            &types
                                .iter()
                                .map(|t| self.format_type(t))
                                .collect::<Vec<_>>()
                                .join(", "),
                        );
                        line.push(')');
                    }
                    VariantPayload::Struct(fields) => {
                        line.push_str(" { ");
                        line.push_str(
                            &fields
                                .iter()
                                .map(|f| format!("{} {}", self.format_type(&f.ty), f.name))
                                .collect::<Vec<_>>()
                                .join("; "),
                        );
                        line.push_str(" }");
                    }
                }
            }
            line.push(',');
            self.writeln(&line);
        }
        self.indent_level -= 1;
        self.writeln("}");
    }

    fn format_type_alias(&mut self, t: &TypeAliasDeclaration) {
        let mut s = String::new();
        if t.pub_span.is_some() {
            s.push_str("pub ");
        }
        s.push_str("type ");
        s.push_str(t.name);
        if !t.type_parameters.is_empty() {
            s.push('<');
            s.push_str(
                &t.type_parameters
                    .iter()
                    .map(|tp| tp.name.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            s.push('>');
        }
        s.push_str(" = ");
        s.push_str(&self.format_type(&t.target_type));
        s.push(';');
        self.writeln(&s);
    }

    fn format_trait_decl(&mut self, t: &TraitDeclaration) {
        let mut header = String::new();
        if t.pub_span.is_some() {
            header.push_str("pub ");
        }
        header.push_str("trait ");
        header.push_str(t.name);
        if !t.type_parameters.is_empty() {
            header.push('<');
            header.push_str(
                &t.type_parameters
                    .iter()
                    .map(|tp| tp.name.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            header.push('>');
        }
        header.push_str(" {");
        self.writeln(&header);
        self.indent_level += 1;
        for assoc in &t.associated_types {
            self.writeln(&format!("type {};", assoc));
        }
        for method in &t.methods {
            self.format_method_sig(method);
        }
        self.indent_level -= 1;
        self.writeln("}");
    }

    fn format_method_sig(&mut self, m: &MethodSignature) {
        let mut sig = String::new();
        if m.is_async {
            sig.push_str("async ");
        }
        sig.push_str("func ");
        sig.push_str(m.name);
        sig.push('(');
        let mut params = Vec::new();
        if m.takes_self {
            params.push("self".to_string());
        }
        for p in &m.parameters {
            params.push(format!("{} {}", self.format_type(&p.ty), p.name));
        }
        sig.push_str(&params.join(", "));
        sig.push(')');
        if let Some(ret) = &m.return_type {
            sig.push_str(" -> ");
            sig.push_str(&self.format_type(ret));
        }
        if let Some(body) = &m.body {
            sig.push_str(" {");
            self.writeln(&sig);
            self.indent_level += 1;
            self.format_body(&body);
            self.indent_level -= 1;
            self.writeln("}");
        } else {
            sig.push(';');
            self.writeln(&sig);
        }
    }

    fn format_impl_decl(&mut self, imp: &ImplDeclaration) {
        // An inherent impl (`impl Type {`) has no trait
        if imp.trait_name.is_empty() {
            let header = format!("impl {} {{", self.format_type(&imp.target_type));
            return self.format_impl_body(imp, header);
        }
        let mut header = format!("impl {}", imp.trait_name);
        if !imp.trait_arguments.is_empty() {
            header.push('<');
            header.push_str(
                &imp.trait_arguments
                    .iter()
                    .map(|t| self.format_type(t))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            header.push('>');
        }
        header.push_str(" for ");
        header.push_str(&self.format_type(&imp.target_type));
        header.push_str(" {");
        self.format_impl_body(imp, header)
    }

    fn format_impl_body(&mut self, imp: &ImplDeclaration, header: String) {
        self.writeln(&header);
        self.indent_level += 1;
        for assoc in &imp.associated_types {
            self.writeln(&format!(
                "type {} = {};",
                assoc.name,
                self.format_type(&assoc.target_type)
            ));
        }
        for (i, method) in imp.methods.iter().enumerate() {
            if i > 0 {
                self.newline();
            }
            self.leading_comments(method.span.line);
            self.format_method_decl(method);
        }
        self.indent_level -= 1;
        self.writeln("}");
    }

    fn format_method_decl(&mut self, m: &MethodDeclaration) {
        let mut sig = String::new();
        if m.is_pub {
            sig.push_str("pub ");
        }
        if m.is_async {
            sig.push_str("async ");
        }
        sig.push_str("func ");
        sig.push_str(m.name);
        sig.push('(');
        let mut params = Vec::new();
        if m.takes_self {
            params.push("self".to_string());
        }
        for p in &m.parameters {
            params.push(format!("{} {}", self.format_type(&p.ty), p.name));
        }
        sig.push_str(&params.join(", "));
        sig.push(')');
        if let Some(ret) = &m.return_type {
            sig.push_str(" -> ");
            sig.push_str(&self.format_type(ret));
        }
        sig.push_str(" {");
        self.writeln(&sig);
        self.indent_level += 1;
        self.format_body(&m.body);
        self.indent_level -= 1;
        self.writeln("}");
    }

    fn format_if(&mut self, if_stmt: &IfStatement) {
        let cond = self.format_expr(&if_stmt.condition);
        self.writeln(&format!("if ({}) {{", cond));
        self.indent_level += 1;
        self.format_body(&if_stmt.then_branch);
        self.indent_level -= 1;
        if let Some(else_branch) = &if_stmt.else_branch {
            match else_branch.as_ref() {
                Statement::If(else_if) => {
                    let ind = self.indent();
                    self.write(&ind);
                    self.write("} else ");
                    // format inline else-if without indent
                    let cond2 = self.format_expr(&else_if.condition);
                    self.write(&format!("if ({}) {{\n", cond2));
                    self.indent_level += 1;
                    self.format_body(&else_if.then_branch);
                    self.indent_level -= 1;
                    if let Some(eb2) = &else_if.else_branch {
                        self.format_else_tail(eb2);
                    } else {
                        self.writeln("}");
                    }
                }
                Statement::Block(block) => {
                    self.writeln("} else {");
                    self.indent_level += 1;
                    self.format_body(&block);
                    self.indent_level -= 1;
                    self.writeln("}");
                }
                other => {
                    self.writeln("} else {");
                    self.indent_level += 1;
                    self.format_statement(other);
                    self.indent_level -= 1;
                    self.writeln("}");
                }
            }
        } else {
            self.writeln("}");
        }
    }

    fn format_else_tail(&mut self, else_branch: &Statement) {
        match else_branch {
            Statement::Block(block) => {
                self.writeln("} else {");
                self.indent_level += 1;
                self.format_body(&block);
                self.indent_level -= 1;
                self.writeln("}");
            }
            _ => {
                self.writeln("} else {");
                self.indent_level += 1;
                self.format_statement(else_branch);
                self.indent_level -= 1;
                self.writeln("}");
            }
        }
    }

    fn format_while(&mut self, w: &WhileStatement) {
        let cond = self.format_expr(&w.condition);
        self.writeln(&format!("while ({}) {{", cond));
        self.indent_level += 1;
        self.format_body(&w.body);
        self.indent_level -= 1;
        self.writeln("}");
    }

    fn format_for(&mut self, f: &ForStatement) {
        let mut parts = Vec::new();
        if let Some(init) = &f.initializer {
            parts.push(self.format_stmt_inline(init));
        } else {
            parts.push(String::new());
        }
        if let Some(cond) = &f.condition {
            parts.push(self.format_expr(cond));
        } else {
            parts.push(String::new());
        }
        if let Some(inc) = &f.increment {
            parts.push(self.format_expr(inc));
        } else {
            parts.push(String::new());
        }
        self.writeln(&format!(
            "for ({}; {}; {}) {{",
            parts[0], parts[1], parts[2]
        ));
        self.indent_level += 1;
        self.format_body(&f.body);
        self.indent_level -= 1;
        self.writeln("}");
    }

    fn format_stmt_inline(&mut self, stmt: &Statement) -> String {
        match stmt {
            Statement::VariableDeclaration(v) => {
                // `int i = 1` and `let i: int = 1` are the same declaration; always print the let form
                let mut s = String::from("let ");
                if v.is_mut {
                    s.push_str("mut ");
                }
                s.push_str(v.name);
                if let Some(ty) = &v.ty {
                    s.push_str(": ");
                    s.push_str(&self.format_type(ty));
                }
                if let Some(init) = &v.initializer {
                    s.push_str(" = ");
                    s.push_str(&self.format_expr(init));
                }
                s
            }
            Statement::Expression(expr) => self.format_expr(expr),
            _ => String::new(),
        }
    }

    fn format_return(&mut self, r: &ReturnStatement) {
        if let Some(val) = &r.value {
            let s = self.format_expr(val);
            self.writeln(&format!("return {};", s));
        } else {
            self.writeln("return;");
        }
    }

    fn format_block(&mut self, block: &Block) {
        self.writeln("{");
        self.indent_level += 1;
        self.format_body(&block);
        self.indent_level -= 1;
        self.writeln("}");
    }

    fn format_type(&self, ty: &Type) -> String {
        let mut s = ty.name.to_string();
        if let Some(assoc) = ty.associated_name {
            s.push_str("::");
            s.push_str(assoc);
        }
        if !ty.type_arguments.is_empty() {
            s.push('<');
            s.push_str(
                &ty.type_arguments
                    .iter()
                    .map(|t| self.format_type(t))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            s.push('>');
        }
        s
    }

    /// A character literal as written (`'\n'` stays an escape); one without source text is
    /// escaped so it reads back as the same character
    fn char_text(&self, v: char, span: Span) -> String {
        if let Some(text) = self.source.get(span.start..span.end) {
            // The span must hold this literal's token: `'c'`, or an escape `'\x'`
            let inner = text
                .strip_prefix('\'')
                .and_then(|t| t.strip_suffix('\''))
                .unwrap_or("");
            let plain = inner.chars().count() == 1 && inner.starts_with(v);
            if plain || (inner.len() >= 2 && inner.starts_with('\\')) {
                return text.to_string();
            }
        }
        match v {
            '\n' => "'\\n'".to_string(),
            '\r' => "'\\r'".to_string(),
            '\t' => "'\\t'".to_string(),
            '\0' => "'\\0'".to_string(),
            '\\' => "'\\\\'".to_string(),
            '\'' => "'\\''".to_string(),
            c => format!("'{}'", c),
        }
    }

    fn precedence(op: BinaryOperator) -> u8 {
        match op {
            BinaryOperator::Or => 1,
            BinaryOperator::And => 2,
            BinaryOperator::BitOr => 3,
            BinaryOperator::BitXor => 4,
            BinaryOperator::BitAnd => 5,
            BinaryOperator::Equal | BinaryOperator::NotEqual => 6,
            BinaryOperator::Greater
            | BinaryOperator::Less
            | BinaryOperator::GreaterEqual
            | BinaryOperator::LessEqual => 7,
            BinaryOperator::Shl | BinaryOperator::Shr => 8,
            BinaryOperator::Add | BinaryOperator::Sub => 9,
            BinaryOperator::Mul | BinaryOperator::Div | BinaryOperator::Mod => 10,
        }
    }

    /// A binary operand keeps its parentheses when dropping them would change the tree: a lower-precedence
    /// child, or a right child of equal precedence (`a - (b + c)`, `a * (b / c)`; operators are left-associative,
    /// and even `a + (b + c)` is kept because float addition is not associative).
    fn format_expr_with_prec(
        &mut self,
        expr: &Expression,
        parent_prec: u8,
        is_right: bool,
    ) -> String {
        if let Expression::Binary(b) = expr {
            let child_prec = Self::precedence(b.operator);
            if child_prec < parent_prec || (is_right && child_prec == parent_prec) {
                return format!("({})", self.format_expr(expr));
            }
        }
        self.format_expr(expr)
    }

    fn format_expr(&mut self, expr: &Expression) -> String {
        // An interpolated string is desugared by the parser; print it as written
        let span = expr.span();
        if let Some(text) = self.source.get(span.start..span.end) {
            if text.starts_with("$\"") && text.ends_with('"') {
                return text.to_string();
            }
        }
        self.format_expr_inner(expr)
    }

    fn format_expr_inner(&mut self, expr: &Expression) -> String {
        match expr {
            Expression::Binary(b) => {
                let op = match b.operator {
                    BinaryOperator::Add => "+",
                    BinaryOperator::Sub => "-",
                    BinaryOperator::Mul => "*",
                    BinaryOperator::Div => "/",
                    BinaryOperator::Mod => "%",
                    BinaryOperator::Equal => "==",
                    BinaryOperator::NotEqual => "!=",
                    BinaryOperator::Greater => ">",
                    BinaryOperator::Less => "<",
                    BinaryOperator::GreaterEqual => ">=",
                    BinaryOperator::LessEqual => "<=",
                    BinaryOperator::And => "&&",
                    BinaryOperator::Or => "||",
                    BinaryOperator::BitOr => "|",
                    BinaryOperator::BitXor => "^",
                    BinaryOperator::BitAnd => "&",
                    BinaryOperator::Shl => "<<",
                    BinaryOperator::Shr => ">>",
                };
                let prec = Self::precedence(b.operator);
                let left = self.format_expr_with_prec(&b.left, prec, false);
                let right = self.format_expr_with_prec(&b.right, prec, true);
                format!("{} {} {}", left, op, right)
            }
            Expression::Unary(u) => {
                // A binary operand keeps its parentheses: !(a == b) is not !a == b. So does a
                // unary one (and a negative literal): -(-a) is not --a
                let mut operand = self.format_expr(&u.right);
                let negative_literal = match &*u.right {
                    Expression::Literal(Literal::Integer(v, _)) => *v < 0,
                    Expression::Literal(Literal::Float(v, _)) => v.is_sign_negative(),
                    _ => false,
                };
                if matches!(*u.right, Expression::Binary(_) | Expression::Unary(_))
                    || negative_literal
                {
                    operand = format!("({})", operand);
                }
                match u.operator {
                    UnaryOperator::Negate => format!("-{}", operand),
                    UnaryOperator::Not => format!("!{}", operand),
                    UnaryOperator::BitNot => format!("~{}", operand),
                    UnaryOperator::PreIncrement => format!("++{}", operand),
                    UnaryOperator::PreDecrement => format!("--{}", operand),
                    UnaryOperator::PostIncrement => format!("{}++", operand),
                    UnaryOperator::PostDecrement => format!("{}--", operand),
                }
            }
            Expression::Literal(lit) => match lit {
                Literal::Integer(v, _) => format!("{}", v),
                Literal::Float(v, _) => {
                    let s = format!("{}", v);
                    if s.contains('.') {
                        s
                    } else {
                        format!("{}.0", s)
                    }
                }
                Literal::Boolean(v, _) => format!("{}", v),
                Literal::Character(v, span) => self.char_text(*v, *span),
                Literal::String(v, _) => format!("\"{}\"", v),
            },
            Expression::Identifier(id) => id.name.to_string(),
            Expression::FunctionCall(call) if self.template_text(call).is_some() => {
                self.template_text(call).unwrap().to_string()
            }
            Expression::FunctionCall(call) => {
                let callee = self.format_expr(&call.callee);
                let mut s = callee;
                if !call.type_arguments.is_empty() {
                    // Salivo spells a generic call `f<T>(...)` (both front ends read that form)
                    s.push('<');
                    s.push_str(
                        &call
                            .type_arguments
                            .iter()
                            .map(|t| self.format_type(t))
                            .collect::<Vec<_>>()
                            .join(", "),
                    );
                    s.push('>');
                }
                s.push('(');
                s.push_str(
                    &call
                        .arguments
                        .iter()
                        .map(|a| self.format_expr(a))
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                s.push(')');
                s
            }
            Expression::MemberAccess(ma) => {
                let obj = self.format_expr(&ma.object);
                format!("{}.{}", obj, ma.member)
            }
            Expression::Assignment(a) => {
                let target = self.format_expr(&a.target);
                let value = self.format_expr(&a.value);
                let op = match a.operator {
                    AssignmentOperator::Assign => "=",
                    AssignmentOperator::AddAssign => "+=",
                    AssignmentOperator::SubAssign => "-=",
                    AssignmentOperator::MulAssign => "*=",
                    AssignmentOperator::DivAssign => "/=",
                    AssignmentOperator::ModAssign => "%=",
                    AssignmentOperator::ShlAssign => "<<=",
                    AssignmentOperator::ShrAssign => ">>=",
                    AssignmentOperator::AndAssign => "&=",
                    AssignmentOperator::OrAssign => "|=",
                    AssignmentOperator::XorAssign => "^=",
                };
                format!("{} {} {}", target, op, value)
            }
            Expression::StructConstruction(sc) => {
                let ty = self.format_type(&sc.target_type);
                let fields = sc
                    .fields
                    .iter()
                    .map(|f| format!("{}: {}", f.name, self.format_expr(&f.value)))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{} {{ {} }}", ty, fields)
            }
            Expression::EnumConstruction(ec) => {
                let ty = self.format_type(&ec.target_type);
                let mut s = format!("{}::{}", ty, ec.variant_name);
                if let Some(payload) = &ec.payload {
                    match payload {
                        VariantConstructionPayload::Tuple(exprs) => {
                            s.push('(');
                            s.push_str(
                                &exprs
                                    .iter()
                                    .map(|e| self.format_expr(e))
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            );
                            s.push(')');
                        }
                        VariantConstructionPayload::Struct(fields) => {
                            s.push_str(" { ");
                            s.push_str(
                                &fields
                                    .iter()
                                    .map(|f| format!("{}: {}", f.name, self.format_expr(&f.value)))
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            );
                            s.push_str(" }");
                        }
                    }
                }
                s
            }
            Expression::Index(idx) => {
                let left = self.format_expr(&idx.left);
                let index = self.format_expr(&idx.index);
                format!("{}[{}]", left, index)
            }
            Expression::Range(r) => {
                let start = r
                    .start
                    .as_ref()
                    .map(|s| self.format_expr(s))
                    .unwrap_or_default();
                let end = r
                    .end
                    .as_ref()
                    .map(|e| self.format_expr(e))
                    .unwrap_or_default();
                let op = if r.inclusive { "..=" } else { ".." };
                format!("{}{}{}", start, op, end)
            }
            Expression::Match(m) => self.format_match_expr(m),
            Expression::Await(aw) => {
                // Salivo's await is a prefix operator (`.await` is not read by Stage 3)
                let target = self.format_expr(&aw.target);
                if matches!(*aw.target, Expression::Binary(_)) {
                    format!("await ({})", target)
                } else {
                    format!("await {}", target)
                }
            }
            Expression::Format(f) => {
                // `format!("x={} {{y}}", a)` as written: the holes become `{}` / `{:?}` again, a
                // literal brace is doubled, and the hole expressions follow as arguments
                let mut text = String::new();
                let mut args = Vec::new();
                for seg in &f.segments {
                    match seg {
                        salivo_frontend::ast::FormatSegment::Literal(lit) => {
                            text.push_str(&lit.replace('{', "{{").replace('}', "}}"))
                        }
                        salivo_frontend::ast::FormatSegment::Expression(e) => {
                            text.push_str("{}");
                            args.push(self.format_expr(e));
                        }
                        salivo_frontend::ast::FormatSegment::DebugExpression(e) => {
                            text.push_str("{:?}");
                            args.push(self.format_expr(e));
                        }
                    }
                }
                let mut s = format!("format!(\"{}\"", text);
                for a in args {
                    s.push_str(", ");
                    s.push_str(&a);
                }
                s.push(')');
                s
            }
            Expression::Try(t) => {
                let inner = self.format_expr(&t.expr);
                format!("{}?", inner)
            }
            Expression::Block(b) => {
                // `{ a; let x = 1; }` on one line when every statement is a let or an expression;
                // any other statement (return, if, ...) puts the block on its own lines
                let inline = b.block.statements.iter().all(|s| {
                    matches!(
                        s,
                        Statement::Expression(_) | Statement::VariableDeclaration(_)
                    )
                });
                if b.block.statements.is_empty() {
                    "{}".to_string()
                } else if inline {
                    let stmts: Vec<String> = b
                        .block
                        .statements
                        .iter()
                        .map(|s| format!("{};", self.format_stmt_inline(s)))
                        .collect();
                    format!("{{ {} }}", stmts.join(" "))
                } else {
                    let outer = std::mem::take(&mut self.output);
                    self.indent_level += 1;
                    self.format_body(&b.block);
                    self.indent_level -= 1;
                    let inner = std::mem::replace(&mut self.output, outer);
                    format!("{{\n{}{}}}", inner, self.indent())
                }
            }
        }
    }

    fn format_match_expr(&mut self, m: &MatchExpression) -> String {
        let target = self.format_expr(&m.target);
        let mut s = format!("match ({}) {{\n", target);
        self.indent_level += 1;
        for arm in &m.arms {
            let pat = self.format_pattern(&arm.pattern);
            let body = self.format_expr(&arm.expression);
            let line = if let Some(guard) = &arm.guard {
                let g = self.format_expr(guard);
                format!("{}{} if {} => {},\n", self.indent(), pat, g, body)
            } else {
                format!("{}{} => {},\n", self.indent(), pat, body)
            };
            s.push_str(&line);
        }
        self.indent_level -= 1;
        s.push_str(&self.indent());
        s.push('}');
        s
    }

    fn format_pattern(&mut self, pat: &Pattern) -> String {
        match pat {
            Pattern::Literal(lit) => match lit {
                Literal::Integer(v, _) => format!("{}", v),
                Literal::Float(v, _) => {
                    let s = format!("{}", v);
                    if s.contains('.') {
                        s
                    } else {
                        format!("{}.0", s)
                    }
                }
                Literal::Boolean(v, _) => format!("{}", v),
                Literal::Character(v, span) => self.char_text(*v, *span),
                Literal::String(v, _) => format!("\"{}\"", v),
            },
            Pattern::Identifier(id) => id.name.to_string(),
            Pattern::Wildcard(_) => "_".to_string(),
            Pattern::Struct(sp) => {
                let mut s = sp.struct_name.to_string();
                s.push_str(" { ");
                let fields: Vec<String> = sp
                    .fields
                    .iter()
                    .map(|f| {
                        if let Some(inner_pat) = &f.pattern {
                            format!("{}: {}", f.field_name, self.format_pattern(inner_pat))
                        } else {
                            f.field_name.to_string()
                        }
                    })
                    .collect();
                s.push_str(&fields.join(", "));
                if sp.has_rest {
                    if !sp.fields.is_empty() {
                        s.push_str(", ");
                    }
                    s.push_str("..");
                }
                s.push_str(" }");
                s
            }
            Pattern::Tuple(tp) => {
                let parts: Vec<String> =
                    tp.elements.iter().map(|p| self.format_pattern(p)).collect();
                format!("({})", parts.join(", "))
            }
            Pattern::Enum(ep) => {
                let mut s = String::new();
                if let Some(en) = ep.enum_name {
                    s.push_str(en);
                    s.push_str("::");
                }
                s.push_str(ep.variant_name);
                if let Some(payload) = &ep.payload {
                    // For struct patterns, inline the fields directly
                    if let Pattern::Struct(sp) = payload.as_ref() {
                        s.push_str(" { ");
                        let fields: Vec<String> = sp
                            .fields
                            .iter()
                            .map(|f| {
                                if let Some(inner_pat) = &f.pattern {
                                    format!("{}: {}", f.field_name, self.format_pattern(inner_pat))
                                } else {
                                    f.field_name.to_string()
                                }
                            })
                            .collect();
                        s.push_str(&fields.join(", "));
                        if sp.has_rest {
                            if !sp.fields.is_empty() {
                                s.push_str(", ");
                            }
                            s.push_str("..");
                        }
                        s.push_str(" }");
                    } else {
                        s.push('(');
                        s.push_str(&self.format_pattern(payload));
                        s.push(')');
                    }
                }
                s
            }
            Pattern::Or(pats, _) => pats
                .iter()
                .map(|p| self.format_pattern(p))
                .collect::<Vec<_>>()
                .join(" | "),
            Pattern::Range(r) => {
                let start = self.format_pattern(&r.start);
                let end = self.format_pattern(&r.end);
                if r.inclusive {
                    format!("{}..={}", start, end)
                } else {
                    format!("{}..{}", start, end)
                }
            }
        }
    }
}

#[cfg(test)]
mod round_trip_tests {
    use super::*;

    fn fmt(src: &str) -> String {
        Formatter::format_source(src, FormatterConfig::default())
            .unwrap_or_else(|e| panic!("format failed: {}\n{}", e, src))
    }

    /// Formats `src`, checks the text is `expected`, then re-parses and formats the output
    /// again: the second pass must give the same text
    fn round_trip(src: &str, expected: &str) {
        let first = fmt(src);
        assert_eq!(first, expected, "first pass");
        let second = fmt(&first);
        assert_eq!(second, first, "second pass changed the output");
    }

    fn body(lines: &str) -> String {
        format!("func main() -> int {{\n{}    return 0;\n}}\n", lines)
    }

    #[test]
    fn char_escapes_are_printed_as_written() {
        let src = body(concat!(
            "    let a = '\\n';\n",
            "    let b = '\\t';\n",
            "    let c = '\\\\';\n",
            "    let d = '\\'';\n",
            "    let e = match (a) {\n",
            "        '\\n' => 1,\n",
            "        '\\'' => 2,\n",
            "        _ => 0,\n",
            "    };\n",
        ));
        round_trip(&src, &src);
    }

    #[test]
    fn i64_min_literal_round_trips() {
        let src = body(concat!(
            "    let m = -9223372036854775808;\n",
            "    let n = m - -9223372036854775808;\n",
            "    let p = match (m) {\n",
            "        -9223372036854775808 => 1,\n",
            "        _ => 0,\n",
            "    };\n",
        ));
        round_trip(&src, &src);
    }

    #[test]
    fn unary_operand_of_unary_is_parenthesized() {
        let src = body(concat!(
            "    let a = 1;\n",
            "    let b = -(-a);\n",
            "    let c = !(!true);\n",
            "    let d = ~(-a);\n",
            "    let e = -(-9223372036854775808);\n",
        ));
        round_trip(&src, &src);
    }

    #[test]
    fn block_arm_statements_keep_semicolons() {
        let src = body(concat!(
            "    let m = 1;\n",
            "    match (m) {\n",
            "        1 => { outln(\"a\"); outln(\"b\"); },\n",
            "        _ => { let mut z = 1; z += 2; },\n",
            "    };\n",
        ));
        round_trip(&src, &src);
    }

    #[test]
    fn block_arm_with_other_statements_keeps_them() {
        let src = concat!(
            "func f(int m) -> int {\n",
            "    match (m) {\n",
            "        1 => {\n",
            "            return 5;\n",
            "        },\n",
            "        2 => {\n",
            "            if (m > 1) {\n",
            "                outln(\"x\");\n",
            "            }\n",
            "        },\n",
            "        _ => { outln(\"y\"); },\n",
            "    };\n",
            "    return 0;\n",
            "}\n",
        );
        round_trip(src, src);
    }

    #[test]
    fn format_macro_is_printed_as_written() {
        let src = body(concat!(
            "    let m = 1;\n",
            "    let s = format!(\"x={} y={:?} {{lit}}\", m, m + 1);\n",
            "    let t = format!(\"{{}}\");\n",
            "    let u = format!(\"{}\", format!(\"{}\", m));\n",
            "    let v = format!(\"a\\n{}\\t\", m);\n",
            "    let w = $\"a{m}b {{c}}\";\n",
        ));
        round_trip(&src, &src);
    }
}

#[cfg(test)]
mod paren_tests {
    use super::*;

    /// Formatting must never change what an expression computes: equal-precedence right operands keep their parentheses.
    #[test]
    fn right_operand_parentheses_are_kept() {
        let src = "func main() -> int {\n    let a = 10 - (4 + 3);\n    let b = 2 * (3 / 2);\n    let c = 9 % (2 * 4);\n    let d = (10 - 4) + 3;\n    return a + b + c + d;\n}\n";
        let out = Formatter::format_source(src, FormatterConfig::default()).unwrap();
        assert!(out.contains("10 - (4 + 3)"), "{}", out);
        assert!(out.contains("2 * (3 / 2)"), "{}", out);
        assert!(out.contains("9 % (2 * 4)"), "{}", out);
        assert!(out.contains("10 - 4 + 3"), "{}", out);
        let again = Formatter::format_source(&out, FormatterConfig::default()).unwrap();
        assert_eq!(out, again);
    }
}
