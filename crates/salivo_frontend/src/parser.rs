// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::ast::*;
use crate::lexer::token::{Token, TokenKind};
use salivo_common::error::{ParseError, ParseErrorKind};
use salivo_common::span::Span;

const MAX_RECURSION_DEPTH: usize = 256;

/// The Salivo Parser.
/// It uses recursive descent and Pratt parsing for expressions.
pub struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    current: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    pub fn new(tokens: Vec<Token<'a>>) -> Self {
        Self {
            tokens,
            current: 0,
            depth: 0,
        }
    }

    fn parse_with_depth<T, F>(&mut self, f: F) -> Result<T, ParseError>
    where
        F: FnOnce(&mut Self) -> Result<T, ParseError>,
    {
        if self.depth >= MAX_RECURSION_DEPTH {
            return Err(ParseError::new(
                ParseErrorKind::UnexpectedToken {
                    expected: "valid construct".to_string(),
                    found: "maximum recursion depth (256) exceeded".to_string(),
                },
                self.peek().span,
            ));
        }
        self.depth += 1;
        let res = f(self);
        self.depth -= 1;
        res
    }

    pub fn parse(&mut self) -> Result<Program<'a>, Vec<ParseError>> {
        let mut modules = Vec::new();
        let mut errors = Vec::new();

        while !self.is_at_end() {
            let mut decl = None;
            let mut imports = Vec::new();
            let mut statements = Vec::new();

            // Optional module declaration at the top of this block
            if self.match_token(TokenKind::Module) {
                match self.parse_module_decl() {
                    Ok(m) => decl = Some(m),
                    Err(e) => {
                        errors.push(e);
                        self.synchronize();
                    }
                }
            }

            // Parse statements and imports for this module block until EOF or the next 'module' token
            while !self.is_at_end() && !self.check(TokenKind::Module) {
                if self.check(TokenKind::HeaderImport) {
                    match self.parse_import() {
                        Ok(mut import_list) => imports.append(&mut import_list),
                        Err(e) => {
                            errors.push(e);
                            self.synchronize();
                        }
                    }
                } else if self.check(TokenKind::Import) {
                    let tok = self.advance();
                    errors.push(ParseError::new(
                        ParseErrorKind::UnexpectedToken {
                            expected: "'><' (Header imports in Salivo must strictly use '><', e.g. '><salivo.std.math;')".to_string(),
                            found: "'import'".to_string(),
                        },
                        tok.span,
                    ));
                    self.synchronize();
                } else {
                    match self.parse_statement() {
                        Ok(stmt) => statements.push(stmt),
                        Err(e) => {
                            errors.push(e);
                            self.synchronize();
                        }
                    }
                }
            }

            modules.push(ModuleBlock {
                decl,
                imports,
                statements,
            });
        }

        if errors.is_empty() {
            Ok(Program { modules })
        } else {
            Err(errors)
        }
    }

    fn parse_module_decl(&mut self) -> Result<ModuleDecl<'a>, ParseError> {
        let start_span = self.previous().span;
        let mut path = Vec::new();

        path.push(
            self.consume_identifier("Expected identifier for module name")?
                .lexeme,
        );

        while self.match_token(TokenKind::Dot) {
            path.push(
                self.consume_identifier("Expected identifier after '.'")?
                    .lexeme,
            );
        }

        self.consume(
            TokenKind::Semicolon,
            "Expected ';' after module declaration",
        )?;

        let end_span = self.previous().span;
        Ok(ModuleDecl {
            name: path,
            span: start_span.merge(end_span),
        })
    }

    fn parse_import(&mut self) -> Result<Vec<ImportDecl<'a>>, ParseError> {
        let start_span = self
            .consume(
                TokenKind::HeaderImport,
                "Expected '><' header import operator",
            )?
            .span;

        let mut path = Vec::new();
        if !self.check(TokenKind::LBrace) {
            path.push(
                self.consume_identifier("Expected identifier in import path")?
                    .lexeme,
            );
        }

        while self.match_token(TokenKind::Dot) || self.match_token(TokenKind::ColonColon) {
            if self.check(TokenKind::LBrace) {
                break;
            }
            path.push(
                self.consume_identifier("Expected identifier after '.' or '::'")?
                    .lexeme,
            );
        }

        if self.match_token(TokenKind::LBrace) {
            let mut imports = Vec::new();
            while !self.check(TokenKind::RBrace) && !self.is_at_end() {
                let item = self
                    .consume_identifier("Expected identifier in import group")?
                    .lexeme;
                let mut alias = None;
                if self.match_token(TokenKind::As) {
                    alias = Some(
                        self.consume(TokenKind::Identifier, "Expected alias after 'as'")?
                            .lexeme,
                    );
                }
                let mut full_path = path.clone();
                full_path.push(item);
                let span = start_span.merge(self.previous().span);
                imports.push(ImportDecl {
                    path: full_path,
                    alias,
                    span,
                });

                if !self.match_token(TokenKind::Comma) {
                    break;
                }
            }
            self.consume(TokenKind::RBrace, "Expected '}' after import group")?;
            self.match_token(TokenKind::Semicolon);
            let end_span = self.previous().span;
            for imp in &mut imports {
                imp.span = start_span.merge(end_span);
            }
            Ok(imports)
        } else {
            let mut alias = None;
            if self.match_token(TokenKind::As) {
                alias = Some(
                    self.consume(TokenKind::Identifier, "Expected alias after 'as'")?
                        .lexeme,
                );
            }
            self.match_token(TokenKind::Semicolon);
            let end_span = self.previous().span;
            Ok(vec![ImportDecl {
                path,
                alias,
                span: start_span.merge(end_span),
            }])
        }
    }

    fn parse_statement(&mut self) -> Result<Statement<'a>, ParseError> {
        self.parse_with_depth(|this| this.parse_statement_inner())
    }

    fn parse_statement_inner(&mut self) -> Result<Statement<'a>, ParseError> {
        let pub_span = if self.match_token(TokenKind::Pub) {
            Some(self.previous().span)
        } else {
            None
        };

        let is_async = self.match_token(TokenKind::Async);

        let mut stmt = if self.match_token(TokenKind::Func) {
            self.parse_function(is_async)
        } else if self.peek().kind == TokenKind::Identifier
            && self.peek().lexeme == "extern"
            && self.peek_next().map(|t| t.kind) == Some(TokenKind::StringLiteral)
        {
            self.parse_extern_function()
        } else if self.match_token(TokenKind::Let) {
            self.parse_variable_declaration(true, false)
        } else if self.match_token(TokenKind::Global) {
            let mut is_let = false;
            if self.match_token(TokenKind::Let) {
                is_let = true;
            } else if !self.check_type_keyword() {
                return Err(ParseError::new(
                    ParseErrorKind::UnexpectedToken {
                        expected: "type or 'let' after 'global'".to_string(),
                        found: format!("{:?}", self.peek().kind),
                    },
                    self.peek().span,
                ));
            }
            self.parse_variable_declaration(is_let, true)
        } else if self.match_token(TokenKind::Const) {
            self.parse_constant_declaration()
        } else if self.match_token(TokenKind::Struct) {
            self.parse_struct_declaration()
        } else if self.match_token(TokenKind::Enum) {
            self.parse_enum_declaration()
        } else if self.match_token(TokenKind::TypeKeyword) {
            self.parse_type_alias_declaration()
        } else if self.match_token(TokenKind::Trait) {
            self.parse_trait_declaration()
        } else if self.match_token(TokenKind::Impl) {
            self.parse_impl_declaration()
        } else if self.match_token(TokenKind::If) {
            self.parse_if_statement()
        } else if self.match_token(TokenKind::While) {
            self.parse_while_statement()
        } else if self.match_token(TokenKind::For) {
            self.parse_for_statement()
        } else if self.match_token(TokenKind::Return) {
            self.parse_return_statement()
        } else if self.match_token(TokenKind::Break) {
            let span = self.previous().span;
            Ok(Statement::Break(span))
        } else if self.match_token(TokenKind::Continue) {
            let span = self.previous().span;
            Ok(Statement::Continue(span))
        } else if self.match_token(TokenKind::LBrace) {
            let block = self.parse_block()?;
            Ok(Statement::Block(block))
        } else if self.match_token(TokenKind::TypeKeyword) {
            self.parse_type_alias_declaration()
        } else if self.check_type_keyword() {
            self.parse_variable_declaration(false, false)
        } else {
            let expr = self.parse_expression()?;
            Ok(Statement::Expression(expr))
        }?;

        if let Some(span) = pub_span {
            match &mut stmt {
                Statement::Function(f) => f.pub_span = Some(span),
                Statement::VariableDeclaration(v) => v.pub_span = Some(span),
                Statement::ConstantDeclaration(c) => c.pub_span = Some(span),
                Statement::StructDeclaration(s) => s.pub_span = Some(span),
                Statement::EnumDeclaration(e) => e.pub_span = Some(span),
                Statement::TypeAliasDeclaration(t) => t.pub_span = Some(span),
                Statement::TraitDeclaration(t) => t.pub_span = Some(span),
                _ => {
                    return Err(ParseError::new(
                        ParseErrorKind::UnexpectedToken {
                            expected: "declaration for 'pub'".to_string(),
                            found: format!("{:?}", stmt),
                        },
                        span,
                    ))
                }
            }
        }

        // GRAMMAR_SPEC.md: return, break, continue and expression statements end with ';'. One
        // ending in '}' (a match expression used as a statement) may omit it. Declarations
        // consume their own ';'; a stray one after them is accepted.
        match &stmt {
            Statement::VariableDeclaration(_)
            | Statement::ConstantDeclaration(_)
            | Statement::TypeAliasDeclaration(_) => {
                self.match_token(TokenKind::Semicolon);
            }
            Statement::Return(_)
            | Statement::Break(_)
            | Statement::Continue(_)
            | Statement::Expression(_) => {
                if !self.match_token(TokenKind::Semicolon)
                    && self.previous().kind != TokenKind::RBrace
                {
                    let t = self.peek();
                    return Err(ParseError::new(
                        ParseErrorKind::UnexpectedToken {
                            expected: "';' after statement".to_string(),
                            found: format!("{:?}", t.kind),
                        },
                        t.span,
                    ));
                }
            }
            _ => {}
        }

        Ok(stmt)
    }

    fn check_type_keyword(&self) -> bool {
        match self.peek().kind {
            TokenKind::Int
            | TokenKind::Long
            | TokenKind::Short
            | TokenKind::Byte
            | TokenKind::Float
            | TokenKind::Double
            | TokenKind::Bool
            | TokenKind::CharKeyword
            | TokenKind::StringKeyword => true,
            TokenKind::Identifier
                // If it's an identifier, it's only a type declaration if followed by another identifier
                if self.current + 1 < self.tokens.len() => {
                    self.tokens[self.current + 1].kind == TokenKind::Identifier
                }
            _ => false,
        }
    }

    fn parse_type_parameters(&mut self) -> Result<Vec<TypeParameter<'a>>, ParseError> {
        let mut params = Vec::new();
        if self.match_token(TokenKind::Less) {
            if !self.check_closing_angle_bracket() {
                loop {
                    let name_token = self
                        .consume(TokenKind::Identifier, "Expected generic parameter name")?
                        .clone();

                    let mut constraints = Vec::new();
                    let mut span = name_token.span;

                    if self.match_token(TokenKind::Colon) {
                        loop {
                            let constraint = self
                                .consume(TokenKind::Identifier, "Expected constraint identifier")?;
                            constraints.push(constraint.lexeme);
                            span = span.merge(constraint.span);

                            if !self.match_token(TokenKind::Plus) {
                                break;
                            }
                        }
                    }

                    let mut default_type = None;
                    if self.match_token(TokenKind::Equal) {
                        let ty = self.parse_type()?;
                        span = span.merge(ty.span);
                        default_type = Some(ty);
                    }

                    params.push(TypeParameter {
                        name: name_token.lexeme,
                        constraints,
                        default_type,
                        span,
                    });

                    if !self.match_token(TokenKind::Comma) {
                        break;
                    }
                }
            }
            self.consume_closing_angle_bracket("Expected '>' after generic parameters")?;
        }
        Ok(params)
    }

    fn parse_type(&mut self) -> Result<Type<'a>, ParseError> {
        self.parse_with_depth(|this| this.parse_type_inner())
    }

    fn parse_type_inner(&mut self) -> Result<Type<'a>, ParseError> {
        if self.match_token(TokenKind::Ampersand) {
            let start_span = self.previous().span;
            let is_mut = self.match_token(TokenKind::Mut);
            let target_type = self.parse_type()?;
            let end_span = target_type.span;
            return Ok(Type {
                name: if is_mut { "&mut" } else { "&" },
                associated_name: None,
                type_arguments: vec![target_type],
                span: start_span.merge(end_span),
            });
        }

        if self.match_token(TokenKind::LBracket) {
            let start_span = self.previous().span;
            let elem_type = self.parse_type()?;
            let rbracket_span = self
                .consume(TokenKind::RBracket, "Expected ']' after slice element type")?
                .span;
            return Ok(Type {
                name: "Slice",
                associated_name: None,
                type_arguments: vec![elem_type],
                span: start_span.merge(rbracket_span),
            });
        }

        if self.check_type_keyword() || self.check(TokenKind::Identifier) {
            let token = self.advance().clone();

            let mut associated_name = None;
            if self.match_token(TokenKind::ColonColon) {
                associated_name = Some(
                    self.consume(TokenKind::Identifier, "Expected associated type name")?
                        .lexeme,
                );
            }

            let mut type_arguments = Vec::new();
            let mut end_span = token.span;
            if self.match_token(TokenKind::Less) {
                if !self.check_closing_angle_bracket() {
                    loop {
                        type_arguments.push(self.parse_type()?);
                        if !self.match_token(TokenKind::Comma) {
                            break;
                        }
                    }
                }
                end_span =
                    self.consume_closing_angle_bracket("Expected '>' after type arguments")?;
            }
            Ok(Type {
                name: token.lexeme,
                associated_name,
                type_arguments,
                span: token.span.merge(end_span),
            })
        } else {
            Err(ParseError::new(
                ParseErrorKind::UnexpectedToken {
                    expected: "type".to_string(),
                    found: format!("{:?}", self.peek().kind),
                },
                self.peek().span,
            ))
        }
    }

    fn parse_parameter(&mut self) -> Result<Parameter<'a>, ParseError> {
        if self.check(TokenKind::Identifier)
            && self.peek_next().map(|t| t.kind) == Some(TokenKind::Colon)
        {
            let name_tok = self.advance().clone();
            self.consume(TokenKind::Colon, "Expected ':' after parameter name")?;
            let ty = self.parse_type()?;
            let span = name_tok.span.merge(ty.span);
            Ok(Parameter {
                name: name_tok.lexeme,
                ty,
                span,
            })
        } else {
            let ty = self.parse_type()?;
            let name_tok = self
                .consume(TokenKind::Identifier, "Expected parameter name")?
                .clone();
            let span = ty.span.merge(name_tok.span);
            Ok(Parameter {
                name: name_tok.lexeme,
                ty,
                span,
            })
        }
    }

    /// `extern "c" func name(params) -> T = "symbol";` as a function that calls `symbol`. The standard library
    /// declares runtime functions this way; only symbols the analyzer knows as built-in functions are accepted.
    fn parse_extern_function(&mut self) -> Result<Statement<'a>, ParseError> {
        let start_span = self.peek().span;
        self.advance(); // extern
        self.advance(); // "c"
        self.consume(TokenKind::Func, "Expected 'func' after extern \"c\"")?;
        let name = self
            .consume(TokenKind::Identifier, "Expected function name")?
            .lexeme;
        self.consume(TokenKind::LParen, "Expected '(' after function name")?;
        let mut parameters = Vec::new();
        if !self.check(TokenKind::RParen) {
            loop {
                parameters.push(self.parse_parameter()?);
                if !self.match_token(TokenKind::Comma) {
                    break;
                }
            }
        }
        self.consume(TokenKind::RParen, "Expected ')' after parameters")?;
        let mut return_type = None;
        if self.match_token(TokenKind::Arrow) {
            return_type = Some(self.parse_type()?);
        }
        self.consume(
            TokenKind::Equal,
            "Expected '=' and the symbol of the extern function",
        )?;
        let symbol = self.consume(TokenKind::StringLiteral, "Expected the symbol as a string")?;
        let (symbol, span) = (symbol.lexeme.trim_matches('"'), symbol.span);
        self.consume(TokenKind::Semicolon, "Expected ';' after extern function")?;
        let call = Expression::FunctionCall(FunctionCall {
            callee: Box::new(Expression::Identifier(Identifier { name: symbol, span })),
            type_arguments: Vec::new(),
            arguments: parameters
                .iter()
                .map(|p| Expression::Identifier(Identifier { name: p.name, span }))
                .collect(),
            span,
        });
        let statement = if return_type.is_some() {
            Statement::Return(ReturnStatement {
                value: Some(call),
                span,
            })
        } else {
            Statement::Expression(call)
        };
        Ok(Statement::Function(Function {
            pub_span: None,
            is_async: false,
            name,
            type_parameters: Vec::new(),
            parameters,
            return_type,
            span: start_span.merge(span),
            body: Block {
                statements: vec![statement],
                span,
            },
        }))
    }

    fn parse_function(&mut self, is_async: bool) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;
        let name = self
            .consume(TokenKind::Identifier, "Expected function name")?
            .lexeme;

        let type_parameters = self.parse_type_parameters()?;

        self.consume(TokenKind::LParen, "Expected '(' after function name")?;

        let mut parameters = Vec::new();
        if !self.check(TokenKind::RParen) {
            loop {
                parameters.push(self.parse_parameter()?);
                if !self.match_token(TokenKind::Comma) {
                    break;
                }
            }
        }
        self.consume(TokenKind::RParen, "Expected ')' after parameters")?;

        let mut return_type = None;
        if self.match_token(TokenKind::Arrow) {
            return_type = Some(self.parse_type()?);
        }

        self.consume(TokenKind::LBrace, "Expected '{' before function body")?;
        let body = self.parse_block()?;

        Ok(Statement::Function(Function {
            pub_span: None,
            is_async,
            name,
            type_parameters,
            parameters,
            return_type,
            span: start_span.merge(body.span),
            body,
        }))
    }

    fn parse_variable_declaration(
        &mut self,
        is_let: bool,
        is_global: bool,
    ) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;
        let mut ty = None;
        let name;
        let is_mut;

        // `let _ = expr;` evaluates expr and discards the result: an expression statement
        if is_let && !is_global && self.check(TokenKind::Underscore) {
            self.advance();
            if self.match_token(TokenKind::Colon) {
                self.parse_type()?;
            }
            self.consume(TokenKind::Equal, "Expected '=' after 'let _'")?;
            let expr = self.parse_expression()?;
            self.consume(
                TokenKind::Semicolon,
                "Expected ';' after variable declaration",
            )?;
            return Ok(Statement::Expression(expr));
        }

        if is_let {
            is_mut = self.match_token(TokenKind::Mut);
            name = self
                .consume(TokenKind::Identifier, "Expected variable name after 'let'")?
                .lexeme;
            if self.match_token(TokenKind::Colon) {
                let type_node = self.parse_type()?;
                ty = Some(type_node);
            }
        } else {
            is_mut = self.match_token(TokenKind::Mut);
            // explicit type, we already checked it's a type keyword
            let type_node = self.parse_type()?;
            ty = Some(type_node);
            name = self
                .consume(TokenKind::Identifier, "Expected variable name after type")?
                .lexeme;
        }

        let mut initializer = None;
        let mut end_span = self.previous().span;

        if self.match_token(TokenKind::Equal) {
            let expr = self.parse_expression()?;
            end_span = expr.span();
            initializer = Some(expr);
        }

        self.consume(
            TokenKind::Semicolon,
            "Expected ';' after variable declaration",
        )?;

        Ok(Statement::VariableDeclaration(VariableDeclaration {
            pub_span: None,
            name,
            ty,
            initializer,
            is_let,
            is_global,
            is_mut,
            span: start_span.merge(end_span),
        }))
    }

    fn parse_constant_declaration(&mut self) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;
        let name = self
            .consume(
                TokenKind::Identifier,
                "Expected constant name after 'const'",
            )?
            .lexeme;

        let mut ty = None;
        if self.match_token(TokenKind::Colon) || self.check_type_keyword() {
            ty = Some(self.parse_type()?);
        }

        self.consume(TokenKind::Equal, "Expected '=' in constant declaration")?;
        let initializer = self.parse_expression()?;
        let end_span = initializer.span();

        Ok(Statement::ConstantDeclaration(ConstantDeclaration {
            pub_span: None,
            name,
            ty,
            initializer,
            span: start_span.merge(end_span),
        }))
    }

    fn parse_struct_declaration(&mut self) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;
        let name = self
            .consume(TokenKind::Identifier, "Expected struct name")?
            .lexeme;

        let type_parameters = self.parse_type_parameters()?;

        self.consume(TokenKind::LBrace, "Expected '{' before struct body")?;

        let mut fields = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.is_at_end() {
            // Both field forms: `int x;` and `x: int,`
            let name_first = self.check(TokenKind::Identifier)
                && self
                    .peek_next()
                    .map_or(false, |t| t.kind == TokenKind::Colon);
            let (ty, name, span) = if name_first {
                let t = self.consume(TokenKind::Identifier, "Expected field name")?;
                let (name, span) = (t.lexeme, t.span);
                self.consume(TokenKind::Colon, "Expected ':' after field name")?;
                (self.parse_type()?, name, span)
            } else {
                let ty = self.parse_type()?;
                let t = self.consume(TokenKind::Identifier, "Expected field name")?;
                (ty, t.lexeme, t.span)
            };
            fields.push(Parameter { name, ty, span });
            // Optional semicolon or comma (Salivo spec doesn't detail this heavily, assume optional or newline driven, let's allow optional semicolon)
            self.match_token(TokenKind::Semicolon);
            self.match_token(TokenKind::Comma);
        }

        let end_span = self
            .consume(TokenKind::RBrace, "Expected '}' after struct body")?
            .span;
        Ok(Statement::StructDeclaration(StructDeclaration {
            pub_span: None,
            name,
            type_parameters,
            fields,
            span: start_span.merge(end_span),
        }))
    }

    fn parse_enum_declaration(&mut self) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;
        let name = self
            .consume(TokenKind::Identifier, "Expected enum name")?
            .lexeme;

        let type_parameters = self.parse_type_parameters()?;

        self.consume(TokenKind::LBrace, "Expected '{' before enum body")?;

        let mut variants = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.is_at_end() {
            let variant_name_tok = self
                .consume(TokenKind::Identifier, "Expected enum variant name")?
                .clone();
            let mut payload = None;
            let mut end_span = variant_name_tok.span;

            if self.match_token(TokenKind::LParen) {
                let mut types = Vec::new();
                if !self.check(TokenKind::RParen) {
                    loop {
                        types.push(self.parse_type()?);
                        if !self.match_token(TokenKind::Comma) {
                            break;
                        }
                    }
                }
                end_span = self
                    .consume(TokenKind::RParen, "Expected ')' after enum payload")?
                    .span;
                payload = Some(crate::ast::VariantPayload::Tuple(types));
            } else if self.match_token(TokenKind::LBrace) {
                let mut fields = Vec::new();
                while !self.check(TokenKind::RBrace) && !self.is_at_end() {
                    let name;
                    let ty;

                    if self.check(TokenKind::Identifier)
                        && self.peek_next().map(|t| t.kind) == Some(TokenKind::Colon)
                    {
                        name = self
                            .consume(TokenKind::Identifier, "Expected field name")?
                            .clone();
                        self.consume(TokenKind::Colon, "Expected ':'")?;
                        ty = self.parse_type()?;
                    } else {
                        ty = self.parse_type()?;
                        name = self
                            .consume(TokenKind::Identifier, "Expected field name")?
                            .clone();
                    }

                    fields.push(crate::ast::Parameter {
                        name: name.lexeme,
                        ty,
                        span: name.span,
                    });

                    self.match_token(TokenKind::Semicolon);
                    self.match_token(TokenKind::Comma);
                }
                end_span = self
                    .consume(TokenKind::RBrace, "Expected '}' after struct variant")?
                    .span;
                payload = Some(crate::ast::VariantPayload::Struct(fields));
            }

            variants.push(EnumVariant {
                name: variant_name_tok.lexeme,
                payload,
                span: variant_name_tok.span.merge(end_span),
            });
            self.match_token(TokenKind::Comma);
        }

        let end_span = self
            .consume(TokenKind::RBrace, "Expected '}' after enum body")?
            .span;
        Ok(Statement::EnumDeclaration(EnumDeclaration {
            pub_span: None,
            name,
            type_parameters,
            variants,
            span: start_span.merge(end_span),
        }))
    }

    fn parse_type_alias_declaration(&mut self) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;
        let name = self
            .consume(TokenKind::Identifier, "Expected type alias name")?
            .lexeme;

        let type_parameters = self.parse_type_parameters()?;

        self.consume(TokenKind::Equal, "Expected '=' in type alias")?;

        let target_type = self.parse_type()?;
        let end_span = target_type.span;

        Ok(Statement::TypeAliasDeclaration(TypeAliasDeclaration {
            pub_span: None,
            name,
            type_parameters,
            target_type,
            span: start_span.merge(end_span),
        }))
    }

    fn parse_trait_declaration(&mut self) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;
        let name = self
            .consume(TokenKind::Identifier, "Expected trait name")?
            .lexeme;

        let type_parameters = self.parse_type_parameters()?;

        self.consume(TokenKind::LBrace, "Expected '{' before trait body")?;

        let mut associated_types = Vec::new();
        let mut methods = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.is_at_end() {
            if self.match_token(TokenKind::TypeKeyword) {
                let assoc_name = self
                    .consume(TokenKind::Identifier, "Expected associated type name")?
                    .lexeme;
                self.consume(
                    TokenKind::Semicolon,
                    "Expected ';' after associated type declaration",
                )?;
                associated_types.push(assoc_name);
                continue;
            }

            let is_async = self.match_token(TokenKind::Async);
            self.consume(TokenKind::Func, "Expected 'func' or 'type' in trait")?;
            let method_name = self
                .consume(TokenKind::Identifier, "Expected method name")?
                .lexeme;

            self.consume(TokenKind::LParen, "Expected '(' after method name")?;

            let mut parameters = Vec::new();
            let mut takes_self = false;

            if !self.check(TokenKind::RParen) {
                if self.check(TokenKind::Identifier) && self.peek().lexeme == "self" {
                    takes_self = true;
                    self.advance();
                    if self.match_token(TokenKind::Comma) {
                        // continue parsing other parameters
                    }
                }

                if !self.check(TokenKind::RParen) {
                    loop {
                        let ty = self.parse_type()?;
                        let param_name_tok =
                            self.consume(TokenKind::Identifier, "Expected parameter name")?;
                        parameters.push(Parameter {
                            name: param_name_tok.lexeme,
                            ty,
                            span: param_name_tok.span,
                        });

                        if !self.match_token(TokenKind::Comma) {
                            break;
                        }
                    }
                }
            }
            self.consume(TokenKind::RParen, "Expected ')' after method parameters")?;

            let mut return_type = None;
            if self.match_token(TokenKind::Arrow) {
                return_type = Some(self.parse_type()?);
            }

            let mut body = None;
            let end_span;
            if self.match_token(TokenKind::LBrace) {
                let block = self.parse_block()?;
                end_span = block.span;
                body = Some(block);
            } else {
                end_span = self
                    .consume(
                        TokenKind::Semicolon,
                        "Expected ';' or '{' after trait method signature",
                    )?
                    .span;
            }

            methods.push(MethodSignature {
                name: method_name,
                is_async,
                takes_self,
                parameters,
                return_type,
                body,
                span: start_span.merge(end_span),
            });
        }

        let end_span = self
            .consume(TokenKind::RBrace, "Expected '}' after trait body")?
            .span;
        Ok(Statement::TraitDeclaration(TraitDeclaration {
            pub_span: None,
            name,
            type_parameters,
            associated_types,
            methods,
            span: start_span.merge(end_span),
        }))
    }

    fn parse_impl_declaration(&mut self) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;
        let first_name_tok = self
            .consume(TokenKind::Identifier, "Expected type or trait name")?
            .clone();
        let first_name = first_name_tok.lexeme;

        let mut type_args = Vec::new();
        if self.match_token(TokenKind::Less) {
            if !self.check(TokenKind::Greater) {
                loop {
                    type_args.push(self.parse_type()?);
                    if !self.match_token(TokenKind::Comma) {
                        break;
                    }
                }
            }
            self.consume(TokenKind::Greater, "Expected '>' after type arguments")?;
        }

        let (trait_name, trait_arguments, target_type) = if self.match_token(TokenKind::For) {
            let target_ty = self.parse_type()?;
            (first_name, type_args, target_ty)
        } else {
            let target_ty = Type {
                name: first_name,
                associated_name: None,
                type_arguments: type_args,
                span: first_name_tok.span,
            };
            ("", Vec::new(), target_ty)
        };

        self.consume(TokenKind::LBrace, "Expected '{' before impl body")?;

        let mut associated_types = Vec::new();
        let mut methods = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.is_at_end() {
            if self.match_token(TokenKind::TypeKeyword) {
                let start_assoc = self.previous().span;
                let assoc_name = self
                    .consume(TokenKind::Identifier, "Expected associated type name")?
                    .lexeme;
                self.consume(
                    TokenKind::Equal,
                    "Expected '=' in associated type assignment",
                )?;
                let target_ty = self.parse_type()?;
                let end_assoc = self
                    .consume(
                        TokenKind::Semicolon,
                        "Expected ';' after associated type assignment",
                    )?
                    .span;
                associated_types.push(crate::ast::AssociatedTypeAssignment {
                    name: assoc_name,
                    target_type: target_ty,
                    span: start_assoc.merge(end_assoc),
                });
                continue;
            }

            let method_start = self.peek().span;
            let is_pub = self.match_token(TokenKind::Pub);
            let is_async = self.match_token(TokenKind::Async);
            if !self.match_token(TokenKind::Func) {
                return Err(ParseError::new(
                    ParseErrorKind::UnexpectedToken {
                        expected: "func or type in impl".to_string(),
                        found: format!("{:?}", self.peek()),
                    },
                    self.peek().span,
                ));
            }
            let method_name = self
                .consume(TokenKind::Identifier, "Expected method name")?
                .lexeme;

            self.consume(TokenKind::LParen, "Expected '(' after method name")?;

            let mut parameters = Vec::new();
            let mut takes_self = false;

            if !self.check(TokenKind::RParen) {
                if self.check(TokenKind::Identifier) && self.peek().lexeme == "self" {
                    takes_self = true;
                    self.advance();
                    self.match_token(TokenKind::Comma);
                }

                if !self.check(TokenKind::RParen) {
                    loop {
                        parameters.push(self.parse_parameter()?);
                        if !self.match_token(TokenKind::Comma) {
                            break;
                        }
                    }
                }
            }
            self.consume(TokenKind::RParen, "Expected ')' after method parameters")?;

            let mut return_type = None;
            if self.match_token(TokenKind::Arrow) {
                return_type = Some(self.parse_type()?);
            }

            self.consume(TokenKind::LBrace, "Expected '{' before method body")?;
            let body = self.parse_block()?;

            methods.push(MethodDeclaration {
                name: method_name,
                is_pub,
                is_async,
                takes_self,
                parameters,
                return_type,
                body: body.clone(),
                span: method_start.merge(body.span),
            });
        }

        let end_span = self
            .consume(TokenKind::RBrace, "Expected '}' after impl body")?
            .span;
        Ok(Statement::ImplDeclaration(ImplDeclaration {
            trait_name,
            trait_arguments,
            target_type,
            associated_types,
            methods,
            span: start_span.merge(end_span),
        }))
    }

    fn parse_if_statement(&mut self) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;

        let condition = if self.match_token(TokenKind::LParen) {
            let expr = self.parse_expression()?;
            self.consume(TokenKind::RParen, "Expected ')' after if condition")?;
            expr
        } else {
            self.parse_expression()?
        };

        self.consume(TokenKind::LBrace, "Expected '{' before if body")?;
        let then_branch = self.parse_block()?;

        let mut else_branch = None;
        let mut end_span = then_branch.span;

        if self.match_token(TokenKind::Else) {
            if self.match_token(TokenKind::If) {
                let else_if = self.parse_if_statement()?;
                end_span = get_statement_span(&else_if);
                else_branch = Some(Box::new(else_if));
            } else {
                self.consume(TokenKind::LBrace, "Expected '{' before else body")?;
                let else_block = self.parse_block()?;
                end_span = else_block.span;
                else_branch = Some(Box::new(Statement::Block(else_block)));
            }
        }

        Ok(Statement::If(IfStatement {
            condition,
            then_branch,
            else_branch,
            span: start_span.merge(end_span),
        }))
    }

    fn parse_while_statement(&mut self) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;
        let condition = if self.match_token(TokenKind::LParen) {
            let expr = self.parse_expression()?;
            self.consume(TokenKind::RParen, "Expected ')' after while condition")?;
            expr
        } else {
            self.parse_expression()?
        };

        self.consume(TokenKind::LBrace, "Expected '{' before while body")?;
        let body = self.parse_block()?;

        Ok(Statement::While(WhileStatement {
            condition,
            span: start_span.merge(body.span),
            body,
        }))
    }

    fn parse_for_statement(&mut self) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;
        self.consume(TokenKind::LParen, "Expected '(' after 'for'")?;

        let initializer = if self.match_token(TokenKind::Semicolon) {
            None
        } else if self.match_token(TokenKind::Let) {
            let var_decl = self.parse_variable_declaration(true, false)?;
            self.match_token(TokenKind::Semicolon);
            Some(Box::new(var_decl))
        } else if self.check_type_keyword() {
            let var_decl = self.parse_variable_declaration(false, false)?;
            self.match_token(TokenKind::Semicolon);
            Some(Box::new(var_decl))
        } else {
            let expr = self.parse_expression()?;
            self.match_token(TokenKind::Semicolon);
            Some(Box::new(Statement::Expression(expr)))
        };

        let mut condition = None;
        if !self.check(TokenKind::Semicolon) {
            condition = Some(self.parse_expression()?);
        }
        self.consume(TokenKind::Semicolon, "Expected ';' after loop condition")?;

        let mut increment = None;
        if !self.check(TokenKind::RParen) {
            increment = Some(self.parse_expression()?);
        }
        self.consume(TokenKind::RParen, "Expected ')' after for clauses")?;

        self.consume(TokenKind::LBrace, "Expected '{' before for body")?;
        let body = self.parse_block()?;

        Ok(Statement::For(ForStatement {
            initializer,
            condition,
            increment,
            span: start_span.merge(body.span),
            body,
        }))
    }

    fn parse_return_statement(&mut self) -> Result<Statement<'a>, ParseError> {
        let start_span = self.previous().span;
        let mut value = None;
        let mut end_span = start_span;

        if !self.check(TokenKind::RBrace) && !self.check(TokenKind::Semicolon) && !self.is_at_end()
        {
            let expr = self.parse_expression()?;
            end_span = expr.span();
            value = Some(expr);
        }

        Ok(Statement::Return(ReturnStatement {
            value,
            span: start_span.merge(end_span),
        }))
    }

    fn parse_block(&mut self) -> Result<Block<'a>, ParseError> {
        let start_span = self.previous().span;
        let mut statements = Vec::new();

        while !self.check(TokenKind::RBrace) && !self.is_at_end() {
            statements.push(self.parse_statement()?);
        }

        let end_span = self
            .consume(TokenKind::RBrace, "Expected '}' after block")?
            .span;
        Ok(Block {
            statements,
            span: start_span.merge(end_span),
        })
    }

    // --- Expression Parsing (Pratt Parser / Precedence Climbing) ---

    fn parse_expression(&mut self) -> Result<Expression<'a>, ParseError> {
        self.parse_with_depth(|this| this.parse_precedence(Precedence::Assignment))
    }

    fn parse_precedence(&mut self, precedence: Precedence) -> Result<Expression<'a>, ParseError> {
        self.parse_with_depth(|this| {
            let mut left = this.parse_prefix()?;

            while precedence <= this.get_precedence(this.peek().kind) {
                let op_prec = this.get_precedence(this.peek().kind);
                left = this.parse_infix(left, op_prec)?;
            }

            Ok(left)
        })
    }

    fn parse_prefix(&mut self) -> Result<Expression<'a>, ParseError> {
        let token = self.advance().clone();

        match token.kind {
            TokenKind::Integer => {
                let val = parse_int_literal(token.lexeme);
                Ok(Expression::Literal(Literal::Integer(val, token.span)))
            }
            TokenKind::FloatLiteral => Ok(Expression::Literal(Literal::Float(
                parse_float_literal(token.lexeme),
                token.span,
            ))),
            TokenKind::StringLiteral => {
                if token.lexeme.starts_with("$\"") {
                    let s = &token.lexeme[2..token.lexeme.len() - 1];
                    if let Some(interp_expr) = self.try_desugar_interpolated_string(s, token.span) {
                        Ok(interp_expr)
                    } else {
                        Ok(Expression::Literal(Literal::String(s, token.span)))
                    }
                } else {
                    let s = &token.lexeme[1..token.lexeme.len() - 1];
                    Ok(Expression::Literal(Literal::String(s, token.span)))
                }
            }
            TokenKind::Character => {
                let c = parse_char_literal(token.lexeme);
                Ok(Expression::Literal(Literal::Character(c, token.span)))
            }
            TokenKind::True => Ok(Expression::Literal(Literal::Boolean(true, token.span))),
            TokenKind::False => Ok(Expression::Literal(Literal::Boolean(false, token.span))),
            TokenKind::Match => self.parse_match_expression(token.span),
            TokenKind::Less => self.parse_template(token.span),
            TokenKind::Identifier => {
                let mut is_type = false;
                if self.check(TokenKind::LBrace) {
                    if self.lookahead_is_struct_construction() {
                        is_type = true;
                    }
                } else if self.check(TokenKind::Less) {
                    if self.lookahead_is_type_instantiation() {
                        is_type = true;
                    }
                } else if self.check(TokenKind::ColonColon)
                    && self.current + 1 < self.tokens.len()
                    && self.tokens[self.current + 1].kind != TokenKind::Less
                {
                    is_type = true;
                }

                if is_type {
                    self.current -= 1;
                    let mut ty = self.parse_type()?;
                    if let Some(variant_name) = ty.associated_name.take() {
                        return self.parse_enum_construction(ty, variant_name, token.span);
                    } else if self.match_token(TokenKind::LBrace) {
                        return self.parse_struct_construction(ty);
                    } else if self.match_token(TokenKind::ColonColon) {
                        let member_tok = self
                            .consume(TokenKind::Identifier, "Expected identifier after '::'")?
                            .clone();
                        return Ok(Expression::MemberAccess(MemberAccess {
                            span: ty.span.merge(member_tok.span),
                            object: Box::new(Expression::Identifier(Identifier {
                                name: ty.name,
                                span: ty.span,
                            })),
                            member: member_tok.lexeme,
                        }));
                    }
                }

                if self.check(TokenKind::Bang) {
                    let _bang_tok = self.advance().clone();
                    self.consume(TokenKind::LParen, "Expected '(' after macro name")?;
                    let mut arguments = Vec::new();
                    if !self.check(TokenKind::RParen) {
                        loop {
                            arguments.push(self.parse_expression()?);
                            if !self.match_token(TokenKind::Comma) {
                                break;
                            }
                        }
                    }
                    let rparen_span = self
                        .consume(TokenKind::RParen, "Expected ')' after macro arguments")?
                        .span;
                    let call_span = token.span.merge(rparen_span);
                    if token.lexeme == "format" {
                        return self.desugar_format_macro(arguments, call_span);
                    } else {
                        let callee = Expression::Identifier(Identifier {
                            name: token.lexeme,
                            span: token.span,
                        });
                        return Ok(Expression::FunctionCall(FunctionCall {
                            span: call_span,
                            callee: Box::new(callee),
                            type_arguments: Vec::new(),
                            arguments,
                        }));
                    }
                }

                Ok(Expression::Identifier(Identifier {
                    name: token.lexeme,
                    span: token.span,
                }))
            }
            TokenKind::LParen => {
                let expr = self.parse_expression()?;
                self.consume(TokenKind::RParen, "Expected ')' after expression")?;
                Ok(expr)
            }
            TokenKind::Await => {
                let right = self.parse_precedence(Precedence::Unary)?;
                let span = token.span.merge(right.span());
                Ok(Expression::Await(crate::ast::AwaitExpression {
                    target: Box::new(right),
                    span,
                }))
            }
            TokenKind::Minus
            | TokenKind::Bang
            | TokenKind::Tilde
            | TokenKind::PlusPlus
            | TokenKind::MinusMinus => {
                if token.kind == TokenKind::PlusPlus || token.kind == TokenKind::MinusMinus {
                    let (op, repl) = if token.kind == TokenKind::PlusPlus {
                        ("++", "+= 1")
                    } else {
                        ("--", "-= 1")
                    };
                    return Err(ParseError::new(
                        ParseErrorKind::Custom(format!(
                            "'{}' is not supported: write 'x {}' instead",
                            op, repl
                        )),
                        token.span,
                    ));
                }
                let operator = match token.kind {
                    TokenKind::Minus => UnaryOperator::Negate,
                    TokenKind::Bang => UnaryOperator::Not,
                    TokenKind::Tilde => UnaryOperator::BitNot,
                    TokenKind::PlusPlus => UnaryOperator::PreIncrement,
                    TokenKind::MinusMinus => UnaryOperator::PreDecrement,
                    _ => unreachable!(),
                };
                let i64_min_literal = (operator == UnaryOperator::Negate
                    && self.check(TokenKind::Integer)
                    && is_i64_min_magnitude(self.peek().lexeme))
                .then(|| self.peek().span);
                let right = self.parse_precedence(Precedence::Unary)?;
                let span = token.span.merge(right.span());
                // `-9223372036854775808` is one literal, i64::MIN (its digits alone overflow)
                if let (Some(lit_span), Expression::Literal(Literal::Integer(_, s))) =
                    (i64_min_literal, &right)
                {
                    if *s == lit_span {
                        return Ok(Expression::Literal(Literal::Integer(i64::MIN, span)));
                    }
                }
                Ok(Expression::Unary(UnaryExpression {
                    operator,
                    right: Box::new(right),
                    span,
                }))
            }
            _ => Err(ParseError::new(
                ParseErrorKind::UnexpectedToken {
                    expected: "expression".to_string(),
                    found: format!("{:?}", token.kind),
                },
                token.span,
            )),
        }
    }

    fn parse_infix(
        &mut self,
        left: Expression<'a>,
        op_precedence: Precedence,
    ) -> Result<Expression<'a>, ParseError> {
        let token = self.advance().clone();

        match token.kind {
            TokenKind::LParen => {
                let mut arguments = Vec::new();
                if !self.check(TokenKind::RParen) {
                    loop {
                        arguments.push(self.parse_expression()?);
                        if !self.match_token(TokenKind::Comma) {
                            break;
                        }
                    }
                }
                let rparen_span = self
                    .consume(TokenKind::RParen, "Expected ')' after arguments")?
                    .span;
                return Ok(Expression::FunctionCall(FunctionCall {
                    span: left.span().merge(rparen_span),
                    callee: Box::new(left),
                    type_arguments: Vec::new(),
                    arguments,
                }));
            }
            TokenKind::ColonColon => {
                if self.match_token(TokenKind::Less) {
                    let mut type_arguments = Vec::new();
                    if !self.check_closing_angle_bracket() {
                        loop {
                            type_arguments.push(self.parse_type()?);
                            if !self.match_token(TokenKind::Comma) {
                                break;
                            }
                        }
                    }
                    self.consume_closing_angle_bracket("Expected '>' after type arguments")?;

                    self.consume(TokenKind::LParen, "Expected '(' after generic arguments")?;

                    let mut arguments = Vec::new();
                    if !self.check(TokenKind::RParen) {
                        loop {
                            arguments.push(self.parse_expression()?);
                            if !self.match_token(TokenKind::Comma) {
                                break;
                            }
                        }
                    }
                    let rparen_span = self
                        .consume(TokenKind::RParen, "Expected ')' after arguments")?
                        .span;
                    return Ok(Expression::FunctionCall(FunctionCall {
                        span: left.span().merge(rparen_span),
                        callee: Box::new(left),
                        type_arguments,
                        arguments,
                    }));
                } else {
                    let member_tok = self
                        .consume(TokenKind::Identifier, "Expected identifier after '::'")?
                        .clone();
                    return Ok(Expression::MemberAccess(MemberAccess {
                        span: left.span().merge(member_tok.span),
                        object: Box::new(left),
                        member: member_tok.lexeme,
                    }));
                }
            }
            TokenKind::Less => {
                if self.is_generic_arguments_followed_by_lparen(true) {
                    let mut type_arguments = Vec::new();
                    if !self.check_closing_angle_bracket() {
                        loop {
                            type_arguments.push(self.parse_type()?);
                            if !self.match_token(TokenKind::Comma) {
                                break;
                            }
                        }
                    }
                    self.consume_closing_angle_bracket("Expected '>' after type arguments")?;
                    self.consume(TokenKind::LParen, "Expected '(' after generic arguments")?;
                    let mut arguments = Vec::new();
                    if !self.check(TokenKind::RParen) {
                        loop {
                            arguments.push(self.parse_expression()?);
                            if !self.match_token(TokenKind::Comma) {
                                break;
                            }
                        }
                    }
                    let rparen_span = self
                        .consume(TokenKind::RParen, "Expected ')' after arguments")?
                        .span;
                    return Ok(Expression::FunctionCall(FunctionCall {
                        span: left.span().merge(rparen_span),
                        callee: Box::new(left),
                        type_arguments,
                        arguments,
                    }));
                }
            }
            TokenKind::Dot => {
                let member_tok = self
                    .consume(TokenKind::Identifier, "Expected property name after '.'")?
                    .clone();
                return Ok(Expression::MemberAccess(MemberAccess {
                    span: left.span().merge(member_tok.span),
                    object: Box::new(left),
                    member: member_tok.lexeme,
                }));
            }
            TokenKind::Colon => {
                let mod_tok = self.advance().clone();
                let mod_name = mod_tok.lexeme;
                let left_span = left.span();
                if self.check(TokenKind::LParen) {
                    self.advance(); // consume '('
                    let mut arguments = vec![left];
                    if !self.check(TokenKind::RParen) {
                        loop {
                            arguments.push(self.parse_expression()?);
                            if !self.match_token(TokenKind::Comma) {
                                break;
                            }
                        }
                    }
                    let rparen_span = self
                        .consume(TokenKind::RParen, "Expected ')' after modifier arguments")?
                        .span;
                    let synthetic_span = Span {
                        start: mod_tok.span.start + 50000 + self.current,
                        end: mod_tok.span.end + 50000 + self.current,
                        line: mod_tok.span.line,
                        column: mod_tok.span.column + 50000 + self.current,
                    };
                    let callee_name = match mod_name {
                        "slice" => "slice",
                        "charat" => "charat",
                        "contains" => "contains",
                        "startswith" => "startswith",
                        "endswith" => "endswith",
                        "find" => "find",
                        "rfind" => "rfind",
                        "replace" => "replace",
                        "push" => "pushchar",
                        "pushstr" => "pushstr",
                        "reserve" => "reserve",
                        "repeat" => "repeat",
                        "padstart" => "padstart",
                        "padend" => "padend",
                        other => other,
                    };
                    let callee = Expression::Identifier(Identifier {
                        name: callee_name,
                        span: synthetic_span,
                    });
                    return Ok(Expression::FunctionCall(FunctionCall {
                        span: left_span.merge(rparen_span),
                        callee: Box::new(callee),
                        type_arguments: Vec::new(),
                        arguments,
                    }));
                } else {
                    let synthetic_span = Span {
                        start: mod_tok.span.start + 50000 + self.current,
                        end: mod_tok.span.end + 50000 + self.current,
                        line: mod_tok.span.line,
                        column: mod_tok.span.column + 50000 + self.current,
                    };
                    let callee_name = match mod_name {
                        "int" => "strint",
                        "float" => "strfloat",
                        "str" => "str",
                        "len" => "len",
                        "trim" => "trim",
                        "upper" => "upper",
                        "lower" => "lower",
                        "clear" => "clear",
                        other => other,
                    };
                    let callee = Expression::Identifier(Identifier {
                        name: callee_name,
                        span: synthetic_span,
                    });
                    return Ok(Expression::FunctionCall(FunctionCall {
                        span: left_span.merge(mod_tok.span),
                        callee: Box::new(callee),
                        type_arguments: Vec::new(),
                        arguments: vec![left],
                    }));
                }
            }
            TokenKind::LBracket => {
                if self.match_token(TokenKind::DotDot) {
                    let inclusive = false;
                    let end = if !self.check(TokenKind::RBracket) {
                        Some(Box::new(self.parse_expression()?))
                    } else {
                        None
                    };
                    let rbracket_span = self
                        .consume(TokenKind::RBracket, "Expected ']' after range")?
                        .span;
                    let range_span = left.span().merge(rbracket_span);
                    let range_expr = Expression::Range(crate::ast::RangeExpression {
                        start: None,
                        end,
                        inclusive,
                        span: range_span,
                    });
                    return Ok(Expression::Index(IndexExpression {
                        span: range_span,
                        left: Box::new(left),
                        index: Box::new(range_expr),
                    }));
                } else if self.match_token(TokenKind::DotDotEqual) {
                    let inclusive = true;
                    let end = if !self.check(TokenKind::RBracket) {
                        Some(Box::new(self.parse_expression()?))
                    } else {
                        None
                    };
                    let rbracket_span = self
                        .consume(TokenKind::RBracket, "Expected ']' after range")?
                        .span;
                    let range_span = left.span().merge(rbracket_span);
                    let range_expr = Expression::Range(crate::ast::RangeExpression {
                        start: None,
                        end,
                        inclusive,
                        span: range_span,
                    });
                    return Ok(Expression::Index(IndexExpression {
                        span: range_span,
                        left: Box::new(left),
                        index: Box::new(range_expr),
                    }));
                }

                let index = self.parse_expression()?;

                if self.match_token(TokenKind::DotDot) {
                    let inclusive = false;
                    let end = if !self.check(TokenKind::RBracket) {
                        Some(Box::new(self.parse_expression()?))
                    } else {
                        None
                    };
                    let rbracket_span = self
                        .consume(TokenKind::RBracket, "Expected ']' after range")?
                        .span;
                    let range_span = index.span().merge(rbracket_span);
                    let range_expr = Expression::Range(crate::ast::RangeExpression {
                        start: Some(Box::new(index)),
                        end,
                        inclusive,
                        span: range_span,
                    });
                    return Ok(Expression::Index(IndexExpression {
                        span: left.span().merge(rbracket_span),
                        left: Box::new(left),
                        index: Box::new(range_expr),
                    }));
                } else if self.match_token(TokenKind::DotDotEqual) {
                    let inclusive = true;
                    let end = if !self.check(TokenKind::RBracket) {
                        Some(Box::new(self.parse_expression()?))
                    } else {
                        None
                    };
                    let rbracket_span = self
                        .consume(TokenKind::RBracket, "Expected ']' after range")?
                        .span;
                    let range_span = index.span().merge(rbracket_span);
                    let range_expr = Expression::Range(crate::ast::RangeExpression {
                        start: Some(Box::new(index)),
                        end,
                        inclusive,
                        span: range_span,
                    });
                    return Ok(Expression::Index(IndexExpression {
                        span: left.span().merge(rbracket_span),
                        left: Box::new(left),
                        index: Box::new(range_expr),
                    }));
                }

                let rbracket_span = self
                    .consume(TokenKind::RBracket, "Expected ']' after index")?
                    .span;
                return Ok(Expression::Index(IndexExpression {
                    span: left.span().merge(rbracket_span),
                    left: Box::new(left),
                    index: Box::new(index),
                }));
            }
            TokenKind::PlusPlus | TokenKind::MinusMinus => {
                let (op, repl) = if token.kind == TokenKind::PlusPlus {
                    ("++", "+= 1")
                } else {
                    ("--", "-= 1")
                };
                return Err(ParseError::new(
                    ParseErrorKind::Custom(format!(
                        "'{}' is not supported: write 'x {}' instead",
                        op, repl
                    )),
                    token.span,
                ));
            }
            TokenKind::Question => {
                return Ok(Expression::Try(TryExpression {
                    span: left.span().merge(token.span),
                    expr: Box::new(left),
                }));
            }
            TokenKind::Equal
            | TokenKind::PlusEqual
            | TokenKind::MinusEqual
            | TokenKind::StarEqual
            | TokenKind::SlashEqual
            | TokenKind::PercentEqual
            | TokenKind::ShlEqual
            | TokenKind::ShrEqual
            | TokenKind::AmpEqual
            | TokenKind::PipeEqual
            | TokenKind::CaretEqual => {
                let operator = match token.kind {
                    TokenKind::Equal => AssignmentOperator::Assign,
                    TokenKind::PlusEqual => AssignmentOperator::AddAssign,
                    TokenKind::MinusEqual => AssignmentOperator::SubAssign,
                    TokenKind::StarEqual => AssignmentOperator::MulAssign,
                    TokenKind::SlashEqual => AssignmentOperator::DivAssign,
                    TokenKind::PercentEqual => AssignmentOperator::ModAssign,
                    TokenKind::ShlEqual => AssignmentOperator::ShlAssign,
                    TokenKind::ShrEqual => AssignmentOperator::ShrAssign,
                    TokenKind::AmpEqual => AssignmentOperator::AndAssign,
                    TokenKind::PipeEqual => AssignmentOperator::OrAssign,
                    TokenKind::CaretEqual => AssignmentOperator::XorAssign,
                    _ => unreachable!(),
                };
                let right = self.parse_precedence(Precedence::Assignment)?;
                let span = left.span().merge(right.span());
                return Ok(Expression::Assignment(Assignment {
                    target: Box::new(left),
                    operator,
                    value: Box::new(right),
                    span,
                }));
            }
            _ => {}
        }

        let operator = match token.kind {
            TokenKind::Plus => BinaryOperator::Add,
            TokenKind::Minus => BinaryOperator::Sub,
            TokenKind::Star => BinaryOperator::Mul,
            TokenKind::Slash => BinaryOperator::Div,
            TokenKind::Percent => BinaryOperator::Mod,
            TokenKind::EqualEqual => BinaryOperator::Equal,
            TokenKind::BangEqual => BinaryOperator::NotEqual,
            TokenKind::Greater => BinaryOperator::Greater,
            TokenKind::Less => BinaryOperator::Less,
            TokenKind::GreaterEqual => BinaryOperator::GreaterEqual,
            TokenKind::LessEqual => BinaryOperator::LessEqual,
            TokenKind::AndAnd => BinaryOperator::And,
            TokenKind::OrOr => BinaryOperator::Or,
            TokenKind::Pipe => BinaryOperator::BitOr,
            TokenKind::Caret => BinaryOperator::BitXor,
            TokenKind::Ampersand => BinaryOperator::BitAnd,
            TokenKind::Shl => BinaryOperator::Shl,
            TokenKind::Shr => BinaryOperator::Shr,
            _ => unreachable!(),
        };

        let precedence = op_precedence;
        let right = self.parse_precedence(Precedence::next(precedence))?;

        let span = left.span().merge(right.span());
        Ok(Expression::Binary(BinaryExpression {
            left: Box::new(left),
            operator,
            right: Box::new(right),
            span,
        }))
    }

    fn get_precedence(&self, kind: TokenKind) -> Precedence {
        match kind {
            TokenKind::Equal
            | TokenKind::PlusEqual
            | TokenKind::MinusEqual
            | TokenKind::StarEqual
            | TokenKind::SlashEqual
            | TokenKind::PercentEqual
            | TokenKind::ShlEqual
            | TokenKind::ShrEqual
            | TokenKind::AmpEqual
            | TokenKind::PipeEqual
            | TokenKind::CaretEqual => Precedence::Assignment,
            TokenKind::OrOr => Precedence::Or,
            TokenKind::AndAnd => Precedence::And,
            TokenKind::Pipe => Precedence::BitOr,
            TokenKind::Caret => Precedence::BitXor,
            TokenKind::Ampersand => Precedence::BitAnd,
            TokenKind::EqualEqual | TokenKind::BangEqual => Precedence::Equality,
            TokenKind::Greater | TokenKind::GreaterEqual | TokenKind::LessEqual => {
                Precedence::Comparison
            }
            TokenKind::Less => {
                if self.is_generic_arguments_followed_by_lparen(false) {
                    Precedence::Call
                } else {
                    Precedence::Comparison
                }
            }
            TokenKind::Shl | TokenKind::Shr => Precedence::Shift,
            TokenKind::Plus | TokenKind::Minus => Precedence::Term,
            TokenKind::Star | TokenKind::Slash | TokenKind::Percent => Precedence::Factor,
            TokenKind::LParen
            | TokenKind::LBracket
            | TokenKind::Dot
            | TokenKind::PlusPlus
            | TokenKind::MinusMinus
            | TokenKind::ColonColon
            | TokenKind::Colon
            | TokenKind::Question => Precedence::Call,
            _ => Precedence::None,
        }
    }

    fn lookahead_is_type_instantiation(&self) -> bool {
        let mut depth: usize = 0;
        let mut i = self.current;
        while i < self.tokens.len() {
            match self.tokens[i].kind {
                TokenKind::Less => depth += 1,
                TokenKind::Greater => {
                    if depth > 0 {
                        depth -= 1;
                        if depth == 0 {
                            if i + 1 < self.tokens.len() {
                                let next = self.tokens[i + 1].kind;
                                if next == TokenKind::LBrace {
                                    if i + 3 < self.tokens.len()
                                        && self.tokens[i + 2].kind == TokenKind::Identifier
                                        && self.tokens[i + 3].kind == TokenKind::Colon
                                    {
                                        return true;
                                    }
                                    return false;
                                }
                                if next == TokenKind::ColonColon {
                                    return true;
                                }
                            }
                            return false;
                        }
                    } else {
                        return false;
                    }
                }
                TokenKind::Shr => {
                    if depth >= 2 {
                        depth -= 2;
                    } else if depth == 1 {
                        depth = 0;
                    } else {
                        return false;
                    }
                    if depth == 0 {
                        if i + 1 < self.tokens.len() {
                            let next = self.tokens[i + 1].kind;
                            if next == TokenKind::LBrace {
                                if i + 3 < self.tokens.len()
                                    && self.tokens[i + 2].kind == TokenKind::Identifier
                                    && self.tokens[i + 3].kind == TokenKind::Colon
                                {
                                    return true;
                                }
                                return false;
                            }
                            if next == TokenKind::ColonColon {
                                return true;
                            }
                        }
                        return false;
                    }
                }
                TokenKind::Eof | TokenKind::Semicolon | TokenKind::LBrace | TokenKind::Equal => {
                    return false
                }
                _ => {}
            }
            i += 1;
        }
        false
    }

    fn is_generic_arguments_followed_by_lparen(&self, from_after_less: bool) -> bool {
        let mut depth: usize = if from_after_less { 1 } else { 0 };
        let mut i = self.current;
        while i < self.tokens.len() {
            match self.tokens[i].kind {
                TokenKind::Less => depth += 1,
                TokenKind::Greater => {
                    if depth > 0 {
                        depth -= 1;
                        if depth == 0 {
                            if i + 1 < self.tokens.len() {
                                return self.tokens[i + 1].kind == TokenKind::LParen;
                            }
                            return false;
                        }
                    } else {
                        return false;
                    }
                }
                TokenKind::Shr => {
                    if depth >= 2 {
                        depth -= 2;
                    } else if depth == 1 {
                        depth = 0;
                    } else {
                        return false;
                    }
                    if depth == 0 {
                        if i + 1 < self.tokens.len() {
                            return self.tokens[i + 1].kind == TokenKind::LParen;
                        }
                        return false;
                    }
                }
                TokenKind::Identifier
                | TokenKind::Int
                | TokenKind::Long
                | TokenKind::Short
                | TokenKind::Byte
                | TokenKind::Float
                | TokenKind::Double
                | TokenKind::Bool
                | TokenKind::CharKeyword
                | TokenKind::StringKeyword
                | TokenKind::Comma
                | TokenKind::LBracket
                | TokenKind::RBracket
                | TokenKind::Ampersand
                | TokenKind::Dot
                | TokenKind::ColonColon => {}
                _ => return false,
            }
            i += 1;
        }
        false
    }

    /// Stage 37.3 template (docs/STAGE_37_3_UI.md), the `<` already consumed:
    ///
    /// ```text
    /// element := '<' name attr* ( '/>' | '>' child* '</' name '>' )
    /// attr    := name '=' ( "text" | '{' expr '}' ) | 'on:' event '=' '{' expr '}'
    ///          | 'if' '=' '{' expr '}'            (child elements only)
    /// child   := element | "text" | '{' expr '}'
    /// ```
    ///
    /// Lowered to salivo.std.ui builder calls, so the semantic analyzer type-checks every value:
    /// `uiEl("tag")`, `uiAttr(n, "k", "v")`, `uiBind(n, "k", signal)`, `uiOn(n, "event", handler)`,
    /// `uiText(n, "text")`, `uiAdd(n, child)`, `uiAddIf(n, child, signal)`. A capitalised name is a
    /// component: `<Counter ctx={e}/>` is `uiComp(Counter, e)`.
    fn parse_template(&mut self, start: Span) -> Result<Expression<'a>, ParseError> {
        let (node, cond, _) = self.parse_template_element(start)?;
        if let Some(c) = cond {
            return Err(self.template_error(
                "'if' is only allowed on a child element".to_string(),
                c.span(),
            ));
        }
        Ok(node)
    }

    /// One element: (expression, its `if` condition, whether its closing `>` was the `>` of `><`
    /// so the next `<` is already consumed).
    #[allow(clippy::type_complexity)]
    fn parse_template_element(
        &mut self,
        start: Span,
    ) -> Result<(Expression<'a>, Option<Expression<'a>>, bool), ParseError> {
        let call = |callee: &'a str, span: Span, arguments: Vec<Expression<'a>>| {
            Expression::FunctionCall(FunctionCall {
                callee: Box::new(Expression::Identifier(Identifier { name: callee, span })),
                type_arguments: Vec::new(),
                arguments,
                span,
            })
        };
        let lit = |s: &'a str, span: Span| Expression::Literal(Literal::String(s, span));
        let (name, name_span) = self.template_name("element name")?;
        let component = name.starts_with(|c: char| c.is_ascii_uppercase());
        if !component
            && !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(self.template_error(
                format!(
                    "invalid element name '{}': use lower-case letters, digits and '-'",
                    name
                ),
                name_span,
            ));
        }
        // every builder call spans the element so far plus its new part, so no two calls share a span
        let mut span = start.merge(name_span);
        let mut node = if component {
            None
        } else {
            Some(call("uiEl", span, vec![lit(name, name_span)]))
        };
        let mut comp_ctx: Option<Expression<'a>> = None;
        let mut cond: Option<Expression<'a>> = None;
        let mut seen: Vec<&'a str> = Vec::new();
        while !(self.check(TokenKind::Slash)
            || self.check(TokenKind::Greater)
            || self.check(TokenKind::HeaderImport))
        {
            let (attr, attr_span) = self.template_name("attribute name")?;
            if seen.contains(&attr) {
                return Err(
                    self.template_error(format!("duplicate attribute '{}'", attr), attr_span)
                );
            }
            seen.push(attr);
            if !self.match_token(TokenKind::Equal) {
                return Err(self.template_error(
                    format!(
                        "attribute '{}' needs a value: {}=\"text\" or {}={{expression}}",
                        attr, attr, attr
                    ),
                    attr_span,
                ));
            }
            let braced = self.match_token(TokenKind::LBrace);
            let value = if braced {
                let e = self.parse_expression()?;
                self.consume(TokenKind::RBrace, "Expected '}' after template expression")?;
                e
            } else if self.check(TokenKind::StringLiteral) && !self.peek().lexeme.starts_with('$') {
                let t = self.advance().clone();
                lit(&t.lexeme[1..t.lexeme.len() - 1], t.span)
            } else {
                let t = self.peek().clone();
                return Err(self.template_error(
                    format!(
                        "attribute '{}' value must be \"text\" or {{expression}}",
                        attr
                    ),
                    t.span,
                ));
            };
            if component {
                if attr != "ctx" || !braced {
                    return Err(self.template_error(
                        format!("component <{}> takes only ctx={{expression}}", name),
                        attr_span,
                    ));
                }
                comp_ctx = Some(value);
                continue;
            }
            if attr == "if" {
                if !braced {
                    return Err(self
                        .template_error("if needs a signal: if={signal}".to_string(), attr_span));
                }
                cond = Some(value);
                continue;
            }
            let n = node.take().unwrap();
            span = span.merge(value.span());
            let attr_span = span;
            node = Some(if let Some(event) = attr.strip_prefix("on:") {
                if !braced {
                    return Err(self.template_error(
                        format!(
                            "event binding '{}' needs a handler: {}={{handler}}",
                            attr, attr
                        ),
                        attr_span,
                    ));
                }
                call("uiOn", attr_span, vec![n, lit(event, attr_span), value])
            } else if attr.contains(':') {
                return Err(self.template_error(
                    format!("unknown directive '{}' (only on:event is supported)", attr),
                    attr_span,
                ));
            } else if braced {
                call("uiBind", attr_span, vec![n, lit(attr, attr_span), value])
            } else {
                call("uiAttr", attr_span, vec![n, lit(attr, attr_span), value])
            });
        }
        if component {
            if !self.match_token(TokenKind::Slash) {
                return Err(self.template_error(
                    format!(
                        "component <{}> must be self-closing: <{} ctx={{...}}/>",
                        name, name
                    ),
                    name_span,
                ));
            }
            let split = self.template_close_angle()?;
            let callee = Expression::Identifier(Identifier {
                name,
                span: name_span,
            });
            let ctx = comp_ctx.unwrap_or(Expression::Literal(Literal::Integer(0, name_span)));
            let span = span.merge(self.tokens[self.current - 1].span);
            return Ok((call("uiComp", span, vec![callee, ctx]), cond, split));
        }
        if self.match_token(TokenKind::Slash) {
            let split = self.template_close_angle()?;
            return Ok((self.template_span_to_here(node.unwrap()), cond, split));
        }
        let mut pending_lt = self.template_close_angle()?;
        loop {
            if pending_lt || self.match_token(TokenKind::Less) {
                let lt_span = self.tokens[self.current - 1].span;
                if self.match_token(TokenKind::Slash) {
                    let (close, close_span) = self.template_name("closing tag name")?;
                    if close != name {
                        return Err(self.template_error(
                            format!("closing tag </{}> does not match <{}>", close, name),
                            close_span,
                        ));
                    }
                    let split = self.template_close_angle()?;
                    return Ok((self.template_span_to_here(node.unwrap()), cond, split));
                }
                let (child, child_cond, split) = self.parse_template_element(lt_span)?;
                pending_lt = split;
                let n = node.take().unwrap();
                span = span.merge(self.tokens[self.current - 1].span);
                node = Some(match child_cond {
                    Some(sig) => call("uiAddIf", span, vec![n, child, sig]),
                    None => call("uiAdd", span, vec![n, child]),
                });
            } else if self.check(TokenKind::StringLiteral) {
                let t = self.advance().clone();
                if t.lexeme.starts_with('$') {
                    return Err(self.template_error(
                        "template text cannot be interpolated; use {signal} for reactive text"
                            .to_string(),
                        t.span,
                    ));
                }
                let n = node.take().unwrap();
                span = span.merge(t.span);
                node = Some(call(
                    "uiText",
                    span,
                    vec![n, lit(&t.lexeme[1..t.lexeme.len() - 1], t.span)],
                ));
            } else if self.match_token(TokenKind::LBrace) {
                let e = self.parse_expression()?;
                self.consume(TokenKind::RBrace, "Expected '}' after template expression")?;
                let n = node.take().unwrap();
                span = span.merge(self.tokens[self.current - 1].span);
                node = Some(call("uiAdd", span, vec![n, e]));
            } else {
                let t = self.peek().clone();
                let msg = if matches!(
                    t.kind,
                    TokenKind::Eof | TokenKind::Semicolon | TokenKind::RParen | TokenKind::RBrace
                ) {
                    format!("unclosed <{}> (found {:?})", name, t.kind)
                } else {
                    format!(
                        "template text must be a \"string\" or {{expression}}, found {:?}",
                        t.kind
                    )
                };
                return Err(self.template_error(msg, t.span));
            }
        }
    }

    /// Consumes the `>` ending a tag. The lexer reads `><` (between two tags) as one header-import
    /// token: that token is consumed whole and true is returned, meaning the next `<` is consumed too.
    fn template_close_angle(&mut self) -> Result<bool, ParseError> {
        if self.match_token(TokenKind::Greater) {
            return Ok(false);
        }
        if self.match_token(TokenKind::HeaderImport) {
            return Ok(true);
        }
        let t = self.peek().clone();
        Err(self.template_error(
            format!("expected '>' to end the tag, found {:?}", t.kind),
            t.span,
        ))
    }

    /// A tag or attribute name: identifiers joined by '-' or ':' with no spaces (`aria-label`, `on:click`)
    fn template_name(&mut self, what: &str) -> Result<(&'a str, Span), ParseError> {
        if !self.template_word(self.current) {
            let t = self.peek().clone();
            return Err(
                self.template_error(format!("expected {}, found {:?}", what, t.kind), t.span)
            );
        }
        let first = self.advance().clone();
        let mut name: &'a str = first.lexeme;
        let mut span = first.span;
        while (self.check(TokenKind::Minus) || self.check(TokenKind::Colon))
            && self.current + 1 < self.tokens.len()
            && self.tokens[self.current].span.start == span.end
            && self.template_word(self.current + 1)
        {
            let sep = self.advance().lexeme;
            let part = self.advance().clone();
            // Limit: one small leaked string per joined name; the parser keeps no source buffer to
            // slice for the 'a lifetime. Bounded by the template size of one compilation.
            name = Box::leak(format!("{}{}{}", name, sep, part.lexeme).into_boxed_str());
            span = span.merge(part.span);
        }
        Ok((name, span))
    }

    /// An identifier or keyword (`for`, `type`, `if` are valid attribute names)
    fn template_word(&self, at: usize) -> bool {
        let t = &self.tokens[at];
        t.kind != TokenKind::StringLiteral
            && t.lexeme.starts_with(|c: char| c.is_ascii_alphabetic())
    }

    /// Extends the outermost builder call over the element's closing tag, so its span is exactly
    /// the template source (the formatter prints that text back unchanged)
    fn template_span_to_here(&self, mut node: Expression<'a>) -> Expression<'a> {
        if let Expression::FunctionCall(c) = &mut node {
            let last = self.tokens[self.current - 1].span;
            c.span = c.span.merge(Span {
                end: last.start + 1,
                ..last
            });
        }
        node
    }

    fn template_error(&self, msg: String, span: Span) -> ParseError {
        ParseError::new(ParseErrorKind::Custom(format!("template: {}", msg)), span)
    }

    fn lookahead_is_struct_construction(&self) -> bool {
        let i = self.current;
        if i < self.tokens.len() && self.tokens[i].kind == TokenKind::LBrace {
            if i + 1 < self.tokens.len() && self.tokens[i + 1].kind == TokenKind::RBrace {
                return true;
            }
            if i + 2 < self.tokens.len()
                && self.tokens[i + 1].kind == TokenKind::Identifier
                && self.tokens[i + 2].kind == TokenKind::Colon
            {
                return true;
            }
        }
        false
    }

    fn parse_struct_construction(
        &mut self,
        target_type: Type<'a>,
    ) -> Result<Expression<'a>, ParseError> {
        let mut fields = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.is_at_end() {
            let field_name_tok = self
                .consume(TokenKind::Identifier, "Expected struct field name")?
                .clone();
            self.consume(TokenKind::Colon, "Expected ':' after field name")?;
            let value = self.parse_expression()?;
            fields.push(StructFieldInit {
                name: field_name_tok.lexeme,
                value,
                span: field_name_tok.span,
            });
            self.match_token(TokenKind::Comma);
        }
        let end_span = self
            .consume(TokenKind::RBrace, "Expected '}' after struct fields")?
            .span;
        Ok(Expression::StructConstruction(StructConstruction {
            span: target_type.span.merge(end_span),
            target_type,
            fields,
        }))
    }

    fn parse_enum_construction(
        &mut self,
        target_type: Type<'a>,
        variant_name: &'a str,
        start_span: Span,
    ) -> Result<Expression<'a>, ParseError> {
        let mut payload = None;
        let mut end_span = target_type.span;

        if self.match_token(TokenKind::LParen) {
            let mut args = Vec::new();
            if !self.check(TokenKind::RParen) {
                loop {
                    args.push(self.parse_expression()?);
                    if !self.match_token(TokenKind::Comma) {
                        break;
                    }
                }
            }
            end_span = self
                .consume(TokenKind::RParen, "Expected ')' after enum variant payload")?
                .span;
            payload = Some(crate::ast::VariantConstructionPayload::Tuple(args));
        } else if self.match_token(TokenKind::LBrace) {
            let mut fields = Vec::new();
            while !self.check(TokenKind::RBrace) && !self.is_at_end() {
                let name = self
                    .consume(TokenKind::Identifier, "Expected field name")?
                    .clone();
                self.consume(TokenKind::Colon, "Expected ':' after field name")?;
                let value = self.parse_expression()?;
                fields.push(crate::ast::StructFieldInit {
                    name: name.lexeme,
                    value,
                    span: name.span,
                });
                self.match_token(TokenKind::Comma);
            }
            end_span = self
                .consume(
                    TokenKind::RBrace,
                    "Expected '}' after struct variant payload",
                )?
                .span;
            payload = Some(crate::ast::VariantConstructionPayload::Struct(fields));
        }

        Ok(Expression::EnumConstruction(EnumConstruction {
            span: start_span.merge(end_span),
            target_type,
            variant_name,
            payload,
        }))
    }

    // --- Helper Methods ---

    fn match_token(&mut self, kind: TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn check(&self, kind: TokenKind) -> bool {
        if self.is_at_end() {
            return false;
        }
        self.peek().kind == kind
    }

    fn advance(&mut self) -> &Token<'a> {
        if !self.is_at_end() {
            self.current += 1;
        }
        self.previous()
    }

    fn is_at_end(&self) -> bool {
        self.peek().kind == TokenKind::Eof
    }

    fn peek(&self) -> &Token<'a> {
        &self.tokens[self.current]
    }

    fn peek_next(&self) -> Option<&Token<'a>> {
        if self.current + 1 < self.tokens.len() {
            Some(&self.tokens[self.current + 1])
        } else {
            None
        }
    }

    fn previous(&self) -> &Token<'a> {
        if self.current == 0 {
            &self.tokens[0]
        } else {
            &self.tokens[self.current - 1]
        }
    }

    fn check_closing_angle_bracket(&self) -> bool {
        self.check(TokenKind::Greater) || self.check(TokenKind::Shr)
    }

    fn consume_closing_angle_bracket(&mut self, _message: &str) -> Result<Span, ParseError> {
        if self.check(TokenKind::Greater) {
            let tok = self.advance().clone();
            Ok(tok.span)
        } else if self.check(TokenKind::Shr) {
            let shr_tok = self.tokens[self.current].clone();
            let half_len = (shr_tok.span.end - shr_tok.span.start) / 2;
            let first_span = Span {
                start: shr_tok.span.start,
                end: shr_tok.span.start + half_len,
                line: shr_tok.span.line,
                column: shr_tok.span.column,
            };
            let second_span = Span {
                start: shr_tok.span.start + half_len,
                end: shr_tok.span.end,
                line: shr_tok.span.line,
                column: shr_tok.span.column + half_len,
            };
            self.tokens[self.current] = Token {
                kind: TokenKind::Greater,
                lexeme: ">",
                span: second_span,
            };
            Ok(first_span)
        } else {
            let token = self.peek();
            Err(ParseError::new(
                ParseErrorKind::UnexpectedToken {
                    expected: "Greater".to_string(),
                    found: format!("{:?}", token.kind),
                },
                token.span,
            ))
        }
    }

    fn consume(&mut self, kind: TokenKind, _message: &str) -> Result<&Token<'a>, ParseError> {
        if self.check(kind) {
            return Ok(self.advance());
        }
        let token = self.peek();
        Err(ParseError::new(
            ParseErrorKind::UnexpectedToken {
                expected: format!("{:?}", kind),
                found: format!("{:?}", token.kind),
            },
            token.span,
        ))
    }

    fn consume_identifier(&mut self, message: &str) -> Result<&Token<'a>, ParseError> {
        if self.check(TokenKind::Identifier) || self.check_type_keyword() {
            return Ok(self.advance());
        }
        self.consume(TokenKind::Identifier, message)
    }

    fn synchronize(&mut self) {
        self.advance();
        while !self.is_at_end() {
            if self.previous().kind == TokenKind::Semicolon {
                return;
            }
            match self.peek().kind {
                TokenKind::Func
                | TokenKind::Let
                | TokenKind::Const
                | TokenKind::Struct
                | TokenKind::Enum
                | TokenKind::If
                | TokenKind::While
                | TokenKind::For
                | TokenKind::Return => return,
                _ => {}
            }
            self.advance();
        }
    }

    fn parse_match_expression(&mut self, start_span: Span) -> Result<Expression<'a>, ParseError> {
        let target = Box::new(self.parse_expression()?);
        self.consume(TokenKind::LBrace, "Expected '{' after match target")?;

        let mut arms = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.is_at_end() {
            let pattern = self.parse_pattern()?;

            let mut guard = None;
            if self.match_token(TokenKind::If) {
                guard = Some(self.parse_expression()?);
            }

            self.consume(TokenKind::FatArrow, "Expected '=>' after pattern")?;
            let is_block_arm = self.check(TokenKind::LBrace);
            let expression = if is_block_arm {
                self.advance(); // parse_block starts after the '{'
                let block = self.parse_block()?;
                Expression::Block(BlockExpression {
                    span: block.span,
                    block,
                })
            } else {
                self.parse_expression()?
            };

            let arm_span = pattern.span().merge(expression.span());
            arms.push(MatchArm {
                pattern,
                guard,
                expression,
                span: arm_span,
            });

            if self.check(TokenKind::Comma) {
                self.advance();
            } else if !self.check(TokenKind::RBrace) && !is_block_arm {
                return Err(ParseError::new(
                    ParseErrorKind::UnexpectedToken {
                        expected: "',' or '}' after match arm".to_string(),
                        found: format!("{:?}", self.peek().kind),
                    },
                    self.previous().span,
                ));
            }
        }

        let rbrace = self.consume(TokenKind::RBrace, "Expected '}' at end of match expression")?;
        Ok(Expression::Match(MatchExpression {
            target,
            arms,
            span: start_span.merge(rbrace.span),
        }))
    }

    fn parse_pattern(&mut self) -> Result<Pattern<'a>, ParseError> {
        self.parse_with_depth(|this| this.parse_pattern_inner())
    }

    fn parse_pattern_inner(&mut self) -> Result<Pattern<'a>, ParseError> {
        let mut patterns = Vec::new();
        let start_span = self.peek().span;

        patterns.push(self.parse_single_pattern()?);

        while self.match_token(TokenKind::Pipe) {
            patterns.push(self.parse_single_pattern()?);
        }

        if patterns.len() == 1 {
            Ok(patterns.pop().unwrap())
        } else {
            let end_span = patterns.last().unwrap().span();
            let span = start_span.merge(end_span);
            Ok(Pattern::Or(patterns, span))
        }
    }

    fn parse_single_pattern(&mut self) -> Result<Pattern<'a>, ParseError> {
        let base = self.parse_base_pattern()?;

        if self.match_token(TokenKind::DotDot) {
            let end = self.parse_base_pattern()?;
            let span = base.span().merge(end.span());
            Ok(Pattern::Range(crate::ast::RangePattern {
                start: Box::new(base),
                end: Box::new(end),
                inclusive: false,
                span,
            }))
        } else if self.match_token(TokenKind::DotDotEqual) {
            let end = self.parse_base_pattern()?;
            let span = base.span().merge(end.span());
            Ok(Pattern::Range(crate::ast::RangePattern {
                start: Box::new(base),
                end: Box::new(end),
                inclusive: true,
                span,
            }))
        } else {
            Ok(base)
        }
    }

    fn parse_base_pattern(&mut self) -> Result<Pattern<'a>, ParseError> {
        if self.match_token(TokenKind::Underscore) {
            return Ok(Pattern::Wildcard(self.previous().span));
        }

        let mut is_negative = false;
        let mut start_span = self.peek().span;
        if self.match_token(TokenKind::Minus) {
            is_negative = true;
            start_span = self.previous().span;
        }

        let next = self.peek().clone();
        match next.kind {
            TokenKind::Integer => {
                self.advance();
                let mut val = parse_int_literal(next.lexeme);
                if is_negative {
                    val = if is_i64_min_magnitude(next.lexeme) {
                        i64::MIN
                    } else {
                        -val
                    };
                }
                Ok(Pattern::Literal(Literal::Integer(
                    val,
                    start_span.merge(next.span),
                )))
            }
            TokenKind::FloatLiteral => {
                self.advance();
                let mut val = parse_float_literal(next.lexeme);
                if is_negative {
                    val = -val;
                }
                Ok(Pattern::Literal(Literal::Float(
                    val,
                    start_span.merge(next.span),
                )))
            }
            TokenKind::StringLiteral => {
                if is_negative {
                    return Err(ParseError::new(
                        ParseErrorKind::UnexpectedToken {
                            expected: "number".to_string(),
                            found: "string".to_string(),
                        },
                        next.span,
                    ));
                }
                self.advance();
                let s = &next.lexeme[1..next.lexeme.len() - 1];
                Ok(Pattern::Literal(Literal::String(
                    s,
                    start_span.merge(next.span),
                )))
            }
            TokenKind::Character => {
                if is_negative {
                    return Err(ParseError::new(
                        ParseErrorKind::UnexpectedToken {
                            expected: "number".to_string(),
                            found: "character".to_string(),
                        },
                        next.span,
                    ));
                }
                self.advance();
                let c = parse_char_literal(next.lexeme);
                Ok(Pattern::Literal(Literal::Character(
                    c,
                    start_span.merge(next.span),
                )))
            }
            TokenKind::True => {
                if is_negative {
                    return Err(ParseError::new(
                        ParseErrorKind::UnexpectedToken {
                            expected: "number".to_string(),
                            found: "true".to_string(),
                        },
                        next.span,
                    ));
                }
                self.advance();
                Ok(Pattern::Literal(Literal::Boolean(true, next.span)))
            }
            TokenKind::False => {
                if is_negative {
                    return Err(ParseError::new(
                        ParseErrorKind::UnexpectedToken {
                            expected: "number".to_string(),
                            found: "false".to_string(),
                        },
                        next.span,
                    ));
                }
                self.advance();
                Ok(Pattern::Literal(Literal::Boolean(false, next.span)))
            }
            TokenKind::LParen => {
                if is_negative {
                    return Err(ParseError::new(
                        ParseErrorKind::UnexpectedToken {
                            expected: "number".to_string(),
                            found: "(".to_string(),
                        },
                        next.span,
                    ));
                }
                self.advance();
                let start_span = next.span;
                let mut elements = Vec::new();
                if !self.check(TokenKind::RParen) {
                    loop {
                        elements.push(self.parse_pattern()?);
                        if !self.match_token(TokenKind::Comma) {
                            break;
                        }
                    }
                }
                let rparen = self.consume(TokenKind::RParen, "Expected ')' after tuple pattern")?;
                Ok(Pattern::Tuple(TuplePattern {
                    elements,
                    span: start_span.merge(rparen.span),
                }))
            }
            TokenKind::Identifier => {
                if is_negative {
                    return Err(ParseError::new(
                        ParseErrorKind::UnexpectedToken {
                            expected: "number".to_string(),
                            found: "identifier".to_string(),
                        },
                        next.span,
                    ));
                }
                let id_tok = self.consume(TokenKind::Identifier, "Expected identifier")?;
                let id = Identifier {
                    name: id_tok.lexeme,
                    span: id_tok.span,
                };

                // Could be an enum variant: `Enum::Variant` or `Enum::Variant(payload)`
                if self.match_token(TokenKind::ColonColon) {
                    let variant_tok =
                        self.consume(TokenKind::Identifier, "Expected variant name")?;
                    let variant_id = Identifier {
                        name: variant_tok.lexeme,
                        span: variant_tok.span,
                    };
                    let mut payload = None;
                    let mut end_span = variant_id.span;

                    if self.match_token(TokenKind::LParen) {
                        let mut elements = Vec::new();
                        if !self.check(TokenKind::RParen) {
                            loop {
                                elements.push(self.parse_pattern()?);
                                if !self.match_token(TokenKind::Comma) {
                                    break;
                                }
                            }
                        }
                        let rparen = self.consume(
                            TokenKind::RParen,
                            "Expected ')' after enum payload pattern",
                        )?;
                        end_span = rparen.span;

                        if elements.len() == 1 {
                            payload = Some(Box::new(elements.into_iter().next().unwrap()));
                        } else {
                            let tuple_span = variant_id.span.merge(end_span);
                            payload = Some(Box::new(Pattern::Tuple(crate::ast::TuplePattern {
                                elements,
                                span: tuple_span,
                            })));
                        }
                    } else if self.match_token(TokenKind::LBrace) {
                        let mut fields = Vec::new();
                        let mut has_rest = false;
                        if !self.check(TokenKind::RBrace) {
                            loop {
                                if self.match_token(TokenKind::Dot) {
                                    self.consume(
                                        TokenKind::Dot,
                                        "Expected '..' for struct pattern rest",
                                    )?;
                                    has_rest = true;
                                    break;
                                }
                                let field_name_tok = self
                                    .consume(TokenKind::Identifier, "Expected field name")?
                                    .clone();
                                let field_name = field_name_tok.lexeme;
                                let mut pattern = None;
                                if self.match_token(TokenKind::Colon) {
                                    pattern = Some(self.parse_pattern()?);
                                }
                                fields.push(crate::ast::StructPatternField {
                                    field_name,
                                    pattern,
                                    span: field_name_tok.span,
                                });
                                if !self.match_token(TokenKind::Comma) {
                                    break;
                                }
                            }
                        }
                        let rbrace = self.consume(
                            TokenKind::RBrace,
                            "Expected '}' after enum struct payload pattern",
                        )?;
                        end_span = rbrace.span;
                        payload = Some(Box::new(Pattern::Struct(crate::ast::StructPattern {
                            struct_name: variant_id.name,
                            fields,
                            has_rest,
                            span: variant_id.span.merge(end_span),
                        })));
                    }

                    return Ok(Pattern::Enum(EnumPattern {
                        enum_name: Some(id.name),
                        variant_name: variant_id.name,
                        payload,
                        span: id.span.merge(end_span),
                    }));
                }

                // Could be struct pattern: `Point { x, y }`
                if self.match_token(TokenKind::LBrace) {
                    let mut fields = Vec::new();
                    let mut has_rest = false;

                    if !self.check(TokenKind::RBrace) {
                        loop {
                            if self.match_token(TokenKind::Dot) {
                                self.consume(
                                    TokenKind::Dot,
                                    "Expected '..' for struct pattern rest",
                                )?;
                                has_rest = true;
                                break;
                            }

                            let field_tok =
                                self.consume(TokenKind::Identifier, "Expected field name")?;
                            let field_id = Identifier {
                                name: field_tok.lexeme,
                                span: field_tok.span,
                            };
                            let mut field_pattern = None;
                            if self.match_token(TokenKind::Colon) {
                                field_pattern = Some(self.parse_pattern()?);
                            }

                            let field_span = if let Some(ref p) = field_pattern {
                                field_id.span.merge(p.span())
                            } else {
                                field_id.span
                            };
                            fields.push(StructPatternField {
                                field_name: field_id.name,
                                pattern: field_pattern,
                                span: field_span,
                            });

                            if !self.match_token(TokenKind::Comma) {
                                break;
                            }
                        }
                    }

                    let rbrace =
                        self.consume(TokenKind::RBrace, "Expected '}' after struct pattern")?;
                    return Ok(Pattern::Struct(StructPattern {
                        struct_name: id.name,
                        fields,
                        has_rest,
                        span: id.span.merge(rbrace.span),
                    }));
                }

                // Could be enum variant without enum name `Ok(x)` or `None` (resolved later)
                if self.match_token(TokenKind::LParen) {
                    let payload = Some(Box::new(self.parse_pattern()?));
                    let rparen =
                        self.consume(TokenKind::RParen, "Expected ')' after enum payload pattern")?;
                    return Ok(Pattern::Enum(EnumPattern {
                        enum_name: None,
                        variant_name: id.name,
                        payload,
                        span: id.span.merge(rparen.span),
                    }));
                }

                // Just an identifier binding (or a parameterless variant, resolved in semantic analysis)
                Ok(Pattern::Identifier(id))
            }
            _ => Err(ParseError::new(
                ParseErrorKind::UnexpectedToken {
                    expected: "pattern".to_string(),
                    found: format!("{:?}", next.kind),
                },
                next.span,
            )),
        }
    }

    fn try_desugar_interpolated_string(
        &mut self,
        s: &'a str,
        span: Span,
    ) -> Option<Expression<'a>> {
        let has_brace_escape = s.contains("{{") || s.contains("}}");
        if (!s.contains('{') || !s.contains('}')) && !has_brace_escape {
            return None;
        }

        let mut segments: Vec<FormatSegment<'a>> = Vec::new();
        let mut curr_literal_start = 0;
        let bytes = s.as_bytes();
        let len = bytes.len();
        let mut i = 0;

        while i < len {
            if bytes[i] == b'\\' && i + 1 < len && bytes[i + 1] == b'{' {
                i += 2;
                continue;
            }
            // `{{` and `}}` are literal braces: the first one ends the literal part, the second is skipped
            if (bytes[i] == b'{' || bytes[i] == b'}') && i + 1 < len && bytes[i + 1] == bytes[i] {
                if i + 1 > curr_literal_start {
                    segments.push(FormatSegment::Literal(&s[curr_literal_start..i + 1]));
                }
                i += 2;
                curr_literal_start = i;
                continue;
            }
            if bytes[i] == b'{' {
                if i + 1 < len && bytes[i + 1] == b'\\' {
                    i += 1;
                    continue;
                }
                if let Some(close_rel) = find_interpolation_close(&s[i + 1..]) {
                    let close_idx = i + 1 + close_rel;
                    let expr_str = s[i + 1..close_idx].trim();
                    if !expr_str.is_empty() {
                        if i > curr_literal_start || segments.is_empty() {
                            let literal_part = &s[curr_literal_start..i];
                            segments.push(FormatSegment::Literal(literal_part));
                        }

                        let parts: Vec<&'a str> = split_interpolation_modifiers(expr_str);
                        let base_str = parts[0];

                        let base_span = Span {
                            start: span.start + 200000 + i * 10,
                            end: span.start + 200000 + i * 10 + 1,
                            line: span.line,
                            column: span.column + i,
                        };

                        let mut inner_expr =
                            if let Some(lit) = interpolation_number_literal(base_str, base_span) {
                                // `{5}`, `{1_000}`, `{2.5}`
                                lit
                            } else if base_str.chars().all(|c| c.is_alphanumeric() || c == '_') {
                                Expression::Identifier(Identifier {
                                    name: base_str,
                                    span: base_span,
                                })
                            } else if base_str.contains('.')
                                && base_str.split('.').all(|part| {
                                    part.chars().all(|c| c.is_alphanumeric() || c == '_')
                                })
                            {
                                let dot_parts: Vec<&'a str> = base_str.split('.').collect();
                                let mut obj = Expression::Identifier(Identifier {
                                    name: dot_parts[0],
                                    span: base_span,
                                });
                                for member in &dot_parts[1..] {
                                    obj = Expression::MemberAccess(MemberAccess {
                                        object: Box::new(obj),
                                        member,
                                        span: base_span,
                                    });
                                }
                                obj
                            } else if let Some(e) = parse_interpolation_hole(base_str, span, i) {
                                // any other expression: `{a + 1}`, `{f(x)}`, `{(after - before) / n}`
                                e
                            } else {
                                Expression::Identifier(Identifier {
                                    name: base_str,
                                    span: base_span,
                                })
                            };

                        for (mod_idx, &modifier) in parts.iter().enumerate().skip(1) {
                            let mod_span = Span {
                                start: span.start + 300000 + i * 100 + mod_idx * 10,
                                end: span.start + 300000 + i * 100 + mod_idx * 10 + 1,
                                line: span.line,
                                column: span.column + i + mod_idx,
                            };
                            if modifier.starts_with("slice(") && modifier.ends_with(')') {
                                let inside = &modifier["slice(".len()..modifier.len() - 1];
                                let subparts: Vec<&str> =
                                    inside.split(',').map(|s| s.trim()).collect();
                                if subparts.len() == 2 {
                                    let start_val: i64 = subparts[0].parse().unwrap_or(0);
                                    let end_val: i64 = subparts[1].parse().unwrap_or(0);
                                    let start_expr =
                                        Expression::Literal(Literal::Integer(start_val, mod_span));
                                    let end_expr =
                                        Expression::Literal(Literal::Integer(end_val, mod_span));
                                    let callee = Expression::Identifier(Identifier {
                                        name: "slice",
                                        span: mod_span,
                                    });
                                    inner_expr = Expression::FunctionCall(FunctionCall {
                                        span: mod_span,
                                        callee: Box::new(callee),
                                        type_arguments: Vec::new(),
                                        arguments: vec![inner_expr, start_expr, end_expr],
                                    });
                                    continue;
                                }
                            }
                            let fn_name = match modifier {
                                "int" => "strint",
                                "float" => "strfloat",
                                "str" => "intstr",
                                "len" => "len",
                                "trim" => "trim",
                                "upper" => "upper",
                                "lower" => "lower",
                                other => other,
                            };
                            let callee = Expression::Identifier(Identifier {
                                name: fn_name,
                                span: mod_span,
                            });
                            inner_expr = Expression::FunctionCall(FunctionCall {
                                span: mod_span,
                                callee: Box::new(callee),
                                type_arguments: Vec::new(),
                                arguments: vec![inner_expr],
                            });
                        }

                        segments.push(FormatSegment::Expression(Box::new(inner_expr)));
                        i = close_idx + 1;
                        curr_literal_start = i;
                        continue;
                    }
                }
            }
            i += 1;
        }

        if segments.len() <= 1 && !has_brace_escape {
            return None;
        }

        if curr_literal_start < len {
            let literal_part = &s[curr_literal_start..len];
            segments.push(FormatSegment::Literal(literal_part));
        }

        Some(Expression::Format(FormatExpression { segments, span }))
    }

    fn desugar_format_macro(
        &mut self,
        arguments: Vec<Expression<'a>>,
        span: Span,
    ) -> Result<Expression<'a>, ParseError> {
        if arguments.is_empty() {
            return Err(ParseError::new(
                ParseErrorKind::FormatArgumentMismatch {
                    expected: 1,
                    found: 0,
                },
                span,
            ));
        }

        let fmt_expr = &arguments[0];
        let fmt_str = match fmt_expr {
            Expression::Literal(Literal::String(s, _)) => *s,
            _ => {
                if arguments.len() == 1 {
                    return Ok(arguments.into_iter().next().unwrap());
                }
                return Err(ParseError::new(
                    ParseErrorKind::InvalidFormatString(
                        "First argument to format! must be a string literal".to_string(),
                    ),
                    span,
                ));
            }
        };

        let arg_exprs = &arguments[1..];
        let mut segments: Vec<FormatSegment<'a>> = Vec::new();
        let bytes = fmt_str.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        let mut curr_lit_start = 0;
        let mut placeholder_count = 0;

        while i < len {
            if bytes[i] == b'{' {
                // Escaped {{
                if i + 1 < len && bytes[i + 1] == b'{' {
                    if i > curr_lit_start {
                        let lit_part = &fmt_str[curr_lit_start..i];
                        segments.push(FormatSegment::Literal(lit_part));
                    }
                    segments.push(FormatSegment::Literal("{"));
                    i += 2;
                    curr_lit_start = i;
                    continue;
                }

                // Check for closing }
                if let Some(close_rel) = fmt_str[i + 1..].find('}') {
                    let close_idx = i + 1 + close_rel;
                    let specifier = fmt_str[i + 1..close_idx].trim();

                    let is_display = specifier.is_empty();
                    let is_debug = specifier == ":?";

                    if !is_display && !is_debug {
                        return Err(ParseError::new(
                            ParseErrorKind::InvalidFormatString(format!(
                                "Unknown format placeholder '{{{}}}'",
                                specifier
                            )),
                            span,
                        ));
                    }

                    if i > curr_lit_start {
                        let lit_part = &fmt_str[curr_lit_start..i];
                        segments.push(FormatSegment::Literal(lit_part));
                    }

                    if placeholder_count >= arg_exprs.len() {
                        return Err(ParseError::new(
                            ParseErrorKind::FormatArgumentMismatch {
                                expected: placeholder_count + 1,
                                found: arg_exprs.len(),
                            },
                            span,
                        ));
                    }

                    let arg = arg_exprs[placeholder_count].clone();
                    placeholder_count += 1;

                    if is_debug {
                        segments.push(FormatSegment::DebugExpression(Box::new(arg)));
                    } else {
                        segments.push(FormatSegment::Expression(Box::new(arg)));
                    }
                    i = close_idx + 1;
                    curr_lit_start = i;
                    continue;
                } else {
                    return Err(ParseError::new(
                        ParseErrorKind::InvalidFormatString(
                            "Unmatched '{' in format string".to_string(),
                        ),
                        span,
                    ));
                }
            } else if bytes[i] == b'}' {
                // Escaped }}
                if i + 1 < len && bytes[i + 1] == b'}' {
                    if i > curr_lit_start {
                        let lit_part = &fmt_str[curr_lit_start..i];
                        segments.push(FormatSegment::Literal(lit_part));
                    }
                    segments.push(FormatSegment::Literal("}"));
                    i += 2;
                    curr_lit_start = i;
                    continue;
                } else {
                    return Err(ParseError::new(
                        ParseErrorKind::InvalidFormatString(
                            "Unmatched '}' in format string".to_string(),
                        ),
                        span,
                    ));
                }
            }
            i += 1;
        }

        if curr_lit_start < len {
            let lit_part = &fmt_str[curr_lit_start..len];
            segments.push(FormatSegment::Literal(lit_part));
        }

        if placeholder_count != arg_exprs.len() {
            return Err(ParseError::new(
                ParseErrorKind::FormatArgumentMismatch {
                    expected: placeholder_count,
                    found: arg_exprs.len(),
                },
                span,
            ));
        }

        if segments.is_empty() {
            return Ok(Expression::Literal(Literal::String("", span)));
        }

        Ok(Expression::Format(FormatExpression { segments, span }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Precedence {
    None,
    Assignment, // = += -= *= /= %=
    Or,         // ||
    And,        // &&
    BitOr,      // |
    BitXor,     // ^
    BitAnd,     // &
    Equality,   // == !=
    Comparison, // < > <= >=
    Shift,      // << >>
    Term,       // + -
    Factor,     // * / %
    Unary,      // ! - ~
    Call,       // . ()
    Primary,
}

impl Precedence {
    fn next(self) -> Self {
        match self {
            Precedence::None => Precedence::Assignment,
            Precedence::Assignment => Precedence::Or,
            Precedence::Or => Precedence::And,
            Precedence::And => Precedence::BitOr,
            Precedence::BitOr => Precedence::BitXor,
            Precedence::BitXor => Precedence::BitAnd,
            Precedence::BitAnd => Precedence::Equality,
            Precedence::Equality => Precedence::Comparison,
            Precedence::Comparison => Precedence::Shift,
            Precedence::Shift => Precedence::Term,
            Precedence::Term => Precedence::Factor,
            Precedence::Factor => Precedence::Unary,
            Precedence::Unary => Precedence::Call,
            Precedence::Call => Precedence::Primary,
            Precedence::Primary => Precedence::Primary,
        }
    }
}

fn get_statement_span(stmt: &Statement) -> Span {
    match stmt {
        Statement::Function(f) => f.span,
        Statement::VariableDeclaration(v) => v.span,
        Statement::ConstantDeclaration(c) => c.span,
        Statement::StructDeclaration(s) => s.span,
        Statement::EnumDeclaration(e) => e.span,
        Statement::TypeAliasDeclaration(t) => t.span,
        Statement::TraitDeclaration(t) => t.span,
        Statement::ImplDeclaration(i) => i.span,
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

fn parse_int_literal(lexeme: &str) -> i64 {
    let clean: String = lexeme.chars().filter(|&c| c != '_').collect();
    if clean.starts_with("0x") || clean.starts_with("0X") {
        i64::from_str_radix(&clean[2..], 16).unwrap_or(0)
    } else if clean.starts_with("0b") || clean.starts_with("0B") {
        i64::from_str_radix(&clean[2..], 2).unwrap_or(0)
    } else if clean.starts_with("0o") || clean.starts_with("0O") {
        i64::from_str_radix(&clean[2..], 8).unwrap_or(0)
    } else {
        clean.parse().unwrap_or(0)
    }
}

/// True for an integer literal whose value is 2^63: too large for i64, but `-` before it is i64::MIN
fn is_i64_min_magnitude(lexeme: &str) -> bool {
    let clean: String = lexeme.chars().filter(|&c| c != '_').collect();
    let (digits, radix) = if clean.starts_with("0x") || clean.starts_with("0X") {
        (&clean[2..], 16)
    } else if clean.starts_with("0b") || clean.starts_with("0B") {
        (&clean[2..], 2)
    } else if clean.starts_with("0o") || clean.starts_with("0O") {
        (&clean[2..], 8)
    } else {
        (&clean[..], 10)
    };
    u64::from_str_radix(digits, radix) == Ok(1u64 << 63)
}

pub fn parse_float_literal(lexeme: &str) -> f64 {
    let clean: String = lexeme.chars().filter(|&c| c != '_').collect();
    clean.parse().unwrap_or(0.0)
}

fn parse_char_literal(lexeme: &str) -> char {
    if lexeme.len() < 2 {
        return ' ';
    }
    let inner = &lexeme[1..lexeme.len() - 1];
    if inner.starts_with('\\') {
        match inner.chars().nth(1) {
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            Some('\\') => '\\',
            Some('\'') => '\'',
            Some('"') => '"',
            Some('0') => '\0',
            Some(other) => other,
            None => '\\',
        }
    } else {
        inner.chars().next().unwrap_or(' ')
    }
}

/// Offset in `s` (the text after a `{`) of the `}` that closes the hole: braces nest, string literals
/// (`"a}"`) are skipped whole.
fn find_interpolation_close(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'{' => depth += 1,
            b'}' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// A number written in an interpolation hole (`{5}`, `{1_000}`, `{2.5}`) is a literal, not a name
fn interpolation_number_literal<'a>(text: &str, span: Span) -> Option<Expression<'a>> {
    let first = text.chars().next()?;
    if !first.is_ascii_digit() {
        return None;
    }
    let is_hex = text.starts_with("0x") || text.starts_with("0X");
    if text.contains('.') || (!is_hex && (text.contains('e') || text.contains('E'))) {
        let v: f64 = text.replace('_', "").parse().ok()?;
        return Some(Expression::Literal(Literal::Float(v, span)));
    }
    if !text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some(Expression::Literal(Literal::Integer(
        parse_int_literal(text),
        span,
    )))
}

/// Splits an interpolation hole into its expression and `:modifier` parts on single colons outside
/// brackets, so `Color::Red` and `f(a, b)` stay whole
fn split_interpolation_modifiers(hole: &str) -> Vec<&str> {
    let bytes = hole.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'<' => depth += 1,
            b')' | b']' | b'>' => depth -= 1,
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b':' if i + 1 < bytes.len() && bytes[i + 1] == b':' => {
                i += 2;
                continue;
            }
            b':' if depth <= 0 => {
                parts.push(hole[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(hole[start..].trim());
    parts
}

/// Parses an interpolation hole that is not a plain name as an expression. Its spans are moved into a
/// range no source position reaches ((1 << 40) + string start << 20 + hole offset << 8), because
/// semantic types are looked up by span. None (the caller keeps its old behaviour) when the hole
/// does not lex, does not parse as one whole expression, or is too long for the reserved range.
fn parse_interpolation_hole<'a>(src: &'a str, span: Span, i: usize) -> Option<Expression<'a>> {
    if src.len() >= 256 || i >= 4096 {
        return None;
    }
    let mut tokens = crate::lexer::core::Lexer::new(src).lex().ok()?;
    let base = (1usize << 40) + (span.start << 20) + (i << 8);
    for t in tokens.iter_mut() {
        t.span = Span {
            start: base + t.span.start,
            end: base + t.span.end,
            line: span.line,
            column: span.column + i + t.span.column,
        };
    }
    let mut p = Parser::new(tokens);
    let e = p.parse_expression().ok()?;
    if !p.is_at_end() {
        return None;
    }
    Some(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::core::Lexer;

    fn parse(source: &str) -> Program<'_> {
        let lexer = Lexer::new(source);
        let tokens = lexer.lex().unwrap();
        let mut parser = Parser::new(tokens);
        parser.parse().expect("Failed to parse")
    }

    /// Compact text of a lowered template: calls, identifiers and string literals
    fn lowered(e: &Expression) -> String {
        match e {
            Expression::FunctionCall(c) => format!(
                "{}({})",
                lowered(&c.callee),
                c.arguments
                    .iter()
                    .map(lowered)
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Expression::Identifier(i) => i.name.to_string(),
            Expression::Literal(Literal::String(s, _)) => s.to_string(),
            Expression::Literal(Literal::Integer(v, _)) => v.to_string(),
            other => format!("{:?}", other),
        }
    }

    fn template_init(src: &str) -> String {
        let program = parse(src);
        match &program.modules[0].statements[0] {
            Statement::VariableDeclaration(v) => lowered(v.initializer.as_ref().unwrap()),
            _ => panic!("expected a let"),
        }
    }

    #[test]
    fn test_template_lowering() {
        // `><` between tags is one lexer token; `aria-label`, `on:click` and `for` are names
        assert_eq!(
            template_init(r#"let v = <div class="a" aria-label="L"><b on:click={h}>"x"</b>{s}<p if={s}/><Card ctx={1}/><label for="i"></label></div>;"#),
            "uiAdd(uiAdd(uiAddIf(uiAdd(uiAdd(uiAttr(uiAttr(uiEl(div),class,a),aria-label,L),uiText(uiOn(uiEl(b),click,h),x)),s),uiEl(p),s),uiComp(Card,1)),uiAttr(uiEl(label),for,i))"
        );
        assert_eq!(
            template_init(r#"let v = <span title={t}/>;"#),
            "uiBind(uiEl(span),title,t)"
        );
    }

    #[test]
    fn test_template_errors() {
        for (src, msg) in [
            (r#"let v = <div></span>;"#, "does not match"),
            (r#"let v = <div>"x";"#, "unclosed <div>"),
            (r#"let v = <p id="a" id="b"/>;"#, "duplicate attribute"),
            (r#"let v = <p bind:x={y}/>;"#, "unknown directive"),
            (r#"let v = <p if={s}/>;"#, "only allowed on a child"),
            (r#"let v = <p>hello</p>;"#, "template text must be a"),
        ] {
            let tokens = Lexer::new(src).lex().unwrap();
            let err = Parser::new(tokens).parse().expect_err(src);
            assert!(format!("{:?}", err).contains(msg), "{}: {:?}", src, err);
        }
    }

    #[test]
    fn test_parse_import() {
        let program = parse("><salivo.std.io");
        assert_eq!(program.modules[0].imports.len(), 1);
        let import = &program.modules[0].imports[0];
        assert_eq!(import.path, vec!["salivo", "std", "io"]);
    }

    #[test]
    fn test_parse_variable_declaration() {
        let program = parse("let x = 10; int y = 20;");
        assert_eq!(program.modules[0].statements.len(), 2);

        match &program.modules[0].statements[0] {
            Statement::VariableDeclaration(var) => {
                assert_eq!(var.name, "x");
                assert!(var.is_let);
                assert!(var.ty.is_none());
                assert!(matches!(
                    var.initializer,
                    Some(Expression::Literal(Literal::Integer(10, _)))
                ));
            }
            _ => panic!("Expected VariableDeclaration"),
        }

        match &program.modules[0].statements[1] {
            Statement::VariableDeclaration(var) => {
                assert_eq!(var.name, "y");
                assert!(!var.is_let);
                assert_eq!(var.ty.as_ref().unwrap().name, "int");
                assert!(matches!(
                    var.initializer,
                    Some(Expression::Literal(Literal::Integer(20, _)))
                ));
            }
            _ => panic!("Expected VariableDeclaration"),
        }
    }

    #[test]
    fn test_parse_expression_precedence() {
        let program = parse("a + b * c;");
        match &program.modules[0].statements[0] {
            Statement::Expression(Expression::Binary(bin)) => {
                assert_eq!(bin.operator, BinaryOperator::Add);

                match &*bin.left {
                    Expression::Identifier(id) => assert_eq!(id.name, "a"),
                    _ => panic!("Expected identifier 'a'"),
                }

                match &*bin.right {
                    Expression::Binary(right_bin) => {
                        assert_eq!(right_bin.operator, BinaryOperator::Mul);
                        match &*right_bin.left {
                            Expression::Identifier(id) => assert_eq!(id.name, "b"),
                            _ => panic!("Expected identifier 'b'"),
                        }
                        match &*right_bin.right {
                            Expression::Identifier(id) => assert_eq!(id.name, "c"),
                            _ => panic!("Expected identifier 'c'"),
                        }
                    }
                    _ => panic!("Expected binary expression for b * c"),
                }
            }
            _ => panic!("Expected expression statement"),
        }
    }

    #[test]
    fn test_parse_function() {
        let program = parse("func add(int a, int b) -> int { return a + b; }");
        assert_eq!(program.modules[0].statements.len(), 1);

        match &program.modules[0].statements[0] {
            Statement::Function(f) => {
                assert_eq!(f.name, "add");
                assert_eq!(f.parameters.len(), 2);
                assert_eq!(f.parameters[0].name, "a");
                assert_eq!(f.parameters[0].ty.name, "int");
                assert_eq!(f.return_type.as_ref().unwrap().name, "int");
                assert_eq!(f.body.statements.len(), 1);
            }
            _ => panic!("Expected Function"),
        }
    }

    #[test]
    fn test_parse_try_operator() {
        let program = parse("func read_file(string path) { let data = open(path)?; }");
        assert_eq!(program.modules[0].statements.len(), 1);
        match &program.modules[0].statements[0] {
            Statement::Function(f) => match &f.body.statements[0] {
                Statement::VariableDeclaration(v) => match v.initializer.as_ref().unwrap() {
                    Expression::Try(t) => match &*t.expr {
                        Expression::FunctionCall(c) => match &*c.callee {
                            Expression::Identifier(id) => assert_eq!(id.name, "open"),
                            _ => panic!("Expected open identifier"),
                        },
                        _ => panic!("Expected function call inside try"),
                    },
                    _ => panic!("Expected Try expression"),
                },
                _ => panic!("Expected variable declaration"),
            },
            _ => panic!("Expected Function"),
        }
    }

    #[test]
    fn test_parse_comparison_with_generic_call() {
        let program = parse("func check(int x) { let ok = x < veclen<T>(v); }");
        assert_eq!(program.modules[0].statements.len(), 1);
        match &program.modules[0].statements[0] {
            Statement::Function(f) => match &f.body.statements[0] {
                Statement::VariableDeclaration(v) => match v.initializer.as_ref().unwrap() {
                    Expression::Binary(b) => {
                        assert_eq!(b.operator, BinaryOperator::Less);
                        match &*b.left {
                            Expression::Identifier(id) => assert_eq!(id.name, "x"),
                            _ => panic!("Expected identifier 'x'"),
                        }
                        match &*b.right {
                            Expression::FunctionCall(c) => {
                                match &*c.callee {
                                    Expression::Identifier(id) => assert_eq!(id.name, "veclen"),
                                    _ => panic!("Expected identifier 'veclen'"),
                                }
                                assert_eq!(c.type_arguments.len(), 1);
                                assert_eq!(c.type_arguments[0].name, "T");
                                assert_eq!(c.arguments.len(), 1);
                            }
                            _ => panic!("Expected function call on right of '<'"),
                        }
                    }
                    _ => panic!("Expected Binary expression"),
                },
                _ => panic!("Expected variable declaration"),
            },
            _ => panic!("Expected Function"),
        }
    }

    fn let_init<'a>(program: &'a Program<'a>) -> &'a Expression<'a> {
        match &program.modules[0].statements[0] {
            Statement::VariableDeclaration(v) => v.initializer.as_ref().unwrap(),
            _ => panic!("expected a let"),
        }
    }

    #[test]
    fn test_i64_min_literal() {
        // 9223372036854775808 does not fit in i64, but its negation is i64::MIN
        for src in [
            "let v = -9223372036854775808;",
            "let v = -9_223_372_036_854_775_808;",
            "let v = -0x8000000000000000;",
        ] {
            let program = parse(src);
            match let_init(&program) {
                Expression::Literal(Literal::Integer(v, span)) => {
                    assert_eq!(*v, i64::MIN, "{}", src);
                    assert_eq!(
                        &src[span.start..span.end],
                        src[8..src.len() - 1].trim(),
                        "{}",
                        src
                    );
                }
                other => panic!("{}: expected an integer literal, got {:?}", src, other),
            }
        }
        // A smaller literal stays a negation
        let program = parse("let v = -5;");
        assert!(matches!(let_init(&program), Expression::Unary(_)));
        // The literal binds before a postfix operator: -9223372036854775808 * 2 multiplies i64::MIN
        let program = parse("let v = -9223372036854775808 * 2;");
        match let_init(&program) {
            Expression::Binary(b) => {
                assert!(matches!(
                    *b.left,
                    Expression::Literal(Literal::Integer(i64::MIN, _))
                ))
            }
            other => panic!("expected a product, got {:?}", other),
        }
        // As a pattern
        let program = parse("let v = match (x) { -9223372036854775808 => 1, _ => 0, };");
        match let_init(&program) {
            Expression::Match(m) => assert!(matches!(
                m.arms[0].pattern,
                Pattern::Literal(Literal::Integer(i64::MIN, _))
            )),
            other => panic!("expected a match, got {:?}", other),
        }
    }
}
