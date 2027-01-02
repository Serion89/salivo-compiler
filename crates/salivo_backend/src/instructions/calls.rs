// SPDX-License-Identifier: FSL-1.1-ALv2
/// Function Call instruction lowering.
use crate::context::SalivoCodegenContext;
use crate::diagnostics::BackendError;
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, IntValue, PointerValue};
use salivo_ir::ssa::SsaVariableId;
use salivo_semantic::types::SemanticType;

pub(crate) fn to_i8_ptr<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
    val: BasicValueEnum<'ctx>,
) -> Result<PointerValue<'ctx>, BackendError> {
    let i8_ptr = codegen_ctx
        .context
        .i8_type()
        .ptr_type(inkwell::AddressSpace::default());
    match val {
        BasicValueEnum::PointerValue(p) => Ok(codegen_ctx
            .builder
            .build_bitcast(p, i8_ptr, "ptr_cast")?
            .into_pointer_value()),
        BasicValueEnum::IntValue(i) => {
            Ok(codegen_ctx
                .builder
                .build_int_to_ptr(i, i8_ptr, "int_to_ptr")?)
        }
        BasicValueEnum::StructValue(s) => {
            let field0 = codegen_ctx.builder.build_extract_value(s, 0, "str_ptr")?;
            to_i8_ptr(codegen_ctx, field0)
        }
        _ => Err(BackendError::InternalCompilerError {
            message: format!("Cannot convert value {:?} to i8 pointer", val),
            location: "calls.rs",
        }),
    }
}

pub(crate) fn to_i64<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
    val: BasicValueEnum<'ctx>,
) -> Result<IntValue<'ctx>, BackendError> {
    let i64_type = codegen_ctx.context.i64_type();
    match val {
        BasicValueEnum::IntValue(i) => {
            if i.get_type().get_bit_width() < 64 {
                Ok(codegen_ctx
                    .builder
                    .build_int_z_extend(i, i64_type, "zext")?)
            } else {
                Ok(i)
            }
        }
        BasicValueEnum::StructValue(s) => {
            let field0 = codegen_ctx.builder.build_extract_value(s, 0, "int_val")?;
            to_i64(codegen_ctx, field0)
        }
        BasicValueEnum::PointerValue(p) => Ok(codegen_ctx
            .builder
            .build_ptr_to_int(p, i64_type, "ptr2int")?),
        _ => Err(BackendError::InternalCompilerError {
            message: format!("Cannot convert value {:?} to i64 int", val),
            location: "calls.rs",
        }),
    }
}

fn extract_task_id_from_arg<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
    arg: BasicValueEnum<'ctx>,
) -> Result<IntValue<'ctx>, BackendError> {
    if arg.is_int_value() {
        Ok(arg.into_int_value())
    } else if arg.is_struct_value() {
        let s = arg.into_struct_value();
        let idx = if s.get_type().count_fields() > 1 {
            1
        } else {
            0
        };
        Ok(codegen_ctx
            .builder
            .build_extract_value(s, idx, "task_id_ext")?
            .into_int_value())
    } else if arg.is_pointer_value() {
        let ptr = arg.into_pointer_value();
        let i64_type = codegen_ctx.context.i64_type();
        let load_val = codegen_ctx
            .builder
            .build_load(i64_type, ptr, "task_id_load")?
            .into_int_value();
        Ok(load_val)
    } else {
        Err(BackendError::InternalCompilerError {
            message: format!("Invalid task ID argument value {:?}", arg),
            location: "calls.rs",
        })
    }
}

fn coerce_int_pair<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
    a: BasicValueEnum<'ctx>,
    b: BasicValueEnum<'ctx>,
) -> Result<(IntValue<'ctx>, IntValue<'ctx>), BackendError> {
    let a_int = if a.is_int_value() {
        a.into_int_value()
    } else if a.is_pointer_value() {
        codegen_ctx.builder.build_ptr_to_int(
            a.into_pointer_value(),
            codegen_ctx.context.i64_type(),
            "ptr_to_int",
        )?
    } else {
        return Err(BackendError::InternalCompilerError {
            message: format!("Cannot coerce argument 'a' {:?} to int", a),
            location: "calls.rs",
        });
    };
    let b_int = if b.is_int_value() {
        b.into_int_value()
    } else if b.is_pointer_value() {
        codegen_ctx.builder.build_ptr_to_int(
            b.into_pointer_value(),
            codegen_ctx.context.i64_type(),
            "ptr_to_int",
        )?
    } else {
        return Err(BackendError::InternalCompilerError {
            message: format!("Cannot coerce argument 'b' {:?} to int", b),
            location: "calls.rs",
        });
    };
    let a_w = a_int.get_type().get_bit_width();
    let b_w = b_int.get_type().get_bit_width();
    if a_w < b_w {
        let a_ext = codegen_ctx
            .builder
            .build_int_z_extend(a_int, b_int.get_type(), "zext")?;
        Ok((a_ext, b_int))
    } else if b_w < a_w {
        let b_ext = codegen_ctx
            .builder
            .build_int_z_extend(b_int, a_int.get_type(), "zext")?;
        Ok((a_int, b_ext))
    } else {
        Ok((a_int, b_int))
    }
}

fn get_or_declare_strlen<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("strlen")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("strlen", fn_type, None)
        })
}

#[allow(dead_code)]
fn get_or_declare_malloc<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("malloc")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into()], false);
            codegen_ctx.module.add_function("malloc", fn_type, None)
        })
}

fn get_or_declare_strcpy<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("strcpy")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into(), i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("strcpy", fn_type, None)
        })
}

fn get_or_declare_memcpy<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("memcpy")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i8_ptr_type.fn_type(
                &[i8_ptr_type.into(), i8_ptr_type.into(), i64_type.into()],
                false,
            );
            codegen_ctx.module.add_function("memcpy", fn_type, None)
        })
}

fn get_or_declare_strcat<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("strcat")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into(), i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("strcat", fn_type, None)
        })
}

fn get_or_declare_getenv<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("getenv")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("getenv", fn_type, None)
        })
}

fn get_or_declare_strncpy<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("strncpy")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i8_ptr_type.fn_type(
                &[i8_ptr_type.into(), i8_ptr_type.into(), i64_type.into()],
                false,
            );
            codegen_ctx.module.add_function("strncpy", fn_type, None)
        })
}

#[allow(dead_code)]
fn get_or_declare_i64toa<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("_i64toa")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let i64_type = codegen_ctx.context.i64_type();
            let i32_type = codegen_ctx.context.i32_type();
            let fn_type = i8_ptr_type.fn_type(
                &[i64_type.into(), i8_ptr_type.into(), i32_type.into()],
                false,
            );
            codegen_ctx.module.add_function("_i64toa", fn_type, None)
        })
}

pub(crate) fn get_or_declare_salivo_int_to_string<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtintstr")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into()], false);
            codegen_ctx.module.add_function("rtintstr", fn_type, None)
        })
}

fn get_or_declare_salivo_string_to_int<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtstrint")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("rtstrint", fn_type, None)
        })
}

fn get_or_declare_salivo_string_to_float<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtstrfloat")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let f64_type = codegen_ctx.context.f64_type();
            let fn_type = f64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("rtstrfloat", fn_type, None)
        })
}

pub(crate) fn get_or_declare_salivo_float_to_string<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtfloatstr")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let f64_type = codegen_ctx.context.f64_type();
            let fn_type = i8_ptr_type.fn_type(&[f64_type.into()], false);
            codegen_ctx.module.add_function("rtfloatstr", fn_type, None)
        })
}

fn get_or_declare_salivo_read_line<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtreadline")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[], false);
            codegen_ctx.module.add_function("rtreadline", fn_type, None)
        })
}

fn get_or_declare_salivo_get_env<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtgetenv")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("rtgetenv", fn_type, None)
        })
}

fn get_or_declare_salivo_read_int<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtreadint")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx.module.add_function("rtreadint", fn_type, None)
        })
}

fn get_or_declare_salivo_read_float<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtreadfloat")
        .unwrap_or_else(|| {
            let f64_type = codegen_ctx.context.f64_type();
            let fn_type = f64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("rtreadfloat", fn_type, None)
        })
}

#[allow(dead_code)]
fn get_or_declare_atoi64<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("_atoi64")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("_atoi64", fn_type, None)
        })
}

fn get_or_declare_salivo_net_listen<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_listen")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_listen", fn_type, None)
        })
}

fn get_or_declare_salivo_net_connect<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_connect")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_connect", fn_type, None)
        })
}

fn get_or_declare_salivo_net_accept<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_accept")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_accept", fn_type, None)
        })
}

fn get_or_declare_salivo_net_get_peer_ip<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_get_peer_ip")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_get_peer_ip", fn_type, None)
        })
}

fn get_or_declare_salivo_net_get_peer_port<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_get_peer_port")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_get_peer_port", fn_type, None)
        })
}

fn get_or_declare_salivo_net_resolve<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_resolve")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_resolve", fn_type, None)
        })
}

fn get_or_declare_salivo_net_reverse_lookup<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_reverse_lookup")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_reverse_lookup", fn_type, None)
        })
}

fn get_or_declare_salivo_net_listen_addr<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_listen_addr")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_listen_addr", fn_type, None)
        })
}

fn get_or_declare_salivo_net_connect_addr<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_connect_addr")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_connect_addr", fn_type, None)
        })
}

fn get_or_declare_salivo_thread_spawn<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_thread_spawn")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_thread_spawn", fn_type, None)
        })
}

fn get_or_declare_salivo_thread_join<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_thread_join")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_thread_join", fn_type, None)
        })
}

fn get_or_declare_salivo_thread_current_id<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_thread_current_id")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_thread_current_id", fn_type, None)
        })
}

fn get_or_declare_salivo_thread_yield<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_thread_yield")
        .unwrap_or_else(|| {
            let void_type = codegen_ctx.context.void_type();
            let fn_type = void_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_thread_yield", fn_type, None)
        })
}

fn get_or_declare_salivo_thread_sleep_ms<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_thread_sleep_ms")
        .unwrap_or_else(|| {
            let void_type = codegen_ctx.context.void_type();
            let fn_type = void_type.fn_type(&[codegen_ctx.context.i64_type().into()], false);
            codegen_ctx
                .module
                .add_function("salivo_thread_sleep_ms", fn_type, None)
        })
}

fn get_or_declare_exit<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx.module.get_function("exit").unwrap_or_else(|| {
        let i32_type = codegen_ctx.context.i32_type();
        let void_type = codegen_ctx.context.void_type();
        let fn_type = void_type.fn_type(&[i32_type.into()], false);
        codegen_ctx.module.add_function("exit", fn_type, None)
    })
}

fn get_or_declare_salivo_net_send<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_send")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i64_type.fn_type(&[i64_type.into(), i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_send", fn_type, None)
        })
}

fn get_or_declare_salivo_net_recv<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_recv")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_recv", fn_type, None)
        })
}

fn get_or_declare_salivo_net_close<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_net_close")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_net_close", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_open<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_open")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_open", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_close<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_close")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_close", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_execute<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_execute")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i64_type.fn_type(&[i64_type.into(), i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_execute", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_query_json<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_query_json")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into(), i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_query_json", fn_type, None)
        })
}

#[allow(dead_code)]
fn get_or_declare_salivo_alloc<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_alloc")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_alloc", fn_type, None)
        })
}

#[allow(dead_code)]
fn get_or_declare_salivo_alloc_zeroed<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_alloc_zeroed")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_alloc_zeroed", fn_type, None)
        })
}

#[allow(dead_code)]
fn get_or_declare_salivo_deallocate<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_deallocate")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let void_type = codegen_ctx.context.void_type();
            let fn_type =
                void_type.fn_type(&[i64_type.into(), i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_deallocate", fn_type, None)
        })
}

fn get_or_declare_salivo_reallocate<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_reallocate")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(
                &[
                    i64_type.into(),
                    i64_type.into(),
                    i64_type.into(),
                    i64_type.into(),
                ],
                false,
            );
            codegen_ctx
                .module
                .add_function("salivo_reallocate", fn_type, None)
        })
}

fn get_or_declare_salivo_random_int<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_random_int")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_random_int", fn_type, None)
        })
}

fn get_or_declare_salivo_c_file_open<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_file_open")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into(), i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_file_open", fn_type, None)
        })
}

fn get_or_declare_salivo_c_file_close<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_file_close")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_file_close", fn_type, None)
        })
}

fn get_or_declare_salivo_c_file_copy<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_file_copy")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into(), i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_file_copy", fn_type, None)
        })
}

/// Declares `i64 name(ptr, i64 x extra_i64)` in the C runtime.
fn get_or_declare_ptr_i64_runtime_fn<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
    name: &str,
    extra_i64: usize,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx.module.get_function(name).unwrap_or_else(|| {
        let i64_type = codegen_ctx.context.i64_type();
        let i8_ptr_type = codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::default());
        let mut params: Vec<inkwell::types::BasicMetadataTypeEnum> = vec![i8_ptr_type.into()];
        for _ in 0..extra_i64 {
            params.push(i64_type.into());
        }
        let fn_type = i64_type.fn_type(&params, false);
        codegen_ctx.module.add_function(name, fn_type, None)
    })
}

fn get_or_declare_salivo_system<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_system")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_system", fn_type, None)
        })
}

fn get_or_declare_salivo_c_file_read<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_file_read")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(
                &[i64_type.into(), i8_ptr_type.into(), i64_type.into()],
                false,
            );
            codegen_ctx
                .module
                .add_function("salivo_c_file_read", fn_type, None)
        })
}

fn get_or_declare_salivo_c_file_read_string<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_file_read_string")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_file_read_string", fn_type, None)
        })
}

fn get_or_declare_salivo_c_dir_list_string<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_dir_list_string")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_dir_list_string", fn_type, None)
        })
}

fn get_or_declare_salivo_c_dir_exists<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_dir_exists")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_dir_exists", fn_type, None)
        })
}

fn get_or_declare_salivo_c_dir_create<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_dir_create")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_dir_create", fn_type, None)
        })
}

fn get_or_declare_salivo_c_dir_remove<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_dir_remove")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_dir_remove", fn_type, None)
        })
}

fn get_or_declare_salivo_c_dir_list<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_dir_list")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_dir_list", fn_type, None)
        })
}

fn get_or_declare_salivo_c_file_remove<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_file_remove")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_file_remove", fn_type, None)
        })
}

fn get_or_declare_salivo_c_file_is_open<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_file_is_open")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_file_is_open", fn_type, None)
        })
}

fn get_or_declare_salivo_mutex_create<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_mutex_create")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_mutex_create", fn_type, None)
        })
}

fn get_or_declare_salivo_mutex_lock<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_mutex_lock")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_mutex_lock", fn_type, None)
        })
}

fn get_or_declare_salivo_mutex_try_lock<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_mutex_try_lock")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_mutex_try_lock", fn_type, None)
        })
}

fn get_or_declare_salivo_mutex_unlock<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_mutex_unlock")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_mutex_unlock", fn_type, None)
        })
}

fn get_or_declare_salivo_mutex_is_locked<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_mutex_is_locked")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_mutex_is_locked", fn_type, None)
        })
}

fn get_or_declare_salivo_mutex_owner<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_mutex_owner")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_mutex_owner", fn_type, None)
        })
}

fn get_or_declare_salivo_c_file_write<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_file_write")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(
                &[i64_type.into(), i8_ptr_type.into(), i64_type.into()],
                false,
            );
            codegen_ctx
                .module
                .add_function("salivo_c_file_write", fn_type, None)
        })
}

fn get_or_declare_salivo_c_file_write_buf<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_file_write_buf")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type =
                i64_type.fn_type(&[i64_type.into(), i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_file_write_buf", fn_type, None)
        })
}

fn get_or_declare_salivo_c_file_flush<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_file_flush")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_file_flush", fn_type, None)
        })
}

fn get_or_declare_salivo_c_dir_change_directory<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_dir_change_directory")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_dir_change_directory", fn_type, None)
        })
}

fn get_or_declare_salivo_c_file_size<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_c_file_size")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_c_file_size", fn_type, None)
        })
}

fn get_or_declare_salivo_clock_nanos<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_clock_nanos")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_clock_nanos", fn_type, None)
        })
}

fn get_or_declare_salivo_sleep_nanos<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sleep_nanos")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let void_type = codegen_ctx.context.void_type();
            let fn_type = void_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sleep_nanos", fn_type, None)
        })
}

fn get_or_declare_salivo_process_cwd<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_process_cwd")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i8_ptr_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_process_cwd", fn_type, None)
        })
}

fn get_or_declare_salivo_to_upper<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtupper")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("rtupper", fn_type, None)
        })
}

fn get_or_declare_salivo_to_lower<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtlower")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("rtlower", fn_type, None)
        })
}

fn get_or_declare_salivo_trim<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rttrim")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("rttrim", fn_type, None)
        })
}

pub(crate) fn get_or_declare_salivo_debug_str<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtdebugstr")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("rtdebugstr", fn_type, None)
        })
}

fn get_or_declare_salivo_bool_to_string<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtboolstr")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into()], false);
            codegen_ctx.module.add_function("rtboolstr", fn_type, None)
        })
}

fn get_or_declare_salivo_char_to_string<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtcharstr")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into()], false);
            codegen_ctx.module.add_function("rtcharstr", fn_type, None)
        })
}

fn get_or_declare_salivo_debug_char<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtdebugchar")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("rtdebugchar", fn_type, None)
        })
}

fn get_or_declare_salivo_flush_stdout<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtflushstdout")
        .unwrap_or_else(|| {
            let void_type = codegen_ctx.context.void_type();
            let fn_type = void_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("rtflushstdout", fn_type, None)
        })
}

fn get_or_declare_salivo_string_len<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtstrlen")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("rtstrlen", fn_type, None)
        })
}

fn get_or_declare_salivo_substring<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtsubstr")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i8_ptr_type.fn_type(
                &[i8_ptr_type.into(), i64_type.into(), i64_type.into()],
                false,
            );
            codegen_ctx.module.add_function("rtsubstr", fn_type, None)
        })
}

fn get_or_declare_salivo_format_debug_str<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtfmtdebug")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("rtfmtdebug", fn_type, None)
        })
}

fn get_or_declare_salivo_crypto_sha256_str<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_crypto_sha256_str")
        .unwrap_or_else(|| {
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_crypto_sha256_str", fn_type, None)
        })
}

fn get_or_declare_salivo_crypto_sha256_buf<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_crypto_sha256_buf")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type =
                i64_type.fn_type(&[i64_type.into(), i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_crypto_sha256_buf", fn_type, None)
        })
}

fn get_or_declare_salivo_crypto_sha256_state<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_crypto_sha256_state")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i32_type = codegen_ctx.context.i32_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into(), i32_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_crypto_sha256_state", fn_type, None)
        })
}

fn get_or_declare_salivo_crypto_random_bytes<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_crypto_random_bytes")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_crypto_random_bytes", fn_type, None)
        })
}

fn get_or_declare_salivo_crypto_aes256_encrypt<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_crypto_aes256_encrypt")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(
                &[
                    i64_type.into(),
                    i64_type.into(),
                    i64_type.into(),
                    i64_type.into(),
                ],
                false,
            );
            codegen_ctx
                .module
                .add_function("salivo_crypto_aes256_encrypt", fn_type, None)
        })
}

fn get_or_declare_salivo_crypto_aes256_decrypt<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_crypto_aes256_decrypt")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(
                &[
                    i64_type.into(),
                    i64_type.into(),
                    i64_type.into(),
                    i64_type.into(),
                ],
                false,
            );
            codegen_ctx
                .module
                .add_function("salivo_crypto_aes256_decrypt", fn_type, None)
        })
}

fn get_or_declare_salivo_condvar_create<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_condvar_create")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_condvar_create", fn_type, None)
        })
}

fn get_or_declare_salivo_condvar_wait<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_condvar_wait")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_condvar_wait", fn_type, None)
        })
}

fn get_or_declare_salivo_condvar_notify_one<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_condvar_notify_one")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_condvar_notify_one", fn_type, None)
        })
}

fn get_or_declare_salivo_condvar_notify_all<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_condvar_notify_all")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_condvar_notify_all", fn_type, None)
        })
}

fn get_or_declare_salivo_condvar_waiter_count<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_condvar_waiter_count")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_condvar_waiter_count", fn_type, None)
        })
}

fn get_or_declare_salivo_rwlock_create<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_rwlock_create")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_rwlock_create", fn_type, None)
        })
}

fn get_or_declare_salivo_rwlock_read<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_rwlock_read")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_rwlock_read", fn_type, None)
        })
}

fn get_or_declare_salivo_rwlock_try_read<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_rwlock_try_read")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_rwlock_try_read", fn_type, None)
        })
}

fn get_or_declare_salivo_rwlock_write<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_rwlock_write")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_rwlock_write", fn_type, None)
        })
}

fn get_or_declare_salivo_rwlock_try_write<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_rwlock_try_write")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_rwlock_try_write", fn_type, None)
        })
}

fn get_or_declare_salivo_rwlock_unlock_read<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_rwlock_unlock_read")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_rwlock_unlock_read", fn_type, None)
        })
}

fn get_or_declare_salivo_rwlock_unlock_write<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_rwlock_unlock_write")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_rwlock_unlock_write", fn_type, None)
        })
}

fn get_or_declare_salivo_rwlock_reader_count<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_rwlock_reader_count")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_rwlock_reader_count", fn_type, None)
        })
}

fn get_or_declare_salivo_rwlock_is_write_locked<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_rwlock_is_write_locked")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_rwlock_is_write_locked", fn_type, None)
        })
}

fn get_or_declare_salivo_time_now_ms<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_time_now_ms")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_time_now_ms", fn_type, None)
        })
}

fn get_or_declare_salivo_sleep_ms<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sleep_ms")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let void_type = codegen_ctx.context.void_type();
            let fn_type = void_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sleep_ms", fn_type, None)
        })
}

#[allow(dead_code)]
pub(crate) fn build_bounds_checked_gep<'ctx>(
    builder: &inkwell::builder::Builder<'ctx>,
    i64_type: inkwell::types::IntType<'ctx>,
    array_type: inkwell::types::ArrayType<'ctx>,
    pointer: inkwell::values::PointerValue<'ctx>,
    index: inkwell::values::IntValue<'ctx>,
    name: &str,
) -> Result<inkwell::values::PointerValue<'ctx>, BackendError> {
    let array_len = array_type.len() as u64;
    let bound_val = i64_type.const_int(if array_len > 0 { array_len } else { 1 }, false);
    let bounded_index =
        builder.build_int_unsigned_rem(index, bound_val, &format!("{}_bounded", name))?;
    let gep = unsafe {
        builder.build_gep(
            array_type,
            pointer,
            &[i64_type.const_zero(), bounded_index],
            name,
        )?
    };
    Ok(gep)
}

#[allow(dead_code)]
pub(crate) fn build_bounds_checked_gep_unwrap<'ctx>(
    builder: &inkwell::builder::Builder<'ctx>,
    i64_type: inkwell::types::IntType<'ctx>,
    array_type: inkwell::types::ArrayType<'ctx>,
    pointer: inkwell::values::PointerValue<'ctx>,
    index: inkwell::values::IntValue<'ctx>,
    name: &str,
) -> inkwell::values::PointerValue<'ctx> {
    let array_len = array_type.len() as u64;
    let bound_val = i64_type.const_int(if array_len > 0 { array_len } else { 1 }, false);
    let bounded_index = builder
        .build_int_unsigned_rem(index, bound_val, &format!("{}_bounded", name))
        .unwrap();
    unsafe {
        builder
            .build_gep(
                array_type,
                pointer,
                &[i64_type.const_zero(), bounded_index],
                name,
            )
            .unwrap()
    }
}

#[allow(dead_code)]
fn get_or_declare_salivo_mem_read_byte<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_mem_read_byte")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_mem_read_byte", fn_type, None)
        })
}

#[allow(dead_code)]
fn get_or_declare_salivo_mem_write_byte<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_mem_write_byte")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let void_type = codegen_ctx.context.void_type();
            let fn_type =
                void_type.fn_type(&[i64_type.into(), i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_mem_write_byte", fn_type, None)
        })
}

#[allow(dead_code)]
fn get_or_declare_salivo_mem_read_i64<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_mem_read_i64")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_mem_read_i64", fn_type, None)
        })
}

#[allow(dead_code)]
fn get_or_declare_salivo_mem_write_i64<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_mem_write_i64")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let void_type = codegen_ctx.context.void_type();
            let fn_type =
                void_type.fn_type(&[i64_type.into(), i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_mem_write_i64", fn_type, None)
        })
}

fn get_or_declare_salivo_mem_copy<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtmemcopy")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let void_type = codegen_ctx.context.void_type();
            let fn_type =
                void_type.fn_type(&[i64_type.into(), i64_type.into(), i64_type.into()], false);
            codegen_ctx.module.add_function("rtmemcopy", fn_type, None)
        })
}

fn get_or_declare_salivo_mem_move<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtmemmove")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let void_type = codegen_ctx.context.void_type();
            let fn_type =
                void_type.fn_type(&[i64_type.into(), i64_type.into(), i64_type.into()], false);
            codegen_ctx.module.add_function("rtmemmove", fn_type, None)
        })
}

fn get_or_declare_salivo_mem_fill<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtmemfill")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let void_type = codegen_ctx.context.void_type();
            let fn_type =
                void_type.fn_type(&[i64_type.into(), i64_type.into(), i64_type.into()], false);
            codegen_ctx.module.add_function("rtmemfill", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_prepare<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_prepare")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i64_type.fn_type(&[i64_type.into(), i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_prepare", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_step<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_step")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_step", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_column_count<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_column_count")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_column_count", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_column_name<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_column_name")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_column_name", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_column_text<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_column_text")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_column_text", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_column_int<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_column_int")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_column_int", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_rows_affected<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_rows_affected")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_rows_affected", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_last_insert_id<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_last_insert_id")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_last_insert_id", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_begin<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_begin")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_begin", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_commit<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_commit")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_commit", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_rollback<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_rollback")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_rollback", fn_type, None)
        })
}

fn get_or_declare_salivo_sqlite_finalize<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_sqlite_finalize")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_sqlite_finalize", fn_type, None)
        })
}

fn get_or_declare_salivo_task_spawn<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_spawn")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_spawn", fn_type, None)
        })
}

fn get_or_declare_salivo_task_enqueue_ready<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_enqueue_ready")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let void_type = codegen_ctx.context.void_type();
            let fn_type = void_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_enqueue_ready", fn_type, None)
        })
}

fn get_or_declare_salivo_task_dequeue_ready<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_dequeue_ready")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_task_dequeue_ready", fn_type, None)
        })
}

fn get_or_declare_salivo_task_ready_queue_empty<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_ready_queue_empty")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_task_ready_queue_empty", fn_type, None)
        })
}

fn get_or_declare_salivo_task_ready_queue_size<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_ready_queue_size")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_task_ready_queue_size", fn_type, None)
        })
}

fn get_or_declare_salivo_task_get_state<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_get_state")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_get_state", fn_type, None)
        })
}

fn get_or_declare_salivo_task_set_state<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_set_state")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_set_state", fn_type, None)
        })
}

fn get_or_declare_salivo_task_destroy<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_destroy")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_destroy", fn_type, None)
        })
}

fn get_or_declare_salivo_task_get_last_poll_result<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_get_last_poll_result")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_task_get_last_poll_result", fn_type, None)
        })
}

fn get_or_declare_salivo_task_set_last_poll_result<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_set_last_poll_result")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_set_last_poll_result", fn_type, None)
        })
}

fn get_or_declare_salivo_task_spawn_fn<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_spawn_fn")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_spawn_fn", fn_type, None)
        })
}

fn get_or_declare_salivo_task_fail<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_fail")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i64_type.into(), ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_fail", fn_type, None)
        })
}

fn get_or_declare_salivo_task_is_failed<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_is_failed")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_is_failed", fn_type, None)
        })
}

fn get_or_declare_salivo_task_spawn_val<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_spawn_val")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_spawn_val", fn_type, None)
        })
}

fn get_or_declare_salivo_task_execute<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_execute")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_execute", fn_type, None)
        })
}

fn get_or_declare_salivo_task_get_result<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_get_result")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_get_result", fn_type, None)
        })
}

fn get_or_declare_salivo_task_set_result<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_set_result")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_set_result", fn_type, None)
        })
}

fn get_or_declare_salivo_task_cancel<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_cancel")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_cancel", fn_type, None)
        })
}

fn get_or_declare_salivo_task_is_cancelled<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_task_is_cancelled")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_task_is_cancelled", fn_type, None)
        })
}

fn get_or_declare_salivo_scope_create<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_scope_create")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_scope_create", fn_type, None)
        })
}

fn get_or_declare_salivo_scope_spawn<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_scope_spawn")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_scope_spawn", fn_type, None)
        })
}

fn get_or_declare_salivo_scope_join<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_scope_join")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_scope_join", fn_type, None)
        })
}

fn get_or_declare_salivo_scope_cancel<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_scope_cancel")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_scope_cancel", fn_type, None)
        })
}

fn get_or_declare_salivo_scope_wait<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_scope_wait")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_scope_wait", fn_type, None)
        })
}

fn get_or_declare_salivo_scope_join_all<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_scope_join_all")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_scope_join_all", fn_type, None)
        })
}

fn get_or_declare_salivo_scope_wait_any<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_scope_wait_any")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_scope_wait_any", fn_type, None)
        })
}

fn get_or_declare_salivo_scope_wait_all<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_scope_wait_all")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_scope_wait_all", fn_type, None)
        })
}

fn get_or_declare_salivo_token_create<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_token_create")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_token_create", fn_type, None)
        })
}

fn get_or_declare_salivo_token_cancel<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_token_cancel")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_token_cancel", fn_type, None)
        })
}

fn get_or_declare_salivo_token_is_cancelled<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_token_is_cancelled")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_token_is_cancelled", fn_type, None)
        })
}

pub(crate) fn get_or_declare_salivo_panic<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("rtpanic")
        .unwrap_or_else(|| {
            let void_type = codegen_ctx.context.void_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = void_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx.module.add_function("rtpanic", fn_type, None)
        })
}

// --- GUI Runtime Declarations ---
fn get_or_declare_salivo_gui_create_window<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_gui_create_window")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type =
                i64_type.fn_type(&[i8_ptr.into(), i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_gui_create_window", fn_type, None)
        })
}

fn get_or_declare_salivo_gui_show_window<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_gui_show_window")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_gui_show_window", fn_type, None)
        })
}

fn get_or_declare_salivo_gui_close_window<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_gui_close_window")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_gui_close_window", fn_type, None)
        })
}

fn get_or_declare_salivo_gui_poll_events<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_gui_poll_events")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_gui_poll_events", fn_type, None)
        })
}

fn get_or_declare_salivo_gui_is_window_open<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_gui_is_window_open")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_gui_is_window_open", fn_type, None)
        })
}

fn get_or_declare_salivo_gui_set_window_title<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_gui_set_window_title")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i64_type.into(), i8_ptr.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_gui_set_window_title", fn_type, None)
        })
}

fn get_or_declare_salivo_gui_set_clipboard<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_gui_set_clipboard")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_gui_set_clipboard", fn_type, None)
        })
}

fn get_or_declare_salivo_gui_get_clipboard<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_gui_get_clipboard")
        .unwrap_or_else(|| {
            let i8_ptr = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i8_ptr.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_gui_get_clipboard", fn_type, None)
        })
}

fn get_or_declare_salivo_gui_message_box<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_gui_message_box")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = i64_type.fn_type(&[i8_ptr.into(), i8_ptr.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_gui_message_box", fn_type, None)
        })
}

fn get_or_declare_salivo_gui_poll_input<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_gui_poll_input")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_gui_poll_input", fn_type, None)
        })
}

fn get_or_declare_salivo_channel_create<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_channel_create")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[], false);
            codegen_ctx
                .module
                .add_function("salivo_channel_create", fn_type, None)
        })
}

fn get_or_declare_salivo_channel_send<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_channel_send")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i64_type.fn_type(&[i64_type.into(), i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_channel_send", fn_type, None)
        })
}

fn get_or_declare_salivo_channel_recv<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_channel_recv")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_channel_recv", fn_type, None)
        })
}

fn get_or_declare_salivo_channel_send_i64<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_channel_send_i64")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_channel_send_i64", fn_type, None)
        })
}

fn get_or_declare_salivo_channel_recv_i64<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_channel_recv_i64")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_channel_recv_i64", fn_type, None)
        })
}

fn get_or_declare_salivo_channel_peek<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_channel_peek")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_channel_peek", fn_type, None)
        })
}

fn get_or_declare_salivo_channel_try_recv<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_channel_try_recv")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::from(0));
            let fn_type = i8_ptr_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_channel_try_recv", fn_type, None)
        })
}

fn get_or_declare_salivo_atomic_bool_create<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_atomic_bool_create")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_atomic_bool_create", fn_type, None)
        })
}

fn get_or_declare_salivo_atomic_bool_load<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_atomic_bool_load")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_atomic_bool_load", fn_type, None)
        })
}

fn get_or_declare_salivo_atomic_bool_store<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_atomic_bool_store")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let void_type = codegen_ctx.context.void_type();
            let fn_type = void_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_atomic_bool_store", fn_type, None)
        })
}

fn get_or_declare_salivo_atomic_bool_swap<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_atomic_bool_swap")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_atomic_bool_swap", fn_type, None)
        })
}

fn get_or_declare_salivo_atomic_int_create<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_atomic_int_create")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_atomic_int_create", fn_type, None)
        })
}

fn get_or_declare_salivo_atomic_int_load<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_atomic_int_load")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_atomic_int_load", fn_type, None)
        })
}

fn get_or_declare_salivo_atomic_int_store<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_atomic_int_store")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let void_type = codegen_ctx.context.void_type();
            let fn_type = void_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_atomic_int_store", fn_type, None)
        })
}

#[allow(dead_code)]
fn get_or_declare_salivo_atomic_int_fetch_add<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_atomic_int_fetch_add")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_atomic_int_fetch_add", fn_type, None)
        })
}

#[allow(dead_code)]
fn get_or_declare_salivo_atomic_int_swap<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_atomic_int_swap")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_atomic_int_swap", fn_type, None)
        })
}

fn get_or_declare_salivo_atomic_int_fetch_sub<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_atomic_int_fetch_sub")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_atomic_int_fetch_sub", fn_type, None)
        })
}

fn get_or_declare_salivo_atomic_int_compare_exchange<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_atomic_int_compare_exchange")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type =
                i64_type.fn_type(&[i64_type.into(), i64_type.into(), i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_atomic_int_compare_exchange", fn_type, None)
        })
}

fn get_or_declare_salivo_channel_size<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_channel_size")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_channel_size", fn_type, None)
        })
}

fn get_or_declare_salivo_channel_close<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_channel_close")
        .unwrap_or_else(|| {
            let i64_type = codegen_ctx.context.i64_type();
            let fn_type = i64_type.fn_type(&[i64_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_channel_close", fn_type, None)
        })
}

fn get_or_declare_salivo_arc_release<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_arc_release")
        .unwrap_or_else(|| {
            let void_type = codegen_ctx.context.void_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = void_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_arc_release", fn_type, None)
        })
}

fn get_or_declare_salivo_arc_retain<'ctx>(
    codegen_ctx: &SalivoCodegenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    codegen_ctx
        .module
        .get_function("salivo_arc_retain")
        .unwrap_or_else(|| {
            let void_type = codegen_ctx.context.void_type();
            let i8_ptr_type = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let fn_type = void_type.fn_type(&[i8_ptr_type.into()], false);
            codegen_ctx
                .module
                .add_function("salivo_arc_retain", fn_type, None)
        })
}

