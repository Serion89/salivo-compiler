// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// # Salivo Backend Codegen Context
///
/// This module provides the central coordination point for code generation.
/// All Inkwell types are confined to this module and the other `salivo_backend`
/// modules — no LLVM types leak into `salivo_ir`, `salivo_semantic`, or `salivo_frontend`.
///
/// ## Lifetime & Ownership Architecture
///
/// - **LLVM Context Ownership**: The LLVM `Context` is strictly **owned** by the compiler driver
///   (the `main` function or compilation orchestrator).
/// - **Borrowing**: The `SalivoCodegenContext` merely **borrows** the LLVM `Context` (`&'ctx Context`)
///   during the code generation phase.
/// - **Value Lifetimes**: All Inkwell values (`BasicValueEnum<'ctx>`, `BasicBlock<'ctx>`, etc.)
///   are bound to this `'ctx` lifetime.
/// - **Cache Lifetimes**: The `ValueCache` and `BlockCache` are cleared between
///   function lowerings to prevent cross-function variable leaks.
use crate::blocks::BlockCache;
use crate::constants::ConstantLowerer;
use crate::diagnostics::BackendError;
use crate::globals::GlobalRegistry;
use crate::target::{self, TargetConfig};
use crate::types::TypeLowerer;
use crate::values::ValueCache;

use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::targets::TargetMachine;
use inkwell::values::FunctionValue;
use salivo_ir::opt::OptimizedSsaProgram;

use std::collections::HashMap;
use std::path::Path;

/// Internal identifier for functions in the backend, avoiding expensive String lookups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BackendFunctionId(pub usize);

/// Registry for LLVM functions, mapping both internal IDs and Strings to `FunctionValue`.
pub struct FunctionRegistry<'ctx> {
    by_id: HashMap<BackendFunctionId, FunctionValue<'ctx>>,
    by_name: HashMap<String, BackendFunctionId>,
    by_ptr: HashMap<usize, BackendFunctionId>,
    next_id: usize,
}

impl<'ctx> Default for FunctionRegistry<'ctx> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'ctx> FunctionRegistry<'ctx> {
    pub fn new() -> Self {
        Self {
            by_id: HashMap::new(),
            by_name: HashMap::new(),
            by_ptr: HashMap::new(),
            next_id: 0,
        }
    }

    /// Register a new function, assigning it a `BackendFunctionId`.
    pub fn register(&mut self, name: String, func: FunctionValue<'ctx>) -> BackendFunctionId {
        let id = BackendFunctionId(self.next_id);
        self.next_id += 1;
        self.by_id.insert(id, func);
        self.by_name.insert(name.clone(), id);
        id
    }

    /// Register a new function with explicit pointer key.
    pub fn register_with_ptr(
        &mut self,
        name: String,
        ptr: usize,
        func: FunctionValue<'ctx>,
    ) -> BackendFunctionId {
        let id = BackendFunctionId(self.next_id);
        self.next_id += 1;
        self.by_id.insert(id, func);
        self.by_name.insert(name.clone(), id);
        self.by_ptr.insert(ptr, id);
        id
    }

    /// Look up a function by its internal ID.
    pub fn get_by_id(&self, id: BackendFunctionId) -> Option<FunctionValue<'ctx>> {
        self.by_id.get(&id).copied()
    }

    /// Look up a function by its string name (backward compatible fallback).
    pub fn get_by_name(&self, name: &str) -> Option<FunctionValue<'ctx>> {
        if let Some(id) = self.by_name.get(name) {
            return self.get_by_id(*id);
        }
        let salivo_std_name = format!("salivo.std.{}", name);
        if let Some(id) = self.by_name.get(&salivo_std_name) {
            return self.get_by_id(*id);
        }
        // Direct suffix matching with dot prefix (e.g. looking up "main.foo" or "foo")
        for (reg_name, id) in &self.by_name {
            if reg_name.ends_with(&format!(".{}", name)) {
                return self.get_by_id(*id);
            }
        }
        for (reg_name, id) in &self.by_name {
            if name.ends_with(&format!(".{}", reg_name))
                || reg_name.ends_with(&format!("_{}", name))
            {
                return self.get_by_id(*id);
            }
        }
        None
    }

    /// Look up a function by its SSA object pointer address.
    pub fn get_by_ptr(&self, ptr: usize) -> Option<FunctionValue<'ctx>> {
        let id = self.by_ptr.get(&ptr)?;
        self.get_by_id(*id)
    }
}

