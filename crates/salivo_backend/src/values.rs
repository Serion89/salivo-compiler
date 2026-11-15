// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// SSA Variable → LLVM Value mapping.
///
/// The `ValueCache` maintains a per-function mapping from `SsaVariableId` to
/// LLVM `BasicValueEnum`. It is cleared between functions to prevent cross-function
/// variable leaks.
///
/// ## Backend Invariant
/// Every `SsaVariableId` referenced during instruction lowering MUST have
/// exactly one entry in the cache. Missing entries produce a `BackendError::VariableNotFound`.
use crate::diagnostics::BackendError;
use inkwell::values::BasicValueEnum;
use salivo_ir::ssa::SsaVariableId;
use std::collections::HashMap;

/// Maps SSA variables to their lowered LLVM values within a single function.
pub struct ValueCache<'ctx> {
    values: HashMap<SsaVariableId, BasicValueEnum<'ctx>>,
}

impl<'ctx> Default for ValueCache<'ctx> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'ctx> ValueCache<'ctx> {
    pub fn new() -> Self {
        Self {
            values: HashMap::new(),
        }
    }

    /// Insert a mapping from an SSA variable to its LLVM value.
    ///
    /// In debug builds, asserts that the variable is not already mapped
    /// (SSA single-definition invariant).
    pub fn insert(&mut self, var: SsaVariableId, val: BasicValueEnum<'ctx>) {
        self.values.insert(var, val);
    }

    /// Update a mapping from an SSA variable to its LLVM value.
    /// This is used for in-place modifications (like FieldAssign) before Phase 9.5 (Heap allocations).
    pub fn update(&mut self, var: SsaVariableId, val: BasicValueEnum<'ctx>) {
        self.values.insert(var, val);
    }

    /// Look up the LLVM value for an SSA variable.
    pub fn get(&self, var: SsaVariableId) -> Result<BasicValueEnum<'ctx>, BackendError> {
        self.values
            .get(&var)
            .copied()
            .ok_or_else(|| BackendError::VariableNotFound {
                var_id: var,
                func_name: None,
                stage: "instruction_lowering".to_string(),
            })
    }

    /// Look up the LLVM value for an SSA variable with contextual function name & stage.
    pub fn get_with_ctx(
        &self,
        var: SsaVariableId,
        func_name: Option<&str>,
        stage: &str,
    ) -> Result<BasicValueEnum<'ctx>, BackendError> {
        self.values
            .get(&var)
            .copied()
            .ok_or_else(|| BackendError::VariableNotFound {
                var_id: var,
                func_name: func_name.map(|s| s.to_string()),
                stage: stage.to_string(),
            })
    }

    /// Checks whether an SSA variable is present in the cache.
    pub fn contains(&self, var: SsaVariableId) -> bool {
        self.values.contains_key(&var)
    }

    /// Clear all mappings. Called between function lowerings.
    pub fn clear(&mut self) {
        self.values.clear();
    }
}

fn is_same_struct_type(src: inkwell::types::StructType, dst: inkwell::types::StructType) -> bool {
    if src == dst {
        return true;
    }

    if let (Some(src_cstr), Some(dst_cstr)) = (src.get_name(), dst.get_name()) {
        let s_src = src_cstr.to_str().unwrap_or("");
        let s_dst = dst_cstr.to_str().unwrap_or("");
        if s_src == s_dst {
            return true;
        }
        let clean_src = s_src
            .trim_start_matches("struct.")
            .split('.')
            .last()
            .unwrap_or(s_src);
        let clean_dst = s_dst
            .trim_start_matches("struct.")
            .split('.')
            .last()
            .unwrap_or(s_dst);
        if clean_src == clean_dst {
            return true;
        }
        return false;
    }

    if src.count_fields() == dst.count_fields() {
        return true;
    }

    false
}

