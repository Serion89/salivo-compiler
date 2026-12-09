// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::hir::*;
use salivo_common::span::Span;
use salivo_frontend::ast;
use salivo_semantic::analyzer::{InstantiationKind, SemanticModel};
use salivo_semantic::types::{mangle_generic_name, mangle_trait_method, SemanticType};

/// Lowers an AST to a High-Level Intermediate Representation (HIR).
/// Reuses type information from the SemanticModel.
pub struct HirLowering<'a> {
    model: &'a SemanticModel,
    current_context: String,
    type_env: std::collections::HashMap<String, SemanticType>,
    /// Statements an expression needs to run first (the early return of `expr?`); lower_block inserts
    /// them before the statement being lowered
    pending: std::cell::RefCell<Vec<HirStatement>>,
    /// Return type of the function being lowered (the early return of `expr?` builds one)
    fn_return_ty: std::cell::RefCell<SemanticType>,
    try_counter: std::cell::Cell<usize>,
    /// Local names declared in each enclosing scope: a local named like a global or constant (`let E`
    /// next to std.math's `E`) is that local, not the global
    local_scopes: std::cell::RefCell<Vec<std::collections::HashSet<String>>>,
}

impl<'a> HirLowering<'a> {
    pub fn new(model: &'a SemanticModel) -> Self {
        Self {
            model,
            current_context: String::new(),
            type_env: std::collections::HashMap::new(),
            pending: std::cell::RefCell::new(Vec::new()),
            fn_return_ty: std::cell::RefCell::new(SemanticType::Void),
            try_counter: std::cell::Cell::new(0),
            local_scopes: std::cell::RefCell::new(Vec::new()),
        }
    }

