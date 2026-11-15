// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// SemanticType → LLVM Type lowering with interning.
///
/// This module provides cached conversion from Salivo's `SemanticType` to
/// LLVM `BasicTypeEnum`, ensuring each type is constructed exactly once.
use crate::diagnostics::BackendError;
use inkwell::context::Context;
use inkwell::types::{AnyTypeEnum, BasicMetadataTypeEnum, BasicTypeEnum};
use salivo_semantic::types::SemanticType;
use std::collections::HashMap;

/// Responsible for converting Salivo semantic types into LLVM types.
///
/// Maintains an internal cache to ensure identical semantic types
/// map to the exact same LLVM type instances, preventing duplicate work.
use inkwell::targets::TargetData;

pub struct TypeLowerer<'ctx> {
    context: &'ctx Context,
    semantic_model: &'ctx salivo_semantic::analyzer::SemanticModel,
    target_data: TargetData,
    cache: HashMap<SemanticType, BasicTypeEnum<'ctx>>,
}

pub fn const_zero_of_basic_type<'a>(
    basic_type: inkwell::types::BasicTypeEnum<'a>,
) -> inkwell::values::BasicValueEnum<'a> {
    match basic_type {
        inkwell::types::BasicTypeEnum::IntType(i) => i.const_zero().into(),
        inkwell::types::BasicTypeEnum::FloatType(f) => f.const_zero().into(),
        inkwell::types::BasicTypeEnum::PointerType(p) => p.const_null().into(),
        inkwell::types::BasicTypeEnum::StructType(s) => s.const_zero().into(),
        inkwell::types::BasicTypeEnum::ArrayType(a) => a.const_zero().into(),
        inkwell::types::BasicTypeEnum::VectorType(v) => v.const_zero().into(),
    }
}

impl<'ctx> TypeLowerer<'ctx> {
    /// Creates a new TypeLowerer.
    pub fn new(
        context: &'ctx Context,
        semantic_model: &'ctx salivo_semantic::analyzer::SemanticModel,
        target_data: TargetData,
    ) -> Self {
        Self {
            context,
            semantic_model,
            target_data,
            cache: HashMap::new(),
        }
    }

