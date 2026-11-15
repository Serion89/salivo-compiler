// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::hir::*;
use crate::mir::*;
use salivo_semantic::types::SemanticType;
use std::collections::HashMap;

pub struct MirLowering {
    current_function: Option<MirFunction>,
    current_block: Option<BasicBlockId>,
    named_locals: HashMap<String, LocalId>,
    loop_context: Vec<(BasicBlockId, BasicBlockId)>,
}

impl Default for MirLowering {
    fn default() -> Self {
        Self::new()
    }
}

impl MirLowering {
    pub fn new() -> Self {
        Self {
            current_function: None,
            current_block: None,
            named_locals: HashMap::new(),
            loop_context: Vec::new(),
        }
    }

    pub fn lower(&mut self, hir: &HirProgram) -> Result<MirProgram, String> {
        let mut functions = Vec::new();

        for hir_func in &hir.functions {
            functions.push(self.lower_function(hir_func)?);
        }

        Ok(MirProgram { functions })
    }

    fn lower_function(&mut self, hir_func: &HirFunction) -> Result<MirFunction, String> {
        self.named_locals.clear();
        self.loop_context.clear();
        let mut mir_func = MirFunction::new(
            hir_func.name.clone(),
            hir_func.is_async,
            hir_func.return_type.clone(),
            hir_func.params.len(),
        );

        // Add parameters as locals
        for param in &hir_func.params {
            let local_id = mir_func.add_local(param.ty.clone(), Some(param.name.clone()));
            self.named_locals.insert(param.name.clone(), local_id);
        }

        self.current_function = Some(mir_func);
        let entry_block = self.get_current_function().add_block();
        self.current_block = Some(entry_block);

        // Lower the body
        self.lower_block(&hir_func.body)?;

        // If the last block doesn't have a terminator (e.g. function doesn't explicitly return), add Return(None)
        if let Some(block_id) = self.current_block {
            let func = self.get_current_function();
            if matches!(func.blocks[block_id.0].terminator, Terminator::Unreachable)
                && func.return_type == SemanticType::Void
            {
                func.set_terminator(block_id, Terminator::Return(None));
            }
        }

        Ok(self.current_function.take().unwrap())
    }

    fn lower_block(&mut self, block: &HirBlock) -> Result<(), String> {
        for stmt in &block.statements {
            self.lower_statement(stmt)?;
        }
        Ok(())
    }

    /// A nested block: names it declares stop resolving to its locals when it ends, so an outer
    /// binding it shadowed is visible again
    fn lower_scoped_block(&mut self, block: &HirBlock) -> Result<(), String> {
        let outer = self.named_locals.clone();
        let res = self.lower_block(block);
        self.named_locals = outer;
        res
    }

