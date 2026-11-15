// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// SSA Variable Assignment lowering.
use crate::context::SalivoCodegenContext;
use crate::diagnostics::BackendError;
use inkwell::values::BasicValueEnum;
use salivo_ir::ssa::SsaVariableId;

/// Lowers an SSA assignment `target = operand`.
pub fn lower_assignment<'ctx>(
    codegen_ctx: &mut SalivoCodegenContext<'ctx>,
    target: SsaVariableId,
    value: BasicValueEnum<'ctx>,
) -> Result<(), BackendError> {
    codegen_ctx.value_cache.insert(target, value);
    Ok(())
}
