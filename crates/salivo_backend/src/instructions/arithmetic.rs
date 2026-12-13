// SPDX-License-Identifier: FSL-1.1-ALv2
/// Arithmetic and bitwise operation lowering.
use crate::context::SalivoCodegenContext;
use crate::diagnostics::BackendError;
use inkwell::values::{BasicValueEnum, IntValue};
use salivo_ir::hir::{HirBinaryOp, HirUnaryOp};

/// Lowers a signed integer division or modulo operation with runtime zero-check guarding.
/// `x / -1` and `x % -1` never reach `sdiv`/`srem` with a -1 divisor (INT_MIN / -1 is undefined in LLVM):
/// the result is `0 - x` and `0`, so INT_MIN wraps as in Stage 3. With SALIVO_OVERFLOW_CHECKS=1 at
/// compile time INT_MIN / -1 and INT_MIN % -1 panic like Stage 3.
pub fn build_safe_int_div_rem<'ctx>(
    codegen_ctx: &mut SalivoCodegenContext<'ctx>,
    op: HirBinaryOp,
    l: IntValue<'ctx>,
    r: IntValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, BackendError> {
    // Zero-check elision: If the divisor is a compile-time constant integer and non-zero,
    // it is mathematically guaranteed never to divide by zero at runtime.
    // Skip the redundant check, panic block, and branch jump entirely.
    if r.is_const() {
        if let Some(val) = r.get_sign_extended_constant() {
            if val != 0 && val != -1 {
                let result = if op == HirBinaryOp::Div {
                    codegen_ctx.builder.build_int_signed_div(l, r, name)?
                } else {
                    codegen_ctx.builder.build_int_signed_rem(l, r, name)?
                };
                return Ok(result);
            }
        }
    }

    let current_bb = codegen_ctx.builder.get_insert_block().ok_or_else(|| {
        BackendError::InternalCompilerError {
            message: "No insert block available for division lowering".to_string(),
            location: "arithmetic.rs",
        }
    })?;

    let current_fn =
        current_bb
            .get_parent()
            .ok_or_else(|| BackendError::InternalCompilerError {
                message: "Insert block has no parent function".to_string(),
                location: "arithmetic.rs",
            })?;

    let zero = r.get_type().const_zero();
    let is_zero = codegen_ctx.builder.build_int_compare(
        inkwell::IntPredicate::EQ,
        r,
        zero,
        "is_div_by_zero",
    )?;

    let panic_block = codegen_ctx
        .context
        .append_basic_block(current_fn, "div_by_zero");
    let ok_block = codegen_ctx.context.append_basic_block(current_fn, "div_ok");

    codegen_ctx
        .builder
        .build_conditional_branch(is_zero, panic_block, ok_block)?;

    // --- panic path ---
    codegen_ctx.builder.position_at_end(panic_block);
    let msg = if op == HirBinaryOp::Div {
        "runtime panic: integer division by zero\0"
    } else {
        "runtime panic: integer modulo by zero\0"
    };
    let msg_ptr = codegen_ctx
        .builder
        .build_global_string_ptr(msg, "divzero_msg")?;
    let panic_fn = crate::instructions::calls::get_or_declare_salivo_panic(codegen_ctx);
    codegen_ctx
        .builder
        .build_call(panic_fn, &[msg_ptr.as_pointer_value().into()], "panic_call")?;
    codegen_ctx.builder.build_unreachable()?;

    // --- normal path ---
    codegen_ctx.builder.position_at_end(ok_block);
    codegen_ctx
        .block_cache
        .update_current_block(current_bb, ok_block);

    let ty = r.get_type();
    let is_m1 = codegen_ctx.builder.build_int_compare(
        inkwell::IntPredicate::EQ,
        r,
        ty.const_all_ones(),
        "is_div_m1",
    )?;

    if std::env::var("SALIVO_OVERFLOW_CHECKS").as_deref() == Ok("1") {
        let min = ty.const_int(1u64 << (ty.get_bit_width() - 1), false);
        let is_min = codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::EQ,
            l,
            min,
            "is_div_min",
        )?;
        let ovf = codegen_ctx.builder.build_and(is_m1, is_min, "div_ovf")?;
        let ovf_block = codegen_ctx
            .context
            .append_basic_block(current_fn, "div_overflow");
        let go_block = codegen_ctx.context.append_basic_block(current_fn, "div_go");
        codegen_ctx
            .builder
            .build_conditional_branch(ovf, ovf_block, go_block)?;
        codegen_ctx.builder.position_at_end(ovf_block);
        let ovf_msg = if op == HirBinaryOp::Div {
            "integer overflow in division\0"
        } else {
            "integer overflow in remainder\0"
        };
        let ovf_ptr = codegen_ctx
            .builder
            .build_global_string_ptr(ovf_msg, "divovf_msg")?;
        codegen_ctx.builder.build_call(
            panic_fn,
            &[ovf_ptr.as_pointer_value().into()],
            "panic_call",
        )?;
        codegen_ctx.builder.build_unreachable()?;
        codegen_ctx.builder.position_at_end(go_block);
        codegen_ctx
            .block_cache
            .update_current_block(ok_block, go_block);
    }

    // a -1 divisor is replaced by 1 for the instruction, then the wrapped result is selected
    let safe_r = codegen_ctx
        .builder
        .build_select(is_m1, ty.const_int(1, false), r, "safe_div_r")?
        .into_int_value();
    let (quot, wrapped) = if op == HirBinaryOp::Div {
        (
            codegen_ctx
                .builder
                .build_int_signed_div(l, safe_r, "div_q")?,
            codegen_ctx.builder.build_int_neg(l, "div_neg")?,
        )
    } else {
        (
            codegen_ctx
                .builder
                .build_int_signed_rem(l, safe_r, "rem_q")?,
            ty.const_zero(),
        )
    };
    let result = codegen_ctx
        .builder
        .build_select(is_m1, wrapped, quot, name)?
        .into_int_value();

    Ok(result)
}

