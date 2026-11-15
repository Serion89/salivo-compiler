// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use salivo_backend::context::SalivoCodegenContext;
use salivo_backend::executable::ExecutableBuilder;
use salivo_backend::functions::FunctionLowerer;
use salivo_backend::linker::{LinkerConfig, LinkerDriver};
use salivo_backend::object_writer::{ObjectWriter, OutputFileType};
use salivo_backend::target::{TargetConfig, TargetManager};
use salivo_backend::verification::ModuleVerifier;
use salivo_frontend::lexer::Lexer;
use salivo_frontend::parser::Parser;
use salivo_ir::cfg::CfgBuilder;
use salivo_ir::dom::DominatorTree;
use salivo_ir::dom_frontier::DominanceFrontier;
use salivo_ir::hir_lowering::HirLowering;
use salivo_ir::mir_lowering::MirLowering;
use salivo_ir::mir_state_machine::StateMachineLowering;
use salivo_ir::opt::OptimizationPipeline;
use salivo_ir::phi::PhiPlacement;
use salivo_ir::renamer::VariableRenamer;
use salivo_ir::ssa::SsaProgram;
use salivo_ir::ssa_validator::SsaValidator;
use salivo_semantic::analyzer::SemanticAnalyzer;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

fn find_std_dir() -> PathBuf {
    let mut current = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    loop {
        let std_path = current.join("std");
        if std_path.is_dir() {
            return std_path;
        }
        if !current.pop() {
            break;
        }
    }
    PathBuf::from("std")
}

fn discover_project_files(dir: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
    let mut files = Vec::new();
    if dir.is_dir() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                files.extend(discover_project_files(&path)?);
            } else if path.extension().and_then(|s| s.to_str()) == Some("sal") {
                files.push(path);
            }
        }
    }
    Ok(files)
}

