// SPDX-License-Identifier: FSL-1.1-ALv2
/// SSA Instruction → LLVM Instruction lowering dispatcher.
///
/// Dispatches lowering for `SsaInstruction` variants (Assign, BinaryOp, UnaryOp, Call)
/// and resolves pending Phi node incoming edges across the function.
pub mod arithmetic;
pub mod assignments;
pub mod calls;
pub mod comparisons;

use crate::context::SalivoCodegenContext;
use crate::diagnostics::BackendError;
use inkwell::types::BasicType;
use inkwell::values::BasicValueEnum;
use salivo_ir::hir::HirBinaryOp;
use salivo_ir::ssa::{SsaBlock, SsaInstruction, SsaOperand};

/// Main instruction lowering pipeline.
pub struct InstructionLowerer<'a, 'ctx> {
    pub codegen_ctx: &'a mut SalivoCodegenContext<'ctx>,
    /// The variables of the current SSA function, for type lookups.
    pub variables: &'a [salivo_ir::ssa::SsaVariable],
    pub func_name: Option<String>,
}

impl<'a, 'ctx> InstructionLowerer<'a, 'ctx> {
    pub fn new(
        codegen_ctx: &'a mut SalivoCodegenContext<'ctx>,
        variables: &'a [salivo_ir::ssa::SsaVariable],
    ) -> Self {
        Self {
            codegen_ctx,
            variables,
            func_name: None,
        }
    }

    pub fn new_with_func_name(
        codegen_ctx: &'a mut SalivoCodegenContext<'ctx>,
        variables: &'a [salivo_ir::ssa::SsaVariable],
        func_name: impl Into<String>,
    ) -> Self {
        Self {
            codegen_ctx,
            variables,
            func_name: Some(func_name.into()),
        }
    }

