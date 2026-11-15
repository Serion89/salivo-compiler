// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// Comparison operation lowering.
use crate::context::SalivoCodegenContext;
use crate::diagnostics::BackendError;
use inkwell::values::BasicValueEnum;
use inkwell::FloatPredicate;
use inkwell::IntPredicate;
use salivo_ir::hir::HirBinaryOp;

/// Lowers comparison operations (==, !=, <, <=, >, >=) for integers, floats, booleans, strings, and structs.
pub fn lower_comparison<'ctx>(
    codegen_ctx: &mut SalivoCodegenContext<'ctx>,
    op: HirBinaryOp,
    left: BasicValueEnum<'ctx>,
    right: BasicValueEnum<'ctx>,
    name: &str,
) -> Result<BasicValueEnum<'ctx>, BackendError> {
    let is_str_type_name = |name: &str| -> bool {
        (name.contains("String")
            || name.contains("StrSlice")
            || name == "string"
            || name.ends_with(".string"))
            && !name.contains("Vec")
            && !name.contains("Deque")
            && !name.contains("Map")
            && !name.contains("Set")
            && !name.contains("Stack")
            && !name.contains("Queue")
    };

    let extract_str_info = |codegen_ctx: &mut SalivoCodegenContext<'ctx>,
                            val: BasicValueEnum<'ctx>|
     -> Result<
        (
            BasicValueEnum<'ctx>,
            Option<inkwell::values::IntValue<'ctx>>,
        ),
        BackendError,
    > {
        if val.is_struct_value() {
            let st = val.into_struct_value();
            let st_ty = st.get_type();
            let s = st_ty.get_name().and_then(|n| n.to_str().ok()).unwrap_or("");
            if is_str_type_name(s) {
                let ptr_val =
                    if let Ok(field0) = codegen_ctx.builder.build_extract_value(st, 0, "str_ptr") {
                        if field0.is_pointer_value() {
                            field0
                        } else if field0.is_int_value() {
                            let i8_ptr = codegen_ctx
                                .context
                                .i8_type()
                                .ptr_type(inkwell::AddressSpace::default());
                            codegen_ctx
                                .builder
                                .build_int_to_ptr(field0.into_int_value(), i8_ptr, "int_to_ptr")?
                                .into()
                        } else {
                            field0
                        }
                    } else {
                        val
                    };
                let len_val = if st_ty.count_fields() >= 2 {
                    codegen_ctx
                        .builder
                        .build_extract_value(st, 1, "str_len")
                        .ok()
                        .map(|v| v.into_int_value())
                } else {
                    None
                };
                return Ok((ptr_val, len_val));
            }
        }
        Ok((val, None))
    };

    let (left_val, left_len) = extract_str_info(codegen_ctx, left)?;
    let (right_val, right_len) = extract_str_info(codegen_ctx, right)?;

    // Embedded-NUL safe string comparison using explicit length and memcmp
    if let (Some(l_len), Some(r_len)) = (left_len, right_len) {
        if let (BasicValueEnum::PointerValue(l_ptr), BasicValueEnum::PointerValue(r_ptr)) =
            (left_val, right_val)
        {
            let i8_ptr_ty = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let l_cast = codegen_ctx
                .builder
                .build_bitcast(l_ptr, i8_ptr_ty, "l_cast")?
                .into_pointer_value();
            let r_cast = codegen_ctx
                .builder
                .build_bitcast(r_ptr, i8_ptr_ty, "r_cast")?
                .into_pointer_value();

            let len_eq =
                codegen_ctx
                    .builder
                    .build_int_compare(IntPredicate::EQ, l_len, r_len, "len_eq")?;

            let memcmp_fn = codegen_ctx
                .module
                .get_function("memcmp")
                .unwrap_or_else(|| {
                    let i32_type = codegen_ctx.context.i32_type();
                    let i64_type = codegen_ctx.context.i64_type();
                    let fn_type = i32_type.fn_type(
                        &[i8_ptr_ty.into(), i8_ptr_ty.into(), i64_type.into()],
                        false,
                    );
                    codegen_ctx.module.add_function("memcmp", fn_type, None)
                });

            let memcmp_call = codegen_ctx.builder.build_call(
                memcmp_fn,
                &[l_cast.into(), r_cast.into(), l_len.into()],
                "memcmp_res",
            )?;
            let memcmp_res = memcmp_call
                .try_as_basic_value()
                .left()
                .unwrap()
                .into_int_value();
            let zero32 = codegen_ctx.context.i32_type().const_zero();
            let bytes_eq = codegen_ctx.builder.build_int_compare(
                IntPredicate::EQ,
                memcmp_res,
                zero32,
                "bytes_eq",
            )?;

            let are_equal = codegen_ctx.builder.build_and(len_eq, bytes_eq, "str_eq")?;
            return match op {
                HirBinaryOp::Equal => Ok(are_equal.into()),
                HirBinaryOp::NotEqual => {
                    let not_eq = codegen_ctx.builder.build_not(are_equal, "str_ne")?;
                    Ok(not_eq.into())
                }
                _ => {
                    let pred = match op {
                        HirBinaryOp::Greater => IntPredicate::SGT,
                        HirBinaryOp::Less => IntPredicate::SLT,
                        HirBinaryOp::GreaterEqual => IntPredicate::SGE,
                        HirBinaryOp::LessEqual => IntPredicate::SLE,
                        _ => IntPredicate::EQ,
                    };
                    Ok(codegen_ctx
                        .builder
                        .build_int_compare(pred, memcmp_res, zero32, name)?
                        .into())
                }
            };
        }
    }

    match (left_val, right_val) {
        (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
            let lw = l.get_type().get_bit_width();
            let rw = r.get_type().get_bit_width();
            let (l_comp, r_comp) = if lw < rw {
                (
                    codegen_ctx
                        .builder
                        .build_int_z_extend(l, r.get_type(), "zext_l")?,
                    r,
                )
            } else if rw < lw {
                (
                    l,
                    codegen_ctx
                        .builder
                        .build_int_z_extend(r, l.get_type(), "zext_r")?,
                )
            } else {
                (l, r)
            };
            let pred = match op {
                HirBinaryOp::Equal => IntPredicate::EQ,
                HirBinaryOp::NotEqual => IntPredicate::NE,
                HirBinaryOp::Greater => IntPredicate::SGT,
                HirBinaryOp::Less => IntPredicate::SLT,
                HirBinaryOp::GreaterEqual => IntPredicate::SGE,
                HirBinaryOp::LessEqual => IntPredicate::SLE,
                _ => {
                    return Err(BackendError::InternalCompilerError {
                        message: format!("Op {:?} is not a comparison operator", op),
                        location: "comparisons.rs",
                    });
                }
            };
            Ok(codegen_ctx
                .builder
                .build_int_compare(pred, l_comp, r_comp, name)?
                .into())
        }
        (BasicValueEnum::FloatValue(l), BasicValueEnum::FloatValue(r)) => {
            let pred = match op {
                HirBinaryOp::Equal => FloatPredicate::OEQ,
                HirBinaryOp::NotEqual => FloatPredicate::ONE,
                HirBinaryOp::Greater => FloatPredicate::OGT,
                HirBinaryOp::Less => FloatPredicate::OLT,
                HirBinaryOp::GreaterEqual => FloatPredicate::OGE,
                HirBinaryOp::LessEqual => FloatPredicate::OLE,
                _ => {
                    return Err(BackendError::InternalCompilerError {
                        message: format!("Op {:?} is not a comparison operator", op),
                        location: "comparisons.rs",
                    });
                }
            };
            Ok(codegen_ctx
                .builder
                .build_float_compare(pred, l, r, name)?
                .into())
        }
        (BasicValueEnum::PointerValue(l), BasicValueEnum::PointerValue(r)) => {
            let strcmp_fn = codegen_ctx
                .module
                .get_function("strcmp")
                .unwrap_or_else(|| {
                    let i8_ptr = codegen_ctx
                        .context
                        .i8_type()
                        .ptr_type(inkwell::AddressSpace::default());
                    let i32_type = codegen_ctx.context.i32_type();
                    let fn_type = i32_type.fn_type(&[i8_ptr.into(), i8_ptr.into()], false);
                    codegen_ctx.module.add_function("strcmp", fn_type, None)
                });
            let strcmp_call =
                codegen_ctx
                    .builder
                    .build_call(strcmp_fn, &[l.into(), r.into()], "strcmp_res")?;
            let strcmp_res = strcmp_call
                .try_as_basic_value()
                .left()
                .unwrap()
                .into_int_value();
            let zero = codegen_ctx.context.i32_type().const_zero();
            let pred = match op {
                HirBinaryOp::Equal => IntPredicate::EQ,
                HirBinaryOp::NotEqual => IntPredicate::NE,
                HirBinaryOp::Greater => IntPredicate::SGT,
                HirBinaryOp::Less => IntPredicate::SLT,
                HirBinaryOp::GreaterEqual => IntPredicate::SGE,
                HirBinaryOp::LessEqual => IntPredicate::SLE,
                _ => IntPredicate::EQ,
            };
            Ok(codegen_ctx
                .builder
                .build_int_compare(pred, strcmp_res, zero, name)?
                .into())
        }
        (BasicValueEnum::StructValue(l_st), BasicValueEnum::StructValue(r_st)) => {
            let l_ty = l_st.get_type();
            let r_ty = r_st.get_type();
            if l_ty.count_fields() != r_ty.count_fields() {
                return Ok(codegen_ctx.context.bool_type().const_int(0, false).into());
            }
            let mut all_eq = codegen_ctx.context.bool_type().const_int(1, false);
            for i in 0..l_ty.count_fields() {
                let lf =
                    codegen_ctx
                        .builder
                        .build_extract_value(l_st, i, &format!("cmp_lf_{}", i))?;
                let rf =
                    codegen_ctx
                        .builder
                        .build_extract_value(r_st, i, &format!("cmp_rf_{}", i))?;
                let f_cmp = lower_comparison(
                    codegen_ctx,
                    HirBinaryOp::Equal,
                    lf,
                    rf,
                    &format!("f_cmp_{}", i),
                )?;
                all_eq = codegen_ctx.builder.build_and(
                    all_eq,
                    f_cmp.into_int_value(),
                    &format!("and_cmp_{}", i),
                )?;
            }
            match op {
                HirBinaryOp::Equal => Ok(all_eq.into()),
                HirBinaryOp::NotEqual => {
                    let not_eq = codegen_ctx.builder.build_not(all_eq, "st_ne")?;
                    Ok(not_eq.into())
                }
                _ => Ok(all_eq.into()),
            }
        }
        (BasicValueEnum::PointerValue(l), BasicValueEnum::IntValue(r)) => {
            let l_int = codegen_ctx
                .builder
                .build_ptr_to_int(l, r.get_type(), "ptr_l")?;
            let pred = match op {
                HirBinaryOp::Equal => IntPredicate::EQ,
                HirBinaryOp::NotEqual => IntPredicate::NE,
                HirBinaryOp::Greater => IntPredicate::SGT,
                HirBinaryOp::Less => IntPredicate::SLT,
                HirBinaryOp::GreaterEqual => IntPredicate::SGE,
                HirBinaryOp::LessEqual => IntPredicate::SLE,
                _ => IntPredicate::EQ,
            };
            Ok(codegen_ctx
                .builder
                .build_int_compare(pred, l_int, r, name)?
                .into())
        }
        (BasicValueEnum::IntValue(l), BasicValueEnum::PointerValue(r)) => {
            let r_int = codegen_ctx
                .builder
                .build_ptr_to_int(r, l.get_type(), "ptr_r")?;
            let pred = match op {
                HirBinaryOp::Equal => IntPredicate::EQ,
                HirBinaryOp::NotEqual => IntPredicate::NE,
                HirBinaryOp::Greater => IntPredicate::SGT,
                HirBinaryOp::Less => IntPredicate::SLT,
                HirBinaryOp::GreaterEqual => IntPredicate::SGE,
                HirBinaryOp::LessEqual => IntPredicate::SLE,
                _ => IntPredicate::EQ,
            };
            Ok(codegen_ctx
                .builder
                .build_int_compare(pred, l, r_int, name)?
                .into())
        }
        _ => Ok(codegen_ctx.context.bool_type().const_int(0, false).into()),
    }
}