#[test]
fn profile_complete_sf_run_pipeline() {
    println!("\n========================================================");
    println!("       PHASE 1 — EMPIRICAL PROFILING BREAKDOWN          ");
    println!("========================================================");

    let total_start = Instant::now();

    // 1. CLI / Dir discovery
    let t0 = Instant::now();
    let std_dir = find_std_dir();
    let t1 = Instant::now();
    println!("1. Project/std dir discovery:               {:?}", t1 - t0);

    // 2. Stdlib file discovery
    let std_files = discover_project_files(&std_dir).unwrap_or_default();
    let t2 = Instant::now();
    println!(
        "2. Stdlib file discovery ({} files):         {:?}",
        std_files.len(),
        t2 - t1
    );

    // 3. Stdlib disk reads
    let mut combined = String::new();
    let core_files = [
        "prelude.sal",
        "core.sal",
        "option.sal",
        "mem.sal",
        "strings.sal",
        "math.sal",
        "time.sal",
    ];
    for name in &core_files {
        let file = std_dir.join(name);
        if file.exists() {
            let content = fs::read_to_string(&file).unwrap();
            let stem = file.file_stem().unwrap().to_str().unwrap();
            if !content.contains("module ") {
                combined.push_str(&format!("module salivo.std.{};\n", stem));
            }
            combined.push_str(&content);
            combined.push_str("\n\n");
        }
    }
    let t3 = Instant::now();
    println!(
        "3. Stdlib disk reads ({} bytes):         {:?}",
        combined.len(),
        t3 - t2
    );

    // 4. User source prep
    let user_content =
        "module main;\n\nfunc main() -> int {\n    outln(\"hello\");\n    return 0;\n}\n";
    combined.push_str(user_content);
    let t4 = Instant::now();
    println!("4. User source prep & concat:               {:?}", t4 - t3);

    // 5. Lexing
    let lex_start = Instant::now();
    let lexer = Lexer::new(&combined);
    let tokens = lexer.lex().unwrap();
    let lex_end = Instant::now();
    println!(
        "5. Lexing ({} tokens):                    {:?}",
        tokens.len(),
        lex_end - lex_start
    );

    // 6. Parsing
    let parse_start = Instant::now();
    let mut parser = Parser::new(tokens);
    let ast = parser.parse().unwrap();
    let parse_end = Instant::now();
    println!(
        "6. Parsing AST:                             {:?}",
        parse_end - parse_start
    );

    // 7. Semantic Analysis
    let sem_start = Instant::now();
    let analyzer = SemanticAnalyzer::new();
    let model = analyzer.analyze(&ast).unwrap();
    let sem_end = Instant::now();
    println!(
        "7. Semantic Analysis:                      {:?}",
        sem_end - sem_start
    );

    // 8. HIR
    let hir_start = Instant::now();
    let hir_lowering = HirLowering::new(&model);
    let hir = hir_lowering.lower(&ast).unwrap();
    let hir_end = Instant::now();
    println!(
        "8. HIR Lowering:                            {:?}",
        hir_end - hir_start
    );

    // 9. MIR & State Machines
    let mir_start = Instant::now();
    let mut mir_lowering = MirLowering::new();
    let mir = mir_lowering.lower(&hir).unwrap();
    let sm_lowering = StateMachineLowering::new();
    let lowered_mir = sm_lowering.lower(&mir).unwrap();
    let mir_end = Instant::now();
    println!(
        "9. MIR & State Machine Lowering:           {:?}",
        mir_end - mir_start
    );

    // 10. SSA & Optimizations
    let ssa_start = Instant::now();
    let mut ssa_program = SsaProgram {
        functions: Vec::new(),
    };
    for mir_fn in &lowered_mir.functions {
        let cfg = CfgBuilder::build(mir_fn).unwrap();
        let dom = DominatorTree::build(&cfg).unwrap();
        let dom_frontier = DominanceFrontier::build(&cfg, &dom).unwrap();
        let placement = PhiPlacement::build(&cfg, &dom_frontier, mir_fn).unwrap();
        let ssa_func = VariableRenamer::rename(&cfg, &dom, &placement, mir_fn).unwrap();
        SsaValidator::validate(&ssa_func, &cfg).unwrap();
        ssa_program.functions.push(ssa_func);
    }
    let mut opt_pipeline = OptimizationPipeline::new();
    opt_pipeline.add_pass(Box::new(salivo_ir::opt::constant_folding::ConstantFolder));
    opt_pipeline.add_pass(Box::new(
        salivo_ir::opt::constant_propagation::ConstantPropagation,
    ));
    opt_pipeline.add_pass(Box::new(
        salivo_ir::opt::dead_code_elimination::DeadCodeElimination,
    ));
    opt_pipeline.add_pass(Box::new(salivo_ir::opt::copy_propagation::CopyPropagation));
    opt_pipeline.add_pass(Box::new(
        salivo_ir::opt::function_inlining::FunctionInlining,
    ));
    opt_pipeline.add_pass(Box::new(salivo_ir::opt::constant_folding::ConstantFolder));
    opt_pipeline.add_pass(Box::new(
        salivo_ir::opt::dead_code_elimination::DeadCodeElimination,
    ));
    opt_pipeline.add_pass(Box::new(
        salivo_ir::opt::cfg_simplification::CfgSimplification,
    ));
    opt_pipeline.add_pass(Box::new(
        salivo_ir::opt::common_subexpression_elimination::CommonSubexpressionElimination,
    ));
    opt_pipeline.add_pass(Box::new(
        salivo_ir::opt::loop_invariant_code_motion::LoopInvariantCodeMotion,
    ));
    opt_pipeline.add_pass(Box::new(salivo_ir::opt::escape_analysis::EscapeAnalysis));
    opt_pipeline.add_pass(Box::new(salivo_ir::opt::arc_optimization::ArcOptimization));
    let opt_ssa = opt_pipeline.optimize(ssa_program);
    let ssa_end = Instant::now();
    println!(
        "10. SSA Construction & Optimizations:      {:?}",
        ssa_end - ssa_start
    );

    // 11. LLVM Context Creation
    let llvm_ctx_start = Instant::now();
    let ctx = inkwell::context::Context::create();
    let config = TargetConfig::default();
    let mut codegen_ctx = SalivoCodegenContext::new(&ctx, "main", &config, &model).unwrap();
    let llvm_ctx_end = Instant::now();
    println!(
        "11. LLVM Context & Codegen Setup:           {:?}",
        llvm_ctx_end - llvm_ctx_start
    );

    // 12. LLVM IR Codegen
    let llvm_gen_start = Instant::now();
    let mut function_lowerer = FunctionLowerer::new(&mut codegen_ctx);
    function_lowerer
        .declare_functions(&opt_ssa.ssa.functions)
        .unwrap();
    for func in &opt_ssa.ssa.functions {
        let mut function_lowerer = FunctionLowerer::new(&mut codegen_ctx);
        function_lowerer
            .prepare_definitions(std::slice::from_ref(func))
            .unwrap();
        let ptr = func as *const salivo_ir::ssa::SsaFunction as usize;
        let llvm_func = codegen_ctx
            .functions
            .get_by_ptr(ptr)
            .or_else(|| codegen_ctx.functions.get_by_name(&func.name))
            .unwrap();
        let mut block_lowerer = salivo_backend::blocks::BlockLowerer::new(&mut codegen_ctx);
        block_lowerer
            .create_blocks(llvm_func, &func.blocks)
            .unwrap();
        let mut cf_lowerer = salivo_backend::control_flow::ControlFlowLowerer::new(
            &mut codegen_ctx,
            &func.variables,
        );
        cf_lowerer
            .allocate_phi_nodes(&func.blocks, &func.variables)
            .unwrap();
        let mut instruction_lowerer =
            salivo_backend::instructions::InstructionLowerer::new_with_func_name(
                &mut codegen_ctx,
                &func.variables,
                &func.name,
            );
        instruction_lowerer
            .lower_function_instructions(&func.blocks)
            .unwrap();
        let mut cf_lowerer2 = salivo_backend::control_flow::ControlFlowLowerer::new(
            &mut codegen_ctx,
            &func.variables,
        );
        cf_lowerer2.lower_terminators(&func.blocks).unwrap();
        cf_lowerer2
            .lower_phi_nodes(&func.blocks, &func.variables)
            .unwrap();
    }
    ModuleVerifier::verify_module(&codegen_ctx.module).unwrap();
    let llvm_gen_end = Instant::now();
    println!(
        "12. LLVM IR Codegen & Module Verification: {:?}",
        llvm_gen_end - llvm_gen_start
    );

    // 13. Target Machine Creation
    let tm_start = Instant::now();
    let tm = TargetManager::create_target_machine(&config).unwrap();
    let tm_end = Instant::now();
    println!(
        "13. LLVM TargetMachine Creation:           {:?}",
        tm_end - tm_start
    );

    // 14. Object File Emission
    let obj_start = Instant::now();
    let temp_obj_path = std::env::temp_dir().join("salivo_prof_test.o");
    ObjectWriter::emit_file(
        &tm,
        &codegen_ctx.module,
        &temp_obj_path,
        OutputFileType::Object,
    )
    .unwrap();
    let obj_end = Instant::now();
    println!(
        "14. LLVM Object Emission (.o):             {:?}",
        obj_end - obj_start
    );

    // 15. Linker Discovery
    let link_disc_start = Instant::now();
    let linker_driver = LinkerDriver::new(LinkerConfig::default());
    let _linker_bin = linker_driver.discover_linker().unwrap();
    let link_disc_end = Instant::now();
    println!(
        "15. Linker Discovery (gcc --version):      {:?}",
        link_disc_end - link_disc_start
    );

    // 16. Native Linker Execution (Current default driver)
    let link_exec_start = Instant::now();
    let out_exe = std::env::temp_dir().join("salivo_prof_test.exe");
    let builder = ExecutableBuilder::new(&tm, &codegen_ctx.module);
    let _meta = builder.build(&out_exe, None).unwrap();
    let link_exec_end = Instant::now();
    println!(
        "16. Native Linker Execution (Current):     {:?}",
        link_exec_end - link_exec_start
    );

    // 17. Process Execution
    let proc_start = Instant::now();
    let status = Command::new(&out_exe).status().unwrap();
    let proc_end = Instant::now();
    println!(
        "17. Generated Process Execution (.exe):   {:?} (exit code {:?})",
        proc_end - proc_start,
        status.code()
    );

    let total_end = Instant::now();
    println!("--------------------------------------------------------");
    println!(
        "TOTAL END-TO-END PIPELINE TIME:            {:?}",
        total_end - total_start
    );
    println!("========================================================\n");
}