fn write_i64_at_offset<'ctx>(
    codegen_ctx: &mut SalivoCodegenContext<'ctx>,
    base_addr: inkwell::values::IntValue<'ctx>,
    offset: i64,
    val: inkwell::values::IntValue<'ctx>,
) -> Result<(), BackendError> {
    let off_const = codegen_ctx
        .context
        .i64_type()
        .const_int(offset as u64, false);
    let target_addr = codegen_ctx
        .builder
        .build_int_add(base_addr, off_const, "target_addr")?;
    let ptr = codegen_ctx.builder.build_int_to_ptr(
        target_addr,
        codegen_ctx
            .context
            .i64_type()
            .ptr_type(inkwell::AddressSpace::default()),
        "target_ptr",
    )?;
    codegen_ctx.builder.build_store(ptr, val)?;
    Ok(())
}

fn lookup_struct_symbol<'a>(
    semantic_model: &'a salivo_semantic::analyzer::SemanticModel,
    name: &str,
) -> Option<&'a salivo_semantic::symbol_table::Symbol> {
    semantic_model.types.get(name).or_else(|| {
        semantic_model.types.iter().find_map(|(fqn, sym)| {
            if fqn == name || fqn.ends_with(&format!(".{}", name)) {
                Some(sym)
            } else {
                None
            }
        })
    })
}

fn compute_semantic_type_size(
    model: &salivo_semantic::analyzer::SemanticModel,
    ty: &SemanticType,
) -> usize {
    match ty {
        SemanticType::Byte | SemanticType::Char | SemanticType::Bool => 1,
        SemanticType::Short => 2,
        SemanticType::Int | SemanticType::Long | SemanticType::Float | SemanticType::Double => 8,
        SemanticType::String => 24,
        SemanticType::Reference { target, .. } => {
            if **target == SemanticType::String {
                16
            } else {
                8
            }
        }
        SemanticType::Struct(name) => {
            if let Some(salivo_semantic::symbol_table::Symbol::Struct { fields, .. }) =
                lookup_struct_symbol(model, name)
            {
                let mut size = 0;
                let mut max_align = 1;
                let ordered_fields: Vec<_> = fields.iter().collect();
                for (_, fty) in ordered_fields {
                    let s = compute_semantic_type_size(model, fty);
                    let a = compute_semantic_type_align(model, fty);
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
                24
            } else if base_name == "Option"
                || base_name == "std_core.Option"
                || base_name == "salivo.std.core.Option"
            {
                let inner_stride = type_args
                    .first()
                    .map(|t| compute_semantic_type_stride(model, t))
                    .unwrap_or(8);
                8 + inner_stride
            } else if let Some(salivo_semantic::symbol_table::Symbol::Struct {
                type_parameters,
                fields,
                ..
            }) = lookup_struct_symbol(model, base_name)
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
                    let s = compute_semantic_type_size(model, &subbed);
                    let a = compute_semantic_type_align(model, &subbed);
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
                    let s = compute_semantic_type_size(model, t);
                    let a = compute_semantic_type_align(model, t);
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
        _ => ty.size_in_bytes(),
    }
}

fn compute_semantic_type_align(
    model: &salivo_semantic::analyzer::SemanticModel,
    ty: &SemanticType,
) -> usize {
    match ty {
        SemanticType::Byte | SemanticType::Char | SemanticType::Bool => 1,
        SemanticType::Short => 2,
        SemanticType::Int | SemanticType::Long | SemanticType::Float | SemanticType::Double => 8,
        SemanticType::String | SemanticType::Reference { .. } => 8,
        SemanticType::Struct(name) => {
            if let Some(salivo_semantic::symbol_table::Symbol::Struct { fields, .. }) =
                lookup_struct_symbol(model, name)
            {
                let mut max_align = 1;
                for (_, fty) in fields {
                    let a = compute_semantic_type_align(model, fty);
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
            } else if base_name == "Option"
                || base_name == "std_core.Option"
                || base_name == "salivo.std.core.Option"
            {
                let inner_align = type_args
                    .first()
                    .map(|t| compute_semantic_type_align(model, t))
                    .unwrap_or(8);
                8.max(inner_align)
            } else if let Some(salivo_semantic::symbol_table::Symbol::Struct {
                type_parameters,
                fields,
                ..
            }) = lookup_struct_symbol(model, base_name)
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
                    let a = compute_semantic_type_align(model, &subbed);
                    if a > max_align {
                        max_align = a;
                    }
                }
                max_align
            } else {
                type_args
                    .iter()
                    .map(|t| compute_semantic_type_align(model, t))
                    .max()
                    .unwrap_or(8)
            }
        }
        _ => ty.alignment_in_bytes(),
    }
}

pub(crate) fn compute_semantic_type_stride(
    model: &salivo_semantic::analyzer::SemanticModel,
    ty: &SemanticType,
) -> usize {
    let size = compute_semantic_type_size(model, ty);
    let align = compute_semantic_type_align(model, ty);
    if align <= 1 {
        size
    } else {
        (size + align - 1) & !(align - 1)
    }
}

fn get_or_create_vec_drop_function<'ctx>(
    codegen_ctx: &mut SalivoCodegenContext<'ctx>,
    elem_ty: &SemanticType,
) -> Result<inkwell::values::FunctionValue<'ctx>, BackendError> {
    let fn_name = format!("__salivo_drop_vec_{}", elem_ty.mangle_type_name());
    if let Some(f) = codegen_ctx.module.get_function(&fn_name) {
        return Ok(f);
    }

    let i64_ty = codegen_ctx.context.i64_type();
    let void_ty = codegen_ctx.context.void_type();
    let fn_ty = void_ty.fn_type(&[i64_ty.into(), i64_ty.into(), i64_ty.into()], false);
    let drop_func = codegen_ctx.module.add_function(&fn_name, fn_ty, None);

    let saved_block = codegen_ctx.builder.get_insert_block();

    let entry_bb = codegen_ctx.context.append_basic_block(drop_func, "entry");
    let check_len_bb = codegen_ctx
        .context
        .append_basic_block(drop_func, "check_len");
    let loop_cond_bb = codegen_ctx
        .context
        .append_basic_block(drop_func, "loop_cond");
    let loop_body_bb = codegen_ctx
        .context
        .append_basic_block(drop_func, "loop_body");
    let loop_inc_bb = codegen_ctx
        .context
        .append_basic_block(drop_func, "loop_inc");
    let dealloc_bb = codegen_ctx.context.append_basic_block(drop_func, "dealloc");
    let ret_bb = codegen_ctx.context.append_basic_block(drop_func, "ret");

    let zero_i64 = codegen_ctx.context.i64_type().const_zero();
    let one_i64 = codegen_ctx.context.i64_type().const_int(1, false);

    // 1. entry
    codegen_ctx.builder.position_at_end(entry_bb);
    let addr = drop_func.get_nth_param(0).unwrap().into_int_value();
    let cap = drop_func.get_nth_param(1).unwrap().into_int_value();
    let len = drop_func.get_nth_param(2).unwrap().into_int_value();

    let is_null = codegen_ctx.builder.build_int_compare(
        inkwell::IntPredicate::EQ,
        addr,
        zero_i64,
        "is_null",
    )?;
    codegen_ctx
        .builder
        .build_conditional_branch(is_null, ret_bb, check_len_bb)?;

    // 2. check_len
    codegen_ctx.builder.position_at_end(check_len_bb);
    let is_empty = codegen_ctx.builder.build_int_compare(
        inkwell::IntPredicate::SLE,
        len,
        zero_i64,
        "is_empty",
    )?;
    codegen_ctx
        .builder
        .build_conditional_branch(is_empty, dealloc_bb, loop_cond_bb)?;

    // 3. loop_cond
    codegen_ctx.builder.position_at_end(loop_cond_bb);
    let idx_phi = codegen_ctx
        .builder
        .build_phi(codegen_ctx.context.i64_type(), "elem_idx")?;
    idx_phi.add_incoming(&[(&zero_i64, check_len_bb)]);
    let cur_idx = idx_phi.as_basic_value().into_int_value();
    let has_more = codegen_ctx.builder.build_int_compare(
        inkwell::IntPredicate::SLT,
        cur_idx,
        len,
        "has_more",
    )?;
    codegen_ctx
        .builder
        .build_conditional_branch(has_more, loop_body_bb, dealloc_bb)?;

    // 4. loop_body
    codegen_ctx.builder.position_at_end(loop_body_bb);
    let elem_stride = compute_semantic_type_stride(codegen_ctx.semantic_model, elem_ty) as u64;
    let stride_const = codegen_ctx.context.i64_type().const_int(elem_stride, false);
    let elem_rel_offset =
        codegen_ctx
            .builder
            .build_int_mul(cur_idx, stride_const, "elem_rel_off")?;
    let header_size = codegen_ctx.context.i64_type().const_int(32, false);
    let elem_abs_offset =
        codegen_ctx
            .builder
            .build_int_add(header_size, elem_rel_offset, "elem_abs_off")?;
    let elem_addr = codegen_ctx
        .builder
        .build_int_add(addr, elem_abs_offset, "elem_addr")?;

    if let Some(llvm_elem_ty) = codegen_ctx.type_lowerer.lower_type(elem_ty)? {
        let ptr_type = match llvm_elem_ty {
            inkwell::types::BasicTypeEnum::IntType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::FloatType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::PointerType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::StructType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::ArrayType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::VectorType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
        };
        let elem_ptr = codegen_ctx
            .builder
            .build_int_to_ptr(elem_addr, ptr_type, "elem_ptr")?;
        let elem_loaded = codegen_ctx
            .builder
            .build_load(llvm_elem_ty, elem_ptr, "elem_val")?;
        emit_semantic_drop(codegen_ctx, elem_loaded, Some(elem_ty))?;
    }
    codegen_ctx
        .builder
        .build_unconditional_branch(loop_inc_bb)?;

    // 5. loop_inc
    codegen_ctx.builder.position_at_end(loop_inc_bb);
    let next_idx = codegen_ctx
        .builder
        .build_int_add(cur_idx, one_i64, "next_idx")?;
    idx_phi.add_incoming(&[(&next_idx, loop_inc_bb)]);
    codegen_ctx
        .builder
        .build_unconditional_branch(loop_cond_bb)?;

    // 6. dealloc
    codegen_ctx.builder.position_at_end(dealloc_bb);
    let elem_align = compute_semantic_type_align(codegen_ctx.semantic_model, elem_ty) as u64;
    let data_bytes = codegen_ctx
        .builder
        .build_int_mul(cap, stride_const, "data_bytes")?;
    let total_size =
        codegen_ctx
            .builder
            .build_int_add(header_size, data_bytes, "total_alloc_size")?;
    let align_const = codegen_ctx.context.i64_type().const_int(elem_align, false);

    let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
    codegen_ctx.builder.build_call(
        dealloc_fn,
        &[addr.into(), total_size.into(), align_const.into()],
        "",
    )?;
    codegen_ctx.builder.build_unconditional_branch(ret_bb)?;

    // 7. ret
    codegen_ctx.builder.position_at_end(ret_bb);
    codegen_ctx.builder.build_return(None)?;

    // Restore insertion point
    if let Some(bb) = saved_block {
        codegen_ctx.builder.position_at_end(bb);
    }

    Ok(drop_func)
}

fn get_or_create_hashmap_drop_function<'ctx>(
    codegen_ctx: &mut SalivoCodegenContext<'ctx>,
    key_ty: &SemanticType,
    val_ty: &SemanticType,
) -> Result<inkwell::values::FunctionValue<'ctx>, BackendError> {
    let fn_name = format!(
        "__salivo_drop_hashmap_{}_{}",
        key_ty.mangle_type_name(),
        val_ty.mangle_type_name()
    );
    if let Some(f) = codegen_ctx.module.get_function(&fn_name) {
        return Ok(f);
    }

    let i64_ty = codegen_ctx.context.i64_type();
    let void_ty = codegen_ctx.context.void_type();
    let fn_ty = void_ty.fn_type(&[i64_ty.into(), i64_ty.into(), i64_ty.into()], false);
    let drop_func = codegen_ctx.module.add_function(&fn_name, fn_ty, None);

    let saved_block = codegen_ctx.builder.get_insert_block();

    let entry_bb = codegen_ctx.context.append_basic_block(drop_func, "entry");
    let check_len_bb = codegen_ctx
        .context
        .append_basic_block(drop_func, "check_len");
    let loop_cond_bb = codegen_ctx
        .context
        .append_basic_block(drop_func, "loop_cond");
    let loop_body_bb = codegen_ctx
        .context
        .append_basic_block(drop_func, "loop_body");
    let drop_key_bb = codegen_ctx
        .context
        .append_basic_block(drop_func, "drop_key");
    let drop_val_bb = codegen_ctx
        .context
        .append_basic_block(drop_func, "drop_val");
    let loop_inc_bb = codegen_ctx
        .context
        .append_basic_block(drop_func, "loop_inc");
    let dealloc_bb = codegen_ctx.context.append_basic_block(drop_func, "dealloc");
    let ret_bb = codegen_ctx.context.append_basic_block(drop_func, "ret");

    let zero_i64 = codegen_ctx.context.i64_type().const_zero();
    let one_i64 = codegen_ctx.context.i64_type().const_int(1, false);

    let k_stride = compute_semantic_type_stride(codegen_ctx.semantic_model, key_ty) as u64;
    let v_stride = compute_semantic_type_stride(codegen_ctx.semantic_model, val_ty) as u64;
    let k_align = std::cmp::max(
        8,
        compute_semantic_type_align(codegen_ctx.semantic_model, key_ty) as u64,
    );
    let v_align = std::cmp::max(
        8,
        compute_semantic_type_align(codegen_ctx.semantic_model, val_ty) as u64,
    );
    let bucket_align = std::cmp::max(k_align, v_align);

    let key_offset_val = (16 + k_align - 1) / k_align * k_align;
    let val_offset_val = (key_offset_val + k_stride + v_align - 1) / v_align * v_align;
    let raw_b_stride = val_offset_val + v_stride;
    let b_stride = (raw_b_stride + bucket_align - 1) / bucket_align * bucket_align;
    let b_stride_const = codegen_ctx.context.i64_type().const_int(b_stride, false);

    // 1. entry
    codegen_ctx.builder.position_at_end(entry_bb);
    let addr = drop_func.get_nth_param(0).unwrap().into_int_value();
    let b_count = drop_func.get_nth_param(1).unwrap().into_int_value();
    let len = drop_func.get_nth_param(2).unwrap().into_int_value();

    let is_null = codegen_ctx.builder.build_int_compare(
        inkwell::IntPredicate::EQ,
        addr,
        zero_i64,
        "is_null",
    )?;
    codegen_ctx
        .builder
        .build_conditional_branch(is_null, ret_bb, check_len_bb)?;

    // 2. check_len
    codegen_ctx.builder.position_at_end(check_len_bb);
    let is_empty = codegen_ctx.builder.build_int_compare(
        inkwell::IntPredicate::SLE,
        len,
        zero_i64,
        "is_empty",
    )?;
    codegen_ctx
        .builder
        .build_conditional_branch(is_empty, dealloc_bb, loop_cond_bb)?;

    // 3. loop_cond
    codegen_ctx.builder.position_at_end(loop_cond_bb);
    let idx_phi = codegen_ctx
        .builder
        .build_phi(codegen_ctx.context.i64_type(), "bucket_idx")?;
    idx_phi.add_incoming(&[(&zero_i64, check_len_bb)]);
    let cur_idx = idx_phi.as_basic_value().into_int_value();
    let has_more = codegen_ctx.builder.build_int_compare(
        inkwell::IntPredicate::SLT,
        cur_idx,
        b_count,
        "has_more",
    )?;
    codegen_ctx
        .builder
        .build_conditional_branch(has_more, loop_body_bb, dealloc_bb)?;

    // 4. loop_body
    codegen_ctx.builder.position_at_end(loop_body_bb);
    let bucket_rel_offset =
        codegen_ctx
            .builder
            .build_int_mul(cur_idx, b_stride_const, "b_rel_off")?;
    let bucket_addr = codegen_ctx
        .builder
        .build_int_add(addr, bucket_rel_offset, "b_addr")?;

    let occ_ptr = codegen_ctx.builder.build_int_to_ptr(
        bucket_addr,
        codegen_ctx
            .context
            .i64_type()
            .ptr_type(inkwell::AddressSpace::default()),
        "occ_ptr",
    )?;
    let occ_val = codegen_ctx
        .builder
        .build_load(codegen_ctx.context.i64_type(), occ_ptr, "occ_val")?
        .into_int_value();
    let is_occupied = codegen_ctx.builder.build_int_compare(
        inkwell::IntPredicate::EQ,
        occ_val,
        one_i64,
        "is_occ",
    )?;
    codegen_ctx
        .builder
        .build_conditional_branch(is_occupied, drop_key_bb, loop_inc_bb)?;

    // 5. drop_key
    codegen_ctx.builder.position_at_end(drop_key_bb);
    if key_ty.needs_drop() {
        if let Some(llvm_key_ty) = codegen_ctx.type_lowerer.lower_type(key_ty)? {
            let key_offset = codegen_ctx
                .context
                .i64_type()
                .const_int(key_offset_val, false);
            let key_addr =
                codegen_ctx
                    .builder
                    .build_int_add(bucket_addr, key_offset, "key_addr")?;
            let ptr_type = match llvm_key_ty {
                inkwell::types::BasicTypeEnum::IntType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
                inkwell::types::BasicTypeEnum::FloatType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
                inkwell::types::BasicTypeEnum::PointerType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
                inkwell::types::BasicTypeEnum::StructType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
                inkwell::types::BasicTypeEnum::ArrayType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
                inkwell::types::BasicTypeEnum::VectorType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
            };
            let key_ptr = codegen_ctx
                .builder
                .build_int_to_ptr(key_addr, ptr_type, "key_ptr")?;
            let key_loaded = codegen_ctx
                .builder
                .build_load(llvm_key_ty, key_ptr, "key_val")?;
            emit_semantic_drop(codegen_ctx, key_loaded, Some(key_ty))?;
        }
    }
    codegen_ctx
        .builder
        .build_unconditional_branch(drop_val_bb)?;

    // 6. drop_val
    codegen_ctx.builder.position_at_end(drop_val_bb);
    if val_ty.needs_drop() {
        if let Some(llvm_val_ty) = codegen_ctx.type_lowerer.lower_type(val_ty)? {
            let val_offset = codegen_ctx
                .context
                .i64_type()
                .const_int(val_offset_val, false);
            let val_addr =
                codegen_ctx
                    .builder
                    .build_int_add(bucket_addr, val_offset, "val_addr")?;
            let ptr_type = match llvm_val_ty {
                inkwell::types::BasicTypeEnum::IntType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
                inkwell::types::BasicTypeEnum::FloatType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
                inkwell::types::BasicTypeEnum::PointerType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
                inkwell::types::BasicTypeEnum::StructType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
                inkwell::types::BasicTypeEnum::ArrayType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
                inkwell::types::BasicTypeEnum::VectorType(t) => {
                    t.ptr_type(inkwell::AddressSpace::default())
                }
            };
            let val_ptr = codegen_ctx
                .builder
                .build_int_to_ptr(val_addr, ptr_type, "val_ptr")?;
            let val_loaded = codegen_ctx
                .builder
                .build_load(llvm_val_ty, val_ptr, "val_val")?;
            emit_semantic_drop(codegen_ctx, val_loaded, Some(val_ty))?;
        }
    }
    codegen_ctx
        .builder
        .build_unconditional_branch(loop_inc_bb)?;

    // 7. loop_inc
    codegen_ctx.builder.position_at_end(loop_inc_bb);
    let next_idx = codegen_ctx
        .builder
        .build_int_add(cur_idx, one_i64, "next_b_idx")?;
    idx_phi.add_incoming(&[(&next_idx, loop_inc_bb)]);
    codegen_ctx
        .builder
        .build_unconditional_branch(loop_cond_bb)?;

    // 8. dealloc
    codegen_ctx.builder.position_at_end(dealloc_bb);
    let total_size =
        codegen_ctx
            .builder
            .build_int_mul(b_count, b_stride_const, "total_alloc_size")?;
    let align_const = codegen_ctx
        .context
        .i64_type()
        .const_int(bucket_align, false);

    let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
    codegen_ctx.builder.build_call(
        dealloc_fn,
        &[addr.into(), total_size.into(), align_const.into()],
        "",
    )?;
    codegen_ctx.builder.build_unconditional_branch(ret_bb)?;

    // 9. ret
    codegen_ctx.builder.position_at_end(ret_bb);
    codegen_ctx.builder.build_return(None)?;

    // Restore insertion point
    if let Some(bb) = saved_block {
        codegen_ctx.builder.position_at_end(bb);
    }

    Ok(drop_func)
}

