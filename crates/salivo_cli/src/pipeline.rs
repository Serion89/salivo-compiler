// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::diagnostics::{
    format_lex_error, format_parse_error, format_semantic_error, CompilerError,
};
use salivo_frontend::ast::Program;
use salivo_frontend::lexer::Lexer;
use salivo_frontend::parser::Parser;
use salivo_ir::cfg::CfgBuilder;
use salivo_ir::dom::DominatorTree;
use salivo_ir::dom_frontier::DominanceFrontier;
use salivo_ir::hir::HirProgram;
use salivo_ir::hir_lowering::HirLowering;
use salivo_ir::mir::MirProgram;
use salivo_ir::mir_lowering::MirLowering;
use salivo_ir::mir_state_machine::StateMachineLowering;
use salivo_ir::opt::{OptimizationPipeline, OptimizedSsaProgram};
use salivo_ir::phi::PhiPlacement;
use salivo_ir::renamer::VariableRenamer;
use salivo_ir::ssa::SsaProgram;
use salivo_ir::ssa_validator::SsaValidator;
use salivo_semantic::analyzer::{SemanticAnalyzer, SemanticModel};

// Backend imports
use inkwell::context::Context;
use inkwell::module::Module;
use salivo_backend::blocks::BlockLowerer;
use salivo_backend::context::SalivoCodegenContext;
use salivo_backend::control_flow::ControlFlowLowerer;
use salivo_backend::executable::{ExecutableBuilder, ExecutableMetadata};
use salivo_backend::functions::FunctionLowerer;
use salivo_backend::instructions::InstructionLowerer;
use salivo_backend::target::SalivoOptLevel;
use salivo_backend::target::{TargetConfig, TargetManager};
use salivo_backend::verification::ModuleVerifier;
use std::path::Path;

pub struct CompilationPipeline<'a> {
    pub source: &'a str,
    pub verbose: bool,
    pub opt_level: SalivoOptLevel,
    pub native_cpu: bool,
    pub line_offset: usize,
}

impl<'a> CompilationPipeline<'a> {
    pub fn new(source: &'a str, verbose: bool) -> Self {
        Self {
            source,
            verbose,
            opt_level: SalivoOptLevel::Aggressive,
            native_cpu: true,
            line_offset: 0,
        }
    }

    pub fn log(&self, msg: &str) {
        if self.verbose {
            println!("{}", msg);
        }
    }

    pub fn run_frontend(&self) -> Result<Program<'a>, CompilerError> {
        self.log("Lexing...");
        let lexer = Lexer::new(self.source);
        let tokens = match lexer.lex() {
            Ok(t) => t,
            Err(e) => {
                return Err(CompilerError::LexError(vec![format_lex_error(
                    self.source,
                    &e,
                    self.line_offset,
                )]))
            }
        };