/// Lowers a binary arithmetic or bitwise operation.
pub fn lower_binary_op<'ctx>(
    codegen_ctx: &mut SalivoCodegenContext<'ctx>,
    op: HirBinaryOp,
    left: BasicValueEnum<'ctx>,
    right: BasicValueEnum<'ctx>,
    name: &str,
) -> Result<BasicValueEnum<'ctx>, BackendError> {
    match (left, right) {
        (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => match op {
            HirBinaryOp::Add => Ok(codegen_ctx.builder.build_int_add(l, r, name)?.into()),
            HirBinaryOp::Sub => Ok(codegen_ctx.builder.build_int_sub(l, r, name)?.into()),
            HirBinaryOp::Mul => Ok(codegen_ctx.builder.build_int_mul(l, r, name)?.into()),
            HirBinaryOp::Div | HirBinaryOp::Mod => {
                build_safe_int_div_rem(codegen_ctx, op, l, r, name).map(Into::into)
            }
            HirBinaryOp::And | HirBinaryOp::BitAnd => {
                Ok(codegen_ctx.builder.build_and(l, r, name)?.into())
            }
            HirBinaryOp::Or | HirBinaryOp::BitOr => {
                Ok(codegen_ctx.builder.build_or(l, r, name)?.into())
            }
            HirBinaryOp::BitXor => Ok(codegen_ctx.builder.build_xor(l, r, name)?.into()),
            HirBinaryOp::Shl => Ok(codegen_ctx.builder.build_left_shift(l, r, name)?.into()),
            HirBinaryOp::Shr => Ok(codegen_ctx
                .builder
                .build_right_shift(l, r, true, name)?
                .into()),
            _ => Err(BackendError::InternalCompilerError {
                message: format!("Unsupported integer binary operation {:?}", op),
                location: "arithmetic.rs",
            }),
        },
        (BasicValueEnum::FloatValue(l), BasicValueEnum::FloatValue(r)) => match op {
            HirBinaryOp::Add => Ok(codegen_ctx.builder.build_float_add(l, r, name)?.into()),
            HirBinaryOp::Sub => Ok(codegen_ctx.builder.build_float_sub(l, r, name)?.into()),
            HirBinaryOp::Mul => Ok(codegen_ctx.builder.build_float_mul(l, r, name)?.into()),
            HirBinaryOp::Div => Ok(codegen_ctx.builder.build_float_div(l, r, name)?.into()),
            HirBinaryOp::Mod => Ok(codegen_ctx.builder.build_float_rem(l, r, name)?.into()),
            _ => Err(BackendError::InternalCompilerError {
                message: format!("Unsupported float binary operation {:?}", op),
                location: "arithmetic.rs",
            }),
        },
        (BasicValueEnum::FloatValue(l), BasicValueEnum::IntValue(r)) => {
            let r_float = codegen_ctx.builder.build_signed_int_to_float(
                r,
                codegen_ctx.context.f64_type(),
                "convtmp",
            )?;
            lower_binary_op(codegen_ctx, op, l.into(), r_float.into(), name)
        }
        (BasicValueEnum::IntValue(l), BasicValueEnum::FloatValue(r)) => {
            let l_float = codegen_ctx.builder.build_signed_int_to_float(
                l,
                codegen_ctx.context.f64_type(),
                "convtmp",
            )?;
            lower_binary_op(codegen_ctx, op, l_float.into(), r.into(), name)
        }
        (BasicValueEnum::PointerValue(l), BasicValueEnum::PointerValue(r)) => {
            if matches!(op, HirBinaryOp::Add) {
                let l_ptr = crate::instructions::calls::to_i8_ptr(codegen_ctx, l.into())?;
                let r_ptr = crate::instructions::calls::to_i8_ptr(codegen_ctx, r.into())?;
                let concat_fn = codegen_ctx
                    .module
                    .get_function("rtconcat")
                    .unwrap_or_else(|| {
                        let i8_ptr = codegen_ctx
                            .context
                            .i8_type()
                            .ptr_type(inkwell::AddressSpace::default());
                        let fn_type = i8_ptr.fn_type(&[i8_ptr.into(), i8_ptr.into()], false);
                        codegen_ctx.module.add_function("rtconcat", fn_type, None)
                    });
                let call_res = codegen_ctx.builder.build_call(
                    concat_fn,
                    &[l_ptr.into(), r_ptr.into()],
                    "str_concat_res",
                )?;
                let res_ptr = call_res.try_as_basic_value().left().unwrap();
                Ok(res_ptr)
            } else {
                Err(BackendError::InternalCompilerError {
                    message: format!("Unsupported operation on pointer values {:?}", op),
                    location: "arithmetic.rs",
                })
            }
        }
        (l, r)
            if matches!(op, HirBinaryOp::Add) && (l.is_struct_value() || r.is_struct_value()) =>
        {
            let l_ptr = if l.is_int_value() {
                let l_i64 = crate::instructions::calls::to_i64(codegen_ctx, l)?;
                let int_to_str_fn =
                    crate::instructions::calls::get_or_declare_salivo_int_to_string(codegen_ctx);
                let l_str_call =
                    codegen_ctx
                        .builder
                        .build_call(int_to_str_fn, &[l_i64.into()], "l_str")?;
                l_str_call
                    .try_as_basic_value()
                    .left()
                    .unwrap()
                    .into_pointer_value()
            } else {
                crate::instructions::calls::to_i8_ptr(codegen_ctx, l)?
            };
            let r_ptr = if r.is_int_value() {
                let r_i64 = crate::instructions::calls::to_i64(codegen_ctx, r)?;
                let int_to_str_fn =
                    crate::instructions::calls::get_or_declare_salivo_int_to_string(codegen_ctx);
                let r_str_call =
                    codegen_ctx
                        .builder
                        .build_call(int_to_str_fn, &[r_i64.into()], "r_str")?;
                r_str_call
                    .try_as_basic_value()
                    .left()
                    .unwrap()
                    .into_pointer_value()
            } else {
                crate::instructions::calls::to_i8_ptr(codegen_ctx, r)?
            };
            let concat_fn = codegen_ctx
                .module
                .get_function("rtconcat")
                .unwrap_or_else(|| {
                    let i8_ptr = codegen_ctx
                        .context
                        .i8_type()
                        .ptr_type(inkwell::AddressSpace::default());
                    let fn_type = i8_ptr.fn_type(&[i8_ptr.into(), i8_ptr.into()], false);
                    codegen_ctx.module.add_function("rtconcat", fn_type, None)
                });
            let call_res = codegen_ctx.builder.build_call(
                concat_fn,
                &[l_ptr.into(), r_ptr.into()],
                "str_concat_res",
            )?;
            let res_ptr = call_res.try_as_basic_value().left().unwrap();
            if l.is_int_value() {
                free_string_temp(codegen_ctx, l_ptr.into())?;
            }
            if r.is_int_value() {
                free_string_temp(codegen_ctx, r_ptr.into())?;
            }
            Ok(res_ptr)
        }
        (BasicValueEnum::PointerValue(l), BasicValueEnum::IntValue(r)) => {
            if matches!(op, HirBinaryOp::Add) {
                let l_ptr = crate::instructions::calls::to_i8_ptr(codegen_ctx, l.into())?;
                let r_i64 = crate::instructions::calls::to_i64(codegen_ctx, r.into())?;
                let int_to_str_fn =
                    crate::instructions::calls::get_or_declare_salivo_int_to_string(codegen_ctx);
                let r_str_call =
                    codegen_ctx
                        .builder
                        .build_call(int_to_str_fn, &[r_i64.into()], "r_str")?;
                let r_ptr = r_str_call.try_as_basic_value().left().unwrap();
                let res = lower_binary_op(codegen_ctx, op, l_ptr.into(), r_ptr, name)?;
                free_string_temp(codegen_ctx, r_ptr)?;
                Ok(res)
            } else {
                let l_i64 = codegen_ctx.builder.build_ptr_to_int(
                    l,
                    codegen_ctx.context.i64_type(),
                    "ptr2int",
                )?;
                lower_binary_op(codegen_ctx, op, l_i64.into(), r.into(), name)
            }
        }
        (BasicValueEnum::IntValue(l), BasicValueEnum::PointerValue(r)) => {
            if matches!(op, HirBinaryOp::Add) {
                let l_i64 = crate::instructions::calls::to_i64(codegen_ctx, l.into())?;
                let r_ptr = crate::instructions::calls::to_i8_ptr(codegen_ctx, r.into())?;
                let int_to_str_fn =
                    crate::instructions::calls::get_or_declare_salivo_int_to_string(codegen_ctx);
                let l_str_call =
                    codegen_ctx
                        .builder
                        .build_call(int_to_str_fn, &[l_i64.into()], "l_str")?;
                let l_ptr = l_str_call.try_as_basic_value().left().unwrap();
                let res = lower_binary_op(codegen_ctx, op, l_ptr, r_ptr.into(), name)?;
                free_string_temp(codegen_ctx, l_ptr)?;
                Ok(res)
            } else {
                let r_i64 = codegen_ctx.builder.build_ptr_to_int(
                    r,
                    codegen_ctx.context.i64_type(),
                    "ptr2int",
                )?;
                lower_binary_op(codegen_ctx, op, l.into(), r_i64.into(), name)
            }
        }
        _ => Err(BackendError::InternalCompilerError {
            message: format!(
                "Type mismatch in binary operation {:?}: {:?} vs {:?}",
                op, left, right
            ),
            location: "arithmetic.rs",
        }),
    }
}

