// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// SsaTerminator   LLVM control flow instruction lowering.
///
/// This module is responsible for Pass 2c: Terminator Lowering.
/// It takes the basic blocks populated during skeleton allocation
/// and emits the LLVM terminator instructions (Return, Jump, Branch, Unreachable).
///
/// It also lowers Phi node placeholers into concrete LLVM Phi instructions.
use crate::context::SalivoCodegenContext;
use crate::diagnostics::BackendError;
use inkwell::values::{BasicValue, BasicValueEnum};
use salivo_ir::mir::MirConstant;
use salivo_ir::ssa::{SsaBlock, SsaOperand, SsaTerminator};

/// Lowers `SsaTerminator` instructions into LLVM IR terminators.
pub struct ControlFlowLowerer<'a, 'ctx> {
    codegen_ctx: &'a mut SalivoCodegenContext<'ctx>,
    #[allow(dead_code)]
    variables: &'a [salivo_ir::ssa::SsaVariable],
}

impl<'a, 'ctx> ControlFlowLowerer<'a, 'ctx> {
    pub fn new(
        codegen_ctx: &'a mut SalivoCodegenContext<'ctx>,
        variables: &'a [salivo_ir::ssa::SsaVariable],
    ) -> Self {
        Self {
            codegen_ctx,
            variables,
        }
    }

    pub fn allocate_phi_nodes(
        &mut self,
        blocks: &[SsaBlock],
        variables: &[salivo_ir::ssa::SsaVariable],
    ) -> Result<(), BackendError> {
        let mut type_lowerer = crate::types::TypeLowerer::new(
            self.codegen_ctx.context,
            self.codegen_ctx.semantic_model,
            self.codegen_ctx.target_machine.get_target_data(),
        );
        for block in blocks {
            let llvm_bb = self.codegen_ctx.block_cache.get(block.id)?;
            self.codegen_ctx.builder.position_at_end(llvm_bb);
            for phi in &block.phi_nodes {
                let var = variables.iter().find(|v| v.id == phi.target).unwrap();
                let ty = type_lowerer.lower_type(&var.ty)?.unwrap();
                let phi_val = self
                    .codegen_ctx
                    .builder
                    .build_phi(ty, &format!("phi_{}", phi.target.0))?;
                self.codegen_ctx
                    .value_cache
                    .insert(phi.target, phi_val.as_basic_value());
            }
        }
        Ok(())
    }