    /// Lowers a Salivo SemanticType into a default LLVM BasicValueEnum (const zero).
    pub fn lower_default_value(
        &mut self,
        ty: &SemanticType,
    ) -> Result<inkwell::values::BasicValueEnum<'ctx>, BackendError> {
        if let Some(basic_type) = self.lower_type(ty)? {
            let val: inkwell::values::BasicValueEnum<'ctx> = match basic_type {
                BasicTypeEnum::IntType(i) => i.const_zero().into(),
                BasicTypeEnum::FloatType(f) => f.const_zero().into(),
                BasicTypeEnum::PointerType(p) => p.const_null().into(),
                BasicTypeEnum::StructType(s) => s.const_zero().into(),
                BasicTypeEnum::ArrayType(a) => a.const_zero().into(),
                BasicTypeEnum::VectorType(v) => v.const_zero().into(),
            };
            Ok(val)
        } else {
            Ok(self.context.i64_type().const_zero().into())
        }
    }

    /// Lowers a Salivo SemanticType into an LLVM BasicTypeEnum.
    ///
    /// Returns `None` if the type is `Void`, which cannot be represented as a `BasicTypeEnum`.
    /// For function signatures, `Void` must be handled separately.
    pub fn lower_type(
        &mut self,
        ty: &SemanticType,
    ) -> Result<Option<BasicTypeEnum<'ctx>>, BackendError> {
        if matches!(ty, SemanticType::Void) {
            return Ok(None);
        }

        if let Some(cached) = self.cache.get(ty) {
            return Ok(Some(*cached));
        }

        let llvm_type = self.compute_llvm_type(ty)?;
        self.cache.insert(ty.clone(), llvm_type);
        Ok(Some(llvm_type))
    }

    /// Internal method to compute the LLVM type.
    fn compute_llvm_type(
        &mut self,
        ty: &SemanticType,
    ) -> Result<BasicTypeEnum<'ctx>, BackendError> {
        match ty {
            SemanticType::Bool => Ok(self.context.bool_type().into()),
            SemanticType::Char => Ok(self.context.i8_type().into()), // Char is 8-bit in Salivo
            SemanticType::Byte => Ok(self.context.i8_type().into()),
            SemanticType::Short => Ok(self.context.i16_type().into()),
            SemanticType::Int => Ok(self.context.i64_type().into()), // Based on previous codegen.rs (int is i64)
            SemanticType::Long => Ok(self.context.i64_type().into()),
            SemanticType::Float => Ok(self.context.f64_type().into()),
            SemanticType::Double => Ok(self.context.f64_type().into()),
            SemanticType::String => {
                let mangled_name = "struct.String";
                if let Some(struct_ty) = self.context.get_struct_type(mangled_name) {
                    return Ok(struct_ty.into());
                }
                let i8_ptr = self
                    .context
                    .i8_type()
                    .ptr_type(inkwell::AddressSpace::from(0));
                let i64_type = self.context.i64_type();
                let string_struct = self.context.opaque_struct_type(mangled_name);
                string_struct.set_body(&[i8_ptr.into(), i64_type.into(), i64_type.into()], false);
                Ok(string_struct.into())
            }
            SemanticType::Reference { target, .. } => {
                if **target == SemanticType::String {
                    let mangled_name = "struct.StrSlice";
                    if let Some(struct_ty) = self.context.get_struct_type(mangled_name) {
                        return Ok(struct_ty.into());
                    }
                    let i8_ptr = self
                        .context
                        .i8_type()
                        .ptr_type(inkwell::AddressSpace::from(0));
                    let i64_type = self.context.i64_type();
                    let slice_struct = self.context.opaque_struct_type(mangled_name);
                    slice_struct.set_body(&[i8_ptr.into(), i64_type.into()], false);
                    Ok(slice_struct.into())
                } else {
                    Ok(self
                        .context
                        .i8_type()
                        .ptr_type(inkwell::AddressSpace::from(0))
                        .into())
                }
            }
            SemanticType::Struct(name) => {
                let mangled_name = format!("struct.{}", name);
                if let Some(struct_ty) = self.context.get_struct_type(&mangled_name) {
                    return Ok(struct_ty.into());
                }

                let opaque = self.context.opaque_struct_type(&mangled_name);
                self.cache.insert(ty.clone(), opaque.into());

                let mut sorted_types: Vec<_> = self.semantic_model.types.iter().collect();
                sorted_types.sort_by_key(|(k, _)| k.as_str());

                let symbol_opt = self
                    .semantic_model
                    .types
                    .get(name)
                    .or_else(|| {
                        sorted_types.iter().find_map(|(fqn, sym)| {
                            if fqn.ends_with(&format!(".{}", name)) && !fqn.starts_with("std_") {
                                Some(*sym)
                            } else {
                                None
                            }
                        })
                    })
                    .or_else(|| {
                        sorted_types.iter().find_map(|(fqn, sym)| {
                            if fqn.ends_with(&format!(".{}", name)) {
                                Some(*sym)
                            } else {
                                None
                            }
                        })
                    });

                if let Some(salivo_semantic::symbol_table::Symbol::Struct { fields, .. }) =
                    symbol_opt
                {
                    let is_hash_map = name == "HashMap"
                        || name.ends_with(".HashMap")
                        || name.starts_with("HashMap_")
                        || name.contains(".HashMap_");
                    let sorted_fields: Vec<(&String, &salivo_semantic::types::SemanticType)> =
                        if name == "String" || name.ends_with(".String") {
                            let f_order = ["ptr", "len", "cap"];
                            f_order
                                .iter()
                                .filter_map(|&f| fields.get_key_value(&f.to_string()))
                                .collect()
                        } else if name == "StrSlice"
                            || name.ends_with(".StrSlice")
                            || name == "ByteSlice"
                            || name.ends_with(".ByteSlice")
                        {
                            let f_order = ["ptr", "len"];
                            f_order
                                .iter()
                                .filter_map(|&f| fields.get_key_value(&f.to_string()))
                                .collect()
                        } else if is_hash_map {
                            let f_order = ["buckets_address", "bucket_count", "length"];
                            f_order
                                .iter()
                                .filter_map(|&f| fields.get_key_value(&f.to_string()))
                                .collect()
                        } else {
                            fields.iter().collect()
                        };
                    let mut llvm_fields = Vec::new();
                    for (_, fty) in sorted_fields {
                        if let Some(lfty) = self.lower_type(fty)? {
                            llvm_fields.push(lfty);
                        }
                    }
                    opaque.set_body(&llvm_fields, false);
                }
                Ok(opaque.into())
            }
            SemanticType::Enum(name) => {
                let mangled_name = format!("enum.{}", name);
                if let Some(struct_ty) = self.context.get_struct_type(&mangled_name) {
                    return Ok(struct_ty.into());
                }

                let opaque = self.context.opaque_struct_type(&mangled_name);
                self.cache.insert(ty.clone(), opaque.into());

                if let Some(salivo_semantic::symbol_table::Symbol::Enum { variants, .. }) =
                    self.semantic_model.types.get(name)
                {
                    let mut max_payload_size: u64 = 0;
                    for variant_kind in variants.values() {
                        use salivo_semantic::symbol_table::EnumVariantKind;
                        let payload_size = match variant_kind {
                            EnumVariantKind::Unit => 0,
                            EnumVariantKind::Tuple(types) => {
                                let mut total = 0u64;
                                for t in types {
                                    if let Some(llvm_ty) = self.lower_type(t)? {
                                        if llvm_ty.is_struct_type()
                                            && llvm_ty.into_struct_type().is_opaque()
                                        {
                                            let ptr_ty = llvm_ty
                                                .into_struct_type()
                                                .ptr_type(inkwell::AddressSpace::default());
                                            let ptr_enum: inkwell::types::BasicTypeEnum =
                                                ptr_ty.into();
                                            total += self.target_data.get_store_size(&ptr_enum);
                                        } else {
                                            total += self.target_data.get_store_size(&llvm_ty);
                                        }
                                    }
                                }
                                total
                            }
                            EnumVariantKind::Struct(fields) => {
                                let mut total = 0u64;
                                for t in fields.values() {
                                    if let Some(llvm_ty) = self.lower_type(t)? {
                                        if llvm_ty.is_struct_type()
                                            && llvm_ty.into_struct_type().is_opaque()
                                        {
                                            let ptr_ty = llvm_ty
                                                .into_struct_type()
                                                .ptr_type(inkwell::AddressSpace::default());
                                            let ptr_enum: inkwell::types::BasicTypeEnum =
                                                ptr_ty.into();
                                            total += self.target_data.get_store_size(&ptr_enum);
                                        } else {
                                            total += self.target_data.get_store_size(&llvm_ty);
                                        }
                                    }
                                }
                                total
                            }
                        };
                        if payload_size > max_payload_size {
                            max_payload_size = payload_size;
                        }
                    }

                    let tag_type = self.context.i32_type();
                    if max_payload_size > 0 {
                        let payload_type =
                            self.context.i8_type().array_type(max_payload_size as u32);
                        opaque.set_body(&[tag_type.into(), payload_type.into()], false);
                    } else {
                        opaque.set_body(&[tag_type.into()], false);
                    }
                }
                Ok(opaque.into())
            }
            SemanticType::Tuple(types) => {
                let mut llvm_types = Vec::new();
                for t in types {
                    if let Some(lt) = self.lower_type(t)? {
                        llvm_types.push(lt);
                    }
                }
                let struct_type = self.context.struct_type(&llvm_types, false);
                Ok(struct_type.into())
            }
            SemanticType::Function {
                params: _,
                return_type: _,
                ..
            } => {
                // Return generic function pointer type (i8*)
                Ok(self
                    .context
                    .i8_type()
                    .ptr_type(inkwell::AddressSpace::default())
                    .into())
            }
            SemanticType::TypeParameter(_) => Ok(self
                .context
                .i8_type()
                .ptr_type(inkwell::AddressSpace::default())
                .into()),
            SemanticType::AnonymousStruct(fields) => {
                let mut llvm_fields = Vec::new();
                for (_, fty) in fields {
                    if let Some(lfty) = self.lower_type(fty)? {
                        llvm_fields.push(lfty);
                    }
                }
                let struct_ty = self.context.struct_type(&llvm_fields, false);
                Ok(struct_ty.into())
            }
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } => {
                let mut sorted_types: Vec<_> = self.semantic_model.types.iter().collect();
                sorted_types.sort_by_key(|(k, _)| k.as_str());

                let symbol_opt = self
                    .semantic_model
                    .types
                    .get(base_name)
                    .or_else(|| {
                        sorted_types.iter().find_map(|(fqn, sym)| {
                            if (fqn == &base_name || fqn.ends_with(&format!(".{}", base_name)))
                                && !fqn.starts_with("std_")
                            {
                                Some(*sym)
                            } else {
                                None
                            }
                        })
                    })
                    .or_else(|| {
                        sorted_types.iter().find_map(|(fqn, sym)| {
                            if fqn == &base_name || fqn.ends_with(&format!(".{}", base_name)) {
                                Some(*sym)
                            } else {
                                None
                            }
                        })
                    });

                let is_enum = matches!(
                    symbol_opt,
                    Some(salivo_semantic::symbol_table::Symbol::Enum { .. })
                );

                let mangled_name = if is_enum {
                    format!(
                        "enum.{}",
                        salivo_semantic::types::mangle_generic_name(base_name, type_args)
                    )
                } else {
                    format!(
                        "struct.{}",
                        salivo_semantic::types::mangle_generic_name(base_name, type_args)
                    )
                };

                if let Some(struct_ty) = self.context.get_struct_type(&mangled_name) {
                    return Ok(struct_ty.into());
                }

                let opaque = self.context.opaque_struct_type(&mangled_name);
                self.cache.insert(ty.clone(), opaque.into());

                if let Some(symbol) = symbol_opt {
                    match symbol {
                        salivo_semantic::symbol_table::Symbol::Struct {
                            type_parameters,
                            fields,
                            ..
                        } => {
                            let mut env = std::collections::HashMap::new();
                            for (i, tp) in type_parameters.iter().enumerate() {
                                env.insert(tp.name.clone(), type_args[i].clone());
                            }

                            let ordered_fields: Vec<_> = fields.iter().collect();
                            let mut llvm_fields = Vec::new();
                            for (_, fty) in ordered_fields {
                                let subbed = fty.substitute(&env);
                                if let Some(lfty) = self.lower_type(&subbed)? {
                                    llvm_fields.push(lfty);
                                }
                            }
                            opaque.set_body(&llvm_fields, false);
                        }
                        salivo_semantic::symbol_table::Symbol::Enum {
                            type_parameters,
                            variants,
                            ..
                        } => {
                            let mut env = std::collections::HashMap::new();
                            for (i, tp) in type_parameters.iter().enumerate() {
                                env.insert(tp.name.clone(), type_args[i].clone());
                            }

                            let mut max_payload_size: u64 = 0;
                            for variant_kind in variants.values() {
                                use salivo_semantic::symbol_table::EnumVariantKind;
                                let payload_size = match variant_kind {
                                    EnumVariantKind::Unit => 0,
                                    EnumVariantKind::Tuple(types) => {
                                        let mut total = 0u64;
                                        for t in types {
                                            let subbed = t.substitute(&env);
                                            if let Some(llvm_ty) = self.lower_type(&subbed)? {
                                                if llvm_ty.is_struct_type()
                                                    && llvm_ty.into_struct_type().is_opaque()
                                                {
                                                    let ptr_ty = llvm_ty
                                                        .into_struct_type()
                                                        .ptr_type(inkwell::AddressSpace::default());
                                                    let ptr_enum: inkwell::types::BasicTypeEnum =
                                                        ptr_ty.into();
                                                    total +=
                                                        self.target_data.get_store_size(&ptr_enum);
                                                } else {
                                                    total +=
                                                        self.target_data.get_store_size(&llvm_ty);
                                                }
                                            }
                                        }
                                        total
                                    }
                                    EnumVariantKind::Struct(fields) => {
                                        let mut total = 0u64;
                                        for t in fields.values() {
                                            let subbed = t.substitute(&env);
                                            if let Some(llvm_ty) = self.lower_type(&subbed)? {
                                                if llvm_ty.is_struct_type()
                                                    && llvm_ty.into_struct_type().is_opaque()
                                                {
                                                    let ptr_ty = llvm_ty
                                                        .into_struct_type()
                                                        .ptr_type(inkwell::AddressSpace::default());
                                                    let ptr_enum: inkwell::types::BasicTypeEnum =
                                                        ptr_ty.into();
                                                    total +=
                                                        self.target_data.get_store_size(&ptr_enum);
                                                } else {
                                                    total +=
                                                        self.target_data.get_store_size(&llvm_ty);
                                                }
                                            }
                                        }
                                        total
                                    }
                                };
                                if payload_size > max_payload_size {
                                    max_payload_size = payload_size;
                                }
                            }

                            let tag_type = self.context.i32_type();
                            if max_payload_size > 0 {
                                let payload_type =
                                    self.context.i8_type().array_type(max_payload_size as u32);
                                opaque.set_body(&[tag_type.into(), payload_type.into()], false);
                            } else {
                                opaque.set_body(&[tag_type.into()], false);
                            }
                        }
                        _ => {}
                    }
                }

                Ok(opaque.into())
            }
            SemanticType::Future(_inner) => {
                let ptr_ty = self
                    .context
                    .i8_type()
                    .ptr_type(inkwell::AddressSpace::default());
                let struct_ty = self
                    .context
                    .struct_type(&[ptr_ty.into(), ptr_ty.into()], false);
                Ok(struct_ty.into())
            }
            SemanticType::Unknown => {
                let ptr_ty = self
                    .context
                    .i8_type()
                    .ptr_type(inkwell::AddressSpace::default());
                Ok(ptr_ty.into())
            }
            SemanticType::Void => unreachable!(
                "Void should be handled by lower_type before calling compute_llvm_type"
            ),
            SemanticType::AssociatedType { .. } => {
                unreachable!("Associated types must be normalized before lowering to LLVM IR")
            }
            SemanticType::Module(_) => unreachable!("Modules are not valid LLVM types"),
        }
    }

    /// Lowers a SemanticType specifically for use as a function return type.
    ///
    /// LLVM handles Void differently for function return types.
    pub fn lower_return_type(
        &mut self,
        ty: &SemanticType,
    ) -> Result<AnyTypeEnum<'ctx>, BackendError> {
        if matches!(ty, SemanticType::Void) {
            Ok(self.context.void_type().into())
        } else {
            let basic_type = self.lower_type(ty)?.unwrap();
            let any_type: AnyTypeEnum<'ctx> = match basic_type {
                BasicTypeEnum::IntType(t) => t.into(),
                BasicTypeEnum::FloatType(t) => t.into(),
                BasicTypeEnum::PointerType(t) => t.into(),
                BasicTypeEnum::ArrayType(t) => t.into(),
                BasicTypeEnum::StructType(t) => t.into(),
                BasicTypeEnum::VectorType(t) => t.into(),
            };
            Ok(any_type)
        }
    }

    /// Lowers a list of SemanticTypes specifically for use as function parameters.
    pub fn lower_param_types(
        &mut self,
        params: &[SemanticType],
    ) -> Result<Vec<BasicMetadataTypeEnum<'ctx>>, BackendError> {
        let mut llvm_params = Vec::with_capacity(params.len());
        for p in params {
            let basic_type =
                self.lower_type(p)?
                    .ok_or_else(|| BackendError::TypeLoweringError {
                        type_name: p.to_string(),
                        reason: "Void cannot be used as a parameter type".to_string(),
                    })?;
            llvm_params.push(basic_type.into());
        }
        Ok(llvm_params)
    }
}