    /// Evaluates an SsaOperand to an LLVM BasicValueEnum using the ValueCache or ConstantLowerer.
    /// Frees operands that are single-use fresh string temporaries once the instruction consuming them is emitted
    fn free_string_temporaries(
        &mut self,
        operands: &[&salivo_ir::ssa::SsaOperand],
        values: &[inkwell::values::BasicValueEnum<'ctx>],
    ) -> Result<(), BackendError> {
        for (operand, value) in operands.iter().zip(values.iter()) {
            if let salivo_ir::ssa::SsaOperand::Variable(v) = operand {
                if let Some(from_salivo_alloc) = self.codegen_ctx.concat_temps.get(v).copied() {
                    if from_salivo_alloc {
                        let i64_ty = self.codegen_ctx.context.i64_type();
                        let dealloc =
                            self.codegen_ctx
                                .module
                                .get_function("salivo_deallocate")
                                .unwrap_or_else(|| {
                                    let fn_ty = self.codegen_ctx.context.void_type().fn_type(
                                        &[i64_ty.into(), i64_ty.into(), i64_ty.into()],
                                        false,
                                    );
                                    self.codegen_ctx.module.add_function(
                                        "salivo_deallocate",
                                        fn_ty,
                                        None,
                                    )
                                });
                        let addr = calls::to_i64(self.codegen_ctx, *value)?;
                        let zero = i64_ty.const_zero();
                        let one = i64_ty.const_int(1, false);
                        self.codegen_ctx.builder.build_call(
                            dealloc,
                            &[addr.into(), zero.into(), one.into()],
                            "",
                        )?;
                    } else {
                        arithmetic::free_string_temp(self.codegen_ctx, *value)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn get_operand_value(
        &mut self,
        operand: &SsaOperand,
    ) -> Result<BasicValueEnum<'ctx>, BackendError> {
        match operand {
            SsaOperand::Variable(id) => self.codegen_ctx.value_cache.get_with_ctx(
                *id,
                self.func_name.as_deref(),
                "instruction_lowering",
            ),
            SsaOperand::Constant(c) => self.codegen_ctx.constant_lowerer.lower_constant(
                c,
                &self.codegen_ctx.builder,
                &mut self.codegen_ctx.globals,
            ),
        }
    }

    /// Look up the SemanticType for an SsaVariableId.
    fn get_variable_type(
        &self,
        var_id: salivo_ir::ssa::SsaVariableId,
    ) -> &salivo_semantic::types::SemanticType {
        if let Some(var) = self.variables.iter().find(|v| v.id == var_id) {
            &var.ty
        } else {
            &salivo_semantic::types::SemanticType::Unknown
        }
    }

    /// Lower all instructions across all basic blocks in an SSA function.
    pub fn lower_function_instructions(&mut self, blocks: &[SsaBlock]) -> Result<(), BackendError> {
        // Step 1: Lower instructions block by block
        for block in blocks {
            let llvm_bb = self.codegen_ctx.block_cache.get(block.id)?;
            self.codegen_ctx.builder.position_at_end(llvm_bb);

            for inst in &block.instructions {
                if let Err(e) = self.lower_instruction(inst) {
                    // The error itself reaches the user; the failing instruction is for compiler developers
                    if std::env::var("SALIVO_DEBUG_LOWERING").is_ok() {
                        eprintln!(
                            "[DEBUG ERROR in {}]: {:?} -> {:?}",
                            self.func_name.as_deref().unwrap_or("?"),
                            inst,
                            e
                        );
                    }
                    return Err(e);
                }
                // A cross-block string temporary: free the previous value, keep the new one in its slot
                let target = match inst {
                    SsaInstruction::Call {
                        target: Some(t), ..
                    } => Some(*t),
                    SsaInstruction::BinaryOp { target, .. } => Some(*target),
                    SsaInstruction::Format { target, .. } => Some(*target),
                    _ => None,
                };
                if let Some((from_salivo_alloc, slot)) =
                    target.and_then(|t| self.codegen_ctx.deferred_temps.get(&t).copied())
                {
                    arithmetic::free_string_slot(self.codegen_ctx, slot, from_salivo_alloc)?;
                    let v = self.codegen_ctx.value_cache.get(target.unwrap())?;
                    let addr = calls::to_i64(self.codegen_ctx, v)?;
                    self.codegen_ctx.builder.build_store(slot, addr)?;
                }
            }
        }

        // Step 2: Resolve delayed Phi node incoming edges (completes the framework)
        self.resolve_phi_nodes(blocks)?;

        Ok(())
    }

    /// Lower a single SSA instruction.
    pub fn lower_instruction(&mut self, inst: &SsaInstruction) -> Result<(), BackendError> {
        match inst {
            SsaInstruction::Assign(target, operand) => {
                let target_ty = self.get_variable_type(*target).clone();
                let val = if let SsaOperand::Constant(salivo_ir::mir::MirConstant::String(s)) =
                    operand
                {
                    if let Ok(Some(expected_ty)) =
                        self.codegen_ctx.type_lowerer.lower_type(&target_ty)
                    {
                        if expected_ty.is_struct_type() {
                            let st = expected_ty.into_struct_type();
                            let s_name = st.get_name().and_then(|n| n.to_str().ok()).unwrap_or("");
                            let i64_type = self.codegen_ctx.context.i64_type();
                            let is_string = s_name.ends_with("String")
                                || (st.count_fields() == 3
                                    && st.get_field_type_at_index(1) == Some(i64_type.into()));
                            let is_slice = s_name.ends_with("StrSlice")
                                || (st.count_fields() == 2
                                    && st.get_field_type_at_index(1) == Some(i64_type.into()));
                            if is_string || is_slice {
                                let glob_ptr = self
                                    .codegen_ctx
                                    .globals
                                    .get_or_create_string(&self.codegen_ctx.builder, s);
                                let len_val = i64_type.const_int(s.len() as u64, false);
                                let field0_ty = st.get_field_type_at_index(0);
                                let mut struct_val = st.get_undef();
                                if field0_ty == Some(i64_type.into()) {
                                    let ptr_int = self
                                        .codegen_ctx
                                        .builder
                                        .build_ptr_to_int(glob_ptr, i64_type, "p2i")?;
                                    struct_val = self
                                        .codegen_ctx
                                        .builder
                                        .build_insert_value(struct_val, ptr_int, 0, "ins_ptr")?
                                        .into_struct_value();
                                    struct_val = self
                                        .codegen_ctx
                                        .builder
                                        .build_insert_value(struct_val, len_val, 1, "ins_len")?
                                        .into_struct_value();
                                    if is_string && st.count_fields() >= 3 {
                                        let zero_cap = i64_type.const_zero();
                                        struct_val = self
                                            .codegen_ctx
                                            .builder
                                            .build_insert_value(struct_val, zero_cap, 2, "ins_cap")?
                                            .into_struct_value();
                                    }
                                } else {
                                    struct_val = self
                                        .codegen_ctx
                                        .builder
                                        .build_insert_value(struct_val, glob_ptr, 0, "ins_ptr")?
                                        .into_struct_value();
                                    struct_val = self
                                        .codegen_ctx
                                        .builder
                                        .build_insert_value(struct_val, len_val, 1, "ins_len")?
                                        .into_struct_value();
                                    if is_string && st.count_fields() >= 3 {
                                        let zero_cap = i64_type.const_zero();
                                        struct_val = self
                                            .codegen_ctx
                                            .builder
                                            .build_insert_value(struct_val, zero_cap, 2, "ins_cap")?
                                            .into_struct_value();
                                    }
                                }
                                struct_val.into()
                            } else {
                                self.get_operand_value(operand)?
                            }
                        } else {
                            self.get_operand_value(operand)?
                        }
                    } else {
                        self.get_operand_value(operand)?
                    }
                } else {
                    self.get_operand_value(operand)?
                };
                let coerced_val = if let Ok(Some(expected_ty)) =
                    self.codegen_ctx.type_lowerer.lower_type(&target_ty)
                {
                    crate::values::coerce_value(
                        &self.codegen_ctx.builder,
                        Some(&self.codegen_ctx.module),
                        val,
                        expected_ty,
                        "assignment",
                    )
                    .unwrap_or(val)
                } else {
                    val
                };
                assignments::lower_assignment(self.codegen_ctx, *target, coerced_val)?;
            }
            SsaInstruction::BinaryOp {
                target,
                op,
                left,
                right,
            } => {
                let l_val = self.get_operand_value(left)?;
                let r_val = self.get_operand_value(right)?;
                let res_name = format!("v{}", target.0);

                let res_val = match op {
                    HirBinaryOp::Equal
                    | HirBinaryOp::NotEqual
                    | HirBinaryOp::Greater
                    | HirBinaryOp::Less
                    | HirBinaryOp::GreaterEqual
                    | HirBinaryOp::LessEqual => {
                        let cmp = comparisons::lower_comparison(
                            self.codegen_ctx,
                            *op,
                            l_val,
                            r_val,
                            &res_name,
                        )?;
                        cmp
                    }
                    _ => {
                        arithmetic::lower_binary_op(self.codegen_ctx, *op, l_val, r_val, &res_name)?
                    }
                };
                self.free_string_temporaries(&[left, right], &[l_val, r_val])?;

                self.codegen_ctx.value_cache.insert(*target, res_val);
            }
            SsaInstruction::UnaryOp { target, op, right } => {
                let r_val = self.get_operand_value(right)?;
                let res_name = format!("v{}", target.0);
                let res_val = arithmetic::lower_unary_op(self.codegen_ctx, *op, r_val, &res_name)?;
                self.codegen_ctx.value_cache.insert(*target, res_val);
            }
            SsaInstruction::Call {
                target,
                callee,
                args,
            } => {
                let mut evaluated_args = Vec::with_capacity(args.len());
                let mut evaluated_arg_types = Vec::with_capacity(args.len());
                for (arg_idx, arg) in args.iter().enumerate() {
                    let mut val = match arg {
                        salivo_ir::ssa::SsaOperand::Constant(
                            salivo_ir::mir::MirConstant::String(s),
                        ) => {
                            let is_writeval_str = (callee.contains("writeval_string")
                                || callee.contains("write_val_string")
                                || callee.ends_with("_string"))
                                && arg_idx == 2;
                            let expects_struct = is_writeval_str
                                || self
                                    .codegen_ctx
                                    .module
                                    .get_function(callee)
                                    .and_then(|f| {
                                        f.get_type()
                                            .get_param_types()
                                            .get(arg_idx)
                                            .map(|p| p.is_struct_type())
                                    })
                                    .unwrap_or(false);

                            if expects_struct {
                                let glob_ptr = self
                                    .codegen_ctx
                                    .globals
                                    .get_or_create_string(&self.codegen_ctx.builder, s);
                                let i64_type = self.codegen_ctx.context.i64_type();
                                let len_val = i64_type.const_int(s.len() as u64, false);
                                let zero_cap = i64_type.const_zero();

                                let struct_ty = self
                                    .codegen_ctx
                                    .module
                                    .get_function(callee)
                                    .and_then(|f| {
                                        f.get_type().get_param_types().get(arg_idx).copied()
                                    })
                                    .and_then(|p| {
                                        if p.is_struct_type() {
                                            Some(p.into_struct_type())
                                        } else {
                                            None
                                        }
                                    })
                                    .unwrap_or_else(|| {
                                        self.codegen_ctx
                                            .type_lowerer
                                            .lower_type(
                                                &salivo_semantic::types::SemanticType::String,
                                            )
                                            .ok()
                                            .flatten()
                                            .and_then(|t| {
                                                if t.is_struct_type() {
                                                    Some(t.into_struct_type())
                                                } else {
                                                    None
                                                }
                                            })
                                            .unwrap_or_else(|| {
                                                let p_i8 = self
                                                    .codegen_ctx
                                                    .context
                                                    .i8_type()
                                                    .ptr_type(inkwell::AddressSpace::default());
                                                let st = self
                                                    .codegen_ctx
                                                    .context
                                                    .opaque_struct_type("struct.String");
                                                if st.count_fields() == 0 {
                                                    st.set_body(
                                                        &[
                                                            p_i8.into(),
                                                            i64_type.into(),
                                                            i64_type.into(),
                                                        ],
                                                        false,
                                                    );
                                                }
                                                st
                                            })
                                    });

                                let mut struct_val = struct_ty.get_undef();
                                let field0_ty = struct_ty.get_field_type_at_index(0);
                                if field0_ty == Some(i64_type.into()) {
                                    let ptr_int = self
                                        .codegen_ctx
                                        .builder
                                        .build_ptr_to_int(glob_ptr, i64_type, "p2i")?;
                                    struct_val = self
                                        .codegen_ctx
                                        .builder
                                        .build_insert_value(struct_val, ptr_int, 0, "ins_ptr")?
                                        .into_struct_value();
                                } else {
                                    struct_val = self
                                        .codegen_ctx
                                        .builder
                                        .build_insert_value(struct_val, glob_ptr, 0, "ins_ptr")?
                                        .into_struct_value();
                                }
                                struct_val = self
                                    .codegen_ctx
                                    .builder
                                    .build_insert_value(struct_val, len_val, 1, "ins_len")?
                                    .into_struct_value();
                                if struct_ty.count_fields() >= 3 {
                                    struct_val = self
                                        .codegen_ctx
                                        .builder
                                        .build_insert_value(struct_val, zero_cap, 2, "ins_cap")?
                                        .into_struct_value();
                                }
                                struct_val.into()
                            } else {
                                self.get_operand_value(arg)?
                            }
                        }
                        _ => self.get_operand_value(arg)?,
                    };

                    if val.is_int_value() && val.into_int_value().get_type().get_bit_width() == 1 {
                        val = self
                            .codegen_ctx
                            .builder
                            .build_int_z_extend(
                                val.into_int_value(),
                                self.codegen_ctx.context.i64_type(),
                                "bool_zext",
                            )?
                            .into();
                    }
                    evaluated_args.push(val);
                    let arg_ty = match arg {
                        salivo_ir::ssa::SsaOperand::Variable(v) => self
                            .variables
                            .iter()
                            .find(|var| var.id == *v)
                            .map(|var| &var.ty),
                        _ => None,
                    };
                    evaluated_arg_types.push(arg_ty);
                }

                let target_ty =
                    target.and_then(|t| self.variables.iter().find(|v| v.id == t).map(|v| &v.ty));
                let ret_val = calls::lower_call(
                    self.codegen_ctx,
                    *target,
                    target_ty,
                    callee,
                    &evaluated_args,
                    &evaluated_arg_types,
                )?;
                let arg_refs: Vec<&salivo_ir::ssa::SsaOperand> = args.iter().collect();
                self.free_string_temporaries(&arg_refs, &evaluated_args)?;
                if let Some(target_id) = target {
                    if !self.codegen_ctx.value_cache.contains(*target_id) {
                        let final_val = if let Some(val) = ret_val {
                            val
                        } else {
                            self.codegen_ctx.context.i64_type().const_zero().into()
                        };
                        self.codegen_ctx.value_cache.insert(*target_id, final_val);
                    }
                }
            }
            SsaInstruction::Tuple { target, elements } => {
                self.lower_tuple(*target, elements)?;
            }
            SsaInstruction::Struct { target, fields } => {
                self.lower_struct(*target, fields)?;
            }
            SsaInstruction::Enum {
                target,
                variant_name,
                payload,
            } => {
                self.lower_enum(*target, variant_name, payload)?;
            }
            SsaInstruction::FieldAccess {
                target,
                object,
                member,
            } => {
                self.lower_field_access(*target, object, member)?;
            }
            SsaInstruction::Discriminant { target, object } => {
                self.lower_discriminant(*target, object)?;
            }
            SsaInstruction::DiscriminantTest {
                target,
                object,
                variant_name,
            } => {
                self.lower_discriminant_test(*target, object, variant_name)?;
            }
            SsaInstruction::VariantPayload {
                target,
                object,
                variant_name,
            } => {
                self.lower_variant_payload(*target, object, variant_name)?;
            }
            SsaInstruction::TupleExtract {
                target,
                object,
                index,
            } => {
                self.lower_tuple_extract(*target, object.clone(), *index)?;
            }
            // `await` is desugared to a runtime task join before IR (stackful tasks), and MIR
            // rejects any Await that survives; reaching one here is a compiler bug.
            SsaInstruction::Await { .. }
            | SsaInstruction::Suspend { .. }
            | SsaInstruction::Resume { .. } => {
                return Err(BackendError::InternalCompilerError {
                    message:
                        "async instruction reached codegen; await must be desugared to asyncJoin"
                            .to_string(),
                    location: "instructions/mod.rs:lower_instruction",
                });
            }
            SsaInstruction::FieldAssign {
                object,
                path,
                value,
            } => {
                self.lower_field_assign(object.clone(), path, value.clone())?;
            }
            SsaInstruction::LoadGlobal { target, name } => {
                self.lower_load_global(*target, name)?;
            }
            SsaInstruction::StoreGlobal(name, value) => {
                self.lower_store_global(name, value.clone())?;
            }

            SsaInstruction::Format { target, segments } => {
                self.lower_format(*target, segments)?;
                // Same-block string temporaries read by this Format are dead now
                let ops: Vec<&salivo_ir::ssa::SsaOperand> = segments
                    .iter()
                    .filter_map(|seg| match seg {
                        salivo_ir::ssa::SsaFormatSegment::Display { operand, .. }
                        | salivo_ir::ssa::SsaFormatSegment::Debug { operand, .. } => Some(operand),
                        _ => None,
                    })
                    .collect();
                let vals = ops
                    .iter()
                    .map(|o| self.get_operand_value(o))
                    .collect::<Result<Vec<_>, _>>()?;
                self.free_string_temporaries(&ops, &vals)?;
            }
        }
        Ok(())
    }

    /// Lower a first-class Format instruction
    fn lower_format(
        &mut self,
        target: salivo_ir::ssa::SsaVariableId,
        segments: &[salivo_ir::ssa::SsaFormatSegment],
    ) -> Result<(), BackendError> {
        let target_ty = self.get_variable_type(target).clone();
        let target_llvm_ty = self.codegen_ctx.type_lowerer.lower_type(&target_ty)?;

        if segments.is_empty() {
            let empty_str = self
                .codegen_ctx
                .builder
                .build_global_string_ptr("", "empty_str")?;
            let empty_val = crate::instructions::calls::to_i8_ptr(
                self.codegen_ctx,
                empty_str.as_pointer_value().into(),
            )?;
            let final_val = if let Some(target_llvm_ty) = target_llvm_ty {
                if target_llvm_ty.is_struct_type() {
                    let st = target_llvm_ty.into_struct_type();
                    let i64_type = self.codegen_ctx.context.i64_type();
                    let zero = i64_type.const_int(0, false);
                    let field0_ty = st.get_field_type_at_index(0);
                    let ptr_field: BasicValueEnum<'ctx> = if field0_ty == Some(i64_type.into()) {
                        // stdlib String: { ptr: 0, len: 1, cap: 2 }
                        self.codegen_ctx
                            .builder
                            .build_ptr_to_int(empty_val, i64_type, "p2i")?
                            .into()
                    } else {
                        // builtin String: { ptr: 0, len: 1, cap: 2 }
                        empty_val.into()
                    };
                    let mut struct_val = st.get_undef();
                    if field0_ty == Some(i64_type.into()) {
                        // stdlib: { ptr: 0, len: 1, cap: 2 }
                        struct_val = self
                            .codegen_ctx
                            .builder
                            .build_insert_value(struct_val, ptr_field, 0, "ins_ptr")?
                            .into_struct_value();
                        struct_val = self
                            .codegen_ctx
                            .builder
                            .build_insert_value(struct_val, zero, 1, "ins_len")?
                            .into_struct_value();
                        struct_val = self
                            .codegen_ctx
                            .builder
                            .build_insert_value(struct_val, zero, 2, "ins_cap")?
                            .into_struct_value();
                    } else {
                        // builtin: { ptr: 0, len: 1, cap: 2 }
                        struct_val = self
                            .codegen_ctx
                            .builder
                            .build_insert_value(struct_val, ptr_field, 0, "ins_ptr")?
                            .into_struct_value();
                        struct_val = self
                            .codegen_ctx
                            .builder
                            .build_insert_value(struct_val, zero, 1, "ins_len")?
                            .into_struct_value();
                        if st.count_fields() >= 3 {
                            struct_val = self
                                .codegen_ctx
                                .builder
                                .build_insert_value(struct_val, zero, 2, "ins_cap")?
                                .into_struct_value();
                        }
                    }
                    struct_val.into()
                } else {
                    empty_val.into()
                }
            } else {
                empty_val.into()
            };
            self.codegen_ctx.value_cache.insert(target, final_val);
            return Ok(());
        }

        let strlen_fn = self
            .codegen_ctx
            .module
            .get_function("strlen")
            .unwrap_or_else(|| {
                let i8_ptr = self
                    .codegen_ctx
                    .context
                    .i8_type()
                    .ptr_type(inkwell::AddressSpace::default());
                let fn_type = self
                    .codegen_ctx
                    .context
                    .i64_type()
                    .fn_type(&[i8_ptr.into()], false);
                self.codegen_ctx
                    .module
                    .add_function("strlen", fn_type, None)
            });

        let checked_add_fn = self
            .codegen_ctx
            .module
            .get_function("salivo_checked_add_len")
            .unwrap_or_else(|| {
                let i64_type = self.codegen_ctx.context.i64_type();
                let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
                self.codegen_ctx
                    .module
                    .add_function("salivo_checked_add_len", fn_type, None)
            });

        let alloc_fmt_buf_fn = self
            .codegen_ctx
            .module
            .get_function("salivo_alloc_format_buffer")
            .unwrap_or_else(|| {
                let i64_type = self.codegen_ctx.context.i64_type();
                let fn_type = i64_type.fn_type(&[i64_type.into()], false);
                self.codegen_ctx
                    .module
                    .add_function("salivo_alloc_format_buffer", fn_type, None)
            });

        let memcpy_fn = self
            .codegen_ctx
            .module
            .get_function("memcpy")
            .unwrap_or_else(|| {
                let i8_ptr = self
                    .codegen_ctx
                    .context
                    .i8_type()
                    .ptr_type(inkwell::AddressSpace::default());
                let i64_type = self.codegen_ctx.context.i64_type();
                let fn_type =
                    i8_ptr.fn_type(&[i8_ptr.into(), i8_ptr.into(), i64_type.into()], false);
                self.codegen_ctx
                    .module
                    .add_function("memcpy", fn_type, None)
            });

        let free_fn = self
            .codegen_ctx
            .module
            .get_function("salivo_free_format_temp")
            .unwrap_or_else(|| {
                let i8_ptr = self
                    .codegen_ctx
                    .context
                    .i8_type()
                    .ptr_type(inkwell::AddressSpace::default());
                let fn_type = self
                    .codegen_ctx
                    .context
                    .void_type()
                    .fn_type(&[i8_ptr.into()], false);
                self.codegen_ctx
                    .module
                    .add_function("salivo_free_format_temp", fn_type, None)
            });

        let snprintf_fn = self
            .codegen_ctx
            .module
            .get_function("snprintf")
            .unwrap_or_else(|| {
                let i32_type = self.codegen_ctx.context.i32_type();
                let i8_ptr = self
                    .codegen_ctx
                    .context
                    .i8_type()
                    .ptr_type(inkwell::AddressSpace::default());
                let i64_type = self.codegen_ctx.context.i64_type();
                let fn_type =
                    i32_type.fn_type(&[i8_ptr.into(), i64_type.into(), i8_ptr.into()], true);
                self.codegen_ctx
                    .module
                    .add_function("snprintf", fn_type, None)
            });

        let mut evaluated_ptrs = Vec::new();
        let mut is_dynamic = Vec::new();
        let mut len_vals = Vec::new();
        let mut total_len = self.codegen_ctx.context.i64_type().const_zero();

        for seg in segments {
            let (ptr, len_val, dyn_alloc) = match seg {
                salivo_ir::ssa::SsaFormatSegment::Literal(s) => {
                    let glob = self
                        .codegen_ctx
                        .builder
                        .build_global_string_ptr(s, "fmt_lit")?;
                    let ptr = crate::instructions::calls::to_i8_ptr(
                        self.codegen_ctx,
                        glob.as_pointer_value().into(),
                    )?;
                    let len = self
                        .codegen_ctx
                        .context
                        .i64_type()
                        .const_int(s.len() as u64, false);
                    (ptr, len, false)
                }
                salivo_ir::ssa::SsaFormatSegment::Display {
                    operand,
                    custom_formatter,
                }
                | salivo_ir::ssa::SsaFormatSegment::Debug {
                    operand,
                    custom_formatter,
                } => {
                    let val = self.get_operand_value(operand)?;
                    match custom_formatter {
                        Some(salivo_semantic::types::TraitFormatterTarget::Custom(
                            formatter_name,
                        )) => {
                            let target_ty = salivo_semantic::types::SemanticType::String;
                            let custom_res = crate::instructions::calls::lower_call(
                                self.codegen_ctx,
                                None,
                                Some(&target_ty),
                                formatter_name,
                                &[val],
                                &[None],
                            )?;
                            if let Some(ptr_val) = custom_res {
                                let (ptr, len) = if ptr_val.is_struct_value() {
                                    let st = ptr_val.into_struct_value();
                                    let p_cast = crate::instructions::calls::to_i8_ptr(
                                        self.codegen_ctx,
                                        ptr_val,
                                    )?;
                                    let l = self
                                        .codegen_ctx
                                        .builder
                                        .build_extract_value(st, 1, "extract_len")?
                                        .into_int_value();
                                    (p_cast, l)
                                } else {
                                    let p_cast = crate::instructions::calls::to_i8_ptr(
                                        self.codegen_ctx,
                                        ptr_val,
                                    )?;
                                    let len_call = self.codegen_ctx.builder.build_call(
                                        strlen_fn,
                                        &[p_cast.into()],
                                        "str_len",
                                    )?;
                                    (
                                        p_cast,
                                        len_call
                                            .try_as_basic_value()
                                            .left()
                                            .unwrap()
                                            .into_int_value(),
                                    )
                                };
                                (ptr, len, true)
                            } else {
                                let bit_width = if val.is_int_value() {
                                    val.into_int_value().get_type().get_bit_width()
                                } else {
                                    0
                                };
                                if val.is_int_value() && bit_width == 1 {
                                    let true_str = self
                                        .codegen_ctx
                                        .builder
                                        .build_global_string_ptr("true", "str_true")?;
                                    let false_str = self
                                        .codegen_ctx
                                        .builder
                                        .build_global_string_ptr("false", "str_false")?;
                                    let sel = self.codegen_ctx.builder.build_select(
                                        val.into_int_value(),
                                        true_str.as_pointer_value(),
                                        false_str.as_pointer_value(),
                                        "bool_str",
                                    )?;
                                    let ptr = sel.into_pointer_value();
                                    let len_4 =
                                        self.codegen_ctx.context.i64_type().const_int(4, false);
                                    let len_5 =
                                        self.codegen_ctx.context.i64_type().const_int(5, false);
                                    let len_val = self
                                        .codegen_ctx
                                        .builder
                                        .build_select(
                                            val.into_int_value(),
                                            len_4,
                                            len_5,
                                            "bool_len",
                                        )?
                                        .into_int_value();
                                    (ptr, len_val, false)
                                } else if val.is_int_value() {
                                    let int_val = if bit_width < 64 {
                                        self.codegen_ctx.builder.build_int_s_extend(
                                            val.into_int_value(),
                                            self.codegen_ctx.context.i64_type(),
                                            "sext_int",
                                        )?
                                    } else {
                                        val.into_int_value()
                                    };
                                    let buf = self.codegen_ctx.builder.build_alloca(
                                        self.codegen_ctx.context.i8_type().array_type(32),
                                        "int_fmt_buf",
                                    )?;
                                    let i8_ptr_ty = self
                                        .codegen_ctx
                                        .context
                                        .i8_type()
                                        .ptr_type(inkwell::AddressSpace::default());
                                    let buf_ptr = self
                                        .codegen_ctx
                                        .builder
                                        .build_pointer_cast(buf, i8_ptr_ty, "buf_ptr")?;
                                    let fmt = self
                                        .codegen_ctx
                                        .builder
                                        .build_global_string_ptr("%lld", "fmt_lld")?;
                                    let call_res = self.codegen_ctx.builder.build_call(
                                        snprintf_fn,
                                        &[
                                            buf_ptr.into(),
                                            self.codegen_ctx
                                                .context
                                                .i64_type()
                                                .const_int(32, false)
                                                .into(),
                                            fmt.as_pointer_value().into(),
                                            int_val.into(),
                                        ],
                                        "snprintf_call",
                                    )?;
                                    let len_i32 = call_res
                                        .try_as_basic_value()
                                        .left()
                                        .unwrap()
                                        .into_int_value();
                                    let len_i64 = self.codegen_ctx.builder.build_int_s_extend(
                                        len_i32,
                                        self.codegen_ctx.context.i64_type(),
                                        "len_i64",
                                    )?;
                                    (buf_ptr, len_i64, false)
                                } else if val.is_float_value() {
                                    let buf = self.codegen_ctx.builder.build_alloca(
                                        self.codegen_ctx.context.i8_type().array_type(64),
                                        "float_fmt_buf",
                                    )?;
                                    let i8_ptr_ty = self
                                        .codegen_ctx
                                        .context
                                        .i8_type()
                                        .ptr_type(inkwell::AddressSpace::default());
                                    let buf_ptr = self
                                        .codegen_ctx
                                        .builder
                                        .build_pointer_cast(buf, i8_ptr_ty, "buf_ptr")?;
                                    let fmt = self
                                        .codegen_ctx
                                        .builder
                                        .build_global_string_ptr("%f", "fmt_f")?;
                                    let call_res = self.codegen_ctx.builder.build_call(
                                        snprintf_fn,
                                        &[
                                            buf_ptr.into(),
                                            self.codegen_ctx
                                                .context
                                                .i64_type()
                                                .const_int(64, false)
                                                .into(),
                                            fmt.as_pointer_value().into(),
                                            val.into(),
                                        ],
                                        "snprintf_float",
                                    )?;
                                    let len_i32 = call_res
                                        .try_as_basic_value()
                                        .left()
                                        .unwrap()
                                        .into_int_value();
                                    let len_i64 = self.codegen_ctx.builder.build_int_s_extend(
                                        len_i32,
                                        self.codegen_ctx.context.i64_type(),
                                        "len_i64",
                                    )?;
                                    (buf_ptr, len_i64, false)
                                } else if val.is_struct_value() {
                                    let ptr = crate::instructions::calls::to_i8_ptr(
                                        self.codegen_ctx,
                                        val,
                                    )?;
                                    let len = self
                                        .codegen_ctx
                                        .builder
                                        .build_extract_value(
                                            val.into_struct_value(),
                                            1,
                                            "extract_len",
                                        )?
                                        .into_int_value();
                                    (ptr, len, false)
                                } else {
                                    let ptr = crate::instructions::calls::to_i8_ptr(
                                        self.codegen_ctx,
                                        val,
                                    )?;
                                    let len_call = self.codegen_ctx.builder.build_call(
                                        strlen_fn,
                                        &[ptr.into()],
                                        "str_len",
                                    )?;
                                    (
                                        ptr,
                                        len_call
                                            .try_as_basic_value()
                                            .left()
                                            .unwrap()
                                            .into_int_value(),
                                        false,
                                    )
                                }
                            }
                        }
                        Some(salivo_semantic::types::TraitFormatterTarget::DebugEscape) => {
                            let str_ptr =
                                crate::instructions::calls::to_i8_ptr(self.codegen_ctx, val)?;
                            let debug_fn =
                                crate::instructions::calls::get_or_declare_salivo_debug_str(
                                    self.codegen_ctx,
                                );
                            let call_res = self
                                .codegen_ctx
                                .builder
                                .build_call(debug_fn, &[str_ptr.into()], "debugstr_res")?
                                .try_as_basic_value()
                                .left()
                                .unwrap();
                            let p_cast =
                                crate::instructions::calls::to_i8_ptr(self.codegen_ctx, call_res)?;
                            let len_call = self.codegen_ctx.builder.build_call(
                                strlen_fn,
                                &[p_cast.into()],
                                "str_len",
                            )?;
                            (
                                p_cast,
                                len_call
                                    .try_as_basic_value()
                                    .left()
                                    .unwrap()
                                    .into_int_value(),
                                true,
                            )
                        }
                        Some(salivo_semantic::types::TraitFormatterTarget::Primitive) | None => {
                            if let salivo_ir::ssa::SsaOperand::Constant(
                                salivo_ir::mir::MirConstant::String(s),
                            ) = operand
                            {
                                let glob = self
                                    .codegen_ctx
                                    .builder
                                    .build_global_string_ptr(s, "fmt_str_const")?;
                                let ptr = crate::instructions::calls::to_i8_ptr(
                                    self.codegen_ctx,
                                    glob.as_pointer_value().into(),
                                )?;
                                let len = self
                                    .codegen_ctx
                                    .context
                                    .i64_type()
                                    .const_int(s.len() as u64, false);
                                (ptr, len, false)
                            } else {
                                let bit_width = if val.is_int_value() {
                                    val.into_int_value().get_type().get_bit_width()
                                } else {
                                    0
                                };
                                if val.is_int_value() && bit_width == 1 {
                                    let true_str = self
                                        .codegen_ctx
                                        .builder
                                        .build_global_string_ptr("true", "str_true")?;
                                    let false_str = self
                                        .codegen_ctx
                                        .builder
                                        .build_global_string_ptr("false", "str_false")?;
                                    let sel = self.codegen_ctx.builder.build_select(
                                        val.into_int_value(),
                                        true_str.as_pointer_value(),
                                        false_str.as_pointer_value(),
                                        "bool_str",
                                    )?;
                                    let ptr = sel.into_pointer_value();
                                    let len_4 =
                                        self.codegen_ctx.context.i64_type().const_int(4, false);
                                    let len_5 =
                                        self.codegen_ctx.context.i64_type().const_int(5, false);
                                    let len_val = self
                                        .codegen_ctx
                                        .builder
                                        .build_select(
                                            val.into_int_value(),
                                            len_4,
                                            len_5,
                                            "bool_len",
                                        )?
                                        .into_int_value();
                                    (ptr, len_val, false)
                                } else if val.is_int_value() {
                                    let int_val = if bit_width < 64 {
                                        self.codegen_ctx.builder.build_int_s_extend(
                                            val.into_int_value(),
                                            self.codegen_ctx.context.i64_type(),
                                            "sext_int",
                                        )?
                                    } else {
                                        val.into_int_value()
                                    };
                                    let buf = self.codegen_ctx.builder.build_alloca(
                                        self.codegen_ctx.context.i8_type().array_type(32),
                                        "int_fmt_buf",
                                    )?;
                                    let i8_ptr_ty = self
                                        .codegen_ctx
                                        .context
                                        .i8_type()
                                        .ptr_type(inkwell::AddressSpace::default());
                                    let buf_ptr = self
                                        .codegen_ctx
                                        .builder
                                        .build_pointer_cast(buf, i8_ptr_ty, "buf_ptr")?;
                                    let fmt = self
                                        .codegen_ctx
                                        .builder
                                        .build_global_string_ptr("%lld", "fmt_lld")?;
                                    let call_res = self.codegen_ctx.builder.build_call(
                                        snprintf_fn,
                                        &[
                                            buf_ptr.into(),
                                            self.codegen_ctx
                                                .context
                                                .i64_type()
                                                .const_int(32, false)
                                                .into(),
                                            fmt.as_pointer_value().into(),
                                            int_val.into(),
                                        ],
                                        "snprintf_call",
                                    );
                                    let len_i32 = call_res?
                                        .try_as_basic_value()
                                        .left()
                                        .unwrap()
                                        .into_int_value();
                                    let len_i64 = self.codegen_ctx.builder.build_int_s_extend(
                                        len_i32,
                                        self.codegen_ctx.context.i64_type(),
                                        "len_i64",
                                    )?;
                                    (buf_ptr, len_i64, false)
                                } else if val.is_float_value() {
                                    let buf = self.codegen_ctx.builder.build_alloca(
                                        self.codegen_ctx.context.i8_type().array_type(64),
                                        "float_fmt_buf",
                                    )?;
                                    let i8_ptr_ty = self
                                        .codegen_ctx
                                        .context
                                        .i8_type()
                                        .ptr_type(inkwell::AddressSpace::default());
                                    let buf_ptr = self
                                        .codegen_ctx
                                        .builder
                                        .build_pointer_cast(buf, i8_ptr_ty, "buf_ptr")?;
                                    let fmt = self
                                        .codegen_ctx
                                        .builder
                                        .build_global_string_ptr("%f", "fmt_f")?;
                                    let call_res = self.codegen_ctx.builder.build_call(
                                        snprintf_fn,
                                        &[
                                            buf_ptr.into(),
                                            self.codegen_ctx
                                                .context
                                                .i64_type()
                                                .const_int(64, false)
                                                .into(),
                                            fmt.as_pointer_value().into(),
                                            val.into(),
                                        ],
                                        "snprintf_float",
                                    );
                                    let len_i32 = call_res?
                                        .try_as_basic_value()
                                        .left()
                                        .unwrap()
                                        .into_int_value();
                                    let len_i64 = self.codegen_ctx.builder.build_int_s_extend(
                                        len_i32,
                                        self.codegen_ctx.context.i64_type(),
                                        "len_i64",
                                    )?;
                                    (buf_ptr, len_i64, false)
                                } else if val.is_struct_value() {
                                    let ptr = crate::instructions::calls::to_i8_ptr(
                                        self.codegen_ctx,
                                        val,
                                    )?;
                                    let len = self
                                        .codegen_ctx
                                        .builder
                                        .build_extract_value(
                                            val.into_struct_value(),
                                            1,
                                            "extract_len",
                                        )?
                                        .into_int_value();
                                    (ptr, len, false)
                                } else {
                                    let ptr = crate::instructions::calls::to_i8_ptr(
                                        self.codegen_ctx,
                                        val,
                                    )?;
                                    let len_call = self.codegen_ctx.builder.build_call(
                                        strlen_fn,
                                        &[ptr.into()],
                                        "str_len",
                                    )?;
                                    (
                                        ptr,
                                        len_call
                                            .try_as_basic_value()
                                            .left()
                                            .unwrap()
                                            .into_int_value(),
                                        false,
                                    )
                                }
                            }
                        }
                    }
                }
            };

            evaluated_ptrs.push(ptr);
            is_dynamic.push(dyn_alloc);
            len_vals.push(len_val);
            total_len = self
                .codegen_ctx
                .builder
                .build_call(
                    checked_add_fn,
                    &[total_len.into(), len_val.into()],
                    "checked_total_len",
                )?
                .try_as_basic_value()
                .left()
                .unwrap()
                .into_int_value();
        }

        let alloc_call = self.codegen_ctx.builder.build_call(
            alloc_fmt_buf_fn,
            &[total_len.into()],
            "salivo_alloc_res",
        )?;
        let dest_addr = alloc_call
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();
        let i8_ptr_type = self
            .codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::default());
        let dest_ptr =
            self.codegen_ctx
                .builder
                .build_int_to_ptr(dest_addr, i8_ptr_type, "dest_ptr")?;

        let mut current_dest = dest_ptr;
        for (i, ptr) in evaluated_ptrs.iter().enumerate() {
            let len = len_vals[i];
            self.codegen_ctx.builder.build_call(
                memcpy_fn,
                &[current_dest.into(), (*ptr).into(), len.into()],
                "memcpy_call",
            )?;

            current_dest = unsafe {
                self.codegen_ctx.builder.build_gep(
                    self.codegen_ctx.context.i8_type(),
                    current_dest,
                    &[len],
                    "next_dest",
                )?
            };

            if is_dynamic[i] {
                self.codegen_ctx
                    .builder
                    .build_call(free_fn, &[(*ptr).into()], "free_tmp")?;
            }
        }

        let zero8 = self.codegen_ctx.context.i8_type().const_zero();
        self.codegen_ctx.builder.build_store(current_dest, zero8)?;

        let final_val = if let Some(target_llvm_ty) = target_llvm_ty {
            if target_llvm_ty.is_struct_type() {
                let st = target_llvm_ty.into_struct_type();
                let i64_type = self.codegen_ctx.context.i64_type();
                let field0_ty = st.get_field_type_at_index(0);
                let field0_is_i64 = field0_ty == Some(i64_type.into());

                let mut struct_val = st.get_undef();
                if field0_is_i64 {
                    // stdlib String layout: { ptr: 0, len: 1, cap: 2 }
                    struct_val = self
                        .codegen_ctx
                        .builder
                        .build_insert_value(struct_val, dest_addr, 0, "ins_ptr")?
                        .into_struct_value();
                    struct_val = self
                        .codegen_ctx
                        .builder
                        .build_insert_value(struct_val, total_len, 1, "ins_len")?
                        .into_struct_value();
                    struct_val = self
                        .codegen_ctx
                        .builder
                        .build_insert_value(struct_val, total_len, 2, "ins_cap")?
                        .into_struct_value();
                } else {
                    // Builtin String has fields: { ptr(i8*): 0, len: 1, cap: 2 }
                    struct_val = self
                        .codegen_ctx
                        .builder
                        .build_insert_value(struct_val, dest_ptr, 0, "ins_ptr")?
                        .into_struct_value();
                    struct_val = self
                        .codegen_ctx
                        .builder
                        .build_insert_value(struct_val, total_len, 1, "ins_len")?
                        .into_struct_value();
                    if st.count_fields() >= 3 {
                        struct_val = self
                            .codegen_ctx
                            .builder
                            .build_insert_value(struct_val, total_len, 2, "ins_cap")?
                            .into_struct_value();
                    }
                }
                struct_val.into()
            } else {
                dest_ptr.into()
            }
        } else {
            dest_ptr.into()
        };

        self.codegen_ctx.value_cache.insert(target, final_val);
        Ok(())
    }

    /// Lower a Tuple construction: builds an LLVM struct value from elements using insertvalue.
    fn lower_tuple(
        &mut self,
        target: salivo_ir::ssa::SsaVariableId,
        elements: &[SsaOperand],
    ) -> Result<(), BackendError> {
        let target_ty = self.get_variable_type(target).clone();
        let llvm_type = self
            .codegen_ctx
            .type_lowerer
            .lower_type(&target_ty)?
            .ok_or_else(|| BackendError::TypeLoweringError {
                type_name: target_ty.to_string(),
                reason: "Tuple cannot be Void".to_string(),
            })?;

        let struct_type = crate::types::to_struct_type(llvm_type, self.codegen_ctx.context);
        let mut aggregate = struct_type.get_undef();
        for (i, elem_operand) in elements.iter().enumerate() {
            let elem_raw = self.get_operand_value(elem_operand)?;
            let expected_ty = struct_type.get_field_type_at_index(i as u32).unwrap();
            let elem_val = crate::values::coerce_value(
                &self.codegen_ctx.builder,
                Some(&self.codegen_ctx.module),
                elem_raw,
                expected_ty,
                &format!("lower_tuple index {}", i),
            )?;
            aggregate = self
                .codegen_ctx
                .builder
                .build_insert_value(aggregate, elem_val, i as u32, &format!("tuple.{}", i))?
                .into_struct_value();
        }

        self.codegen_ctx
            .value_cache
            .insert(target, aggregate.into());
        Ok(())
    }

    /// Lower a Tuple extraction: builds an LLVM extractvalue instruction.
    fn lower_tuple_extract(
        &mut self,
        target: salivo_ir::ssa::SsaVariableId,
        object: SsaOperand,
        index: usize,
    ) -> Result<(), BackendError> {
        let object_val = self.get_operand_value(&object)?;

        let extracted = if let BasicValueEnum::StructValue(s) = object_val {
            self.codegen_ctx
                .builder
                .build_extract_value(s, index as u32, &format!("extract.{}", index))
                .map_err(|e| BackendError::InternalCompilerError {
                    message: format!("lower_tuple_extract failed: {}", e),
                    location: "mod.rs",
                })?
        } else {
            return Err(BackendError::InternalCompilerError {
                message: "lower_tuple_extract target operand is not a struct".to_string(),
                location: "mod.rs",
            });
        };

        self.codegen_ctx.value_cache.insert(target, extracted);
        Ok(())
    }

    /// Lower a Struct construction: creates an aggregate value for named fields.
    fn lower_struct(
        &mut self,
        target: salivo_ir::ssa::SsaVariableId,
        fields: &std::collections::HashMap<String, SsaOperand>,
    ) -> Result<(), BackendError> {
        let mut target_ty = self.get_variable_type(target).clone();

        // If target_ty is Unknown, try to match by field names in semantic_model.types
        if matches!(target_ty, salivo_semantic::types::SemanticType::Unknown) && !fields.is_empty()
        {
            let field_keys: std::collections::HashSet<&String> = fields.keys().collect();
            for (type_name, sym) in &self.codegen_ctx.semantic_model.types {
                if let salivo_semantic::symbol_table::Symbol::Struct {
                    fields: def_fields, ..
                } = sym
                {
                    let def_keys: std::collections::HashSet<&String> = def_fields.keys().collect();
                    if def_keys == field_keys {
                        target_ty = salivo_semantic::types::SemanticType::Struct(type_name.clone());
                        break;
                    }
                }
            }
        }

        let llvm_type = self
            .codegen_ctx
            .type_lowerer
            .lower_type(&target_ty)?
            .ok_or_else(|| BackendError::TypeLoweringError {
                type_name: target_ty.to_string(),
                reason: "Struct cannot be Void".to_string(),
            })?;

        let mut struct_type = crate::types::to_struct_type(llvm_type, self.codegen_ctx.context);

        let base_name = match &target_ty {
            salivo_semantic::types::SemanticType::Struct(name) => name.clone(),
            salivo_semantic::types::SemanticType::GenericInstance { base_name, .. } => {
                base_name.clone()
            }
            _ => "".to_string(),
        };

        let mut def_field_names: Vec<String> = Vec::new();
        if !base_name.is_empty() {
            let symbol_opt = self
                .codegen_ctx
                .semantic_model
                .types
                .get(&base_name)
                .or_else(|| {
                    let mut sorted_types: Vec<_> =
                        self.codegen_ctx.semantic_model.types.iter().collect();
                    sorted_types.sort_by_key(|(k, _)| k.as_str());
                    sorted_types.iter().find_map(|(fqn, sym)| {
                        let clean_fqn = fqn.split('<').next().unwrap_or(fqn);
                        let fqn_base = if let Some(pos) = clean_fqn.find('_') {
                            &clean_fqn[..pos]
                        } else {
                            clean_fqn
                        };
                        let fqn_base_leaf = fqn_base.split('.').last().unwrap_or(fqn_base);
                        let base_leaf = base_name.split('.').last().unwrap_or(&base_name);
                        if fqn_base == base_name
                            || fqn_base.ends_with(&format!(".{}", base_name))
                            || fqn_base_leaf == base_leaf
                        {
                            Some(*sym)
                        } else {
                            None
                        }
                    })
                });
            if let Some(salivo_semantic::symbol_table::Symbol::Struct {
                fields: def_fields, ..
            }) = symbol_opt
            {
                let is_hash_map = base_name == "HashMap"
                    || base_name.ends_with(".HashMap")
                    || base_name.starts_with("HashMap_")
                    || base_name.contains(".HashMap_");
                if base_name == "String" || base_name.ends_with(".String") {
                    def_field_names = vec!["ptr".to_string(), "len".to_string(), "cap".to_string()];
                } else if base_name == "StrSlice"
                    || base_name.ends_with(".StrSlice")
                    || base_name == "ByteSlice"
                    || base_name.ends_with(".ByteSlice")
                {
                    def_field_names = vec!["ptr".to_string(), "len".to_string()];
                } else if is_hash_map {
                    def_field_names = vec![
                        "buckets_address".to_string(),
                        "bucket_count".to_string(),
                        "length".to_string(),
                    ];
                } else {
                    def_field_names = def_fields.keys().cloned().collect();
                }
            }
        } else if let salivo_semantic::types::SemanticType::AnonymousStruct(fields_vec) = &target_ty
        {
            def_field_names = fields_vec.iter().map(|(n, _)| n.clone()).collect();
            def_field_names.sort();
        }

        // Sort SSA fields alphabetically by name (matches LLVM struct field order)
        let mut sorted_ssa_fields: Vec<_> = fields.iter().collect();
        sorted_ssa_fields.sort_by_key(|(k, _)| k.as_str());

        if struct_type.count_fields() < sorted_ssa_fields.len() as u32 {
            let mut field_types: Vec<inkwell::types::BasicTypeEnum<'ctx>> = Vec::new();
            for (_, operand) in &sorted_ssa_fields {
                let val = self.get_operand_value(operand)?;
                field_types.push(val.get_type());
            }
            struct_type = self.codegen_ctx.context.struct_type(&field_types, false);
        }

        let mut aggregate = struct_type.const_zero();

        for (i, (field_name, field_operand)) in sorted_ssa_fields.iter().enumerate() {
            let field_index = if !def_field_names.is_empty() {
                def_field_names
                    .iter()
                    .position(|k| k == *field_name)
                    .unwrap_or(i) as u32
            } else {
                i as u32
            };
            let field_raw = self.get_operand_value(field_operand)?;
            let expected_ty = match struct_type.get_field_type_at_index(field_index) {
                Some(ty) => ty,
                None => field_raw.get_type(),
            };
            let field_val = if field_raw.is_int_value()
                && field_raw.into_int_value().is_const()
                && field_raw.into_int_value().get_zero_extended_constant() == Some(0)
                && (expected_ty.is_struct_type()
                    || expected_ty.is_pointer_type()
                    || expected_ty.is_array_type())
            {
                crate::types::const_zero_of_basic_type(expected_ty)
            } else {
                crate::values::coerce_value(
                    &self.codegen_ctx.builder,
                    Some(&self.codegen_ctx.module),
                    field_raw,
                    expected_ty,
                    &format!("lower_struct field '{}'", field_name),
                )?
            };
            aggregate = self
                .codegen_ctx
                .builder
                .build_insert_value(
                    aggregate,
                    field_val,
                    field_index,
                    &format!("struct.{}", field_index),
                )?
                .into_struct_value();
        }

        self.codegen_ctx
            .value_cache
            .insert(target, aggregate.into());
        Ok(())
    }

    /// Lower an Enum construction: builds a tagged-union value.
    ///
    /// Layout: { i32 tag, [N x i8] payload }
    /// 1. Alloca the enum type
    /// 2. Store the discriminant tag (variant index)
    /// 3. If payload exists, bitcast the payload area and store payload fields
    /// 4. Load the result as a value
    /// An enum payload field's value. A string literal (or a variable still holding one) is a bare
    /// pointer, but the variant's field is a String struct that the match arm reads back.
    fn get_payload_value(&mut self, op: &SsaOperand) -> Result<BasicValueEnum<'ctx>, BackendError> {
        let val = self.get_operand_value(op)?;
        if val.is_pointer_value() {
            let is_string = match op {
                SsaOperand::Constant(salivo_ir::mir::MirConstant::String(_)) => true,
                SsaOperand::Variable(v) => matches!(
                    self.get_variable_type(*v),
                    salivo_semantic::types::SemanticType::String
                ),
                _ => false,
            };
            if is_string {
                if let Some(string_ty) = self
                    .codegen_ctx
                    .type_lowerer
                    .lower_type(&salivo_semantic::types::SemanticType::String)?
                {
                    return crate::values::coerce_value(
                        &self.codegen_ctx.builder,
                        Some(&self.codegen_ctx.module),
                        val,
                        string_ty,
                        "enum payload",
                    );
                }
            }
        }
        Ok(val)
    }

    fn lower_enum(
        &mut self,
        target: salivo_ir::ssa::SsaVariableId,
        variant_name: &str,
        payload: &Option<salivo_ir::ssa::SsaVariantPayload>,
    ) -> Result<(), BackendError> {
        let target_ty = self.get_variable_type(target).clone();
        let llvm_type = self
            .codegen_ctx
            .type_lowerer
            .lower_type(&target_ty)?
            .ok_or_else(|| BackendError::TypeLoweringError {
                type_name: target_ty.to_string(),
                reason: "Enum cannot be Void".to_string(),
            })?;

        let struct_type = crate::types::to_struct_type(llvm_type, self.codegen_ctx.context);

        // Determine variant index from the enum name + variant name
        let enum_name = match &target_ty {
            salivo_semantic::types::SemanticType::Enum(name) => name.clone(),
            salivo_semantic::types::SemanticType::GenericInstance { base_name, .. } => {
                base_name.clone()
            }
            salivo_semantic::types::SemanticType::Struct(name) => name.clone(),
            _ => {
                let mut found_name = String::new();
                let mut sorted_types: Vec<_> =
                    self.codegen_ctx.semantic_model.types.iter().collect();
                sorted_types.sort_by_key(|(k, _)| k.as_str());
                for (name, sym) in sorted_types {
                    if let salivo_semantic::symbol_table::Symbol::Enum { variants, .. } = sym {
                        if variants.contains_key(variant_name) {
                            found_name = name.clone();
                            break;
                        }
                    }
                }
                if found_name.is_empty() {
                    variant_name.to_string()
                } else {
                    found_name
                }
            }
        };

        let variant_index = self.get_variant_index(&enum_name, variant_name)?;

        // Alloca the enum struct
        let alloca = {
            let current_bb = self.codegen_ctx.builder.get_insert_block().unwrap();
            let func = current_bb.get_parent().unwrap();
            let entry_bb = func.get_first_basic_block().unwrap();
            let alloc_builder = self.codegen_ctx.context.create_builder();
            if let Some(inst) = entry_bb.get_first_instruction() {
                alloc_builder.position_before(&inst);
            } else {
                alloc_builder.position_at_end(entry_bb);
            }
            alloc_builder.build_alloca(struct_type, &format!("enum.{}", target.0))
        }?;

        // Store the discriminant tag (field 0 = i32)
        let tag_ptr =
            self.codegen_ctx
                .builder
                .build_struct_gep(struct_type, alloca, 0, "tag_ptr")?;
        let tag_val = self
            .codegen_ctx
            .context
            .i32_type()
            .const_int(variant_index as u64, false);
        let typed_tag_ptr = self
            .codegen_ctx
            .builder
            .build_bitcast(
                tag_ptr,
                tag_val
                    .get_type()
                    .ptr_type(inkwell::AddressSpace::default()),
                "tag_ptr_cast",
            )?
            .into_pointer_value();
        self.codegen_ctx
            .builder
            .build_store(typed_tag_ptr, tag_val)?;

        // Store payload if present (field 1 = [N x i8])
        if let Some(pl) = payload {
            // Only store payload if the struct has a payload field (field count > 1)
            if struct_type.count_fields() > 1 {
                let payload_ptr = self.codegen_ctx.builder.build_struct_gep(
                    struct_type,
                    alloca,
                    1,
                    "payload_ptr",
                )?;

                match pl {
                    salivo_ir::ssa::SsaVariantPayload::Tuple(args) => {
                        if args.len() == 1 {
                            // Single payload: cast payload_ptr to the payload type and store
                            let mut val = self.get_payload_value(&args[0])?;
                            let val_ty = val.get_type();

                            // Check if it's a recursive occurrence (same type as the enum we are constructing)
                            if val_ty == struct_type.into() {
                                let mut alloc_fn = self.codegen_ctx.module.get_function("malloc");
                                if alloc_fn.is_none() {
                                    let fn_type = self
                                        .codegen_ctx
                                        .context
                                        .i8_type()
                                        .ptr_type(inkwell::AddressSpace::default())
                                        .fn_type(
                                            &[self.codegen_ctx.context.i64_type().into()],
                                            false,
                                        );
                                    alloc_fn = Some(
                                        self.codegen_ctx
                                            .module
                                            .add_function("malloc", fn_type, None),
                                    );
                                }
                                let size = self
                                    .codegen_ctx
                                    .target_machine
                                    .get_target_data()
                                    .get_store_size(&val_ty);
                                let size_val =
                                    self.codegen_ctx.context.i64_type().const_int(size, false);
                                let ptr_val = self
                                    .codegen_ctx
                                    .builder
                                    .build_call(alloc_fn.unwrap(), &[size_val.into()], "box_alloc")?
                                    .try_as_basic_value()
                                    .left()
                                    .unwrap()
                                    .into_pointer_value();
                                let box_ptr = self
                                    .codegen_ctx
                                    .builder
                                    .build_bitcast(
                                        ptr_val,
                                        crate::types::to_struct_type(
                                            val_ty,
                                            self.codegen_ctx.context,
                                        )
                                        .ptr_type(inkwell::AddressSpace::default()),
                                        "box_cast",
                                    )?
                                    .into_pointer_value();
                                self.codegen_ctx.builder.build_store(box_ptr, val)?;
                                val = ptr_val.into();
                            }

                            let mut store_val = val;
                            if store_val.is_int_value()
                                && store_val.into_int_value().get_type().get_bit_width() == 1
                            {
                                store_val = self
                                    .codegen_ctx
                                    .builder
                                    .build_int_z_extend(
                                        store_val.into_int_value(),
                                        self.codegen_ctx.context.i8_type(),
                                        "zext_bool",
                                    )?
                                    .into();
                            }
                            let typed_ptr = self.codegen_ctx.builder.build_bitcast(
                                payload_ptr,
                                store_val
                                    .get_type()
                                    .ptr_type(inkwell::AddressSpace::default()),
                                "payload_cast",
                            )?;
                            self.codegen_ctx
                                .builder
                                .build_store(typed_ptr.into_pointer_value(), store_val)?;
                        } else {
                            // Multi-element tuple payload: build a tuple struct and store it
                            let mut vals = Vec::new();
                            let mut types = Vec::new();
                            for arg in args {
                                let mut v = self.get_payload_value(arg)?;
                                let mut ty = v.get_type();

                                if ty == struct_type.into() {
                                    let alloc_func =
                                        crate::runtime::RuntimeBinder::new(self.codegen_ctx)
                                            .get_or_declare_alloc()?;
                                    let size = self
                                        .codegen_ctx
                                        .target_machine
                                        .get_target_data()
                                        .get_store_size(&ty);
                                    let size_val =
                                        self.codegen_ctx.context.i64_type().const_int(size, false);
                                    let ptr_val = self
                                        .codegen_ctx
                                        .builder
                                        .build_call(alloc_func, &[size_val.into()], "box_alloc")?
                                        .try_as_basic_value()
                                        .left()
                                        .unwrap()
                                        .into_pointer_value();
                                    let box_ptr = self
                                        .codegen_ctx
                                        .builder
                                        .build_bitcast(
                                            ptr_val,
                                            crate::types::to_struct_type(
                                                ty,
                                                self.codegen_ctx.context,
                                            )
                                            .ptr_type(inkwell::AddressSpace::default()),
                                            "box_cast",
                                        )?
                                        .into_pointer_value();
                                    self.codegen_ctx.builder.build_store(box_ptr, v)?;
                                    v = ptr_val.into();
                                    ty = v.get_type();
                                }

                                types.push(ty);
                                vals.push(v);
                            }
                            let tuple_type = self.codegen_ctx.context.struct_type(&types, false);
                            let typed_ptr = self.codegen_ctx.builder.build_bitcast(
                                payload_ptr,
                                tuple_type.ptr_type(inkwell::AddressSpace::default()),
                                "payload_cast",
                            )?;
                            let mut agg = tuple_type.get_undef();
                            for (i, v) in vals.iter().enumerate() {
                                agg = self
                                    .codegen_ctx
                                    .builder
                                    .build_insert_value(agg, *v, i as u32, &format!("tpl.{}", i))?
                                    .into_struct_value();
                            }
                            self.codegen_ctx
                                .builder
                                .build_store(typed_ptr.into_pointer_value(), agg)?;
                        }
                    }
                    salivo_ir::ssa::SsaVariantPayload::Struct(fields) => {
                        // Build a struct from sorted fields and store it
                        let mut sorted: Vec<_> = fields.iter().collect();
                        sorted.sort_by_key(|(k, _)| k.as_str());
                        let mut vals = Vec::new();
                        let mut types = Vec::new();
                        for (_, arg) in sorted {
                            let mut v = self.get_payload_value(arg)?;
                            let mut ty = v.get_type();

                            if ty == struct_type.into() {
                                let alloc_func =
                                    crate::runtime::RuntimeBinder::new(self.codegen_ctx)
                                        .get_or_declare_alloc()?;
                                let size = self
                                    .codegen_ctx
                                    .target_machine
                                    .get_target_data()
                                    .get_store_size(&ty);
                                let size_val =
                                    self.codegen_ctx.context.i64_type().const_int(size, false);
                                let ptr_val = self
                                    .codegen_ctx
                                    .builder
                                    .build_call(alloc_func, &[size_val.into()], "box_alloc")?
                                    .try_as_basic_value()
                                    .left()
                                    .unwrap()
                                    .into_pointer_value();
                                let box_ptr = self
                                    .codegen_ctx
                                    .builder
                                    .build_bitcast(
                                        ptr_val,
                                        crate::types::to_struct_type(ty, self.codegen_ctx.context)
                                            .ptr_type(inkwell::AddressSpace::default()),
                                        "box_cast",
                                    )?
                                    .into_pointer_value();
                                self.codegen_ctx.builder.build_store(box_ptr, v)?;
                                v = ptr_val.into();
                                ty = v.get_type();
                            }

                            types.push(ty);
                            vals.push(v);
                        }
                        let struct_payload_type =
                            self.codegen_ctx.context.struct_type(&types, false);
                        let typed_ptr = self.codegen_ctx.builder.build_bitcast(
                            payload_ptr,
                            struct_payload_type.ptr_type(inkwell::AddressSpace::default()),
                            "payload_cast",
                        )?;
                        let mut agg = struct_payload_type.get_undef();
                        for (i, v) in vals.iter().enumerate() {
                            agg = self
                                .codegen_ctx
                                .builder
                                .build_insert_value(agg, *v, i as u32, &format!("sf.{}", i))?
                                .into_struct_value();
                        }
                        self.codegen_ctx
                            .builder
                            .build_store(typed_ptr.into_pointer_value(), agg)?;
                    }
                }
            }
        }

        // Load the entire enum value from the alloca
        let loaded =
            self.codegen_ctx
                .builder
                .build_load(struct_type, alloca, &format!("v{}", target.0))?;
        self.codegen_ctx.value_cache.insert(target, loaded);
        Ok(())
    }

    /// std `Option<T>` / `Result<T, E>` are structs ({value, is_some} / {value, error, is_ok}),
    /// but patterns address them as `Some`/`None` and `Ok`/`Err`. Returns
    /// (flag field index, value field index, variant name meaning flag != 0); fields are laid out sorted by name (Result error = field 0).
    fn std_struct_enum(&self, object: &SsaOperand) -> Option<(u32, u32, &'static str)> {
        let SsaOperand::Variable(v) = object else {
            return None;
        };
        let name = match self.get_variable_type(*v) {
            salivo_semantic::types::SemanticType::GenericInstance { base_name, .. } => base_name,
            salivo_semantic::types::SemanticType::Struct(n) => n,
            _ => return None,
        };
        let base = name.split('<').next().unwrap_or(name);
        match base {
            "salivo.std.core.Option" => Some((0, 1, "Some")),
            "salivo.std.core.Result" => Some((1, 2, "Ok")),
            _ => None,
        }
    }

    fn extract_struct_field(
        &mut self,
        obj_val: BasicValueEnum<'ctx>,
        object: &SsaOperand,
        idx: u32,
        name: &str,
    ) -> Result<BasicValueEnum<'ctx>, BackendError> {
        match obj_val {
            BasicValueEnum::StructValue(s) => {
                Ok(self.codegen_ctx.builder.build_extract_value(s, idx, name)?)
            }
            BasicValueEnum::PointerValue(ptr) => {
                let SsaOperand::Variable(v) = object else {
                    unreachable!()
                };
                let vty = self.get_variable_type(*v).clone();
                let st = self
                    .codegen_ctx
                    .type_lowerer
                    .lower_type(&vty)?
                    .map(|t| crate::types::to_struct_type(t, self.codegen_ctx.context))
                    .ok_or_else(|| BackendError::InternalCompilerError {
                        message: "std Option/Result has no struct type".to_string(),
                        location: "instructions/mod.rs",
                    })?;
                let fp = self
                    .codegen_ctx
                    .builder
                    .build_struct_gep(st, ptr, idx, name)?;
                let ft = st.get_field_type_at_index(idx).unwrap();
                Ok(self.codegen_ctx.builder.build_load(ft, fp, name)?)
            }
            _ => Err(BackendError::InternalCompilerError {
                message: "std Option/Result object is not a struct".to_string(),
                location: "instructions/mod.rs",
            }),
        }
    }

    /// Get the variant index for a given enum name and variant name.
    /// Uses a deterministic sorted ordering of variant names.
    fn get_variant_index(&self, enum_name: &str, variant_name: &str) -> Result<u32, BackendError> {
        let base_enum = enum_name.split('<').next().unwrap_or(enum_name);
        let base_enum_no_pkg = base_enum.split('.').next_back().unwrap_or(base_enum);

        let mut sorted_types: Vec<_> = self.codegen_ctx.semantic_model.types.iter().collect();
        sorted_types.sort_by_key(|(k, _)| k.as_str());
        for (name, sym) in sorted_types {
            let clean_name = name.split('<').next().unwrap_or(name);
            let clean_name_no_pkg = clean_name.split('.').next_back().unwrap_or(clean_name);
            if clean_name_no_pkg == base_enum_no_pkg {
                if let salivo_semantic::symbol_table::Symbol::Enum { variants, .. } = sym {
                    let mut variant_names: Vec<&String> = variants.keys().collect();
                    variant_names.sort();
                    for (i, vn) in variant_names.iter().enumerate() {
                        if vn.as_str() == variant_name {
                            return Ok(i as u32);
                        }
                    }
                }
            }
        }

        Err(BackendError::InternalCompilerError {
            message: format!(
                "get_variant_index failed: variant '{}' not found in enum '{}'",
                variant_name, enum_name
            ),
            location: "instructions/mod.rs",
        })
    }

    fn lower_field_assign(
        &mut self,
        object: SsaOperand,
        path: &[String],
        value: SsaOperand,
    ) -> Result<(), BackendError> {
        let obj_val = self.get_operand_value(&object)?;
        let obj_type = match &object {
            SsaOperand::Variable(id) => self.get_variable_type(*id).clone(),
            _ => {
                return Err(BackendError::InternalCompilerError {
                    message: "FieldAssign on constant not supported".to_string(),
                    location: "instructions/mod.rs",
                })
            }
        };

        if path.is_empty() {
            return Err(BackendError::InternalCompilerError {
                message: "FieldAssign with empty path".to_string(),
                location: "instructions/mod.rs",
            });
        }

        let val = self.get_operand_value(&value)?;

        // For nested fields, we need to extract all intermediate structs,
        // update the innermost one, and then insert them back in reverse order.
        let mut indices = vec![];
        let mut types = vec![obj_type.clone()];
        let mut current_type = obj_type.clone();

        for member in path.iter() {
            let (field_index, next_type) = self.get_struct_field_info(&current_type, member)?;
            indices.push(field_index);
            types.push(next_type.clone());
            current_type = next_type;
        }

        // Extract intermediate values
        let obj_struct = if let BasicValueEnum::StructValue(s) = obj_val {
            s
        } else {
            return Ok(());
        };

        let mut vals = vec![obj_struct];
        let mut current_val = obj_struct;

        for i in 0..path.len() - 1 {
            let field_index = indices[i];
            let extracted = self
                .codegen_ctx
                .builder
                .build_extract_value(current_val, field_index, &format!("extract_{}", i))
                .map_err(|e| BackendError::InternalCompilerError {
                    message: e.to_string(),
                    location: "mod.rs",
                })?;

            current_val = extracted.into_struct_value();
            vals.push(current_val);
        }

        // Mutate the innermost structure
        let last_index = indices.last().unwrap();
        let mut updated = self
            .codegen_ctx
            .builder
            .build_insert_value(vals.pop().unwrap(), val, *last_index, "field_assign_inner")
            .map_err(|e| BackendError::InternalCompilerError {
                message: e.to_string(),
                location: "mod.rs",
            })?
            .into_struct_value();

        // Propagate updates back out
        for (i, &field_index) in indices[..path.len() - 1].iter().enumerate().rev() {
            let parent_val = vals.pop().unwrap();
            updated = self
                .codegen_ctx
                .builder
                .build_insert_value(
                    parent_val,
                    updated,
                    field_index,
                    &format!("field_assign_propagate_{}", i),
                )
                .map_err(|e| BackendError::InternalCompilerError {
                    message: e.to_string(),
                    location: "mod.rs",
                })?
                .into_struct_value();
        }

        if let SsaOperand::Variable(id) = object {
            self.codegen_ctx.value_cache.update(id, updated.into());
        }

        Ok(())
    }

    fn lower_load_global(
        &mut self,
        target: salivo_ir::ssa::SsaVariableId,
        name: &str,
    ) -> Result<(), BackendError> {
        let target_ty = self.get_variable_type(target).clone();
        let llvm_type = self
            .codegen_ctx
            .type_lowerer
            .lower_type(&target_ty)?
            .ok_or_else(|| BackendError::TypeLoweringError {
                type_name: target_ty.to_string(),
                reason: "Global cannot be Void".to_string(),
            })?;

        let func_opt = self.codegen_ctx.module.get_function(name).or_else(|| {
            let suffix = format!(".{}", name);
            let mut curr = self.codegen_ctx.module.get_first_function();
            while let Some(f) = curr {
                let fname = f.get_name().to_str().unwrap_or("");
                if fname == name || fname.ends_with(&suffix) {
                    return Some(f);
                }
                curr = f.get_next_function();
            }
            None
        });

        if let Some(func_val) = func_opt {
            // A function value is called from C (rtcallfn1/2, thread spawn, browser callbacks) with
            // 64-bit arguments: hand out a C-ABI thunk unless the function already is one
            let func_val = c_abi_thunk(self.codegen_ctx, func_val)?;
            let ptr = func_val.as_global_value().as_pointer_value();
            let loaded: BasicValueEnum = self
                .codegen_ctx
                .builder
                .build_ptr_to_int(
                    ptr,
                    self.codegen_ctx.context.i64_type(),
                    &format!("fn_ptr_{}", name),
                )
                .map_err(|e| BackendError::InternalCompilerError {
                    message: format!("Failed to cast function pointer to int: {}", e),
                    location: "mod.rs",
                })?
                .into();
            self.codegen_ctx.value_cache.insert(target, loaded);
            return Ok(());
        }

        let global = if let Some(g) = self.codegen_ctx.module.get_global(name) {
            g
        } else {
            let g = self.codegen_ctx.module.add_global(llvm_type, None, name);
            g.set_initializer(&self.get_const_zero(llvm_type));
            g
        };

        let ptr = global.as_pointer_value();
        let loaded = self
            .codegen_ctx
            .builder
            .build_load(llvm_type, ptr, &format!("load_{}", name))
            .map_err(|e| BackendError::InternalCompilerError {
                message: format!("lower_load_global failed: {}", e),
                location: "mod.rs",
            })?;

        self.codegen_ctx.value_cache.insert(target, loaded);
        Ok(())
    }

    fn lower_store_global(&mut self, name: &str, value: SsaOperand) -> Result<(), BackendError> {
        let mut val = self.get_operand_value(&value)?;
        let llvm_type = val.get_type();

        let global = if let Some(g) = self.codegen_ctx.module.get_global(name) {
            // A global first read as a String is a String struct; a string literal stored into it is a
            // pointer, which coerce_value wraps (pointer, length, capacity) like any other literal
            if let Some(global_ty) = g.get_initializer().map(|init| init.get_type()) {
                if global_ty != llvm_type {
                    val = crate::values::coerce_value(
                        &self.codegen_ctx.builder,
                        Some(&self.codegen_ctx.module),
                        val,
                        global_ty,
                        "global store",
                    )?;
                }
            }
            g
        } else {
            let g = self.codegen_ctx.module.add_global(llvm_type, None, name);
            g.set_initializer(&self.get_const_zero(llvm_type));
            g
        };

        // If it was created previously without an initializer (e.g., from load), set one now to make it a definition
        if global.get_initializer().is_none() {
            global.set_initializer(&self.get_const_zero(llvm_type));
        }

        let ptr = global.as_pointer_value();
        self.codegen_ctx
            .builder
            .build_store(ptr, val)
            .map_err(|e| BackendError::InternalCompilerError {
                message: format!("lower_store_global failed: {}", e),
                location: "mod.rs",
            })?;

        Ok(())
    }

    fn get_const_zero(
        &self,
        ty: inkwell::types::BasicTypeEnum<'ctx>,
    ) -> inkwell::values::BasicValueEnum<'ctx> {
        match ty {
            inkwell::types::BasicTypeEnum::IntType(t) => t.const_zero().into(),
            inkwell::types::BasicTypeEnum::FloatType(t) => t.const_zero().into(),
            inkwell::types::BasicTypeEnum::PointerType(t) => t.const_null().into(),
            inkwell::types::BasicTypeEnum::StructType(t) => t.get_undef().into(),
            inkwell::types::BasicTypeEnum::ArrayType(t) => t.const_zero().into(),
            inkwell::types::BasicTypeEnum::VectorType(t) => t.const_zero().into(),
        }
    }