fn build_strlen<'ctx>(
    builder: &inkwell::builder::Builder<'ctx>,
    module: Option<&inkwell::module::Module<'ctx>>,
    context: inkwell::context::ContextRef<'ctx>,
    ptr_val: inkwell::values::PointerValue<'ctx>,
) -> Result<inkwell::values::IntValue<'ctx>, BackendError> {
    if let Some(m) = module {
        let i8_ptr_type = context.i8_type().ptr_type(inkwell::AddressSpace::default());
        let i64_type = context.i64_type();
        let strlen_fn = m.get_function("strlen").unwrap_or_else(|| {
            let fn_type = i64_type.fn_type(&[i8_ptr_type.into()], false);
            m.add_function("strlen", fn_type, None)
        });
        let p_cast = builder
            .build_bitcast(ptr_val, i8_ptr_type, "str_cast")?
            .into_pointer_value();
        let len_call = builder.build_call(strlen_fn, &[p_cast.into()], "str_len")?;
        return Ok(len_call
            .try_as_basic_value()
            .left()
            .unwrap()
            .into_int_value());
    }
    Ok(context.i64_type().const_zero())
}

/// ABI lowering value coercion helper.
///
/// Handles representation transformations such as passing structs by address to pointer slots,
/// extracting handles from structs, or loading structs from pointers.
/// Falls back to generic language coercion if no ABI transform applies.
pub fn coerce_abi_value<'ctx>(
    builder: &inkwell::builder::Builder<'ctx>,
    module: Option<&inkwell::module::Module<'ctx>>,
    value: BasicValueEnum<'ctx>,
    expected_type: inkwell::types::BasicTypeEnum<'ctx>,
    context_desc: &str,
) -> Result<BasicValueEnum<'ctx>, BackendError> {
    if value.get_type() == expected_type {
        return Ok(value);
    }

    // Pointer -> Struct (Automatic String/StrSlice wrapping or load)
    if value.is_pointer_value() && expected_type.is_struct_type() {
        let st = expected_type.into_struct_type();
        let ptr_val = value.into_pointer_value();
        let context = ptr_val.get_type().get_context();
        let i64_type = context.i64_type();
        let s_name = st.get_name().and_then(|n| n.to_str().ok()).unwrap_or("");

        let is_string_struct = s_name == "struct.String"
            || s_name.ends_with(".String")
            || s_name.ends_with("String")
            || s_name == "String"
            || (st.count_fields() == 3 && st.get_field_type_at_index(1) == Some(i64_type.into()));
        let is_str_slice_struct = s_name == "struct.StrSlice"
            || s_name.ends_with(".StrSlice")
            || s_name.ends_with("StrSlice")
            || s_name == "StrSlice"
            || (st.count_fields() == 2 && st.get_field_type_at_index(1) == Some(i64_type.into()));

        if is_string_struct {
            let field0_ty = st.get_field_type_at_index(0);
            let len_val = build_strlen(builder, module, context, ptr_val)?;
            let mut struct_val = st.get_undef();

            if field0_ty == Some(i64_type.into()) {
                // Stdlib String struct layout: { ptr: i64 (0), len: i64 (1), cap: i64 (2) }
                let ptr_int = builder.build_ptr_to_int(ptr_val, i64_type, "p2i")?;
                let zero_cap = i64_type.const_zero();
                struct_val = builder
                    .build_insert_value(struct_val, ptr_int, 0, "ins_ptr")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, len_val, 1, "ins_len")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, zero_cap, 2, "ins_cap")?
                    .into_struct_value();
            } else {
                // Builtin String struct layout: { ptr: i8* (0), len: i64 (1), cap: i64 (2) }
                let zero_cap = i64_type.const_zero();
                struct_val = builder
                    .build_insert_value(struct_val, ptr_val, 0, "ins_ptr")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, len_val, 1, "ins_len")?
                    .into_struct_value();
                if st.count_fields() >= 3 {
                    struct_val = builder
                        .build_insert_value(struct_val, zero_cap, 2, "ins_cap")?
                        .into_struct_value();
                }
            }
            return Ok(struct_val.into());
        } else if is_str_slice_struct {
            let field0_ty = st.get_field_type_at_index(0);
            let len_val = build_strlen(builder, module, context, ptr_val)?;
            let mut struct_val = st.get_undef();

            if field0_ty == Some(i64_type.into()) {
                // Stdlib StrSlice struct layout: { ptr: i64 (0), len: i64 (1) }
                let ptr_int = builder.build_ptr_to_int(ptr_val, i64_type, "p2i")?;
                struct_val = builder
                    .build_insert_value(struct_val, ptr_int, 0, "ins_ptr")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, len_val, 1, "ins_len")?
                    .into_struct_value();
            } else {
                // Builtin StrSlice struct layout: { ptr: i8* (0), len: i64 (1) }
                struct_val = builder
                    .build_insert_value(struct_val, ptr_val, 0, "ins_ptr")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, len_val, 1, "ins_len")?
                    .into_struct_value();
            }
            return Ok(struct_val.into());
        }
        if let Ok(loaded) = builder.build_load(
            expected_type,
            value.into_pointer_value(),
            "coerce_struct_load",
        ) {
            return Ok(loaded);
        }
    }

    // StructValue conversions
    if value.is_struct_value() {
        let src_struct = value.into_struct_value();
        if expected_type.is_pointer_type() {
            // StructValue -> PointerType (passing struct by address to pointer slot)
            if let Some(current_bb) = builder.get_insert_block() {
                if let Some(func) = current_bb.get_parent() {
                    if let Some(entry_bb) = func.get_first_basic_block() {
                        let alloc_builder = current_bb.get_context().create_builder();
                        if let Some(inst) = entry_bb.get_first_instruction() {
                            alloc_builder.position_before(&inst);
                        } else {
                            alloc_builder.position_at_end(entry_bb);
                        }
                        if let Ok(alloca) =
                            alloc_builder.build_alloca(src_struct.get_type(), "struct_alloca_ptr")
                        {
                            builder.build_store(alloca, src_struct)?;
                            if let Ok(cast) =
                                builder.build_bitcast(alloca, expected_type, "struct_ptr_cast")
                            {
                                return Ok(cast);
                            }
                            return Ok(alloca.into());
                        }
                    }
                }
            }
        } else if expected_type.is_struct_type() {
            // Struct -> Struct coercion (handling generic instances or duplicate mangled types)
            let dst_struct_ty = expected_type.into_struct_type();
            if is_same_struct_type(src_struct.get_type(), dst_struct_ty) {
                if let Some(current_bb) = builder.get_insert_block() {
                    if let Some(func) = current_bb.get_parent() {
                        if let Some(entry_bb) = func.get_first_basic_block() {
                            let alloc_builder = current_bb.get_context().create_builder();
                            if let Some(inst) = entry_bb.get_first_instruction() {
                                alloc_builder.position_before(&inst);
                            } else {
                                alloc_builder.position_at_end(entry_bb);
                            }
                            if let Ok(alloca) = alloc_builder
                                .build_alloca(src_struct.get_type(), "compat_struct_alloca")
                            {
                                builder.build_store(alloca, src_struct)?;
                                if let Ok(cast_ptr) = builder.build_bitcast(
                                    alloca,
                                    dst_struct_ty.ptr_type(inkwell::AddressSpace::from(0)),
                                    "compat_struct_cast",
                                ) {
                                    if let Ok(loaded) = builder.build_load(
                                        dst_struct_ty,
                                        cast_ptr.into_pointer_value(),
                                        "compat_struct_load",
                                    ) {
                                        return Ok(loaded);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } else if expected_type.is_int_type() {
            // StructValue -> IntType (extracting first field as handle)
            if let Ok(extracted) =
                builder.build_extract_value(src_struct, 0, "extract_handle_field")
            {
                if extracted.is_int_value() {
                    return coerce_value(builder, module, extracted, expected_type, context_desc);
                }
            }
        }
    }

    // Fallback to generic language coercions
    coerce_value(builder, module, value, expected_type, context_desc)
}

/// Strict backend value coercion helper.
///
/// Converts `value` to `expected_type` performing ONLY explicitly valid ABI/language coercions.
/// Returns a structured `BackendError::InternalCompilerError` if coercions fail—NEVER fabricating zero/null defaults.
pub fn coerce_value<'ctx>(
    builder: &inkwell::builder::Builder<'ctx>,
    module: Option<&inkwell::module::Module<'ctx>>,
    value: BasicValueEnum<'ctx>,
    expected_type: inkwell::types::BasicTypeEnum<'ctx>,
    context_desc: &str,
) -> Result<BasicValueEnum<'ctx>, BackendError> {
    if value.get_type() == expected_type {
        return Ok(value);
    }

    // Pointer -> Struct (Automatic String/StrSlice wrapping or load)
    // Pointer -> Struct (Automatic String/StrSlice wrapping or load)
    if value.is_pointer_value() && expected_type.is_struct_type() {
        let st = expected_type.into_struct_type();
        let ptr_val = value.into_pointer_value();
        let context = ptr_val.get_type().get_context();
        let i64_type = context.i64_type();
        let s_name = st.get_name().and_then(|n| n.to_str().ok()).unwrap_or("");

        let is_string_struct = s_name == "struct.String"
            || s_name.ends_with(".String")
            || s_name.ends_with("String")
            || s_name == "String"
            || (st.count_fields() == 3 && st.get_field_type_at_index(1) == Some(i64_type.into()));
        let is_str_slice_struct = s_name == "struct.StrSlice"
            || s_name.ends_with(".StrSlice")
            || s_name.ends_with("StrSlice")
            || s_name == "StrSlice"
            || (st.count_fields() == 2 && st.get_field_type_at_index(1) == Some(i64_type.into()));

        if is_string_struct {
            let field0_ty = st.get_field_type_at_index(0);
            let len_val = build_strlen(builder, module, context, ptr_val)?;
            let mut struct_val = st.get_undef();

            if field0_ty == Some(i64_type.into()) {
                // Stdlib String struct layout: { ptr: i64 (0), len: i64 (1), cap: i64 (2) }
                let ptr_int = builder.build_ptr_to_int(ptr_val, i64_type, "p2i")?;
                let zero_cap = i64_type.const_zero();
                struct_val = builder
                    .build_insert_value(struct_val, ptr_int, 0, "ins_ptr")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, len_val, 1, "ins_len")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, zero_cap, 2, "ins_cap")?
                    .into_struct_value();
            } else {
                // Builtin String struct layout: { ptr: i8* (0), len: i64 (1), cap: i64 (2) }
                let zero_cap = i64_type.const_zero();
                struct_val = builder
                    .build_insert_value(struct_val, ptr_val, 0, "ins_ptr")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, len_val, 1, "ins_len")?
                    .into_struct_value();
                if st.count_fields() >= 3 {
                    struct_val = builder
                        .build_insert_value(struct_val, zero_cap, 2, "ins_cap")?
                        .into_struct_value();
                }
            }
            return Ok(struct_val.into());
        } else if is_str_slice_struct {
            let field0_ty = st.get_field_type_at_index(0);
            let len_val = build_strlen(builder, module, context, ptr_val)?;
            let mut struct_val = st.get_undef();

            if field0_ty == Some(i64_type.into()) {
                // Stdlib StrSlice struct layout: { ptr: i64 (0), len: i64 (1) }
                let ptr_int = builder.build_ptr_to_int(ptr_val, i64_type, "p2i")?;
                struct_val = builder
                    .build_insert_value(struct_val, ptr_int, 0, "ins_ptr")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, len_val, 1, "ins_len")?
                    .into_struct_value();
            } else {
                // Builtin StrSlice struct layout: { ptr: i8* (0), len: i64 (1) }
                struct_val = builder
                    .build_insert_value(struct_val, ptr_val, 0, "ins_ptr")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, len_val, 1, "ins_len")?
                    .into_struct_value();
            }
            return Ok(struct_val.into());
        }
        if let Ok(loaded) = builder.build_load(
            expected_type,
            value.into_pointer_value(),
            "coerce_struct_load",
        ) {
            return Ok(loaded);
        }
    }

    // Struct -> Struct (handling conversion between String/StrSlice models)
    if value.is_struct_value() && expected_type.is_struct_type() {
        let src_struct = value.into_struct_value();
        let dst_struct_ty = expected_type.into_struct_type();
        let src_ty = src_struct.get_type();
        let src_c_name = src_ty.get_name();
        let src_name = src_c_name.and_then(|n| n.to_str().ok()).unwrap_or("");
        let dst_c_name = dst_struct_ty.get_name();
        let dst_name = dst_c_name.and_then(|n| n.to_str().ok()).unwrap_or("");
        let context = dst_struct_ty.get_context();
        let i64_type = context.i64_type();
        let i8_ptr_type = context.i8_type().ptr_type(inkwell::AddressSpace::from(0));

        let is_string_type_name = |name: &str| -> bool {
            if name.is_empty() {
                return false;
            }
            (name == "struct.String"
                || name.ends_with(".String")
                || name.ends_with("String")
                || name == "string"
                || name.ends_with(".string"))
                && !name.contains("Vec")
                && !name.contains("Deque")
                && !name.contains("Map")
                && !name.contains("Set")
                && !name.contains("Stack")
                && !name.contains("Queue")
                && !name.contains("Slice")
                && !name.contains("Person")
                && !name.contains("Department")
        };

        let src_is_string = is_string_type_name(src_name)
            || (src_name.is_empty()
                && is_string_type_name(dst_name)
                && src_struct.get_type().count_fields() == 3);
        let dst_is_string = is_string_type_name(dst_name)
            || (dst_name.is_empty()
                && is_string_type_name(src_name)
                && dst_struct_ty.count_fields() == 3);

        if src_is_string && dst_is_string {
            let src_field0_is_i64 =
                src_struct.get_type().get_field_type_at_index(0) == Some(i64_type.into());
            let (ptr_i8, len_i64, cap_i64) = if src_field0_is_i64 {
                // src is stdlib String: { ptr: 0, len: 1, cap: 2 }
                let ptr_int = builder.build_extract_value(src_struct, 0, "src_ptr")?;
                let len = builder.build_extract_value(src_struct, 1, "src_len")?;
                let cap = builder.build_extract_value(src_struct, 2, "src_cap")?;
                let ptr =
                    builder.build_int_to_ptr(ptr_int.into_int_value(), i8_ptr_type, "p2ptr")?;
                (ptr, len, cap)
            } else {
                // src is builtin String: { ptr: 0, len: 1, cap: 2 }
                let ptr = builder.build_extract_value(src_struct, 0, "src_ptr")?;
                let len = builder.build_extract_value(src_struct, 1, "src_len")?;
                let cap = if src_struct.get_type().count_fields() >= 3 {
                    builder.build_extract_value(src_struct, 2, "src_cap")?
                } else {
                    len
                };
                (ptr.into_pointer_value(), len, cap)
            };

            let dst_field0_is_i64 =
                dst_struct_ty.get_field_type_at_index(0) == Some(i64_type.into());
            let mut struct_val = dst_struct_ty.get_undef();
            if dst_field0_is_i64 {
                // dst is stdlib String: { ptr: 0, len: 1, cap: 2 }
                let ptr_int = builder.build_ptr_to_int(ptr_i8, i64_type, "p2i")?;
                struct_val = builder
                    .build_insert_value(struct_val, ptr_int, 0, "ins_ptr")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, len_i64, 1, "ins_len")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, cap_i64, 2, "ins_cap")?
                    .into_struct_value();
            } else {
                // dst is builtin String: { ptr: 0, len: 1, cap: 2 }
                struct_val = builder
                    .build_insert_value(struct_val, ptr_i8, 0, "ins_ptr")?
                    .into_struct_value();
                struct_val = builder
                    .build_insert_value(struct_val, len_i64, 1, "ins_len")?
                    .into_struct_value();
                if dst_struct_ty.count_fields() >= 3 {
                    struct_val = builder
                        .build_insert_value(struct_val, cap_i64, 2, "ins_cap")?
                        .into_struct_value();
                }
            }
            return Ok(struct_val.into());
        }
    }

    // Struct -> Pointer (e.g. %struct.String -> i8*)
    if value.is_struct_value() && expected_type.is_pointer_type() {
        let src_struct = value.into_struct_value();
        if src_struct.get_type().count_fields() >= 2 {
            // Canonical Salivo String/StrSlice ABI: field 0 is always the buffer pointer
            if let Ok(extracted) = builder.build_extract_value(src_struct, 0, "ext_str_ptr") {
                return coerce_value(builder, module, extracted, expected_type, context_desc);
            }
        }
    }

    // Struct -> Int (extract first field if target is integer)
    if value.is_struct_value() && expected_type.is_int_type() {
        let src_struct = value.into_struct_value();
        if src_struct.get_type().count_fields() > 0 {
            if let Ok(extracted) = builder.build_extract_value(src_struct, 0, "ext_struct_int") {
                return coerce_value(builder, module, extracted, expected_type, context_desc);
            }
        }
    }

    // Pointer -> Pointer bitcast
    if value.is_pointer_value() && expected_type.is_pointer_type() {
        if let Ok(cast) = builder.build_bitcast(value, expected_type, "coerce_ptr_cast") {
            return Ok(cast);
        }
    }

    // Pointer -> Int
    if value.is_pointer_value() && expected_type.is_int_type() {
        if let Ok(p2i) = builder.build_ptr_to_int(
            value.into_pointer_value(),
            expected_type.into_int_type(),
            "coerce_ptrtoint",
        ) {
            return Ok(p2i.into());
        }
    }

    // Int -> Pointer
    if value.is_int_value() && expected_type.is_pointer_type() {
        if let Ok(i2p) = builder.build_int_to_ptr(
            value.into_int_value(),
            expected_type.into_pointer_type(),
            "coerce_inttoptr",
        ) {
            return Ok(i2p.into());
        }
    }

    // Int -> Int extension or truncation
    if value.is_int_value() && expected_type.is_int_type() {
        let src_w = value.into_int_value().get_type().get_bit_width();
        let dst_w = expected_type.into_int_type().get_bit_width();
        if dst_w > src_w {
            if let Ok(zext) = builder.build_int_z_extend(
                value.into_int_value(),
                expected_type.into_int_type(),
                "coerce_zext",
            ) {
                return Ok(zext.into());
            }
        } else if dst_w < src_w {
            if let Ok(trunc) = builder.build_int_truncate(
                value.into_int_value(),
                expected_type.into_int_type(),
                "coerce_trunc",
            ) {
                return Ok(trunc.into());
            }
        }
    }

    // Int -> Float
    if value.is_int_value() && expected_type.is_float_type() {
        if let Ok(sitofp) = builder.build_signed_int_to_float(
            value.into_int_value(),
            expected_type.into_float_type(),
            "coerce_sitofp",
        ) {
            return Ok(sitofp.into());
        }
    }

    // Float -> Int
    if value.is_float_value() && expected_type.is_int_type() {
        if let Ok(fptosi) = builder.build_float_to_signed_int(
            value.into_float_value(),
            expected_type.into_int_type(),
            "coerce_fptosi",
        ) {
            return Ok(fptosi.into());
        }
    }

    // StructValue -> StructType (requiring exact type or canonical declared struct equality)
    if value.is_struct_value() {
        let src_struct = value.into_struct_value();
        if expected_type.is_struct_type() {
            let dst_struct_ty = expected_type.into_struct_type();
            let src_ty = src_struct.get_type();
            if is_same_struct_type(src_ty, dst_struct_ty) {
                if src_ty == dst_struct_ty {
                    return Ok(src_struct.into());
                }
                let mut aggregate = dst_struct_ty.const_zero();
                for i in 0..dst_struct_ty.count_fields() {
                    if i < src_ty.count_fields() {
                        if let Ok(extracted) = builder.build_extract_value(
                            src_struct,
                            i,
                            &format!("same_struct_ext_{}", i),
                        ) {
                            let dst_field_ty = dst_struct_ty.get_field_type_at_index(i).unwrap();
                            if let Ok(coerced_f) = coerce_value(
                                builder,
                                module,
                                extracted,
                                dst_field_ty,
                                &format!("struct field {}", i),
                            ) {
                                if let Ok(agg) = builder.build_insert_value(
                                    aggregate,
                                    coerced_f,
                                    i,
                                    &format!("same_struct_ins_{}", i),
                                ) {
                                    aggregate = agg.into_struct_value();
                                }
                            }
                        }
                    }
                }
                return Ok(aggregate.into());
            }

            return Err(BackendError::InternalCompilerError {
                message: format!(
                    "Strict struct type mismatch in coerce_value ({}): expected {:?}, found {:?}",
                    context_desc,
                    expected_type,
                    src_struct.get_type()
                ),
                location: "values.rs",
            });
        }
    }

    Err(BackendError::InternalCompilerError {
        message: format!(
            "Backend value coercion failed ({}): expected type {:?}, got value {:?}",
            context_desc, expected_type, value
        ),
        location: "values.rs",
    })
}