    /// Pass 2: Lower terminators and Phi placeholders.
    ///
    /// 1. Extracts operand values for Phi nodes.
    /// 2. Iterates over all SsaBlocks.
    /// 3. Emits the terminator instruction mapping directly to the LLVM CFG.
    ///
    /// **Note on Phi nodes:** Since Phi nodes reference variables that might
    /// be defined *after* the Phi node itself (in a loop), they are added
    /// as placeholers in Pass 2a, and their incoming values are attached here
    /// in Pass 2c after all instructions have been lowered.
    pub fn lower_phi_nodes(
        &mut self,
        blocks: &[SsaBlock],
        _variables: &[salivo_ir::ssa::SsaVariable],
    ) -> Result<(), BackendError> {
        // Variables defined somewhere in this function (phi or instruction targets). A phi operand
        // with no definition at all is "undefined on that path" and is zero-initialized; a defined
        // operand missing from the value cache is a lowering bug and fails closed.
        let defined: std::collections::HashSet<salivo_ir::ssa::SsaVariableId> = blocks
            .iter()
            .flat_map(|b| {
                b.phi_nodes
                    .iter()
                    .map(|p| p.target)
                    .chain(b.instructions.iter().filter_map(|i| i.target_var()))
            })
            .collect();
        for ssa_block in blocks {
            let _llvm_bb = self.codegen_ctx.block_cache.get(ssa_block.id)?;

            for ssa_phi in &ssa_block.phi_nodes {
                let phi_val = self.codegen_ctx.value_cache.get(ssa_phi.target)?;
                let instr = phi_val.as_instruction_value().ok_or_else(|| {
                    BackendError::InternalCompilerError {
                        message: format!(
                            "Target value for PHI v{} is not an InstructionValue",
                            ssa_phi.target.0
                        ),
                        location: "control_flow.rs:lower_phi_nodes",
                    }
                })?;
                let phi_instr: inkwell::values::PhiValue<'ctx> =
                    instr
                        .try_into()
                        .map_err(|_| BackendError::InternalCompilerError {
                            message: format!(
                                "Instruction for PHI target v{} is not a PhiValue",
                                ssa_phi.target.0
                            ),
                            location: "control_flow.rs:lower_phi_nodes",
                        })?;

                let mut seen_preds = std::collections::HashSet::new();

                // Collect incoming values and blocks
                for (pred_bb_id, operand_var) in &ssa_phi.incoming {
                    let pred_bb = self.codegen_ctx.block_cache.get_exit(*pred_bb_id)?;
                    if !seen_preds.insert(pred_bb) {
                        continue;
                    }
                    if let Some(term) = pred_bb.get_terminator() {
                        self.codegen_ctx.builder.position_before(&term);
                    } else {
                        self.codegen_ctx.builder.position_at_end(pred_bb);
                    }
                    let expected_phi_type = phi_val.get_type();
                    let raw_val = match self.codegen_ctx.value_cache.get(*operand_var) {
                        Ok(v) => v,
                        Err(_) if defined.contains(operand_var) => {
                            return Err(BackendError::VariableNotFound {
                                var_id: *operand_var,
                                func_name: None,
                                stage: format!(
                                    "phi v{} operand from block {:?}",
                                    ssa_phi.target.0, pred_bb_id
                                ),
                            });
                        }
                        Err(_) => match expected_phi_type {
                            inkwell::types::BasicTypeEnum::IntType(it) => it.const_zero().into(),
                            inkwell::types::BasicTypeEnum::FloatType(ft) => ft.const_zero().into(),
                            inkwell::types::BasicTypeEnum::PointerType(pt) => {
                                pt.const_null().into()
                            }
                            inkwell::types::BasicTypeEnum::StructType(st) => st.const_zero().into(),
                            inkwell::types::BasicTypeEnum::ArrayType(at) => at.const_zero().into(),
                            inkwell::types::BasicTypeEnum::VectorType(vt) => vt.const_zero().into(),
                        },
                    };
                    let val = crate::values::coerce_value(
                        &self.codegen_ctx.builder,
                        Some(&self.codegen_ctx.module),
                        raw_val,
                        expected_phi_type,
                        &format!("phi node v{}", ssa_phi.target.0),
                    )?;

                    match val {
                        inkwell::values::BasicValueEnum::IntValue(v) => {
                            phi_instr.add_incoming(&[(&v, pred_bb)])
                        }
                        inkwell::values::BasicValueEnum::FloatValue(v) => {
                            phi_instr.add_incoming(&[(&v, pred_bb)])
                        }
                        inkwell::values::BasicValueEnum::PointerValue(v) => {
                            phi_instr.add_incoming(&[(&v, pred_bb)])
                        }
                        inkwell::values::BasicValueEnum::StructValue(v) => {
                            phi_instr.add_incoming(&[(&v, pred_bb)])
                        }
                        inkwell::values::BasicValueEnum::ArrayValue(v) => {
                            phi_instr.add_incoming(&[(&v, pred_bb)])
                        }
                        inkwell::values::BasicValueEnum::VectorValue(v) => {
                            phi_instr.add_incoming(&[(&v, pred_bb)])
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Pass 2c: Emits the terminator instruction mapping directly to the LLVM CFG.
    pub fn lower_terminators(&mut self, blocks: &[SsaBlock]) -> Result<(), BackendError> {
        for ssa_block in blocks {
            let llvm_bb = self.codegen_ctx.block_cache.get_exit(ssa_block.id)?;

            // If the block already has a terminator (e.g. from Suspend), skip emitting another one.
            if llvm_bb.get_terminator().is_some() {
                continue;
            }

            self.codegen_ctx.builder.position_at_end(llvm_bb);

            // 2. Terminator Lowering
            match &ssa_block.terminator {
                SsaTerminator::Return(Some(operand)) => {
                    let val = self.get_operand_value(operand)?;
                    crate::instructions::arithmetic::free_deferred_string_temps(self.codegen_ctx)?;
                    let func = self
                        .codegen_ctx
                        .builder
                        .get_insert_block()
                        .unwrap()
                        .get_parent()
                        .unwrap();
                    let fn_name = func.get_name().to_str().unwrap_or("");
                    let is_main_fn =
                        fn_name == "main" || fn_name == "main.main" || fn_name.ends_with(".main");
                    if is_main_fn {
                        let ret_val = crate::values::coerce_value(
                            &self.codegen_ctx.builder,
                            Some(&self.codegen_ctx.module),
                            val,
                            self.codegen_ctx.context.i32_type().into(),
                            "main return value",
                        )?;
                        self.codegen_ctx.builder.build_return(Some(&ret_val))?;
                    } else if let Some(expected_ret_ty) = func.get_type().get_return_type() {
                        let ret_val = crate::values::coerce_value(
                            &self.codegen_ctx.builder,
                            Some(&self.codegen_ctx.module),
                            val,
                            expected_ret_ty,
                            &format!("return from {}", fn_name),
                        )?;
                        self.codegen_ctx.builder.build_return(Some(&ret_val))?;
                    } else {
                        self.codegen_ctx.builder.build_return(None)?;
                    }
                }
                SsaTerminator::Return(None) => {
                    crate::instructions::arithmetic::free_deferred_string_temps(self.codegen_ctx)?;
                    let func = self
                        .codegen_ctx
                        .builder
                        .get_insert_block()
                        .unwrap()
                        .get_parent()
                        .unwrap();
                    let fn_name = func.get_name().to_str().unwrap_or("");
                    let is_main_fn =
                        fn_name == "main" || fn_name == "main.main" || fn_name.ends_with(".main");
                    if is_main_fn && func.get_type().get_return_type().is_some() {
                        let zero = self.codegen_ctx.context.i32_type().const_zero();
                        self.codegen_ctx.builder.build_return(Some(&zero))?;
                    } else if is_main_fn {
                        self.codegen_ctx.builder.build_return(None)?;
                    } else if let Some(expected_ret_ty) = func.get_type().get_return_type() {
                        return Err(BackendError::InternalCompilerError {
                            message: format!(
                                "Function '{}' expects return type {:?}, but Return(None) was emitted",
                                fn_name, expected_ret_ty
                            ),
                            location: concat!(file!(), ":", line!()),
                        });
                    } else {
                        self.codegen_ctx.builder.build_return(None)?;
                    }
                }
                SsaTerminator::Jump(target_id) => {
                    let target_bb = self.codegen_ctx.block_cache.get(*target_id)?;
                    self.codegen_ctx
                        .builder
                        .build_unconditional_branch(target_bb)?;
                }
                SsaTerminator::Branch {
                    condition,
                    then_block,
                    else_block,
                } => {
                    let cond_val = self.get_operand_value(condition)?;
                    let then_bb = self.codegen_ctx.block_cache.get(*then_block)?;
                    let else_bb = self.codegen_ctx.block_cache.get(*else_block)?;

                    // We need to ensure the condition is an i1 (boolean) for the LLVM branch.
                    // Salivo represents bools as i64 in many places, so we must truncate it
                    // if it's not already an i1.
                    let cond_int = if cond_val.is_int_value() {
                        cond_val.into_int_value()
                    } else {
                        return Err(BackendError::InternalCompilerError {
                            message: format!(
                                "Branch condition expected int/bool value, got {:?}",
                                cond_val.get_type()
                            ),
                            location: concat!(file!(), ":", line!()),
                        });
                    };
                    let cond_i1 = if cond_int.get_type().get_bit_width() != 1 {
                        let zero = cond_int.get_type().const_zero();
                        self.codegen_ctx.builder.build_int_compare(
                            inkwell::IntPredicate::NE,
                            cond_int,
                            zero,
                            "cond_is_true",
                        )?
                    } else {
                        cond_int
                    };

                    self.codegen_ctx
                        .builder
                        .build_conditional_branch(cond_i1, then_bb, else_bb)?;
                }
                SsaTerminator::Switch {
                    target,
                    cases,
                    default_block,
                } => {
                    let target_val = self.get_operand_value(target)?.into_int_value();
                    let default_bb = self.codegen_ctx.block_cache.get(*default_block)?;

                    let mut llvm_cases = Vec::with_capacity(cases.len());
                    let mut sorted_cases: Vec<_> = cases.iter().collect();
                    sorted_cases.sort_by_key(|(k, _)| k.as_str());
                    for (val, block_id) in sorted_cases {
                        let i64_type = self.codegen_ctx.context.i64_type();
                        let case_int: u64 =
                            val.parse()
                                .map_err(|_| BackendError::InternalCompilerError {
                                    message: format!(
                                        "Failed to parse switch case constant '{}'",
                                        val
                                    ),
                                    location: "control_flow.rs:lower_terminators",
                                })?;
                        let case_val = i64_type.const_int(case_int, false);
                        let case_bb = self.codegen_ctx.block_cache.get(*block_id)?;
                        llvm_cases.push((case_val, case_bb));
                    }

                    self.codegen_ctx
                        .builder
                        .build_switch(target_val, default_bb, &llvm_cases)?;
                }
                SsaTerminator::Unreachable => {
                    self.codegen_ctx.builder.build_unreachable()?;
                }
            }
        }

        Ok(())
    }

    /// Helper: resolves an SsaOperand to a concrete LLVM value.
    fn get_operand_value(
        &mut self,
        operand: &SsaOperand,
    ) -> Result<BasicValueEnum<'ctx>, BackendError> {
        match operand {
            SsaOperand::Variable(v) => self.codegen_ctx.value_cache.get(*v),
            SsaOperand::Constant(c) => self.lower_constant(c),
        }
    }

    /// Helper: lowers a MirConstant into an LLVM constant value.
    fn lower_constant(
        &mut self,
        constant: &MirConstant,
    ) -> Result<BasicValueEnum<'ctx>, BackendError> {
        match &constant {
            MirConstant::Int(val) => {
                let i64_type = self.codegen_ctx.context.i64_type();
                Ok(i64_type.const_int(*val as u64, true).into())
            }
            MirConstant::Float(val) => {
                let f64_type = self.codegen_ctx.context.f64_type();
                Ok(f64_type.const_float(*val).into())
            }
            MirConstant::Bool(val) => {
                let bool_type = self.codegen_ctx.context.bool_type();
                Ok(bool_type.const_int(*val as u64, false).into())
            }
            MirConstant::String(val) => {
                let global_str = self
                    .codegen_ctx
                    .builder
                    .build_global_string_ptr(val, "str_const")
                    .map_err(|e| BackendError::InternalCompilerError {
                        message: format!("Failed to build global string: {}", e),
                        location: "control_flow.rs",
                    })?;
                Ok(global_str.as_pointer_value().into())
            }
            MirConstant::Char(val) => {
                let i8_type = self.codegen_ctx.context.i8_type();
                Ok(i8_type.const_int(*val as u64, false).into())
            }
        }
    }
}