/// The central code generation context.
///
/// Borrows the LLVM Context and owns the Module, Builder, and TargetMachine.
/// Provides cached lookups for types, values, blocks, and functions.
pub struct SalivoCodegenContext<'ctx> {
    /// Reference to the LLVM Context (owned externally by the compiler driver).
    pub context: &'ctx Context,

    /// The LLVM Module being constructed.
    pub module: Module<'ctx>,

    /// The LLVM IR Builder used for instruction emission.
    pub builder: Builder<'ctx>,

    /// The target machine for native code generation.
    pub target_machine: TargetMachine,

    /// Registry mapping functions to their LLVM FunctionValues.
    pub functions: FunctionRegistry<'ctx>,

    /// Global registry for deduplicating strings and module-level constants.
    pub globals: GlobalRegistry<'ctx>,

    /// Lowering service for types, containing the semantic type cache.
    pub type_lowerer: TypeLowerer<'ctx>,

    /// The semantic model containing symbol tables (struct and enum layouts).
    pub semantic_model: &'ctx salivo_semantic::analyzer::SemanticModel,

    /// Constant value constructor.
    pub constant_lowerer: ConstantLowerer<'ctx>,

    /// Caches SSA variable +' LLVM value mappings for the current function.
    pub value_cache: ValueCache<'ctx>,

    /// Caches Salivo BasicBlockId +' LLVM BasicBlock mappings for the current function.
    pub block_cache: BlockCache<'ctx>,

    /// Per-function SsaVariableId +' LLVM PhiValue mapping.
    pub phi_cache: HashMap<salivo_ir::ssa::SsaVariableId, inkwell::values::PhiValue<'ctx>>,

    /// Non-escaping SSA variables for current function (from Escape Analysis).
    pub non_escaping_vars: std::collections::HashSet<salivo_ir::ssa::SsaVariableId>,
    /// Single-use fresh string temporaries, freed after their consumer (value: allocated by salivo_alloc)
    pub concat_temps: std::collections::HashMap<salivo_ir::ssa::SsaVariableId, bool>,
    /// Fresh strings read once in another block (e.g. inside a loop): kept in an i64 slot, the previous
    /// value freed on each re-production and the last one freed at every return. Keyed by the producing
    /// variable; producers merged by a copy or phi share their owner's slot (value: allocated by salivo_alloc, slot)
    pub deferred_temps: std::collections::HashMap<
        salivo_ir::ssa::SsaVariableId,
        (bool, inkwell::values::PointerValue<'ctx>),
    >,
}

impl<'ctx> SalivoCodegenContext<'ctx> {
    /// Create a new codegen context.
    ///
    /// Initializes the LLVM Module, Builder, and TargetMachine for native
    /// code generation with the given configuration.
    pub fn new(
        context: &'ctx Context,
        module_name: &str,
        target_config: &TargetConfig,
        semantic_model: &'ctx salivo_semantic::analyzer::SemanticModel,
    ) -> Result<Self, BackendError> {
        let module = context.create_module(module_name);
        let builder = context.create_builder();
        let target_machine = target::create_target_machine(target_config)?;

        // Set the module's data layout and target triple from the machine.
        module.set_data_layout(&target_machine.get_target_data().get_data_layout());
        module.set_triple(&target_machine.get_triple());

        // Get target data before moving target_machine into the struct
        let target_data = target_machine.get_target_data();
        let globals = GlobalRegistry::new();
        let type_lowerer = TypeLowerer::new(context, semantic_model, target_data);

        let ctx_obj = Self {
            context,
            module,
            builder,
            target_machine,
            functions: FunctionRegistry::new(),
            globals,
            type_lowerer,
            semantic_model,
            constant_lowerer: ConstantLowerer::new(context),
            value_cache: ValueCache::new(),
            block_cache: BlockCache::new(),
            phi_cache: HashMap::new(),
            non_escaping_vars: std::collections::HashSet::new(),
            concat_temps: std::collections::HashMap::new(),
            deferred_temps: std::collections::HashMap::new(),
        };

        for _sym in semantic_model.types.values() {}

        Ok(ctx_obj)
    }

    /// Compile a fully-optimized SSA program into the LLVM Module.
    ///
    /// This is the main entry point for code generation. It performs:
    /// 1. Function declaration pass.
    /// 2. Function definition pass.
    /// 3. Module verification.
    ///
    /// ## Verification Guarantee
    /// The architecture strictly guarantees that `self.verify_module()` is
    /// called and succeeds before this function returns `Ok(())`. Object
    /// files cannot be generated from an unverified module.
    pub fn compile(&mut self, _program: &OptimizedSsaProgram) -> Result<(), BackendError> {
        // Phase 9.3+ will implement function lowering here.

        // Architecture Guarantee: Module verification MUST pass before compilation succeeds.
        self.verify_module()
    }

    /// Run LLVM's built-in module verifier.
    pub fn verify_module(&self) -> Result<(), BackendError> {
        self.module
            .verify()
            .map_err(|e| BackendError::LlvmVerificationFailed(e.to_string()))
    }

    /// Emit a native object file from the compiled module.
    /// Assumes `compile()` was successfully called and the module is verified.
    pub fn emit_object_file(&self, output_path: &Path) -> Result<(), BackendError> {
        target::emit_object_file(&self.target_machine, &self.module, output_path)
    }

    /// Emit assembly text from the compiled module.
    pub fn emit_assembly(&self, output_path: &Path) -> Result<(), BackendError> {
        target::emit_assembly(&self.target_machine, &self.module, output_path)
    }

    /// Emit LLVM IR text to a file.
    pub fn emit_llvm_ir(&self, output_path: &Path) -> Result<(), BackendError> {
        self.module
            .print_to_file(output_path)
            .map_err(|e| BackendError::ObjectEmissionFailed(e.to_string()))
    }

    /// Emit LLVM bitcode to a file.
    pub fn emit_bitcode(&self, output_path: &Path) -> Result<(), BackendError> {
        if self.module.write_bitcode_to_path(output_path) {
            Ok(())
        } else {
            Err(BackendError::ObjectEmissionFailed(
                "Failed to write bitcode".to_string(),
            ))
        }
    }

    /// Get the LLVM IR as a string (useful for testing and debugging).
    pub fn get_llvm_ir_string(&self) -> String {
        self.module.print_to_string().to_string()
    }

    /// Prepare caches for lowering a new function.
    /// Clears value and block caches to prevent cross-function leaks.
    pub fn prepare_for_function(&mut self) {
        self.value_cache.clear();
        self.block_cache.clear();
        self.phi_cache.clear();
    }
}
