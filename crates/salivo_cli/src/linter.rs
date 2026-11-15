// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use salivo_frontend::ast::*;
use salivo_semantic::analyzer::SemanticModel;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum LintSeverity {
    Allow,
    #[default]
    Warn,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinterConfig {
    pub rules: HashMap<String, LintSeverity>,
    pub max_function_length: usize,
    pub max_nesting_depth: usize,
    pub enforce_snake_case: bool,
    pub enforce_pascal_case: bool,
    pub check_pub_docs: bool,
}

impl Default for LinterConfig {
    fn default() -> Self {
        let mut rules = HashMap::new();
        // Correctness
        rules.insert(
            "correctness/unused_variable".to_string(),
            LintSeverity::Warn,
        );
        rules.insert(
            "correctness/unused_parameter".to_string(),
            LintSeverity::Warn,
        );
        rules.insert("correctness/unused_import".to_string(), LintSeverity::Warn);
        rules.insert("correctness/dead_code".to_string(), LintSeverity::Warn);
        rules.insert(
            "correctness/unreachable_code".to_string(),
            LintSeverity::Warn,
        );
        rules.insert(
            "correctness/duplicate_match_arm".to_string(),
            LintSeverity::Warn,
        );
        rules.insert(
            "correctness/redundant_condition".to_string(),
            LintSeverity::Warn,
        );
        rules.insert(
            "correctness/suspicious_assignment".to_string(),
            LintSeverity::Warn,
        );

        // Style
        rules.insert("style/naming_convention".to_string(), LintSeverity::Warn);
        rules.insert("style/import_ordering".to_string(), LintSeverity::Warn);
        rules.insert("style/long_function".to_string(), LintSeverity::Warn);
        rules.insert("style/deep_nesting".to_string(), LintSeverity::Warn);
        rules.insert(
            "style/redundant_parentheses".to_string(),
            LintSeverity::Warn,
        );

        // Performance
        rules.insert(
            "performance/unnecessary_clone".to_string(),
            LintSeverity::Warn,
        );
        rules.insert(
            "performance/repeated_allocation".to_string(),
            LintSeverity::Warn,
        );

        // Async
        rules.insert("async/missing_await".to_string(), LintSeverity::Warn);
        rules.insert("async/unused_async_result".to_string(), LintSeverity::Warn);
        rules.insert("async/blocking_in_async".to_string(), LintSeverity::Warn);

        // API Usage
        rules.insert("api/incorrect_visibility".to_string(), LintSeverity::Warn);
        rules.insert("api/deprecated_api".to_string(), LintSeverity::Warn);

        // Documentation
        rules.insert("doc/missing_pub_doc".to_string(), LintSeverity::Warn);

        Self {
            rules,
            max_function_length: 50,
            max_nesting_depth: 4,
            enforce_snake_case: true,
            enforce_pascal_case: true,
            check_pub_docs: true,
        }
    }
}

impl LinterConfig {
    pub fn load_from_file(path: &Path) -> Self {
        if path.exists() {
            if let Ok(content) = fs::read_to_string(path) {
                if let Ok(cfg) = toml::from_str::<LinterConfig>(&content) {
                    return cfg;
                }
            }
        }
        LinterConfig::default()
    }

    pub fn get_severity(&self, rule_id: &str) -> LintSeverity {
        if let Some(&sev) = self.rules.get(rule_id) {
            sev
        } else {
            LintSeverity::Warn
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LintDiagnostic {
    pub rule_id: String,
    pub severity: LintSeverity,
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub suggested_fix: Option<String>,
    pub reference_url: String,
}

pub struct LinterEngine<'a> {
    pub config: LinterConfig,
    pub source: &'a str,
    pub file_name: String,
    pub diagnostics: Vec<LintDiagnostic>,
}

impl<'a> LinterEngine<'a> {
    pub fn new(config: LinterConfig, source: &'a str, file_name: &str) -> Self {
        Self {
            config,
            source,
            file_name: file_name.to_string(),
            diagnostics: Vec::new(),
        }
    }

    pub fn lint(&mut self, program: &Program<'a>, _model: &SemanticModel) {
        for module in &program.modules {
            self.check_imports(&module.imports);
            for stmt in &module.statements {
                self.check_statement(stmt, 0, false);
            }
        }
    }

    fn add_diagnostic(
        &mut self,
        rule_id: &str,
        line: usize,
        column: usize,
        message: &str,
        fix: Option<&str>,
    ) {
        let severity = self.config.get_severity(rule_id);
        if severity == LintSeverity::Allow {
            return;
        }

        self.diagnostics.push(LintDiagnostic {
            rule_id: rule_id.to_string(),
            severity,
            file: self.file_name.clone(),
            line,
            column,
            message: message.to_string(),
            suggested_fix: fix.map(|s| s.to_string()),
            reference_url: format!(
                "https://salivo.dev/docs/lints/{}",
                rule_id.replace('/', "_")
            ),
        });
    }

    fn check_imports(&mut self, imports: &[ImportDecl<'a>]) {
        let mut prev_path: Option<String> = None;
        let mut seen_paths = std::collections::HashSet::new();

        for import in imports {
            let path_str = import.path.join(".");

            // Check duplicate import
            if seen_paths.contains(&path_str) {
                self.add_diagnostic(
                    "correctness/unused_import",
                    import.span.line,
                    import.span.column,
                    &format!("Duplicate import of '{}'", path_str),
                    Some(&format!("Remove redundant import '{}'", path_str)),
                );
            } else {
                seen_paths.insert(path_str.clone());
            }

            // Check import ordering
            if let Some(prev) = &prev_path {
                if prev > &path_str {
                    self.add_diagnostic(
                        "style/import_ordering",
                        import.span.line,
                        import.span.column,
                        &format!(
                            "Import '{}' is not alphabetically sorted after '{}'",
                            path_str, prev
                        ),
                        Some("Sort import statements alphabetically"),
                    );
                }
            }
            prev_path = Some(path_str);
        }
    }

    fn check_statement(&mut self, stmt: &Statement<'a>, nesting: usize, in_async: bool) {
        if nesting > self.config.max_nesting_depth {
            let span = self.statement_span(stmt);
            self.add_diagnostic(
                "style/deep_nesting",
                span.line,
                span.column,
                &format!(
                    "Block nesting level ({}) exceeds maximum threshold ({})",
                    nesting, self.config.max_nesting_depth
                ),
                Some("Refactor logic into helper functions to reduce nesting depth"),
            );
        }

        match stmt {
            Statement::Function(f) => self.check_function(f, nesting),
            Statement::VariableDeclaration(v) => self.check_var_decl(v),
            Statement::ConstantDeclaration(c) => self.check_const_decl(c),
            Statement::StructDeclaration(s) => self.check_struct_decl(s),
            Statement::EnumDeclaration(e) => self.check_enum_decl(e),
            Statement::TraitDeclaration(t) => self.check_trait_decl(t),
            Statement::ImplDeclaration(imp) => self.check_impl_decl(imp, nesting),
            Statement::If(if_stmt) => self.check_if(if_stmt, nesting, in_async),
            Statement::While(w) => self.check_while(w, nesting, in_async),
            Statement::For(f) => self.check_for(f, nesting, in_async),
            Statement::Return(r) => {
                if let Some(val) = &r.value {
                    self.check_expr(val, in_async);
                }
            }
            Statement::Expression(expr) => self.check_expr(expr, in_async),
            Statement::Block(block) => self.check_block(block, nesting + 1, in_async),
            _ => {}
        }
    }

    fn check_function(&mut self, f: &Function<'a>, nesting: usize) {
        // Naming convention: snake_case for functions
        if self.config.enforce_snake_case && !is_snake_case(f.name) {
            self.add_diagnostic(
                "style/naming_convention",
                f.span.line,
                f.span.column,
                &format!("Function name '{}' should use snake_case", f.name),
                Some(&format!("Rename '{}' to snake_case", f.name)),
            );
        }

        // Check doc comment for pub functions
        if f.pub_span.is_some()
            && self.config.check_pub_docs
            && !self.has_leading_doc_comment(f.span.line)
        {
            self.add_diagnostic(
                "doc/missing_pub_doc",
                f.span.line,
                f.span.column,
                &format!(
                    "Public function '{}' is missing a leading documentation comment (`///`)",
                    f.name
                ),
                Some(&format!(
                    "Add documentation comment `/// ...` above `pub func {}`",
                    f.name
                )),
            );
        }

        // Check function length
        let line_count = f
            .body
            .statements
            .last()
            .map(|s| self.statement_span(s).line.saturating_sub(f.span.line) + 1)
            .unwrap_or(1);
        if line_count > self.config.max_function_length {
            self.add_diagnostic(
                "style/long_function",
                f.span.line,
                f.span.column,
                &format!(
                    "Function '{}' length ({} lines) exceeds maximum allowed ({} lines)",
                    f.name, line_count, self.config.max_function_length
                ),
                Some("Extract code blocks into smaller helper functions"),
            );
        }

        // Check parameters and body statements
        let mut param_names = std::collections::HashSet::new();
        for p in &f.parameters {
            if self.config.enforce_snake_case && !is_snake_case(p.name) {
                self.add_diagnostic(
                    "style/naming_convention",
                    p.span.line,
                    p.span.column,
                    &format!("Parameter name '{}' should use snake_case", p.name),
                    Some("Rename parameter to snake_case"),
                );
            }
            param_names.insert(p.name);
        }

        // Check dead code after return inside body
        self.check_block(&f.body, nesting + 1, f.is_async);
    }

    fn check_var_decl(&mut self, v: &VariableDeclaration<'a>) {
        if self.config.enforce_snake_case && !is_snake_case(v.name) && !v.name.starts_with('_') {
            self.add_diagnostic(
                "style/naming_convention",
                v.span.line,
                v.span.column,
                &format!("Variable name '{}' should use snake_case", v.name),
                Some(&format!(
                    "Rename '{}' to snake_case or prefix with '_'",
                    v.name
                )),
            );
        }

        if let Some(init) = &v.initializer {
            self.check_expr(init, false);
            // Self assignment check: let x = x;
            if let Expression::Identifier(id) = init {
                if id.name == v.name {
                    self.add_diagnostic(
                        "correctness/suspicious_assignment",
                        v.span.line,
                        v.span.column,
                        &format!("Suspicious self-assignment of variable '{}'", v.name),
                        Some("Remove redundant self-assignment"),
                    );
                }
            }
        }
    }

    fn check_const_decl(&mut self, c: &ConstantDeclaration<'a>) {
        if !is_screaming_snake_case(c.name) {
            self.add_diagnostic(
                "style/naming_convention",
                c.span.line,
                c.span.column,
                &format!("Constant name '{}' should use SCREAMING_SNAKE_CASE", c.name),
                Some(&format!(
                    "Rename '{}' to uppercase SCREAMING_SNAKE_CASE",
                    c.name
                )),
            );
        }
        self.check_expr(&c.initializer, false);
    }

    fn check_struct_decl(&mut self, s: &StructDeclaration<'a>) {
        if self.config.enforce_pascal_case && !is_pascal_case(s.name) {
            self.add_diagnostic(
                "style/naming_convention",
                s.span.line,
                s.span.column,
                &format!("Struct name '{}' should use PascalCase", s.name),
                Some(&format!("Rename struct '{}' to PascalCase", s.name)),
            );
        }

        if s.pub_span.is_some()
            && self.config.check_pub_docs
            && !self.has_leading_doc_comment(s.span.line)
        {
            self.add_diagnostic(
                "doc/missing_pub_doc",
                s.span.line,
                s.span.column,
                &format!(
                    "Public struct '{}' is missing a leading documentation comment (`///`)",
                    s.name
                ),
                Some(&format!(
                    "Add documentation comment `/// ...` above `pub struct {}`",
                    s.name
                )),
            );
        }
    }

    fn check_enum_decl(&mut self, e: &EnumDeclaration<'a>) {
        if self.config.enforce_pascal_case && !is_pascal_case(e.name) {
            self.add_diagnostic(
                "style/naming_convention",
                e.span.line,
                e.span.column,
                &format!("Enum name '{}' should use PascalCase", e.name),
                Some(&format!("Rename enum '{}' to PascalCase", e.name)),
            );
        }

        for variant in &e.variants {
            if self.config.enforce_pascal_case && !is_pascal_case(variant.name) {
                self.add_diagnostic(
                    "style/naming_convention",
                    variant.span.line,
                    variant.span.column,
                    &format!("Enum variant '{}' should use PascalCase", variant.name),
                    Some(&format!("Rename variant '{}' to PascalCase", variant.name)),
                );
            }
        }
    }

    fn check_trait_decl(&mut self, t: &TraitDeclaration<'a>) {
        if self.config.enforce_pascal_case && !is_pascal_case(t.name) {
            self.add_diagnostic(
                "style/naming_convention",
                t.span.line,
                t.span.column,
                &format!("Trait name '{}' should use PascalCase", t.name),
                Some(&format!("Rename trait '{}' to PascalCase", t.name)),
            );
        }
    }

    fn check_impl_decl(&mut self, imp: &ImplDeclaration<'a>, nesting: usize) {
        for m in &imp.methods {
            self.check_block(&m.body, nesting + 1, m.is_async);
        }
    }

    fn check_if(&mut self, if_stmt: &IfStatement<'a>, nesting: usize, in_async: bool) {
        // Redundant condition check: if (true) or if (false)
        if let Expression::Literal(Literal::Boolean(val, span)) = &if_stmt.condition {
            let rule = if *val {
                "correctness/redundant_condition"
            } else {
                "correctness/unreachable_code"
            };
            let msg = if *val {
                "Condition is statically `true`"
            } else {
                "Condition is statically `false`, making `then` block unreachable"
            };
            self.add_diagnostic(
                rule,
                span.line,
                span.column,
                msg,
                Some("Remove redundant boolean condition"),
            );
        }

        self.check_expr(&if_stmt.condition, in_async);
        self.check_block(&if_stmt.then_branch, nesting + 1, in_async);
        if let Some(else_b) = &if_stmt.else_branch {
            self.check_statement(else_b, nesting + 1, in_async);
        }
    }

    fn check_while(&mut self, w: &WhileStatement<'a>, nesting: usize, in_async: bool) {
        if let Expression::Literal(Literal::Boolean(false, span)) = &w.condition {
            self.add_diagnostic(
                "correctness/unreachable_code",
                span.line,
                span.column,
                "Loop condition is statically `false`, loop body is unreachable",
                Some("Remove unreachable `while (false)` loop"),
            );
        }

        self.check_expr(&w.condition, in_async);
        self.check_block(&w.body, nesting + 1, in_async);
    }

    fn check_for(&mut self, f: &ForStatement<'a>, nesting: usize, in_async: bool) {
        if let Some(init) = &f.initializer {
            self.check_statement(init, nesting, in_async);
        }
        if let Some(cond) = &f.condition {
            self.check_expr(cond, in_async);
        }
        if let Some(inc) = &f.increment {
            self.check_expr(inc, in_async);
        }
        self.check_block(&f.body, nesting + 1, in_async);
    }

    fn check_block(&mut self, block: &Block<'a>, nesting: usize, in_async: bool) {
        let mut returned = false;
        for stmt in &block.statements {
            if returned {
                let span = self.statement_span(stmt);
                self.add_diagnostic(
                    "correctness/dead_code",
                    span.line,
                    span.column,
                    "Unreachable statement following `return`, `break`, or `continue`",
                    Some("Remove unreachable dead code"),
                );
            }

            self.check_statement(stmt, nesting, in_async);

            match stmt {
                Statement::Return(_) | Statement::Break(_) | Statement::Continue(_) => {
                    returned = true;
                }
                _ => {}
            }
        }
    }

    fn check_expr(&mut self, expr: &Expression<'a>, in_async: bool) {
        match expr {
            Expression::Binary(b) => {
                self.check_expr(&b.left, in_async);
                self.check_expr(&b.right, in_async);

                // Self comparison check: x == x
                if b.operator == BinaryOperator::Equal {
                    if let (Expression::Identifier(l), Expression::Identifier(r)) =
                        (b.left.as_ref(), b.right.as_ref())
                    {
                        if l.name == r.name {
                            self.add_diagnostic(
                                "correctness/redundant_condition",
                                b.span.line,
                                b.span.column,
                                &format!(
                                    "Self-comparison of identifier '{}' is always true",
                                    l.name
                                ),
                                Some("Remove redundant self-comparison"),
                            );
                        }
                    }
                }
            }
            Expression::Unary(u) => {
                self.check_expr(&u.right, in_async);
            }
            Expression::FunctionCall(call) => {
                self.check_expr(&call.callee, in_async);
                for arg in &call.arguments {
                    self.check_expr(arg, in_async);
                }

                // Check for blocking calls inside async context
                if in_async {
                    if let Expression::MemberAccess(ma) = call.callee.as_ref() {
                        if ma.member == "file_read_sync"
                            || ma.member == "file_write_sync"
                            || ma.member == "thread_sleep"
                        {
                            self.add_diagnostic(
                                "async/blocking_in_async",
                                call.span.line,
                                call.span.column,
                                &format!("Synchronous blocking operation '{}.{}' invoked inside async context", self.format_expr_short(&ma.object), ma.member),
                                Some("Use non-blocking async operations instead"),
                            );
                        }
                    }
                }

                // Check for deprecated API usage
                if let Expression::Identifier(id) = call.callee.as_ref() {
                    if id.name.contains("deprecated") || id.name.starts_with("legacy_") {
                        self.add_diagnostic(
                            "api/deprecated_api",
                            call.span.line,
                            call.span.column,
                            &format!("Call to deprecated API '{}'", id.name),
                            Some("Replace deprecated function with modern API equivalent"),
                        );
                    }
                }
            }
            Expression::Match(m) => {
                self.check_expr(&m.target, in_async);
                let mut seen_patterns = std::collections::HashSet::new();
                for arm in &m.arms {
                    let pat_str = format!("{:?}", arm.pattern);
                    if seen_patterns.contains(&pat_str) {
                        self.add_diagnostic(
                            "correctness/duplicate_match_arm",
                            arm.span.line,
                            arm.span.column,
                            "Duplicate pattern match arm detected",
                            Some("Remove duplicate match arm"),
                        );
                    } else {
                        seen_patterns.insert(pat_str);
                    }
                    self.check_expr(&arm.expression, in_async);
                }
            }
            Expression::Assignment(a) => {
                self.check_expr(&a.target, in_async);
                self.check_expr(&a.value, in_async);
            }
            Expression::MemberAccess(ma) => {
                self.check_expr(&ma.object, in_async);
            }
            Expression::StructConstruction(sc) => {
                for f in &sc.fields {
                    self.check_expr(&f.value, in_async);
                }
            }
            Expression::Await(aw) => {
                self.check_expr(&aw.target, in_async);
            }
            _ => {}
        }
    }

    fn format_expr_short(&self, expr: &Expression<'a>) -> String {
        match expr {
            Expression::Identifier(id) => id.name.to_string(),
            _ => "expr".to_string(),
        }
    }

    fn has_leading_doc_comment(&self, item_line: usize) -> bool {
        if item_line <= 1 {
            return false;
        }
        let lines: Vec<&str> = self.source.lines().collect();
        if item_line - 2 < lines.len() {
            let prev = lines[item_line - 2].trim();
            return prev.starts_with("///") || prev.starts_with("/**");
        }
        false
    }

    fn statement_span(&self, stmt: &Statement<'a>) -> salivo_common::span::Span {
        match stmt {
            Statement::Function(f) => f.span,
            Statement::VariableDeclaration(v) => v.span,
            Statement::ConstantDeclaration(c) => c.span,
            Statement::StructDeclaration(s) => s.span,
            Statement::EnumDeclaration(e) => e.span,
            Statement::TypeAliasDeclaration(t) => t.span,
            Statement::TraitDeclaration(t) => t.span,
            Statement::ImplDeclaration(imp) => imp.span,
            Statement::If(i) => i.span,
            Statement::While(w) => w.span,
            Statement::For(f) => f.span,
            Statement::Return(r) => r.span,
            Statement::Break(s) => *s,
            Statement::Continue(s) => *s,
            Statement::Expression(e) => e.span(),
            Statement::Block(b) => b.span,
        }
    }
}

fn is_snake_case(s: &str) -> bool {
    if s.is_empty() || s.starts_with('_') {
        return true;
    }
    !s.chars().any(|c| c.is_uppercase()) && !s.contains('-')
}

fn is_pascal_case(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    s.chars().next().is_some_and(|c| c.is_uppercase()) && !s.contains('_') && !s.contains('-')
}

fn is_screaming_snake_case(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    !s.chars().any(|c| c.is_lowercase()) && !s.contains('-')
}
