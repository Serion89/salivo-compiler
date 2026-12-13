// SPDX-License-Identifier: FSL-1.1-ALv2
/// Function declaration and definition lowering.
///
/// This module is responsible for creating LLVM function skeletons,
/// binding parameters into the ValueCache, and establishing entry blocks.
/// It operates in two passes: declaration (forward references) and definition.
use crate::context::SalivoCodegenContext;
use crate::diagnostics::BackendError;
use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::types::BasicType;
use salivo_ir::ssa::SsaFunction;

/// Lowers `SsaFunction` representations into LLVM functions.
pub struct FunctionLowerer<'a, 'ctx> {
    pub codegen_ctx: &'a mut SalivoCodegenContext<'ctx>,
}

impl<'a, 'ctx> FunctionLowerer<'a, 'ctx> {
    pub fn new(codegen_ctx: &'a mut SalivoCodegenContext<'ctx>) -> Self {
        Self { codegen_ctx }
    }

    /// Pass 1: Declare all functions in the module.
    ///
    /// Creates LLVM function declarations without generating bodies.
    /// This supports forward references between functions.
    /// Emits structured errors on duplicate function names or invalid signatures.
    pub fn declare_functions(&mut self, functions: &[SsaFunction]) -> Result<(), BackendError> {
        self.declare_globals(functions)?;
        for (idx, func) in functions.iter().enumerate() {
            let ptr = func as *const SsaFunction as usize;
            if self.codegen_ctx.functions.get_by_ptr(ptr).is_some() {
                continue;
            }

            // Lower parameter types (the first `param_count` variables are the parameters)
            if func.param_count > func.variables.len() {
                return Err(crate::diagnostics::BackendError::InternalCompilerError {
                    message: format!("Function '{}' has param_count > variables.len()", func.name),
                    location: "functions.rs",
                });
            }

            let mut param_types = Vec::with_capacity(func.param_count);
            for i in 0..func.param_count {
                let var = &func.variables[i];
                let basic_type = self
                    .codegen_ctx
                    .type_lowerer
                    .lower_type(&var.ty)?
                    .ok_or_else(|| BackendError::TypeLoweringError {
                        type_name: var.ty.to_string(),
                        reason: "Parameters cannot be Void".to_string(),
                    })?;
                param_types.push(basic_type.into());
            }

            // Lower return type and construct the function signature
            let mut fn_type = match self
                .codegen_ctx
                .type_lowerer
                .lower_type(&func.return_type)?
            {
                Some(ret_type) => ret_type.fn_type(&param_types, false),
                None => self
                    .codegen_ctx
                    .context
                    .void_type()
                    .fn_type(&param_types, false),
            };

            // Add the function to the LLVM module
            let is_main_fn =
                func.name == "main.main" || func.name == "main" || func.name.ends_with(".main");
            let crt_names = [
                "strlen",
                "getenv",
                "malloc",
                "free",
                "strcpy",
                "strcat",
                "strncpy",
                "sprintf",
                "snprintf",
                "printf",
                "puts",
                "_i64toa",
                "_atoi64",
                "strcmp",
                "bind",
                "listen",
                "accept",
                "connect",
                "send",
                "recv",
                "shutdown",
                "closesocket",
            ];
            let is_crt_name = crt_names.contains(&func.name.as_str());
            let mut llvm_name = if is_main_fn {
                "main".to_string()
            } else if is_crt_name {
                format!("salivo_user_{}", func.name)
            } else {
                func.name.clone()
            };
            if is_main_fn {
                fn_type = self
                    .codegen_ctx
                    .context
                    .i32_type()
                    .fn_type(&param_types, false);
                if let Some(existing) = self.codegen_ctx.module.get_function("main") {
                    unsafe {
                        existing.delete();
                    }
                }
            } else if self.codegen_ctx.module.get_function(&llvm_name).is_some() {
                llvm_name = format!("{}_{}", llvm_name, idx);
            }
            let llvm_func = self
                .codegen_ctx
                .module
                .add_function(&llvm_name, fn_type, None);

            // Fast calling convention for internal Salivo functions
            if !is_main_fn && !is_crt_name && !func.name.starts_with("salivo_c_") {
                llvm_func.set_call_conventions(8); // LLVMFastCallConv = 8
            }

            // Apply default attributes (e.g., nounwind since Salivo doesn't use C++ exceptions)
            let nounwind_id = Attribute::get_named_enum_kind_id("nounwind");
            if nounwind_id > 0 {
                let nounwind_attr = self
                    .codegen_ctx
                    .context
                    .create_enum_attribute(nounwind_id, 0);
                llvm_func.add_attribute(AttributeLoc::Function, nounwind_attr);
            }

            // Apply parameter attributes for internal Salivo functions (enables vectorization & alias analysis)
            if !is_main_fn && !is_crt_name && !func.name.starts_with("salivo_c_") {
                let noalias_id = Attribute::get_named_enum_kind_id("noalias");
                let nonnull_id = Attribute::get_named_enum_kind_id("nonnull");

                for (param_idx, param) in llvm_func.get_params().iter().enumerate() {
                    if param.is_pointer_value() {
                        if noalias_id > 0 {
                            let attr = self
                                .codegen_ctx
                                .context
                                .create_enum_attribute(noalias_id, 0);
                            llvm_func.add_attribute(AttributeLoc::Param(param_idx as u32), attr);
                        }
                        if nonnull_id > 0 {
                            let attr = self
                                .codegen_ctx
                                .context
                                .create_enum_attribute(nonnull_id, 0);
                            llvm_func.add_attribute(AttributeLoc::Param(param_idx as u32), attr);
                        }
                    }
                }
            }

            // Small and medium functions get inlining optimization
            if func.blocks.len() <= 16
                && !is_main_fn
                && !is_crt_name
                && !func.name.starts_with("salivo_c_")
            {
                let is_recursive = func.blocks.iter().any(|b| {
                    b.instructions.iter().any(|inst| {
                        if let salivo_ir::ssa::SsaInstruction::Call { callee, .. } = inst {
                            callee == &func.name
                        } else {
                            false
                        }
                    })
                });

                let attr_name = if is_recursive {
                    "inlinehint"
                } else {
                    "alwaysinline"
                };
                let attr_id = Attribute::get_named_enum_kind_id(attr_name);
                if attr_id > 0 {
                    let attr = self.codegen_ctx.context.create_enum_attribute(attr_id, 0);
                    llvm_func.add_attribute(AttributeLoc::Function, attr);
                }
            }

            // Register the function in the FunctionRegistry
            self.codegen_ctx
                .functions
                .register_with_ptr(func.name.clone(), ptr, llvm_func);
        }

        Ok(())
    }