/// Lowers a unary operation (Negate, Not).
pub fn lower_unary_op<'ctx>(
    codegen_ctx: &mut SalivoCodegenContext<'ctx>,
    op: HirUnaryOp,
    val: BasicValueEnum<'ctx>,
    name: &str,
) -> Result<BasicValueEnum<'ctx>, BackendError> {
    match val {
        BasicValueEnum::IntValue(v) => match op {
            HirUnaryOp::Negate => Ok(codegen_ctx.builder.build_int_neg(v, name)?.into()),
            HirUnaryOp::BitNot => Ok(codegen_ctx.builder.build_not(v, name)?.into()),
            HirUnaryOp::Not => {
                let zero = v.get_type().const_zero();
                let is_zero = codegen_ctx.builder.build_int_compare(
                    inkwell::IntPredicate::EQ,
                    v,
                    zero,
                    "not_is_zero",
                )?;
                Ok(codegen_ctx
                    .builder
                    .build_int_z_extend(is_zero, v.get_type(), "not_zext")?
                    .into())
            }
        },
        BasicValueEnum::FloatValue(v) => match op {
            HirUnaryOp::Negate => Ok(codegen_ctx.builder.build_float_neg(v, name)?.into()),
            HirUnaryOp::Not | HirUnaryOp::BitNot => Err(BackendError::InternalCompilerError {
                message: "Cannot apply logical NOT to floating point value".to_string(),
                location: "arithmetic.rs",
            }),
        },
        BasicValueEnum::PointerValue(p) => match op {
            HirUnaryOp::Not => {
                let null_ptr = p.get_type().const_null();
                let is_null = codegen_ctx.builder.build_int_compare(
                    inkwell::IntPredicate::EQ,
                    p,
                    null_ptr,
                    "not_is_null",
                )?;
                Ok(codegen_ctx
                    .builder
                    .build_int_z_extend(is_null, codegen_ctx.context.i64_type(), "not_zext")?
                    .into())
            }
            HirUnaryOp::Negate | HirUnaryOp::BitNot => Err(BackendError::InternalCompilerError {
                message: "Cannot apply negation to pointer value".to_string(),
                location: "arithmetic.rs",
            }),
        },
        _ => Err(BackendError::InternalCompilerError {
            message: format!("Unsupported type for unary operation {:?}: {:?}", op, val),
            location: "arithmetic.rs",
        }),
    }
}