    fn lower_statement(&mut self, stmt: &HirStatement) -> Result<(), String> {
        match stmt {
            HirStatement::VariableDeclaration {
                variable,
                initializer,
                ..
            } => {
                let local_id = self
                    .get_current_function()
                    .add_local(variable.ty.clone(), Some(variable.name.clone()));
                self.named_locals.insert(variable.name.clone(), local_id);

                if let Some(init_expr) = initializer {
                    let operand = self.lower_expression(init_expr)?;
                    self.push_instruction(Instruction::Assign(local_id, operand));
                } else {
                    let zero_op = Operand::Constant(MirConstant::Int(0));
                    self.push_instruction(Instruction::Assign(local_id, zero_op));
                }
            }
            HirStatement::GlobalDeclaration {
                name,
                ty: _,
                initializer,
                ..
            } => {
                if let Some(init_expr) = initializer {
                    let operand = self.lower_expression(init_expr)?;
                    self.push_instruction(Instruction::StoreGlobal(name.clone(), operand));
                }
            }
            HirStatement::Expression(expr) => {
                self.lower_expression(expr)?;
            }
            HirStatement::Return(expr_opt, _) => {
                let operand = if let Some(expr) = expr_opt {
                    Some(self.lower_expression(expr)?)
                } else {
                    None
                };

                let block = self.current_block.unwrap();
                self.get_current_function()
                    .set_terminator(block, Terminator::Return(operand));

                // Any code after return in the same block is dead code, but we must start a new block
                // just in case there is dead code, so the CFG is well-formed.
                let next_block = self.get_current_function().add_block();
                self.current_block = Some(next_block);
            }
            HirStatement::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                let cond_operand = self.lower_expression(condition)?;

                let current = self.current_block.unwrap();
                let then_block = self.get_current_function().add_block();
                let merge_block = self.get_current_function().add_block();

                let else_block = if else_branch.is_some() {
                    self.get_current_function().add_block()
                } else {
                    merge_block
                };

                self.get_current_function().set_terminator(
                    current,
                    Terminator::Branch {
                        condition: cond_operand,
                        then_block,
                        else_block,
                    },
                );

                // Lower then branch
                self.current_block = Some(then_block);
                self.lower_scoped_block(then_branch)?;
                let final_then = self.current_block.unwrap();
                if matches!(
                    self.get_current_function().blocks[final_then.0].terminator,
                    Terminator::Unreachable
                ) {
                    self.get_current_function()
                        .set_terminator(final_then, Terminator::Jump(merge_block));
                }

                // Lower else branch if present
                if let Some(else_b) = else_branch {
                    self.current_block = Some(else_block);
                    self.lower_scoped_block(else_b)?;
                    let final_else = self.current_block.unwrap();
                    if matches!(
                        self.get_current_function().blocks[final_else.0].terminator,
                        Terminator::Unreachable
                    ) {
                        self.get_current_function()
                            .set_terminator(final_else, Terminator::Jump(merge_block));
                    }
                }

                self.current_block = Some(merge_block);
            }
            HirStatement::While {
                condition,
                body,
                step,
                ..
            } => {
                let loop_header = self.get_current_function().add_block();
                let loop_body = self.get_current_function().add_block();
                let loop_step = self.get_current_function().add_block();
                let loop_end = self.get_current_function().add_block();

                // Jump from current block to loop header
                let current = self.current_block.unwrap();
                self.get_current_function()
                    .set_terminator(current, Terminator::Jump(loop_header));

                // Evaluate condition in loop header
                self.current_block = Some(loop_header);
                let cond_operand = self.lower_expression(condition)?;
                let header = self.current_block.unwrap(); // might have changed during condition lowering
                self.get_current_function().set_terminator(
                    header,
                    Terminator::Branch {
                        condition: cond_operand,
                        then_block: loop_body,
                        else_block: loop_end,
                    },
                );

                // Lower loop body (continue jumps to loop_step!)
                self.current_block = Some(loop_body);
                self.loop_context.push((loop_step, loop_end));
                self.lower_scoped_block(body)?;
                self.loop_context.pop();

                // Fallthrough from body goes to loop_step (if not already terminated)
                let final_body = self.current_block.unwrap();
                if matches!(
                    self.get_current_function().blocks[final_body.0].terminator,
                    Terminator::Unreachable
                ) {
                    self.get_current_function()
                        .set_terminator(final_body, Terminator::Jump(loop_step));
                }

                // Lower loop_step: execute increment expression and jump back to loop_header
                self.current_block = Some(loop_step);
                if let Some(step_expr) = step {
                    self.lower_expression(step_expr)?;
                }
                let final_step = self.current_block.unwrap();
                if matches!(
                    self.get_current_function().blocks[final_step.0].terminator,
                    Terminator::Unreachable
                ) {
                    self.get_current_function()
                        .set_terminator(final_step, Terminator::Jump(loop_header));
                }

                self.current_block = Some(loop_end);
            }
            HirStatement::Block(b) => {
                self.lower_scoped_block(b)?;
            }
            HirStatement::Break(_) => {
                if let Some(&(_header, end)) = self.loop_context.last() {
                    let current = self.current_block.unwrap();
                    self.get_current_function()
                        .set_terminator(current, Terminator::Jump(end));
                    self.current_block = Some(self.get_current_function().add_block());
                } else {
                    return Err("Break outside of loop".to_string());
                }
            }
            HirStatement::Continue(_) => {
                if let Some(&(header, _end)) = self.loop_context.last() {
                    let current = self.current_block.unwrap();
                    self.get_current_function()
                        .set_terminator(current, Terminator::Jump(header));
                    self.current_block = Some(self.get_current_function().add_block());
                } else {
                    return Err("Continue outside of loop".to_string());
                }
            }
        }
        Ok(())
    }

    fn lower_expression(&mut self, expr: &HirExpression) -> Result<Operand, String> {
        match &expr.kind {
            HirExpressionKind::Literal(l) => {
                let mir_lit = match l {
                    HirLiteral::Int(v) => MirConstant::Int(*v),
                    HirLiteral::Float(v) => MirConstant::Float(*v),
                    HirLiteral::Bool(v) => MirConstant::Bool(*v),
                    HirLiteral::Char(v) => MirConstant::Char(*v),
                    HirLiteral::String(v) => MirConstant::String(v.clone()),
                };
                Ok(Operand::Constant(mir_lit))
            }
            HirExpressionKind::VariableRef(name) => {
                if let Some(id) = self.named_locals.get(name) {
                    Ok(Operand::Local(*id))
                } else {
                    let target = self
                        .get_current_function()
                        .add_local(expr.ty.clone(), Some(name.clone()));
                    self.push_instruction(Instruction::LoadGlobal {
                        target,
                        name: name.clone(),
                    });
                    Ok(Operand::Local(target))
                }
            }
            HirExpressionKind::BinaryOp { op, left, right } => {
                if *op == crate::hir::HirBinaryOp::And {
                    let left_op = self.lower_expression(left)?;
                    let current_blk = self.current_block.unwrap();

                    let eval_right_block = self.get_current_function().add_block();
                    let false_block = self.get_current_function().add_block();
                    let merge_block = self.get_current_function().add_block();
                    let res_local = self
                        .get_current_function()
                        .add_local(SemanticType::Bool, None);

                    self.get_current_function().set_terminator(
                        current_blk,
                        Terminator::Branch {
                            condition: left_op,
                            then_block: eval_right_block,
                            else_block: false_block,
                        },
                    );

                    // False block: set false and jump to merge
                    self.current_block = Some(false_block);
                    self.push_instruction(Instruction::Assign(
                        res_local,
                        Operand::Constant(MirConstant::Bool(false)),
                    ));
                    self.get_current_function()
                        .set_terminator(false_block, Terminator::Jump(merge_block));

                    // Right evaluation block
                    self.current_block = Some(eval_right_block);
                    let right_op = self.lower_expression(right)?;
                    let final_right_block = self.current_block.unwrap();
                    self.push_instruction(Instruction::Assign(res_local, right_op));
                    self.get_current_function()
                        .set_terminator(final_right_block, Terminator::Jump(merge_block));

                    self.current_block = Some(merge_block);
                    return Ok(Operand::Local(res_local));
                }

                if *op == crate::hir::HirBinaryOp::Or {
                    let left_op = self.lower_expression(left)?;
                    let current_blk = self.current_block.unwrap();

                    let true_block = self.get_current_function().add_block();
                    let eval_right_block = self.get_current_function().add_block();
                    let merge_block = self.get_current_function().add_block();
                    let res_local = self
                        .get_current_function()
                        .add_local(SemanticType::Bool, None);

                    self.get_current_function().set_terminator(
                        current_blk,
                        Terminator::Branch {
                            condition: left_op,
                            then_block: true_block,
                            else_block: eval_right_block,
                        },
                    );

                    // True block: set true and jump to merge
                    self.current_block = Some(true_block);
                    self.push_instruction(Instruction::Assign(
                        res_local,
                        Operand::Constant(MirConstant::Bool(true)),
                    ));
                    self.get_current_function()
                        .set_terminator(true_block, Terminator::Jump(merge_block));

                    // Right evaluation block
                    self.current_block = Some(eval_right_block);
                    let right_op = self.lower_expression(right)?;
                    let final_right_block = self.current_block.unwrap();
                    self.push_instruction(Instruction::Assign(res_local, right_op));
                    self.get_current_function()
                        .set_terminator(final_right_block, Terminator::Jump(merge_block));

                    self.current_block = Some(merge_block);
                    return Ok(Operand::Local(res_local));
                }

                let left_op = self.lower_expression(left)?;
                let right_op = self.lower_expression(right)?;

                let target = self.get_current_function().add_local(expr.ty.clone(), None);
                self.push_instruction(Instruction::BinaryOp {
                    target,
                    op: *op,
                    left: left_op,
                    right: right_op,
                });

                Ok(Operand::Local(target))
            }
            HirExpressionKind::UnaryOp { op, right } => {
                let right_op = self.lower_expression(right)?;
                let target = self.get_current_function().add_local(expr.ty.clone(), None);

                self.push_instruction(Instruction::UnaryOp {
                    target,
                    op: *op,
                    right: right_op,
                });

                Ok(Operand::Local(target))
            }
            HirExpressionKind::Match { target, arms } => {
                self.lower_match_expression(target, arms, &expr.ty)
            }
            HirExpressionKind::Call { callee, args } => {
                let mut arg_operands = Vec::new();
                for arg in args {
                    arg_operands.push(self.lower_expression(arg)?);
                }

                let target = if expr.ty == SemanticType::Void {
                    None
                } else {
                    Some(self.get_current_function().add_local(expr.ty.clone(), None))
                };

                self.push_instruction(Instruction::Call {
                    target,
                    callee: callee.clone(),
                    args: arg_operands,
                });

                if let Some(t) = target {
                    Ok(Operand::Local(t))
                } else {
                    // This is a void call, returning an arbitrary constant (or we could introduce Operand::Void)
                    // In MIR, void results shouldn't be used as operands anyway, but let's return a dummy.
                    Ok(Operand::Constant(MirConstant::Int(0)))
                }
            }
            HirExpressionKind::Assignment { target, value } => {
                let value_op = self.lower_expression(value)?;

                if let Some(id) = self.named_locals.get(target) {
                    self.push_instruction(Instruction::Assign(*id, value_op.clone()));
                    Ok(value_op) // Assignment returns the assigned value
                } else {
                    self.push_instruction(Instruction::StoreGlobal(
                        target.clone(),
                        value_op.clone(),
                    ));
                    Ok(value_op)
                }
            }
            HirExpressionKind::MemberAssignment {
                object,
                path,
                value,
            } => {
                let obj_op = self.lower_expression(object)?;
                let value_op = self.lower_expression(value)?;
                self.push_instruction(Instruction::FieldAssign {
                    object: obj_op,
                    path: path.clone(),
                    value: value_op.clone(),
                });
                Ok(value_op)
            }
            HirExpressionKind::LoadGlobal(name) => {
                let target = self.get_current_function().add_local(expr.ty.clone(), None);
                self.push_instruction(Instruction::LoadGlobal {
                    target,
                    name: name.clone(),
                });
                Ok(Operand::Local(target))
            }
            HirExpressionKind::StoreGlobal { name, value } => {
                let value_op = self.lower_expression(value)?;
                self.push_instruction(Instruction::StoreGlobal(name.clone(), value_op.clone()));
                Ok(value_op)
            }
            HirExpressionKind::MemberAccess { object, member } => {
                let obj_op = self.lower_expression(object)?;
                let target = self.get_current_function().add_local(expr.ty.clone(), None);
                self.push_instruction(Instruction::FieldAccess {
                    target,
                    object: obj_op,
                    member: member.clone(),
                });
                Ok(Operand::Local(target))
            }
            HirExpressionKind::StructConstruction {
                target_type: _,
                fields,
            } => {
                let mut sorted_fields: Vec<_> = fields.iter().collect();
                sorted_fields.sort_by_key(|(k, _)| k.as_str());
                let mut mir_fields = std::collections::HashMap::new();
                for (name, value) in sorted_fields {
                    mir_fields.insert(name.clone(), self.lower_expression(value)?);
                }
                let target = self.get_current_function().add_local(expr.ty.clone(), None);
                self.push_instruction(Instruction::Struct {
                    target,
                    fields: mir_fields,
                });
                Ok(Operand::Local(target))
            }
            HirExpressionKind::EnumConstruction {
                target_type: _,
                variant_name,
                payload,
            } => {
                let mir_payload = match payload {
                    Some(crate::hir::HirVariantPayload::Tuple(args)) => {
                        let mut mir_args = Vec::new();
                        for arg in args {
                            mir_args.push(self.lower_expression(arg)?);
                        }
                        Some(crate::mir::MirVariantPayload::Tuple(mir_args))
                    }
                    Some(crate::hir::HirVariantPayload::Struct(fields)) => {
                        let mut sorted_fields: Vec<_> = fields.iter().collect();
                        sorted_fields.sort_by_key(|(k, _)| k.as_str());
                        let mut mir_fields = std::collections::HashMap::new();
                        for (name, value) in sorted_fields {
                            mir_fields.insert(name.clone(), self.lower_expression(value)?);
                        }
                        Some(crate::mir::MirVariantPayload::Struct(mir_fields))
                    }
                    None => None,
                };
                let target = self.get_current_function().add_local(expr.ty.clone(), None);
                self.push_instruction(Instruction::Enum {
                    target,
                    variant_name: variant_name.clone(),
                    payload: mir_payload,
                });
                Ok(Operand::Local(target))
            }
            HirExpressionKind::Block(b) => {
                self.lower_block(b)?;
                Ok(Operand::Constant(MirConstant::Int(0)))
            }
            HirExpressionKind::Await { target } => {
                let target_op = self.lower_expression(target)?;
                let res_loc = self.get_current_function().add_local(expr.ty.clone(), None);
                self.push_instruction(Instruction::Await {
                    target: res_loc,
                    future: target_op,
                });
                Ok(Operand::Local(res_loc))
            }

            HirExpressionKind::Format { segments } => {
                let mut mir_segments = Vec::new();
                for seg in segments {
                    match seg {
                        crate::hir::HirFormatSegment::Literal(s) => {
                            mir_segments.push(crate::mir::MirFormatSegment::Literal(s.clone()));
                        }
                        crate::hir::HirFormatSegment::Display {
                            expr,
                            custom_formatter,
                        } => {
                            let op = self.lower_expression(expr)?;
                            mir_segments.push(crate::mir::MirFormatSegment::Display {
                                operand: op,
                                custom_formatter: custom_formatter.clone(),
                            });
                        }
                        crate::hir::HirFormatSegment::Debug {
                            expr,
                            custom_formatter,
                        } => {
                            let op = self.lower_expression(expr)?;
                            mir_segments.push(crate::mir::MirFormatSegment::Debug {
                                operand: op,
                                custom_formatter: custom_formatter.clone(),
                            });
                        }
                    }
                }
                let target = self.get_current_function().add_local(expr.ty.clone(), None);
                self.push_instruction(Instruction::Format {
                    target,
                    segments: mir_segments,
                });
                Ok(Operand::Local(target))
            }
        }
    }

    fn get_current_function(&mut self) -> &mut MirFunction {
        self.current_function.as_mut().unwrap()
    }

    fn push_instruction(&mut self, inst: Instruction) {
        let block_id = self.current_block.unwrap();
        self.get_current_function().push_instruction(block_id, inst);
    }

    fn lower_match_expression(
        &mut self,
        target: &crate::hir::HirExpression,
        arms: &[crate::hir::HirMatchArm],
        ty: &SemanticType,
    ) -> Result<Operand, String> {
        let target_op = self.lower_expression(target)?;

        let result_local = if *ty == SemanticType::Void {
            None
        } else {
            Some(self.get_current_function().add_local(ty.clone(), None))
        };

        let merge_block = self.get_current_function().add_block();
        let mut current_test_block = self.current_block.unwrap();

        for (i, arm) in arms.iter().enumerate() {
            let shared_body_block = self.get_current_function().add_block();
            let next_arm_block = if i == arms.len() - 1 {
                let unreach = self.get_current_function().add_block();
                self.get_current_function()
                    .set_terminator(unreach, Terminator::Unreachable);
                unreach
            } else {
                self.get_current_function().add_block()
            };

            let mut pattern_vars = std::collections::HashMap::new();
            Self::collect_hir_pattern_vars(&arm.pattern, &mut pattern_vars);

            let old_named_locals = self.named_locals.clone();

            let mut shared_locals = std::collections::HashMap::new();
            for (name, ty) in &pattern_vars {
                let loc = self
                    .get_current_function()
                    .add_local(ty.clone(), Some(name.clone()));
                shared_locals.insert(name.clone(), loc);
            }

            let mut alternatives = Vec::new();
            Self::flatten_hir_pattern(&arm.pattern, &mut alternatives);

            for (alt_idx, alt) in alternatives.iter().enumerate() {
                let alt_success_block = self.get_current_function().add_block();
                let next_alt_test_block = if alt_idx == alternatives.len() - 1 {
                    next_arm_block
                } else {
                    self.get_current_function().add_block()
                };

                self.current_block = Some(current_test_block);
                let matches = self.lower_pattern_test(alt, &target_op)?;
                self.get_current_function().set_terminator(
                    current_test_block,
                    Terminator::Branch {
                        condition: matches,
                        then_block: alt_success_block,
                        else_block: next_alt_test_block,
                    },
                );

                self.current_block = Some(alt_success_block);

                let mut alt_locals = std::collections::HashMap::new();
                for (name, ty) in &pattern_vars {
                    let loc = self
                        .get_current_function()
                        .add_local(ty.clone(), Some(format!("{}_alt", name)));
                    alt_locals.insert(name.clone(), loc);
                }

                for (k, v) in &alt_locals {
                    self.named_locals.insert(k.clone(), *v);
                }

                self.bind_pattern_vars(alt, &target_op)?;

                if let Some(guard_expr) = &arm.guard {
                    let guard_res = self.lower_expression(guard_expr)?;
                    let guard_eval_block = self.current_block.unwrap();
                    let jump_block = self.get_current_function().add_block();
                    self.get_current_function().set_terminator(
                        guard_eval_block,
                        Terminator::Branch {
                            condition: guard_res,
                            then_block: jump_block,
                            else_block: next_alt_test_block,
                        },
                    );

                    self.current_block = Some(jump_block);
                    for (name, shared_loc) in &shared_locals {
                        let alt_loc = alt_locals[name];
                        self.push_instruction(Instruction::Assign(
                            *shared_loc,
                            Operand::Local(alt_loc),
                        ));
                    }
                    self.get_current_function()
                        .set_terminator(jump_block, Terminator::Jump(shared_body_block));
                } else {
                    let current = self.current_block.unwrap();
                    for (name, shared_loc) in &shared_locals {
                        let alt_loc = alt_locals[name];
                        self.push_instruction(Instruction::Assign(
                            *shared_loc,
                            Operand::Local(alt_loc),
                        ));
                    }
                    self.get_current_function()
                        .set_terminator(current, Terminator::Jump(shared_body_block));
                }

                for k in alt_locals.keys() {
                    self.named_locals.remove(k);
                }

                current_test_block = next_alt_test_block;
            }

            for (name, loc) in &shared_locals {
                self.named_locals.insert(name.clone(), *loc);
            }

            self.current_block = Some(shared_body_block);

            let arm_res = self.lower_expression(&arm.expression)?;
            if let Some(res_loc) = result_local {
                self.push_instruction(Instruction::Assign(res_loc, arm_res));
            }

            let current = self.current_block.unwrap();
            self.get_current_function()
                .set_terminator(current, Terminator::Jump(merge_block));

            self.named_locals = old_named_locals;
            current_test_block = next_arm_block;
        }

        self.current_block = Some(merge_block);

        if let Some(res_loc) = result_local {
            Ok(Operand::Local(res_loc))
        } else {
            Ok(Operand::Constant(crate::mir::MirConstant::Int(0)))
        }
    }

    fn lower_pattern_test(
        &mut self,
        pat: &crate::hir::HirPattern,
        target_op: &Operand,
    ) -> Result<Operand, String> {
        match pat {
            crate::hir::HirPattern::Wildcard | crate::hir::HirPattern::Variable(..) => {
                // Always matches
                Ok(Operand::Constant(MirConstant::Bool(true)))
            }
            crate::hir::HirPattern::Literal(lit) => {
                let mir_lit = match lit {
                    crate::hir::HirLiteral::Int(v) => MirConstant::Int(*v),
                    crate::hir::HirLiteral::Float(v) => MirConstant::Float(*v),
                    crate::hir::HirLiteral::Bool(v) => MirConstant::Bool(*v),
                    crate::hir::HirLiteral::Char(v) => MirConstant::Char(*v),
                    crate::hir::HirLiteral::String(v) => MirConstant::String(v.clone()),
                };

                let res_loc = self
                    .get_current_function()
                    .add_local(SemanticType::Bool, None);
                self.push_instruction(Instruction::BinaryOp {
                    target: res_loc,
                    op: crate::hir::HirBinaryOp::Equal,
                    left: target_op.clone(),
                    right: Operand::Constant(mir_lit),
                });

                Ok(Operand::Local(res_loc))
            }
            crate::hir::HirPattern::Range {
                start,
                end,
                inclusive,
            } => {
                let start_mir_lit = match start {
                    crate::hir::HirLiteral::Int(v) => MirConstant::Int(*v),
                    crate::hir::HirLiteral::Char(v) => MirConstant::Char(*v),
                    _ => unreachable!(),
                };
                let end_mir_lit = match end {
                    crate::hir::HirLiteral::Int(v) => MirConstant::Int(*v),
                    crate::hir::HirLiteral::Char(v) => MirConstant::Char(*v),
                    _ => unreachable!(),
                };

                let start_loc = self
                    .get_current_function()
                    .add_local(SemanticType::Bool, None);
                self.push_instruction(Instruction::BinaryOp {
                    target: start_loc,
                    op: crate::hir::HirBinaryOp::GreaterEqual,
                    left: target_op.clone(),
                    right: Operand::Constant(start_mir_lit),
                });

                let end_loc = self
                    .get_current_function()
                    .add_local(SemanticType::Bool, None);
                self.push_instruction(Instruction::BinaryOp {
                    target: end_loc,
                    op: if *inclusive {
                        crate::hir::HirBinaryOp::LessEqual
                    } else {
                        crate::hir::HirBinaryOp::Less
                    },
                    left: target_op.clone(),
                    right: Operand::Constant(end_mir_lit),
                });

                let final_loc = self
                    .get_current_function()
                    .add_local(SemanticType::Bool, None);
                self.push_instruction(Instruction::BinaryOp {
                    target: final_loc,
                    op: crate::hir::HirBinaryOp::And,
                    left: Operand::Local(start_loc),
                    right: Operand::Local(end_loc),
                });

                Ok(Operand::Local(final_loc))
            }
            crate::hir::HirPattern::Enum {
                variant_name,
                payload,
                payload_ty,
                ..
            } => {
                let res_loc = self
                    .get_current_function()
                    .add_local(SemanticType::Bool, None);
                self.push_instruction(Instruction::DiscriminantTest {
                    target: res_loc,
                    object: target_op.clone(),
                    variant_name: variant_name.clone(),
                });

                if let Some(p) = payload {
                    let payload_loc = self
                        .get_current_function()
                        .add_local(payload_ty.clone(), None);
                    self.push_instruction(Instruction::VariantPayload {
                        target: payload_loc,
                        object: target_op.clone(),
                        variant_name: variant_name.clone(),
                    });

                    let payload_test = self.lower_pattern_test(p, &Operand::Local(payload_loc))?;

                    let final_loc = self
                        .get_current_function()
                        .add_local(SemanticType::Bool, None);
                    self.push_instruction(Instruction::BinaryOp {
                        target: final_loc,
                        op: crate::hir::HirBinaryOp::And,
                        left: Operand::Local(res_loc),
                        right: payload_test,
                    });
                    return Ok(Operand::Local(final_loc));
                }

                Ok(Operand::Local(res_loc))
            }
            crate::hir::HirPattern::Tuple(elements) => {
                let mut current_test =
                    self.lower_pattern_test(&crate::hir::HirPattern::Wildcard, target_op)?;
                for (i, elem) in elements.iter().enumerate() {
                    let elem_ty = match elem {
                        crate::hir::HirPattern::Variable(_, ty) => ty.clone(),
                        crate::hir::HirPattern::Enum { payload_ty, .. } => payload_ty.clone(),
                        crate::hir::HirPattern::Literal(lit) => match lit {
                            crate::hir::HirLiteral::Int(_) => {
                                salivo_semantic::types::SemanticType::Int
                            }
                            crate::hir::HirLiteral::Float(_) => {
                                salivo_semantic::types::SemanticType::Float
                            }
                            crate::hir::HirLiteral::Bool(_) => {
                                salivo_semantic::types::SemanticType::Bool
                            }
                            crate::hir::HirLiteral::Char(_) => {
                                salivo_semantic::types::SemanticType::Char
                            }
                            crate::hir::HirLiteral::String(_) => {
                                salivo_semantic::types::SemanticType::String
                            }
                        },
                        crate::hir::HirPattern::Range { start, .. } => match start {
                            crate::hir::HirLiteral::Int(_) => {
                                salivo_semantic::types::SemanticType::Int
                            }
                            crate::hir::HirLiteral::Char(_) => {
                                salivo_semantic::types::SemanticType::Char
                            }
                            _ => salivo_semantic::types::SemanticType::Unknown,
                        },
                        _ => salivo_semantic::types::SemanticType::Unknown,
                    };

                    let elem_loc = self.get_current_function().add_local(elem_ty, None);
                    self.push_instruction(Instruction::TupleExtract {
                        target: elem_loc,
                        object: target_op.clone(),
                        index: i,
                    });

                    let elem_test = self.lower_pattern_test(elem, &Operand::Local(elem_loc))?;

                    let final_loc = self
                        .get_current_function()
                        .add_local(SemanticType::Bool, None);
                    self.push_instruction(Instruction::BinaryOp {
                        target: final_loc,
                        op: crate::hir::HirBinaryOp::And,
                        left: current_test,
                        right: elem_test,
                    });
                    current_test = Operand::Local(final_loc);
                }
                Ok(current_test)
            }
            crate::hir::HirPattern::Struct {
                struct_name: _,
                fields,
            } => {
                let mut current_test =
                    self.lower_pattern_test(&crate::hir::HirPattern::Wildcard, target_op)?;
                for (field_name, opt_pat) in fields {
                    if let Some(elem) = opt_pat {
                        let elem_ty = match elem {
                            crate::hir::HirPattern::Variable(_, ty) => ty.clone(),
                            crate::hir::HirPattern::Enum { payload_ty, .. } => payload_ty.clone(),
                            crate::hir::HirPattern::Literal(lit) => match lit {
                                crate::hir::HirLiteral::Int(_) => {
                                    salivo_semantic::types::SemanticType::Int
                                }
                                crate::hir::HirLiteral::Float(_) => {
                                    salivo_semantic::types::SemanticType::Float
                                }
                                crate::hir::HirLiteral::Bool(_) => {
                                    salivo_semantic::types::SemanticType::Bool
                                }
                                crate::hir::HirLiteral::Char(_) => {
                                    salivo_semantic::types::SemanticType::Char
                                }
                                crate::hir::HirLiteral::String(_) => {
                                    salivo_semantic::types::SemanticType::String
                                }
                            },
                            _ => salivo_semantic::types::SemanticType::Unknown,
                        };

                        let elem_loc = self.get_current_function().add_local(elem_ty, None);
                        self.push_instruction(Instruction::FieldAccess {
                            target: elem_loc,
                            object: target_op.clone(),
                            member: field_name.clone(),
                        });

                        let elem_test = self.lower_pattern_test(elem, &Operand::Local(elem_loc))?;

                        let final_loc = self
                            .get_current_function()
                            .add_local(SemanticType::Bool, None);
                        self.push_instruction(Instruction::BinaryOp {
                            target: final_loc,
                            op: crate::hir::HirBinaryOp::And,
                            left: current_test,
                            right: elem_test,
                        });
                        current_test = Operand::Local(final_loc);
                    }
                }
                Ok(current_test)
            }
            _ => Err(format!(
                "Complex pattern MIR lowering not yet supported: {:?}",
                pat
            )),
        }
    }

    fn bind_pattern_vars(
        &mut self,
        pat: &crate::hir::HirPattern,
        target_op: &Operand,
    ) -> Result<(), String> {
        match pat {
            crate::hir::HirPattern::Variable(name, _ty) => {
                let loc = *self
                    .named_locals
                    .get(name)
                    .expect("Variable not pre-allocated");
                self.push_instruction(Instruction::Assign(loc, target_op.clone()));
                Ok(())
            }
            crate::hir::HirPattern::Enum {
                enum_name: _,
                variant_name,
                payload,
                payload_ty,
            } => {
                if let Some(p) = payload {
                    let payload_loc = self
                        .get_current_function()
                        .add_local(payload_ty.clone(), None);
                    self.push_instruction(Instruction::VariantPayload {
                        target: payload_loc,
                        object: target_op.clone(),
                        variant_name: variant_name.clone(),
                    });
                    self.bind_pattern_vars(p, &Operand::Local(payload_loc))?;
                }
                Ok(())
            }
            crate::hir::HirPattern::Tuple(elements) => {
                for (i, elem) in elements.iter().enumerate() {
                    let elem_ty = match elem {
                        crate::hir::HirPattern::Variable(_, ty) => ty.clone(),
                        crate::hir::HirPattern::Enum { payload_ty, .. } => payload_ty.clone(),
                        crate::hir::HirPattern::Literal(lit) => match lit {
                            crate::hir::HirLiteral::Int(_) => {
                                salivo_semantic::types::SemanticType::Int
                            }
                            crate::hir::HirLiteral::Float(_) => {
                                salivo_semantic::types::SemanticType::Float
                            }
                            crate::hir::HirLiteral::Bool(_) => {
                                salivo_semantic::types::SemanticType::Bool
                            }
                            crate::hir::HirLiteral::Char(_) => {
                                salivo_semantic::types::SemanticType::Char
                            }
                            crate::hir::HirLiteral::String(_) => {
                                salivo_semantic::types::SemanticType::String
                            }
                        },
                        crate::hir::HirPattern::Range { start, .. } => match start {
                            crate::hir::HirLiteral::Int(_) => {
                                salivo_semantic::types::SemanticType::Int
                            }
                            crate::hir::HirLiteral::Char(_) => {
                                salivo_semantic::types::SemanticType::Char
                            }
                            _ => salivo_semantic::types::SemanticType::Unknown,
                        },
                        _ => salivo_semantic::types::SemanticType::Unknown,
                    };
                    let elem_loc = self.get_current_function().add_local(elem_ty, None);
                    self.push_instruction(Instruction::TupleExtract {
                        target: elem_loc,
                        object: target_op.clone(),
                        index: i,
                    });
                    self.bind_pattern_vars(elem, &Operand::Local(elem_loc))?;
                }
                Ok(())
            }
            crate::hir::HirPattern::Wildcard
            | crate::hir::HirPattern::Literal(_)
            | crate::hir::HirPattern::Range { .. } => Ok(()),
            crate::hir::HirPattern::Struct {
                struct_name: _,
                fields,
            } => {
                for (field_name, opt_pat) in fields {
                    if let Some(elem) = opt_pat {
                        let elem_ty = match elem {
                            crate::hir::HirPattern::Variable(_, ty) => ty.clone(),
                            crate::hir::HirPattern::Enum { payload_ty, .. } => payload_ty.clone(),
                            crate::hir::HirPattern::Literal(lit) => match lit {
                                crate::hir::HirLiteral::Int(_) => {
                                    salivo_semantic::types::SemanticType::Int
                                }
                                crate::hir::HirLiteral::Float(_) => {
                                    salivo_semantic::types::SemanticType::Float
                                }
                                crate::hir::HirLiteral::Bool(_) => {
                                    salivo_semantic::types::SemanticType::Bool
                                }
                                crate::hir::HirLiteral::Char(_) => {
                                    salivo_semantic::types::SemanticType::Char
                                }
                                crate::hir::HirLiteral::String(_) => {
                                    salivo_semantic::types::SemanticType::String
                                }
                            },
                            _ => salivo_semantic::types::SemanticType::Unknown,
                        };
                        let elem_loc = self.get_current_function().add_local(elem_ty, None);
                        self.push_instruction(Instruction::FieldAccess {
                            target: elem_loc,
                            object: target_op.clone(),
                            member: field_name.clone(),
                        });
                        self.bind_pattern_vars(elem, &Operand::Local(elem_loc))?;
                    }
                }
                Ok(())
            }
            crate::hir::HirPattern::Or(_) => Ok(()), // Or-patterns are flattened before bind_pattern_vars
        }
    }

    fn collect_hir_pattern_vars(
        pat: &crate::hir::HirPattern,
        vars: &mut std::collections::HashMap<String, SemanticType>,
    ) {
        match pat {
            crate::hir::HirPattern::Variable(name, ty) => {
                vars.insert(name.clone(), ty.clone());
            }
            crate::hir::HirPattern::Tuple(elements) => {
                for elem in elements {
                    Self::collect_hir_pattern_vars(elem, vars);
                }
            }
            crate::hir::HirPattern::Struct { fields, .. } => {
                for p in fields.values().flatten() {
                    Self::collect_hir_pattern_vars(p, vars);
                }
            }
            crate::hir::HirPattern::Enum { payload, .. } => {
                if let Some(p) = payload {
                    Self::collect_hir_pattern_vars(p, vars);
                }
            }
            crate::hir::HirPattern::Or(pats) => {
                if !pats.is_empty() {
                    Self::collect_hir_pattern_vars(&pats[0], vars);
                }
            }
            crate::hir::HirPattern::Wildcard
            | crate::hir::HirPattern::Literal(_)
            | crate::hir::HirPattern::Range { .. } => {}
        }
    }

    fn flatten_hir_pattern<'a>(
        pat: &'a crate::hir::HirPattern,
        out: &mut Vec<&'a crate::hir::HirPattern>,
    ) {
        if let crate::hir::HirPattern::Or(pats) = pat {
            for p in pats {
                Self::flatten_hir_pattern(p, out);
            }
        } else {
            out.push(pat);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hir_lowering::HirLowering;
    use salivo_frontend::lexer::core::Lexer;
    use salivo_frontend::parser::Parser;
    use salivo_semantic::analyzer::SemanticAnalyzer;

    fn lower_to_mir(source: &str) -> MirProgram {
        let lexer = Lexer::new(source);
        let tokens = lexer.lex().unwrap();
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("Failed to parse AST");

        let analyzer = SemanticAnalyzer::new();
        let semantic_model = analyzer
            .analyze(&program)
            .expect("Semantic analysis failed");

        let hir_lowering = HirLowering::new(&semantic_model);
        let hir = hir_lowering.lower(&program).expect("HIR lowering failed");

        let mut mir_lowering = MirLowering::new();
        mir_lowering.lower(&hir).expect("MIR lowering failed")
    }

    #[test]
    fn test_lower_function_to_mir() {
        let mir = lower_to_mir(
            r#"
            func add(int a, int b) -> int {
                int c = a + b;
                return c;
            }
        "#,
        );

        assert_eq!(mir.functions.len(), 1);
        let f = &mir.functions[0];

        assert_eq!(f.name, "add");
        assert_eq!(f.return_type, SemanticType::Int);

        // locals: a, b, c, plus a temporary for (a+b)
        assert!(f.locals.len() >= 4);

        // Should have at least two blocks: entry block and the one after return
        assert!(f.blocks.len() >= 2);

        let entry_block = &f.blocks[0];

        // Contains BinaryOp and Assign
        assert!(entry_block.instructions.len() >= 2);

        // Terminates with Return
        match &entry_block.terminator {
            Terminator::Return(Some(Operand::Local(_))) => {}
            _ => panic!("Expected Return with local operand"),
        }
    }

    #[test]
    fn test_lower_if_to_mir() {
        let mir = lower_to_mir(
            r#"
            func test() {
                if (true) {
                    outln("true");
                } else {
                    outln("false");
                }
            }
        "#,
        );

        let f = &mir.functions[0];

        // Entry, Then, Else, Merge, (Return block) -> 5 blocks expected
        assert!(f.blocks.len() >= 4);

        let entry_block = &f.blocks[0];
        match &entry_block.terminator {
            Terminator::Branch { .. } => {}
            _ => panic!("Expected Branch terminator"),
        }
    }
}