/// Safely converts a BasicTypeEnum to StructType, returning a dummy struct type if not a StructType.
pub fn to_struct_type<'ctx>(
    ty: inkwell::types::BasicTypeEnum<'ctx>,
    context: &'ctx Context,
) -> inkwell::types::StructType<'ctx> {
    match ty {
        inkwell::types::BasicTypeEnum::StructType(s) => s,
        _ => context.struct_type(&[context.i64_type().into()], false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::TargetConfig;
    use inkwell::context::Context;

    fn make_lowerer(ctx: &Context) -> TypeLowerer<'_> {
        let model = Box::leak(Box::new(salivo_semantic::analyzer::SemanticModel::new()));
        let config = TargetConfig::default();
        let tm = crate::target::create_target_machine(&config).unwrap();
        TypeLowerer::new(ctx, model, tm.get_target_data())
    }

    #[test]
    fn test_primitive_lowering() {
        let context = Context::create();
        let mut lowerer = make_lowerer(&context);

        let t_int = lowerer.lower_type(&SemanticType::Int).unwrap().unwrap();
        assert!(t_int.is_int_type());
        assert_eq!(t_int.into_int_type().get_bit_width(), 64);

        let t_float = lowerer.lower_type(&SemanticType::Float).unwrap().unwrap();
        assert!(t_float.is_float_type());
    }

    #[test]
    fn test_void_lowering() {
        let context = Context::create();
        let mut lowerer = make_lowerer(&context);

        let t_void = lowerer.lower_type(&SemanticType::Void).unwrap();
        assert!(t_void.is_none());

        let ret_void = lowerer.lower_return_type(&SemanticType::Void).unwrap();
        assert!(ret_void.is_void_type());
    }

    #[test]
    fn test_cache_reuse() {
        let context = Context::create();
        let mut lowerer = make_lowerer(&context);

        let t1 = lowerer.lower_type(&SemanticType::Int).unwrap().unwrap();
        let t2 = lowerer.lower_type(&SemanticType::Int).unwrap().unwrap();

        assert_eq!(t1, t2);
        assert_eq!(lowerer.cache.len(), 1);
    }
}