        self.log("Parsing...");
        let mut parser = Parser::new(tokens);
        match parser.parse() {
            Ok(p) => Ok(p),
            Err(errors) => {
                let err_strs = errors
                    .iter()
                    .map(|e| format_parse_error(self.source, e, self.line_offset))
                    .collect();
                Err(CompilerError::ParseError(err_strs))
            }
        }
    }

    pub fn run_semantic(&self, program: &Program<'a>) -> Result<SemanticModel, CompilerError> {
        self.log("Semantic Analysis...");
        let analyzer = SemanticAnalyzer::new();
        match analyzer.analyze(program) {
            Ok(m) => Ok(m),
            Err(errors) => {
                let err_strs = errors
                    .iter()
                    .map(|e| format_semantic_error(self.source, e, self.line_offset))
                    .collect();
                Err(CompilerError::SemanticError(err_strs))
            }
        }
    }

    pub fn run_hir(
        &self,
        program: &Program<'a>,
        model: &SemanticModel,
    ) -> Result<HirProgram, CompilerError> {
        self.log("Generating HIR...");
        // This pipeline has no destructor lowering: compiling a program's own `impl Drop` here would
        // silently skip its drops, so such programs are refused (the Stage 3 compiler runs them). The
        // std's Drop impls only release runtime resources and stay skipped, as before.
        for module in &program.modules {
            let is_std = module
                .decl
                .as_ref()
                .is_some_and(|d| d.name.len() >= 2 && d.name[0] == "salivo" && d.name[1] == "std");
            if is_std {
                continue;
            }
            for stmt in &module.statements {
                if let salivo_frontend::ast::Statement::ImplDeclaration(imp) = stmt {
                    if imp.trait_name == "Drop" || imp.trait_name.ends_with(".Drop") {
                        return Err(CompilerError::HirError(
                            "`impl Drop` needs the Stage 3 compiler; the Rust pipeline (--compiler rust) does not run destructors".to_string(),
                        ));
                    }
                }
            }
        }
        let lowering = HirLowering::new(model);
        lowering.lower(program).map_err(CompilerError::HirError)
    }

    pub fn run_mir(&self, hir: &HirProgram) -> Result<MirProgram, CompilerError> {
        self.log("Generating MIR...");
        let mut mir_lowering = MirLowering::new();
        let mir = mir_lowering.lower(hir).map_err(CompilerError::MirError)?;

        self.log("Generating State Machines...");
        let state_machine_lowering = StateMachineLowering::new();
        let lowered_mir = state_machine_lowering
            .lower(&mir)
            .map_err(CompilerError::MirError)?;

        Ok(lowered_mir)
    }

    pub fn run_ssa_and_optimize(
        &self,
        mir: &MirProgram,
    ) -> Result<OptimizedSsaProgram, CompilerError> {
        self.log("Constructing SSA...");
        let mut ssa_program = SsaProgram {
            functions: Vec::new(),
        };

        for mir_fn in &mir.functions {
            let cfg = CfgBuilder::build(mir_fn).map_err(CompilerError::MirError)?;
            let dom = DominatorTree::build(&cfg).map_err(CompilerError::MirError)?;
            let dom_frontier =
                DominanceFrontier::build(&cfg, &dom).map_err(CompilerError::MirError)?;
            let placement = PhiPlacement::build(&cfg, &dom_frontier, mir_fn)
                .map_err(CompilerError::MirError)?;

            let ssa_func = VariableRenamer::rename(&cfg, &dom, &placement, mir_fn)
                .map_err(CompilerError::MirError)?;
            SsaValidator::validate(&ssa_func, &cfg).map_err(|e| {
                CompilerError::MirError(format!("In function '{}': {}", mir_fn.name, e))
            })?;
            ssa_program.functions.push(ssa_func);
        }

        self.log("Running Optimization Pipeline...");
        let mut opt_pipeline = OptimizationPipeline::new();

        if self.opt_level != SalivoOptLevel::Debug {
            opt_pipeline.add_pass(Box::new(
                salivo_ir::opt::function_inlining::FunctionInlining,
            ));
            opt_pipeline.add_pass(Box::new(salivo_ir::opt::constant_folding::ConstantFolder));
            opt_pipeline.add_pass(Box::new(
                salivo_ir::opt::constant_propagation::ConstantPropagation,
            ));
            opt_pipeline.add_pass(Box::new(salivo_ir::opt::copy_propagation::CopyPropagation));
            // Second pass of ConstantFolder: folds expressions whose operands were resolved to constants by propagation
            opt_pipeline.add_pass(Box::new(salivo_ir::opt::constant_folding::ConstantFolder));
            opt_pipeline.add_pass(Box::new(
                salivo_ir::opt::common_subexpression_elimination::CommonSubexpressionElimination,
            ));
            opt_pipeline.add_pass(Box::new(
                salivo_ir::opt::loop_invariant_code_motion::LoopInvariantCodeMotion,
            ));
            opt_pipeline.add_pass(Box::new(salivo_ir::opt::escape_analysis::EscapeAnalysis));
            opt_pipeline.add_pass(Box::new(salivo_ir::opt::arc_optimization::ArcOptimization));
            opt_pipeline.add_pass(Box::new(
                salivo_ir::opt::bounds_check_elimination::BoundsCheckElimination,
            ));
            opt_pipeline.add_pass(Box::new(
                salivo_ir::opt::dead_code_elimination::DeadCodeElimination,
            ));
            opt_pipeline.add_pass(Box::new(
                salivo_ir::opt::cfg_simplification::CfgSimplification,
            ));
            // Second pass of DeadCodeElimination: eliminates dead instructions and unused variables pruned by CFG simplification
            opt_pipeline.add_pass(Box::new(
                salivo_ir::opt::dead_code_elimination::DeadCodeElimination,
            ));
        }

        let optimized = opt_pipeline.optimize(ssa_program);
        Ok(optimized)
    }

    pub fn generate_llvm<'ctx>(
        &self,
        ctx: &'ctx Context,
        opt_program: &OptimizedSsaProgram,
        semantic_model: &'ctx salivo_semantic::analyzer::SemanticModel,
        module_name: &str,
    ) -> Result<Module<'ctx>, CompilerError> {
        self.log("Generating LLVM IR...");

        let config = TargetConfig {
            opt_level: self.opt_level,
            cpu: if self.native_cpu {
                "native".to_string()
            } else {
                "generic".to_string()
            },
            ..Default::default()
        };
        let mut codegen_ctx = SalivoCodegenContext::new(ctx, module_name, &config, semantic_model)?;

        let mut function_lowerer = FunctionLowerer::new(&mut codegen_ctx);
        function_lowerer.declare_functions(&opt_program.ssa.functions)?;

        for func in &opt_program.ssa.functions {
            let mut function_lowerer = FunctionLowerer::new(&mut codegen_ctx);
            function_lowerer.prepare_definitions(std::slice::from_ref(func))?;

            let ptr = func as *const salivo_ir::ssa::SsaFunction as usize;
            let llvm_func = codegen_ctx
                .functions
                .get_by_ptr(ptr)
                .or_else(|| codegen_ctx.functions.get_by_name(&func.name))
                .unwrap();
            let mut block_lowerer = BlockLowerer::new(&mut codegen_ctx);
            block_lowerer.create_blocks(llvm_func, &func.blocks)?;

            let mut cf_lowerer = ControlFlowLowerer::new(&mut codegen_ctx, &func.variables);
            cf_lowerer.allocate_phi_nodes(&func.blocks, &func.variables)?;

            let mut instruction_lowerer = InstructionLowerer::new_with_func_name(
                &mut codegen_ctx,
                &func.variables,
                &func.name,
            );
            if let Err(e) = instruction_lowerer.lower_function_instructions(&func.blocks) {
                if std::env::var("SALIVO_DEBUG_LOWERING").is_ok() {
                    eprintln!(
                        "[DEBUG] Error lowering instructions for function '{}': {:?}",
                        func.name, e
                    );
                }
                return Err(e.into());
            }

            let mut cf_lowerer2 = ControlFlowLowerer::new(&mut codegen_ctx, &func.variables);
            cf_lowerer2.lower_terminators(&func.blocks)?;
            cf_lowerer2.lower_phi_nodes(&func.blocks, &func.variables)?;
        }

        ModuleVerifier::verify_module(&codegen_ctx.module)?;

        // At this point, the module is fully generated in `codegen_ctx.module`
        // We need to extract it, but `module` is owned by `codegen_ctx`.
        // We'll just clone the module or return it.
        // Actually, SalivoCodegenContext's module is not easily extractable if it's public we can clone it.
        Ok(codegen_ctx.module)
    }

    pub fn build_executable(
        &self,
        module: &Module,
        out_path: &Path,
        keep_temp: bool,
    ) -> Result<ExecutableMetadata, CompilerError> {
        self.log("Verifying LLVM Module & Generating Object File...");
        let config = TargetConfig {
            opt_level: self.opt_level,
            cpu: if self.native_cpu {
                "native".to_string()
            } else {
                "generic".to_string()
            },
            ..Default::default()
        };
        let tm = TargetManager::create_target_machine(&config)
            .map_err(|e| CompilerError::BackendError(format!("{:?}", e)))?;

        let builder = ExecutableBuilder::new(&tm, module).with_opt_level(self.opt_level);

        self.log("Linking...");
        let metadata = builder.build(out_path, None)?;

        if keep_temp {
            use salivo_backend::object_writer::{ObjectWriter, OutputFileType};
            let build_dir = out_path.parent().unwrap();
            let stem = out_path.file_stem().unwrap().to_str().unwrap();

            let ll_path = build_dir.join(format!("{}.ll", stem));
            let obj_path = build_dir.join(format!("{}.o", stem));

            ObjectWriter::emit_file(&tm, module, &ll_path, OutputFileType::LlvmIr)
                .map_err(|e| CompilerError::BackendError(format!("{:?}", e)))?;
            ObjectWriter::emit_file(&tm, module, &obj_path, OutputFileType::Object)
                .map_err(|e| CompilerError::BackendError(format!("{:?}", e)))?;
        }

        Ok(metadata)
    }

    pub fn compile(
        &self,
        module_name: &str,
        out_path: &Path,
        keep_temp: bool,
        is_bin: bool,
    ) -> Result<Option<ExecutableMetadata>, CompilerError> {
        let ast = self.run_frontend()?;
        let semantic_model = self.run_semantic(&ast)?;

        if !is_bin {
            if self.verbose {
                println!("Library Check Successful.");
            }
            return Ok(None);
        }

        let hir = self.run_hir(&ast, &semantic_model)?;
        let mir = self.run_mir(&hir)?;
        let opt_ssa = self.run_ssa_and_optimize(&mir)?;

        let ctx = Context::create();
        let module = self.generate_llvm(&ctx, &opt_ssa, &semantic_model, module_name)?;
        let metadata = self.build_executable(&module, out_path, keep_temp)?;

        Ok(Some(metadata))
    }

    pub fn run_jit(&self, module_name: &str) -> Result<i32, CompilerError> {
        let ast = self.run_frontend()?;
        let semantic_model = self.run_semantic(&ast)?;
        let hir = self.run_hir(&ast, &semantic_model)?;
        let mir = self.run_mir(&hir)?;
        let opt_ssa = self.run_ssa_and_optimize(&mir)?;

        let ctx = Context::create();
        let module = self.generate_llvm(&ctx, &opt_ssa, &semantic_model, module_name)?;

        let config = TargetConfig {
            opt_level: self.opt_level,
            cpu: if self.native_cpu {
                "native".to_string()
            } else {
                "generic".to_string()
            },
            ..Default::default()
        };
        let tm = TargetManager::create_target_machine(&config)
            .map_err(|e| CompilerError::BackendError(format!("{:?}", e)))?;

        salivo_backend::jit::JitEngine::run_module_with_target(&module, &tm, self.opt_level)
            .map_err(|e| CompilerError::BackendError(format!("{:?}", e)))
    }
}