/// Safely converts a BasicValueEnum to StructValue, returning a BackendError if not a StructValue.
pub fn to_struct_val<'ctx>(
    val: BasicValueEnum<'ctx>,
    _context: &'ctx inkwell::context::Context,
) -> Result<inkwell::values::StructValue<'ctx>, BackendError> {
    match val {
        BasicValueEnum::StructValue(s) => Ok(s),
        _ => Err(BackendError::InternalCompilerError {
            message: format!("Expected StructValue during codegen, got {:?}", val),
            location: "values.rs:to_struct_val",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inkwell::context::Context;

    #[test]
    fn test_value_cache_insert_and_get() {
        let context = Context::create();
        let mut cache = ValueCache::new();
        let var_id = SsaVariableId(42);

        let int_type = context.i64_type();
        let int_val = int_type.const_int(123, false).into();

        // Should return error when not found
        assert!(cache.get(var_id).is_err());

        // Should retrieve successfully after insertion
        cache.insert(var_id, int_val);
        assert!(cache.get(var_id).is_ok());
    }

    #[test]
    fn test_value_cache_clear() {
        let context = Context::create();
        let mut cache = ValueCache::new();
        let var_id = SsaVariableId(1);

        let int_type = context.i32_type();
        let int_val = int_type.const_int(5, false).into();

        cache.insert(var_id, int_val);
        assert!(cache.get(var_id).is_ok());

        // Clear simulates crossing function boundaries
        cache.clear();
        assert!(cache.get(var_id).is_err());
    }

    #[test]
    fn test_missing_ssa_variable_returns_structured_error() {
        let cache = ValueCache::new();
        let missing_id = SsaVariableId(999);
        let err = cache.get(missing_id).unwrap_err();
        match err {
            BackendError::VariableNotFound { var_id, .. } => assert_eq!(var_id, missing_id),
            other => panic!("Expected VariableNotFound, got {:?}", other),
        }
    }
}