    pub fn lower(mut self, program: &ast::Program) -> Result<HirProgram, String> {
        let mut functions = Vec::new();
        let all_statements: Vec<&ast::Statement> =
            program.modules.iter().flat_map(|m| &m.statements).collect();

        for module in &program.modules {
            let mod_name = module
                .decl
                .as_ref()
                .map(|d| d.name.join("."))
                .unwrap_or_default();
            for stmt in &module.statements {
                if let ast::Statement::Function(f) = stmt {
                    if f.type_parameters.is_empty() {
                        self.current_context = String::new();
                        self.type_env.clear();
                        let mut hir_fn = self.lower_function(f)?;
                        if !mod_name.is_empty() && !hir_fn.name.contains('.') {
                            hir_fn.name = format!("{}.{}", mod_name, f.name);
                        }
                        functions.push(hir_fn);
                    }
                }
            }
        }

        for stmt in &all_statements {
            if let ast::Statement::ImplDeclaration(i) = stmt {
                let target_ty = self.resolve_type_from_ast(&i.target_type);
                let base_type_str = match &target_ty {
                    SemanticType::Struct(n) => n.clone(),
                    SemanticType::Enum(n) => n.clone(),
                    SemanticType::GenericInstance { base_name, .. } => base_name.clone(),
                    _ => target_ty.to_string(),
                };

                for method in &i.methods {
                    self.current_context = String::new();
                    self.type_env.clear();

                    let mangled_name =
                        mangle_trait_method(&base_type_str, &i.trait_name, &method.name);

                    let mut params = Vec::new();
                    if method.takes_self {
                        params.push(HirVariable {
                            name: "self".to_string(),
                            ty: target_ty.clone(),
                            is_const: false,
                        });
                    }
                    for param in &method.parameters {
                        params.push(HirVariable {
                            name: param.name.to_string(),
                            ty: self.resolve_type_from_ast(&param.ty),
                            is_const: false,
                        });
                    }

                    let return_type = if let Some(rt) = &method.return_type {
                        self.resolve_type_from_ast(rt)
                    } else {
                        SemanticType::Void
                    };

                    let body = self.lower_block(&method.body)?;

                    functions.push(HirFunction {
                        name: mangled_name,
                        is_async: method.is_async,
                        params,
                        return_type,
                        body,
                        span: method.span,
                    });
                }

                // Now check for any methods omitted by the impl that have a default body in the trait.
                if let Some(trait_stmt) = all_statements.iter().copied().find(|s| {
                    if let ast::Statement::TraitDeclaration(t) = s {
                        t.name == i.trait_name
                    } else {
                        false
                    }
                }) {
                    if let ast::Statement::TraitDeclaration(t) = trait_stmt {
                        for default_method in &t.methods {
                            // If the impl didn't provide this method, and it has a default body, compile it!
                            if !i.methods.iter().any(|m| m.name == default_method.name) {
                                if let Some(body_ast) = &default_method.body {
                                    self.current_context = String::new();
                                    self.type_env.clear();

                                    let mangled_name = mangle_trait_method(
                                        &base_type_str,
                                        &i.trait_name,
                                        &default_method.name,
                                    );

                                    let mut params = Vec::new();
                                    if default_method.takes_self {
                                        params.push(HirVariable {
                                            name: "self".to_string(),
                                            ty: target_ty.clone(),
                                            is_const: false,
                                        });
                                    }
                                    for param in &default_method.parameters {
                                        params.push(HirVariable {
                                            name: param.name.to_string(),
                                            ty: self.resolve_type_from_ast(&param.ty),
                                            is_const: false,
                                        });
                                    }

                                    let return_type = if let Some(rt) = &default_method.return_type
                                    {
                                        self.resolve_type_from_ast(rt)
                                    } else {
                                        SemanticType::Void
                                    };

                                    let body = self.lower_block(body_ast)?;

                                    functions.push(HirFunction {
                                        name: mangled_name,
                                        is_async: default_method.is_async,
                                        params,
                                        return_type,
                                        body,
                                        span: default_method.span,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // Pass 2: Lower monomorphized function instantiations
        for inst in &self.model.instantiations {
            if inst.kind != InstantiationKind::Function {
                continue;
            }
            let mut found_func = None;
            for module in &program.modules {
                let mod_name = module
                    .decl
                    .as_ref()
                    .map(|d| d.name.join("."))
                    .unwrap_or_default();
                for stmt in &module.statements {
                    if let ast::Statement::Function(f) = stmt {
                        if f.type_parameters.is_empty() {
                            continue;
                        }
                        let fqn = if mod_name.is_empty() {
                            f.name.to_string()
                        } else {
                            format!("{}.{}", mod_name, f.name)
                        };
                        if fqn == inst.original_name
                            || (inst.original_name.contains('.')
                                && fqn.ends_with(&inst.original_name))
                            || (!inst.original_name.contains('.') && f.name == inst.original_name)
                        {
                            found_func = Some(f);
                            break;
                        }
                    }
                }
                if found_func.is_some() {
                    break;
                }
            }
            if let Some(f) = found_func {
                self.current_context = inst.mangled_name.clone();
                self.type_env = inst.type_env.clone();

                let mut hir_f = self.lower_function(f)?;
                hir_f.name = inst.mangled_name.clone();
                functions.push(hir_f);
            }
        }
        // Pass 3: Global Variables & Constants Initialization
        let mut init_statements = Vec::new();
        for stmt in &all_statements {
            if let ast::Statement::VariableDeclaration(v) = stmt {
                if v.is_global {
                    if let Some(hir_stmt) = self.lower_statement(stmt)? {
                        init_statements.push(hir_stmt);
                    }
                }
            } else if let ast::Statement::ConstantDeclaration(_) = stmt {
                if let Some(hir_stmt) = self.lower_statement(stmt)? {
                    init_statements.push(hir_stmt);
                }
            }
        }

        if !init_statements.is_empty() {
            functions.push(HirFunction {
                name: "__salivo_globals_init".to_string(),
                is_async: false,
                params: vec![],
                return_type: SemanticType::Void,
                body: HirBlock {
                    statements: init_statements,
                    span: Span::default(),
                },
                span: Span::default(),
            });

            // Inject call to __salivo_globals_init at the start of main
            if let Some(main_func) = functions
                .iter_mut()
                .find(|f| f.name == "main" || f.name.ends_with(".main"))
            {
                main_func.body.statements.insert(
                    0,
                    HirStatement::Expression(HirExpression {
                        kind: HirExpressionKind::Call {
                            callee: "__salivo_globals_init".to_string(),
                            args: vec![],
                        },
                        ty: SemanticType::Void,
                        span: Span::default(),
                    }),
                );
            }
        }

        Ok(HirProgram { functions })
    }

    fn lower_function(&self, f: &ast::Function) -> Result<HirFunction, String> {
        let mut params = Vec::new();
        for param in &f.parameters {
            // Re-resolve type (it was verified during semantic analysis)
            let ty = self.resolve_type_from_ast(&param.ty);
            params.push(HirVariable {
                name: param.name.to_string(),
                ty,
                is_const: false,
            });
        }

        let return_type = if let Some(rt) = &f.return_type {
            self.resolve_type_from_ast(rt)
        } else {
            SemanticType::Void
        };

        let outer_ret = self.fn_return_ty.replace(return_type.clone());
        self.local_scopes
            .borrow_mut()
            .push(params.iter().map(|p| p.name.clone()).collect());
        let body = self.lower_block(&f.body);
        self.local_scopes.borrow_mut().pop();
        *self.fn_return_ty.borrow_mut() = outer_ret;
        let body = body?;

        let mut func = HirFunction {
            name: f.name.to_string(),
            is_async: f.is_async,
            params,
            return_type,
            body,
            span: f.span,
        };
        // Locals that provably own a collection are dropped at scope end
        crate::scope_drops::insert_scope_drops(&mut func);
        Ok(func)
    }

    fn is_local(&self, name: &str) -> bool {
        self.local_scopes
            .borrow()
            .iter()
            .any(|scope| scope.contains(name))
    }

    fn lower_block(&self, b: &ast::Block) -> Result<HirBlock, String> {
        // The enclosing statement's pending work (e.g. an `if` condition's `?`) stays outside this block
        let outer = self.pending.take();
        self.local_scopes
            .borrow_mut()
            .push(std::collections::HashSet::new());
        let mut statements = Vec::new();
        let mut result = Ok(());
        for stmt in &b.statements {
            match self.lower_statement(stmt) {
                Ok(hir_stmt) => {
                    statements.extend(self.pending.take());
                    if let Some(hir_stmt) = hir_stmt {
                        statements.push(hir_stmt);
                    }
                }
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        *self.pending.borrow_mut() = outer;
        self.local_scopes.borrow_mut().pop();
        result?;
        Ok(HirBlock {
            statements,
            span: b.span,
        })
    }

    fn lower_statement(&self, stmt: &ast::Statement) -> Result<Option<HirStatement>, String> {
        match stmt {
            ast::Statement::VariableDeclaration(v) => {
                // Let's resolve the type from the initializer if present, else from the explicit type.
                let resolved_ty = if let Some(explicit) = &v.ty {
                    self.resolve_type_from_ast(explicit)
                } else if let Some(init) = &v.initializer {
                    self.get_expr_type(init.span())
                } else {
                    SemanticType::Unknown
                };

                let initializer = if let Some(init) = &v.initializer {
                    Some(self.lower_expression(init)?)
                } else {
                    None
                };
                if !v.is_global {
                    // declared after its initializer: `let x = x + 1` still reads the outer x
                    if let Some(scope) = self.local_scopes.borrow_mut().last_mut() {
                        scope.insert(v.name.to_string());
                    }
                }

                if v.is_global {
                    Ok(Some(HirStatement::GlobalDeclaration {
                        name: v.name.to_string(),
                        ty: resolved_ty,
                        initializer,
                        span: v.span,
                    }))
                } else {
                    Ok(Some(HirStatement::VariableDeclaration {
                        variable: HirVariable {
                            name: v.name.to_string(),
                            ty: resolved_ty,
                            is_const: !v.is_let,
                        },
                        initializer,
                        span: v.span,
                    }))
                }
            }
            ast::Statement::ConstantDeclaration(c) => {
                let resolved_ty = if let Some(explicit) = &c.ty {
                    self.resolve_type_from_ast(explicit)
                } else {
                    let inferred = self.get_expr_type(c.initializer.span());
                    if inferred == SemanticType::Unknown {
                        match &c.initializer {
                            ast::Expression::Literal(ast::Literal::Integer(..)) => {
                                SemanticType::Int
                            }
                            ast::Expression::Literal(ast::Literal::Float(..)) => {
                                SemanticType::Float
                            }
                            ast::Expression::Literal(ast::Literal::Boolean(..)) => {
                                SemanticType::Bool
                            }
                            ast::Expression::Literal(ast::Literal::Character(..)) => {
                                SemanticType::Char
                            }
                            ast::Expression::Literal(ast::Literal::String(..)) => {
                                SemanticType::String
                            }
                            _ => SemanticType::Int,
                        }
                    } else {
                        inferred
                    }
                };

                Ok(Some(HirStatement::GlobalDeclaration {
                    name: c.name.to_string(),
                    ty: resolved_ty,
                    initializer: Some(self.lower_expression(&c.initializer)?),
                    span: c.span,
                }))
            }
            ast::Statement::If(i) => {
                Ok(Some(HirStatement::If {
                    condition: self.lower_expression(&i.condition)?,
                    then_branch: self.lower_block(&i.then_branch)?,
                    else_branch: if let Some(else_b) = &i.else_branch {
                        // Else branch in AST is a Statement, we need to wrap it in a HirBlock if it's an if-else chain.
                        // Or lower it directly.
                        match &**else_b {
                            ast::Statement::Block(b) => Some(self.lower_block(b)?),
                            ast::Statement::If(_) => {
                                // else if: work its condition needs runs inside the else branch
                                let outer = self.pending.take();
                                let else_stmt = self.lower_statement(else_b);
                                let mut statements = self.pending.replace(outer);
                                statements.push(else_stmt?.unwrap());
                                Some(HirBlock {
                                    statements,
                                    span: get_statement_span(else_b),
                                })
                            }
                            _ => None,
                        }
                    } else {
                        None
                    },
                    span: i.span,
                }))
            }
            ast::Statement::While(w) => {
                let before = self.pending.borrow().len();
                let condition = self.lower_expression(&w.condition)?;
                if self.pending.borrow().len() != before {
                    // Hoisting would run the condition's `?` once instead of on every iteration
                    return Err(
                        "`?` is not supported in a while condition: bind the value inside the loop"
                            .to_string(),
                    );
                }
                Ok(Some(HirStatement::While {
                    condition,
                    body: self.lower_block(&w.body)?,
                    step: None,
                    span: w.span,
                }))
            }
            ast::Statement::For(f) => {
                let mut block_stmts = Vec::new();
                if let Some(init) = &f.initializer {
                    if let Some(init_stmt) = self.lower_statement(init)? {
                        block_stmts.push(init_stmt);
                    }
                }

                let condition = if let Some(cond) = &f.condition {
                    self.lower_expression(cond)?
                } else {
                    HirExpression {
                        kind: HirExpressionKind::Literal(HirLiteral::Bool(true)),
                        ty: SemanticType::Bool,
                        span: f.span,
                    }
                };

                let body_block = self.lower_block(&f.body)?;
                let step = if let Some(inc) = &f.increment {
                    Some(self.lower_expression(inc)?)
                } else {
                    None
                };

                let while_stmt = HirStatement::While {
                    condition,
                    body: body_block,
                    step,
                    span: f.span,
                };

                block_stmts.push(while_stmt);

                Ok(Some(HirStatement::Block(HirBlock {
                    statements: block_stmts,
                    span: f.span,
                })))
            }
            ast::Statement::Return(r) => {
                let expr = if let Some(e) = &r.value {
                    Some(self.lower_expression(e)?)
                } else {
                    None
                };
                Ok(Some(HirStatement::Return(expr, r.span)))
            }
            ast::Statement::Break(span) => Ok(Some(HirStatement::Break(*span))),
            ast::Statement::Continue(span) => Ok(Some(HirStatement::Continue(*span))),
            ast::Statement::Expression(e) => {
                Ok(Some(HirStatement::Expression(self.lower_expression(e)?)))
            }
            ast::Statement::Block(b) => Ok(Some(HirStatement::Block(self.lower_block(b)?))),
            ast::Statement::Function(_)
            | ast::Statement::StructDeclaration(_)
            | ast::Statement::EnumDeclaration(_)
            | ast::Statement::TypeAliasDeclaration(_)
            | ast::Statement::TraitDeclaration(_)
            | ast::Statement::ImplDeclaration(_) => Ok(None),
        }
    }

    /// Flattens nested Format nodes and expressions into a single segment list.
    fn flatten_format(expr: HirExpression, out: &mut Vec<HirFormatSegment>) {
        match expr.kind {
            HirExpressionKind::Format { segments } => {
                for seg in segments {
                    out.push(seg);
                }
            }
            HirExpressionKind::Literal(HirLiteral::String(s)) => {
                out.push(HirFormatSegment::Literal(s));
            }
            _ => out.push(HirFormatSegment::Display {
                expr,
                custom_formatter: None,
            }),
        }
    }

    fn lower_expression(&self, expr: &ast::Expression) -> Result<HirExpression, String> {
        let ty = self.get_expr_type(expr.span());

        let kind = match expr {
            ast::Expression::Literal(l) => {
                let hir_lit = match l {
                    ast::Literal::Integer(v, _) => HirLiteral::Int(*v),
                    ast::Literal::Float(v, _) => HirLiteral::Float(*v),
                    ast::Literal::Boolean(v, _) => HirLiteral::Bool(*v),
                    ast::Literal::Character(v, _) => HirLiteral::Char(*v),
                    ast::Literal::String(v, _) => HirLiteral::String(unescape_string(v)),
                };
                HirExpressionKind::Literal(hir_lit)
            }
            ast::Expression::Identifier(i) => {
                let name = i.name.to_string();
                if (self.model.global_variables.contains_key(&name) && !self.is_local(&name))
                    || self
                        .model
                        .resolved_symbols
                        .get(&(expr.span(), name.clone()))
                        .is_some_and(|s| {
                            matches!(s, salivo_semantic::symbol_table::Symbol::Function { .. })
                        })
                {
                    HirExpressionKind::LoadGlobal(name)
                } else {
                    // Could be a variable reference
                    HirExpressionKind::VariableRef(name)
                }
            }
            ast::Expression::Binary(b) => {
                if let Some(mangled_name) = self.model.mangled_names.get(&expr.span()) {
                    if let Some(disp_fn) = mangled_name.strip_prefix("call_display_right:") {
                        let left_lowered = self.lower_expression(&b.left)?;
                        let right_arg = self.lower_expression(&b.right)?;
                        let right_disp = HirExpression {
                            kind: HirExpressionKind::Call {
                                callee: disp_fn.to_string(),
                                args: vec![right_arg],
                            },
                            ty: SemanticType::String,
                            span: b.right.span(),
                        };
                        let mut segments = Vec::new();
                        Self::flatten_format(left_lowered, &mut segments);
                        Self::flatten_format(right_disp, &mut segments);
                        return Ok(HirExpression {
                            kind: HirExpressionKind::Format { segments },
                            ty: SemanticType::String,
                            span: expr.span(),
                        });
                    }
                    if let Some(disp_fn) = mangled_name.strip_prefix("call_display_left:") {
                        let left_arg = self.lower_expression(&b.left)?;
                        let left_disp = HirExpression {
                            kind: HirExpressionKind::Call {
                                callee: disp_fn.to_string(),
                                args: vec![left_arg],
                            },
                            ty: SemanticType::String,
                            span: b.left.span(),
                        };
                        let right_lowered = self.lower_expression(&b.right)?;
                        let mut segments = Vec::new();
                        Self::flatten_format(left_disp, &mut segments);
                        Self::flatten_format(right_lowered, &mut segments);
                        return Ok(HirExpression {
                            kind: HirExpressionKind::Format { segments },
                            ty: SemanticType::String,
                            span: expr.span(),
                        });
                    }
                    let is_primitive = mangled_name.starts_with("impl_")
                        && (mangled_name.contains("_for_int_")
                            || mangled_name.contains("_for_float_")
                            || mangled_name.contains("_for_bool_")
                            || mangled_name.contains("_for_string_")
                            || mangled_name.contains("_for_char_"));
                    if !is_primitive {
                        let call = HirExpressionKind::Call {
                            callee: mangled_name.clone(),
                            args: vec![
                                self.lower_expression(&b.left)?,
                                self.lower_expression(&b.right)?,
                            ],
                        };
                        if b.operator == ast::BinaryOperator::NotEqual {
                            return Ok(HirExpression {
                                kind: HirExpressionKind::UnaryOp {
                                    op: HirUnaryOp::Not,
                                    right: Box::new(HirExpression {
                                        kind: call,
                                        ty: SemanticType::Bool,
                                        span: expr.span(),
                                    }),
                                },
                                ty: SemanticType::Bool,
                                span: expr.span(),
                            });
                        } else {
                            return Ok(HirExpression {
                                kind: call,
                                ty: ty.clone(),
                                span: expr.span(),
                            });
                        }
                    }
                }

                // If this is string + string (from format!/interpolation desugaring), emit Format
                if ty == SemanticType::String && b.operator == ast::BinaryOperator::Add {
                    let left_lowered = self.lower_expression(&b.left)?;
                    let right_lowered = self.lower_expression(&b.right)?;
                    let mut segments = Vec::new();
                    Self::flatten_format(left_lowered, &mut segments);
                    Self::flatten_format(right_lowered, &mut segments);
                    HirExpressionKind::Format { segments }
                } else {
                    let op = match b.operator {
                        ast::BinaryOperator::Add => HirBinaryOp::Add,
                        ast::BinaryOperator::Sub => HirBinaryOp::Sub,
                        ast::BinaryOperator::Mul => HirBinaryOp::Mul,
                        ast::BinaryOperator::Div => HirBinaryOp::Div,
                        ast::BinaryOperator::Mod => HirBinaryOp::Mod,
                        ast::BinaryOperator::Equal => HirBinaryOp::Equal,
                        ast::BinaryOperator::NotEqual => HirBinaryOp::NotEqual,
                        ast::BinaryOperator::Greater => HirBinaryOp::Greater,
                        ast::BinaryOperator::Less => HirBinaryOp::Less,
                        ast::BinaryOperator::GreaterEqual => HirBinaryOp::GreaterEqual,
                        ast::BinaryOperator::LessEqual => HirBinaryOp::LessEqual,
                        ast::BinaryOperator::And => HirBinaryOp::And,
                        ast::BinaryOperator::Or => HirBinaryOp::Or,
                        ast::BinaryOperator::BitOr => HirBinaryOp::BitOr,
                        ast::BinaryOperator::BitXor => HirBinaryOp::BitXor,
                        ast::BinaryOperator::BitAnd => HirBinaryOp::BitAnd,
                        ast::BinaryOperator::Shl => HirBinaryOp::Shl,
                        ast::BinaryOperator::Shr => HirBinaryOp::Shr,
                    };
                    HirExpressionKind::BinaryOp {
                        op,
                        left: Box::new(self.lower_expression(&b.left)?),
                        right: Box::new(self.lower_expression(&b.right)?),
                    }
                }
            }
            ast::Expression::Unary(u) => {
                if let Some(mangled_name) = self.model.mangled_names.get(&expr.span()) {
                    let is_primitive = mangled_name.starts_with("impl_")
                        && (mangled_name.contains("_for_int_")
                            || mangled_name.contains("_for_float_")
                            || mangled_name.contains("_for_bool_"));
                    if !is_primitive {
                        return Ok(HirExpression {
                            kind: HirExpressionKind::Call {
                                callee: mangled_name.clone(),
                                args: vec![self.lower_expression(&u.right)?],
                            },
                            ty: ty.clone(),
                            span: expr.span(),
                        });
                    }
                }

                let op = match u.operator {
                    ast::UnaryOperator::Negate => HirUnaryOp::Negate,
                    ast::UnaryOperator::Not => HirUnaryOp::Not,
                    ast::UnaryOperator::BitNot => HirUnaryOp::BitNot,
                    _ => return Err("Pre/Post increment not yet supported in HIR".to_string()),
                };
                HirExpressionKind::UnaryOp {
                    op,
                    right: Box::new(self.lower_expression(&u.right)?),
                }
            }
            ast::Expression::Format(f) => {
                let mut segments = Vec::new();
                for seg in &f.segments {
                    match seg {
                        ast::FormatSegment::Literal(s) => {
                            segments
                                .push(crate::hir::HirFormatSegment::Literal(unescape_string(s)));
                        }
                        ast::FormatSegment::Expression(e)
                        | ast::FormatSegment::DebugExpression(e) => {
                            let arg_lowered = self.lower_expression(e)?;
                            let custom_formatter = self.model.formatters.get(&e.span()).cloned();
                            if matches!(seg, ast::FormatSegment::DebugExpression(_)) {
                                segments.push(crate::hir::HirFormatSegment::Debug {
                                    expr: arg_lowered,
                                    custom_formatter,
                                });
                            } else {
                                segments.push(crate::hir::HirFormatSegment::Display {
                                    expr: arg_lowered,
                                    custom_formatter,
                                });
                            }
                        }
                    }
                }
                HirExpressionKind::Format { segments }
            }
            ast::Expression::Index(i) => {
                if let Some(mangled_name) = self.model.mangled_names.get(&expr.span()) {
                    if let ast::Expression::Range(r) = &*i.index {
                        let start_hir = if let Some(s) = &r.start {
                            self.lower_expression(s)?
                        } else {
                            HirExpression {
                                kind: HirExpressionKind::Literal(HirLiteral::Int(0)),
                                ty: SemanticType::Int,
                                span: r.span,
                            }
                        };
                        let end_hir = if let Some(e) = &r.end {
                            self.lower_expression(e)?
                        } else {
                            HirExpression {
                                kind: HirExpressionKind::Literal(HirLiteral::Int(-1)),
                                ty: SemanticType::Int,
                                span: r.span,
                            }
                        };
                        let call = HirExpressionKind::Call {
                            callee: mangled_name.clone(),
                            args: vec![self.lower_expression(&i.left)?, start_hir, end_hir],
                        };
                        return Ok(HirExpression {
                            kind: call,
                            ty: ty.clone(),
                            span: expr.span(),
                        });
                    }
                    let call = HirExpressionKind::Call {
                        callee: mangled_name.clone(),
                        args: vec![
                            self.lower_expression(&i.left)?,
                            self.lower_expression(&i.index)?,
                        ],
                    };
                    return Ok(HirExpression {
                        kind: call,
                        ty: ty.clone(),
                        span: expr.span(),
                    });
                } else {
                    return Err("Index expression must map to a trait method call".to_string());
                }
            }
            ast::Expression::Range(r) => {
                let mut fields = std::collections::HashMap::new();
                if let Some(start) = &r.start {
                    fields.insert("start".to_string(), self.lower_expression(start)?);
                } else {
                    fields.insert(
                        "start".to_string(),
                        HirExpression {
                            kind: HirExpressionKind::Literal(HirLiteral::Int(0)),
                            ty: SemanticType::Int,
                            span: r.span,
                        },
                    );
                }
                if let Some(end) = &r.end {
                    fields.insert("end".to_string(), self.lower_expression(end)?);
                } else {
                    fields.insert(
                        "end".to_string(),
                        HirExpression {
                            kind: HirExpressionKind::Literal(HirLiteral::Int(-1)),
                            ty: SemanticType::Int,
                            span: r.span,
                        },
                    );
                }
                fields.insert(
                    "inclusive".to_string(),
                    HirExpression {
                        kind: HirExpressionKind::Literal(HirLiteral::Bool(r.inclusive)),
                        ty: SemanticType::Bool,
                        span: r.span,
                    },
                );
                HirExpressionKind::StructConstruction {
                    target_type: ty.clone(),
                    fields,
                }
            }
            ast::Expression::FunctionCall(c) => {
                // Compile-time layout intrinsics folding
                let intrinsic_name = match &*c.callee {
                    ast::Expression::Identifier(id)
                        if id.name == "size_of"
                            || id.name == "align_of"
                            || id.name == "stride_of"
                            || id.name == "sizeof"
                            || id.name == "alignof"
                            || id.name == "strideof" =>
                    {
                        Some(id.name)
                    }
                    ast::Expression::MemberAccess(m)
                        if m.member == "size_of"
                            || m.member == "align_of"
                            || m.member == "stride_of"
                            || m.member == "sizeof"
                            || m.member == "alignof"
                            || m.member == "strideof" =>
                    {
                        Some(m.member)
                    }
                    _ => None,
                };
                if let Some(name) = intrinsic_name {
                    if !c.type_arguments.is_empty() {
                        let target_ty = self.resolve_type_from_ast(&c.type_arguments[0]);
                        let val = match name {
                            "size_of" | "sizeof" => self.compute_type_size(&target_ty) as i64,
                            "align_of" | "alignof" => self.compute_type_align(&target_ty) as i64,
                            "stride_of" | "strideof" => self.compute_type_stride(&target_ty) as i64,
                            _ => 8,
                        };
                        return Ok(HirExpression {
                            kind: HirExpressionKind::Literal(HirLiteral::Int(val)),
                            ty: SemanticType::Int,
                            span: c.span,
                        });
                    }
                }

                let mut is_method = false;
                let mut method_object = None;

                let callee_name = if !c.type_arguments.is_empty() {
                    let mut type_args = Vec::new();
                    for arg in &c.type_arguments {
                        type_args.push(self.resolve_type_from_ast(arg));
                    }
                    match &*c.callee {
                        ast::Expression::Identifier(id) => {
                            let candidate_mangled = mangle_generic_name(id.name, &type_args);
                            if let Some(inst) = self.model.instantiations.iter().find(|i| {
                                i.mangled_name == candidate_mangled
                                    || i.mangled_name.ends_with(&format!(".{}", candidate_mangled))
                            }) {
                                inst.mangled_name.clone()
                            } else if candidate_mangled.starts_with("salivo_mem_")
                                || candidate_mangled.starts_with("rtmem")
                                || candidate_mangled.contains("readval")
                                || candidate_mangled.contains("writeval")
                            {
                                candidate_mangled
                            } else if let Some(mangled) = self.model.mangled_names.get(&c.span) {
                                mangled.clone()
                            } else {
                                candidate_mangled
                            }
                        }
                        ast::Expression::MemberAccess(m) => {
                            let full_name =
                                if let Some(path) = resolve_callee_module_path(&m.object) {
                                    format!("{}.{}", path, m.member)
                                } else {
                                    m.member.to_string()
                                };
                            let candidate_mangled = mangle_generic_name(m.member, &type_args);
                            let candidate_full_mangled =
                                mangle_generic_name(&full_name, &type_args);
                            if let Some(inst) = self.model.instantiations.iter().find(|i| {
                                i.mangled_name == candidate_mangled
                                    || i.mangled_name == candidate_full_mangled
                                    || i.mangled_name.ends_with(&format!(".{}", candidate_mangled))
                                    || i.mangled_name
                                        .ends_with(&format!(".{}", candidate_full_mangled))
                            }) {
                                inst.mangled_name.clone()
                            } else if candidate_mangled.starts_with("salivo_mem_")
                                || candidate_mangled.starts_with("rtmem")
                                || candidate_mangled.contains("readval")
                                || candidate_mangled.contains("writeval")
                            {
                                candidate_mangled
                            } else if let Some(mangled) = self.model.mangled_names.get(&c.span) {
                                mangled.clone()
                            } else {
                                candidate_full_mangled
                            }
                        }
                        _ => return Err("Dynamic generic calls not supported".to_string()),
                    }
                } else if let Some(mangled) = self.model.mangled_names.get(&c.span) {
                    if let ast::Expression::MemberAccess(m) = &*c.callee {
                        let is_mod = matches!(
                            self.model
                                .expr_types
                                .get(&(m.object.span(), self.current_context.clone())),
                            Some(SemanticType::Module(_))
                        );
                        let is_type_name = matches!(&*m.object, ast::Expression::Identifier(id) if id.name == "Vec" || id.name == "Slice");
                        if !is_mod && !is_type_name {
                            is_method = true;
                            method_object = Some(m.object.clone());
                        }
                    }
                    mangled.clone()
                } else if let ast::Expression::Identifier(id) = &*c.callee {
                    id.name.to_string()
                } else if let ast::Expression::MemberAccess(m) = &*c.callee {
                    if let Some(path) = resolve_callee_module_path(&m.object) {
                        format!("{}.{}", path, m.member)
                    } else {
                        m.member.to_string()
                    }
                } else {
                    return Err("Dynamic function calls not yet supported".to_string());
                };

                let mut args = std::vec::Vec::new();
                if is_method {
                    if let Some(obj) = method_object {
                        args.push(self.lower_expression(&obj)?);
                    }
                }
                for arg in &c.arguments {
                    args.push(self.lower_expression(arg)?);
                }

                HirExpressionKind::Call {
                    callee: callee_name,
                    args,
                }
            }
            ast::Expression::Assignment(a) => {
                let value_hir = self.lower_expression(&a.value)?;

                let final_value = match a.operator {
                    ast::AssignmentOperator::Assign => value_hir,
                    _ => {
                        let op = match a.operator {
                            ast::AssignmentOperator::AddAssign => HirBinaryOp::Add,
                            ast::AssignmentOperator::SubAssign => HirBinaryOp::Sub,
                            ast::AssignmentOperator::MulAssign => HirBinaryOp::Mul,
                            ast::AssignmentOperator::DivAssign => HirBinaryOp::Div,
                            ast::AssignmentOperator::ModAssign => HirBinaryOp::Mod,
                            ast::AssignmentOperator::ShlAssign => HirBinaryOp::Shl,
                            ast::AssignmentOperator::ShrAssign => HirBinaryOp::Shr,
                            ast::AssignmentOperator::AndAssign => HirBinaryOp::BitAnd,
                            ast::AssignmentOperator::OrAssign => HirBinaryOp::BitOr,
                            ast::AssignmentOperator::XorAssign => HirBinaryOp::BitXor,
                            _ => unreachable!(),
                        };

                        HirExpression {
                            kind: HirExpressionKind::BinaryOp {
                                op,
                                left: Box::new(self.lower_expression(&a.target)?),
                                right: Box::new(value_hir),
                            },
                            ty: ty.clone(),
                            span: a.span,
                        }
                    }
                };

                match &*a.target {
                    ast::Expression::Identifier(id) => {
                        let name = id.name.to_string();
                        if self.model.global_variables.contains_key(&name) && !self.is_local(&name)
                        {
                            HirExpressionKind::StoreGlobal {
                                name,
                                value: Box::new(final_value),
                            }
                        } else {
                            HirExpressionKind::Assignment {
                                target: name,
                                value: Box::new(final_value),
                            }
                        }
                    }
                    ast::Expression::Index(idx) => {
                        if let Some(mangled_name) = self.model.mangled_names.get(&a.span) {
                            let call = HirExpressionKind::Call {
                                callee: mangled_name.clone(),
                                args: vec![
                                    self.lower_expression(&idx.left)?,
                                    self.lower_expression(&idx.index)?,
                                    final_value,
                                ],
                            };
                            return Ok(HirExpression {
                                kind: call,
                                ty: SemanticType::Void,
                                span: a.span,
                            });
                        } else {
                            return Err(
                                "Index assignment must map to a setter function".to_string()
                            );
                        }
                    }
                    ast::Expression::MemberAccess(m) => {
                        // Gather path
                        let mut path = Vec::new();
                        path.push(m.member.to_string());

                        let mut current_obj = &*m.object;
                        while let ast::Expression::MemberAccess(inner_m) = current_obj {
                            path.push(inner_m.member.to_string());
                            current_obj = &*inner_m.object;
                        }

                        path.reverse();

                        HirExpressionKind::MemberAssignment {
                            object: Box::new(self.lower_expression(current_obj)?),
                            path,
                            value: Box::new(final_value),
                        }
                    }
                    _ => return Err("Complex assignment targets not yet supported".to_string()),
                }
            }
            ast::Expression::MemberAccess(m) => HirExpressionKind::MemberAccess {
                object: Box::new(self.lower_expression(&m.object)?),
                member: m.member.to_string(),
            },
            ast::Expression::StructConstruction(c) => {
                let mut fields = std::collections::HashMap::new();
                for field in &c.fields {
                    fields.insert(field.name.to_string(), self.lower_expression(&field.value)?);
                }
                HirExpressionKind::StructConstruction {
                    target_type: ty.clone(),
                    fields,
                }
            }
            ast::Expression::EnumConstruction(c) => {
                let payload = match &c.payload {
                    Some(ast::VariantConstructionPayload::Tuple(args)) => {
                        let mut hir_args = Vec::new();
                        for arg in args {
                            hir_args.push(self.lower_expression(arg)?);
                        }
                        Some(crate::hir::HirVariantPayload::Tuple(hir_args))
                    }
                    Some(ast::VariantConstructionPayload::Struct(fields)) => {
                        let mut hir_fields = std::collections::HashMap::new();
                        for field in fields {
                            hir_fields.insert(
                                field.name.to_string(),
                                self.lower_expression(&field.value)?,
                            );
                        }
                        Some(crate::hir::HirVariantPayload::Struct(hir_fields))
                    }
                    None => None,
                };
                HirExpressionKind::EnumConstruction {
                    target_type: ty.clone(),
                    variant_name: c.variant_name.to_string(),
                    payload,
                }
            }
            ast::Expression::Match(m) => self.lower_match_expression(m)?,
            ast::Expression::Block(b) => HirExpressionKind::Block(self.lower_block(&b.block)?),
            ast::Expression::Await(a) => HirExpressionKind::Await {
                target: Box::new(self.lower_expression(&a.target)?),
            },
            ast::Expression::Try(t) => {
                // `expr?` on the struct-based Option/Result of salivo.std.core:
                //   let tmp = expr;
                //   if (!tmp.is_ok) { let unset: T; return Result { value: unset, error: tmp.error, is_ok: false }; }
                // and the expression itself is tmp.value (Option: is_some, and the return carries no error)
                let inner = self.lower_expression(&t.expr)?;
                let is_option = match &inner.ty {
                    SemanticType::GenericInstance { base_name, .. } => {
                        base_name.ends_with("Option")
                    }
                    SemanticType::Struct(name) => {
                        name.ends_with("Option") || name.starts_with("Option")
                    }
                    _ => false,
                };
                let ret_ty = self.fn_return_ty.borrow().clone();
                let ret_value_ty = match &ret_ty {
                    SemanticType::GenericInstance { type_args, .. } if !type_args.is_empty() => {
                        type_args[0].clone()
                    }
                    _ => SemanticType::Unknown,
                };
                let n = self.try_counter.get();
                self.try_counter.set(n + 1);
                let tmp = format!("__try_{}", n);
                let unset = format!("__try_unset_{}", n);
                let tmp_ty = inner.ty.clone();
                let tmp_ref = || HirExpression {
                    kind: HirExpressionKind::VariableRef(tmp.clone()),
                    ty: tmp_ty.clone(),
                    span: t.span,
                };
                let member = |name: &str, mty: SemanticType| HirExpression {
                    kind: HirExpressionKind::MemberAccess {
                        object: Box::new(tmp_ref()),
                        member: name.to_string(),
                    },
                    ty: mty,
                    span: t.span,
                };
                let flag = if is_option { "is_some" } else { "is_ok" };
                let mut fields = std::collections::HashMap::new();
                fields.insert(
                    "value".to_string(),
                    HirExpression {
                        kind: HirExpressionKind::VariableRef(unset.clone()),
                        ty: ret_value_ty.clone(),
                        span: t.span,
                    },
                );
                fields.insert(
                    flag.to_string(),
                    HirExpression {
                        kind: HirExpressionKind::Literal(HirLiteral::Bool(false)),
                        ty: SemanticType::Bool,
                        span: t.span,
                    },
                );
                if !is_option {
                    let err_ty = match &inner.ty {
                        SemanticType::GenericInstance { type_args, .. } if type_args.len() > 1 => {
                            type_args[1].clone()
                        }
                        _ => SemanticType::Unknown,
                    };
                    fields.insert("error".to_string(), member("error", err_ty));
                }
                let early_return = HirBlock {
                    statements: vec![
                        HirStatement::VariableDeclaration {
                            variable: HirVariable {
                                name: unset.clone(),
                                ty: ret_value_ty,
                                is_const: false,
                            },
                            initializer: None,
                            span: t.span,
                        },
                        HirStatement::Return(
                            Some(HirExpression {
                                kind: HirExpressionKind::StructConstruction {
                                    target_type: ret_ty.clone(),
                                    fields,
                                },
                                ty: ret_ty,
                                span: t.span,
                            }),
                            t.span,
                        ),
                    ],
                    span: t.span,
                };
                let mut pending = self.pending.borrow_mut();
                pending.push(HirStatement::VariableDeclaration {
                    variable: HirVariable {
                        name: tmp.clone(),
                        ty: tmp_ty.clone(),
                        is_const: true,
                    },
                    initializer: Some(inner),
                    span: t.span,
                });
                pending.push(HirStatement::If {
                    condition: HirExpression {
                        kind: HirExpressionKind::UnaryOp {
                            op: HirUnaryOp::Not,
                            right: Box::new(member(flag, SemanticType::Bool)),
                        },
                        ty: SemanticType::Bool,
                        span: t.span,
                    },
                    then_branch: early_return,
                    else_branch: None,
                    span: t.span,
                });
                drop(pending);
                HirExpressionKind::MemberAccess {
                    object: Box::new(tmp_ref()),
                    member: "value".to_string(),
                }
            }
        };

        Ok(HirExpression {
            kind,
            ty,
            span: expr.span(),
        })
    }

    fn get_expr_type(&self, span: Span) -> SemanticType {
        self.model
            .expr_types
            .get(&(span, self.current_context.clone()))
            .cloned()
            .unwrap_or(SemanticType::Unknown)
    }

    fn resolve_type_from_ast(&self, ast_ty: &ast::Type) -> SemanticType {
        if let Some(concrete_ty) = self.type_env.get(ast_ty.name) {
            return concrete_ty.clone();
        }

        if self.type_env.is_empty() {
            if let Some(ty) = self.model.type_annotations.get(&ast_ty.span) {
                return ty.clone();
            }
        }

        if !ast_ty.type_arguments.is_empty() {
            let mut type_args = Vec::new();
            for arg in &ast_ty.type_arguments {
                type_args.push(self.resolve_type_from_ast(arg));
            }

            let is_std_context = self.current_context.starts_with("std_")
                || self.current_context.starts_with("salivo.std.");
            let base_name = if is_std_context {
                match ast_ty.name {
                    "Option" => {
                        if self.model.types.contains_key("salivo.std.core.Option") {
                            "salivo.std.core.Option".to_string()
                        } else {
                            "std_core.Option".to_string()
                        }
                    }
                    "Result" => {
                        if self.model.types.contains_key("salivo.std.core.Result") {
                            "salivo.std.core.Result".to_string()
                        } else {
                            "std_core.Result".to_string()
                        }
                    }
                    "String" => {
                        if self.model.types.contains_key("salivo.std.string.String") {
                            "salivo.std.string.String".to_string()
                        } else {
                            "stdstring.String".to_string()
                        }
                    }
                    _ => {
                        let salivo_std_prefixed = format!("salivo.std.core.{}", ast_ty.name);
                        let std_prefixed = format!("std_core.{}", ast_ty.name);
                        if self.model.types.contains_key(&salivo_std_prefixed) {
                            salivo_std_prefixed
                        } else if self.model.types.contains_key(&std_prefixed) {
                            std_prefixed
                        } else if let Some(
                            salivo_semantic::symbol_table::Symbol::Struct { name, .. }
                            | salivo_semantic::symbol_table::Symbol::Enum { name, .. },
                        ) = self.model.types.get(ast_ty.name)
                        {
                            name.clone()
                        } else {
                            ast_ty.name.to_string()
                        }
                    }
                }
            } else if let Some(
                salivo_semantic::symbol_table::Symbol::Struct { name, .. }
                | salivo_semantic::symbol_table::Symbol::Enum { name, .. },
            ) = self.model.types.get(ast_ty.name)
            {
                name.clone()
            } else {
                ast_ty.name.to_string()
            };

            return SemanticType::GenericInstance {
                base_name,
                type_args,
            };
        }

        SemanticType::from_str(ast_ty.name).unwrap_or_else(|| {
            if let Some(symbol) = self.model.types.get(ast_ty.name) {
                symbol.get_type()
            } else {
                SemanticType::Struct(ast_ty.name.to_string())
            }
        })
    }

    fn compute_type_size(&self, ty: &SemanticType) -> usize {
        match ty {
            SemanticType::Byte | SemanticType::Char | SemanticType::Bool => 1,
            SemanticType::Short => 2,
            SemanticType::Int | SemanticType::Long | SemanticType::Float | SemanticType::Double => {
                8
            }
            SemanticType::String => 24,
            SemanticType::Reference { target, .. } => {
                if **target == SemanticType::String {
                    16
                } else {
                    8
                }
            }
            SemanticType::Struct(name) => {
                let symbol_opt = self.model.types.get(name).or_else(|| {
                    self.model.types.iter().find_map(|(k, v)| {
                        if k.ends_with(&format!(".{}", name)) {
                            Some(v)
                        } else {
                            None
                        }
                    })
                });
                if let Some(salivo_semantic::symbol_table::Symbol::Struct { fields, .. }) =
                    symbol_opt
                {
                    let mut size = 0;
                    let mut max_align = 1;
                    let ordered_fields: Vec<_> = fields.iter().collect();
                    for (_, fty) in ordered_fields {
                        let s = self.compute_type_size(fty);
                        let a = self.compute_type_align(fty);
                        if a > max_align {
                            max_align = a;
                        }
                        size = (size + a - 1) & !(a - 1);
                        size += s;
                    }
                    if max_align <= 1 {
                        size.max(1)
                    } else {
                        ((size + max_align - 1) & !(max_align - 1)).max(max_align)
                    }
                } else {
                    8
                }
            }
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } => {
                if base_name == "Vec"
                    || base_name == "std_collections.Vec"
                    || base_name == "salivo.std.collections.Vec"
                {
                    24
                } else if base_name == "Slice"
                    || base_name == "std_mem.Slice"
                    || base_name == "salivo.std.mem.Slice"
                {
                    16
                } else if is_shell_result_base(base_name) {
                    // Frozen Stage 3 ABI (STAGE_3_MANIFEST): an Option/Result occupies 24 bytes, align 8,
                    // or its natural by-value size when a large payload needs more (both compilers agree)
                    self.shell_result_natural_size(base_name, type_args).max(24)
                } else {
                    let symbol_opt = self.model.types.get(base_name).or_else(|| {
                        self.model.types.iter().find_map(|(k, v)| {
                            if k.ends_with(&format!(".{}", base_name)) {
                                Some(v)
                            } else {
                                None
                            }
                        })
                    });
                    if let Some(salivo_semantic::symbol_table::Symbol::Struct {
                        type_parameters,
                        fields,
                        ..
                    }) = symbol_opt
                    {
                        let mut env = std::collections::HashMap::new();
                        for (i, tp) in type_parameters.iter().enumerate() {
                            if i < type_args.len() {
                                env.insert(tp.name.clone(), type_args[i].clone());
                            }
                        }
                        let mut size = 0;
                        let mut max_align = 1;
                        let ordered_fields: Vec<_> = fields.iter().collect();
                        for (_, fty) in ordered_fields {
                            let subbed = fty.substitute(&env);
                            let s = self.compute_type_size(&subbed);
                            let a = self.compute_type_align(&subbed);
                            if a > max_align {
                                max_align = a;
                            }
                            size = (size + a - 1) & !(a - 1);
                            size += s;
                        }
                        if max_align <= 1 {
                            size.max(1)
                        } else {
                            ((size + max_align - 1) & !(max_align - 1)).max(max_align)
                        }
                    } else {
                        let mut size = 0;
                        let mut max_align = 1;
                        for t in type_args {
                            let s = self.compute_type_size(t);
                            let a = self.compute_type_align(t);
                            if a > max_align {
                                max_align = a;
                            }
                            size = (size + a - 1) & !(a - 1);
                            size += s;
                        }
                        if max_align <= 1 {
                            size.max(1)
                        } else {
                            ((size + max_align - 1) & !(max_align - 1)).max(max_align)
                        }
                    }
                }
            }
            _ => ty.size_in_bytes(),
        }
    }

    fn compute_type_align(&self, ty: &SemanticType) -> usize {
        match ty {
            SemanticType::Byte | SemanticType::Char | SemanticType::Bool => 1,
            SemanticType::Short => 2,
            SemanticType::Int | SemanticType::Long | SemanticType::Float | SemanticType::Double => {
                8
            }
            SemanticType::String | SemanticType::Reference { .. } => 8,
            SemanticType::Struct(name) => {
                let symbol_opt = self.model.types.get(name).or_else(|| {
                    self.model.types.iter().find_map(|(k, v)| {
                        if k.ends_with(&format!(".{}", name)) {
                            Some(v)
                        } else {
                            None
                        }
                    })
                });
                if let Some(salivo_semantic::symbol_table::Symbol::Struct { fields, .. }) =
                    symbol_opt
                {
                    let mut max_align = 1;
                    for (_, fty) in fields {
                        let a = self.compute_type_align(fty);
                        if a > max_align {
                            max_align = a;
                        }
                    }
                    max_align
                } else {
                    8
                }
            }
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } => {
                if base_name == "Vec"
                    || base_name == "std_collections.Vec"
                    || base_name == "salivo.std.collections.Vec"
                    || base_name == "Slice"
                    || base_name == "std_mem.Slice"
                    || base_name == "salivo.std.mem.Slice"
                {
                    8
                } else if is_shell_result_base(base_name) {
                    type_args
                        .iter()
                        .map(|t| self.compute_type_align(t))
                        .max()
                        .unwrap_or(8)
                        .max(8)
                } else {
                    let symbol_opt = self.model.types.get(base_name).or_else(|| {
                        self.model.types.iter().find_map(|(k, v)| {
                            if k.ends_with(&format!(".{}", base_name)) {
                                Some(v)
                            } else {
                                None
                            }
                        })
                    });
                    if let Some(salivo_semantic::symbol_table::Symbol::Struct {
                        type_parameters,
                        fields,
                        ..
                    }) = symbol_opt
                    {
                        let mut env = std::collections::HashMap::new();
                        for (i, tp) in type_parameters.iter().enumerate() {
                            if i < type_args.len() {
                                env.insert(tp.name.clone(), type_args[i].clone());
                            }
                        }
                        let mut max_align = 1;
                        for (_, fty) in fields {
                            let subbed = fty.substitute(&env);
                            let a = self.compute_type_align(&subbed);
                            if a > max_align {
                                max_align = a;
                            }
                        }
                        max_align
                    } else {
                        type_args
                            .iter()
                            .map(|t| self.compute_type_align(t))
                            .max()
                            .unwrap_or(8)
                    }
                }
            }
            _ => ty.alignment_in_bytes(),
        }
    }

    /// Natural by-value size of Option<T> (`8 + stride(T)`) or Result<T, E> ({ T value; E error; bool is_ok })
    fn shell_result_natural_size(&self, base_name: &str, type_args: &[SemanticType]) -> usize {
        if base_name.ends_with("Option") {
            return 8 + type_args
                .first()
                .map(|t| self.compute_type_stride(t))
                .unwrap_or(8);
        }
        let mut size = 0usize;
        let mut max_align = 1usize;
        for t in type_args.iter().chain(std::iter::once(&SemanticType::Bool)) {
            let s = self.compute_type_size(t);
            let a = self.compute_type_align(t).max(1);
            max_align = max_align.max(a);
            size = (size + a - 1) & !(a - 1);
            size += s;
        }
        (size + max_align - 1) & !(max_align - 1)
    }

    fn compute_type_stride(&self, ty: &SemanticType) -> usize {
        let size = self.compute_type_size(ty);
        let align = self.compute_type_align(ty);
        if align <= 1 {
            size
        } else {
            (size + align - 1) & !(align - 1)
        }
    }

    fn lower_match_expression(
        &self,
        m: &ast::MatchExpression,
    ) -> Result<HirExpressionKind, String> {
        let target = Box::new(self.lower_expression(&m.target)?);

        let mut arms = Vec::new();
        for arm in &m.arms {
            let pattern = self.lower_pattern(&arm.pattern)?;
            let guard = match &arm.guard {
                Some(g) => Some(self.lower_expression(g)?),
                None => None,
            };
            let expression = self.lower_expression(&arm.expression)?;
            arms.push(HirMatchArm {
                pattern,
                guard,
                expression,
            });
        }

        Ok(HirExpressionKind::Match { target, arms })
    }

    fn lower_pattern(&self, pattern: &ast::Pattern) -> Result<HirPattern, String> {
        match pattern {
            ast::Pattern::Wildcard(_) => Ok(HirPattern::Wildcard),
            ast::Pattern::Identifier(id) => {
                let ty = if let Some(sym) = self.model.resolved_symbols.get(&(
                    id.span,
                    self.model
                        .mangled_names
                        .get(&id.span)
                        .cloned()
                        .unwrap_or_default(),
                )) {
                    sym.get_type()
                } else if let Some(sym) = self
                    .model
                    .resolved_symbols
                    .iter()
                    .find(|(k, _)| k.0 == id.span)
                    .map(|(_, v)| v)
                {
                    sym.get_type() // Fallback without precise context
                } else {
                    salivo_semantic::types::SemanticType::Unknown
                };
                Ok(HirPattern::Variable(id.name.to_string(), ty))
            }
            ast::Pattern::Literal(l) => {
                let hir_lit = match l {
                    ast::Literal::Integer(i, _) => HirLiteral::Int(*i),
                    ast::Literal::Float(f, _) => HirLiteral::Float(*f),
                    ast::Literal::Boolean(b, _) => HirLiteral::Bool(*b),
                    ast::Literal::Character(c, _) => HirLiteral::Char(*c),
                    ast::Literal::String(s, _) => HirLiteral::String(unescape_string(s)),
                };
                Ok(HirPattern::Literal(hir_lit))
            }
            ast::Pattern::Tuple(t) => {
                let mut elements = Vec::new();
                for e in &t.elements {
                    elements.push(self.lower_pattern(e)?);
                }
                Ok(HirPattern::Tuple(elements))
            }
            ast::Pattern::Struct(s) => {
                let mut fields = std::collections::HashMap::new();
                for f in &s.fields {
                    let field_pat = match &f.pattern {
                        Some(p) => Some(self.lower_pattern(p)?),
                        None => {
                            let ty = if let Some(sym) = self
                                .model
                                .resolved_symbols
                                .iter()
                                .find(|(k, _)| k.0 == f.span)
                                .map(|(_, v)| v)
                            {
                                sym.get_type()
                            } else {
                                salivo_semantic::types::SemanticType::Unknown
                            };
                            Some(HirPattern::Variable(f.field_name.to_string(), ty))
                        } // shorthand
                    };
                    fields.insert(f.field_name.to_string(), field_pat);
                }
                Ok(HirPattern::Struct {
                    struct_name: s.struct_name.to_string(),
                    fields,
                })
            }
            ast::Pattern::Enum(e) => {
                let payload = match &e.payload {
                    Some(p) => Some(Box::new(self.lower_pattern(p)?)),
                    None => None,
                };

                let mut payload_ty = salivo_semantic::types::SemanticType::Unknown;

                let fq_name = self
                    .model
                    .mangled_names
                    .get(&e.span)
                    .cloned()
                    .or_else(|| e.enum_name.map(|n| n.to_string()));

                if let Some(enum_name) = fq_name {
                    if let Some(salivo_semantic::symbol_table::Symbol::Enum { variants, .. }) =
                        self.model.types.get(&enum_name[..])
                    {
                        if let Some(variant_kind) = variants.get(e.variant_name) {
                            if let salivo_semantic::symbol_table::EnumVariantKind::Tuple(types) =
                                variant_kind
                            {
                                if types.len() == 1 {
                                    payload_ty = types[0].clone();
                                } else if types.len() > 1 {
                                    payload_ty =
                                        salivo_semantic::types::SemanticType::Tuple(types.clone());
                                }
                            } else if let salivo_semantic::symbol_table::EnumVariantKind::Struct(
                                fields,
                            ) = variant_kind
                            {
                                let mut anon_fields = Vec::new();
                                let mut sorted_fields: Vec<_> = fields.iter().collect();
                                sorted_fields.sort_by_key(|(k, _)| *k);
                                for (k, ty) in sorted_fields {
                                    anon_fields.push((k.clone(), ty.clone()));
                                }
                                payload_ty = salivo_semantic::types::SemanticType::AnonymousStruct(
                                    anon_fields,
                                );
                            }
                        }
                    }
                }

                if payload_ty == salivo_semantic::types::SemanticType::Unknown {
                    if let Some(payload_sym) = self
                        .model
                        .resolved_symbols
                        .get(&(e.span, self.current_context.clone()))
                    {
                        payload_ty = payload_sym.get_type();
                    }
                }

                if payload_ty == salivo_semantic::types::SemanticType::Unknown {
                    if let Some(p) = &payload {
                        if let HirPattern::Variable(_, ty) = &**p {
                            payload_ty = ty.clone();
                        }
                    }
                }

                Ok(HirPattern::Enum {
                    enum_name: e.enum_name.map(|n| n.to_string()),
                    variant_name: e.variant_name.to_string(),
                    payload,
                    payload_ty,
                })
            }
            ast::Pattern::Or(pats, _) => {
                let mut hir_pats = Vec::new();
                for p in pats {
                    hir_pats.push(self.lower_pattern(p)?);
                }
                Ok(HirPattern::Or(hir_pats))
            }
            ast::Pattern::Range(r) => {
                let start = match &*r.start {
                    ast::Pattern::Literal(ast::Literal::Integer(i, _)) => HirLiteral::Int(*i),
                    ast::Pattern::Literal(ast::Literal::Character(c, _)) => HirLiteral::Char(*c),
                    _ => {
                        return Err("Range bounds must be integer or character literals".to_string())
                    }
                };
                let end = match &*r.end {
                    ast::Pattern::Literal(ast::Literal::Integer(i, _)) => HirLiteral::Int(*i),
                    ast::Pattern::Literal(ast::Literal::Character(c, _)) => HirLiteral::Char(*c),
                    _ => {
                        return Err("Range bounds must be integer or character literals".to_string())
                    }
                };
                Ok(HirPattern::Range {
                    start,
                    end,
                    inclusive: r.inclusive,
                })
            }
        }
    }
}

fn get_statement_span(stmt: &ast::Statement) -> Span {
    match stmt {
        ast::Statement::Function(f) => f.span,
        ast::Statement::VariableDeclaration(v) => v.span,
        ast::Statement::ConstantDeclaration(c) => c.span,
        ast::Statement::StructDeclaration(s) => s.span,
        ast::Statement::EnumDeclaration(e) => e.span,
        ast::Statement::TypeAliasDeclaration(t) => t.span,
        ast::Statement::TraitDeclaration(t) => t.span,
        ast::Statement::ImplDeclaration(i) => i.span,
        ast::Statement::If(i) => i.span,
        ast::Statement::While(w) => w.span,
        ast::Statement::For(f) => f.span,
        ast::Statement::Return(r) => r.span,
        ast::Statement::Break(s) => *s,
        ast::Statement::Continue(s) => *s,
        ast::Statement::Expression(e) => e.span(),
        ast::Statement::Block(b) => b.span,
    }
}

pub(crate) fn unescape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                match next {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '\'' => out.push('\''),
                    '0' => out.push('\0'),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            } else {
                out.push('\\');
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn resolve_callee_module_path(expr: &ast::Expression) -> Option<String> {
    match expr {
        ast::Expression::Identifier(id) => Some(id.name.to_string()),
        ast::Expression::MemberAccess(m) => {
            let parent = resolve_callee_module_path(&m.object)?;
            Some(format!("{}.{}", parent, m.member))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use salivo_frontend::lexer::core::Lexer;
    use salivo_frontend::parser::Parser;
    use salivo_semantic::analyzer::SemanticAnalyzer;

    fn lower_code(source: &str) -> HirProgram {
        let lexer = Lexer::new(source);
        let tokens = lexer.lex().unwrap();
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("Failed to parse AST");

        let analyzer = SemanticAnalyzer::new();
        let semantic_model = analyzer
            .analyze(&program)
            .expect("Semantic analysis failed");

        let lowering = HirLowering::new(&semantic_model);
        lowering.lower(&program).expect("HIR lowering failed")
    }

    #[test]
    fn test_lower_function_and_variable() {
        let hir = lower_code(
            r#"
            func main() {
                int age = 20;
            }
        "#,
        );
        assert_eq!(hir.functions.len(), 1);
        let f = &hir.functions[0];
        assert_eq!(f.name, "main");

        // Block should have 1 statement
        assert_eq!(f.body.statements.len(), 1);

        match &f.body.statements[0] {
            HirStatement::VariableDeclaration {
                variable,
                initializer,
                ..
            } => {
                assert_eq!(variable.name, "age");
                assert_eq!(variable.ty, SemanticType::Int);

                let init = initializer.as_ref().unwrap();
                match &init.kind {
                    HirExpressionKind::Literal(HirLiteral::Int(v)) => assert_eq!(*v, 20),
                    _ => panic!("Expected Int Literal"),
                }
            }
            _ => panic!("Expected VariableDeclaration"),
        }
    }

    #[test]
    fn test_lower_for_loop_to_while() {
        let hir = lower_code(
            r#"
            func run() {
                for(int i = 0; i < 10; i = i + 1) {
                    outln("loop");
                }
            }
        "#,
        );

        assert_eq!(hir.functions.len(), 1);
        let f = &hir.functions[0];

        // Block should have 1 statement: the Block containing the lowered for loop
        assert_eq!(f.body.statements.len(), 1);

        match &f.body.statements[0] {
            HirStatement::Block(b) => {
                // Inside should be 2 statements: init (VariableDecl) and While loop
                assert_eq!(b.statements.len(), 2);

                match &b.statements[0] {
                    HirStatement::VariableDeclaration { variable, .. } => {
                        assert_eq!(variable.name, "i");
                    }
                    _ => panic!("Expected VariableDeclaration for loop init"),
                }

                match &b.statements[1] {
                    HirStatement::While {
                        condition: _,
                        body: while_body,
                        step: while_step,
                        ..
                    } => {
                        assert_eq!(while_body.statements.len(), 1);
                        assert!(while_step.is_some());
                    }
                    _ => panic!("Expected While loop"),
                }
            }
            _ => panic!("Expected Block statement for lowered for loop"),
        }
    }
}

/// Option and Result, however qualified: the frozen Stage 3 ABI lays both out as 24 bytes, align 8
fn is_shell_result_base(base_name: &str) -> bool {
    matches!(
        base_name,
        "Option"
            | "std_core.Option"
            | "salivo.std.core.Option"
            | "Result"
            | "std_core.Result"
            | "salivo.std.core.Result"
    )
}
