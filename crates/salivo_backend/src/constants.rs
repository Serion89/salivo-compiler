// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// MirConstant → LLVM constant value lowering.
///
/// This module converts integer, float, boolean, char, and string constants
/// from Salivo's IR into their corresponding LLVM `BasicValueEnum` representations.
use crate::diagnostics::BackendError;
use crate::globals::GlobalRegistry;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::values::BasicValueEnum;
use salivo_ir::mir::MirConstant;

/// Responsible for converting Salivo constants into LLVM constant values.
pub struct ConstantLowerer<'ctx> {
    context: &'ctx Context,
}

impl<'ctx> ConstantLowerer<'ctx> {
    /// Creates a new ConstantLowerer.
    pub fn new(context: &'ctx Context) -> Self {
        Self { context }
    }

    /// Lowers a Salivo `MirConstant` into an LLVM `BasicValueEnum`.
    ///
    /// For string literals, it uses the provided `GlobalRegistry` and `Builder`
    /// to deduplicate and emit the string as a global constant array.
    pub fn lower_constant(
        &self,
        constant: &MirConstant,
        builder: &Builder<'ctx>,
        globals: &mut GlobalRegistry<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, BackendError> {
        match constant {
            MirConstant::Int(v) => {
                // We map Salivo's int to LLVM i64
                let llvm_type = self.context.i64_type();
                // Sign extend flag set to true
                Ok(llvm_type.const_int(*v as u64, true).into())
            }
            MirConstant::Float(v) => {
                // Float in Salivo defaults to f64_type to match SemanticType::Float
                let llvm_type = self.context.f64_type();
                Ok(llvm_type.const_float(*v).into())
            }
            MirConstant::Bool(v) => {
                let llvm_type = self.context.bool_type();
                Ok(llvm_type.const_int(*v as u64, false).into())
            }
            MirConstant::Char(v) => {
                // Char is 8-bit in Salivo
                let llvm_type = self.context.i8_type();
                Ok(llvm_type.const_int(*v as u64, false).into())
            }
            MirConstant::String(s) => {
                // Lowers string literals to global i8 pointers.
                // Reuses existing globals via the registry.
                let ptr = globals.get_or_create_string(builder, s);
                Ok(ptr.into())
            }
        }
    }

    /// Creates an LLVM null pointer for a given LLVM pointer type.
    ///
    /// This supports lowering null values for reference types (Strings, Structs, Arrays),
    /// though `MirConstant` doesn't explicitly have a `Null` variant yet.
    pub fn lower_null(&self, ptr_type: inkwell::types::PointerType<'ctx>) -> BasicValueEnum<'ctx> {
        ptr_type.const_null().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inkwell::context::Context;
    use salivo_ir::mir::MirConstant;

    #[test]
    fn test_primitive_constants() {
        let context = Context::create();
        let lowerer = ConstantLowerer::new(&context);
        let builder = context.create_builder();
        let mut globals = GlobalRegistry::new();

        let c_int = lowerer
            .lower_constant(&MirConstant::Int(42), &builder, &mut globals)
            .unwrap();
        assert!(c_int.is_int_value());

        let c_bool = lowerer
            .lower_constant(&MirConstant::Bool(true), &builder, &mut globals)
            .unwrap();
        assert!(c_bool.is_int_value()); // LLVM bools are i1

        let c_float = lowerer
            .lower_constant(
                &MirConstant::Float(std::f64::consts::PI),
                &builder,
                &mut globals,
            )
            .unwrap();
        assert!(c_float.is_float_value());
    }

    #[test]
    fn test_string_interning() {
        let context = Context::create();
        let module = context.create_module("test_module");
        let builder = context.create_builder();
        let mut globals = GlobalRegistry::new();
        let lowerer = ConstantLowerer::new(&context);

        // Dummy block to satisfy builder string emission requirements in some inkwell versions
        let dummy_fn_type = context.void_type().fn_type(&[], false);
        let dummy_fn = module.add_function("dummy", dummy_fn_type, None);
        let basic_block = context.append_basic_block(dummy_fn, "entry");
        builder.position_at_end(basic_block);

        let str1 = lowerer
            .lower_constant(
                &MirConstant::String("hello".to_string()),
                &builder,
                &mut globals,
            )
            .unwrap();
        let str2 = lowerer
            .lower_constant(
                &MirConstant::String("hello".to_string()),
                &builder,
                &mut globals,
            )
            .unwrap();

        // Ensure both string constants mapped to the exact same pointer value
        assert_eq!(str1.into_pointer_value(), str2.into_pointer_value());
    }
}