    /// Lower field access: extract a field from a struct value using extractvalue.
    fn lower_field_access(
        &mut self,
        target: salivo_ir::ssa::SsaVariableId,
        object: &SsaOperand,
        member: &str,
    ) -> Result<(), BackendError> {
        let obj_val = self.get_operand_value(object)?;

        if let SsaOperand::Constant(salivo_ir::mir::MirConstant::String(str_val)) = object {
            let i64_type = self.codegen_ctx.context.i64_type();
            let len = i64_type.const_int(str_val.len() as u64, false);
            let val: BasicValueEnum<'ctx> = match member {
                "ptr" => {
                    let ptr = obj_val.into_pointer_value();
                    let target_ty = self.get_variable_type(target);
                    if matches!(target_ty, salivo_semantic::types::SemanticType::Int) {
                        self.codegen_ctx
                            .builder
                            .build_ptr_to_int(ptr, i64_type, "p2i")?
                            .into()
                    } else {
                        ptr.into()
                    }
                }
                "len" | "cap" => len.into(),
                _ => {
                    return Err(BackendError::InternalCompilerError {
                        message: format!("Unknown field '{}' on string literal", member),
                        location: "mod.rs",
                    });
                }
            };
            self.codegen_ctx.value_cache.insert(target, val);
            return Ok(());
        }

