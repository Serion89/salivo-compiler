// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// Salivo Runtime ABI bindings and lazy function declaration.
///
/// Manages the declaration and lookup of Salivo runtime intrinsics (allocation, ARC, output),
/// ensuring functions are declared lazily and registered exactly once.
use crate::context::SalivoCodegenContext;
use crate::diagnostics::BackendError;
use inkwell::values::FunctionValue;

/// Manages lazy runtime function declarations.
pub struct RuntimeBinder<'a, 'ctx> {
    codegen_ctx: &'a mut SalivoCodegenContext<'ctx>,
}

impl<'a, 'ctx> RuntimeBinder<'a, 'ctx> {
    pub fn new(codegen_ctx: &'a mut SalivoCodegenContext<'ctx>) -> Self {
        Self { codegen_ctx }
    }

    /// Retrieve or lazily declare `malloc(i64 size) -> i8*`.
    pub fn get_or_declare_alloc(&mut self) -> Result<FunctionValue<'ctx>, BackendError> {
        if let Some(func) = self.codegen_ctx.functions.get_by_name("malloc") {
            return Ok(func);
        }

        let i8_ptr_type = self
            .codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::from(0));
        let i64_type = self.codegen_ctx.context.i64_type();
        let fn_type = i8_ptr_type.fn_type(&[i64_type.into()], false);

        let func = self
            .codegen_ctx
            .module
            .add_function("malloc", fn_type, None);
        self.codegen_ctx
            .functions
            .register("malloc".to_string(), func);
        Ok(func)
    }

    /// Retrieve or lazily declare `salivo_free(i8* ptr) -> void`.
    pub fn get_or_declare_free(&mut self) -> Result<FunctionValue<'ctx>, BackendError> {
        if let Some(func) = self.codegen_ctx.functions.get_by_name("salivo_free") {
            return Ok(func);
        }

        let i8_ptr_type = self
            .codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::from(0));
        let void_type = self.codegen_ctx.context.void_type();
        let fn_type = void_type.fn_type(&[i8_ptr_type.into()], false);

        let func = self
            .codegen_ctx
            .module
            .add_function("salivo_free", fn_type, None);
        self.codegen_ctx
            .functions
            .register("salivo_free".to_string(), func);
        Ok(func)
    }

    /// Retrieve or lazily declare `printf(i8* fmt, ...) -> i32`.
    pub fn get_or_declare_printf(&mut self) -> Result<FunctionValue<'ctx>, BackendError> {
        if let Some(func) = self.codegen_ctx.functions.get_by_name("printf") {
            return Ok(func);
        }

        let i8_ptr_type = self
            .codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::from(0));
        let i32_type = self.codegen_ctx.context.i32_type();
        let fn_type = i32_type.fn_type(&[i8_ptr_type.into()], true); // Variadic

        let func = self
            .codegen_ctx
            .module
            .add_function("printf", fn_type, None);
        self.codegen_ctx
            .functions
            .register("printf".to_string(), func);
        Ok(func)
    }

    /// Retrieve or lazily declare `puts(i8* str) -> i32`.
    pub fn get_or_declare_puts(&mut self) -> Result<FunctionValue<'ctx>, BackendError> {
        if let Some(func) = self.codegen_ctx.functions.get_by_name("puts") {
            return Ok(func);
        }

        let i8_ptr_type = self
            .codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::from(0));
        let i32_type = self.codegen_ctx.context.i32_type();
        let fn_type = i32_type.fn_type(&[i8_ptr_type.into()], false);

        let func = self.codegen_ctx.module.add_function("puts", fn_type, None);
        self.codegen_ctx
            .functions
            .register("puts".to_string(), func);
        Ok(func)
    }

    /// Retrieve or lazily declare `strlen(i8* str) -> i64`.
    pub fn get_or_declare_strlen(&mut self) -> Result<FunctionValue<'ctx>, BackendError> {
        if let Some(func) = self.codegen_ctx.functions.get_by_name("strlen") {
            return Ok(func);
        }

        let i8_ptr_type = self
            .codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::from(0));
        let i64_type = self.codegen_ctx.context.i64_type();
        let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);

        let func = self
            .codegen_ctx
            .module
            .add_function("strlen", fn_type, None);
        self.codegen_ctx
            .functions
            .register("strlen".to_string(), func);
        Ok(func)
    }

    /// Retrieve or lazily declare `strcpy(i8* dest, i8* src) -> i8*`.
    pub fn get_or_declare_strcpy(&mut self) -> Result<FunctionValue<'ctx>, BackendError> {
        if let Some(func) = self.codegen_ctx.functions.get_by_name("strcpy") {
            return Ok(func);
        }

        let i8_ptr_type = self
            .codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::from(0));
        let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into(), i8_ptr_type.into()], false);

        let func = self
            .codegen_ctx
            .module
            .add_function("strcpy", fn_type, None);
        self.codegen_ctx
            .functions
            .register("strcpy".to_string(), func);
        Ok(func)
    }

    /// Retrieve or lazily declare `strcat(i8* dest, i8* src) -> i8*`.
    pub fn get_or_declare_strcat(&mut self) -> Result<FunctionValue<'ctx>, BackendError> {
        if let Some(func) = self.codegen_ctx.functions.get_by_name("strcat") {
            return Ok(func);
        }

        let i8_ptr_type = self
            .codegen_ctx
            .context
            .i8_type()
            .ptr_type(inkwell::AddressSpace::from(0));
        let fn_type = i8_ptr_type.fn_type(&[i8_ptr_type.into(), i8_ptr_type.into()], false);

        let func = self
            .codegen_ctx
            .module
            .add_function("strcat", fn_type, None);
        self.codegen_ctx
            .functions
            .register("strcat".to_string(), func);
        Ok(func)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::TargetConfig;
    use inkwell::context::Context;

    fn setup_context(ctx: &Context) -> SalivoCodegenContext<'_> {
        let config = TargetConfig::default();
        let model = Box::leak(Box::new(salivo_semantic::analyzer::SemanticModel::new()));
        SalivoCodegenContext::new(ctx, "test_module", &config, model).unwrap()
    }

    #[test]
    fn test_runtime_lazy_declarations() {
        let ctx = Context::create();
        let mut codegen = setup_context(&ctx);
        let mut binder = RuntimeBinder::new(&mut codegen);

        // First call should declare
        let f1 = binder.get_or_declare_alloc().unwrap();
        assert_eq!(f1.get_name().to_str().unwrap(), "malloc");

        // Second call should fetch cached declaration
        let f2 = binder.get_or_declare_alloc().unwrap();
        assert_eq!(f1, f2);
    }
}