/// Frees the heap string held in an i64 slot (0 = nothing), with `salivo_deallocate` or `rtfreestr`
pub(crate) fn free_string_slot<'ctx>(
    codegen_ctx: &mut crate::context::SalivoCodegenContext<'ctx>,
    slot: inkwell::values::PointerValue<'ctx>,
    from_salivo_alloc: bool,
) -> Result<(), BackendError> {
    let i64_ty = codegen_ctx.context.i64_type();
    let addr = codegen_ctx
        .builder
        .build_load(i64_ty, slot, "str_temp_old")?
        .into_int_value();
    if from_salivo_alloc {
        let dealloc = codegen_ctx
            .module
            .get_function("salivo_deallocate")
            .unwrap_or_else(|| {
                let fn_ty = codegen_ctx
                    .context
                    .void_type()
                    .fn_type(&[i64_ty.into(), i64_ty.into(), i64_ty.into()], false);
                codegen_ctx
                    .module
                    .add_function("salivo_deallocate", fn_ty, None)
            });
        let zero = i64_ty.const_zero();
        let one = i64_ty.const_int(1, false);
        codegen_ctx
            .builder
            .build_call(dealloc, &[addr.into(), zero.into(), one.into()], "")?;
    } else {
        let ptr_ty = codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::default());
        let ptr = codegen_ctx
            .builder
            .build_int_to_ptr(addr, ptr_ty, "str_temp_ptr")?;
        free_string_temp(codegen_ctx, ptr.into())?;
    }
    Ok(())
}