        if let SsaOperand::Variable(id) = object {
            let obj_sem_ty = self.get_variable_type(*id);
            if matches!(obj_sem_ty, salivo_semantic::types::SemanticType::String)
                && obj_val.is_pointer_value()
            {
                let ptr = obj_val.into_pointer_value();
                let i64_type = self.codegen_ctx.context.i64_type();
                let strlen_fn = self
                    .codegen_ctx
                    .module
                    .get_function("strlen")
                    .unwrap_or_else(|| {
                        let i8_ptr = self
                            .codegen_ctx
                            .context
                            .i8_type()
                            .ptr_type(inkwell::AddressSpace::default());
                        let fn_type = i64_type.fn_type(&[i8_ptr.into()], false);
                        self.codegen_ctx
                            .module
                            .add_function("strlen", fn_type, None)
                    });
                let len_call =
                    self.codegen_ctx
                        .builder
                        .build_call(strlen_fn, &[ptr.into()], "strlen_res")?;
                let len_val = len_call.try_as_basic_value().left().unwrap();
                let val: BasicValueEnum<'ctx> = match member {
                    "ptr" => {
                        let target_ty = self.get_variable_type(target);
                        if matches!(target_ty, salivo_semantic::types::SemanticType::Int) {
                            self.codegen_ctx
                                .builder
                                .build_ptr_to_int(ptr, i64_type, "p2i")?
                                .into()
                        } else {
                            ptr.into()
                        }
                    }
                    "len" | "cap" => len_val,
                    _ => {
                        return Err(BackendError::InternalCompilerError {
                            message: format!("Unknown field '{}' on raw string pointer", member),
                            location: "mod.rs",
                        });
                    }
                };
                self.codegen_ctx.value_cache.insert(target, val);
                return Ok(());
            }
        }

        let (field_index, _, obj_struct_sem_type) = if let BasicValueEnum::StructValue(s) = obj_val
        {
            let mut resolved = None;
            if let Some(st_name) = s.get_type().get_name() {
                let name_str = st_name.to_str().unwrap_or("");
                let clean_name = name_str
                    .trim_start_matches("struct.")
                    .trim_start_matches("%");
                let sem_ty = salivo_semantic::types::SemanticType::Struct(clean_name.to_string());
                if let Ok((idx, fty)) = self.get_struct_field_info(&sem_ty, member) {
                    resolved = Some((idx, fty, sem_ty));
                }
            }
            if let Some(r) = resolved {
                r
            } else if let SsaOperand::Variable(id) = object {
                let obj_type = match self.get_variable_type(*id) {
                    salivo_semantic::types::SemanticType::Reference { target, .. } => {
                        target.as_ref()
                    }
                    t => t,
                };
                if let Ok((idx, fty)) = self.get_struct_field_info(obj_type, member) {
                    (idx, fty, obj_type.clone())
                } else {
                    let mut found = None;
                    let mut sorted_types: Vec<_> =
                        self.codegen_ctx.semantic_model.types.iter().collect();
                    sorted_types.sort_by_key(|(k, _)| k.as_str());
                    for (s_name, sym) in &sorted_types {
                        if let salivo_semantic::symbol_table::Symbol::Struct { fields, .. } = sym {
                            if fields.contains_key(member) {
                                found = Some((*s_name).clone());
                                break;
                            }
                        }
                    }
                    if let Some(s_name) = found {
                        let sem_ty = salivo_semantic::types::SemanticType::Struct(s_name);
                        let (idx, fty) = self.get_struct_field_info(&sem_ty, member)?;
                        (idx, fty, sem_ty)
                    } else {
                        return Err(BackendError::InternalCompilerError {
                            message: format!("Field '{}' not found in any struct type", member),
                            location: "instructions/mod.rs",
                        });
                    }
                }
            } else {
                return Err(BackendError::InternalCompilerError {
                    message: format!("Field '{}' not found for struct value", member),
                    location: "instructions/mod.rs",
                });
            }
        } else if let SsaOperand::Variable(id) = object {
            let obj_type = match self.get_variable_type(*id) {
                salivo_semantic::types::SemanticType::Reference { target, .. } => target.as_ref(),
                t => t,
            };
            if let Ok((idx, fty)) = self.get_struct_field_info(obj_type, member) {
                (idx, fty, obj_type.clone())
            } else {
                let mut found = None;
                let mut sorted_types: Vec<_> =
                    self.codegen_ctx.semantic_model.types.iter().collect();
                sorted_types.sort_by_key(|(k, _)| k.as_str());
                for (s_name, sym) in &sorted_types {
                    if let salivo_semantic::symbol_table::Symbol::Struct { fields, .. } = sym {
                        if fields.contains_key(member) {
                            found = Some((*s_name).clone());
                            break;
                        }
                    }
                }
                if let Some(s_name) = found {
                    let sem_ty = salivo_semantic::types::SemanticType::Struct(s_name);
                    let (idx, fty) = self.get_struct_field_info(&sem_ty, member)?;
                    (idx, fty, sem_ty)
                } else {
                    return Err(BackendError::InternalCompilerError {
                        message: format!("Field '{}' not found in any struct type", member),
                        location: "instructions/mod.rs",
                    });
                }
            }
        } else {
            let mut found = None;
            let mut sorted_types: Vec<_> = self.codegen_ctx.semantic_model.types.iter().collect();
            sorted_types.sort_by_key(|(k, _)| k.as_str());
            for (s_name, sym) in &sorted_types {
                if let salivo_semantic::symbol_table::Symbol::Struct { fields, .. } = sym {
                    if fields.contains_key(member) {
                        found = Some((*s_name).clone());
                        break;
                    }
                }
            }
            if let Some(s_name) = found {
                let sem_ty = salivo_semantic::types::SemanticType::Struct(s_name);
                let (idx, fty) = self.get_struct_field_info(&sem_ty, member)?;
                (idx, fty, sem_ty)
            } else {
                return Err(BackendError::InternalCompilerError {
                    message: format!("Field '{}' not found in any struct type", member),
                    location: "instructions/mod.rs",
                });
            }
        };

        let ptr_opt = if let BasicValueEnum::PointerValue(p) = obj_val {
            Some(p)
        } else if let BasicValueEnum::IntValue(i) = obj_val {
            let ptr_type = self
                .codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            self.codegen_ctx
                .builder
                .build_int_to_ptr(i, ptr_type, "ptr_from_int")
                .ok()
        } else {
            None
        };

        let extracted = if let BasicValueEnum::StructValue(s) = obj_val {
            if field_index < s.get_type().count_fields() {
                self.codegen_ctx
                    .builder
                    .build_extract_value(s, field_index, &format!("v{}", target.0))
                    .map_err(|e| BackendError::InternalCompilerError {
                        message: format!("lower_field_access failed: {}", e),
                        location: "mod.rs",
                    })?
            } else {
                return Err(BackendError::InternalCompilerError {
                    message: format!(
                        "lower_field_access field_index {} out of bounds for struct {} ({}) (sem: {:?}) member: '{}'",
                        field_index,
                        s.get_type(),
                        s.get_type().count_fields(),
                        obj_struct_sem_type,
                        member
                    ),
                    location: "mod.rs",
                });
            }
        } else if let Some(ptr) = ptr_opt {
            let mut real_sem_ty = obj_struct_sem_type;
            while let salivo_semantic::types::SemanticType::Reference { target, .. } = real_sem_ty {
                real_sem_ty = *target;
            }
            let llvm_obj_ty = self.codegen_ctx.type_lowerer.lower_type(&real_sem_ty)?;
            let field_gep =
                if let Some(inkwell::types::BasicTypeEnum::StructType(struct_ty)) = llvm_obj_ty {
                    if field_index < struct_ty.count_fields() {
                        self.codegen_ctx
                            .builder
                            .build_struct_gep(struct_ty, ptr, field_index, "field_gep")
                            .map_err(|e| BackendError::InternalCompilerError {
                                message: format!("lower_field_access GEP failed: {}", e),
                                location: "mod.rs",
                            })?
                    } else {
                        let target_ty = self.get_variable_type(target).clone();
                        let target_llvm_ty = self
                            .codegen_ctx
                            .type_lowerer
                            .lower_type(&target_ty)?
                            .ok_or_else(|| BackendError::TypeLoweringError {
                                type_name: target_ty.to_string(),
                                reason: "Target type cannot be void".to_string(),
                            })?;
                        self.codegen_ctx.builder.build_pointer_cast(
                            ptr,
                            target_llvm_ty.ptr_type(inkwell::AddressSpace::default()),
                            "field_cast",
                        )?
                    }
                } else {
                    let target_ty = self.get_variable_type(target).clone();
                    let target_llvm_ty = self
                        .codegen_ctx
                        .type_lowerer
                        .lower_type(&target_ty)?
                        .ok_or_else(|| BackendError::TypeLoweringError {
                            type_name: target_ty.to_string(),
                            reason: "Target type cannot be void".to_string(),
                        })?;
                    self.codegen_ctx.builder.build_pointer_cast(
                        ptr,
                        target_llvm_ty.ptr_type(inkwell::AddressSpace::default()),
                        "field_cast",
                    )?
                };

            let target_ty = self.get_variable_type(target).clone();
            let target_llvm_ty = self
                .codegen_ctx
                .type_lowerer
                .lower_type(&target_ty)?
                .ok_or_else(|| BackendError::TypeLoweringError {
                    type_name: target_ty.to_string(),
                    reason: "Target type cannot be void".to_string(),
                })?;
            self.codegen_ctx.builder.build_load(
                target_llvm_ty,
                field_gep,
                &format!("v{}", target.0),
            )?
        } else {
            return Err(BackendError::InternalCompilerError {
                message: format!("lower_field_access target object is neither struct nor struct pointer, got {:?}", obj_val),
                location: "mod.rs",
            });
        };

        self.codegen_ctx.value_cache.insert(target, extracted);
        Ok(())
    }

    /// Get the field index and substituted type for a struct type.
    fn get_struct_field_info(
        &self,
        ty: &salivo_semantic::types::SemanticType,
        member: &str,
    ) -> Result<(u32, salivo_semantic::types::SemanticType), BackendError> {
        let (struct_name_owned, type_args_vec) = match ty {
            salivo_semantic::types::SemanticType::AnonymousStruct(fields) => {
                for (i, (field_name, field_ty)) in fields.iter().enumerate() {
                    if field_name == member {
                        return Ok((i as u32, field_ty.clone()));
                    }
                }
                return Err(BackendError::InternalCompilerError {
                    message: format!("Field '{}' not found in AnonymousStruct", member),
                    location: "instructions/mod.rs",
                });
            }
            salivo_semantic::types::SemanticType::Struct(name) => (name.clone(), vec![]),
            salivo_semantic::types::SemanticType::GenericInstance {
                base_name,
                type_args,
            } => (base_name.clone(), type_args.clone()),
            _ => {
                let mut found = None;
                let mut sorted_types: Vec<_> =
                    self.codegen_ctx.semantic_model.types.iter().collect();
                sorted_types.sort_by_key(|(k, _)| k.as_str());
                for (s_name, sym) in &sorted_types {
                    if let salivo_semantic::symbol_table::Symbol::Struct { fields, .. } = sym {
                        if fields.contains_key(member) {
                            found = Some((*s_name).clone());
                            break;
                        }
                    }
                }
                if let Some(s_name) = found {
                    (s_name, vec![])
                } else {
                    return Err(BackendError::InternalCompilerError {
                        message: format!("FieldAccess requires Struct type, got {:?}", ty),
                        location: "instructions/mod.rs",
                    });
                }
            }
        };

        let struct_name = struct_name_owned.as_str();
        let type_args = type_args_vec.as_slice();

        let clean_base = struct_name.split('<').next().unwrap_or(struct_name);
        let base_unmangled = if let Some(pos) = clean_base.find('_') {
            &clean_base[..pos]
        } else {
            clean_base
        };
        let clean_base_leaf = clean_base.split('.').last().unwrap_or(clean_base);
        let base_unmangled_leaf = base_unmangled.split('.').last().unwrap_or(base_unmangled);
        let target_leaf = base_unmangled_leaf;

        let matches_name = |fqn: &str, sym_name: &str| -> bool {
            if fqn == struct_name || fqn == clean_base || fqn == base_unmangled {
                return true;
            }
            if sym_name == struct_name || sym_name == clean_base || sym_name == base_unmangled {
                return true;
            }
            let sym_no_gen = sym_name.split('<').next().unwrap_or(sym_name);
            let sym_base = if let Some(pos) = sym_no_gen.find('_') {
                &sym_no_gen[..pos]
            } else {
                sym_no_gen
            };
            let sym_base_leaf = sym_base.split('.').last().unwrap_or(sym_base);

            let fqn_no_gen = fqn.split('<').next().unwrap_or(fqn);
            let fqn_b = if let Some(pos) = fqn_no_gen.find('_') {
                &fqn_no_gen[..pos]
            } else {
                fqn_no_gen
            };
            let fqn_b_leaf = fqn_b.split('.').last().unwrap_or(fqn_b);

            sym_base_leaf == target_leaf || fqn_b_leaf == target_leaf
        };

        // Try direct lookup in `types` map first (since struct_name should be fully qualified)
        if let Some(sym) = self
            .codegen_ctx
            .semantic_model
            .types
            .get(struct_name)
            .or_else(|| self.codegen_ctx.semantic_model.types.get(clean_base))
            .or_else(|| self.codegen_ctx.semantic_model.types.get(base_unmangled))
        {
            if let salivo_semantic::symbol_table::Symbol::Struct {
                name: _,
                fields,
                type_parameters,
                ..
            } = sym
            {
                let is_hash_map = clean_base_leaf == "HashMap"
                    || target_leaf == "HashMap"
                    || clean_base_leaf.starts_with("HashMap_")
                    || clean_base_leaf.contains(".HashMap_")
                    || base_unmangled_leaf == "HashMap";
                let sorted_names: Vec<String> = if clean_base_leaf == "String" {
                    vec!["ptr".to_string(), "len".to_string(), "cap".to_string()]
                } else if clean_base_leaf == "StrSlice" || clean_base_leaf == "ByteSlice" {
                    vec!["ptr".to_string(), "len".to_string()]
                } else if is_hash_map {
                    vec![
                        "buckets_address".to_string(),
                        "bucket_count".to_string(),
                        "length".to_string(),
                    ]
                } else {
                    fields.keys().cloned().collect()
                };
                for (i, field_name) in sorted_names.iter().enumerate() {
                    if field_name == member {
                        let mut field_ty = fields[field_name].clone();
                        if !type_parameters.is_empty() && !type_args.is_empty() {
                            let mut env = std::collections::HashMap::new();
                            for (idx, tp) in type_parameters.iter().enumerate() {
                                env.insert(tp.name.clone(), type_args[idx].clone());
                            }
                            field_ty = field_ty.substitute(&env);
                        }
                        return Ok((i as u32, field_ty));
                    }
                }
            }
        }

        // Fallback: check all symbols in `types` if it's not fully qualified
        let mut sorted_types: Vec<_> = self.codegen_ctx.semantic_model.types.iter().collect();
        sorted_types.sort_by_key(|(k, _)| k.as_str());
        for (fqn, sym) in sorted_types {
            if let salivo_semantic::symbol_table::Symbol::Struct {
                name,
                fields,
                type_parameters,
                ..
            } = sym
            {
                if matches_name(fqn, name) {
                    let is_hash_map = name == "HashMap"
                        || name.ends_with(".HashMap")
                        || fqn.ends_with(".HashMap")
                        || name.starts_with("HashMap_")
                        || name.contains(".HashMap_")
                        || fqn.starts_with("HashMap_")
                        || fqn.contains(".HashMap_");
                    let sorted_names: Vec<String> = if name == "String"
                        || name.ends_with(".String")
                        || fqn.ends_with(".String")
                    {
                        vec!["ptr".to_string(), "len".to_string(), "cap".to_string()]
                    } else if name == "StrSlice"
                        || name.ends_with(".StrSlice")
                        || fqn.ends_with(".StrSlice")
                        || name == "ByteSlice"
                        || name.ends_with(".ByteSlice")
                        || fqn.ends_with(".ByteSlice")
                    {
                        vec!["ptr".to_string(), "len".to_string()]
                    } else if is_hash_map {
                        vec![
                            "buckets_address".to_string(),
                            "bucket_count".to_string(),
                            "length".to_string(),
                        ]
                    } else {
                        fields.keys().cloned().collect()
                    };
                    for (i, field_name) in sorted_names.iter().enumerate() {
                        if field_name == member {
                            let mut field_ty = fields[field_name].clone();
                            if !type_parameters.is_empty() && !type_args.is_empty() {
                                let mut env = std::collections::HashMap::new();
                                for (idx, tp) in type_parameters.iter().enumerate() {
                                    env.insert(tp.name.clone(), type_args[idx].clone());
                                }
                                field_ty = field_ty.substitute(&env);
                            }
                            return Ok((i as u32, field_ty));
                        }
                    }
                }
            }
        }

        let fallback_idx = match member {
            "len" | "length" => 1,
            "capacity" | "cap" => 2,
            _ => 0,
        };
        Ok((fallback_idx, salivo_semantic::types::SemanticType::Int))
    }

    /// Lower discriminant access: extract the tag (field 0) from an enum value.
    fn lower_discriminant(
        &mut self,
        target: salivo_ir::ssa::SsaVariableId,
        object: &SsaOperand,
    ) -> Result<(), BackendError> {
        let obj_val = self.get_operand_value(object)?;

        // Extract field 0 (the i32 discriminant tag)
        let tag = if let BasicValueEnum::StructValue(s) = obj_val {
            self.codegen_ctx
                .builder
                .build_extract_value(s, 0, &format!("v{}", target.0))
                .map_err(|e| BackendError::InternalCompilerError {
                    message: format!("lower_discriminant failed: {}", e),
                    location: "mod.rs",
                })?
        } else if let BasicValueEnum::PointerValue(ptr) = obj_val {
            let i32_type = self.codegen_ctx.context.i32_type();
            let tag_ptr_cast = self
                .codegen_ctx
                .builder
                .build_bitcast(
                    ptr,
                    i32_type.ptr_type(inkwell::AddressSpace::default()),
                    "tag_ptr_cast",
                )?
                .into_pointer_value();
            self.codegen_ctx.builder.build_load(
                i32_type,
                tag_ptr_cast,
                &format!("v{}", target.0),
            )?
        } else {
            return Err(BackendError::InternalCompilerError {
                message: format!(
                    "lower_discriminant expected struct or pointer enum object, got {:?}",
                    obj_val
                ),
                location: "instructions/mod.rs",
            });
        };

        self.codegen_ctx.value_cache.insert(target, tag);
        Ok(())
    }

    fn lower_discriminant_test(
        &mut self,
        target: salivo_ir::ssa::SsaVariableId,
        object: &SsaOperand,
        variant_name: &str,
    ) -> Result<(), BackendError> {
        let obj_val = self.get_operand_value(object)?;

        if let Some((flag_idx, _, true_variant)) = self.std_struct_enum(object) {
            let flag = self.extract_struct_field(obj_val, object, flag_idx, "flag")?;
            let flag_i = flag.into_int_value();
            let zero = flag_i.get_type().const_zero();
            let pred = if variant_name == true_variant {
                inkwell::IntPredicate::NE
            } else {
                inkwell::IntPredicate::EQ
            };
            let cmp = self.codegen_ctx.builder.build_int_compare(
                pred,
                flag_i,
                zero,
                &format!("v{}", target.0),
            )?;
            self.codegen_ctx.value_cache.insert(target, cmp.into());
            return Ok(());
        }

        let tag = if let BasicValueEnum::StructValue(s) = obj_val {
            self.codegen_ctx
                .builder
                .build_extract_value(s, 0, &format!("v{}_tag", target.0))
                .map_err(|e| BackendError::InternalCompilerError {
                    message: format!("lower_discriminant_test failed: {}", e),
                    location: "mod.rs",
                })?
        } else if let BasicValueEnum::PointerValue(ptr) = obj_val {
            let i32_type = self.codegen_ctx.context.i32_type();
            let tag_ptr_cast = self
                .codegen_ctx
                .builder
                .build_bitcast(
                    ptr,
                    i32_type.ptr_type(inkwell::AddressSpace::default()),
                    "tag_ptr_cast",
                )?
                .into_pointer_value();
            self.codegen_ctx.builder.build_load(
                i32_type,
                tag_ptr_cast,
                &format!("v{}_tag", target.0),
            )?
        } else {
            return Err(BackendError::InternalCompilerError {
                message: format!(
                    "lower_discriminant_test expected struct or pointer enum object, got {:?}",
                    obj_val
                ),
                location: "instructions/mod.rs",
            });
        };

        let obj_ty = match object {
            salivo_ir::ssa::SsaOperand::Variable(v) => self.get_variable_type(*v).clone(),
            _ => {
                return Err(BackendError::InternalCompilerError {
                    message: "DiscriminantTest object is a constant".to_string(),
                    location: "instructions/mod.rs",
                })
            }
        };

        let enum_name = match obj_ty {
            salivo_semantic::types::SemanticType::Enum(ref name) => name,
            salivo_semantic::types::SemanticType::GenericInstance { ref base_name, .. } => {
                base_name
            }
            _ => {
                return Err(BackendError::InternalCompilerError {
                    message: "DiscriminantTest object is not an enum".to_string(),
                    location: "instructions/mod.rs",
                })
            }
        };

        let expected_tag = self.get_variant_index(enum_name, variant_name)?;

        let expected_val = self
            .codegen_ctx
            .context
            .i32_type()
            .const_int(expected_tag as u64, false);
        let cmp = self.codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::EQ,
            tag.into_int_value(),
            expected_val,
            &format!("v{}", target.0),
        )?;

        self.codegen_ctx.value_cache.insert(target, cmp.into());
        Ok(())
    }

    fn lower_variant_payload(
        &mut self,
        target: salivo_ir::ssa::SsaVariableId,
        object: &SsaOperand,
        _variant_name: &str,
    ) -> Result<(), BackendError> {
        let obj_val = self.get_operand_value(object)?;

        if let Some((_, value_idx, _)) = self.std_struct_enum(object) {
            let idx = if _variant_name == "Err" { 0 } else { value_idx };
            let v = self.extract_struct_field(obj_val, object, idx, "payload")?;
            self.codegen_ctx.value_cache.insert(target, v);
            return Ok(());
        }

        let target_ty = self.get_variable_type(target).clone();
        let mut target_llvm_ty = self
            .codegen_ctx
            .type_lowerer
            .lower_type(&target_ty)?
            .ok_or_else(|| BackendError::TypeLoweringError {
                type_name: target_ty.to_string(),
                reason: "Payload cannot be Void".to_string(),
            })?;

        let is_boxed = if !obj_val.is_pointer_value() {
            target_llvm_ty == obj_val.get_type()
        } else {
            false
        };

        // If it's a boxed recursive payload, the type stored in the payload array is a pointer
        if is_boxed {
            target_llvm_ty = target_llvm_ty
                .into_struct_type()
                .ptr_type(inkwell::AddressSpace::default())
                .into();
        }

        // We have the enum struct. We need to extract its payload bytes and cast them.
        let payload_ptr = if let BasicValueEnum::PointerValue(ptr) = obj_val {
            let obj_ty = match object {
                salivo_ir::ssa::SsaOperand::Variable(v) => self.get_variable_type(*v).clone(),
                _ => salivo_semantic::types::SemanticType::Unknown,
            };
            let enum_struct_ty = self
                .codegen_ctx
                .type_lowerer
                .lower_type(&obj_ty)?
                .map(|t| crate::types::to_struct_type(t, self.codegen_ctx.context))
                .unwrap_or_else(|| {
                    self.codegen_ctx.context.struct_type(
                        &[
                            self.codegen_ctx.context.i32_type().into(),
                            self.codegen_ctx.context.i8_type().array_type(8).into(),
                        ],
                        false,
                    )
                });
            self.codegen_ctx
                .builder
                .build_struct_gep(enum_struct_ty, ptr, 1, "payload_ptr")
                .map_err(|e| BackendError::InternalCompilerError {
                    message: format!("Failed to GEP enum payload from ptr: {}", e),
                    location: "instructions/mod.rs",
                })?
        } else {
            let enum_struct_ty = obj_val.get_type().into_struct_type();
            let enum_ptr = {
                let current_bb = self.codegen_ctx.builder.get_insert_block().unwrap();
                let func = current_bb.get_parent().unwrap();
                let entry_bb = func.get_first_basic_block().unwrap();
                let alloc_builder = self.codegen_ctx.context.create_builder();
                if let Some(inst) = entry_bb.get_first_instruction() {
                    alloc_builder.position_before(&inst);
                } else {
                    alloc_builder.position_at_end(entry_bb);
                }
                alloc_builder.build_alloca(enum_struct_ty, "enum_copy")
            }?;
            self.codegen_ctx.builder.build_store(enum_ptr, obj_val)?;
            self.codegen_ctx
                .builder
                .build_struct_gep(enum_struct_ty, enum_ptr, 1, "payload_ptr")
                .map_err(|e| BackendError::InternalCompilerError {
                    message: format!("Failed to GEP enum payload: {}", e),
                    location: "instructions/mod.rs",
                })?
        };

        let typed_ptr = self.codegen_ctx.builder.build_bitcast(
            payload_ptr,
            target_llvm_ty.ptr_type(inkwell::AddressSpace::default()),
            "payload_cast",
        )?;

        let mut payload_val = self.codegen_ctx.builder.build_load(
            target_llvm_ty,
            typed_ptr.into_pointer_value(),
            &format!("v{}", target.0),
        )?;

        if is_boxed {
            // Unbox it: payload_val is an i8* (or similar), bitcast it to Struct* and load it
            let box_ptr = self
                .codegen_ctx
                .builder
                .build_bitcast(
                    payload_val.into_pointer_value(),
                    obj_val
                        .get_type()
                        .into_struct_type()
                        .ptr_type(inkwell::AddressSpace::default()),
                    "box_cast",
                )?
                .into_pointer_value();

            payload_val = self.codegen_ctx.builder.build_load(
                obj_val.get_type(),
                box_ptr,
                &format!("v{}_unboxed", target.0),
            )?;
        }

        self.codegen_ctx.value_cache.insert(target, payload_val);
        Ok(())
    }

    /// Resolves incoming edges for all Phi nodes now that every instruction output exists in ValueCache.
    pub fn resolve_phi_nodes(&mut self, blocks: &[SsaBlock]) -> Result<(), BackendError> {
        for block in blocks {
            for phi in &block.phi_nodes {
                if let Some(phi_node) = self.codegen_ctx.phi_cache.get(&phi.target) {
                    for (incoming_block_id, var_id) in &phi.incoming {
                        let pred_bb = self.codegen_ctx.block_cache.get(*incoming_block_id)?;
                        let incoming_raw = self.codegen_ctx.value_cache.get(*var_id)?;
                        let expected_ty = phi_node.as_basic_value().get_type();
                        let incoming_val = crate::values::coerce_value(
                            &self.codegen_ctx.builder,
                            Some(&self.codegen_ctx.module),
                            incoming_raw,
                            expected_ty,
                            &format!("phi node v{}", phi.target.0),
                        )?;
                        phi_node.add_incoming(&[(&incoming_val, pred_bb)]);
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::BlockLowerer;
    use crate::control_flow::ControlFlowLowerer;
    use crate::functions::FunctionLowerer;
    use crate::target::TargetConfig;
    use inkwell::context::Context;
    use salivo_ir::hir::HirBinaryOp;
    use salivo_ir::mir::{BasicBlockId, LocalId, MirConstant};
    use salivo_ir::ssa::{SsaFunction, SsaTerminator, SsaVariable, SsaVariableId};
    use salivo_semantic::types::SemanticType;

    fn setup_context(ctx: &Context) -> SalivoCodegenContext<'_> {
        let config = TargetConfig::default();
        let model = Box::leak(Box::new(salivo_semantic::analyzer::SemanticModel::new()));
        SalivoCodegenContext::new(ctx, "test_module", &config, model).unwrap()
    }

    #[test]
    fn test_lower_arithmetic_instructions() {
        let ctx = Context::create();
        let mut codegen = setup_context(&ctx);

        let var0 = SsaVariable {
            id: SsaVariableId(0),
            original_local: LocalId(0),
            version: 0,
            ty: SemanticType::Int,
        };
        let var1 = SsaVariable {
            id: SsaVariableId(1),
            original_local: LocalId(1),
            version: 0,
            ty: SemanticType::Int,
        };
        let var2 = SsaVariable {
            id: SsaVariableId(2),
            original_local: LocalId(2),
            version: 0,
            ty: SemanticType::Int,
        };
        let variables = vec![var0, var1, var2];

        // v2 = v0 + v1
        let inst = SsaInstruction::BinaryOp {
            target: SsaVariableId(2),
            op: HirBinaryOp::Add,
            left: SsaOperand::Variable(SsaVariableId(0)),
            right: SsaOperand::Variable(SsaVariableId(1)),
        };

        let blocks = vec![SsaBlock {
            id: BasicBlockId(0),
            phi_nodes: vec![],
            instructions: vec![inst],
            terminator: SsaTerminator::Return(Some(SsaOperand::Variable(SsaVariableId(2)))),
        }];

        let func = SsaFunction {
            name: "add_func".to_string(),
            is_async: false,
            blocks: blocks.clone(),
            variables: variables.clone(),
            return_type: SemanticType::Int,
            param_count: 2,
            escape_analysis: None,
        };

        FunctionLowerer::new(&mut codegen)
            .declare_functions(&[func.clone()])
            .unwrap();
        FunctionLowerer::new(&mut codegen)
            .prepare_definitions(&[func])
            .unwrap();

        let llvm_func = codegen.functions.get_by_name("add_func").unwrap();
        BlockLowerer::new(&mut codegen)
            .create_blocks(llvm_func, &blocks)
            .unwrap();

        {
            let mut cf_lowerer = ControlFlowLowerer::new(&mut codegen, &variables);
            cf_lowerer.allocate_phi_nodes(&blocks, &variables).unwrap();
        }

        // Lower Instructions FIRST so target variables exist in ValueCache before ControlFlow returns them
        InstructionLowerer::new(&mut codegen, &variables)
            .lower_function_instructions(&blocks)
            .unwrap();

        {
            let mut cf_lowerer2 = ControlFlowLowerer::new(&mut codegen, &variables);
            cf_lowerer2.lower_terminators(&blocks).unwrap();
        }

        // Verify result in ValueCache
        assert!(codegen.value_cache.get(SsaVariableId(2)).is_ok());
    }

    #[test]
    fn test_lower_comparison_and_call() {
        let ctx = Context::create();
        let mut codegen = setup_context(&ctx);

        let var0 = SsaVariable {
            id: SsaVariableId(0),
            original_local: LocalId(0),
            version: 0,
            ty: SemanticType::Int,
        };
        let var1 = SsaVariable {
            id: SsaVariableId(1),
            original_local: LocalId(1),
            version: 0,
            ty: SemanticType::Bool,
        };
        let variables = vec![var0, var1];

        // v1 = (v0 == 42)
        let comp_inst = SsaInstruction::BinaryOp {
            target: SsaVariableId(1),
            op: HirBinaryOp::Equal,
            left: SsaOperand::Variable(SsaVariableId(0)),
            right: SsaOperand::Constant(MirConstant::Int(42)),
        };

        let blocks = vec![SsaBlock {
            id: BasicBlockId(0),
            phi_nodes: vec![],
            instructions: vec![comp_inst],
            terminator: SsaTerminator::Return(Some(SsaOperand::Variable(SsaVariableId(1)))),
        }];

        let func = SsaFunction {
            name: "is_42".to_string(),
            is_async: false,
            blocks: blocks.clone(),
            variables: variables.clone(),
            return_type: SemanticType::Bool,
            param_count: 1,
            escape_analysis: None,
        };

        FunctionLowerer::new(&mut codegen)
            .declare_functions(&[func.clone()])
            .unwrap();
        FunctionLowerer::new(&mut codegen)
            .prepare_definitions(&[func])
            .unwrap();

        let llvm_func = codegen.functions.get_by_name("is_42").unwrap();
        BlockLowerer::new(&mut codegen)
            .create_blocks(llvm_func, &blocks)
            .unwrap();

        {
            let mut cf_lowerer = ControlFlowLowerer::new(&mut codegen, &variables);
            cf_lowerer.allocate_phi_nodes(&blocks, &variables).unwrap();
        }

        InstructionLowerer::new(&mut codegen, &variables)
            .lower_function_instructions(&blocks)
            .unwrap();

        {
            let mut cf_lowerer2 = ControlFlowLowerer::new(&mut codegen, &variables);
            cf_lowerer2.lower_terminators(&blocks).unwrap();
        }

        assert!(codegen.value_cache.get(SsaVariableId(1)).is_ok());
    }

    #[test]
    fn test_missing_ssa_variable_returns_structured_error() {
        let context = Context::create();
        let target_config = TargetConfig::default();
        let semantic_model = salivo_semantic::analyzer::SemanticModel::default();
        let codegen = SalivoCodegenContext::new(
            &context,
            "test_missing_var",
            &target_config,
            &semantic_model,
        )
        .unwrap();

        let res = codegen.value_cache.get(SsaVariableId(999));
        assert!(res.is_err());
        match res.unwrap_err() {
            crate::diagnostics::BackendError::VariableNotFound { var_id, .. } => {
                assert_eq!(var_id, SsaVariableId(999));
            }
            other => panic!("Expected VariableNotFound, got {:?}", other),
        }
    }

    #[test]
    fn test_lower_integer_division_and_modulo_safety() {
        let ctx = Context::create();
        let mut codegen = setup_context(&ctx);

        let var0 = SsaVariable {
            id: SsaVariableId(0),
            original_local: LocalId(0),
            version: 0,
            ty: SemanticType::Int,
        };
        let var1 = SsaVariable {
            id: SsaVariableId(1),
            original_local: LocalId(1),
            version: 0,
            ty: SemanticType::Int,
        };
        let var2 = SsaVariable {
            id: SsaVariableId(2),
            original_local: LocalId(2),
            version: 0,
            ty: SemanticType::Int,
        };
        let variables = vec![var0, var1, var2];

        // v2 = v0 / v1
        let inst_div = SsaInstruction::BinaryOp {
            target: SsaVariableId(2),
            op: HirBinaryOp::Div,
            left: SsaOperand::Variable(SsaVariableId(0)),
            right: SsaOperand::Variable(SsaVariableId(1)),
        };

        let blocks = vec![SsaBlock {
            id: BasicBlockId(0),
            phi_nodes: vec![],
            instructions: vec![inst_div],
            terminator: SsaTerminator::Return(Some(SsaOperand::Variable(SsaVariableId(2)))),
        }];

        let func = SsaFunction {
            name: "div_func".to_string(),
            is_async: false,
            blocks: blocks.clone(),
            variables: variables.clone(),
            return_type: SemanticType::Int,
            param_count: 2,
            escape_analysis: None,
        };

        FunctionLowerer::new(&mut codegen)
            .declare_functions(&[func.clone()])
            .unwrap();
        FunctionLowerer::new(&mut codegen)
            .prepare_definitions(&[func])
            .unwrap();

        let llvm_func = codegen.functions.get_by_name("div_func").unwrap();
        BlockLowerer::new(&mut codegen)
            .create_blocks(llvm_func, &blocks)
            .unwrap();

        {
            let mut cf_lowerer = ControlFlowLowerer::new(&mut codegen, &variables);
            cf_lowerer.allocate_phi_nodes(&blocks, &variables).unwrap();
        }

        InstructionLowerer::new(&mut codegen, &variables)
            .lower_function_instructions(&blocks)
            .unwrap();

        {
            let mut cf_lowerer2 = ControlFlowLowerer::new(&mut codegen, &variables);
            cf_lowerer2.lower_terminators(&blocks).unwrap();
        }

        assert!(codegen.value_cache.get(SsaVariableId(2)).is_ok());

        let bb_names: Vec<String> = llvm_func
            .get_basic_blocks()
            .iter()
            .map(|bb| bb.get_name().to_string_lossy().to_string())
            .collect();
        assert!(bb_names.iter().any(|name| name.contains("div_by_zero")));
        assert!(bb_names.iter().any(|name| name.contains("div_ok")));
        assert!(llvm_func.verify(true));
    }
}

/// `f` itself when it is a C-convention function of 64-bit integers; otherwise a C-ABI wrapper
/// `<f>.cabi(i64, ...) -> i64` that converts each argument to f's parameter type (integer cast,
/// float bits, pointer, or a String built from a C string), calls f with its own calling
/// convention, and returns the result as 64 bits (0 for void)
fn c_abi_thunk<'ctx>(
    ctx: &mut SalivoCodegenContext<'ctx>,
    f: inkwell::values::FunctionValue<'ctx>,
) -> Result<inkwell::values::FunctionValue<'ctx>, BackendError> {
    let i64_type = ctx.context.i64_type();
    let fty = f.get_type();
    let ret_is_i64 = fty.get_return_type() == Some(i64_type.into());
    let params_i64 = fty.get_param_types().iter().all(|t| *t == i64_type.into());
    if f.get_call_conventions() == 0 && ret_is_i64 && params_i64 {
        return Ok(f);
    }
    let fname = f.get_name().to_str().unwrap_or("fn").to_string();
    let thunk_name = format!("{}.cabi", fname);
    if let Some(t) = ctx.module.get_function(&thunk_name) {
        return Ok(t);
    }
    let n = fty.count_param_types() as usize;
    let thunk_params: Vec<inkwell::types::BasicMetadataTypeEnum<'ctx>> =
        (0..n).map(|_| i64_type.into()).collect();
    let thunk = ctx
        .module
        .add_function(&thunk_name, i64_type.fn_type(&thunk_params, false), None);
    let saved = ctx.builder.get_insert_block();
    let entry = ctx.context.append_basic_block(thunk, "entry");
    ctx.builder.position_at_end(entry);
    let mut args: Vec<inkwell::values::BasicMetadataValueEnum<'ctx>> = Vec::new();
    for (i, pt) in fty.get_param_types().iter().enumerate() {
        let raw = thunk.get_nth_param(i as u32).unwrap().into_int_value();
        let v: BasicValueEnum<'ctx> = if pt.is_int_type() {
            ctx.builder
                .build_int_cast(raw, pt.into_int_type(), "a")?
                .into()
        } else if pt.is_float_type() {
            ctx.builder.build_bitcast(raw, pt.into_float_type(), "a")?
        } else {
            let as_ptr = ctx.builder.build_int_to_ptr(
                raw,
                ctx.context
                    .i8_type()
                    .ptr_type(inkwell::AddressSpace::default()),
                "a",
            )?;
            crate::values::coerce_abi_value(
                &ctx.builder,
                Some(&ctx.module),
                as_ptr.into(),
                *pt,
                "function value argument",
            )?
        };
        args.push(v.into());
    }
    let call = ctx.builder.build_call(f, &args, "r")?;
    call.set_call_convention(f.get_call_conventions());
    let ret: inkwell::values::IntValue<'ctx> = match call.try_as_basic_value().left() {
        None => i64_type.const_zero(),
        Some(mut rv) => {
            if rv.is_struct_value() {
                rv = ctx
                    .builder
                    .build_extract_value(rv.into_struct_value(), 0, "r0")?;
            }
            if rv.is_pointer_value() {
                ctx.builder
                    .build_ptr_to_int(rv.into_pointer_value(), i64_type, "r")?
            } else if rv.is_float_value() {
                ctx.builder
                    .build_bitcast(rv, i64_type, "r")?
                    .into_int_value()
            } else {
                ctx.builder
                    .build_int_cast(rv.into_int_value(), i64_type, "r")?
            }
        }
    };
    ctx.builder.build_return(Some(&ret))?;
    if let Some(b) = saved {
        ctx.builder.position_at_end(b);
    }
    Ok(thunk)
}