fn emit_semantic_drop<'ctx>(
    codegen_ctx: &mut SalivoCodegenContext<'ctx>,
    val: BasicValueEnum<'ctx>,
    sem_ty: Option<&SemanticType>,
) -> Result<(), BackendError> {
    if let Some(ty) = sem_ty {
        if !ty.needs_drop() {
            return Ok(());
        }
    }

    match sem_ty {
        Some(SemanticType::GenericInstance {
            base_name,
            type_args,
        }) if base_name == "Vec"
            || base_name == "std_collections.Vec"
            || base_name.ends_with(".Vec") =>
        {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                let elem_ty = type_args.first().cloned().unwrap_or(SemanticType::Int);
                // Alphabetical LLVM struct layout for Vec<T>: { 0: buffer_address, 1: capacity, 2: length }
                let addr_val = if s.get_type().count_fields() >= 1 {
                    codegen_ctx
                        .builder
                        .build_extract_value(s, 0, "vec_buf_addr")?
                } else {
                    codegen_ctx.context.i64_type().const_zero().into()
                };
                let addr = to_i64(codegen_ctx, addr_val)?;

                let cap_val = if s.get_type().count_fields() >= 2 {
                    codegen_ctx.builder.build_extract_value(s, 1, "vec_cap")?
                } else {
                    codegen_ctx.context.i64_type().const_zero().into()
                };
                let cap = to_i64(codegen_ctx, cap_val)?;

                let len_val = if s.get_type().count_fields() >= 3 {
                    codegen_ctx.builder.build_extract_value(s, 2, "vec_len")?
                } else {
                    codegen_ctx.context.i64_type().const_zero().into()
                };
                let len = to_i64(codegen_ctx, len_val)?;

                if elem_ty.needs_drop() {
                    let drop_fn = get_or_create_vec_drop_function(codegen_ctx, &elem_ty)?;
                    codegen_ctx.builder.build_call(
                        drop_fn,
                        &[addr.into(), cap.into(), len.into()],
                        "",
                    )?;
                } else {
                    let elem_stride =
                        compute_semantic_type_stride(codegen_ctx.semantic_model, &elem_ty) as u64;
                    let elem_align =
                        compute_semantic_type_align(codegen_ctx.semantic_model, &elem_ty) as u64;
                    let stride_const = codegen_ctx.context.i64_type().const_int(elem_stride, false);
                    let data_bytes =
                        codegen_ctx
                            .builder
                            .build_int_mul(cap, stride_const, "data_bytes")?;
                    let header_size = codegen_ctx.context.i64_type().const_int(32, false);
                    let total_size = codegen_ctx.builder.build_int_add(
                        header_size,
                        data_bytes,
                        "total_alloc_size",
                    )?;
                    let align_const = codegen_ctx.context.i64_type().const_int(elem_align, false);

                    let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
                    codegen_ctx.builder.build_call(
                        dealloc_fn,
                        &[addr.into(), total_size.into(), align_const.into()],
                        "",
                    )?;
                }
            }
        }
        Some(SemanticType::GenericInstance {
            base_name,
            type_args,
        }) if base_name == "Deque"
            || base_name == "VecDeque"
            || base_name.ends_with(".Deque")
            || base_name.ends_with(".VecDeque") =>
        {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                let elem_ty = type_args.first().cloned().unwrap_or(SemanticType::Int);
                let addr_val = if s.get_type().count_fields() >= 1 {
                    codegen_ctx
                        .builder
                        .build_extract_value(s, 0, "deq_buf_addr")?
                } else {
                    codegen_ctx.context.i64_type().const_zero().into()
                };
                let addr = to_i64(codegen_ctx, addr_val)?;

                let cap_val = if s.get_type().count_fields() >= 2 {
                    codegen_ctx.builder.build_extract_value(s, 1, "deq_cap")?
                } else {
                    codegen_ctx.context.i64_type().const_zero().into()
                };
                let cap = to_i64(codegen_ctx, cap_val)?;

                let elem_stride =
                    compute_semantic_type_stride(codegen_ctx.semantic_model, &elem_ty) as u64;
                let elem_align =
                    compute_semantic_type_align(codegen_ctx.semantic_model, &elem_ty) as u64;
                let stride_const = codegen_ctx.context.i64_type().const_int(elem_stride, false);
                let data_bytes =
                    codegen_ctx
                        .builder
                        .build_int_mul(cap, stride_const, "data_bytes")?;
                let header_size = codegen_ctx.context.i64_type().const_int(32, false);
                let total_size = codegen_ctx.builder.build_int_add(
                    header_size,
                    data_bytes,
                    "total_alloc_size",
                )?;
                let align_const = codegen_ctx.context.i64_type().const_int(elem_align, false);

                let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
                codegen_ctx.builder.build_call(
                    dealloc_fn,
                    &[addr.into(), total_size.into(), align_const.into()],
                    "",
                )?;
            }
        }
        Some(SemanticType::GenericInstance {
            base_name,
            type_args,
        }) if base_name == "HashMap"
            || base_name.ends_with(".HashMap")
            || base_name.starts_with("HashMap_")
            || base_name.contains(".HashMap_") =>
        {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                let key_ty = type_args.get(0).cloned().unwrap_or(SemanticType::Int);
                let val_ty = type_args.get(1).cloned().unwrap_or(SemanticType::Int);

                let b_addr_val = if s.get_type().count_fields() >= 1 {
                    codegen_ctx
                        .builder
                        .build_extract_value(s, 0, "map_b_addr")?
                } else {
                    codegen_ctx.context.i64_type().const_zero().into()
                };
                let b_addr = to_i64(codegen_ctx, b_addr_val)?;

                let b_count_val = if s.get_type().count_fields() >= 2 {
                    codegen_ctx
                        .builder
                        .build_extract_value(s, 1, "map_b_count")?
                } else {
                    codegen_ctx.context.i64_type().const_zero().into()
                };
                let b_count = to_i64(codegen_ctx, b_count_val)?;

                let len_val = if s.get_type().count_fields() >= 3 {
                    codegen_ctx.builder.build_extract_value(s, 2, "map_len")?
                } else {
                    codegen_ctx.context.i64_type().const_zero().into()
                };
                let len = to_i64(codegen_ctx, len_val)?;

                if key_ty.needs_drop() || val_ty.needs_drop() {
                    let drop_fn =
                        get_or_create_hashmap_drop_function(codegen_ctx, &key_ty, &val_ty)?;
                    codegen_ctx.builder.build_call(
                        drop_fn,
                        &[b_addr.into(), b_count.into(), len.into()],
                        "",
                    )?;
                } else {
                    let k_stride =
                        compute_semantic_type_stride(codegen_ctx.semantic_model, &key_ty) as u64;
                    let v_stride =
                        compute_semantic_type_stride(codegen_ctx.semantic_model, &val_ty) as u64;
                    let k_align = std::cmp::max(
                        8,
                        compute_semantic_type_align(codegen_ctx.semantic_model, &key_ty) as u64,
                    );
                    let v_align = std::cmp::max(
                        8,
                        compute_semantic_type_align(codegen_ctx.semantic_model, &val_ty) as u64,
                    );
                    let bucket_align = std::cmp::max(k_align, v_align);

                    let key_offset_val = (16 + k_align - 1) / k_align * k_align;
                    let val_offset_val =
                        (key_offset_val + k_stride + v_align - 1) / v_align * v_align;
                    let raw_b_stride = val_offset_val + v_stride;
                    let b_stride = (raw_b_stride + bucket_align - 1) / bucket_align * bucket_align;
                    let b_stride_const = codegen_ctx.context.i64_type().const_int(b_stride, false);
                    let total_size = codegen_ctx.builder.build_int_mul(
                        b_count,
                        b_stride_const,
                        "map_total_size",
                    )?;
                    let align_const = codegen_ctx
                        .context
                        .i64_type()
                        .const_int(bucket_align, false);

                    let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
                    codegen_ctx.builder.build_call(
                        dealloc_fn,
                        &[b_addr.into(), total_size.into(), align_const.into()],
                        "",
                    )?;
                }
            }
        }
        Some(SemanticType::GenericInstance { base_name, .. })
            if base_name.ends_with("VecIterator")
                || base_name.ends_with("DequeIterator")
                || base_name.ends_with("MapIterator") =>
        {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                let cursor_idx = if base_name.ends_with("VecIterator") {
                    1
                } else {
                    2
                };
                if s.get_type().count_fields() > cursor_idx {
                    let cur_val =
                        codegen_ctx
                            .builder
                            .build_extract_value(s, cursor_idx, "iter_cursor")?;
                    let cur_i64 = to_i64(codegen_ctx, cur_val)?;
                    let zero_i64 = codegen_ctx.context.i64_type().const_zero();
                    let is_non_null = codegen_ctx.builder.build_int_compare(
                        inkwell::IntPredicate::NE,
                        cur_i64,
                        zero_i64,
                        "cur_non_null",
                    )?;
                    let current_bb = codegen_ctx.builder.get_insert_block().unwrap();
                    let current_fn = current_bb.get_parent().unwrap();
                    let free_bb = codegen_ctx
                        .context
                        .append_basic_block(current_fn, "free_cur");
                    let cont_bb = codegen_ctx
                        .context
                        .append_basic_block(current_fn, "cont_iter_drop");
                    codegen_ctx
                        .builder
                        .build_conditional_branch(is_non_null, free_bb, cont_bb)?;

                    codegen_ctx.builder.position_at_end(free_bb);
                    let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
                    let eight_i64 = codegen_ctx.context.i64_type().const_int(8, false);
                    codegen_ctx.builder.build_call(
                        dealloc_fn,
                        &[cur_i64.into(), eight_i64.into(), eight_i64.into()],
                        "",
                    )?;
                    codegen_ctx.builder.build_unconditional_branch(cont_bb)?;

                    codegen_ctx.builder.position_at_end(cont_bb);
                }
            }
        }
        Some(SemanticType::Struct(name))
            if name.ends_with("VecIterator")
                || name.ends_with("DequeIterator")
                || name.ends_with("MapIterator") =>
        {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                let cursor_idx = if name.ends_with("VecIterator") { 1 } else { 2 };
                if s.get_type().count_fields() > cursor_idx {
                    let cur_val =
                        codegen_ctx
                            .builder
                            .build_extract_value(s, cursor_idx, "iter_cursor")?;
                    let cur_i64 = to_i64(codegen_ctx, cur_val)?;
                    let zero_i64 = codegen_ctx.context.i64_type().const_zero();
                    let is_non_null = codegen_ctx.builder.build_int_compare(
                        inkwell::IntPredicate::NE,
                        cur_i64,
                        zero_i64,
                        "cur_non_null",
                    )?;
                    let current_bb = codegen_ctx.builder.get_insert_block().unwrap();
                    let current_fn = current_bb.get_parent().unwrap();
                    let free_bb = codegen_ctx
                        .context
                        .append_basic_block(current_fn, "free_cur");
                    let cont_bb = codegen_ctx
                        .context
                        .append_basic_block(current_fn, "cont_iter_drop");
                    codegen_ctx
                        .builder
                        .build_conditional_branch(is_non_null, free_bb, cont_bb)?;

                    codegen_ctx.builder.position_at_end(free_bb);
                    let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
                    let eight_i64 = codegen_ctx.context.i64_type().const_int(8, false);
                    codegen_ctx.builder.build_call(
                        dealloc_fn,
                        &[cur_i64.into(), eight_i64.into(), eight_i64.into()],
                        "",
                    )?;
                    codegen_ctx.builder.build_unconditional_branch(cont_bb)?;

                    codegen_ctx.builder.position_at_end(cont_bb);
                }
            }
        }
        Some(SemanticType::GenericInstance {
            base_name,
            type_args,
        }) if base_name == "Box" || base_name == "std_mem.Box" || base_name.ends_with(".Box") => {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                let inner_ty = type_args.first();
                if let Some(it) = inner_ty {
                    if it.needs_drop() && s.get_type().count_fields() >= 2 {
                        let inner_val = codegen_ctx.builder.build_extract_value(s, 1, "box_val")?;
                        emit_semantic_drop(codegen_ctx, inner_val, Some(it))?;
                    }
                }
                if s.get_type().count_fields() >= 1 {
                    let addr_val = codegen_ctx.builder.build_extract_value(s, 0, "box_addr")?;
                    let addr = to_i64(codegen_ctx, addr_val)?;
                    let alloc_size = inner_ty
                        .map(|t| compute_semantic_type_stride(codegen_ctx.semantic_model, t) as u64)
                        .unwrap_or(8);
                    let alloc_align = inner_ty
                        .map(|t| compute_semantic_type_align(codegen_ctx.semantic_model, t) as u64)
                        .unwrap_or(8);
                    let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
                    codegen_ctx.builder.build_call(
                        dealloc_fn,
                        &[
                            addr.into(),
                            codegen_ctx
                                .context
                                .i64_type()
                                .const_int(alloc_size, false)
                                .into(),
                            codegen_ctx
                                .context
                                .i64_type()
                                .const_int(alloc_align, false)
                                .into(),
                        ],
                        "",
                    )?;
                }
            }
        }
        Some(SemanticType::GenericInstance { base_name, .. })
            if base_name == "Arc" || base_name == "std_mem.Arc" || base_name.ends_with(".Arc") =>
        {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                if s.get_type().count_fields() >= 1 {
                    let ptr_val = codegen_ctx.builder.build_extract_value(s, 0, "arc_ptr")?;
                    let ptr = to_i8_ptr(codegen_ctx, ptr_val)?;
                    let release_fn = get_or_declare_salivo_arc_release(codegen_ctx);
                    codegen_ctx
                        .builder
                        .build_call(release_fn, &[ptr.into()], "")?;
                }
            }
        }
        Some(SemanticType::Struct(name))
            if name == "String" || name == "std_strings.String" || name.ends_with(".String") =>
        {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                if s.get_type().count_fields() >= 3 {
                    let ptr_val = codegen_ctx.builder.build_extract_value(s, 0, "str_ptr")?;
                    let ptr = to_i64(codegen_ctx, ptr_val)?;
                    let cap_val = codegen_ctx.builder.build_extract_value(s, 2, "str_cap")?;
                    let cap = to_i64(codegen_ctx, cap_val)?;

                    let zero_i64 = codegen_ctx.context.i64_type().const_zero();
                    let has_cap = codegen_ctx.builder.build_int_compare(
                        inkwell::IntPredicate::SGT,
                        cap,
                        zero_i64,
                        "has_cap",
                    )?;
                    let has_ptr = codegen_ctx.builder.build_int_compare(
                        inkwell::IntPredicate::NE,
                        ptr,
                        zero_i64,
                        "has_ptr",
                    )?;
                    let should_free =
                        codegen_ctx
                            .builder
                            .build_and(has_cap, has_ptr, "should_free_str")?;

                    let current_bb = codegen_ctx.builder.get_insert_block().unwrap();
                    let current_fn = current_bb.get_parent().unwrap();
                    let free_bb = codegen_ctx
                        .context
                        .append_basic_block(current_fn, "free_str_buf");
                    let cont_bb = codegen_ctx
                        .context
                        .append_basic_block(current_fn, "cont_str_drop");

                    codegen_ctx
                        .builder
                        .build_conditional_branch(should_free, free_bb, cont_bb)?;

                    codegen_ctx.builder.position_at_end(free_bb);
                    let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
                    let align_one = codegen_ctx.context.i64_type().const_int(1, false);
                    codegen_ctx.builder.build_call(
                        dealloc_fn,
                        &[ptr.into(), cap.into(), align_one.into()],
                        "",
                    )?;
                    codegen_ctx.builder.build_unconditional_branch(cont_bb)?;

                    codegen_ctx.builder.position_at_end(cont_bb);
                    codegen_ctx
                        .block_cache
                        .update_current_block(current_bb, cont_bb);
                }
            }
        }
        Some(SemanticType::String) => {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                if s.get_type().count_fields() >= 3 {
                    let ptr_val = codegen_ctx.builder.build_extract_value(s, 0, "str_ptr")?;
                    let ptr = to_i64(codegen_ctx, ptr_val)?;
                    let cap_val = codegen_ctx.builder.build_extract_value(s, 2, "str_cap")?;
                    let cap = to_i64(codegen_ctx, cap_val)?;

                    let zero_i64 = codegen_ctx.context.i64_type().const_zero();
                    let has_cap = codegen_ctx.builder.build_int_compare(
                        inkwell::IntPredicate::SGT,
                        cap,
                        zero_i64,
                        "has_cap",
                    )?;
                    let has_ptr = codegen_ctx.builder.build_int_compare(
                        inkwell::IntPredicate::NE,
                        ptr,
                        zero_i64,
                        "has_ptr",
                    )?;
                    let should_free =
                        codegen_ctx
                            .builder
                            .build_and(has_cap, has_ptr, "should_free_str")?;

                    let current_bb = codegen_ctx.builder.get_insert_block().unwrap();
                    let current_fn = current_bb.get_parent().unwrap();
                    let free_bb = codegen_ctx
                        .context
                        .append_basic_block(current_fn, "free_str_buf");
                    let cont_bb = codegen_ctx
                        .context
                        .append_basic_block(current_fn, "cont_str_drop");

                    codegen_ctx
                        .builder
                        .build_conditional_branch(should_free, free_bb, cont_bb)?;

                    codegen_ctx.builder.position_at_end(free_bb);
                    let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
                    let align_one = codegen_ctx.context.i64_type().const_int(1, false);
                    codegen_ctx.builder.build_call(
                        dealloc_fn,
                        &[ptr.into(), cap.into(), align_one.into()],
                        "",
                    )?;
                    codegen_ctx.builder.build_unconditional_branch(cont_bb)?;

                    codegen_ctx.builder.position_at_end(cont_bb);
                    codegen_ctx
                        .block_cache
                        .update_current_block(current_bb, cont_bb);
                }
            }
        }
        Some(SemanticType::Struct(name)) => {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                if let Some(salivo_semantic::symbol_table::Symbol::Struct { fields, .. }) =
                    lookup_struct_symbol(codegen_ctx.semantic_model, name)
                {
                    let ordered_fields: Vec<_> = fields.iter().collect();
                    for (idx, (fname, fty)) in ordered_fields.iter().enumerate() {
                        if fty.needs_drop() {
                            let fval = codegen_ctx.builder.build_extract_value(
                                s,
                                idx as u32,
                                &format!("fld_{}", fname),
                            )?;
                            emit_semantic_drop(codegen_ctx, fval, Some(fty))?;
                        }
                    }
                } else {
                    for i in 0..s.get_type().count_fields() {
                        let field_ty = s.get_type().get_field_type_at_index(i).unwrap();
                        if field_ty.is_struct_type() {
                            let fval = codegen_ctx.builder.build_extract_value(
                                s,
                                i,
                                &format!("fld_drop_{}", i),
                            )?;
                            emit_semantic_drop(codegen_ctx, fval, None)?;
                        }
                    }
                }
            }
        }
        Some(SemanticType::GenericInstance {
            base_name,
            type_args,
        }) => {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                if let Some(salivo_semantic::symbol_table::Symbol::Struct {
                    type_parameters,
                    fields,
                    ..
                }) = lookup_struct_symbol(codegen_ctx.semantic_model, base_name)
                {
                    let mut env = std::collections::HashMap::new();
                    for (i, tp) in type_parameters.iter().enumerate() {
                        if i < type_args.len() {
                            env.insert(tp.name.clone(), type_args[i].clone());
                        }
                    }
                    let ordered_fields: Vec<_> = fields.iter().collect();
                    for (idx, (fname, fty)) in ordered_fields.iter().enumerate() {
                        let subbed = fty.substitute(&env);
                        if subbed.needs_drop() {
                            let fval = codegen_ctx.builder.build_extract_value(
                                s,
                                idx as u32,
                                &format!("fld_{}", fname),
                            )?;
                            emit_semantic_drop(codegen_ctx, fval, Some(&subbed))?;
                        }
                    }
                } else {
                    for i in 0..s.get_type().count_fields() {
                        let field_ty = s.get_type().get_field_type_at_index(i).unwrap();
                        if field_ty.is_struct_type() {
                            let fval = codegen_ctx.builder.build_extract_value(
                                s,
                                i,
                                &format!("fld_drop_{}", i),
                            )?;
                            emit_semantic_drop(codegen_ctx, fval, None)?;
                        }
                    }
                }
            }
        }
        Some(SemanticType::Tuple(elem_tys)) => {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                for (idx, elem_ty) in elem_tys.iter().enumerate() {
                    if elem_ty.needs_drop() {
                        let eval = codegen_ctx
                            .builder
                            .build_extract_value(s, idx as u32, "tup_elem")?;
                        emit_semantic_drop(codegen_ctx, eval, Some(elem_ty))?;
                    }
                }
            }
        }
        _ => {
            if val.is_struct_value() {
                let s = val.into_struct_value();
                let struct_ty = s.get_type();
                let struct_name = struct_ty
                    .get_name()
                    .and_then(|n| n.to_str().ok())
                    .unwrap_or("");
                if struct_name.contains("Vec_") || struct_name.contains("Vec") {
                    if struct_ty.count_fields() >= 1 {
                        let addr_idx = 0;
                        let addr_val =
                            codegen_ctx
                                .builder
                                .build_extract_value(s, addr_idx, "vec_buf_addr")?;
                        let addr = to_i64(codegen_ctx, addr_val)?;
                        let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
                        codegen_ctx.builder.build_call(
                            dealloc_fn,
                            &[
                                addr.into(),
                                codegen_ctx.context.i64_type().const_int(0, false).into(),
                                codegen_ctx.context.i64_type().const_int(8, false).into(),
                            ],
                            "",
                        )?;
                    }
                } else if struct_name.contains("Box_") || struct_name.contains("Box") {
                    if struct_ty.count_fields() >= 2 {
                        let inner_val = codegen_ctx.builder.build_extract_value(s, 1, "box_val")?;
                        emit_semantic_drop(codegen_ctx, inner_val, None)?;
                    }
                    if struct_ty.count_fields() >= 1 {
                        let addr_val = codegen_ctx.builder.build_extract_value(s, 0, "box_addr")?;
                        let addr = to_i64(codegen_ctx, addr_val)?;
                        let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
                        codegen_ctx.builder.build_call(
                            dealloc_fn,
                            &[
                                addr.into(),
                                codegen_ctx.context.i64_type().const_int(0, false).into(),
                                codegen_ctx.context.i64_type().const_int(8, false).into(),
                            ],
                            "",
                        )?;
                    }
                } else if struct_name.contains("Arc_") || struct_name.contains("Arc") {
                    if struct_ty.count_fields() >= 1 {
                        let ptr_val = codegen_ctx.builder.build_extract_value(s, 0, "arc_ptr")?;
                        let ptr = to_i8_ptr(codegen_ctx, ptr_val)?;
                        let release_fn = get_or_declare_salivo_arc_release(codegen_ctx);
                        codegen_ctx
                            .builder
                            .build_call(release_fn, &[ptr.into()], "")?;
                    }
                } else if struct_name.contains("HashMap_") || struct_name.contains("HashMap") {
                    if struct_ty.count_fields() >= 2 {
                        let addr_val =
                            codegen_ctx
                                .builder
                                .build_extract_value(s, 0, "map_b_addr")?;
                        let addr = to_i64(codegen_ctx, addr_val)?;
                        let count_val =
                            codegen_ctx
                                .builder
                                .build_extract_value(s, 1, "map_b_count")?;
                        let count = to_i64(codegen_ctx, count_val)?;
                        let default_stride = codegen_ctx.context.i64_type().const_int(32, false);
                        let total_size = codegen_ctx.builder.build_int_mul(
                            count,
                            default_stride,
                            "map_tot_size",
                        )?;
                        let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
                        codegen_ctx.builder.build_call(
                            dealloc_fn,
                            &[
                                addr.into(),
                                total_size.into(),
                                codegen_ctx.context.i64_type().const_int(8, false).into(),
                            ],
                            "",
                        )?;
                    }
                } else {
                    for i in 0..struct_ty.count_fields() {
                        let field_ty = struct_ty.get_field_type_at_index(i).unwrap();
                        if field_ty.is_struct_type() {
                            let fval = codegen_ctx.builder.build_extract_value(
                                s,
                                i,
                                &format!("fld_drop_{}", i),
                            )?;
                            emit_semantic_drop(codegen_ctx, fval, None)?;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn map_runtime_name(name: &str) -> &str {
    if let Some(symbol) = salivo_common::aio_abi::symbol_for(name) {
        return symbol;
    }
    match name {
        "rtarcinit" => "salivo_arc_init_i",
        "rtarcretain" => "salivo_arc_retain_i",
        "rtarcrelease" => "salivo_arc_release_i",
        "rtarccount" => "salivo_arc_count_i",
        "rtcfilemetadatapermissions" => "salivo_c_file_metadata_permissions",
        "rtatomicintcompareexchange" => "salivo_atomic_int_compare_exchange",
        "rttasksetlastpollresult" => "salivo_task_set_last_poll_result",
        "rttaskgetlastpollresult" => "salivo_task_get_last_poll_result",
        "rtcfilemetadataisdir" => "salivo_c_file_metadata_is_dir",
        "rtruntimeprocesstimers" => "salivo_runtime_process_timers",
        "rtcdirchangedirectory" => "salivo_c_dir_change_directory",
        "rttaskreadyqueueempty" => "salivo_task_ready_queue_empty",
        "rtrwlockiswritelocked" => "salivo_rwlock_is_write_locked",
        "rtsqlitelastinsertid" => "salivo_sqlite_last_insert_id",
        "rtcfilemetadatactime" => "salivo_c_file_metadata_ctime",
        "rtcryptoaes256encrypt" => "salivo_crypto_aes256_encrypt",
        "rtcallfn1" => "salivo_call_fn1",
        "rtdeflate" => "salivo_deflate",
        "rtdeflatebound" => "salivo_deflate_bound",
        "rtinflate" => "salivo_inflate",
        "rtcrc32" => "salivo_crc32",
        "rtadler32" => "salivo_adler32",
        "rtbufstr" => "salivo_buf_str",
        "rtenvlist" => "salivo_env_list_str",
        "rtenvset" => "salivo_env_set",
        "rtenvunset" => "salivo_env_unset",
        "rttempdir" => "salivo_temp_dir_str",
        "rttempfile" => "salivo_temp_file_str",
        "rtfsrename" => "salivo_fs_rename",
        "rtfschmod" => "salivo_fs_chmod",
        "rtfssymlink" => "salivo_fs_symlink",
        "rtfsreadlink" => "salivo_fs_readlink_str",
        "rtfsissymlink" => "salivo_fs_is_symlink",
        "rtwatchopen" => "salivo_watch_open",
        "rtwatchnext" => "salivo_watch_next_str",
        "rtwatchclose" => "salivo_watch_close",
        "rtmmapopen" => "salivo_mmap_open",
        "rtmmapaddr" => "salivo_mmap_addr",
        "rtmmaplen" => "salivo_mmap_len",
        "rtmmapclose" => "salivo_mmap_close",
        "rtnetlastrecv" => "salivo_net_last_recv",
        "rttempmkdir" => "salivo_temp_mkdir_str",
        "rtchildopen" => "salivo_child_open",
        "rtchildwrite" => "salivo_child_write",
        "rtchildcloseinput" => "salivo_child_close_input",
        "rtchildread" => "salivo_child_read_str",
        "rtchildeof" => "salivo_child_eof",
        "rtchildwait" => "salivo_child_wait",
        "rtchildkill" => "salivo_child_kill",
        "rtchildfree" => "salivo_child_free",
        "rtrsakeypem" => "salivo_rsa_key_pem_str",
        "rtrsakeyjwk" => "salivo_rsa_key_jwk_str",
        "rtrs256verify" => "salivo_rs256_verify",
        "rtrs256sign" => "salivo_rs256_sign_str",
        "rtcallfn2" => "salivo_call_fn2",
        "rtcryptoaes256decrypt" => "salivo_crypto_aes256_decrypt",
        "rtcfilemetadatamtime" => "salivo_c_file_metadata_mtime",
        "rttaskreadyqueuesize" => "salivo_task_ready_queue_size",
        "rtcondvarwaitercount" => "salivo_condvar_waiter_count",
        "rtguisetwindowtitle" => "salivo_gui_set_window_title",
        "rtcfilemetadatatype" => "salivo_c_file_metadata_type",
        "rtatomicintfetchsub" => "salivo_atomic_int_fetch_sub",
        "rtsqliterowsaffected" => "salivo_sqlite_rows_affected",
        "rtcfilemetadatasize" => "salivo_c_file_metadata_size",
        "rtatomicintfetchadd" => "salivo_atomic_int_fetch_add",
        "rtcryptosha256state" => "salivo_crypto_sha256_state",
        "rtrwlockreadercount" => "salivo_rwlock_reader_count",
        "rtsqlitecolumncount" => "salivo_sqlite_column_count",
        "rtrwlockunlockwrite" => "salivo_rwlock_unlock_write",
        "rtcryptorandombytes" => "salivo_crypto_random_bytes",
        "rttaskenqueueready" => "salivo_task_enqueue_ready",
        "rtguiregisterclass" => "salivo_gui_register_class",
        "rtcondvarnotifyall" => "salivo_condvar_notify_all",
        "rttaskdequeueready" => "salivo_task_dequeue_ready",
        "rtsqlitecolumntext" => "salivo_sqlite_column_text",
        "rtrwlockunlockread" => "salivo_rwlock_unlock_read",
        "rtnetreverselookup" => "salivo_net_reverse_lookup",
        "rtstringcopytoptr" => "salivo_string_copy_to_ptr",
        "rtatomicboolcreate" => "salivo_atomic_bool_create",
        "rtguiiswindowopen" => "salivo_gui_is_window_open",
        "rtcondvarnotifyone" => "salivo_condvar_notify_one",
        "rtcfilereadstring" => "salivo_c_file_read_string",
        "rtsqlitecolumnname" => "salivo_sqlite_column_name",
        "rtstrstartswithraw" => "salivo_str_startswith_raw",
        "rttokeniscancelled" => "salivo_token_is_cancelled",
        "rtatomicboolstore" => "salivo_atomic_bool_store",
        "rtguicreatewindow" => "salivo_gui_create_window",
        "rtsqlitecolumnint" => "salivo_sqlite_column_int",
        "rtatomicintcreate" => "salivo_atomic_int_create",
        "rtcryptosha256str" => "salivo_crypto_sha256_str",
        "rtcpstr" => "salivo_codepoint_str",
        "rtarcdowngrade" => "salivo_arc_downgrade_i",
        "rtarcupgrade" => "salivo_arc_upgrade_i",
        "rtarcweakrelease" => "salivo_arc_weak_release_i",
        "rtarcweakcount" => "salivo_arc_weak_count_i",
        "rtmutexdestroy" => "salivo_mutex_destroy",
        "rtatomicdestroy" => "salivo_atomic_destroy",
        "rtcondvardestroy" => "salivo_condvar_destroy",
        "rtrwlockdestroy" => "salivo_rwlock_destroy",
        "rtnetgetpeeripv4" => "salivo_net_get_peer_ipv4",
        "rtcryptohmacsha256str" => "salivo_crypto_hmac_sha256_str",
        "rtcryptoctequal" => "salivo_crypto_ct_equal",
        "rtnetgetpeerport" => "salivo_net_get_peer_port",
        "rttaskiscancelled" => "salivo_task_is_cancelled",
        "rtchannelisclosed" => "salivo_channel_is_closed",
        "rtcryptosha256buf" => "salivo_crypto_sha256_buf",
        "rtcdirliststring" => "salivo_c_dir_list_string",
        "rtguisetclipboard" => "salivo_gui_set_clipboard",
        "rtsqlitequeryjson" => "salivo_sqlite_query_json",
        "rtguigetclipboard" => "salivo_gui_get_clipboard",
        "rtcfilewritebyte" => "salivo_c_file_write_byte",
        "rtgetvalidheader" => "salivo_get_valid_header",
        "rtatomicintstore" => "salivo_atomic_int_store",
        "rtatomicboolswap" => "salivo_atomic_bool_swap",
        "rtstrendswithraw" => "salivo_str_endswith_raw",
        "rtchanneltryrecv" => "salivo_channel_try_recv",
        "rtstrcontainsraw" => "salivo_str_contains_raw",
        "rtcfilereadbyte" => "salivo_c_file_read_byte",
        "rtstrsliceborrow" => "salivo_str_slice_borrow",
        "rtguiclosewindow" => "salivo_gui_close_window",
        "rtcfilewritebuf" => "salivo_c_file_write_buf",
        "rtrwlocktrywrite" => "salivo_rwlock_try_write",
        "rtatomicboolload" => "salivo_atomic_bool_load",
        "rtsha256transform" => "salivo_sha256_transform",
        "rtsqlitefinalize" => "salivo_sqlite_finalize",
        "rtnetgetpeerip" => "salivo_net_get_peer_ip",
        "rttaskgetresult" => "salivo_task_get_result",
        "rttaskpoolcount" => "salivo_task_pool_count",
        "rtcurrenttaskid" => "salivo_current_task_id",
        "rtunicodetolower" => "salivo_unicode_tolower",
        "rtatomicintswap" => "salivo_atomic_int_swap",
        "rtguimessagebox" => "salivo_gui_message_box",
        "rtguishowwindow" => "salivo_gui_show_window",
        "rttasksetresult" => "salivo_task_set_result",
        "rtguiensureinit" => "salivo_gui_ensure_init",
        "rtatomicintload" => "salivo_atomic_int_load",
        "rtguipollevents" => "salivo_gui_poll_events",
        "rttaskqueuetail" => "salivo_task_queue_tail",
        "rtrwlocktryread" => "salivo_rwlock_try_read",
        "rttaskqueuehead" => "salivo_task_queue_head",
        "rttimerisactive" => "salivo_timer_is_active",
        "rtmutexislocked" => "salivo_mutex_is_locked",
        "rtunicodetoupper" => "salivo_unicode_toupper",
        "rtcfiletruncate" => "salivo_c_file_truncate",
        "rtsqliterollback" => "salivo_sqlite_rollback",
        "rttasknotifyall" => "salivo_task_notify_all",
        "rttaskstatepool" => "salivo_task_state_pool",
        "rttaskgetstate" => "salivo_task_get_state",
        "rtchannelcreate" => "salivo_channel_create",
        "rtconcatstrlen" => "salivo_concat_str_len",
        "rtscopewaitall" => "salivo_scope_wait_all",
        "rtchannelunlock" => "salivo_channel_unlock",
        "rtscopejoinall" => "salivo_scope_join_all",
        "rtmemwritebyte" => "salivo_mem_write_byte",
        "rtmemtrim" => "salivo_c_heap_trim",
        "rtmemlean" => "salivo_c_heap_lean",
        "rtguipollinput" => "salivo_gui_poll_input",
        "rtcfileisopen" => "salivo_c_file_is_open",
        "rttaskspawnval" => "salivo_task_spawn_val",
        "rttaskisfailed" => "salivo_task_is_failed",
        "rtutf8encodecp" => "salivo_utf8_encode_cp",
        "rttasksetstate" => "salivo_task_set_state",
        "rtscopewaitany" => "salivo_scope_wait_any",
        "rtsqliteexecute" => "salivo_sqlite_execute",
        "rtsqliteprepare" => "salivo_sqlite_prepare",
        "rtmutextrylock" => "salivo_mutex_try_lock",
        "rtcondvarcreate" => "salivo_condvar_create",
        "rtrtinitmutex" => "salivo_rt_init_mutex",
        "rtmemwritei64" => "salivo_mem_write_i64",
        "rtchannelclose" => "salivo_channel_close",
        "rtmemwriteval" => "salivo_mem_write_val",
        "rtcfileexists" => "salivo_c_file_exists",
        "rtstrrfindraw" => "salivo_str_rfind_raw",
        "rtcfileremove" => "salivo_c_file_remove",
        "rtrwlockcreate" => "salivo_rwlock_create",
        "rtsqlitecommit" => "salivo_sqlite_commit",
        "rttaskspawnfn" => "salivo_task_spawn_fn",
        "rtsha256update" => "salivo_sha256_update",
        "rtmemreadbyte" => "salivo_mem_read_byte",
        "rttokencancel" => "salivo_token_cancel",
        "rtisallocated" => "salivo_is_allocated",
        "rtactiveallocations" => "salivo_get_active_allocations",
        "rtsqliteclose" => "salivo_sqlite_close",
        "rtchannelsize" => "salivo_channel_size",
        "rtmemreadval" => "salivo_mem_read_val",
        "rtmemcloneval" => "salivo_mem_clone_val",
        "rtmemmoveval" => "salivo_mem_move_val",
        "rttimercancel" => "salivo_timer_cancel",
        "rttimercreate" => "salivo_timer_create",
        "rtchannelsend" => "salivo_channel_send",
        "rtchannelsendi64" => "salivo_channel_send_i64",
        "rtcdirexists" => "salivo_c_dir_exists",
        "rtcfileflush" => "salivo_c_file_flush",
        "rttokencreate" => "salivo_token_create",
        "rtmemreadi64" => "salivo_mem_read_i64",
        "rtcdircreate" => "salivo_c_dir_create",
        "rtcondvarwait" => "salivo_condvar_wait",
        "rtcfilewrite" => "salivo_c_file_write",
        "rtchannelrecv" => "salivo_channel_recv",
        "rtchannelrecvi64" => "salivo_channel_recv_i64",
        "rttaskdestroy" => "salivo_task_destroy",
        "rtnetsendbuf" => "salivo_net_send_buf",
        "rtsqlitebegin" => "salivo_sqlite_begin",
        "rtnetrecvbuf" => "salivo_net_recv_buf",
        "rtmutexunlock" => "salivo_mutex_unlock",
        "rtstrfindraw" => "salivo_str_find_raw",
        "rtalloczeroed" => "salivo_alloc_zeroed",
        "rtsha256final" => "salivo_sha256_final",
        "rtmutexcreate" => "salivo_mutex_create",
        "rtcfileclose" => "salivo_c_file_close",
        "rtscopecreate" => "salivo_scope_create",
        "rtchannelpeek" => "salivo_channel_peek",
        "rtchannellock" => "salivo_channel_lock",
        "rtscopecancel" => "salivo_scope_cancel",
        "rtrwlockwrite" => "salivo_rwlock_write",
        "rttaskexecute" => "salivo_task_execute",
        "rtcdirremove" => "salivo_c_dir_remove",
        "rtscopespawn" => "salivo_scope_spawn",
        "rttaskunlock" => "salivo_task_unlock",
        "rtprocesscwd" => "salivo_process_cwd",
        "rtcfileread" => "salivo_c_file_read",
        "rtcfilesync" => "salivo_c_file_sync",
        "rtmutexowner" => "salivo_mutex_owner",
        "rtsqlitestep" => "salivo_sqlite_step",
        "rtrwlockread" => "salivo_rwlock_read",
        "rtcfileopen" => "salivo_c_file_open",
        "rtnetconnect" => "salivo_net_connect",
        "rtsha256init" => "salivo_sha256_init",
        "rtnetresolve" => "salivo_net_resolve",
        "rtcfiletell" => "salivo_c_file_tell",
        "rtcfilesize" => "salivo_c_file_size",
        "rtclocknanos" => "salivo_clock_nanos",
        "rtsleepnanos" => "salivo_sleep_nanos",
        "rttaskcancel" => "salivo_task_cancel",
        "rtprngseeded" => "salivo_prng_seeded",
        "rtcfileseek" => "salivo_c_file_seek",
        "rtcfilecopy" => "salivo_c_file_copy",
        "rtsystem" => "salivo_system",
        "rtsqliteopen" => "salivo_sqlite_open",
        "rttimenowms" => "salivo_time_now_ms",
        "rtdeallocate" => "salivo_deallocate",
        "rttaskflags" => "salivo_task_flags",
        "rtscopewait" => "salivo_scope_wait",
        "rtcfileeof" => "salivo_c_file_eof",

        "rtnetlisten" => "salivo_net_listen",
        "rtptrtostr" => "salivo_ptr_to_str",
        "rttaskspawn" => "salivo_task_spawn",
        "rtrandomint" => "salivo_random_int",
        "rtreallocate" => "salivo_reallocate",
        "rttaskqueue" => "salivo_task_queue",
        "rtmutexlock" => "salivo_mutex_lock",
        "rtstringnew" => "salivo_string_new",
        "rtcdirlist" => "salivo_c_dir_list",
        "rtmemunlock" => "salivo_mem_unlock",
        "rtnetaccept" => "salivo_net_accept",
        "rtscopejoin" => "salivo_scope_join",
        "rttasklock" => "salivo_task_lock",
        "rttaskfail" => "salivo_task_fail",
        "rtnetclose" => "salivo_net_close",
        "rttaskpool" => "salivo_task_pool",
        "rttaskwait" => "salivo_task_wait",
        "rttaskfnt" => "salivo_task_fn_t",
        "rtprngseed" => "salivo_prng_seed",
        "rtmemlock" => "salivo_mem_lock",
        "rtsleepms" => "salivo_sleep_ms",
        "rtnetsend" => "salivo_net_send",
        "rtnetrecv" => "salivo_net_recv",
        "rtrwlockt" => "salivo_rwlock_t",
        "rtmutext" => "salivo_mutex_t",
        "rtgetenv" => "salivo_getenv",
        "rtalloc" => "salivo_alloc",
        "rtfree" => "salivo_free",
        "rtexit" => "salivo_exit",
        "rtcvt" => "salivo_cv_t",
        "rtthreadspawn" => "salivo_thread_spawn",
        "rtthreadjoin" => "salivo_thread_join",
        "rtthreadcurrentid" => "salivo_thread_current_id",
        "rtthreadyield" => "salivo_thread_yield",
        "rtthreadsleep" => "salivo_thread_sleep_ms",
        "rtnetlistenaddr" => "salivo_net_listen_addr",
        "rtnetconnectaddr" => "salivo_net_connect_addr",
        _ => name,
    }
}

pub fn lower_call<'ctx>(
    codegen_ctx: &mut SalivoCodegenContext<'ctx>,
    target: Option<SsaVariableId>,
    target_type: Option<&salivo_semantic::types::SemanticType>,
    raw_callee: &str,
    args: &[BasicValueEnum<'ctx>],
    arg_types: &[Option<&salivo_semantic::types::SemanticType>],
) -> Result<Option<BasicValueEnum<'ctx>>, BackendError> {
    let callee = map_runtime_name(raw_callee);
    // This pipeline does not compile std/runtime/oserror*.sal: the system never has a reason here
    // (code 0), and std then says so in its error text
    if callee
        .rsplit('.')
        .next()
        .is_some_and(|n| n.starts_with("salivo_oserror_"))
    {
        if let Some(target_id) = target {
            let zero = codegen_ctx.context.i64_type().const_zero();
            codegen_ctx.value_cache.insert(target_id, zero.into());
            return Ok(Some(zero.into()));
        }
        return Ok(None);
    }
    if callee == "salivo_call_fn1" || callee == "salivo_call_fn2" {
        // Function value plus arguments, each passed as its 64-bit value: a pointer or a String's
        // buffer pointer as an integer, a float as its bits
        let i64_type = codegen_ctx.context.i64_type();
        let mut vals: Vec<inkwell::values::BasicMetadataValueEnum<'ctx>> = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            let mut v = *arg;
            if v.is_struct_value() {
                v = codegen_ctx.builder.build_extract_value(
                    v.into_struct_value(),
                    0,
                    &format!("fnarg{}_f0", i),
                )?;
            }
            let as_int = if v.is_pointer_value() {
                codegen_ctx.builder.build_ptr_to_int(
                    v.into_pointer_value(),
                    i64_type,
                    &format!("fnarg{}", i),
                )?
            } else if v.is_float_value() {
                codegen_ctx
                    .builder
                    .build_bitcast(v, i64_type, &format!("fnarg{}", i))?
                    .into_int_value()
            } else {
                codegen_ctx.builder.build_int_cast(
                    v.into_int_value(),
                    i64_type,
                    &format!("fnarg{}", i),
                )?
            };
            vals.push(as_int.into());
        }
        let params: Vec<inkwell::types::BasicMetadataTypeEnum<'ctx>> =
            vals.iter().map(|_| i64_type.into()).collect();
        let fn_val = codegen_ctx.module.get_function(callee).unwrap_or_else(|| {
            codegen_ctx
                .module
                .add_function(callee, i64_type.fn_type(&params, false), None)
        });
        let res = codegen_ctx
            .builder
            .build_call(fn_val, &vals, "fncall")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res);
        }
        return Ok(Some(res));
    }
    if callee == "rtsqrt" || callee.ends_with(".rtsqrt") {
        let f64_ty = codegen_ctx.context.f64_type();
        let fn_val = codegen_ctx
            .module
            .get_function("llvm.sqrt.f64")
            .unwrap_or_else(|| {
                codegen_ctx.module.add_function(
                    "llvm.sqrt.f64",
                    f64_ty.fn_type(&[f64_ty.into()], false),
                    None,
                )
            });
        let res_val = codegen_ctx
            .builder
            .build_call(fn_val, &[args[0].into()], "sqrt")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_var) = target {
            codegen_ctx.value_cache.insert(target_var, res_val);
        }
        return Ok(Some(res_val));
    }
    if callee == "salivo_get_active_allocations"
        || callee == "rtactiveallocations"
        || callee.ends_with(".rtactiveallocations")
        || callee.ends_with(".salivo_get_active_allocations")
        || callee == "active_allocations"
        || callee == "activeAllocations"
        || callee.ends_with(".activeAllocations")
        || callee.ends_with(".active_allocations")
    {
        let fn_val = codegen_ctx
            .module
            .get_function("salivo_get_active_allocations")
            .unwrap_or_else(|| {
                let i64_ty = codegen_ctx.context.i64_type();
                let fn_type = i64_ty.fn_type(&[], false);
                codegen_ctx
                    .module
                    .add_function("salivo_get_active_allocations", fn_type, None)
            });
        let call_res = codegen_ctx
            .builder
            .build_call(fn_val, &[], "active_allocs")?;
        let res_val = call_res.try_as_basic_value().left().unwrap();
        if let Some(target_var) = target {
            codegen_ctx.value_cache.insert(target_var, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_is_allocated"
        || callee == "rtisallocated"
        || callee.ends_with(".rtisallocated"))
        || callee.ends_with(".salivo_is_allocated")
        || callee.contains("salivo_is_allocated")
        || callee == "is_allocated"
        || callee.ends_with(".is_allocated")
        || callee == "isallocated"
        || callee.ends_with(".isallocated")
    {
        let is_alloc_fn = codegen_ctx
            .module
            .get_function("salivo_is_allocated")
            .unwrap_or_else(|| {
                let i64_ty = codegen_ctx.context.i64_type();
                let fn_type = i64_ty.fn_type(&[i64_ty.into()], false);
                codegen_ctx
                    .module
                    .add_function("salivo_is_allocated", fn_type, None)
            });
        let addr = if !args.is_empty() {
            to_i64(codegen_ctx, args[0])?
        } else {
            codegen_ctx.context.i64_type().const_zero()
        };
        let res = codegen_ctx
            .builder
            .build_call(is_alloc_fn, &[addr.into()], "is_alloc_res")?;
        let res_val = res
            .try_as_basic_value()
            .left()
            .unwrap_or(codegen_ctx.context.i64_type().const_zero().into());
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if callee == "salivo_get_format_temp_free_count"
        || callee.ends_with(".salivo_get_format_temp_free_count")
        || callee == "format_temp_free_count"
        || callee.ends_with(".format_temp_free_count")
        || callee == "fmt_temp_free_count"
        || callee == "fmtTempFreeCount"
        || callee.ends_with(".fmtTempFreeCount")
    {
        let get_count_fn = codegen_ctx
            .module
            .get_function("salivo_get_format_temp_free_count")
            .unwrap_or_else(|| {
                let i64_ty = codegen_ctx.context.i64_type();
                let fn_type = i64_ty.fn_type(&[], false);
                codegen_ctx
                    .module
                    .add_function("salivo_get_format_temp_free_count", fn_type, None)
            });
        let res = codegen_ctx
            .builder
            .build_call(get_count_fn, &[], "get_fmt_free_cnt")?;
        let res_val = res
            .try_as_basic_value()
            .left()
            .unwrap_or(codegen_ctx.context.i64_type().const_zero().into());
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if callee == "drop"
        || callee.ends_with(".drop")
        || callee.contains("salivo.std.mem.drop")
        || callee.contains("std_mem.drop")
        || callee.starts_with("drop_")
        || callee.contains(".drop_")
    {
        if !args.is_empty() {
            let sem_ty = arg_types.first().copied().flatten();
            emit_semantic_drop(codegen_ctx, args[0], sem_ty)?;
        }
        return Ok(None);
    }

    if callee == "salivo_hash_bytes" || callee == "rthashbytes" || callee.ends_with(".rthashbytes")
    {
        let hash_fn = codegen_ctx
            .module
            .get_function("salivo_hash_bytes")
            .unwrap_or_else(|| {
                let i64_ty = codegen_ctx.context.i64_type();
                let fn_ty = i64_ty.fn_type(&[i64_ty.into(), i64_ty.into()], false);
                codegen_ctx
                    .module
                    .add_function("salivo_hash_bytes", fn_ty, None)
            });
        let arg0 = to_i64(codegen_ctx, args[0])?;
        let arg1 = to_i64(codegen_ctx, args[1])?;
        let call_res = codegen_ctx.builder.build_call(
            hash_fn,
            &[arg0.into(), arg1.into()],
            "hash_bytes_res",
        )?;
        let res_val = call_res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if callee == "rthashval"
        || callee.starts_with("rthashval_")
        || callee.contains(".rthashval")
        || callee == "hash_val"
        || callee.starts_with("hash_val_")
    {
        if !args.is_empty() {
            let key_val = args[0];
            let hash_bytes_fn = codegen_ctx
                .module
                .get_function("salivo_hash_bytes")
                .unwrap_or_else(|| {
                    let i64_ty = codegen_ctx.context.i64_type();
                    let fn_ty = i64_ty.fn_type(&[i64_ty.into(), i64_ty.into()], false);
                    codegen_ctx
                        .module
                        .add_function("salivo_hash_bytes", fn_ty, None)
                });
            let res_hash: inkwell::values::IntValue = if key_val.is_int_value() {
                let iv = key_val.into_int_value();
                let i64_v = if iv.get_type().get_bit_width() < 64 {
                    codegen_ctx.builder.build_int_z_extend(
                        iv,
                        codegen_ctx.context.i64_type(),
                        "zext_hash",
                    )?
                } else {
                    iv
                };
                let k1 = codegen_ctx
                    .context
                    .i64_type()
                    .const_int(11400714819323198485, false);
                let z1 = codegen_ctx.builder.build_int_add(i64_v, k1, "z1")?;
                let c30 = codegen_ctx.context.i64_type().const_int(30, false);
                let shr30 = codegen_ctx
                    .builder
                    .build_right_shift(z1, c30, false, "shr30")?;
                let xor30 = codegen_ctx.builder.build_xor(z1, shr30, "xor30")?;
                let m1 = codegen_ctx
                    .context
                    .i64_type()
                    .const_int(13787848793156544541, false);
                let z2 = codegen_ctx.builder.build_int_mul(xor30, m1, "z2")?;
                let c27 = codegen_ctx.context.i64_type().const_int(27, false);
                let shr27 = codegen_ctx
                    .builder
                    .build_right_shift(z2, c27, false, "shr27")?;
                let xor27 = codegen_ctx.builder.build_xor(z2, shr27, "xor27")?;
                let m2 = codegen_ctx
                    .context
                    .i64_type()
                    .const_int(10723151780598845931, false);
                let z3 = codegen_ctx.builder.build_int_mul(xor27, m2, "z3")?;
                let c31 = codegen_ctx.context.i64_type().const_int(31, false);
                let shr31 = codegen_ctx
                    .builder
                    .build_right_shift(z3, c31, false, "shr31")?;
                let h = codegen_ctx.builder.build_xor(z3, shr31, "h")?;
                let mask = codegen_ctx
                    .context
                    .i64_type()
                    .const_int(0x7FFFFFFFFFFFFFFF, false);
                codegen_ctx.builder.build_and(h, mask, "pos_h")?
            } else if key_val.is_struct_value() {
                let st = key_val.into_struct_value();
                let st_ty = st.get_type();
                let s_name = st_ty.get_name().and_then(|n| n.to_str().ok()).unwrap_or("");
                if s_name.contains("String")
                    || s_name.contains("StrSlice")
                    || (st_ty.count_fields() == 3 && !s_name.contains("Vec"))
                {
                    let ptr_f = codegen_ctx.builder.build_extract_value(st, 0, "s_ptr")?;
                    let len_f = codegen_ctx.builder.build_extract_value(st, 1, "s_len")?;
                    let ptr_i64 = to_i64(codegen_ctx, ptr_f)?;
                    let len_i64 = to_i64(codegen_ctx, len_f)?;
                    let call = codegen_ctx.builder.build_call(
                        hash_bytes_fn,
                        &[ptr_i64.into(), len_i64.into()],
                        "call_h_bytes",
                    )?;
                    call.try_as_basic_value().left().unwrap().into_int_value()
                } else {
                    let mut acc = codegen_ctx
                        .context
                        .i64_type()
                        .const_int(14695981039346656037, false);
                    for i in 0..st_ty.count_fields() {
                        let field =
                            codegen_ctx
                                .builder
                                .build_extract_value(st, i, &format!("f_{}", i))?;
                        let f_i64 = to_i64(codegen_ctx, field)
                            .unwrap_or(codegen_ctx.context.i64_type().const_zero());
                        let xor_f = codegen_ctx.builder.build_xor(acc, f_i64, "xor_f")?;
                        let prime = codegen_ctx
                            .context
                            .i64_type()
                            .const_int(1099511628211, false);
                        acc = codegen_ctx.builder.build_int_mul(xor_f, prime, "mul_f")?;
                    }
                    let mask = codegen_ctx
                        .context
                        .i64_type()
                        .const_int(0x7FFFFFFFFFFFFFFF, false);
                    codegen_ctx.builder.build_and(acc, mask, "pos_h")?
                }
            } else if key_val.is_pointer_value() {
                let p_i64 = codegen_ctx.builder.build_ptr_to_int(
                    key_val.into_pointer_value(),
                    codegen_ctx.context.i64_type(),
                    "p2i",
                )?;
                let mask = codegen_ctx
                    .context
                    .i64_type()
                    .const_int(0x7FFFFFFFFFFFFFFF, false);
                codegen_ctx.builder.build_and(p_i64, mask, "pos_h")?
            } else {
                codegen_ctx.context.i64_type().const_zero()
            };

            if let Some(target_id) = target {
                codegen_ctx.value_cache.insert(target_id, res_hash.into());
            }
            return Ok(Some(res_hash.into()));
        }
        return Ok(Some(codegen_ctx.context.i64_type().const_zero().into()));
    }

    fn emit_clone_val<'ctx>(
        codegen_ctx: &mut SalivoCodegenContext<'ctx>,
        ptr: inkwell::values::PointerValue<'ctx>,
        load_type: inkwell::types::BasicTypeEnum<'ctx>,
        sem_ty: Option<&SemanticType>,
    ) -> Result<inkwell::values::BasicValueEnum<'ctx>, BackendError> {
        if sem_ty.map_or(true, |t| !t.needs_drop()) {
            let val = codegen_ctx
                .builder
                .build_load(load_type, ptr, "typed_val")?;
            return Ok(val);
        }

        let ty = sem_ty.unwrap();
        match ty {
            SemanticType::String => {
                let loaded_str = codegen_ctx
                    .builder
                    .build_load(load_type, ptr, "str_raw")?
                    .into_struct_value();
                if loaded_str.get_type().count_fields() < 3 {
                    return Ok(loaded_str.into());
                }
                let old_ptr_val = codegen_ctx
                    .builder
                    .build_extract_value(loaded_str, 0, "str_ptr")?;
                let old_ptr_i64 = to_i64(codegen_ctx, old_ptr_val)?;
                let len_val = codegen_ctx
                    .builder
                    .build_extract_value(loaded_str, 1, "str_len")?;
                let len = to_i64(codegen_ctx, len_val)?;

                let alloc_fn = get_or_declare_salivo_alloc(codegen_ctx);
                let one_i64 = codegen_ctx.context.i64_type().const_int(1, false);
                let len_plus_one = codegen_ctx
                    .builder
                    .build_int_add(len, one_i64, "str_len_p1")?;
                let new_ptr_i64 = codegen_ctx
                    .builder
                    .build_call(
                        alloc_fn,
                        &[len_plus_one.into(), one_i64.into()],
                        "str_clone_buf",
                    )?
                    .try_as_basic_value()
                    .left()
                    .unwrap()
                    .into_int_value();

                let copy_fn = get_or_declare_salivo_mem_copy(codegen_ctx);
                codegen_ctx.builder.build_call(
                    copy_fn,
                    &[old_ptr_i64.into(), new_ptr_i64.into(), len.into()],
                    "",
                )?;

                let i8_ptr_ty = codegen_ctx
                    .context
                    .i8_type()
                    .ptr_type(inkwell::AddressSpace::default());
                let new_ptr =
                    codegen_ctx
                        .builder
                        .build_int_to_ptr(new_ptr_i64, i8_ptr_ty, "new_ptr")?;
                let term_ptr = unsafe {
                    codegen_ctx.builder.build_gep(
                        codegen_ctx.context.i8_type(),
                        new_ptr,
                        &[len],
                        "term_ptr",
                    )?
                };
                codegen_ctx
                    .builder
                    .build_store(term_ptr, codegen_ctx.context.i8_type().const_zero())?;

                let mut populated = load_type.into_struct_type().const_zero();
                let field0_ty = load_type
                    .into_struct_type()
                    .get_field_type_at_index(0)
                    .unwrap();
                let ptr_field_val: inkwell::values::BasicValueEnum = if field0_ty.is_int_type() {
                    new_ptr_i64.into()
                } else {
                    new_ptr.into()
                };
                populated = codegen_ctx
                    .builder
                    .build_insert_value(populated, ptr_field_val, 0, "s0")?
                    .into_struct_value();
                populated = codegen_ctx
                    .builder
                    .build_insert_value(populated, len, 1, "s1")?
                    .into_struct_value();
                populated = codegen_ctx
                    .builder
                    .build_insert_value(populated, len, 2, "s2")?
                    .into_struct_value();

                Ok(populated.into())
            }
            SemanticType::GenericInstance { base_name, .. }
                if base_name == "Arc"
                    || base_name == "std_mem.Arc"
                    || base_name.ends_with(".Arc") =>
            {
                let loaded_arc = codegen_ctx
                    .builder
                    .build_load(load_type, ptr, "arc_raw")?
                    .into_struct_value();
                if loaded_arc.get_type().count_fields() >= 1 {
                    let arc_ptr_val = codegen_ctx
                        .builder
                        .build_extract_value(loaded_arc, 0, "arc_ptr")?;
                    let arc_ptr = to_i8_ptr(codegen_ctx, arc_ptr_val)?;
                    let retain_fn = get_or_declare_salivo_arc_retain(codegen_ctx);
                    codegen_ctx
                        .builder
                        .build_call(retain_fn, &[arc_ptr.into()], "")?;
                }
                Ok(loaded_arc.into())
            }
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } if base_name == "Vec"
                || base_name == "std_collections.Vec"
                || base_name.ends_with(".Vec") =>
            {
                let loaded_vec = codegen_ctx
                    .builder
                    .build_load(load_type, ptr, "vec_raw")?
                    .into_struct_value();
                if loaded_vec.get_type().count_fields() < 3 {
                    return Ok(loaded_vec.into());
                }
                let old_buf_val = codegen_ctx
                    .builder
                    .build_extract_value(loaded_vec, 0, "vec_buf")?;
                let old_buf_addr = to_i64(codegen_ctx, old_buf_val)?;
                let len_val = codegen_ctx
                    .builder
                    .build_extract_value(loaded_vec, 2, "vec_len")?;
                let len = to_i64(codegen_ctx, len_val)?;
                let elem_ty = type_args.first().cloned().unwrap_or(SemanticType::Int);

                let is_empty = codegen_ctx.builder.build_int_compare(
                    inkwell::IntPredicate::SLE,
                    len,
                    codegen_ctx.context.i64_type().const_zero(),
                    "vec_is_empty",
                )?;

                let current_bb = codegen_ctx.builder.get_insert_block().unwrap();
                let current_fn = current_bb.get_parent().unwrap();
                let clone_bb = codegen_ctx
                    .context
                    .append_basic_block(current_fn, "clone_vec_buf");
                let cont_bb = codegen_ctx
                    .context
                    .append_basic_block(current_fn, "cont_vec_clone");

                let empty_res = load_type.into_struct_type().const_zero();

                codegen_ctx
                    .builder
                    .build_conditional_branch(is_empty, cont_bb, clone_bb)?;

                codegen_ctx.builder.position_at_end(clone_bb);
                let elem_stride =
                    compute_semantic_type_stride(codegen_ctx.semantic_model, &elem_ty) as u64;
                let elem_align =
                    compute_semantic_type_align(codegen_ctx.semantic_model, &elem_ty) as u64;
                let stride_const = codegen_ctx.context.i64_type().const_int(elem_stride, false);
                let data_bytes =
                    codegen_ctx
                        .builder
                        .build_int_mul(len, stride_const, "data_bytes")?;
                let header_size = codegen_ctx.context.i64_type().const_int(32, false);
                let total_size = codegen_ctx.builder.build_int_add(
                    header_size,
                    data_bytes,
                    "total_alloc_size",
                )?;
                let align_const = codegen_ctx.context.i64_type().const_int(8, false);

                let alloc_fn = get_or_declare_salivo_alloc(codegen_ctx);
                let new_buf_addr = codegen_ctx
                    .builder
                    .build_call(
                        alloc_fn,
                        &[total_size.into(), align_const.into()],
                        "new_vec_buf",
                    )?
                    .try_as_basic_value()
                    .left()
                    .unwrap()
                    .into_int_value();

                write_i64_at_offset(codegen_ctx, new_buf_addr, 0, len)?;
                write_i64_at_offset(codegen_ctx, new_buf_addr, 8, len)?;
                write_i64_at_offset(codegen_ctx, new_buf_addr, 16, stride_const)?;
                write_i64_at_offset(
                    codegen_ctx,
                    new_buf_addr,
                    24,
                    codegen_ctx.context.i64_type().const_int(elem_align, false),
                )?;

                let old_data_addr = codegen_ctx.builder.build_int_add(
                    old_buf_addr,
                    header_size,
                    "old_data_addr",
                )?;
                let new_data_addr = codegen_ctx.builder.build_int_add(
                    new_buf_addr,
                    header_size,
                    "new_data_addr",
                )?;
                let copy_fn = get_or_declare_salivo_mem_copy(codegen_ctx);
                codegen_ctx.builder.build_call(
                    copy_fn,
                    &[
                        old_data_addr.into(),
                        new_data_addr.into(),
                        data_bytes.into(),
                    ],
                    "",
                )?;

                let mut populated = load_type.into_struct_type().const_zero();
                populated = codegen_ctx
                    .builder
                    .build_insert_value(populated, new_buf_addr, 0, "v0")?
                    .into_struct_value();
                populated = codegen_ctx
                    .builder
                    .build_insert_value(populated, len, 1, "v1")?
                    .into_struct_value();
                populated = codegen_ctx
                    .builder
                    .build_insert_value(populated, len, 2, "v2")?
                    .into_struct_value();

                codegen_ctx.builder.build_unconditional_branch(cont_bb)?;

                codegen_ctx.builder.position_at_end(cont_bb);
                codegen_ctx
                    .block_cache
                    .update_current_block(current_bb, cont_bb);

                let phi = codegen_ctx.builder.build_phi(load_type, "vec_clone_res")?;
                let empty_val: inkwell::values::BasicValueEnum<'ctx> = empty_res.into();
                let pop_val: inkwell::values::BasicValueEnum<'ctx> = populated.into();
                phi.add_incoming(&[(&empty_val, current_bb), (&pop_val, clone_bb)]);

                Ok(phi.as_basic_value())
            }
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } if base_name == "HashMap"
                || base_name.ends_with(".HashMap")
                || base_name.starts_with("HashMap_")
                || base_name.contains(".HashMap_") =>
            {
                let loaded_map = codegen_ctx
                    .builder
                    .build_load(load_type, ptr, "map_raw")?
                    .into_struct_value();
                if loaded_map.get_type().count_fields() < 3 {
                    return Ok(loaded_map.into());
                }
                let old_buckets_val =
                    codegen_ctx
                        .builder
                        .build_extract_value(loaded_map, 0, "map_b_addr")?;
                let old_buckets_addr = to_i64(codegen_ctx, old_buckets_val)?;
                let b_count_val =
                    codegen_ctx
                        .builder
                        .build_extract_value(loaded_map, 1, "map_b_count")?;
                let b_count = to_i64(codegen_ctx, b_count_val)?;
                let len_val = codegen_ctx
                    .builder
                    .build_extract_value(loaded_map, 2, "map_len")?;
                let len = to_i64(codegen_ctx, len_val)?;
                let key_ty = type_args.get(0).cloned().unwrap_or(SemanticType::Int);
                let val_ty = type_args.get(1).cloned().unwrap_or(SemanticType::Int);

                let is_empty = codegen_ctx.builder.build_int_compare(
                    inkwell::IntPredicate::SLE,
                    b_count,
                    codegen_ctx.context.i64_type().const_zero(),
                    "map_is_empty",
                )?;

                let current_bb = codegen_ctx.builder.get_insert_block().unwrap();
                let current_fn = current_bb.get_parent().unwrap();
                let clone_bb = codegen_ctx
                    .context
                    .append_basic_block(current_fn, "clone_map_buf");
                let cont_bb = codegen_ctx
                    .context
                    .append_basic_block(current_fn, "cont_map_clone");

                let empty_res = load_type.into_struct_type().const_zero();

                codegen_ctx
                    .builder
                    .build_conditional_branch(is_empty, cont_bb, clone_bb)?;

                codegen_ctx.builder.position_at_end(clone_bb);
                let k_stride =
                    compute_semantic_type_stride(codegen_ctx.semantic_model, &key_ty) as u64;
                let v_stride =
                    compute_semantic_type_stride(codegen_ctx.semantic_model, &val_ty) as u64;
                let raw_b_stride = 16 + k_stride + v_stride;
                let b_stride = (raw_b_stride + 7) & !7;
                let b_stride_const = codegen_ctx.context.i64_type().const_int(b_stride, false);
                let total_size =
                    codegen_ctx
                        .builder
                        .build_int_mul(b_count, b_stride_const, "map_total_size")?;
                let align_const = codegen_ctx.context.i64_type().const_int(8, false);

                let alloc_fn = get_or_declare_salivo_alloc(codegen_ctx);
                let new_buckets_addr = codegen_ctx
                    .builder
                    .build_call(
                        alloc_fn,
                        &[total_size.into(), align_const.into()],
                        "new_map_buf",
                    )?
                    .try_as_basic_value()
                    .left()
                    .unwrap()
                    .into_int_value();

                let copy_fn = get_or_declare_salivo_mem_copy(codegen_ctx);
                codegen_ctx.builder.build_call(
                    copy_fn,
                    &[
                        old_buckets_addr.into(),
                        new_buckets_addr.into(),
                        total_size.into(),
                    ],
                    "",
                )?;

                let mut populated = load_type.into_struct_type().const_zero();
                populated = codegen_ctx
                    .builder
                    .build_insert_value(populated, new_buckets_addr, 0, "m0")?
                    .into_struct_value();
                populated = codegen_ctx
                    .builder
                    .build_insert_value(populated, b_count, 1, "m1")?
                    .into_struct_value();
                populated = codegen_ctx
                    .builder
                    .build_insert_value(populated, len, 2, "m2")?
                    .into_struct_value();

                codegen_ctx.builder.build_unconditional_branch(cont_bb)?;

                codegen_ctx.builder.position_at_end(cont_bb);
                codegen_ctx
                    .block_cache
                    .update_current_block(current_bb, cont_bb);

                let phi = codegen_ctx.builder.build_phi(load_type, "map_clone_res")?;
                let empty_val: inkwell::values::BasicValueEnum<'ctx> = empty_res.into();
                let pop_val: inkwell::values::BasicValueEnum<'ctx> = populated.into();
                phi.add_incoming(&[(&empty_val, current_bb), (&pop_val, clone_bb)]);

                Ok(phi.as_basic_value())
            }
            _ => {
                let val = codegen_ctx
                    .builder
                    .build_load(load_type, ptr, "typed_val")?;
                Ok(val)
            }
        }
    }

    let is_clone_val = callee == "salivo_mem_clone_val"
        || callee == "rtmemcloneval"
        || callee.ends_with(".rtmemcloneval")
        || callee == "cloneval"
        || callee.ends_with(".cloneval")
        || callee.starts_with("cloneval_")
        || callee.contains(".cloneval_")
        || callee.contains("cloneval");

    let is_move_val = callee == "salivo_mem_move_val"
        || callee == "rtmemmoveval"
        || callee.ends_with(".rtmemmoveval")
        || callee.starts_with("rtmemmoveval_")
        || callee.contains(".rtmemmoveval_")
        || callee.contains("rtmemmoveval")
        || callee.contains("salivo_mem_move_val")
        || callee == "moveval"
        || callee.ends_with(".moveval")
        || callee.starts_with("moveval_")
        || callee.contains(".moveval_")
        || callee.contains("moveval")
        || callee == "move_val"
        || callee.ends_with(".move_val")
        || callee.starts_with("move_val_")
        || callee.contains(".move_val_")
        || callee.contains("move_val");

    if (callee == "salivo_mem_read_val"
        || callee == "rtmemreadval"
        || callee.ends_with(".rtmemreadval"))
        || callee.ends_with(".salivo_mem_read_val")
        || callee.contains("salivo_mem_read_val")
        || is_clone_val
        || is_move_val
        || callee == "read_val"
        || callee.ends_with(".read_val")
        || callee.starts_with("read_val_")
        || callee.contains(".read_val_")
        || callee.contains("read_val")
        || callee == "readval"
        || callee.ends_with(".readval")
        || callee.starts_with("readval_")
        || callee.contains(".readval_")
        || callee.contains("readval")
        || (callee == "salivo_mem_read_i64"
            || callee == "rtmemreadi64"
            || callee.ends_with(".rtmemreadi64"))
        || callee.ends_with(".salivo_mem_read_i64")
        || callee.ends_with(".read_i64")
        || callee == "read_i64"
        || callee == "readi64"
        || callee.ends_with(".readi64")
        || callee.contains("salivo_mem_read_i64")
        || callee.contains("read_i64")
        || callee.contains("readi64")
    {
        let addr = to_i64(codegen_ctx, args[0])?;
        let offset = to_i64(codegen_ctx, args[1])?;

        let is_i64_read = (callee == "salivo_mem_read_i64"
            || callee == "rtmemreadi64"
            || callee.ends_with(".rtmemreadi64"))
            || callee.ends_with(".salivo_mem_read_i64")
            || callee.ends_with(".read_i64")
            || callee == "read_i64"
            || callee == "readi64"
            || callee.ends_with(".readi64");

        let load_type = if is_i64_read {
            codegen_ctx.context.i64_type().into()
        } else if let Some(sem_ty) = target_type {
            if let Ok(Some(basic_ty)) = codegen_ctx.type_lowerer.lower_type(sem_ty) {
                basic_ty
            } else if let Some(curr_bb) = codegen_ctx.builder.get_insert_block() {
                if let Some(func) = curr_bb.get_parent() {
                    let fn_ret = func.get_type().get_return_type();
                    if let Some(ret_ty) = fn_ret {
                        if ret_ty.is_struct_type() {
                            ret_ty.into_struct_type().into()
                        } else {
                            codegen_ctx.context.i64_type().into()
                        }
                    } else {
                        codegen_ctx.context.i64_type().into()
                    }
                } else {
                    codegen_ctx.context.i64_type().into()
                }
            } else {
                codegen_ctx.context.i64_type().into()
            }
        } else if let Some(curr_bb) = codegen_ctx.builder.get_insert_block() {
            if let Some(func) = curr_bb.get_parent() {
                let fn_ret = func.get_type().get_return_type();
                if let Some(ret_ty) = fn_ret {
                    if ret_ty.is_struct_type() {
                        ret_ty.into_struct_type().into()
                    } else {
                        codegen_ctx.context.i64_type().into()
                    }
                } else {
                    codegen_ctx.context.i64_type().into()
                }
            } else {
                codegen_ctx.context.i64_type().into()
            }
        } else {
            codegen_ctx.context.i64_type().into()
        };

        let ptr_type = match load_type {
            inkwell::types::BasicTypeEnum::IntType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::FloatType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::PointerType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::StructType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::ArrayType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::VectorType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
        };
        let i8_ptr_type = codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::from(0));
        let base_ptr = codegen_ctx
            .builder
            .build_int_to_ptr(addr, i8_ptr_type, "typed_base_ptr")?;
        let gep_byte = unsafe {
            codegen_ctx.builder.build_in_bounds_gep(
                codegen_ctx.context.i8_type(),
                base_ptr,
                &[offset],
                "typed_byte_gep",
            )?
        };
        let ptr = if gep_byte.get_type() != ptr_type {
            codegen_ctx
                .builder
                .build_pointer_cast(gep_byte, ptr_type, "typed_ptr")?
        } else {
            gep_byte
        };
        let val = if is_clone_val {
            emit_clone_val(codegen_ctx, ptr, load_type, target_type)?
        } else {
            let loaded = codegen_ctx
                .builder
                .build_load(load_type, ptr, "typed_val")?;
            if is_move_val {
                let zero_val: inkwell::values::BasicValueEnum = match load_type {
                    inkwell::types::BasicTypeEnum::IntType(t) => t.const_zero().into(),
                    inkwell::types::BasicTypeEnum::FloatType(t) => t.const_zero().into(),
                    inkwell::types::BasicTypeEnum::PointerType(t) => t.const_null().into(),
                    inkwell::types::BasicTypeEnum::StructType(t) => t.const_zero().into(),
                    inkwell::types::BasicTypeEnum::ArrayType(t) => t.const_zero().into(),
                    inkwell::types::BasicTypeEnum::VectorType(t) => t.const_zero().into(),
                };
                codegen_ctx.builder.build_store(ptr, zero_val)?;
            }
            loaded
        };
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_mem_write_val"
        || callee == "rtmemwriteval"
        || callee.ends_with(".rtmemwriteval"))
        || callee.ends_with(".salivo_mem_write_val")
        || callee.contains("salivo_mem_write_val")
        || callee == "write_val"
        || callee.ends_with(".write_val")
        || callee.starts_with("write_val_")
        || callee.contains(".write_val_")
        || callee.contains("write_val")
        || callee == "writeval"
        || callee.ends_with(".writeval")
        || callee.starts_with("writeval_")
        || callee.contains(".writeval_")
        || callee.contains("writeval")
        || (callee == "salivo_mem_write_i64"
            || callee == "rtmemwritei64"
            || callee.ends_with(".rtmemwritei64"))
        || callee.ends_with(".salivo_mem_write_i64")
        || callee.ends_with(".write_i64")
        || callee == "write_i64"
        || callee == "writei64"
        || callee.ends_with(".writei64")
        || callee.contains("salivo_mem_write_i64")
        || callee.contains("write_i64")
        || callee.contains("writei64")
    {
        let addr = to_i64(codegen_ctx, args[0])?;
        let offset = to_i64(codegen_ctx, args[1])?;
        let val_arg = args[2];

        let is_string_write = callee == "writeval_string"
            || callee.ends_with(".writeval_string")
            || callee.ends_with("_string")
            || callee.contains("writeval_string")
            || callee.contains("write_val_string");

        let val_arg = if is_string_write && val_arg.is_pointer_value() {
            let ptr_val = val_arg.into_pointer_value();
            let p_i8 = codegen_ctx
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default());
            let p_cast = if ptr_val.get_type() != p_i8 {
                codegen_ctx
                    .builder
                    .build_pointer_cast(ptr_val, p_i8, "p_cast")?
            } else {
                ptr_val
            };
            let strlen_fn = codegen_ctx
                .module
                .get_function("strlen")
                .unwrap_or_else(|| {
                    let fn_type = codegen_ctx
                        .context
                        .i64_type()
                        .fn_type(&[p_i8.into()], false);
                    codegen_ctx.module.add_function("strlen", fn_type, None)
                });
            let len_call =
                codegen_ctx
                    .builder
                    .build_call(strlen_fn, &[p_cast.into()], "str_len")?;
            let len_val = len_call
                .try_as_basic_value()
                .left()
                .unwrap()
                .into_int_value();
            let zero_cap = codegen_ctx.context.i64_type().const_zero();

            let string_ty = codegen_ctx
                .type_lowerer
                .lower_type(&salivo_semantic::types::SemanticType::String)?
                .unwrap()
                .into_struct_type();
            let mut st = string_ty.get_undef();
            let field0_ty = string_ty.get_field_type_at_index(0);
            if field0_ty == Some(codegen_ctx.context.i64_type().into()) {
                let ptr_int = codegen_ctx.builder.build_ptr_to_int(
                    p_cast,
                    codegen_ctx.context.i64_type(),
                    "p2i",
                )?;
                st = codegen_ctx
                    .builder
                    .build_insert_value(st, ptr_int, 0, "s_ptr")?
                    .into_struct_value();
            } else {
                st = codegen_ctx
                    .builder
                    .build_insert_value(st, p_cast, 0, "s_ptr")?
                    .into_struct_value();
            }
            st = codegen_ctx
                .builder
                .build_insert_value(st, len_val, 1, "s_len")?
                .into_struct_value();
            if string_ty.count_fields() >= 3 {
                st = codegen_ctx
                    .builder
                    .build_insert_value(st, zero_cap, 2, "s_cap")?
                    .into_struct_value();
            }
            st.into()
        } else {
            val_arg
        };
        // Call arguments arrive widened (bool -> i64); store at the value's own width so a
        // bool/byte element does not overwrite its neighbours at stride 1
        let val_arg = match (
            val_arg,
            arg_types
                .get(2)
                .copied()
                .flatten()
                .and_then(|t| codegen_ctx.type_lowerer.lower_type(t).ok().flatten()),
        ) {
            (BasicValueEnum::IntValue(v), Some(inkwell::types::BasicTypeEnum::IntType(t)))
                if t.get_bit_width() < v.get_type().get_bit_width() =>
            {
                codegen_ctx
                    .builder
                    .build_int_truncate(v, t, "narrow_val")?
                    .into()
            }
            (v, _) => v,
        };

        let val_type = val_arg.get_type();
        let ptr_type = match val_type {
            inkwell::types::BasicTypeEnum::IntType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::FloatType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::PointerType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::StructType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::ArrayType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
            inkwell::types::BasicTypeEnum::VectorType(t) => {
                t.ptr_type(inkwell::AddressSpace::default())
            }
        };
        let i8_ptr_type = codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::from(0));
        let base_ptr = codegen_ctx
            .builder
            .build_int_to_ptr(addr, i8_ptr_type, "typed_base_ptr")?;
        let gep_byte = unsafe {
            codegen_ctx.builder.build_in_bounds_gep(
                codegen_ctx.context.i8_type(),
                base_ptr,
                &[offset],
                "typed_byte_gep",
            )?
        };
        let ptr = if gep_byte.get_type() != ptr_type {
            codegen_ctx
                .builder
                .build_pointer_cast(gep_byte, ptr_type, "typed_ptr")?
        } else {
            gep_byte
        };
        codegen_ctx.builder.build_store(ptr, val_arg)?;
        return Ok(None);
    }

    if callee == "out" || callee == "outln" {
        let mut binder = crate::runtime::RuntimeBinder::new(codegen_ctx);
        let func = binder.get_or_declare_printf()?;
        let is_newline = callee == "outln";

        if args.is_empty() {
            if is_newline {
                let fmt_global = codegen_ctx
                    .builder
                    .build_global_string_ptr("\n", "fmt_nl")
                    .unwrap();
                let meta_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    vec![fmt_global.as_pointer_value().into()];
                let call_site = codegen_ctx
                    .builder
                    .build_call(func, &meta_args, "calltmp")?;
                return Ok(call_site.try_as_basic_value().left());
            }
            return Ok(None);
        }

        for (i, arg) in args.iter().enumerate() {
            let is_last = i == args.len() - 1;
            let append_nl = is_newline && is_last;

            if arg.is_pointer_value() {
                let p = to_i8_ptr(codegen_ctx, *arg)?;
                let fmt_str = if append_nl { "%s\n" } else { "%s" };
                let fmt_global = codegen_ctx
                    .builder
                    .build_global_string_ptr(fmt_str, "fmt_s")
                    .unwrap();
                let meta_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    vec![fmt_global.as_pointer_value().into(), p.into()];
                codegen_ctx
                    .builder
                    .build_call(func, &meta_args, "calltmp")?;
            } else if arg.is_int_value() {
                let i64_val = to_i64(codegen_ctx, *arg)?;
                let fmt_str = if append_nl { "%lld\n" } else { "%lld" };
                let fmt_global = codegen_ctx
                    .builder
                    .build_global_string_ptr(fmt_str, "fmt_d")
                    .unwrap();
                let meta_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    vec![fmt_global.as_pointer_value().into(), i64_val.into()];
                codegen_ctx
                    .builder
                    .build_call(func, &meta_args, "calltmp")?;
            } else if arg.is_float_value() {
                let fmt_str = if append_nl { "%f\n" } else { "%f" };
                let fmt_global = codegen_ctx
                    .builder
                    .build_global_string_ptr(fmt_str, "fmt_f")
                    .unwrap();
                let meta_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    vec![fmt_global.as_pointer_value().into(), (*arg).into()];
                codegen_ctx
                    .builder
                    .build_call(func, &meta_args, "calltmp")?;
            } else if arg.is_struct_value() {
                let s = arg.into_struct_value();
                let p = if let Ok(extracted) =
                    codegen_ctx.builder.build_extract_value(s, 0, "ext_str_ptr")
                {
                    to_i8_ptr(codegen_ctx, extracted)?
                } else {
                    codegen_ctx
                        .context
                        .i8_type()
                        .ptr_type(inkwell::AddressSpace::default())
                        .const_null()
                };
                let fmt_str = if append_nl { "%s\n" } else { "%s" };
                let fmt_global = codegen_ctx
                    .builder
                    .build_global_string_ptr(fmt_str, "fmt_s")
                    .unwrap();
                let meta_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    vec![fmt_global.as_pointer_value().into(), p.into()];
                codegen_ctx
                    .builder
                    .build_call(func, &meta_args, "calltmp")?;
            }
        }

        let flush_fn = get_or_declare_salivo_flush_stdout(codegen_ctx);
        codegen_ctx.builder.build_call(flush_fn, &[], "flush_tmp")?;

        return Ok(None);
    }

    if callee.starts_with("impl_")
        && (callee.contains("_for_int_")
            || callee.contains("_for_float_")
            || callee.contains("_for_bool_")
            || callee.contains("_for_string_"))
    {
        if args.len() != 2 && !callee.ends_with("_neg") {
            return Err(BackendError::InternalCompilerError {
                message: format!("Intrinsic {} requires 2 arguments", callee),
                location: "calls.rs",
            });
        }
        let res = match callee {
            "impl_PartialEq_for_string_eq" => {
                let strcmp_fn = codegen_ctx
                    .module
                    .get_function("strcmp")
                    .unwrap_or_else(|| {
                        let i8_ptr_type = codegen_ctx
                            .context
                            .i8_type()
                            .ptr_type(inkwell::AddressSpace::from(0));
                        let i32_type = codegen_ctx.context.i32_type();
                        let fn_type =
                            i32_type.fn_type(&[i8_ptr_type.into(), i8_ptr_type.into()], false);
                        let func = codegen_ctx.module.add_function("strcmp", fn_type, None);
                        codegen_ctx.functions.register("strcmp".to_string(), func);
                        func
                    });
                let p0 = to_i8_ptr(codegen_ctx, args[0])?;
                let p1 = to_i8_ptr(codegen_ctx, args[1])?;
                let call = codegen_ctx.builder.build_call(
                    strcmp_fn,
                    &[p0.into(), p1.into()],
                    "strcmp_tmp",
                )?;
                let cmp_res = call.try_as_basic_value().left().unwrap().into_int_value();
                let is_eq = codegen_ctx.builder.build_int_compare(
                    inkwell::IntPredicate::EQ,
                    cmp_res,
                    codegen_ctx.context.i32_type().const_zero(),
                    "streq",
                )?;
                is_eq.into()
            }
            "impl_PartialEq_for_string_ne" => {
                let strcmp_fn = codegen_ctx
                    .module
                    .get_function("strcmp")
                    .unwrap_or_else(|| {
                        let i8_ptr_type = codegen_ctx
                            .context
                            .i8_type()
                            .ptr_type(inkwell::AddressSpace::from(0));
                        let i32_type = codegen_ctx.context.i32_type();
                        let fn_type =
                            i32_type.fn_type(&[i8_ptr_type.into(), i8_ptr_type.into()], false);
                        let func = codegen_ctx.module.add_function("strcmp", fn_type, None);
                        codegen_ctx.functions.register("strcmp".to_string(), func);
                        func
                    });
                let p0 = to_i8_ptr(codegen_ctx, args[0])?;
                let p1 = to_i8_ptr(codegen_ctx, args[1])?;
                let call = codegen_ctx.builder.build_call(
                    strcmp_fn,
                    &[p0.into(), p1.into()],
                    "strcmp_tmp",
                )?;
                let cmp_res = call.try_as_basic_value().left().unwrap().into_int_value();
                let is_ne = codegen_ctx.builder.build_int_compare(
                    inkwell::IntPredicate::NE,
                    cmp_res,
                    codegen_ctx.context.i32_type().const_zero(),
                    "strne",
                )?;
                is_ne.into()
            }
            "impl_Add_for_int_add" => {
                let (a, b) = coerce_int_pair(codegen_ctx, args[0], args[1])?;
                codegen_ctx.builder.build_int_add(a, b, "addtmp")?.into()
            }
            "impl_Sub_for_int_sub" => {
                let (a, b) = coerce_int_pair(codegen_ctx, args[0], args[1])?;
                codegen_ctx.builder.build_int_sub(a, b, "subtmp")?.into()
            }
            "impl_Mul_for_int_mul" => {
                let (a, b) = coerce_int_pair(codegen_ctx, args[0], args[1])?;
                codegen_ctx.builder.build_int_mul(a, b, "multmp")?.into()
            }
            "impl_Div_for_int_div" => {
                let (a, b) = coerce_int_pair(codegen_ctx, args[0], args[1])?;
                crate::instructions::arithmetic::build_safe_int_div_rem(
                    codegen_ctx,
                    salivo_ir::hir::HirBinaryOp::Div,
                    a,
                    b,
                    "divtmp",
                )?
                .into()
            }
            "impl_Rem_for_int_rem" => {
                let (a, b) = coerce_int_pair(codegen_ctx, args[0], args[1])?;
                crate::instructions::arithmetic::build_safe_int_div_rem(
                    codegen_ctx,
                    salivo_ir::hir::HirBinaryOp::Mod,
                    a,
                    b,
                    "remtmp",
                )?
                .into()
            }
            "impl_PartialEq_for_int_eq" | "impl_PartialEq_for_bool_eq" => {
                let (a, b) = coerce_int_pair(codegen_ctx, args[0], args[1])?;
                codegen_ctx
                    .builder
                    .build_int_compare(inkwell::IntPredicate::EQ, a, b, "eqtmp")?
                    .into()
            }
            "impl_PartialOrd_for_int_lt" => {
                let (a, b) = coerce_int_pair(codegen_ctx, args[0], args[1])?;
                codegen_ctx
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SLT, a, b, "lttmp")?
                    .into()
            }
            "impl_PartialOrd_for_int_le" => {
                let (a, b) = coerce_int_pair(codegen_ctx, args[0], args[1])?;
                codegen_ctx
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SLE, a, b, "letmp")?
                    .into()
            }
            "impl_PartialOrd_for_int_gt" => {
                let (a, b) = coerce_int_pair(codegen_ctx, args[0], args[1])?;
                codegen_ctx
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SGT, a, b, "gttmp")?
                    .into()
            }
            "impl_PartialOrd_for_int_ge" => {
                let (a, b) = coerce_int_pair(codegen_ctx, args[0], args[1])?;
                codegen_ctx
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SGE, a, b, "getmp")?
                    .into()
            }
            "impl_Neg_for_int_neg" => {
                let i = if args[0].is_int_value() {
                    args[0].into_int_value()
                } else {
                    codegen_ctx.context.i64_type().const_zero()
                };
                codegen_ctx.builder.build_int_neg(i, "negtmp")?.into()
            }

            // Float intrinsics
            "impl_Add_for_float_add" => codegen_ctx
                .builder
                .build_float_add(
                    args[0].into_float_value(),
                    args[1].into_float_value(),
                    "addtmp",
                )?
                .into(),
            "impl_Sub_for_float_sub" => codegen_ctx
                .builder
                .build_float_sub(
                    args[0].into_float_value(),
                    args[1].into_float_value(),
                    "subtmp",
                )?
                .into(),
            "impl_Mul_for_float_mul" => codegen_ctx
                .builder
                .build_float_mul(
                    args[0].into_float_value(),
                    args[1].into_float_value(),
                    "multmp",
                )?
                .into(),
            "impl_Div_for_float_div" => codegen_ctx
                .builder
                .build_float_div(
                    args[0].into_float_value(),
                    args[1].into_float_value(),
                    "divtmp",
                )?
                .into(),
            "impl_Rem_for_float_rem" => codegen_ctx
                .builder
                .build_float_rem(
                    args[0].into_float_value(),
                    args[1].into_float_value(),
                    "remtmp",
                )?
                .into(),
            "impl_PartialEq_for_float_eq" => codegen_ctx
                .builder
                .build_float_compare(
                    inkwell::FloatPredicate::OEQ,
                    args[0].into_float_value(),
                    args[1].into_float_value(),
                    "eqtmp",
                )?
                .into(),
            "impl_PartialOrd_for_float_lt" => codegen_ctx
                .builder
                .build_float_compare(
                    inkwell::FloatPredicate::OLT,
                    args[0].into_float_value(),
                    args[1].into_float_value(),
                    "lttmp",
                )?
                .into(),
            "impl_PartialOrd_for_float_le" => codegen_ctx
                .builder
                .build_float_compare(
                    inkwell::FloatPredicate::OLE,
                    args[0].into_float_value(),
                    args[1].into_float_value(),
                    "letmp",
                )?
                .into(),
            "impl_PartialOrd_for_float_gt" => codegen_ctx
                .builder
                .build_float_compare(
                    inkwell::FloatPredicate::OGT,
                    args[0].into_float_value(),
                    args[1].into_float_value(),
                    "gttmp",
                )?
                .into(),
            "impl_PartialOrd_for_float_ge" => codegen_ctx
                .builder
                .build_float_compare(
                    inkwell::FloatPredicate::OGE,
                    args[0].into_float_value(),
                    args[1].into_float_value(),
                    "getmp",
                )?
                .into(),
            "impl_Neg_for_float_neg" => codegen_ctx
                .builder
                .build_float_neg(args[0].into_float_value(), "negtmp")?
                .into(),
            "impl_Add_for_string_add" => {
                let p0 = to_i8_ptr(codegen_ctx, args[0])?;
                let p1 = to_i8_ptr(codegen_ctx, args[1])?;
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
                let call = codegen_ctx.builder.build_call(
                    concat_fn,
                    &[p0.into(), p1.into()],
                    "str_concat_res",
                )?;
                call.try_as_basic_value().left().unwrap()
            }

            "impl_Add_for_string_int_add" => {
                let p0 = to_i8_ptr(codegen_ctx, args[0])?;
                let int_val = to_i64(codegen_ctx, args[1])?;
                let int_to_str_fn = get_or_declare_salivo_int_to_string(codegen_ctx);
                let p1_call =
                    codegen_ctx
                        .builder
                        .build_call(int_to_str_fn, &[int_val.into()], "p1_conv")?;
                let p1 = p1_call
                    .try_as_basic_value()
                    .left()
                    .unwrap()
                    .into_pointer_value();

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
                let call = codegen_ctx.builder.build_call(
                    concat_fn,
                    &[p0.into(), p1.into()],
                    "str_concat_res",
                )?;
                call.try_as_basic_value().left().unwrap()
            }

            "impl_Add_for_int_string_add" => {
                let int_val = to_i64(codegen_ctx, args[0])?;
                let p1 = to_i8_ptr(codegen_ctx, args[1])?;
                let int_to_str_fn = get_or_declare_salivo_int_to_string(codegen_ctx);
                let p0_call =
                    codegen_ctx
                        .builder
                        .build_call(int_to_str_fn, &[int_val.into()], "p0_conv")?;
                let p0 = p0_call
                    .try_as_basic_value()
                    .left()
                    .unwrap()
                    .into_pointer_value();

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
                let call = codegen_ctx.builder.build_call(
                    concat_fn,
                    &[p0.into(), p1.into()],
                    "str_concat_res",
                )?;
                call.try_as_basic_value().left().unwrap()
            }

            "impl_Add_for_string_float_add" => {
                let p0 = to_i8_ptr(codegen_ctx, args[0])?;
                let float_fn = get_or_declare_salivo_float_to_string(codegen_ctx);
                let p1_call =
                    codegen_ctx
                        .builder
                        .build_call(float_fn, &[args[1].into()], "p1_conv")?;
                let p1 = p1_call
                    .try_as_basic_value()
                    .left()
                    .unwrap()
                    .into_pointer_value();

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
                let call = codegen_ctx.builder.build_call(
                    concat_fn,
                    &[p0.into(), p1.into()],
                    "str_concat_res",
                )?;
                call.try_as_basic_value().left().unwrap()
            }

            "impl_Add_for_float_string_add" => {
                let float_fn = get_or_declare_salivo_float_to_string(codegen_ctx);
                let p0_call =
                    codegen_ctx
                        .builder
                        .build_call(float_fn, &[args[0].into()], "p0_conv")?;
                let p0 = p0_call
                    .try_as_basic_value()
                    .left()
                    .unwrap()
                    .into_pointer_value();
                let p1 = to_i8_ptr(codegen_ctx, args[1])?;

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
                let call = codegen_ctx.builder.build_call(
                    concat_fn,
                    &[p0.into(), p1.into()],
                    "str_concat_res",
                )?;
                call.try_as_basic_value().left().unwrap()
            }

            _ => {
                return Err(BackendError::InternalCompilerError {
                    message: format!("Unimplemented primitive trait intrinsic: {}", callee),
                    location: "calls.rs",
                })
            }
        };
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res);
        }
        return Ok(Some(res));
    }

    // Executor Intrinsics
    if callee == "enqueue_ready" {
        let task_id = args[0].into_int_value();
        let i64_type = codegen_ctx.context.i64_type();
        let i8_type = codegen_ctx.context.i8_type();

        let flags_type = i8_type.array_type(131072);
        let flags_global = codegen_ctx
            .module
            .get_global("salivo_task_flags")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(flags_type, None, "salivo_task_flags");
                g.set_initializer(&flags_type.const_zero());
                g
            });

        let safe_task_id = codegen_ctx.builder.build_int_unsigned_rem(
            task_id,
            i64_type.const_int(131072, false),
            "safe_idx",
        )?;

        let flags_gep = unsafe {
            codegen_ctx.builder.build_gep(
                flags_type,
                flags_global.as_pointer_value(),
                &[i64_type.const_zero(), safe_task_id],
                "flags_ptr",
            )?
        };
        let flags_val = codegen_ctx
            .builder
            .build_load(i8_type, flags_gep, "flags_val")?
            .into_int_value();

        // is_in_queue = (flags_val & 1) != 0
        let in_queue_bit = codegen_ctx.builder.build_and(
            flags_val,
            i8_type.const_int(1, false),
            "in_queue_bit",
        )?;
        let is_in_queue = codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::NE,
            in_queue_bit,
            i8_type.const_zero(),
            "is_in_queue",
        )?;

        // Always set IN_READY_QUEUE bit and store it
        let next_flags =
            codegen_ctx
                .builder
                .build_or(flags_val, i8_type.const_int(1, false), "next_flags")?;
        codegen_ctx.builder.build_store(flags_gep, next_flags)?;

        let queue_type = i64_type.array_type(131072);
        let queue = codegen_ctx
            .module
            .get_global("salivo_task_queue")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(queue_type, None, "salivo_task_queue");
                g.set_initializer(&queue_type.const_zero());
                g
            });
        let tail_global = codegen_ctx
            .module
            .get_global("salivo_task_queue_tail")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(i64_type, None, "salivo_task_queue_tail");
                g.set_initializer(&i64_type.const_zero());
                g
            });

        let tail_val = codegen_ctx
            .builder
            .build_load(i64_type, tail_global.as_pointer_value(), "tail_val")?
            .into_int_value();
        let tail_gep = unsafe {
            codegen_ctx.builder.build_gep(
                queue_type,
                queue.as_pointer_value(),
                &[i64_type.const_zero(), tail_val],
                "tail_ptr",
            )?
        };

        // We always write to queue[tail]
        codegen_ctx.builder.build_store(tail_gep, task_id)?;

        // compute next_tail = (tail + 1) % 131072
        let computed_next_tail = codegen_ctx.builder.build_int_add(
            tail_val,
            i64_type.const_int(1, false),
            "computed_next_tail",
        )?;
        let computed_next_tail_mod = codegen_ctx.builder.build_int_unsigned_rem(
            computed_next_tail,
            i64_type.const_int(131072, false),
            "computed_next_tail_mod",
        )?;

        // final_next_tail = is_in_queue ? tail_val : computed_next_tail_mod
        let final_next_tail = codegen_ctx
            .builder
            .build_select(
                is_in_queue,
                tail_val,
                computed_next_tail_mod,
                "final_next_tail",
            )?
            .into_int_value();

        codegen_ctx
            .builder
            .build_store(tail_global.as_pointer_value(), final_next_tail)?;

        return Ok(None);
    }
    if callee == "dequeue_ready" {
        let i64_type = codegen_ctx.context.i64_type();
        let i8_type = codegen_ctx.context.i8_type();
        let queue_type = i64_type.array_type(131072);

        let queue = codegen_ctx
            .module
            .get_global("salivo_task_queue")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(queue_type, None, "salivo_task_queue");
                g.set_initializer(&queue_type.const_zero());
                g
            });
        let head_global = codegen_ctx
            .module
            .get_global("salivo_task_queue_head")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(i64_type, None, "salivo_task_queue_head");
                g.set_initializer(&i64_type.const_zero());
                g
            });

        let head_val = codegen_ctx
            .builder
            .build_load(i64_type, head_global.as_pointer_value(), "head_val")?
            .into_int_value();

        let head_gep = unsafe {
            codegen_ctx.builder.build_gep(
                queue_type,
                queue.as_pointer_value(),
                &[i64_type.const_zero(), head_val],
                "head_ptr",
            )?
        };
        let task_id = codegen_ctx
            .builder
            .build_load(i64_type, head_gep, "task_id")?
            .into_int_value();

        let next_head = codegen_ctx.builder.build_int_add(
            head_val,
            i64_type.const_int(1, false),
            "next_head",
        )?;
        let next_head_mod = codegen_ctx.builder.build_int_unsigned_rem(
            next_head,
            i64_type.const_int(131072, false),
            "next_head_mod",
        )?;
        codegen_ctx
            .builder
            .build_store(head_global.as_pointer_value(), next_head_mod)?;

        let flags_type = i8_type.array_type(131072);
        let flags_global = codegen_ctx
            .module
            .get_global("salivo_task_flags")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(flags_type, None, "salivo_task_flags");
                g.set_initializer(&flags_type.const_zero());
                g
            });
        let flags_gep = unsafe {
            codegen_ctx.builder.build_gep(
                flags_type,
                flags_global.as_pointer_value(),
                &[i64_type.const_zero(), task_id],
                "flags_ptr",
            )?
        };
        let flags_val = codegen_ctx
            .builder
            .build_load(i8_type, flags_gep, "flags_val")?
            .into_int_value();
        let next_flags = codegen_ctx.builder.build_and(
            flags_val,
            i8_type.const_int(254, false),
            "next_flags",
        )?;
        codegen_ctx.builder.build_store(flags_gep, next_flags)?;

        let res: BasicValueEnum = task_id.into();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res);
        }
        return Ok(Some(res));
    }
    if callee == "ready_queue_empty" {
        let i64_type = codegen_ctx.context.i64_type();

        let head_global = codegen_ctx
            .module
            .get_global("salivo_task_queue_head")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(i64_type, None, "salivo_task_queue_head");
                g.set_initializer(&i64_type.const_zero());
                g
            });
        let tail_global = codegen_ctx
            .module
            .get_global("salivo_task_queue_tail")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(i64_type, None, "salivo_task_queue_tail");
                g.set_initializer(&i64_type.const_zero());
                g
            });

        let head_val = codegen_ctx
            .builder
            .build_load(i64_type, head_global.as_pointer_value(), "head_val")?
            .into_int_value();
        let tail_val = codegen_ctx
            .builder
            .build_load(i64_type, tail_global.as_pointer_value(), "tail_val")?
            .into_int_value();

        let is_empty = codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::EQ,
            head_val,
            tail_val,
            "is_empty",
        )?;

        let res: BasicValueEnum = is_empty.into();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res);
        }
        return Ok(Some(res));
    }

    // ready_queue_size: returns (tail - head + 131072) % 131072
    if callee == "ready_queue_size" {
        let i64_type = codegen_ctx.context.i64_type();

        let head_global = codegen_ctx
            .module
            .get_global("salivo_task_queue_head")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(i64_type, None, "salivo_task_queue_head");
                g.set_initializer(&i64_type.const_zero());
                g
            });
        let tail_global = codegen_ctx
            .module
            .get_global("salivo_task_queue_tail")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(i64_type, None, "salivo_task_queue_tail");
                g.set_initializer(&i64_type.const_zero());
                g
            });

        let head_val = codegen_ctx
            .builder
            .build_load(i64_type, head_global.as_pointer_value(), "head_val")?
            .into_int_value();
        let tail_val = codegen_ctx
            .builder
            .build_load(i64_type, tail_global.as_pointer_value(), "tail_val")?
            .into_int_value();

        // size = (tail - head + 131072) % 131072
        let diff = codegen_ctx
            .builder
            .build_int_sub(tail_val, head_val, "diff")?;
        let diff_adjusted = codegen_ctx.builder.build_int_add(
            diff,
            i64_type.const_int(131072, false),
            "diff_adjusted",
        )?;
        let size = codegen_ctx.builder.build_int_unsigned_rem(
            diff_adjusted,
            i64_type.const_int(131072, false),
            "queue_size",
        )?;

        let res: BasicValueEnum = size.into();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res);
        }
        return Ok(Some(res));
    }

    if callee == "get_task_state" {
        let task_id = args[0].into_int_value();
        let i64_type = codegen_ctx.context.i64_type();
        let i32_type = codegen_ctx.context.i32_type();

        let state_pool_type = i32_type.array_type(131072);
        let state_pool = codegen_ctx
            .module
            .get_global("salivo_task_state_pool")
            .unwrap_or_else(|| {
                let g =
                    codegen_ctx
                        .module
                        .add_global(state_pool_type, None, "salivo_task_state_pool");
                g.set_initializer(&state_pool_type.const_zero());
                g
            });

        let state_gep = unsafe {
            codegen_ctx
                .builder
                .build_gep(
                    state_pool_type,
                    state_pool.as_pointer_value(),
                    &[i64_type.const_zero(), task_id],
                    "state_ptr",
                )
                .unwrap()
        };

        let state_val = codegen_ctx
            .builder
            .build_load(i32_type, state_gep, "state_val")
            .unwrap()
            .into_int_value();

        let callee_func = codegen_ctx.module.get_function("get_task_state").unwrap();
        let enum_struct_ty = callee_func
            .get_type()
            .get_return_type()
            .unwrap()
            .into_struct_type();

        let current_bb = codegen_ctx.builder.get_insert_block().unwrap();
        let func = current_bb.get_parent().unwrap();
        let entry_bb = func.get_first_basic_block().unwrap();
        let alloc_builder = codegen_ctx.context.create_builder();
        if let Some(inst) = entry_bb.get_first_instruction() {
            alloc_builder.position_before(&inst);
        } else {
            alloc_builder.position_at_end(entry_bb);
        }
        let enum_alloca = alloc_builder
            .build_alloca(enum_struct_ty, "enum_alloca")
            .unwrap();

        let tag_ptr = codegen_ctx
            .builder
            .build_struct_gep(enum_struct_ty, enum_alloca, 0, "tag_ptr")
            .unwrap();
        codegen_ctx.builder.build_store(tag_ptr, state_val).unwrap();

        let loaded_enum = codegen_ctx
            .builder
            .build_load(enum_struct_ty, enum_alloca, "loaded_enum")
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, loaded_enum);
        }
        return Ok(Some(loaded_enum));
    }

    if callee == "set_task_state" {
        let task_id = args[0].into_int_value();

        let state_val = if args[1].is_struct_value() {
            codegen_ctx
                .builder
                .build_extract_value(args[1].into_struct_value(), 0, "state_val")
                .unwrap()
                .into_int_value()
        } else if args[1].is_int_value() {
            args[1].into_int_value()
        } else {
            codegen_ctx.context.i64_type().const_zero()
        };

        let i64_type = codegen_ctx.context.i64_type();
        let i32_type = codegen_ctx.context.i32_type();
        let state_pool_type = i32_type.array_type(131072);
        let state_pool = codegen_ctx
            .module
            .get_global("salivo_task_state_pool")
            .unwrap_or_else(|| {
                let g =
                    codegen_ctx
                        .module
                        .add_global(state_pool_type, None, "salivo_task_state_pool");
                g.set_initializer(&state_pool_type.const_zero());
                g
            });
        let state_gep = unsafe {
            codegen_ctx
                .builder
                .build_gep(
                    state_pool_type,
                    state_pool.as_pointer_value(),
                    &[i64_type.const_zero(), task_id],
                    "state_ptr",
                )
                .unwrap()
        };
        codegen_ctx
            .builder
            .build_store(state_gep, state_val)
            .unwrap();

        // Track current task ID: when state transitions to Running (tag 5),
        // store the task_id in salivo_current_task_id for sync primitive ownership.
        let current_task_global = codegen_ctx
            .module
            .get_global("salivo_current_task_id")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(i64_type, None, "salivo_current_task_id");
                g.set_initializer(&i64_type.const_zero());
                g
            });
        let is_running = codegen_ctx
            .builder
            .build_int_compare(
                inkwell::IntPredicate::EQ,
                state_val,
                i32_type.const_int(5, false), // 5 = Running
                "is_running",
            )
            .unwrap();
        let task_id_or_current = codegen_ctx
            .builder
            .build_select(
                is_running,
                task_id,
                codegen_ctx
                    .builder
                    .build_load(
                        i64_type,
                        current_task_global.as_pointer_value(),
                        "prev_current",
                    )
                    .unwrap()
                    .into_int_value(),
                "task_id_or_current",
            )
            .unwrap();
        codegen_ctx
            .builder
            .build_store(current_task_global.as_pointer_value(), task_id_or_current)
            .unwrap();

        return Ok(None);
    }

    if callee == "get_task" {
        let task_id = args[0].into_int_value();
        let i64_type = codegen_ctx.context.i64_type();
        let task_struct_type = codegen_ctx
            .context
            .struct_type(&[i64_type.into(), i64_type.into()], false);
        let pool_type = task_struct_type.array_type(131072);

        let pool = codegen_ctx
            .module
            .get_global("salivo_task_pool")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(pool_type, None, "salivo_task_pool");
                g.set_initializer(&pool_type.const_zero());
                g
            });

        let task_gep = unsafe {
            codegen_ctx.builder.build_gep(
                pool_type,
                pool.as_pointer_value(),
                &[i64_type.const_zero(), task_id],
                "task_ptr",
            )?
        };

        let task_struct =
            codegen_ctx
                .builder
                .build_load(task_struct_type, task_gep, "loaded_task")?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, task_struct);
        }
        return Ok(Some(task_struct));
    }

    if callee == "clone_waker" {
        let res = args[0]; // just return same waker
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res);
        }
        return Ok(Some(res));
    }

    if callee == "destroy_task" {
        let task_id = args[0].into_int_value();
        let i64_type = codegen_ctx.context.i64_type();
        let i32_type = codegen_ctx.context.i32_type();

        let state_pool_type = i32_type.array_type(131072);
        let state_pool = codegen_ctx
            .module
            .get_global("salivo_task_state_pool")
            .unwrap_or_else(|| {
                let g =
                    codegen_ctx
                        .module
                        .add_global(state_pool_type, None, "salivo_task_state_pool");
                g.set_initializer(&state_pool_type.const_zero());
                g
            });
        let state_gep = unsafe {
            codegen_ctx.builder.build_gep(
                state_pool_type,
                state_pool.as_pointer_value(),
                &[i64_type.const_zero(), task_id],
                "state_ptr",
            )?
        };
        codegen_ctx
            .builder
            .build_store(state_gep, i32_type.const_int(2, false))?; // 2 = Destroyed (alphabetical: Completed=0, Created=1, Destroyed=2)

        return Ok(None);
    }
    if callee == "drop_waker" {
        return Ok(None);
    }

    if callee == "wake_task" {
        let task_id = args[0].into_int_value();
        let i64_type = codegen_ctx.context.i64_type();
        let i8_type = codegen_ctx.context.i8_type();

        let flags_type = i8_type.array_type(131072);
        let flags_global = codegen_ctx
            .module
            .get_global("salivo_task_flags")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(flags_type, None, "salivo_task_flags");
                g.set_initializer(&flags_type.const_zero());
                g
            });
        let flags_gep = unsafe {
            codegen_ctx.builder.build_gep(
                flags_type,
                flags_global.as_pointer_value(),
                &[i64_type.const_zero(), task_id],
                "flags_ptr",
            )?
        };
        let current_flags = codegen_ctx
            .builder
            .build_load(i8_type, flags_gep, "current_flags")?
            .into_int_value();
        let in_queue_flag = codegen_ctx.builder.build_int_unsigned_rem(
            current_flags,
            i8_type.const_int(2, false),
            "in_queue",
        )?;

        // not_in_queue = 1 - in_queue_flag
        let not_in_queue = codegen_ctx.builder.build_int_sub(
            i8_type.const_int(1, false),
            in_queue_flag,
            "not_in_queue",
        )?;
        let not_in_queue_i64 =
            codegen_ctx
                .builder
                .build_int_z_extend(not_in_queue, i64_type, "not_in_queue_i64")?;

        let new_flags =
            codegen_ctx
                .builder
                .build_int_add(current_flags, not_in_queue, "new_flags")?;
        codegen_ctx.builder.build_store(flags_gep, new_flags)?;

        let queue_type = i64_type.array_type(131072);
        let queue = codegen_ctx
            .module
            .get_global("salivo_task_queue")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(queue_type, None, "salivo_task_queue");
                g.set_initializer(&queue_type.const_zero());
                g
            });
        let tail_global = codegen_ctx
            .module
            .get_global("salivo_task_queue_tail")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(i64_type, None, "salivo_task_queue_tail");
                g.set_initializer(&i64_type.const_zero());
                g
            });

        let tail_val = codegen_ctx
            .builder
            .build_load(i64_type, tail_global.as_pointer_value(), "tail_val")?
            .into_int_value();
        let tail_gep = unsafe {
            codegen_ctx.builder.build_gep(
                queue_type,
                queue.as_pointer_value(),
                &[i64_type.const_zero(), tail_val],
                "tail_ptr",
            )?
        };
        codegen_ctx.builder.build_store(tail_gep, task_id)?;

        let next_tail =
            codegen_ctx
                .builder
                .build_int_add(tail_val, not_in_queue_i64, "next_tail")?;
        let next_tail_mod = codegen_ctx.builder.build_int_unsigned_rem(
            next_tail,
            i64_type.const_int(131072, false),
            "next_tail_mod",
        )?;
        codegen_ctx
            .builder
            .build_store(tail_global.as_pointer_value(), next_tail_mod)?;

        return Ok(None);
    }

    if callee == "spawn_task" {
        let root_task = if args[0].is_struct_value() {
            args[0].into_struct_value()
        } else if args[0].is_int_value() {
            let int_val = args[0].into_int_value();
            let i64_type = codegen_ctx.context.i64_type();
            let task_struct_type = codegen_ctx
                .context
                .struct_type(&[i64_type.into(), i64_type.into()], false);
            let mut task = task_struct_type.get_undef();
            task = codegen_ctx
                .builder
                .build_insert_value(task, int_val, 0, "task_state")?
                .into_struct_value();
            task = codegen_ctx
                .builder
                .build_insert_value(task, i64_type.const_zero(), 1, "task_poll")?
                .into_struct_value();
            task
        } else {
            return Err(BackendError::InternalCompilerError {
                message: format!(
                    "callee {} expected task struct for args[0], got {:?}",
                    callee, args[0]
                ),
                location: "calls.rs",
            });
        };
        let i64_type = codegen_ctx.context.i64_type();
        let i32_type = codegen_ctx.context.i32_type();

        let task_struct_type = codegen_ctx
            .context
            .struct_type(&[i64_type.into(), i64_type.into()], false);
        let pool_type = task_struct_type.array_type(131072);
        let pool = codegen_ctx
            .module
            .get_global("salivo_task_pool")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(pool_type, None, "salivo_task_pool");
                g.set_initializer(&pool_type.const_zero());
                g
            });
        let count_global = codegen_ctx
            .module
            .get_global("salivo_task_pool_count")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(i64_type, None, "salivo_task_pool_count");
                g.set_initializer(&i64_type.const_zero());
                g
            });

        let task_id = codegen_ctx
            .builder
            .build_load(i64_type, count_global.as_pointer_value(), "task_id")
            .unwrap()
            .into_int_value();

        // Save task in pool
        let task_gep = unsafe {
            codegen_ctx
                .builder
                .build_gep(
                    pool_type,
                    pool.as_pointer_value(),
                    &[i64_type.const_zero(), task_id],
                    "task_ptr",
                )
                .unwrap()
        };
        codegen_ctx
            .builder
            .build_store(task_gep, root_task)
            .unwrap();

        let next_count = codegen_ctx
            .builder
            .build_int_add(task_id, i64_type.const_int(1, false), "next_count")
            .unwrap();
        codegen_ctx
            .builder
            .build_store(count_global.as_pointer_value(), next_count)
            .unwrap();

        // Save state = Ready (4, alphabetical: Completed=0, Created=1, Destroyed=2, Pending=3, Ready=4, Running=5)
        let state_pool_type = i32_type.array_type(131072);
        let state_pool = codegen_ctx
            .module
            .get_global("salivo_task_state_pool")
            .unwrap_or_else(|| {
                let g =
                    codegen_ctx
                        .module
                        .add_global(state_pool_type, None, "salivo_task_state_pool");
                g.set_initializer(&state_pool_type.const_zero());
                g
            });
        let state_gep = unsafe {
            codegen_ctx
                .builder
                .build_gep(
                    state_pool_type,
                    state_pool.as_pointer_value(),
                    &[i64_type.const_zero(), task_id],
                    "state_ptr",
                )
                .unwrap()
        };
        codegen_ctx
            .builder
            .build_store(state_gep, i32_type.const_int(4, false))
            .unwrap();

        let i8_type = codegen_ctx.context.i8_type();
        let flags_type = i8_type.array_type(131072);
        let flags_global = codegen_ctx
            .module
            .get_global("salivo_task_flags")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(flags_type, None, "salivo_task_flags");
                g.set_initializer(&flags_type.const_zero());
                g
            });
        let flags_gep = unsafe {
            codegen_ctx
                .builder
                .build_gep(
                    flags_type,
                    flags_global.as_pointer_value(),
                    &[i64_type.const_zero(), task_id],
                    "flags_ptr",
                )
                .unwrap()
        };
        codegen_ctx
            .builder
            .build_store(flags_gep, i8_type.const_int(1, false))
            .unwrap(); // IN_READY_QUEUE = 1

        // Enqueue task
        let queue_type = i64_type.array_type(131072);
        let queue = codegen_ctx
            .module
            .get_global("salivo_task_queue")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(queue_type, None, "salivo_task_queue");
                g.set_initializer(&queue_type.const_zero());
                g
            });
        let tail_global = codegen_ctx
            .module
            .get_global("salivo_task_queue_tail")
            .unwrap_or_else(|| {
                let g = codegen_ctx
                    .module
                    .add_global(i64_type, None, "salivo_task_queue_tail");
                g.set_initializer(&i64_type.const_zero());
                g
            });
        let tail_val = codegen_ctx
            .builder
            .build_load(i64_type, tail_global.as_pointer_value(), "tail_val")
            .unwrap()
            .into_int_value();
        let tail_gep = unsafe {
            codegen_ctx
                .builder
                .build_gep(
                    queue_type,
                    queue.as_pointer_value(),
                    &[i64_type.const_zero(), tail_val],
                    "tail_ptr",
                )
                .unwrap()
        };
        codegen_ctx.builder.build_store(tail_gep, task_id).unwrap();

        let next_tail = codegen_ctx
            .builder
            .build_int_add(tail_val, i64_type.const_int(1, false), "next_tail")
            .unwrap();
        let next_tail_mod = codegen_ctx
            .builder
            .build_int_unsigned_rem(
                next_tail,
                i64_type.const_int(131072, false),
                "next_tail_mod",
            )
            .unwrap();
        codegen_ctx
            .builder
            .build_store(tail_global.as_pointer_value(), next_tail_mod)
            .unwrap();

        let res: inkwell::values::BasicValueEnum = task_id.into();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res);
        }
        return Ok(Some(res));
    }

    if callee == "report_diagnostic" {
        // args: enum ExecutorDiagnostic, int task_id, int func_ptr, enum TaskState current, enum TaskState prev
        let func = crate::runtime::RuntimeBinder::new(codegen_ctx)
            .get_or_declare_printf()
            .unwrap();
        let fmt_str =
            "Executor Diagnostic: Error %d in task %lld, func %lld. State transition: %d -> %d\n";
        let fmt_global = codegen_ctx
            .builder
            .build_global_string_ptr(fmt_str, "fmt")
            .unwrap();

        let extract_tag =
            |arg: inkwell::values::BasicValueEnum<'ctx>| -> inkwell::values::IntValue<'ctx> {
                if arg.is_struct_value() {
                    codegen_ctx
                        .builder
                        .build_extract_value(arg.into_struct_value(), 0, "tag_val")
                        .unwrap()
                        .into_int_value()
                } else if arg.is_int_value() {
                    arg.into_int_value()
                } else {
                    codegen_ctx.context.i64_type().const_zero()
                }
            };

        let diag_val = extract_tag(args[0]);
        let current_val = extract_tag(args[3]);
        let prev_val = extract_tag(args[4]);

        let meta_args: Vec<inkwell::values::BasicMetadataValueEnum> = vec![
            fmt_global.as_pointer_value().into(),
            diag_val.into(),
            args[1].into(),
            args[2].into(),
            current_val.into(),
            prev_val.into(),
        ];
        codegen_ctx
            .builder
            .build_call(func, &meta_args, "calltmp")
            .unwrap();
        return Ok(None);
    }

    // --- Missing Mutex Intrinsics ---
    if callee == "mutex_is_locked" {
        let i64_type = codegen_ctx.context.i64_type();
        let mutex_id = codegen_ctx
            .builder
            .build_extract_value(args[0].into_struct_value(), 0, "mutex_id")
            .unwrap()
            .into_int_value();
        let fn_val = codegen_ctx
            .module
            .get_function("salivo_mutex_is_locked")
            .unwrap_or_else(|| {
                let fn_type = i64_type.fn_type(&[i64_type.into()], false);
                codegen_ctx
                    .module
                    .add_function("salivo_mutex_is_locked", fn_type, None)
            });
        let call_res = codegen_ctx
            .builder
            .build_call(fn_val, &[mutex_id.into()], "is_locked_res")?
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();
        let is_locked_bool = codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::NE,
            call_res,
            i64_type.const_zero(),
            "is_locked_bool",
        )?;
        if let Some(target_id) = target {
            codegen_ctx
                .value_cache
                .insert(target_id, is_locked_bool.into());
        }
        return Ok(Some(is_locked_bool.into()));
    }

    if callee == "mutex_owner" {
        let mutex_id = if args[0].is_struct_value() {
            codegen_ctx
                .builder
                .build_extract_value(args[0].into_struct_value(), 0, "mutex_id")
                .unwrap()
                .into_int_value()
        } else {
            to_i64(codegen_ctx, args[0])?
        };
        let fn_val = get_or_declare_salivo_mutex_owner(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(fn_val, &[mutex_id.into()], "owner_res")?
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res.into());
        }
        return Ok(Some(call_res.into()));
    }

    // --- RwLock Intrinsics ---
    if callee == "rwlock_create" {
        let fn_val = get_or_declare_salivo_rwlock_create(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(fn_val, &[], "rwlock_create_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        let i64_type = codegen_ctx.context.i64_type();
        let rw_struct_type = codegen_ctx.context.struct_type(&[i64_type.into()], false);
        let mut rw_val = rw_struct_type.get_undef();
        rw_val = codegen_ctx
            .builder
            .build_insert_value(rw_val, res_val, 0, "rw_with_id")?
            .into_struct_value();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, rw_val.into());
        }
        return Ok(Some(rw_val.into()));
    }

    if callee == "rwlock_read" {
        let handle = if args[0].is_struct_value() {
            codegen_ctx
                .builder
                .build_extract_value(args[0].into_struct_value(), 0, "rw_id")?
                .into_int_value()
        } else {
            to_i64(codegen_ctx, args[0])?
        };
        let fn_val = get_or_declare_salivo_rwlock_read(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(fn_val, &[handle.into()], "rwlock_read_res")?;
        let i64_type = codegen_ctx.context.i64_type();
        let guard_struct_type = codegen_ctx.context.struct_type(&[i64_type.into()], false);
        let mut guard_val = guard_struct_type.get_undef();
        guard_val = codegen_ctx
            .builder
            .build_insert_value(guard_val, handle, 0, "guard_with_id")?
            .into_struct_value();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, guard_val.into());
        }
        return Ok(Some(guard_val.into()));
    }

    if callee == "rwlock_unlock_read" {
        let handle = if args[0].is_struct_value() {
            codegen_ctx
                .builder
                .build_extract_value(args[0].into_struct_value(), 0, "rw_id")?
                .into_int_value()
        } else {
            to_i64(codegen_ctx, args[0])?
        };
        let fn_val = get_or_declare_salivo_rwlock_unlock_read(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(fn_val, &[handle.into()], "rwlock_unlock_read_res")?;
        return Ok(None);
    }

    if callee == "rwlock_reader_count" {
        let handle = if args[0].is_struct_value() {
            codegen_ctx
                .builder
                .build_extract_value(args[0].into_struct_value(), 0, "rw_id")?
                .into_int_value()
        } else {
            to_i64(codegen_ctx, args[0])?
        };
        let fn_val = get_or_declare_salivo_rwlock_reader_count(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "reader_count_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if callee == "rwlock_try_write" {
        let handle = if args[0].is_struct_value() {
            codegen_ctx
                .builder
                .build_extract_value(args[0].into_struct_value(), 0, "rw_id")?
                .into_int_value()
        } else {
            to_i64(codegen_ctx, args[0])?
        };
        let fn_val = get_or_declare_salivo_rwlock_try_write(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(fn_val, &[handle.into()], "try_write_res")?;
        let res_val = res_call
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();
        let i64_type = codegen_ctx.context.i64_type();
        let bool_val = codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::NE,
            res_val,
            i64_type.const_zero(),
            "can_write",
        )?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, bool_val.into());
        }
        return Ok(Some(bool_val.into()));
    }

    if callee == "rwlock_write" {
        let handle = if args[0].is_struct_value() {
            codegen_ctx
                .builder
                .build_extract_value(args[0].into_struct_value(), 0, "rw_id")?
                .into_int_value()
        } else {
            to_i64(codegen_ctx, args[0])?
        };
        let fn_val = get_or_declare_salivo_rwlock_write(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(fn_val, &[handle.into()], "rwlock_write_res")?;
        let i64_type = codegen_ctx.context.i64_type();
        let guard_struct_type = codegen_ctx.context.struct_type(&[i64_type.into()], false);
        let mut guard_val = guard_struct_type.get_undef();
        guard_val = codegen_ctx
            .builder
            .build_insert_value(guard_val, handle, 0, "guard_with_id")?
            .into_struct_value();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, guard_val.into());
        }
        return Ok(Some(guard_val.into()));
    }

    if callee == "rwlock_unlock_write" {
        let handle = if args[0].is_struct_value() {
            codegen_ctx
                .builder
                .build_extract_value(args[0].into_struct_value(), 0, "rw_id")?
                .into_int_value()
        } else {
            to_i64(codegen_ctx, args[0])?
        };
        let fn_val = get_or_declare_salivo_rwlock_unlock_write(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(fn_val, &[handle.into()], "rwlock_unlock_write_res")?;
        return Ok(None);
    }

    if callee == "rwlock_try_read" {
        let handle = if args[0].is_struct_value() {
            codegen_ctx
                .builder
                .build_extract_value(args[0].into_struct_value(), 0, "rw_id")?
                .into_int_value()
        } else {
            to_i64(codegen_ctx, args[0])?
        };
        let fn_val = get_or_declare_salivo_rwlock_try_read(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(fn_val, &[handle.into()], "try_read_res")?;
        let res_val = res_call
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();
        let i64_type = codegen_ctx.context.i64_type();
        let bool_val = codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::NE,
            res_val,
            i64_type.const_zero(),
            "can_read",
        )?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, bool_val.into());
        }
        return Ok(Some(bool_val.into()));
    }

    if callee == "rwlock_is_write_locked" {
        let handle = if args[0].is_struct_value() {
            codegen_ctx
                .builder
                .build_extract_value(args[0].into_struct_value(), 0, "rw_id")?
                .into_int_value()
        } else {
            to_i64(codegen_ctx, args[0])?
        };
        let fn_val = get_or_declare_salivo_rwlock_is_write_locked(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "is_write_locked_res")?;
        let res_val = res_call
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();
        let i64_type = codegen_ctx.context.i64_type();
        let bool_val = codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::NE,
            res_val,
            i64_type.const_zero(),
            "is_locked",
        )?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, bool_val.into());
        }
        return Ok(Some(bool_val.into()));
    }

    // Condvar intrinsics are handled natively below via salivo_condvar_* functions

    // Mock timer/time/networking intercepts removed - functions execute natively through std library

    if (callee == "salivo_net_listen"
        || callee == "rtnetlisten"
        || callee.ends_with(".rtnetlisten"))
        || callee.ends_with(".salivo_net_listen")
    {
        let port = to_i64(codegen_ctx, args[0])?;
        let listen_fn = get_or_declare_salivo_net_listen(codegen_ctx);
        let fd_call = codegen_ctx
            .builder
            .build_call(listen_fn, &[port.into()], "fd_res")?;
        let fd_val = fd_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, fd_val);
        }
        return Ok(Some(fd_val));
    }

    if (callee == "salivo_net_connect"
        || callee == "rtnetconnect"
        || callee.ends_with(".rtnetconnect"))
        || callee.ends_with(".salivo_net_connect")
    {
        let port = to_i64(codegen_ctx, args[0])?;
        let connect_fn = get_or_declare_salivo_net_connect(codegen_ctx);
        let fd_call = codegen_ctx
            .builder
            .build_call(connect_fn, &[port.into()], "fd_res")?;
        let fd_val = fd_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, fd_val);
        }
        return Ok(Some(fd_val));
    }

    if (callee == "salivo_net_listen_addr"
        || callee == "rtnetlistenaddr"
        || callee.ends_with(".rtnetlistenaddr"))
        || callee.ends_with(".salivo_net_listen_addr")
    {
        let ip_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let port = to_i64(codegen_ctx, args[1])?;
        let listen_fn = get_or_declare_salivo_net_listen_addr(codegen_ctx);
        let fd_call =
            codegen_ctx
                .builder
                .build_call(listen_fn, &[ip_ptr.into(), port.into()], "fd_res")?;
        let fd_val = fd_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, fd_val);
        }
        return Ok(Some(fd_val));
    }

    if (callee == "salivo_net_connect_addr"
        || callee == "rtnetconnectaddr"
        || callee.ends_with(".rtnetconnectaddr"))
        || callee.ends_with(".salivo_net_connect_addr")
    {
        let ip_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let port = to_i64(codegen_ctx, args[1])?;
        let connect_fn = get_or_declare_salivo_net_connect_addr(codegen_ctx);
        let fd_call =
            codegen_ctx
                .builder
                .build_call(connect_fn, &[ip_ptr.into(), port.into()], "fd_res")?;
        let fd_val = fd_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, fd_val);
        }
        return Ok(Some(fd_val));
    }

    if (callee == "salivo_thread_spawn"
        || callee == "rtthreadspawn"
        || callee.ends_with(".rtthreadspawn"))
        || callee.ends_with(".salivo_thread_spawn")
    {
        let fn_arg = to_i64(codegen_ctx, args[0])?;
        let val_arg = to_i64(codegen_ctx, args[1])?;
        let spawn_fn = get_or_declare_salivo_thread_spawn(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            spawn_fn,
            &[fn_arg.into(), val_arg.into()],
            "thread_spawn_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_thread_join"
        || callee == "rtthreadjoin"
        || callee.ends_with(".rtthreadjoin"))
        || callee.ends_with(".salivo_thread_join")
    {
        let thread_id = to_i64(codegen_ctx, args[0])?;
        let join_fn = get_or_declare_salivo_thread_join(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(join_fn, &[thread_id.into()], "thread_join_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_thread_current_id"
        || callee == "rtthreadcurrentid"
        || callee.ends_with(".rtthreadcurrentid"))
        || callee.ends_with(".salivo_thread_current_id")
    {
        let cur_fn = get_or_declare_salivo_thread_current_id(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(cur_fn, &[], "thread_current_id_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_thread_yield"
        || callee == "rtthreadyield"
        || callee.ends_with(".rtthreadyield"))
        || callee.ends_with(".salivo_thread_yield")
    {
        let yield_fn = get_or_declare_salivo_thread_yield(codegen_ctx);
        codegen_ctx.builder.build_call(yield_fn, &[], "")?;
        return Ok(None);
    }

    if (callee == "salivo_thread_sleep_ms"
        || callee == "rtthreadsleep"
        || callee.ends_with(".rtthreadsleep"))
        || callee.ends_with(".salivo_thread_sleep_ms")
    {
        let ms = to_i64(codegen_ctx, args[0])?;
        let sleep_fn = get_or_declare_salivo_thread_sleep_ms(codegen_ctx);
        codegen_ctx.builder.build_call(sleep_fn, &[ms.into()], "")?;
        return Ok(None);
    }

    if (callee == "salivo_net_resolve"
        || callee == "rtnetresolve"
        || callee.ends_with(".rtnetresolve"))
        || callee.ends_with(".salivo_net_resolve")
    {
        let domain_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let resolve_fn = get_or_declare_salivo_net_resolve(codegen_ctx);
        let resolve_call =
            codegen_ctx
                .builder
                .build_call(resolve_fn, &[domain_ptr.into()], "resolve_res")?;
        let ip_ptr = resolve_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, ip_ptr);
        }
        return Ok(Some(ip_ptr));
    }

    if (callee == "salivo_net_reverse_lookup"
        || callee == "rtnetreverselookup"
        || callee.ends_with(".rtnetreverselookup"))
        || callee.ends_with(".salivo_net_reverse_lookup")
    {
        let ip_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let reverse_fn = get_or_declare_salivo_net_reverse_lookup(codegen_ctx);
        let reverse_call =
            codegen_ctx
                .builder
                .build_call(reverse_fn, &[ip_ptr.into()], "reverse_res")?;
        let host_ptr = reverse_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, host_ptr);
        }
        return Ok(Some(host_ptr));
    }

    if (callee == "salivo_c_file_open"
        || callee == "rtcfileopen"
        || callee.ends_with(".rtcfileopen"))
        || callee.ends_with(".salivo_c_file_open")
    {
        let path_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let mode_ptr = to_i8_ptr(codegen_ctx, args[1])?;
        let file_open_fn = get_or_declare_salivo_c_file_open(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            file_open_fn,
            &[path_ptr.into(), mode_ptr.into()],
            "handle_res",
        )?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_file_close"
        || callee == "rtcfileclose"
        || callee.ends_with(".rtcfileclose"))
        || callee.ends_with(".salivo_c_file_close")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let file_close_fn = get_or_declare_salivo_c_file_close(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(file_close_fn, &[handle.into()], "close_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_file_copy"
        || callee == "rtcfilecopy"
        || callee.ends_with(".rtcfilecopy"))
        || callee.ends_with(".salivo_c_file_copy")
    {
        let src_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let dest_ptr = to_i8_ptr(codegen_ctx, args[1])?;
        let copy_fn = get_or_declare_salivo_c_file_copy(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            copy_fn,
            &[src_ptr.into(), dest_ptr.into()],
            "copy_res",
        )?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if callee == "rtsplitirmodule" || callee.ends_with(".rtsplitirmodule") {
        let path_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let parts = to_i64(codegen_ctx, args[1])?;
        let f = get_or_declare_ptr_i64_runtime_fn(codegen_ctx, "salivo_split_ir_module", 1);
        let res =
            codegen_ctx
                .builder
                .build_call(f, &[path_ptr.into(), parts.into()], "split_res")?;
        let res_val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if callee == "rtrunparallel" || callee.ends_with(".rtrunparallel") {
        let cmds_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let f = get_or_declare_ptr_i64_runtime_fn(codegen_ctx, "salivo_run_parallel", 0);
        let res = codegen_ctx
            .builder
            .build_call(f, &[cmds_ptr.into()], "par_res")?;
        let res_val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_system" || callee == "rtsystem" || callee.ends_with(".rtsystem"))
        || callee.ends_with(".salivo_system")
    {
        let cmd_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let sys_fn = get_or_declare_salivo_system(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(sys_fn, &[cmd_ptr.into()], "sys_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_file_read"
        || callee == "rtcfileread"
        || callee.ends_with(".rtcfileread"))
        || callee.ends_with(".salivo_c_file_read")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let buf_ptr = to_i8_ptr(codegen_ctx, args[1])?;
        let max_bytes = to_i64(codegen_ctx, args[2])?;
        let file_read_fn = get_or_declare_salivo_c_file_read(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            file_read_fn,
            &[handle.into(), buf_ptr.into(), max_bytes.into()],
            "read_res",
        )?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_file_read_string"
        || callee == "rtcfilereadstring"
        || callee.ends_with(".rtcfilereadstring"))
        || callee.ends_with(".salivo_c_file_read_string")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let read_str_fn = get_or_declare_salivo_c_file_read_string(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(read_str_fn, &[handle.into()], "read_str_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_dir_list_string"
        || callee == "rtcdirliststring"
        || callee.ends_with(".rtcdirliststring"))
        || callee.ends_with(".salivo_c_dir_list_string")
    {
        let path_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let dir_str_fn = get_or_declare_salivo_c_dir_list_string(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(dir_str_fn, &[path_ptr.into()], "dir_str_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_dir_exists"
        || callee == "rtcdirexists"
        || callee.ends_with(".rtcdirexists"))
        || callee.ends_with(".salivo_c_dir_exists")
    {
        let path_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_c_dir_exists(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[path_ptr.into()], "dir_exists_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_dir_create"
        || callee == "rtcdircreate"
        || callee.ends_with(".rtcdircreate"))
        || callee.ends_with(".salivo_c_dir_create")
    {
        let path_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_c_dir_create(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[path_ptr.into()], "dir_create_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_dir_remove"
        || callee == "rtcdirremove"
        || callee.ends_with(".rtcdirremove"))
        || callee.ends_with(".salivo_c_dir_remove")
    {
        let path_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_c_dir_remove(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[path_ptr.into()], "dir_remove_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_dir_list" || callee == "rtcdirlist" || callee.ends_with(".rtcdirlist"))
        || callee.ends_with(".salivo_c_dir_list")
    {
        let path_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_c_dir_list(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[path_ptr.into()], "dir_list_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_file_remove"
        || callee == "rtcfileremove"
        || callee.ends_with(".rtcfileremove"))
        || callee.ends_with(".salivo_c_file_remove")
    {
        let path_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_c_file_remove(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[path_ptr.into()], "file_remove_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_file_is_open"
        || callee == "rtcfileisopen"
        || callee.ends_with(".rtcfileisopen"))
        || callee.ends_with(".salivo_c_file_is_open")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let is_open_fn = get_or_declare_salivo_c_file_is_open(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(is_open_fn, &[handle.into()], "is_open_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_mutex_create"
        || callee == "rtmutexcreate"
        || callee.ends_with(".rtmutexcreate"))
        || callee.ends_with(".salivo_mutex_create")
    {
        let fn_val = get_or_declare_salivo_mutex_create(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(fn_val, &[], "mutex_create_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_mutex_lock"
        || callee == "rtmutexlock"
        || callee.ends_with(".rtmutexlock"))
        || callee.ends_with(".salivo_mutex_lock")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_mutex_lock(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "mutex_lock_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_mutex_try_lock"
        || callee == "rtmutextrylock"
        || callee.ends_with(".rtmutextrylock"))
        || callee.ends_with(".salivo_mutex_try_lock")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_mutex_try_lock(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "mutex_try_lock_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_mutex_unlock"
        || callee == "rtmutexunlock"
        || callee.ends_with(".rtmutexunlock"))
        || callee.ends_with(".salivo_mutex_unlock")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_mutex_unlock(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "mutex_unlock_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_mutex_is_locked"
        || callee == "rtmutexislocked"
        || callee.ends_with(".rtmutexislocked"))
        || callee.ends_with(".salivo_mutex_is_locked")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_mutex_is_locked(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "mutex_is_locked_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_mutex_owner"
        || callee == "rtmutexowner"
        || callee.ends_with(".rtmutexowner"))
        || callee.ends_with(".salivo_mutex_owner")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let owner_fn = get_or_declare_salivo_mutex_owner(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(owner_fn, &[handle.into()], "owner_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_rwlock_create"
        || callee == "rtrwlockcreate"
        || callee.ends_with(".rtrwlockcreate"))
        || callee.ends_with(".salivo_rwlock_create")
    {
        let fn_val = get_or_declare_salivo_rwlock_create(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(fn_val, &[], "rwlock_create_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_rwlock_read"
        || callee == "rtrwlockread"
        || callee.ends_with(".rtrwlockread"))
        || callee.ends_with(".salivo_rwlock_read")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_read(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "rwlock_read_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_rwlock_try_read"
        || callee == "rtrwlocktryread"
        || callee.ends_with(".rtrwlocktryread"))
        || callee.ends_with(".salivo_rwlock_try_read")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_try_read(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "rwlock_try_read_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_rwlock_write"
        || callee == "rtrwlockwrite"
        || callee.ends_with(".rtrwlockwrite"))
        || callee.ends_with(".salivo_rwlock_write")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_write(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "rwlock_write_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_rwlock_try_write"
        || callee == "rtrwlocktrywrite"
        || callee.ends_with(".rtrwlocktrywrite"))
        || callee.ends_with(".salivo_rwlock_try_write")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_try_write(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "rwlock_try_write_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_rwlock_unlock_read"
        || callee == "rtrwlockunlockread"
        || callee.ends_with(".rtrwlockunlockread"))
        || callee.ends_with(".salivo_rwlock_unlock_read")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_unlock_read(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "rwlock_unlock_read_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_rwlock_unlock_write"
        || callee == "rtrwlockunlockwrite"
        || callee.ends_with(".rtrwlockunlockwrite"))
        || callee.ends_with(".salivo_rwlock_unlock_write")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_unlock_write(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "rwlock_unlock_write_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_rwlock_reader_count"
        || callee == "rtrwlockreadercount"
        || callee.ends_with(".rtrwlockreadercount"))
        || callee.ends_with(".salivo_rwlock_reader_count")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_reader_count(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "rwlock_reader_count_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_rwlock_is_write_locked"
        || callee == "rtrwlockiswritelocked"
        || callee.ends_with(".rtrwlockiswritelocked"))
        || callee.ends_with(".salivo_rwlock_is_write_locked")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_is_write_locked(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            fn_val,
            &[handle.into()],
            "rwlock_is_write_locked_res",
        )?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_file_write"
        || callee == "rtcfilewrite"
        || callee.ends_with(".rtcfilewrite"))
        || callee.ends_with(".salivo_c_file_write")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let buf_ptr = to_i8_ptr(codegen_ctx, args[1])?;
        let count_bytes = to_i64(codegen_ctx, args[2])?;
        let file_write_fn = get_or_declare_salivo_c_file_write(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            file_write_fn,
            &[handle.into(), buf_ptr.into(), count_bytes.into()],
            "write_res",
        )?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_file_write_buf"
        || callee == "rtcfilewritebuf"
        || callee.ends_with(".rtcfilewritebuf"))
        || callee.ends_with(".salivo_c_file_write_buf")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let buf_addr = to_i64(codegen_ctx, args[1])?;
        let count_bytes = to_i64(codegen_ctx, args[2])?;
        let file_write_buf_fn = get_or_declare_salivo_c_file_write_buf(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            file_write_buf_fn,
            &[handle.into(), buf_addr.into(), count_bytes.into()],
            "write_buf_res",
        )?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_file_flush"
        || callee == "rtcfileflush"
        || callee.ends_with(".rtcfileflush"))
        || callee.ends_with(".salivo_c_file_flush")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let flush_fn = get_or_declare_salivo_c_file_flush(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(flush_fn, &[handle.into()], "flush_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_dir_change_directory"
        || callee == "rtcdirchangedirectory"
        || callee.ends_with(".rtcdirchangedirectory"))
        || callee.ends_with(".salivo_c_dir_change_directory")
    {
        let path_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let chdir_fn = get_or_declare_salivo_c_dir_change_directory(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(chdir_fn, &[path_ptr.into()], "chdir_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_c_file_size"
        || callee == "rtcfilesize"
        || callee.ends_with(".rtcfilesize"))
        || callee.ends_with(".salivo_c_file_size")
    {
        let path_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let size_fn = get_or_declare_salivo_c_file_size(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(size_fn, &[path_ptr.into()], "size_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_clock_nanos"
        || callee == "rtclocknanos"
        || callee.ends_with(".rtclocknanos"))
        || callee.ends_with(".salivo_clock_nanos")
    {
        let clock_fn = get_or_declare_salivo_clock_nanos(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(clock_fn, &[], "clock_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_sleep_nanos"
        || callee == "rtsleepnanos"
        || callee.ends_with(".rtsleepnanos"))
        || callee.ends_with(".salivo_sleep_nanos")
    {
        let nanos = to_i64(codegen_ctx, args[0])?;
        let sleep_fn = get_or_declare_salivo_sleep_nanos(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(sleep_fn, &[nanos.into()], "")?;
        return Ok(None);
    }

    if (callee == "salivo_process_cwd"
        || callee == "rtprocesscwd"
        || callee.ends_with(".rtprocesscwd"))
        || callee.ends_with(".salivo_process_cwd")
    {
        let cwd_fn = get_or_declare_salivo_process_cwd(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(cwd_fn, &[], "cwd_res")?;
        let res_val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_val);
        }
        return Ok(Some(res_val));
    }

    if (callee == "salivo_net_accept"
        || callee == "rtnetaccept"
        || callee.ends_with(".rtnetaccept"))
        || callee.ends_with(".salivo_net_accept")
    {
        let listener_fd = to_i64(codegen_ctx, args[0])?;
        let accept_fn = get_or_declare_salivo_net_accept(codegen_ctx);
        let fd_call =
            codegen_ctx
                .builder
                .build_call(accept_fn, &[listener_fd.into()], "client_fd_res")?;
        let fd_val = fd_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, fd_val);
        }
        return Ok(Some(fd_val));
    }

    if (callee == "salivo_net_get_peer_ip"
        || callee == "rtnetgetpeerip"
        || callee.ends_with(".rtnetgetpeerip"))
        || callee.ends_with(".salivo_net_get_peer_ip")
    {
        let fd = to_i64(codegen_ctx, args[0])?;
        let get_ip_fn = get_or_declare_salivo_net_get_peer_ip(codegen_ctx);
        let ip_call = codegen_ctx
            .builder
            .build_call(get_ip_fn, &[fd.into()], "peer_ip_res")?;
        let ip_val = ip_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, ip_val);
        }
        return Ok(Some(ip_val));
    }

    if (callee == "salivo_net_get_peer_port"
        || callee == "rtnetgetpeerport"
        || callee.ends_with(".rtnetgetpeerport"))
        || callee.ends_with(".salivo_net_get_peer_port")
    {
        let fd = to_i64(codegen_ctx, args[0])?;
        let get_port_fn = get_or_declare_salivo_net_get_peer_port(codegen_ctx);
        let port_call =
            codegen_ctx
                .builder
                .build_call(get_port_fn, &[fd.into()], "peer_port_res")?;
        let port_val = port_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, port_val);
        }
        return Ok(Some(port_val));
    }

    if (callee == "salivo_net_send" || callee == "rtnetsend" || callee.ends_with(".rtnetsend"))
        || callee.ends_with(".salivo_net_send")
    {
        let fd = to_i64(codegen_ctx, args[0])?;
        let data_ptr = to_i8_ptr(codegen_ctx, args[1])?;
        let send_fn = get_or_declare_salivo_net_send(codegen_ctx);
        let sent_call =
            codegen_ctx
                .builder
                .build_call(send_fn, &[fd.into(), data_ptr.into()], "sent_res")?;
        let sent_val = sent_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, sent_val);
        }
        return Ok(Some(sent_val));
    }

    if (callee == "salivo_net_recv" || callee == "rtnetrecv" || callee.ends_with(".rtnetrecv"))
        || callee.ends_with(".salivo_net_recv")
    {
        let fd = to_i64(codegen_ctx, args[0])?;
        let max_bytes = to_i64(codegen_ctx, args[1])?;
        let recv_fn = get_or_declare_salivo_net_recv(codegen_ctx);
        let recv_call =
            codegen_ctx
                .builder
                .build_call(recv_fn, &[fd.into(), max_bytes.into()], "recv_res")?;
        let recv_val = recv_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, recv_val);
        }
        return Ok(Some(recv_val));
    }

    if (callee == "salivo_net_close" || callee == "rtnetclose" || callee.ends_with(".rtnetclose"))
        || callee.ends_with(".salivo_net_close")
    {
        let fd = to_i64(codegen_ctx, args[0])?;
        let close_fn = get_or_declare_salivo_net_close(codegen_ctx);
        let close_call = codegen_ctx
            .builder
            .build_call(close_fn, &[fd.into()], "close_res")?;
        let close_val = close_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, close_val);
        }
        return Ok(Some(close_val));
    }

    if (callee == "salivo_sqlite_open"
        || callee == "rtsqliteopen"
        || callee.ends_with(".rtsqliteopen"))
        || callee.ends_with(".salivo_sqlite_open")
    {
        let path_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let open_fn = get_or_declare_salivo_sqlite_open(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(open_fn, &[path_ptr.into()], "open_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_close"
        || callee == "rtsqliteclose"
        || callee.ends_with(".rtsqliteclose"))
        || callee.ends_with(".salivo_sqlite_close")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let close_fn = get_or_declare_salivo_sqlite_close(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(close_fn, &[handle.into()], "close_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_execute"
        || callee == "rtsqliteexecute"
        || callee.ends_with(".rtsqliteexecute"))
        || callee.ends_with(".salivo_sqlite_execute")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let sql_ptr = to_i8_ptr(codegen_ctx, args[1])?;
        let exec_fn = get_or_declare_salivo_sqlite_execute(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            exec_fn,
            &[handle.into(), sql_ptr.into()],
            "exec_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_query_json"
        || callee == "rtsqlitequeryjson"
        || callee.ends_with(".rtsqlitequeryjson"))
        || callee.ends_with(".salivo_sqlite_query_json")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let sql_ptr = to_i8_ptr(codegen_ctx, args[1])?;
        let q_fn = get_or_declare_salivo_sqlite_query_json(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            q_fn,
            &[handle.into(), sql_ptr.into()],
            "query_json_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_prepare"
        || callee == "rtsqliteprepare"
        || callee.ends_with(".rtsqliteprepare"))
        || callee.ends_with(".salivo_sqlite_prepare")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let sql_ptr = to_i8_ptr(codegen_ctx, args[1])?;
        let prep_fn = get_or_declare_salivo_sqlite_prepare(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            prep_fn,
            &[handle.into(), sql_ptr.into()],
            "prep_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_step"
        || callee == "rtsqlitestep"
        || callee.ends_with(".rtsqlitestep"))
        || callee.ends_with(".salivo_sqlite_step")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let step_fn = get_or_declare_salivo_sqlite_step(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(step_fn, &[handle.into()], "step_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_column_count"
        || callee == "rtsqlitecolumncount"
        || callee.ends_with(".rtsqlitecolumncount"))
        || callee.ends_with(".salivo_sqlite_column_count")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let cc_fn = get_or_declare_salivo_sqlite_column_count(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(cc_fn, &[handle.into()], "cc_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_column_name"
        || callee == "rtsqlitecolumnname"
        || callee.ends_with(".rtsqlitecolumnname"))
        || callee.ends_with(".salivo_sqlite_column_name")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let idx = to_i64(codegen_ctx, args[1])?;
        let cn_fn = get_or_declare_salivo_sqlite_column_name(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(cn_fn, &[handle.into(), idx.into()], "cn_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_column_text"
        || callee == "rtsqlitecolumntext"
        || callee.ends_with(".rtsqlitecolumntext"))
        || callee.ends_with(".salivo_sqlite_column_text")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let idx = to_i64(codegen_ctx, args[1])?;
        let ct_fn = get_or_declare_salivo_sqlite_column_text(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(ct_fn, &[handle.into(), idx.into()], "ct_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_column_int"
        || callee == "rtsqlitecolumnint"
        || callee.ends_with(".rtsqlitecolumnint"))
        || callee.ends_with(".salivo_sqlite_column_int")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let idx = to_i64(codegen_ctx, args[1])?;
        let ci_fn = get_or_declare_salivo_sqlite_column_int(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(ci_fn, &[handle.into(), idx.into()], "ci_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_rows_affected"
        || callee == "rtsqliterowsaffected"
        || callee.ends_with(".rtsqliterowsaffected"))
        || callee.ends_with(".salivo_sqlite_rows_affected")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let ra_fn = get_or_declare_salivo_sqlite_rows_affected(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(ra_fn, &[handle.into()], "ra_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_last_insert_id"
        || callee == "rtsqlitelastinsertid"
        || callee.ends_with(".rtsqlitelastinsertid"))
        || callee.ends_with(".salivo_sqlite_last_insert_id")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let li_fn = get_or_declare_salivo_sqlite_last_insert_id(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(li_fn, &[handle.into()], "li_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_begin"
        || callee == "rtsqlitebegin"
        || callee.ends_with(".rtsqlitebegin"))
        || callee.ends_with(".salivo_sqlite_begin")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let bg_fn = get_or_declare_salivo_sqlite_begin(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(bg_fn, &[handle.into()], "bg_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_commit"
        || callee == "rtsqlitecommit"
        || callee.ends_with(".rtsqlitecommit"))
        || callee.ends_with(".salivo_sqlite_commit")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let cm_fn = get_or_declare_salivo_sqlite_commit(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(cm_fn, &[handle.into()], "cm_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_rollback"
        || callee == "rtsqliterollback"
        || callee.ends_with(".rtsqliterollback"))
        || callee.ends_with(".salivo_sqlite_rollback")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let rb_fn = get_or_declare_salivo_sqlite_rollback(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(rb_fn, &[handle.into()], "rb_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sqlite_finalize"
        || callee == "rtsqlitefinalize"
        || callee.ends_with(".rtsqlitefinalize"))
        || callee.ends_with(".salivo_sqlite_finalize")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fin_fn = get_or_declare_salivo_sqlite_finalize(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(fin_fn, &[handle.into()], "fin_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    // A user function that shadows `allocate` (other arity or a non-integer result) is called normally
    let matches_alloc_contract = args.len() == 2
        && !matches!(target_type, Some(t) if !matches!(t, salivo_semantic::types::SemanticType::Int | salivo_semantic::types::SemanticType::Long));
    if (callee == "salivo_alloc" || callee == "rtalloc" || callee.ends_with(".rtalloc"))
        || callee.ends_with(".salivo_alloc")
        || ((callee.ends_with(".allocate") || callee == "allocate") && matches_alloc_contract)
    {
        let size = to_i64(codegen_ctx, args[0])?;
        let is_stack = if let Some(target_id) = target {
            if codegen_ctx.non_escaping_vars.contains(&target_id) {
                if let Some(const_val) = size.get_zero_extended_constant() {
                    const_val > 0 && const_val <= 65536
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        if is_stack {
            let i8_type = codegen_ctx.context.i8_type();
            let current_bb = codegen_ctx.builder.get_insert_block().unwrap();
            let llvm_func = current_bb.get_parent().unwrap();
            let entry_bb = llvm_func.get_first_basic_block().unwrap();
            let alloc_builder = codegen_ctx.context.create_builder();
            if let Some(inst) = entry_bb.get_first_instruction() {
                alloc_builder.position_before(&inst);
            } else {
                alloc_builder.position_at_end(entry_bb);
            }
            let stack_ptr = alloc_builder.build_array_alloca(
                i8_type,
                size,
                &format!("stack_var{}", target.unwrap().0),
            )?;
            let ptr_as_int = codegen_ctx.builder.build_ptr_to_int(
                stack_ptr,
                codegen_ctx.context.i64_type(),
                "stack_addr",
            )?;
            let val = ptr_as_int.into();
            if let Some(target_id) = target {
                codegen_ctx.value_cache.insert(target_id, val);
            }
            return Ok(Some(val));
        }

        let align = if args.len() > 1 {
            to_i64(codegen_ctx, args[1])?
        } else {
            codegen_ctx.context.i64_type().const_int(8, false)
        };
        let alloc_fn = get_or_declare_salivo_alloc(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(alloc_fn, &[size.into(), align.into()], "alloc_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_alloc_zeroed"
        || callee == "rtalloczeroed"
        || callee.ends_with(".rtalloczeroed"))
        || callee.ends_with(".salivo_alloc_zeroed")
        || callee.ends_with(".allocate_zeroed")
        || callee == "allocate_zeroed"
    {
        let size = to_i64(codegen_ctx, args[0])?;
        let is_stack = if let Some(target_id) = target {
            if codegen_ctx.non_escaping_vars.contains(&target_id) {
                if let Some(const_val) = size.get_zero_extended_constant() {
                    const_val > 0 && const_val <= 65536
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        if is_stack {
            let i8_type = codegen_ctx.context.i8_type();
            let current_bb = codegen_ctx.builder.get_insert_block().unwrap();
            let llvm_func = current_bb.get_parent().unwrap();
            let entry_bb = llvm_func.get_first_basic_block().unwrap();
            let alloc_builder = codegen_ctx.context.create_builder();
            if let Some(inst) = entry_bb.get_first_instruction() {
                alloc_builder.position_before(&inst);
            } else {
                alloc_builder.position_at_end(entry_bb);
            }
            let stack_ptr = alloc_builder.build_array_alloca(
                i8_type,
                size,
                &format!("stack_var{}", target.unwrap().0),
            )?;
            let zero = codegen_ctx.context.i8_type().const_zero();
            let _ = codegen_ctx.builder.build_memset(stack_ptr, 8, zero, size);
            let ptr_as_int = codegen_ctx.builder.build_ptr_to_int(
                stack_ptr,
                codegen_ctx.context.i64_type(),
                "stack_z_addr",
            )?;
            let val = ptr_as_int.into();
            if let Some(target_id) = target {
                codegen_ctx.value_cache.insert(target_id, val);
            }
            return Ok(Some(val));
        }

        let align = if args.len() > 1 {
            to_i64(codegen_ctx, args[1])?
        } else {
            codegen_ctx.context.i64_type().const_int(8, false)
        };
        let alloc_z_fn = get_or_declare_salivo_alloc_zeroed(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            alloc_z_fn,
            &[size.into(), align.into()],
            "alloc_z_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_deallocate"
        || callee == "rtdeallocate"
        || callee.ends_with(".rtdeallocate"))
        || callee.ends_with(".salivo_deallocate")
        || callee.ends_with(".deallocate")
        || callee == "deallocate"
    {
        let addr = to_i64(codegen_ctx, args[0])?;
        let size = if args.len() > 1 {
            to_i64(codegen_ctx, args[1])?
        } else {
            codegen_ctx.context.i64_type().const_int(0, false)
        };
        let align = if args.len() > 2 {
            to_i64(codegen_ctx, args[2])?
        } else {
            codegen_ctx.context.i64_type().const_int(8, false)
        };
        let dealloc_fn = get_or_declare_salivo_deallocate(codegen_ctx);
        codegen_ctx.builder.build_call(
            dealloc_fn,
            &[addr.into(), size.into(), align.into()],
            "",
        )?;
        return Ok(None);
    }

    if (callee == "salivo_reallocate"
        || callee == "rtreallocate"
        || callee.ends_with(".rtreallocate"))
        || callee.ends_with(".salivo_reallocate")
        || callee.ends_with(".reallocate")
        || callee == "reallocate"
    {
        let addr = to_i64(codegen_ctx, args[0])?;
        let old_size = to_i64(codegen_ctx, args[1])?;
        let new_size = to_i64(codegen_ctx, args[2])?;
        let align = to_i64(codegen_ctx, args[3])?;
        let realloc_fn = get_or_declare_salivo_reallocate(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            realloc_fn,
            &[addr.into(), old_size.into(), new_size.into(), align.into()],
            "realloc_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if ((callee == "salivo_mem_read_byte"
        || callee == "rtmemreadbyte"
        || callee.ends_with(".rtmemreadbyte"))
        || callee.ends_with(".salivo_mem_read_byte")
        || callee.ends_with(".read_byte")
        || callee == "read_byte"
        || callee == "readbyte"
        || callee.ends_with(".readbyte")
        || callee == "readByte"
        || callee.ends_with(".readByte"))
        && args.len() >= 2
    {
        let addr = to_i64(codegen_ctx, args[0])?;
        let offset = to_i64(codegen_ctx, args[1])?;
        let i8_ptr_type = codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::from(0));
        let base_ptr = codegen_ctx
            .builder
            .build_int_to_ptr(addr, i8_ptr_type, "byte_base_ptr")?;
        let ptr = unsafe {
            codegen_ctx.builder.build_in_bounds_gep(
                codegen_ctx.context.i8_type(),
                base_ptr,
                &[offset],
                "byte_ptr",
            )?
        };
        let val_i8 =
            codegen_ctx
                .builder
                .build_load(codegen_ctx.context.i8_type(), ptr, "byte_val")?;
        let val = codegen_ctx.builder.build_int_z_extend(
            val_i8.into_int_value(),
            codegen_ctx.context.i64_type(),
            "byte_i64",
        )?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val.into());
        }
        return Ok(Some(val.into()));
    }

    if ((callee == "salivo_mem_write_byte"
        || callee == "rtmemwritebyte"
        || callee.ends_with(".rtmemwritebyte"))
        || callee.ends_with(".salivo_mem_write_byte")
        || callee.ends_with(".write_byte")
        || callee == "write_byte"
        || callee == "writebyte"
        || callee.ends_with(".writebyte")
        || callee == "writeByte"
        || callee.ends_with(".writeByte"))
        && args.len() >= 3
    {
        let addr = to_i64(codegen_ctx, args[0])?;
        let offset = to_i64(codegen_ctx, args[1])?;
        let val_arg = to_i64(codegen_ctx, args[2])?;
        let i8_ptr_type = codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::from(0));
        let base_ptr = codegen_ctx
            .builder
            .build_int_to_ptr(addr, i8_ptr_type, "byte_base_ptr")?;
        let ptr = unsafe {
            codegen_ctx.builder.build_in_bounds_gep(
                codegen_ctx.context.i8_type(),
                base_ptr,
                &[offset],
                "byte_ptr",
            )?
        };
        let val_i8 = codegen_ctx.builder.build_int_truncate(
            val_arg,
            codegen_ctx.context.i8_type(),
            "val_i8",
        )?;
        codegen_ctx.builder.build_store(ptr, val_i8)?;
        return Ok(None);
    }

    if args.len() >= 3
        && (callee == "rtmemcopy"
            || callee.ends_with(".rtmemcopy")
            || callee == "copy"
            || callee.ends_with(".copy"))
    {
        let src = to_i64(codegen_ctx, args[0])?;
        let dest = to_i64(codegen_ctx, args[1])?;
        let count = to_i64(codegen_ctx, args[2])?;
        let copy_fn = get_or_declare_salivo_mem_copy(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(copy_fn, &[src.into(), dest.into(), count.into()], "")?;
        return Ok(None);
    }

    if args.len() >= 3
        && (callee == "rtmemmove"
            || callee.ends_with(".rtmemmove")
            || callee == "move_bytes"
            || callee.ends_with(".move_bytes")
            || callee == "move"
            || callee.ends_with(".move"))
    {
        let src = to_i64(codegen_ctx, args[0])?;
        let dest = to_i64(codegen_ctx, args[1])?;
        let count = to_i64(codegen_ctx, args[2])?;
        let move_fn = get_or_declare_salivo_mem_move(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(move_fn, &[src.into(), dest.into(), count.into()], "")?;
        return Ok(None);
    }

    if args.len() >= 3
        && (callee == "rtmemfill"
            || callee.ends_with(".rtmemfill")
            || callee == "fill"
            || callee.ends_with(".fill")
            || callee == "memFill"
            || callee.ends_with(".memFill"))
    {
        let dest = to_i64(codegen_ctx, args[0])?;
        let val = to_i64(codegen_ctx, args[1])?;
        let count = to_i64(codegen_ctx, args[2])?;
        let fill_fn = get_or_declare_salivo_mem_fill(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(fill_fn, &[dest.into(), val.into(), count.into()], "")?;
        return Ok(None);
    }

    if (callee == "salivo_random_int"
        || callee == "rtrandomint"
        || callee.ends_with(".rtrandomint"))
        || callee.ends_with(".salivo_random_int")
    {
        let rand_fn = get_or_declare_salivo_random_int(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(rand_fn, &[], "rand_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_spawn_fn"
        || callee == "rttaskspawnfn"
        || callee.ends_with(".rttaskspawnfn"))
        || callee.ends_with(".salivo_task_spawn_fn")
    {
        let fn_arg = to_i64(codegen_ctx, args[0])?;
        let val_arg = to_i64(codegen_ctx, args[1])?;
        let spawn_fn = get_or_declare_salivo_task_spawn_fn(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            spawn_fn,
            &[fn_arg.into(), val_arg.into()],
            "spawn_fn_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_fail" || callee == "rttaskfail" || callee.ends_with(".rttaskfail"))
        || callee.ends_with(".salivo_task_fail")
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let msg_val = to_i8_ptr(codegen_ctx, args[1])?;
        let fail_fn = get_or_declare_salivo_task_fail(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(fail_fn, &[tid.into(), msg_val.into()], "fail_res")?;
        return Ok(None);
    }

    if (callee == "salivo_task_is_failed"
        || callee == "rttaskisfailed"
        || callee.ends_with(".rttaskisfailed"))
        || callee.ends_with(".salivo_task_is_failed")
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let is_failed_fn = get_or_declare_salivo_task_is_failed(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(is_failed_fn, &[tid.into()], "is_failed_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_spawn_val"
        || callee == "rttaskspawnval"
        || callee.ends_with(".rttaskspawnval"))
        || callee.ends_with(".salivo_task_spawn_val")
    {
        let val_arg = to_i64(codegen_ctx, args[0])?;
        let spawn_fn = get_or_declare_salivo_task_spawn_val(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(spawn_fn, &[val_arg.into()], "spawn_val_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if ((callee == "salivo_task_spawn"
        || callee == "rttaskspawn"
        || callee.ends_with(".rttaskspawn"))
        || callee.ends_with(".salivo_task_spawn"))
        && !((callee == "salivo_task_spawn_val"
            || callee == "rttaskspawnval"
            || callee.ends_with(".rttaskspawnval"))
            || callee.ends_with(".salivo_task_spawn_val"))
        && !((callee == "salivo_task_spawn_fn"
            || callee == "rttaskspawnfn"
            || callee.ends_with(".rttaskspawnfn"))
            || callee.ends_with(".salivo_task_spawn_fn"))
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let spawn_fn = get_or_declare_salivo_task_spawn(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(spawn_fn, &[tid.into()], "spawn_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_enqueue_ready"
        || callee == "rttaskenqueueready"
        || callee.ends_with(".rttaskenqueueready"))
        || callee.ends_with(".salivo_task_enqueue_ready")
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let enq_fn = get_or_declare_salivo_task_enqueue_ready(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(enq_fn, &[tid.into()], "enq_res")?;
        return Ok(None);
    }

    if (callee == "salivo_task_dequeue_ready"
        || callee == "rttaskdequeueready"
        || callee.ends_with(".rttaskdequeueready"))
        || callee.ends_with(".salivo_task_dequeue_ready")
    {
        let deq_fn = get_or_declare_salivo_task_dequeue_ready(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(deq_fn, &[], "deq_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_ready_queue_empty"
        || callee == "rttaskreadyqueueempty"
        || callee.ends_with(".rttaskreadyqueueempty"))
        || callee.ends_with(".salivo_task_ready_queue_empty")
    {
        let empty_fn = get_or_declare_salivo_task_ready_queue_empty(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(empty_fn, &[], "empty_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_ready_queue_size"
        || callee == "rttaskreadyqueuesize"
        || callee.ends_with(".rttaskreadyqueuesize"))
        || callee.ends_with(".salivo_task_ready_queue_size")
    {
        let size_fn = get_or_declare_salivo_task_ready_queue_size(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(size_fn, &[], "size_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_get_state"
        || callee == "rttaskgetstate"
        || callee.ends_with(".rttaskgetstate"))
        || callee.ends_with(".salivo_task_get_state")
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let get_state_fn = get_or_declare_salivo_task_get_state(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(get_state_fn, &[tid.into()], "get_state_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_set_state"
        || callee == "rttasksetstate"
        || callee.ends_with(".rttasksetstate"))
        || callee.ends_with(".salivo_task_set_state")
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let st_val = to_i64(codegen_ctx, args[1])?;
        let set_state_fn = get_or_declare_salivo_task_set_state(codegen_ctx);
        codegen_ctx.builder.build_call(
            set_state_fn,
            &[tid.into(), st_val.into()],
            "set_state_res",
        )?;
        return Ok(None);
    }

    if (callee == "salivo_task_destroy"
        || callee == "rttaskdestroy"
        || callee.ends_with(".rttaskdestroy"))
        || callee.ends_with(".salivo_task_destroy")
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let dest_fn = get_or_declare_salivo_task_destroy(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(dest_fn, &[tid.into()], "dest_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_execute"
        || callee == "rttaskexecute"
        || callee.ends_with(".rttaskexecute"))
        || callee.ends_with(".salivo_task_execute")
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let exec_fn = get_or_declare_salivo_task_execute(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(exec_fn, &[tid.into()], "exec_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_get_result"
        || callee == "rttaskgetresult"
        || callee.ends_with(".rttaskgetresult"))
        || callee.ends_with(".salivo_task_get_result")
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let get_res_fn = get_or_declare_salivo_task_get_result(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(get_res_fn, &[tid.into()], "get_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if callee == "poll_task_int" || callee.ends_with(".poll_task_int") {
        let tid_val = extract_task_id_from_arg(codegen_ctx, args[0])?;

        // 1. Check cancellation
        let is_canc_fn = get_or_declare_salivo_task_is_cancelled(codegen_ctx);
        let is_canc_call =
            codegen_ctx
                .builder
                .build_call(is_canc_fn, &[tid_val.into()], "poll_is_canc")?;
        let is_canc_val = is_canc_call
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();

        // 2. Execute task in runtime
        let exec_fn = get_or_declare_salivo_task_execute(codegen_ctx);
        let exec_call = codegen_ctx
            .builder
            .build_call(exec_fn, &[tid_val.into()], "poll_exec")?;
        let exec_val = exec_call
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();

        // 3. Fallback to salivo_task_get_result if exec_val == 0
        let get_res_fn = get_or_declare_salivo_task_get_result(codegen_ctx);
        let get_res_call =
            codegen_ctx
                .builder
                .build_call(get_res_fn, &[tid_val.into()], "poll_get_res")?;
        let get_res_val = get_res_call
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();

        let is_canc_b = codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::NE,
            is_canc_val,
            codegen_ctx.context.i64_type().const_zero(),
            "canc_chk",
        )?;

        let raw_res_val = codegen_ctx
            .builder
            .build_select(
                codegen_ctx.builder.build_int_compare(
                    inkwell::IntPredicate::NE,
                    exec_val,
                    codegen_ctx.context.i64_type().const_zero(),
                    "exec_non_zero",
                )?,
                exec_val,
                get_res_val,
                "raw_res_val",
            )?
            .into_int_value();

        let final_res_val = codegen_ctx
            .builder
            .build_select(
                is_canc_b,
                codegen_ctx.context.i64_type().const_zero(),
                raw_res_val,
                "final_res_val",
            )?
            .into_int_value();

        let set_last_res_fn = get_or_declare_salivo_task_set_last_poll_result(codegen_ctx);
        codegen_ctx.builder.build_call(
            set_last_res_fn,
            &[final_res_val.into()],
            "set_last_poll_res",
        )?;

        // Tag: If cancelled -> tag 1 (Pending). If active -> tag 0 (Ready)
        let tag_val = codegen_ctx
            .builder
            .build_select(
                is_canc_b,
                codegen_ctx.context.i32_type().const_int(1, false), // Tag 1 = Pending
                codegen_ctx.context.i32_type().const_int(0, false), // Tag 0 = Ready
                "poll_tag",
            )?
            .into_int_value();

        let callee_func = codegen_ctx
            .module
            .get_function("poll_task_int")
            .or_else(|| {
                codegen_ctx
                    .module
                    .get_function("salivo.std.task.poll_task_int")
            })
            .or_else(|| codegen_ctx.module.get_function("std_task.poll_task_int"))
            .or_else(|| codegen_ctx.functions.get_by_name("poll_task_int"))
            .or_else(|| {
                codegen_ctx
                    .functions
                    .get_by_name("salivo.std.task.poll_task_int")
            })
            .unwrap();
        let enum_struct_ty = callee_func
            .get_type()
            .get_return_type()
            .unwrap()
            .into_struct_type();

        let alloc_builder = codegen_ctx.context.create_builder();
        let current_bb = codegen_ctx.builder.get_insert_block().unwrap();
        let entry_bb = current_bb
            .get_parent()
            .unwrap()
            .get_first_basic_block()
            .unwrap();
        if let Some(inst) = entry_bb.get_first_instruction() {
            alloc_builder.position_before(&inst);
        } else {
            alloc_builder.position_at_end(entry_bb);
        }
        let enum_alloca = alloc_builder.build_alloca(enum_struct_ty, "enum_alloca")?;

        let tag_ptr =
            codegen_ctx
                .builder
                .build_struct_gep(enum_struct_ty, enum_alloca, 0, "tag_ptr")?;
        codegen_ctx.builder.build_store(tag_ptr, tag_val)?;

        let payload_alloca =
            alloc_builder.build_alloca(codegen_ctx.context.i64_type(), "payload_alloca")?;
        codegen_ctx
            .builder
            .build_store(payload_alloca, final_res_val)?;
        let arr_ptr = codegen_ctx
            .builder
            .build_bitcast(
                payload_alloca,
                codegen_ctx
                    .context
                    .i8_type()
                    .array_type(8)
                    .ptr_type(inkwell::AddressSpace::from(0)),
                "arr_ptr",
            )?
            .into_pointer_value();
        let arr_val = codegen_ctx.builder.build_load(
            codegen_ctx.context.i8_type().array_type(8),
            arr_ptr,
            "arr_val",
        )?;
        let payload_ptr =
            codegen_ctx
                .builder
                .build_struct_gep(enum_struct_ty, enum_alloca, 1, "payload_ptr")?;
        codegen_ctx.builder.build_store(payload_ptr, arr_val)?;

        let loaded_enum =
            codegen_ctx
                .builder
                .build_load(enum_struct_ty, enum_alloca, "loaded_enum")?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, loaded_enum);
        }
        return Ok(Some(loaded_enum));
    }

    if callee == "get_poll_val" || callee.ends_with(".get_poll_val") {
        let last_res_fn = get_or_declare_salivo_task_get_last_poll_result(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(last_res_fn, &[], "last_poll_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_set_result"
        || callee == "rttasksetresult"
        || callee.ends_with(".rttasksetresult"))
        || callee.ends_with(".salivo_task_set_result")
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let val_arg = to_i64(codegen_ctx, args[1])?;
        let set_res_fn = get_or_declare_salivo_task_set_result(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(set_res_fn, &[tid.into(), val_arg.into()], "set_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_cancel"
        || callee == "rttaskcancel"
        || callee.ends_with(".rttaskcancel"))
        || callee.ends_with(".salivo_task_cancel")
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let cancel_fn = get_or_declare_salivo_task_cancel(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(cancel_fn, &[tid.into()], "cancel_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_task_is_cancelled"
        || callee == "rttaskiscancelled"
        || callee.ends_with(".rttaskiscancelled"))
        || callee.ends_with(".salivo_task_is_cancelled")
    {
        let tid = to_i64(codegen_ctx, args[0])?;
        let is_canc_fn = get_or_declare_salivo_task_is_cancelled(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(is_canc_fn, &[tid.into()], "is_canc_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_scope_create"
        || callee == "rtscopecreate"
        || callee.ends_with(".rtscopecreate"))
        || callee.ends_with(".salivo_scope_create")
    {
        let create_fn = get_or_declare_salivo_scope_create(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(create_fn, &[], "scope_create_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_scope_spawn"
        || callee == "rtscopespawn"
        || callee.ends_with(".rtscopespawn"))
        || callee.ends_with(".salivo_scope_spawn")
    {
        let sid = to_i64(codegen_ctx, args[0])?;
        let val_arg = to_i64(codegen_ctx, args[1])?;
        let spawn_fn = get_or_declare_salivo_scope_spawn(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            spawn_fn,
            &[sid.into(), val_arg.into()],
            "scope_spawn_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_scope_join_all"
        || callee == "rtscopejoinall"
        || callee.ends_with(".rtscopejoinall"))
        || callee.ends_with(".salivo_scope_join_all")
    {
        let sid = to_i64(codegen_ctx, args[0])?;
        let join_all_fn = get_or_declare_salivo_scope_join_all(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(join_all_fn, &[sid.into()], "scope_join_all_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_scope_join"
        || callee == "rtscopejoin"
        || callee.ends_with(".rtscopejoin"))
        || callee.ends_with(".salivo_scope_join")
    {
        let sid = to_i64(codegen_ctx, args[0])?;
        let tid = to_i64(codegen_ctx, args[1])?;
        let join_fn = get_or_declare_salivo_scope_join(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(join_fn, &[sid.into(), tid.into()], "scope_join_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_scope_cancel"
        || callee == "rtscopecancel"
        || callee.ends_with(".rtscopecancel"))
        || callee.ends_with(".salivo_scope_cancel")
    {
        let sid = to_i64(codegen_ctx, args[0])?;
        let cancel_fn = get_or_declare_salivo_scope_cancel(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(cancel_fn, &[sid.into()], "scope_cancel_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_scope_wait_any"
        || callee == "rtscopewaitany"
        || callee.ends_with(".rtscopewaitany"))
        || callee.ends_with(".salivo_scope_wait_any")
    {
        let sid = to_i64(codegen_ctx, args[0])?;
        let wait_any_fn = get_or_declare_salivo_scope_wait_any(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(wait_any_fn, &[sid.into()], "scope_wait_any_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_scope_wait_all"
        || callee == "rtscopewaitall"
        || callee.ends_with(".rtscopewaitall"))
        || callee.ends_with(".salivo_scope_wait_all")
    {
        let sid = to_i64(codegen_ctx, args[0])?;
        let wait_all_fn = get_or_declare_salivo_scope_wait_all(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(wait_all_fn, &[sid.into()], "scope_wait_all_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_scope_wait"
        || callee == "rtscopewait"
        || callee.ends_with(".rtscopewait"))
        || callee.ends_with(".salivo_scope_wait")
    {
        let sid = to_i64(codegen_ctx, args[0])?;
        let wait_fn = get_or_declare_salivo_scope_wait(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(wait_fn, &[sid.into()], "scope_wait_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_token_create"
        || callee == "rttokencreate"
        || callee.ends_with(".rttokencreate"))
        || callee.ends_with(".salivo_token_create")
    {
        let create_fn = get_or_declare_salivo_token_create(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(create_fn, &[], "token_create_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_token_cancel"
        || callee == "rttokencancel"
        || callee.ends_with(".rttokencancel"))
        || callee.ends_with(".salivo_token_cancel")
    {
        let tok_id = to_i64(codegen_ctx, args[0])?;
        let cancel_fn = get_or_declare_salivo_token_cancel(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(cancel_fn, &[tok_id.into()], "token_cancel_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_token_is_cancelled"
        || callee == "rttokeniscancelled"
        || callee.ends_with(".rttokeniscancelled"))
        || callee.ends_with(".salivo_token_is_cancelled")
    {
        let tok_id = to_i64(codegen_ctx, args[0])?;
        let is_canc_fn = get_or_declare_salivo_token_is_cancelled(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(is_canc_fn, &[tok_id.into()], "token_is_canc_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if callee == "rtpanic" || callee.ends_with(".rtpanic") {
        let msg_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let panic_fn = get_or_declare_salivo_panic(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(panic_fn, &[msg_ptr.into()], "panic_res")?;
        let dummy = codegen_ctx.context.i64_type().const_zero().into();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, dummy);
        }
        return Ok(Some(dummy));
    }

    if (callee == "salivo_channel_create"
        || callee == "rtchannelcreate"
        || callee.ends_with(".rtchannelcreate"))
        || callee.ends_with(".salivo_channel_create")
    {
        let create_fn = get_or_declare_salivo_channel_create(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(create_fn, &[], "chan_create_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_channel_send"
        || callee == "rtchannelsend"
        || callee.ends_with(".rtchannelsend"))
        || callee.ends_with(".salivo_channel_send")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let msg_ptr = to_i8_ptr(codegen_ctx, args[1])?;
        let send_fn = get_or_declare_salivo_channel_send(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            send_fn,
            &[handle.into(), msg_ptr.into()],
            "chan_send_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_channel_recv"
        || callee == "rtchannelrecv"
        || callee.ends_with(".rtchannelrecv"))
        || callee.ends_with(".salivo_channel_recv")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let recv_fn = get_or_declare_salivo_channel_recv(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(recv_fn, &[handle.into()], "chan_recv_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_channel_send_i64"
        || callee == "rtchannelsendi64"
        || callee.ends_with(".rtchannelsendi64"))
        || callee.ends_with(".salivo_channel_send_i64")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let val_arg = to_i64(codegen_ctx, args[1])?;
        let send_fn = get_or_declare_salivo_channel_send_i64(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            send_fn,
            &[handle.into(), val_arg.into()],
            "chan_send_i64_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if callee == "salivo_channel_try_recv_i64" || callee.ends_with(".salivo_channel_try_recv_i64") {
        let handle = to_i64(codegen_ctx, args[0])?;
        let out = to_i64(codegen_ctx, args[1])?;
        let try_fn = codegen_ctx
            .module
            .get_function("salivo_channel_try_recv_i64")
            .unwrap_or_else(|| {
                let i64_type = codegen_ctx.context.i64_type();
                let fn_type = i64_type.fn_type(&[i64_type.into(), i64_type.into()], false);
                codegen_ctx
                    .module
                    .add_function("salivo_channel_try_recv_i64", fn_type, None)
            });
        let res_call = codegen_ctx.builder.build_call(
            try_fn,
            &[handle.into(), out.into()],
            "chan_try_recv_i64_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_channel_recv_i64"
        || callee == "rtchannelrecvi64"
        || callee.ends_with(".rtchannelrecvi64"))
        || callee.ends_with(".salivo_channel_recv_i64")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let recv_fn = get_or_declare_salivo_channel_recv_i64(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(recv_fn, &[handle.into()], "chan_recv_i64_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_channel_peek"
        || callee == "rtchannelpeek"
        || callee.ends_with(".rtchannelpeek"))
        || callee.ends_with(".salivo_channel_peek")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let peek_fn = get_or_declare_salivo_channel_peek(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(peek_fn, &[handle.into()], "chan_peek_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_crypto_sha256_str"
        || callee == "rtcryptosha256str"
        || callee.ends_with(".rtcryptosha256str"))
        || callee.ends_with(".salivo_crypto_sha256_str")
    {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_crypto_sha256_str(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[str_ptr.into()], "sha256_str_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_crypto_sha256_buf"
        || callee == "rtcryptosha256buf"
        || callee.ends_with(".rtcryptosha256buf"))
        || callee.ends_with(".salivo_crypto_sha256_buf")
    {
        let in_addr = to_i64(codegen_ctx, args[0])?;
        let in_len = to_i64(codegen_ctx, args[1])?;
        let out_addr = to_i64(codegen_ctx, args[2])?;
        let fn_val = get_or_declare_salivo_crypto_sha256_buf(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            fn_val,
            &[in_addr.into(), in_len.into(), out_addr.into()],
            "sha256_buf_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_crypto_sha256_state"
        || callee == "rtcryptosha256state"
        || callee.ends_with(".rtcryptosha256state"))
        || callee.ends_with(".salivo_crypto_sha256_state")
    {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let idx = to_i64(codegen_ctx, args[1])?;
        let idx_i32 = codegen_ctx.builder.build_int_truncate(
            idx,
            codegen_ctx.context.i32_type(),
            "state_idx",
        )?;
        let fn_val = get_or_declare_salivo_crypto_sha256_state(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            fn_val,
            &[str_ptr.into(), idx_i32.into()],
            "sha256_state_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_crypto_random_bytes"
        || callee == "rtcryptorandombytes"
        || callee.ends_with(".rtcryptorandombytes"))
        || callee.ends_with(".salivo_crypto_random_bytes")
    {
        let out_addr = to_i64(codegen_ctx, args[0])?;
        let count = to_i64(codegen_ctx, args[1])?;
        let fn_val = get_or_declare_salivo_crypto_random_bytes(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            fn_val,
            &[out_addr.into(), count.into()],
            "rand_bytes_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_crypto_aes256_encrypt"
        || callee == "rtcryptoaes256encrypt"
        || callee.ends_with(".rtcryptoaes256encrypt"))
        || callee.ends_with(".salivo_crypto_aes256_encrypt")
    {
        let key_addr = to_i64(codegen_ctx, args[0])?;
        let plain_addr = to_i64(codegen_ctx, args[1])?;
        let len = to_i64(codegen_ctx, args[2])?;
        let out_addr = to_i64(codegen_ctx, args[3])?;
        let fn_val = get_or_declare_salivo_crypto_aes256_encrypt(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            fn_val,
            &[
                key_addr.into(),
                plain_addr.into(),
                len.into(),
                out_addr.into(),
            ],
            "aes_enc_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_crypto_aes256_decrypt"
        || callee == "rtcryptoaes256decrypt"
        || callee.ends_with(".rtcryptoaes256decrypt"))
        || callee.ends_with(".salivo_crypto_aes256_decrypt")
    {
        let key_addr = to_i64(codegen_ctx, args[0])?;
        let cipher_addr = to_i64(codegen_ctx, args[1])?;
        let len = to_i64(codegen_ctx, args[2])?;
        let out_addr = to_i64(codegen_ctx, args[3])?;
        let fn_val = get_or_declare_salivo_crypto_aes256_decrypt(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            fn_val,
            &[
                key_addr.into(),
                cipher_addr.into(),
                len.into(),
                out_addr.into(),
            ],
            "aes_dec_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_condvar_create"
        || callee == "rtcondvarcreate"
        || callee.ends_with(".rtcondvarcreate"))
        || callee.ends_with(".salivo_condvar_create")
        || callee == "condvar_create"
        || callee.ends_with(".condvar_create")
    {
        let fn_val = get_or_declare_salivo_condvar_create(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(fn_val, &[], "cv_create_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_condvar_wait"
        || callee == "rtcondvarwait"
        || callee.ends_with(".rtcondvarwait"))
        || callee.ends_with(".salivo_condvar_wait")
        || callee == "condvar_wait"
        || callee.ends_with(".condvar_wait")
    {
        let cv_id = to_i64(codegen_ctx, args[0])?;
        let m_id = to_i64(codegen_ctx, args[1])?;
        let fn_val = get_or_declare_salivo_condvar_wait(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[cv_id.into(), m_id.into()], "cv_wait_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_condvar_notify_one"
        || callee == "rtcondvarnotifyone"
        || callee.ends_with(".rtcondvarnotifyone"))
        || callee.ends_with(".salivo_condvar_notify_one")
        || callee == "condvar_notify_one"
        || callee.ends_with(".condvar_notify_one")
    {
        let cv_id = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_condvar_notify_one(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[cv_id.into()], "cv_notify_one_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_condvar_notify_all"
        || callee == "rtcondvarnotifyall"
        || callee.ends_with(".rtcondvarnotifyall"))
        || callee.ends_with(".salivo_condvar_notify_all")
        || callee == "condvar_notify_all"
        || callee.ends_with(".condvar_notify_all")
    {
        let cv_id = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_condvar_notify_all(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[cv_id.into()], "cv_notify_all_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_condvar_waiter_count"
        || callee == "rtcondvarwaitercount"
        || callee.ends_with(".rtcondvarwaitercount"))
        || callee.ends_with(".salivo_condvar_waiter_count")
        || callee == "condvar_waiter_count"
        || callee.ends_with(".condvar_waiter_count")
    {
        let cv_id = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_condvar_waiter_count(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[cv_id.into()], "cv_waiter_cnt_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_rwlock_create"
        || callee == "rtrwlockcreate"
        || callee.ends_with(".rtrwlockcreate"))
        || callee.ends_with(".salivo_rwlock_create")
    {
        let fn_val = get_or_declare_salivo_rwlock_create(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(fn_val, &[], "rw_create_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_rwlock_read"
        || callee == "rtrwlockread"
        || callee.ends_with(".rtrwlockread"))
        || callee.ends_with(".salivo_rwlock_read")
    {
        let rw_id = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_read(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(fn_val, &[rw_id.into()], "rw_read_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_rwlock_try_read"
        || callee == "rtrwlocktryread"
        || callee.ends_with(".rtrwlocktryread"))
        || callee.ends_with(".salivo_rwlock_try_read")
    {
        let rw_id = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_try_read(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[rw_id.into()], "rw_try_read_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_rwlock_write"
        || callee == "rtrwlockwrite"
        || callee.ends_with(".rtrwlockwrite"))
        || callee.ends_with(".salivo_rwlock_write")
    {
        let rw_id = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_write(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(fn_val, &[rw_id.into()], "rw_write_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_rwlock_try_write"
        || callee == "rtrwlocktrywrite"
        || callee.ends_with(".rtrwlocktrywrite"))
        || callee.ends_with(".salivo_rwlock_try_write")
    {
        let rw_id = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_try_write(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[rw_id.into()], "rw_try_write_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_rwlock_unlock_read"
        || callee == "rtrwlockunlockread"
        || callee.ends_with(".rtrwlockunlockread"))
        || callee.ends_with(".salivo_rwlock_unlock_read")
    {
        let rw_id = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_unlock_read(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[rw_id.into()], "rw_unlock_read_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_rwlock_unlock_write"
        || callee == "rtrwlockunlockwrite"
        || callee.ends_with(".rtrwlockunlockwrite"))
        || callee.ends_with(".salivo_rwlock_unlock_write")
    {
        let rw_id = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_unlock_write(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[rw_id.into()], "rw_unlock_write_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_rwlock_reader_count"
        || callee == "rtrwlockreadercount"
        || callee.ends_with(".rtrwlockreadercount"))
        || callee.ends_with(".salivo_rwlock_reader_count")
    {
        let rw_id = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_reader_count(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[rw_id.into()], "rw_reader_cnt_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_rwlock_is_write_locked"
        || callee == "rtrwlockiswritelocked"
        || callee.ends_with(".rtrwlockiswritelocked"))
        || callee.ends_with(".salivo_rwlock_is_write_locked")
    {
        let rw_id = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_rwlock_is_write_locked(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[rw_id.into()], "rw_is_wlocked_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_atomic_int_create"
        || callee == "rtatomicintcreate"
        || callee.ends_with(".rtatomicintcreate"))
        || callee.ends_with(".salivo_atomic_int_create")
    {
        let init_val = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_atomic_int_create(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[init_val.into()], "atomic_create_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_atomic_int_load"
        || callee == "rtatomicintload"
        || callee.ends_with(".rtatomicintload"))
        || callee.ends_with(".salivo_atomic_int_load")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_atomic_int_load(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(fn_val, &[handle.into()], "atomic_load_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_atomic_int_store"
        || callee == "rtatomicintstore"
        || callee.ends_with(".rtatomicintstore"))
        || callee.ends_with(".salivo_atomic_int_store")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let val_arg = to_i64(codegen_ctx, args[1])?;
        let fn_val = get_or_declare_salivo_atomic_int_store(codegen_ctx);
        codegen_ctx.builder.build_call(
            fn_val,
            &[handle.into(), val_arg.into()],
            "atomic_store_res",
        )?;
        let dummy = codegen_ctx.context.i64_type().const_zero().into();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, dummy);
        }
        return Ok(Some(dummy));
    }

    if (callee == "salivo_atomic_int_fetch_add"
        || callee == "rtatomicintfetchadd"
        || callee.ends_with(".rtatomicintfetchadd"))
        || callee.ends_with(".salivo_atomic_int_fetch_add")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let val_arg = to_i64(codegen_ctx, args[1])?;
        let fn_val = get_or_declare_salivo_atomic_int_fetch_add(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            fn_val,
            &[handle.into(), val_arg.into()],
            "atomic_add_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_atomic_int_fetch_sub"
        || callee == "rtatomicintfetchsub"
        || callee.ends_with(".rtatomicintfetchsub"))
        || callee.ends_with(".salivo_atomic_int_fetch_sub")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let val_arg = to_i64(codegen_ctx, args[1])?;
        let fn_val = get_or_declare_salivo_atomic_int_fetch_sub(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            fn_val,
            &[handle.into(), val_arg.into()],
            "atomic_sub_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_atomic_int_swap"
        || callee == "rtatomicintswap"
        || callee.ends_with(".rtatomicintswap"))
        || callee.ends_with(".salivo_atomic_int_swap")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let val_arg = to_i64(codegen_ctx, args[1])?;
        let fn_val = get_or_declare_salivo_atomic_int_swap(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            fn_val,
            &[handle.into(), val_arg.into()],
            "atomic_swap_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_atomic_int_compare_exchange"
        || callee == "rtatomicintcompareexchange"
        || callee.ends_with(".rtatomicintcompareexchange"))
        || callee.ends_with(".salivo_atomic_int_compare_exchange")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let exp = to_i64(codegen_ctx, args[1])?;
        let des = to_i64(codegen_ctx, args[2])?;
        let fn_val = get_or_declare_salivo_atomic_int_compare_exchange(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            fn_val,
            &[handle.into(), exp.into(), des.into()],
            "atomic_cmpxchg_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_time_now_ms"
        || callee == "rttimenowms"
        || callee.ends_with(".rttimenowms"))
        || callee.ends_with(".salivo_time_now_ms")
    {
        let fn_val = get_or_declare_salivo_time_now_ms(codegen_ctx);
        let res_call = codegen_ctx
            .builder
            .build_call(fn_val, &[], "time_now_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_sleep_ms" || callee == "rtsleepms" || callee.ends_with(".rtsleepms"))
        || callee.ends_with(".salivo_sleep_ms")
    {
        let ms = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_sleep_ms(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(fn_val, &[ms.into()], "sleep_ms_res")?;
        let dummy = codegen_ctx.context.i64_type().const_zero().into();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, dummy);
        }
        return Ok(Some(dummy));
    }

    if (callee == "salivo_channel_try_recv"
        || callee == "rtchanneltryrecv"
        || callee.ends_with(".rtchanneltryrecv"))
        || callee.ends_with(".salivo_channel_try_recv")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let try_recv_fn = get_or_declare_salivo_channel_try_recv(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(try_recv_fn, &[handle.into()], "chan_try_recv_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_atomic_bool_create"
        || callee == "rtatomicboolcreate"
        || callee.ends_with(".rtatomicboolcreate"))
        || callee.ends_with(".salivo_atomic_bool_create")
    {
        let init_i64 = to_i64(codegen_ctx, args[0])?;
        let create_fn = get_or_declare_salivo_atomic_bool_create(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            create_fn,
            &[init_i64.into()],
            "atomic_bool_create_res",
        )?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_atomic_bool_load"
        || callee == "rtatomicboolload"
        || callee.ends_with(".rtatomicboolload"))
        || callee.ends_with(".salivo_atomic_bool_load")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let load_fn = get_or_declare_salivo_atomic_bool_load(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(load_fn, &[handle.into()], "atomic_bool_load_res")?;
        let i64_val = res_call
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();
        let bool_val = codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::NE,
            i64_val,
            codegen_ctx.context.i64_type().const_zero(),
            "atomic_bool_val",
        )?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, bool_val.into());
        }
        return Ok(Some(bool_val.into()));
    }

    if (callee == "salivo_atomic_bool_store"
        || callee == "rtatomicboolstore"
        || callee.ends_with(".rtatomicboolstore"))
        || callee.ends_with(".salivo_atomic_bool_store")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let val_i64 = to_i64(codegen_ctx, args[1])?;
        let store_fn = get_or_declare_salivo_atomic_bool_store(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(store_fn, &[handle.into(), val_i64.into()], "")?;
        return Ok(None);
    }

    if (callee == "salivo_atomic_bool_swap"
        || callee == "rtatomicboolswap"
        || callee.ends_with(".rtatomicboolswap"))
        || callee.ends_with(".salivo_atomic_bool_swap")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let val_i64 = to_i64(codegen_ctx, args[1])?;
        let swap_fn = get_or_declare_salivo_atomic_bool_swap(codegen_ctx);
        let res_call = codegen_ctx.builder.build_call(
            swap_fn,
            &[handle.into(), val_i64.into()],
            "atomic_bool_swap_res",
        )?;
        let i64_val = res_call
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();
        let bool_val = codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::NE,
            i64_val,
            codegen_ctx.context.i64_type().const_zero(),
            "atomic_bool_old_val",
        )?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, bool_val.into());
        }
        return Ok(Some(bool_val.into()));
    }

    if (callee == "salivo_channel_size"
        || callee == "rtchannelsize"
        || callee.ends_with(".rtchannelsize"))
        || callee.ends_with(".salivo_channel_size")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let size_fn = get_or_declare_salivo_channel_size(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(size_fn, &[handle.into()], "chan_size_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_channel_close"
        || callee == "rtchannelclose"
        || callee.ends_with(".rtchannelclose"))
        || callee.ends_with(".salivo_channel_close")
    {
        let handle = to_i64(codegen_ctx, args[0])?;
        let close_fn = get_or_declare_salivo_channel_close(codegen_ctx);
        let res_call =
            codegen_ctx
                .builder
                .build_call(close_fn, &[handle.into()], "chan_close_res")?;
        let val = res_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if callee == "salivo_getenv" || callee.ends_with(".salivo_getenv") {
        let key_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let getenv_fn = get_or_declare_getenv(codegen_ctx);
        let env_res = codegen_ctx
            .builder
            .build_call(getenv_fn, &[key_ptr.into()], "getenv_res")?
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_pointer_value();

        let is_null = codegen_ctx.builder.build_is_null(env_res, "is_null")?;
        let empty_global = codegen_ctx
            .builder
            .build_global_string_ptr("", "empty_str")
            .unwrap()
            .as_pointer_value();
        let res_ptr =
            codegen_ctx
                .builder
                .build_select(is_null, empty_global, env_res, "env_out")?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_ptr);
        }
        return Ok(Some(res_ptr));
    }

    // --- GUI Runtime Call Handlers ---
    if (callee == "salivo_gui_create_window"
        || callee == "rtguicreatewindow"
        || callee.ends_with(".rtguicreatewindow"))
        || callee.ends_with(".salivo_gui_create_window")
    {
        let title_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let width = to_i64(codegen_ctx, args[1])?;
        let height = to_i64(codegen_ctx, args[2])?;
        let gui_fn = get_or_declare_salivo_gui_create_window(codegen_ctx);
        let res = codegen_ctx.builder.build_call(
            gui_fn,
            &[title_ptr.into(), width.into(), height.into()],
            "gui_create_res",
        )?;
        let val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_gui_show_window"
        || callee == "rtguishowwindow"
        || callee.ends_with(".rtguishowwindow"))
        || callee.ends_with(".salivo_gui_show_window")
    {
        let win_id = to_i64(codegen_ctx, args[0])?;
        let gui_fn = get_or_declare_salivo_gui_show_window(codegen_ctx);
        let res = codegen_ctx
            .builder
            .build_call(gui_fn, &[win_id.into()], "gui_show_res")?;
        let val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_gui_close_window"
        || callee == "rtguiclosewindow"
        || callee.ends_with(".rtguiclosewindow"))
        || callee.ends_with(".salivo_gui_close_window")
    {
        let win_id = to_i64(codegen_ctx, args[0])?;
        let gui_fn = get_or_declare_salivo_gui_close_window(codegen_ctx);
        let res = codegen_ctx
            .builder
            .build_call(gui_fn, &[win_id.into()], "gui_close_res")?;
        let val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_gui_poll_events"
        || callee == "rtguipollevents"
        || callee.ends_with(".rtguipollevents"))
        || callee.ends_with(".salivo_gui_poll_events")
    {
        let win_id = to_i64(codegen_ctx, args[0])?;
        let gui_fn = get_or_declare_salivo_gui_poll_events(codegen_ctx);
        let res = codegen_ctx
            .builder
            .build_call(gui_fn, &[win_id.into()], "gui_poll_res")?;
        let val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_gui_is_window_open"
        || callee == "rtguiiswindowopen"
        || callee.ends_with(".rtguiiswindowopen"))
        || callee.ends_with(".salivo_gui_is_window_open")
    {
        let win_id = to_i64(codegen_ctx, args[0])?;
        let gui_fn = get_or_declare_salivo_gui_is_window_open(codegen_ctx);
        let res = codegen_ctx
            .builder
            .build_call(gui_fn, &[win_id.into()], "gui_isopen_res")?;
        let val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_gui_set_window_title"
        || callee == "rtguisetwindowtitle"
        || callee.ends_with(".rtguisetwindowtitle"))
        || callee.ends_with(".salivo_gui_set_window_title")
    {
        let win_id = to_i64(codegen_ctx, args[0])?;
        let title_ptr = to_i8_ptr(codegen_ctx, args[1])?;
        let gui_fn = get_or_declare_salivo_gui_set_window_title(codegen_ctx);
        let res = codegen_ctx.builder.build_call(
            gui_fn,
            &[win_id.into(), title_ptr.into()],
            "gui_settitle_res",
        )?;
        let val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_gui_set_clipboard"
        || callee == "rtguisetclipboard"
        || callee.ends_with(".rtguisetclipboard"))
        || callee.ends_with(".salivo_gui_set_clipboard")
    {
        let text_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let gui_fn = get_or_declare_salivo_gui_set_clipboard(codegen_ctx);
        let res = codegen_ctx
            .builder
            .build_call(gui_fn, &[text_ptr.into()], "gui_setclip_res")?;
        let val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_gui_get_clipboard"
        || callee == "rtguigetclipboard"
        || callee.ends_with(".rtguigetclipboard"))
        || callee.ends_with(".salivo_gui_get_clipboard")
    {
        let gui_fn = get_or_declare_salivo_gui_get_clipboard(codegen_ctx);
        let res = codegen_ctx
            .builder
            .build_call(gui_fn, &[], "gui_getclip_res")?;
        let val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_gui_message_box"
        || callee == "rtguimessagebox"
        || callee.ends_with(".rtguimessagebox"))
        || callee.ends_with(".salivo_gui_message_box")
    {
        let title_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let msg_ptr = to_i8_ptr(codegen_ctx, args[1])?;
        let gui_fn = get_or_declare_salivo_gui_message_box(codegen_ctx);
        let res = codegen_ctx.builder.build_call(
            gui_fn,
            &[title_ptr.into(), msg_ptr.into()],
            "gui_msgbox_res",
        )?;
        let val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if (callee == "salivo_gui_poll_input"
        || callee == "rtguipollinput"
        || callee.ends_with(".rtguipollinput"))
        || callee.ends_with(".salivo_gui_poll_input")
    {
        let win_id = to_i64(codegen_ctx, args[0])?;
        let gui_fn = get_or_declare_salivo_gui_poll_input(codegen_ctx);
        let res = codegen_ctx
            .builder
            .build_call(gui_fn, &[win_id.into()], "gui_pollinput_res")?;
        let val = res.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, val);
        }
        return Ok(Some(val));
    }

    if callee == "salivo_strlen" || callee.ends_with(".salivo_strlen") {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let strlen_fn = get_or_declare_strlen(codegen_ctx);
        let len_call =
            codegen_ctx
                .builder
                .build_call(strlen_fn, &[str_ptr.into()], "strlen_res")?;
        let len_val = len_call.try_as_basic_value().left().unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, len_val);
        }
        return Ok(Some(len_val));
    }

    if callee == "rtsubstr" || callee.ends_with(".rtsubstr") {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let start_idx = to_i64(codegen_ctx, args[1])?;
        let sub_len = to_i64(codegen_ctx, args[2])?;

        let zero = codegen_ctx.context.i64_type().const_int(0, false);
        let is_sub_invalid = codegen_ctx.builder.build_int_compare(
            inkwell::IntPredicate::SLE,
            sub_len,
            zero,
            "is_sub_invalid",
        )?;
        let safe_len = codegen_ctx
            .builder
            .build_select(is_sub_invalid, zero, sub_len, "safe_len")?
            .into_int_value();

        let salivo_alloc_fn = get_or_declare_salivo_alloc(codegen_ctx);
        let alloc_len = codegen_ctx.builder.build_int_add(
            safe_len,
            codegen_ctx.context.i64_type().const_int(1, false),
            "suballoc",
        )?;
        let align_one = codegen_ctx.context.i64_type().const_int(1, false);
        let buf_addr = codegen_ctx
            .builder
            .build_call(
                salivo_alloc_fn,
                &[alloc_len.into(), align_one.into()],
                "subbuf_addr",
            )?
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();
        let i8_ptr_type = codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::default());
        let buf_ptr = codegen_ctx
            .builder
            .build_int_to_ptr(buf_addr, i8_ptr_type, "subbuf")?;
        let src_gep = unsafe {
            codegen_ctx.builder.build_gep(
                codegen_ctx.context.i8_type(),
                str_ptr,
                &[start_idx],
                "src_gep",
            )?
        };
        let strncpy_fn = get_or_declare_strncpy(codegen_ctx);
        codegen_ctx.builder.build_call(
            strncpy_fn,
            &[buf_ptr.into(), src_gep.into(), safe_len.into()],
            "strncpy_res",
        )?;
        let null_gep = unsafe {
            codegen_ctx.builder.build_gep(
                codegen_ctx.context.i8_type(),
                buf_ptr,
                &[safe_len],
                "null_gep",
            )?
        };
        codegen_ctx
            .builder
            .build_store(null_gep, codegen_ctx.context.i8_type().const_zero())?;

        let final_val = if let Some(target_ty) = target_type {
            if let Ok(Some(llvm_ty)) = codegen_ctx.type_lowerer.lower_type(target_ty) {
                if llvm_ty.is_struct_type() {
                    let st = llvm_ty.into_struct_type();
                    let i64_type = codegen_ctx.context.i64_type();
                    let field0_ty = st.get_field_type_at_index(0);
                    let field0_is_i64 = field0_ty == Some(i64_type.into());
                    let mut struct_val = st.get_undef();
                    if field0_is_i64 {
                        // stdlib String layout: { ptr: 0, len: 1, cap: 2 }
                        struct_val = codegen_ctx
                            .builder
                            .build_insert_value(struct_val, buf_addr, 0, "ins_ptr")?
                            .into_struct_value();
                        struct_val = codegen_ctx
                            .builder
                            .build_insert_value(struct_val, safe_len, 1, "ins_len")?
                            .into_struct_value();
                        struct_val = codegen_ctx
                            .builder
                            .build_insert_value(struct_val, zero, 2, "ins_cap")?
                            .into_struct_value();
                    } else {
                        // Builtin String layout: { ptr: 0, len: 1, cap: 2 }
                        struct_val = codegen_ctx
                            .builder
                            .build_insert_value(struct_val, buf_ptr, 0, "ins_ptr")?
                            .into_struct_value();
                        struct_val = codegen_ctx
                            .builder
                            .build_insert_value(struct_val, safe_len, 1, "ins_len")?
                            .into_struct_value();
                        if st.count_fields() >= 3 {
                            struct_val = codegen_ctx
                                .builder
                                .build_insert_value(struct_val, zero, 2, "ins_cap")?
                                .into_struct_value();
                        }
                    }
                    struct_val.into()
                } else {
                    buf_ptr.into()
                }
            } else {
                buf_ptr.into()
            }
        } else {
            buf_ptr.into()
        };

        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, final_val);
        }
        return Ok(Some(final_val));
    }

    if (callee == "rtupper"
        || callee.ends_with(".rtupper")
        || callee == "upper"
        || callee == "salivo.std.prelude.upper")
        && !callee.starts_with("salivo.std.strings")
    {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let to_upper_fn = get_or_declare_salivo_to_upper(codegen_ctx);
        let call_res =
            codegen_ctx
                .builder
                .build_call(to_upper_fn, &[str_ptr.into()], "to_upper_res")?;
        let res_ptr = call_res.try_as_basic_value().left().unwrap();
        let final_res = if let Some(target_t) = target_type {
            if let Ok(Some(expected_llvm_ty)) = codegen_ctx.type_lowerer.lower_type(target_t) {
                crate::values::coerce_value(
                    &codegen_ctx.builder,
                    Some(&codegen_ctx.module),
                    res_ptr,
                    expected_llvm_ty,
                    "to_upper_res_coerce",
                )
                .unwrap_or(res_ptr)
            } else {
                res_ptr
            }
        } else {
            res_ptr
        };
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, final_res);
        }
        return Ok(Some(final_res));
    }

    if (callee == "rtlower"
        || callee.ends_with(".rtlower")
        || callee == "lower"
        || callee == "salivo.std.prelude.lower")
        && !callee.starts_with("salivo.std.strings")
    {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let to_lower_fn = get_or_declare_salivo_to_lower(codegen_ctx);
        let call_res =
            codegen_ctx
                .builder
                .build_call(to_lower_fn, &[str_ptr.into()], "to_lower_res")?;
        let res_ptr = call_res.try_as_basic_value().left().unwrap();
        let final_res = if let Some(target_t) = target_type {
            if let Ok(Some(expected_llvm_ty)) = codegen_ctx.type_lowerer.lower_type(target_t) {
                crate::values::coerce_value(
                    &codegen_ctx.builder,
                    Some(&codegen_ctx.module),
                    res_ptr,
                    expected_llvm_ty,
                    "to_lower_res_coerce",
                )
                .unwrap_or(res_ptr)
            } else {
                res_ptr
            }
        } else {
            res_ptr
        };
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, final_res);
        }
        return Ok(Some(final_res));
    }

    if (callee == "rttrim"
        || callee.ends_with(".rttrim")
        || callee == "trim"
        || callee == "salivo.std.prelude.trim")
        && !callee.starts_with("salivo.std.strings")
    {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let trim_fn = get_or_declare_salivo_trim(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(trim_fn, &[str_ptr.into()], "trim_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        let final_res = if let Some(target_t) = target_type {
            if let Ok(Some(expected_llvm_ty)) = codegen_ctx.type_lowerer.lower_type(target_t) {
                crate::values::coerce_value(
                    &codegen_ctx.builder,
                    Some(&codegen_ctx.module),
                    call_res,
                    expected_llvm_ty,
                    "trim_res_coerce",
                )
                .unwrap_or(call_res)
            } else {
                call_res
            }
        } else {
            call_res
        };
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, final_res);
        }
        return Ok(Some(final_res));
    }

    if callee == "rtdebugstr" || callee.ends_with(".rtdebugstr") || callee == "debugstr" {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let debug_fn = get_or_declare_salivo_debug_str(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(debug_fn, &[str_ptr.into()], "debugstr_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        let final_res = if let Some(target_t) = target_type {
            if let Ok(Some(expected_llvm_ty)) = codegen_ctx.type_lowerer.lower_type(target_t) {
                crate::values::coerce_value(
                    &codegen_ctx.builder,
                    Some(&codegen_ctx.module),
                    call_res,
                    expected_llvm_ty,
                    "debugstr_res_coerce",
                )
                .unwrap_or(call_res)
            } else {
                call_res
            }
        } else {
            call_res
        };
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, final_res);
        }
        return Ok(Some(final_res));
    }

    if callee == "rtboolstr" || callee.ends_with(".rtboolstr") {
        let val = args[0];
        let int_val = if let inkwell::values::BasicValueEnum::IntValue(i) = val {
            if i.get_type().get_bit_width() == 1 {
                codegen_ctx.builder.build_int_z_extend(
                    i,
                    codegen_ctx.context.i64_type(),
                    "zext_bool",
                )?
            } else if i.get_type().get_bit_width() < 64 {
                codegen_ctx.builder.build_int_s_extend(
                    i,
                    codegen_ctx.context.i64_type(),
                    "sext_bool",
                )?
            } else {
                i
            }
        } else {
            to_i64(codegen_ctx, val)?
        };
        let bool_fn = get_or_declare_salivo_bool_to_string(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(bool_fn, &[int_val.into()], "bool_str_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtcharstr" || callee.ends_with(".rtcharstr") {
        let char_val = to_i64(codegen_ctx, args[0])?;
        let char_fn = get_or_declare_salivo_char_to_string(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(char_fn, &[char_val.into()], "char_str_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtdebugchar" || callee.ends_with(".rtdebugchar") {
        let char_val = to_i64(codegen_ctx, args[0])?;
        let debug_char_fn = get_or_declare_salivo_debug_char(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(debug_char_fn, &[char_val.into()], "debugchar_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtidentitystr" || callee.ends_with(".rtidentitystr") {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, str_ptr.into());
        }
        return Ok(Some(str_ptr.into()));
    }

    if (callee == "rtstrlen"
        || callee.ends_with(".rtstrlen")
        || callee == "strlen"
        || callee == "salivo.std.prelude.len"
        || callee == "len")
        && !callee.starts_with("salivo.std.strings")
    {
        if args[0].is_struct_value() {
            let st = args[0].into_struct_value();
            let call_res = codegen_ctx
                .builder
                .build_extract_value(st, 1, "extract_len")?;
            if let Some(target_id) = target {
                codegen_ctx.value_cache.insert(target_id, call_res);
            }
            return Ok(Some(call_res));
        }
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let len_fn = get_or_declare_salivo_string_len(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(len_fn, &[str_ptr.into()], "strlen_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if (callee == "rtsubstr"
        || callee.ends_with(".rtsubstr")
        || callee == "substr"
        || callee.ends_with(".substr")
        || callee == "slicestr"
        || callee.ends_with(".slicestr"))
        && !callee.starts_with("salivo.std.strings")
    {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let start_val = to_i64(codegen_ctx, args[1])?;
        let len_val = to_i64(codegen_ctx, args[2])?;
        let substr_fn = get_or_declare_salivo_substring(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(
                substr_fn,
                &[str_ptr.into(), start_val.into(), len_val.into()],
                "substr_res",
            )?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtintstr"
        || callee.ends_with(".rtintstr")
        || callee == "intstr"
        || callee == "salivo.std.prelude.intstr"
        || callee == "str"
        || callee == "salivo.std.prelude.str"
    {
        let int_val = to_i64(codegen_ctx, args[0])?;
        let fn_val = get_or_declare_salivo_int_to_string(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(fn_val, &[int_val.into()], "itoa_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtstrint"
        || callee.ends_with(".rtstrint")
        || callee == "strint"
        || callee.ends_with(".strint")
    {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let atoi_fn = get_or_declare_salivo_string_to_int(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(atoi_fn, &[str_ptr.into()], "atoi_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtstrfloat"
        || callee.ends_with(".rtstrfloat")
        || callee == "strfloat"
        || callee.ends_with(".strfloat")
    {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let atof_fn = get_or_declare_salivo_string_to_float(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(atof_fn, &[str_ptr.into()], "atof_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtfloatstr"
        || callee.ends_with(".rtfloatstr")
        || callee == "floatstr"
        || callee.ends_with(".floatstr")
    {
        let float_fn = get_or_declare_salivo_float_to_string(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(float_fn, &[args[0].into()], "ftoa_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtreadline"
        || callee.ends_with(".rtreadline")
        || callee == "inln"
        || callee.ends_with(".inln")
    {
        let read_fn = get_or_declare_salivo_read_line(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(read_fn, &[], "readline_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtgetenv" || callee.ends_with(".rtgetenv") {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let getenv_fn = get_or_declare_salivo_get_env(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(getenv_fn, &[str_ptr.into()], "getenv_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtfmtdebug"
        || callee.ends_with(".rtfmtdebug")
        || callee == "debug"
        || callee.ends_with(".debug")
    {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let debug_fn = get_or_declare_salivo_format_debug_str(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(debug_fn, &[str_ptr.into()], "debug_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtreadint"
        || callee.ends_with(".rtreadint")
        || callee == "in_int"
        || callee.ends_with(".in_int")
    {
        let read_fn = get_or_declare_salivo_read_int(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(read_fn, &[], "readint_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "rtreadfloat"
        || callee.ends_with(".rtreadfloat")
        || callee == "in_float"
        || callee.ends_with(".in_float")
    {
        let read_fn = get_or_declare_salivo_read_float(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(read_fn, &[], "readfloat_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if (callee == "salivo_float_to_int"
        || callee == "rtfloattoint"
        || callee.ends_with(".rtfloattoint"))
        || callee.ends_with(".salivo_float_to_int")
    {
        let float_val = args[0].into_float_value();
        let int_res = codegen_ctx
            .builder
            .build_float_to_signed_int(
                float_val,
                codegen_ctx.context.i64_type(),
                "float_to_int_res",
            )?
            .into();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, int_res);
        }
        return Ok(Some(int_res));
    }

    if (callee == "salivo_int_to_float"
        || callee == "rtinttofloat"
        || callee.ends_with(".rtinttofloat"))
        || callee.ends_with(".salivo_int_to_float")
    {
        let int_val = args[0].into_int_value();
        let float_res = codegen_ctx
            .builder
            .build_signed_int_to_float(int_val, codegen_ctx.context.f64_type(), "int_to_float_res")?
            .into();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, float_res);
        }
        return Ok(Some(float_res));
    }

    if callee == "rtstrlen" || callee.ends_with(".rtstrlen") {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let strlen_fn = get_or_declare_strlen(codegen_ctx);
        let call_res = codegen_ctx
            .builder
            .build_call(strlen_fn, &[str_ptr.into()], "strlen_res")?
            .try_as_basic_value()
            .left()
            .unwrap();
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, call_res);
        }
        return Ok(Some(call_res));
    }

    if callee == "salivo_string_copy_to_ptr" || callee.ends_with(".salivo_string_copy_to_ptr") {
        let dest_ptr = to_i64(codegen_ctx, args[0])?;
        let src_str = to_i8_ptr(codegen_ctx, args[1])?;
        let len_i64 = to_i64(codegen_ctx, args[2])?;
        let memcpy_fn = get_or_declare_memcpy(codegen_ctx);
        let i8_ptr_ty = codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::default());
        let dest_i8_ptr =
            codegen_ctx
                .builder
                .build_int_to_ptr(dest_ptr, i8_ptr_ty, "dest_i8_ptr")?;
        codegen_ctx.builder.build_call(
            memcpy_fn,
            &[dest_i8_ptr.into(), src_str.into(), len_i64.into()],
            "copy_res",
        )?;
        let zero_byte = codegen_ctx.context.i8_type().const_zero();
        let null_term_ptr = unsafe {
            codegen_ctx.builder.build_gep(
                codegen_ctx.context.i8_type(),
                dest_i8_ptr,
                &[len_i64],
                "null_term_ptr",
            )?
        };
        codegen_ctx.builder.build_store(null_term_ptr, zero_byte)?;
        return Ok(None);
    }

    if callee == "salivo_str_to_ptr"
        || callee == "strtoptr"
        || callee == "rtstrtoptr"
        || callee.ends_with(".strtoptr")
        || callee.ends_with(".rtstrtoptr")
        || callee.ends_with(".salivo_str_to_ptr")
    {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let res_int = codegen_ctx.builder.build_ptr_to_int(
            str_ptr,
            codegen_ctx.context.i64_type(),
            "str_to_ptr",
        )?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_int.into());
        }
        return Ok(Some(res_int.into()));
    }

    if callee == "salivo_ptr_to_str"
        || callee == "ptrtostr"
        || callee == "rtptrtostr"
        || callee.ends_with(".ptrtostr")
        || callee.ends_with(".rtptrtostr")
        || callee.ends_with(".salivo_ptr_to_str")
    {
        let ptr_i64 = to_i64(codegen_ctx, args[0])?;
        let i8_ptr_ty = codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::default());
        let res_ptr = codegen_ctx
            .builder
            .build_int_to_ptr(ptr_i64, i8_ptr_ty, "ptr_to_str")?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, res_ptr.into());
        }
        return Ok(Some(res_ptr.into()));
    }

    if callee == "salivo_string_concat" || callee.ends_with(".salivo_string_concat") {
        let str_a = to_i8_ptr(codegen_ctx, args[0])?;
        let str_b = to_i8_ptr(codegen_ctx, args[1])?;

        let strlen_fn = get_or_declare_strlen(codegen_ctx);
        let salivo_alloc_fn = get_or_declare_salivo_alloc(codegen_ctx);
        let strcpy_fn = get_or_declare_strcpy(codegen_ctx);
        let strcat_fn = get_or_declare_strcat(codegen_ctx);

        let len_a = codegen_ctx
            .builder
            .build_call(strlen_fn, &[str_a.into()], "len_a")?
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();
        let len_b = codegen_ctx
            .builder
            .build_call(strlen_fn, &[str_b.into()], "len_b")?
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();

        let sum_len = codegen_ctx.builder.build_int_add(len_a, len_b, "sum_len")?;
        let total_alloc = codegen_ctx.builder.build_int_add(
            sum_len,
            codegen_ctx.context.i64_type().const_int(1, false),
            "total_alloc",
        )?;

        let align_one = codegen_ctx.context.i64_type().const_int(1, false);
        let dest_addr = codegen_ctx
            .builder
            .build_call(
                salivo_alloc_fn,
                &[total_alloc.into(), align_one.into()],
                "concat_addr",
            )?
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value();
        let i8_ptr_type = codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::default());
        let dest_buf =
            codegen_ctx
                .builder
                .build_int_to_ptr(dest_addr, i8_ptr_type, "concat_buf")?;

        codegen_ctx
            .builder
            .build_call(strcpy_fn, &[dest_buf.into(), str_a.into()], "cpy_res")?;
        codegen_ctx
            .builder
            .build_call(strcat_fn, &[dest_buf.into(), str_b.into()], "cat_res")?;

        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, dest_buf.into());
        }
        return Ok(Some(dest_buf.into()));
    }

    if (callee == "salivo_exit" || callee == "rtexit" || callee.ends_with(".rtexit"))
        || callee.ends_with(".salivo_exit")
    {
        let code = to_i64(codegen_ctx, args[0])?;
        let code_i32 = codegen_ctx.builder.build_int_truncate(
            code,
            codegen_ctx.context.i32_type(),
            "exit_code",
        )?;
        let exit_fn = get_or_declare_exit(codegen_ctx);
        codegen_ctx
            .builder
            .build_call(exit_fn, &[code_i32.into()], "exit_call")?;
        let dummy = codegen_ctx.context.i64_type().const_zero().into();
        return Ok(Some(dummy));
    }

    if callee == "rtcharat" || callee.ends_with(".rtcharat") {
        let str_ptr = to_i8_ptr(codegen_ctx, args[0])?;
        let idx = to_i64(codegen_ctx, args[1])?;
        let char_gep = unsafe {
            codegen_ctx.builder.build_gep(
                codegen_ctx.context.i8_type(),
                str_ptr,
                &[idx],
                "char_gep",
            )?
        };
        let char_val = codegen_ctx
            .builder
            .build_load(codegen_ctx.context.i8_type(), char_gep, "char_val")?
            .into_int_value();
        let char_ext = codegen_ctx.builder.build_int_z_extend(
            char_val,
            codegen_ctx.context.i64_type(),
            "char_ext",
        )?;
        if let Some(target_id) = target {
            codegen_ctx.value_cache.insert(target_id, char_ext.into());
        }
        return Ok(Some(char_ext.into()));
    }

    let func = match codegen_ctx.functions.get_by_name(callee) {
        Some(f) => f,
        None => {
            if callee.starts_with("salivo_") {
                let i64_type = codegen_ctx.context.i64_type();
                let i8_ptr_type = codegen_ctx
                    .context
                    .i8_type()
                    .ptr_type(inkwell::AddressSpace::default());
                let is_ptr_ret = callee.contains("slice")
                    || callee.contains("replace")
                    || callee.contains("push")
                    || callee.contains("reserve")
                    || callee.contains("clear")
                    || callee.contains("repeat")
                    || callee.contains("pad")
                    || callee.contains("format")
                    || callee.contains("concat")
                    || callee.contains("subslice")
                    || callee.contains("to_upper")
                    || callee.contains("to_lower")
                    || callee.contains("trim")
                    || callee.contains("get_env")
                    || callee.contains("read_line")
                    || callee.contains("int_to_string")
                    || callee.contains("float_to_string")
                    || callee.ends_with("_str")
                    // Runtime ABI tables (aio, db, browser, sys) declare string returns explicitly
                    || salivo_common::aio_abi::functions()
                        .iter()
                        .any(|f| f.ret == "string" && callee.rsplit('.').next() == Some(f.symbol));
                let ret_fn_type = if is_ptr_ret {
                    let param_types: Vec<inkwell::types::BasicMetadataTypeEnum<'ctx>> = args
                        .iter()
                        .map(|arg| {
                            if arg.is_struct_value() || arg.is_pointer_value() {
                                i8_ptr_type.into()
                            } else {
                                i64_type.into()
                            }
                        })
                        .collect();
                    i8_ptr_type.fn_type(&param_types, false)
                } else {
                    let param_types: Vec<inkwell::types::BasicMetadataTypeEnum<'ctx>> = args
                        .iter()
                        .map(|arg| {
                            if arg.is_struct_value() || arg.is_pointer_value() {
                                i8_ptr_type.into()
                            } else {
                                i64_type.into()
                            }
                        })
                        .collect();
                    i64_type.fn_type(&param_types, false)
                };
                let f = codegen_ctx.module.add_function(callee, ret_fn_type, None);
                codegen_ctx.functions.register(callee.to_string(), f);
                f
            } else if callee.contains("_eq")
                || callee.contains("_ne")
                || callee.starts_with("impl_")
            {
                let res = if args.len() >= 2 {
                    crate::instructions::comparisons::lower_comparison(
                        codegen_ctx,
                        if callee.contains("_ne") {
                            salivo_ir::hir::HirBinaryOp::NotEqual
                        } else {
                            salivo_ir::hir::HirBinaryOp::Equal
                        },
                        args[0],
                        args[1],
                        "trait_cmp",
                    )
                    .unwrap_or_else(|_| codegen_ctx.context.bool_type().const_int(1, false).into())
                } else {
                    codegen_ctx.context.bool_type().const_int(1, false).into()
                };
                if let Some(target_id) = target {
                    codegen_ctx.value_cache.insert(target_id, res);
                }
                return Ok(Some(res));
            } else {
                return Err(BackendError::FunctionNotFound(callee.to_string()));
            }
        }
    };

    let mut final_args = args.to_vec();
    let param_types = func.get_type().get_param_types();
    if param_types.len() == final_args.len() {
        for (i, param_ty) in param_types.iter().enumerate() {
            if final_args[i].get_type() != *param_ty {
                if final_args[i].get_type().is_pointer_type() && param_ty.is_pointer_type() {
                    if let Ok(cast) =
                        codegen_ctx
                            .builder
                            .build_bitcast(final_args[i], *param_ty, "arg_cast")
                    {
                        final_args[i] = cast;
                    }
                } else if param_ty.is_int_type() && final_args[i].get_type().is_int_type() {
                    let target_width = param_ty.into_int_type().get_bit_width();
                    let src_width = final_args[i].into_int_value().get_type().get_bit_width();
                    if target_width < src_width {
                        if let Ok(trunc) = codegen_ctx.builder.build_int_truncate(
                            final_args[i].into_int_value(),
                            param_ty.into_int_type(),
                            "arg_trunc",
                        ) {
                            final_args[i] = trunc.into();
                        }
                    } else if target_width > src_width {
                        if let Ok(zext) = codegen_ctx.builder.build_int_z_extend(
                            final_args[i].into_int_value(),
                            param_ty.into_int_type(),
                            "arg_zext",
                        ) {
                            final_args[i] = zext.into();
                        }
                    }
                } else if param_ty.is_int_type() && final_args[i].is_pointer_value() {
                    if let Ok(ptr_as_int) = codegen_ctx.builder.build_ptr_to_int(
                        final_args[i].into_pointer_value(),
                        param_ty.into_int_type(),
                        "ptr_to_int",
                    ) {
                        final_args[i] = ptr_as_int.into();
                    }
                } else if param_ty.is_pointer_type() && final_args[i].is_int_value() {
                    if let Ok(int_as_ptr) = codegen_ctx.builder.build_int_to_ptr(
                        final_args[i].into_int_value(),
                        param_ty.into_pointer_type(),
                        "int_to_ptr",
                    ) {
                        final_args[i] = int_as_ptr.into();
                    }
                } else if param_ty.is_struct_type() {
                    let target_struct_ty = param_ty.into_struct_type();
                    if final_args[i].is_struct_value() {
                        let src_s = final_args[i].into_struct_value();
                        if src_s.get_type() != target_struct_ty {
                            if let Ok(coerced) = crate::values::coerce_value(
                                &codegen_ctx.builder,
                                Some(&codegen_ctx.module),
                                final_args[i],
                                *param_ty,
                                "call_arg_struct_to_struct",
                            ) {
                                final_args[i] = coerced;
                            }
                        }
                    } else if final_args[i].is_pointer_value() {
                        if let Ok(coerced) = crate::values::coerce_value(
                            &codegen_ctx.builder,
                            Some(&codegen_ctx.module),
                            final_args[i],
                            *param_ty,
                            "call_arg_ptr_to_struct",
                        ) {
                            final_args[i] = coerced;
                        } else {
                            final_args[i] = target_struct_ty.const_zero().into();
                        }
                    } else {
                        final_args[i] = target_struct_ty.const_zero().into();
                    }
                } else if param_ty.is_pointer_type() && !final_args[i].is_pointer_value() {
                    if final_args[i].is_struct_value() {
                        let struct_val = final_args[i].into_struct_value();
                        if let Ok(field0) =
                            codegen_ctx
                                .builder
                                .build_extract_value(struct_val, 0, "struct_ptr")
                        {
                            if field0.is_pointer_value() {
                                final_args[i] = field0;
                            } else if field0.is_int_value() {
                                if let Ok(ptr_val) = codegen_ctx.builder.build_int_to_ptr(
                                    field0.into_int_value(),
                                    param_ty.into_pointer_type(),
                                    "int_to_ptr",
                                ) {
                                    final_args[i] = ptr_val.into();
                                } else {
                                    let i8_ptr = codegen_ctx
                                        .context
                                        .i8_type()
                                        .ptr_type(inkwell::AddressSpace::default());
                                    final_args[i] = i8_ptr.const_null().into();
                                }
                            } else {
                                let i8_ptr = codegen_ctx
                                    .context
                                    .i8_type()
                                    .ptr_type(inkwell::AddressSpace::default());
                                final_args[i] = i8_ptr.const_null().into();
                            }
                        } else {
                            let i8_ptr = codegen_ctx
                                .context
                                .i8_type()
                                .ptr_type(inkwell::AddressSpace::default());
                            final_args[i] = i8_ptr.const_null().into();
                        }
                    } else {
                        let i8_ptr = codegen_ctx
                            .context
                            .i8_type()
                            .ptr_type(inkwell::AddressSpace::default());
                        final_args[i] = i8_ptr.const_null().into();
                    }
                }
            }
        }
    }

    if callee == "block_on_int" && args.len() == 1 {
        if let inkwell::values::BasicValueEnum::IntValue(int_val) = args[0] {
            let i64_type = codegen_ctx.context.i64_type();
            let task_struct_type = crate::types::to_struct_type(
                func.get_type().get_param_types()[0],
                codegen_ctx.context,
            );
            let mut task = task_struct_type.get_undef();
            task = codegen_ctx
                .builder
                .build_insert_value(task, int_val, 0, "task_state")?
                .into_struct_value();
            task = codegen_ctx
                .builder
                .build_insert_value(task, i64_type.const_zero(), 1, "task_poll")?
                .into_struct_value();
            final_args[0] = task.into();
        }
    }

    let meta_args: Vec<BasicMetadataValueEnum<'ctx>> =
        final_args.iter().map(|a| (*a).into()).collect();
    let call_site = codegen_ctx
        .builder
        .build_call(func, &meta_args, "calltmp")?;
    call_site.set_call_convention(func.get_call_conventions());

    let result_val = call_site.try_as_basic_value().left();

    if let Some(target_id) = target {
        if let Some(ret_val) = result_val {
            codegen_ctx.value_cache.insert(target_id, ret_val);
        } else {
            let dummy_void_val = codegen_ctx.context.i64_type().const_zero().into();
            codegen_ctx.value_cache.insert(target_id, dummy_void_val);
        }
    }

    Ok(result_val)
}