/// Frees every cross-block string temporary slot (emitted before each return)
pub(crate) fn free_deferred_string_temps<'ctx>(
    codegen_ctx: &mut crate::context::SalivoCodegenContext<'ctx>,
) -> Result<(), BackendError> {
    // Producers merged into one owner share a slot: free each slot once
    let mut slots: Vec<(bool, inkwell::values::PointerValue<'ctx>)> = Vec::new();
    for entry in codegen_ctx.deferred_temps.values().copied() {
        if !slots.iter().any(|(_, s)| *s == entry.1) {
            slots.push(entry);
        }
    }
    for (from_salivo_alloc, slot) in slots {
        free_string_slot(codegen_ctx, slot, from_salivo_alloc)?;
    }
    Ok(())
}

/// Frees a heap string temporary (an `rtintstr`/`rtconcat` result) once it has been consumed
pub(crate) fn free_string_temp<'ctx>(
    codegen_ctx: &mut crate::context::SalivoCodegenContext<'ctx>,
    value: BasicValueEnum<'ctx>,
) -> Result<(), BackendError> {
    let i8_ptr = codegen_ctx
        .context
        .i8_type()
        .ptr_type(inkwell::AddressSpace::default());
    let free_fn = codegen_ctx
        .module
        .get_function("rtfreestr")
        .unwrap_or_else(|| {
            let fn_type = codegen_ctx
                .context
                .void_type()
                .fn_type(&[i8_ptr.into()], false);
            codegen_ctx.module.add_function("rtfreestr", fn_type, None)
        });
    let ptr = crate::instructions::calls::to_i8_ptr(codegen_ctx, value)?;
    codegen_ctx.builder.build_call(free_fn, &[ptr.into()], "")?;
    Ok(())
}