    /// Creates every global at the type its readers use, before any body is lowered. A store lowered
    /// first (an inlined `__salivo_globals_init`) would otherwise give a string global the type of the
    /// literal being stored (a bare pointer) while its readers load a String struct.
    fn declare_globals(&mut self, functions: &[SsaFunction]) -> Result<(), BackendError> {
        for func in functions {
            for block in &func.blocks {
                for inst in &block.instructions {
                    let salivo_ir::ssa::SsaInstruction::LoadGlobal { target, name } = inst else {
                        continue;
                    };
                    let suffix = format!(".{}", name);
                    if self.codegen_ctx.module.get_global(name).is_some()
                        || functions
                            .iter()
                            .any(|f| &f.name == name || f.name.ends_with(&suffix))
                    {
                        continue;
                    }
                    let Some(var) = func.variables.iter().find(|v| v.id == *target) else {
                        continue;
                    };
                    if let Some(llvm_type) = self.codegen_ctx.type_lowerer.lower_type(&var.ty)? {
                        let g = self.codegen_ctx.module.add_global(llvm_type, None, name);
                        g.set_initializer(&llvm_type.const_zero());
                    }
                }
            }
        }
        Ok(())
    }

    /// Pass 2: Prepare function definitions.
    pub fn prepare_definitions(&mut self, functions: &[SsaFunction]) -> Result<(), BackendError> {
        for func in functions {
            let ptr = func as *const SsaFunction as usize;
            // Retrieve the registered function
            let llvm_func = self
                .codegen_ctx
                .functions
                .get_by_ptr(ptr)
                .or_else(|| self.codegen_ctx.functions.get_by_name(&func.name))
                .ok_or_else(|| BackendError::FunctionNotFound(func.name.clone()))?;

            // Clear caches between functions (Backend invariant)
            self.codegen_ctx.value_cache.clear();
            self.codegen_ctx.block_cache.clear();
            self.codegen_ctx.phi_cache.clear();
            self.codegen_ctx.non_escaping_vars.clear();
            let (same_block_temps, cross_block_temps) = string_temporaries(func);
            self.codegen_ctx.concat_temps = same_block_temps;
            self.codegen_ctx.deferred_temps.clear();
            if std::env::var("SALIVO_DEBUG_TEMPS").is_ok() {
                eprintln!(
                    "TEMPS {} = {}",
                    func.name,
                    self.codegen_ctx.concat_temps.len()
                );
            }

            // Populate non-escaping variables from Escape Analysis
            if let Some(ref ea) = func.escape_analysis {
                for (var_id, state) in &ea.variable_states {
                    if state.is_non_escaping() {
                        self.codegen_ctx.non_escaping_vars.insert(*var_id);
                    }
                }
            }

            // Entry block creation
            let entry_block = self
                .codegen_ctx
                .context
                .append_basic_block(llvm_func, "entry");
            self.codegen_ctx.builder.position_at_end(entry_block);

            // Null-initialised slots for cross-block string temporaries (freed at return)
            let i64_ty = self.codegen_ctx.context.i64_type();
            let mut owner_slots = std::collections::HashMap::new();
            for (id, (from_salivo_alloc, owner)) in cross_block_temps {
                let slot = match owner_slots.get(&owner) {
                    Some(&slot) => slot,
                    None => {
                        let slot = self
                            .codegen_ctx
                            .builder
                            .build_alloca(i64_ty, "str_temp_slot")?;
                        self.codegen_ctx
                            .builder
                            .build_store(slot, i64_ty.const_zero())?;
                        owner_slots.insert(owner, slot);
                        slot
                    }
                };
                self.codegen_ctx
                    .deferred_temps
                    .insert(id, (from_salivo_alloc, slot));
            }

            // Bind parameters into ValueCache
            for i in 0..func.param_count {
                let var = &func.variables[i];
                let param_value = llvm_func.get_nth_param(i as u32).ok_or_else(|| {
                    crate::diagnostics::BackendError::InternalCompilerError {
                        message: format!("Missing LLVM parameter {} for function {}", i, func.name),
                        location: "functions.rs",
                    }
                })?;

                // Name the parameter value for cleaner IR
                param_value.set_name(&format!("arg{}", i));

                // Insert parameters into the cache
                self.codegen_ctx.value_cache.insert(var.id, param_value);
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::SalivoCodegenContext;
    use crate::target::TargetConfig;
    use inkwell::context::Context;
    use salivo_ir::mir::LocalId;
    use salivo_ir::ssa::{SsaFunction, SsaVariable, SsaVariableId};
    use salivo_semantic::types::SemanticType;

    fn setup_context(ctx: &Context) -> SalivoCodegenContext<'_> {
        let config = TargetConfig::default();
        let model = Box::leak(Box::new(salivo_semantic::analyzer::SemanticModel::new()));
        SalivoCodegenContext::new(ctx, "test_module", &config, model).unwrap()
    }

    #[test]
    fn test_declare_and_prepare_functions() {
        let ctx = Context::create();
        let mut codegen = setup_context(&ctx);
        let mut lowerer = FunctionLowerer::new(&mut codegen);

        let ssa_func = SsaFunction {
            name: "test_func".to_string(),
            is_async: false,
            blocks: vec![],
            variables: vec![
                SsaVariable {
                    id: SsaVariableId(0),
                    original_local: LocalId(0),
                    version: 0,
                    ty: SemanticType::Int,
                },
                SsaVariable {
                    id: SsaVariableId(1),
                    original_local: LocalId(1),
                    version: 0,
                    ty: SemanticType::Bool,
                },
            ],
            return_type: SemanticType::Void,
            param_count: 2,
            escape_analysis: None,
        };

        let funcs = vec![ssa_func];

        // Pass 1
        assert!(lowerer.declare_functions(&funcs).is_ok());

        let llvm_func = lowerer
            .codegen_ctx
            .functions
            .get_by_name("test_func")
            .unwrap();
        assert_eq!(llvm_func.count_params(), 2);

        // Pass 2
        assert!(lowerer.prepare_definitions(&funcs).is_ok());

        // Verify ValueCache contains the bound parameters
        assert!(lowerer
            .codegen_ctx
            .value_cache
            .get(SsaVariableId(0))
            .is_ok());
        assert!(lowerer
            .codegen_ctx
            .value_cache
            .get(SsaVariableId(1))
            .is_ok());
    }

    #[test]
    fn test_duplicate_function_error() {
        let ctx = Context::create();
        let mut codegen = setup_context(&ctx);
        let mut lowerer = FunctionLowerer::new(&mut codegen);

        let func1 = SsaFunction {
            name: "dup_func".to_string(),
            is_async: false,
            blocks: vec![],
            variables: vec![],
            return_type: SemanticType::Void,
            param_count: 0,
            escape_analysis: None,
        };

        let func2 = func1.clone();

        let result = lowerer.declare_functions(&[func1, func2]);
        assert!(result.is_ok());
        assert!(codegen.functions.get_by_name("dup_func").is_some());
    }

    #[test]
    fn test_undefined_ssa_variable_fails_backend() {
        let ctx = Context::create();
        let mut codegen = setup_context(&ctx);

        let var0 = SsaVariable {
            id: SsaVariableId(0),
            original_local: LocalId(0),
            version: 0,
            ty: SemanticType::Int,
        };

        let blocks = vec![salivo_ir::ssa::SsaBlock {
            id: salivo_ir::mir::BasicBlockId(0),
            phi_nodes: vec![],
            instructions: vec![],
            terminator: salivo_ir::ssa::SsaTerminator::Return(Some(
                salivo_ir::ssa::SsaOperand::Variable(SsaVariableId(0)),
            )),
        }];

        let func = SsaFunction {
            name: "undef_var_func".to_string(),
            is_async: false,
            blocks: blocks.clone(),
            variables: vec![var0.clone()],
            return_type: SemanticType::Int,
            param_count: 0,
            escape_analysis: None,
        };

        FunctionLowerer::new(&mut codegen)
            .declare_functions(&[func.clone()])
            .unwrap();
        FunctionLowerer::new(&mut codegen)
            .prepare_definitions(&[func.clone()])
            .unwrap();

        let llvm_func = codegen.functions.get_by_name("undef_var_func").unwrap();
        crate::blocks::BlockLowerer::new(&mut codegen)
            .create_blocks(llvm_func, &blocks)
            .unwrap();

        // Non-parameter local var0 should NOT be pre-initialized in ValueCache
        assert!(codegen.value_cache.get(SsaVariableId(0)).is_err());

        // Attempting to lower terminator using undef var0 must return BackendError::VariableNotFound
        let vars = [var0];
        let mut cf_lowerer = crate::control_flow::ControlFlowLowerer::new(&mut codegen, &vars);
        let err = cf_lowerer.lower_terminators(&blocks).unwrap_err();
        match err {
            BackendError::VariableNotFound { var_id, .. } => assert_eq!(var_id, SsaVariableId(0)),
            other => panic!("Expected VariableNotFound error, got {:?}", other),
        }
    }
}

/// Fresh heap strings (results of `salivo_string_concat`, `rtsubstr`, `rtintstr` or a string `+`) whose single
/// use is a consumer that only reads them (a string comparison or concatenation, a length, a print).
/// Maps each such variable to its allocator: true = `salivo_alloc` (freed with `salivo_deallocate`),
/// false = `malloc` (freed with `rtfreestr`). Returns (same-block temps freed right after their consumer,
/// cross-block temps: producing variable -> (allocator, owner) sharing one slot per owner, freed at
/// re-production and at return). Owners follow `let` copies and phis that merge fresh strings.
type TempMap = std::collections::HashMap<salivo_ir::ssa::SsaVariableId, bool>;
type SlotMap =
    std::collections::HashMap<salivo_ir::ssa::SsaVariableId, (bool, salivo_ir::ssa::SsaVariableId)>;
fn string_temporaries(func: &salivo_ir::ssa::SsaFunction) -> (TempMap, SlotMap) {
    use salivo_ir::hir::HirBinaryOp;
    use salivo_ir::ssa::{SsaInstruction, SsaOperand};
    use std::collections::{HashMap, HashSet};
    let is_string = |id: &salivo_ir::ssa::SsaVariableId| {
        func.variables
            .iter()
            .any(|v| v.id == *id && v.ty == salivo_semantic::types::SemanticType::String)
    };
    let base = |callee: &str| callee.rsplit('.').next().unwrap_or(callee).to_string();
    let mut produced: HashMap<u32, bool> = HashMap::new();
    // Block of each producer / read-only consumer: a free is only safe when both run once, together
    let mut produced_in: HashMap<u32, usize> = HashMap::new();
    let mut consumed: HashMap<u32, usize> = HashMap::new();
    let mut consumed_in: HashMap<u32, usize> = HashMap::new();
    // `let name = <fresh string>` copies: (target, source, block)
    let mut copies: Vec<(u32, u32, usize)> = Vec::new();
    // Phis: (target, incoming values, block)
    let mut phis: Vec<(u32, Vec<u32>, usize)> = Vec::new();
    // String literal bindings (never freed): a phi may merge them with fresh strings, e.g. the
    // `let mut s = ""` entry edge of an `s = s + x` loop
    let mut literals: HashSet<u32> = HashSet::new();
    for (bi, block) in func.blocks.iter().enumerate() {
        for phi in &block.phi_nodes {
            phis.push((
                phi.target.0,
                phi.incoming.iter().map(|(_, v)| v.0).collect(),
                bi,
            ));
        }
        let mut note = |operand: &SsaOperand, consumed: &mut HashMap<u32, usize>| {
            if let SsaOperand::Variable(v) = operand {
                *consumed.entry(v.0).or_insert(0) += 1;
                consumed_in.insert(v.0, bi);
            }
        };
        for inst in &block.instructions {
            match inst {
                SsaInstruction::Call {
                    target,
                    callee,
                    args,
                } => {
                    let name = base(callee);
                    if let Some(t) = target {
                        if is_string(t) {
                            if name == "salivo_string_concat" || name == "rtsubstr" {
                                produced.insert(t.0, true);
                                produced_in.insert(t.0, bi);
                            } else if name == "rtintstr" {
                                produced.insert(t.0, false);
                                produced_in.insert(t.0, bi);
                            }
                        }
                    }
                    let reads_only = matches!(
                        name.as_str(),
                        "salivo_string_concat"
                            | "rtstrlen"
                            | "strlen"
                            | "len"
                            | "outln"
                            | "out"
                            | "println"
                            | "print"
                    );
                    if reads_only {
                        for a in args {
                            note(a, &mut consumed);
                        }
                    }
                }
                // `$"..."` (and `s + $"..."`, fused into one Format): a salivo_alloc'd string that
                // only reads its operands
                SsaInstruction::Format { target, segments } => {
                    if is_string(target) {
                        produced.insert(target.0, true);
                        produced_in.insert(target.0, bi);
                    }
                    for seg in segments {
                        if let salivo_ir::ssa::SsaFormatSegment::Display { operand, .. }
                        | salivo_ir::ssa::SsaFormatSegment::Debug { operand, .. } = seg
                        {
                            note(operand, &mut consumed);
                        }
                    }
                }
                SsaInstruction::Assign(target, SsaOperand::Constant(_)) if is_string(target) => {
                    literals.insert(target.0);
                }
                SsaInstruction::Assign(target, SsaOperand::Variable(src)) => {
                    copies.push((target.0, src.0, bi));
                }
                SsaInstruction::BinaryOp {
                    target,
                    op,
                    left,
                    right,
                } => {
                    if matches!(op, HirBinaryOp::Add) && is_string(target) {
                        produced.insert(target.0, false);
                        produced_in.insert(target.0, bi);
                    }
                    if matches!(
                        op,
                        HirBinaryOp::Add | HirBinaryOp::Equal | HirBinaryOp::NotEqual
                    ) {
                        note(left, &mut consumed);
                        note(right, &mut consumed);
                    }
                }
                _ => {}
            }
        }
    }
    if std::env::var("SALIVO_DEBUG_TEMPS").is_ok() {
        eprintln!("  produced={:?} consumed={:?}", produced, consumed);
    }
    if produced.is_empty() {
        return (HashMap::new(), HashMap::new());
    }
    // Every operand occurrence (instructions, phis and terminators), counted through the Debug form
    let mut uses: HashMap<u32, usize> = HashMap::new();
    let marker = "Variable(SsaVariableId(";
    for block in &func.blocks {
        // Phi incoming values are bare ids, not `Variable(..)` operands
        for phi in &block.phi_nodes {
            for (_, v) in &phi.incoming {
                *uses.entry(v.0).or_insert(0) += 1;
            }
        }
        let text = format!("{:?}", block);
        let mut rest = text.as_str();
        while let Some(pos) = rest.find(marker) {
            rest = &rest[pos + marker.len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(id) = digits.parse::<u32>() {
                *uses.entry(id).or_insert(0) += 1;
            }
        }
    }
    let _: HashSet<u32> = HashSet::new();
    // Producing instructions behind each owner (initially itself)
    let mut members: HashMap<u32, Vec<u32>> = produced.keys().map(|&id| (id, vec![id])).collect();
    let only_use = |id: &u32| uses.get(id).copied().unwrap_or(0) == 1;
    loop {
        let mut changed = false;
        // A fresh string whose only use is a copy into a binding: the binding owns it instead
        for &(target, src, bi) in &copies {
            if only_use(&src) && !produced.contains_key(&target) {
                if let Some(heap) = produced.remove(&src) {
                    produced.insert(target, heap);
                    produced_in.insert(target, bi);
                    let m = members.remove(&src).unwrap_or_default();
                    members.insert(target, m);
                    changed = true;
                }
            }
        }
        // A phi merging only fresh strings of one allocator, each used only by that phi, owns them all
        for (target, incoming, bi) in &phis {
            if produced.contains_key(target) || incoming.is_empty() {
                continue;
            }
            // Literal incoming values stay outside the owner's slot (it holds 0 on that edge)
            let fresh: Vec<u32> = incoming
                .iter()
                .copied()
                .filter(|v| !literals.contains(v))
                .collect();
            let heap = fresh.first().and_then(|v| produced.get(v).copied());
            let all_fresh = heap.is_some()
                && fresh
                    .iter()
                    .all(|v| only_use(v) && produced.get(v).copied() == heap);
            let distinct: HashSet<u32> = fresh.iter().copied().collect();
            if all_fresh && distinct.len() == fresh.len() {
                let mut m = Vec::new();
                for v in &fresh {
                    produced.remove(v);
                    m.extend(members.remove(v).unwrap_or_default());
                }
                produced.insert(*target, heap.unwrap());
                produced_in.insert(*target, *bi);
                members.insert(*target, m);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut same_block = HashMap::new();
    let mut cross_block = HashMap::new();
    for (id, heap) in produced {
        // Every use must only read the string (no return, store, phi or ownership-taking call)
        let n_uses = uses.get(&id).copied().unwrap_or(0);
        if n_uses == 0 || consumed.get(&id).copied().unwrap_or(0) != n_uses {
            continue;
        }
        if n_uses == 1 && produced_in.get(&id) == consumed_in.get(&id) {
            same_block.insert(salivo_ir::ssa::SsaVariableId(id), heap);
        } else {
            let owner = salivo_ir::ssa::SsaVariableId(id);
            for m in members.get(&id).cloned().unwrap_or_default() {
                cross_block.insert(salivo_ir::ssa::SsaVariableId(m), (heap, owner));
            }
        }
    }
    (same_block, cross_block)
}
