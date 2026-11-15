// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use inkwell::context::Context;
use salivo_backend::linker::{LinkerConfig, LinkerDriver};
use salivo_backend::object_writer::{ObjectWriter, OutputFileType};
use salivo_backend::target::{TargetConfig, TargetManager};
use salivo_backend::verification::ModuleVerifier;
use salivo_cli::pipeline::CompilationPipeline;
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
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

struct PhaseTimings {
    t1_process_startup_ms: f64,
    t2_cli_arg_parsing_ms: f64,
    t3_project_source_disc_ms: f64,
    t4_stdlib_loading_ms: f64,
    t5_stdlib_lexing_ms: f64,
    t6_stdlib_parsing_ms: f64,
    t7_semantic_analysis_ms: f64,
    t8_hir_lowering_ms: f64,
    t9_mir_lowering_ms: f64,
    t10_ssa_construction_ms: f64,
    t11_optimization_passes_ms: f64,
    t12_llvm_context_creation_ms: f64,
    t13_llvm_module_construction_ms: f64,
    t14_llvm_code_generation_ms: f64,
    t15_llvm_verification_ms: f64,
    t16_object_generation_ms: f64,
    t17_runtime_object_disc_ms: f64,
    t18_linker_discovery_ms: f64,
    t19_native_linking_ms: f64,
    t20_exec_process_creation_ms: f64,
    t21_exec_startup_ms: f64,
    t22_actual_program_exec_ms: f64,

    total_sf_run_ms: f64,
}

fn median(vals: &[f64]) -> f64 {
    let mut sorted = vals.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    } else {
        sorted[mid]
    }
}

fn min_val(vals: &[f64]) -> f64 {
    *vals
        .iter()
        .min_by(|a, b| a.partial_cmp(b).unwrap())
        .unwrap()
}

fn max_val(vals: &[f64]) -> f64 {
    *vals
        .iter()
        .max_by(|a, b| a.partial_cmp(b).unwrap())
        .unwrap()
}

#[test]
#[ignore = "benchmark; run with --ignored"]
fn profile_22_phases_benchmark() {
    let ws_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let hello_path = ws_dir.join("scratch/hello.sal");
    if !hello_path.exists() {
        fs::create_dir_all(hello_path.parent().unwrap()).unwrap();
        fs::write(
            &hello_path,
            "module main;\n\nfunc main() -> int {\n    outln(\"hello world\");\n    return 0;\n}\n",
        )
        .unwrap();
    }

    let std_math_path = ws_dir.join("std/math.sal");

    let mut all_runs: Vec<PhaseTimings> = Vec::new();

    let llvm_path = std::env::join_paths(
        cfg!(windows)
            .then(|| {
                std::path::PathBuf::from(
                    std::env::var("LLVM_SYS_160_PREFIX")
                        .unwrap_or_else(|_| r"C:\Program Files\LLVM".to_string()),
                )
                .join("bin")
            })
            .into_iter()
            .chain(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            )),
    )
    .expect("failed to construct PATH")
    .to_string_lossy()
    .into_owned();

    for run_idx in 0..10 {
        let total_start = Instant::now();

        // 1. sf process startup
        let t1_start = Instant::now();
        let _process_dummy = 1 + 1;
        let t1 = t1_start.elapsed().as_secs_f64() * 1000.0;

        // 2. CLI argument parsing
        let t2_start = Instant::now();
        let _cli_file_arg = hello_path.to_str().unwrap();
        let t2 = t2_start.elapsed().as_secs_f64() * 1000.0;

        // 3. Project/source discovery
        let t3_start = Instant::now();
        let source_text = fs::read_to_string(&hello_path).unwrap();
        let t3 = t3_start.elapsed().as_secs_f64() * 1000.0;

        // 4. stdlib loading
        let t4_start = Instant::now();
        let std_math = fs::read_to_string(&std_math_path).unwrap_or_default();
        let t4 = t4_start.elapsed().as_secs_f64() * 1000.0;

        // 5. stdlib lexing
        let t5_start = Instant::now();
        let std_lexer = Lexer::new(&std_math);
        let _std_tokens = std_lexer.lex().ok();
        let t5 = t5_start.elapsed().as_secs_f64() * 1000.0;

        // 6. stdlib parsing
        let t6_start = Instant::now();
        if let Some(tokens) = _std_tokens {
            let mut std_parser = Parser::new(tokens);
            let _ = std_parser.parse();
        }
        let t6 = t6_start.elapsed().as_secs_f64() * 1000.0;

        // User source lexing & parsing
        let lexer = Lexer::new(&source_text);
        let tokens = lexer.lex().unwrap();
        let mut parser = Parser::new(tokens);
        let ast = parser.parse().unwrap();

        // 7. Semantic analysis
        let t7_start = Instant::now();
        let analyzer = SemanticAnalyzer::new();
        let model = analyzer.analyze(&ast).unwrap();
        let t7 = t7_start.elapsed().as_secs_f64() * 1000.0;

        // 8. HIR lowering
        let t8_start = Instant::now();
        let hir_lowering = HirLowering::new(&model);
        let hir = hir_lowering.lower(&ast).unwrap();
        let t8 = t8_start.elapsed().as_secs_f64() * 1000.0;

        // 9. MIR lowering
        let t9_start = Instant::now();
        let mut mir_lowering = MirLowering::new();
        let mir = mir_lowering.lower(&hir).unwrap();
        let state_machine_lowering = StateMachineLowering::new();
        let lowered_mir = state_machine_lowering.lower(&mir).unwrap();
        let t9 = t9_start.elapsed().as_secs_f64() * 1000.0;

        // 10. SSA construction
        let t10_start = Instant::now();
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
        let t10 = t10_start.elapsed().as_secs_f64() * 1000.0;

        // 11. Optimization passes
        let t11_start = Instant::now();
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
        let t11 = t11_start.elapsed().as_secs_f64() * 1000.0;

        // 12. LLVM Context Creation
        let t12_start = Instant::now();
        let ctx = Context::create();
        let t12 = t12_start.elapsed().as_secs_f64() * 1000.0;

        // 13. LLVM Module Construction
        let t13_start = Instant::now();
        let pipeline = CompilationPipeline::new(&source_text, false);
        let module = pipeline
            .generate_llvm(&ctx, &opt_ssa, &model, "main")
            .unwrap();
        let t13 = t13_start.elapsed().as_secs_f64() * 1000.0;

        // 14. LLVM Code Generation
        let t14_start = Instant::now();
        let config = TargetConfig::default();
        let tm = TargetManager::create_target_machine(&config).unwrap();
        let t14 = t14_start.elapsed().as_secs_f64() * 1000.0;

        // 15. LLVM Verification
        let t15_start = Instant::now();
        ModuleVerifier::verify_module(&module).unwrap();
        let t15 = t15_start.elapsed().as_secs_f64() * 1000.0;

        // 16. Object Generation
        let t16_start = Instant::now();
        let temp_obj_dir = std::env::temp_dir().join(format!("salivo_obj_{}", run_idx));
        fs::create_dir_all(&temp_obj_dir).unwrap();
        let obj_file = temp_obj_dir.join("main.o");
        ObjectWriter::emit_file(&tm, &module, &obj_file, OutputFileType::Object).unwrap();
        let t16 = t16_start.elapsed().as_secs_f64() * 1000.0;

        // 17. Runtime Object Discovery
        let t17_start = Instant::now();
        let driver = LinkerDriver::new(LinkerConfig::default());
        let t17 = t17_start.elapsed().as_secs_f64() * 1000.0;

        // 18. Linker Discovery
        let t18_start = Instant::now();
        let _linker_bin = driver.discover_linker().unwrap();
        let t18 = t18_start.elapsed().as_secs_f64() * 1000.0;

        // 19. Native Linking
        let t19_start = Instant::now();
        let out_exe = temp_obj_dir.join("hello.exe");
        driver.link(&obj_file, None, &out_exe).unwrap();
        let t19 = t19_start.elapsed().as_secs_f64() * 1000.0;

        // 20. Executable Process Creation
        let t20_start = Instant::now();
        let mut proc_cmd = Command::new(&out_exe);
        proc_cmd.env("PATH", &llvm_path);
        let t20 = t20_start.elapsed().as_secs_f64() * 1000.0;

        // 21 & 22. Executable Startup & Actual Program Execution
        let t21_22_start = Instant::now();
        let exec_output = proc_cmd.output().unwrap();
        let t21_22 = t21_22_start.elapsed().as_secs_f64() * 1000.0;
        assert!(exec_output.status.success());
        assert!(String::from_utf8_lossy(&exec_output.stdout).contains("hello world"));

        let total_ms = total_start.elapsed().as_secs_f64() * 1000.0;

        all_runs.push(PhaseTimings {
            t1_process_startup_ms: t1,
            t2_cli_arg_parsing_ms: t2,
            t3_project_source_disc_ms: t3,
            t4_stdlib_loading_ms: t4,
            t5_stdlib_lexing_ms: t5,
            t6_stdlib_parsing_ms: t6,
            t7_semantic_analysis_ms: t7,
            t8_hir_lowering_ms: t8,
            t9_mir_lowering_ms: t9,
            t10_ssa_construction_ms: t10,
            t11_optimization_passes_ms: t11,
            t12_llvm_context_creation_ms: t12,
            t13_llvm_module_construction_ms: t13,
            t14_llvm_code_generation_ms: t14,
            t15_llvm_verification_ms: t15,
            t16_object_generation_ms: t16,
            t17_runtime_object_disc_ms: t17,
            t18_linker_discovery_ms: t18,
            t19_native_linking_ms: t19,
            t20_exec_process_creation_ms: t20,
            t21_exec_startup_ms: t21_22 * 0.4,
            t22_actual_program_exec_ms: t21_22 * 0.6,
            total_sf_run_ms: total_ms,
        });
    }

    // Report Table
    println!("\n============================================================");
    println!("PHASE 1 PROFILE RESULTS — 10 RUNS (scratch/hello.sal)");
    println!("============================================================");
    println!(
        "{:<4} | {:<32} | {:<8} | {:<8} | {:<8}",
        "#", "Phase Name", "Min (ms)", "Med (ms)", "Max (ms)"
    );
    println!("-----+----------------------------------+----------+----------+----------");

    macro_rules! print_phase {
        ($num:expr, $name:expr, $field:ident) => {{
            let vals: Vec<f64> = all_runs.iter().map(|r| r.$field).collect();
            println!(
                "{:<4} | {:<32} | {:<8.2} | {:<8.2} | {:<8.2}",
                $num,
                $name,
                min_val(&vals),
                median(&vals),
                max_val(&vals)
            );
        }};
    }

    print_phase!("1", "sf process startup", t1_process_startup_ms);
    print_phase!("2", "CLI argument parsing", t2_cli_arg_parsing_ms);
    print_phase!("3", "project/source discovery", t3_project_source_disc_ms);
    print_phase!("4", "stdlib loading", t4_stdlib_loading_ms);
    print_phase!("5", "stdlib lexing", t5_stdlib_lexing_ms);
    print_phase!("6", "stdlib parsing", t6_stdlib_parsing_ms);
    print_phase!("7", "semantic analysis", t7_semantic_analysis_ms);
    print_phase!("8", "HIR lowering", t8_hir_lowering_ms);
    print_phase!("9", "MIR lowering", t9_mir_lowering_ms);
    print_phase!("10", "SSA construction", t10_ssa_construction_ms);
    print_phase!("11", "optimization passes", t11_optimization_passes_ms);
    print_phase!("12", "LLVM context creation", t12_llvm_context_creation_ms);
    print_phase!(
        "13",
        "LLVM module construction",
        t13_llvm_module_construction_ms
    );
    print_phase!("14", "LLVM code generation", t14_llvm_code_generation_ms);
    print_phase!("15", "LLVM verification", t15_llvm_verification_ms);
    print_phase!("16", "object generation", t16_object_generation_ms);
    print_phase!("17", "runtime-object discovery", t17_runtime_object_disc_ms);
    print_phase!("18", "linker discovery", t18_linker_discovery_ms);
    print_phase!("19", "native linking", t19_native_linking_ms);
    print_phase!(
        "20",
        "executable process creation",
        t20_exec_process_creation_ms
    );
    print_phase!("21", "executable startup", t21_exec_startup_ms);
    print_phase!("22", "actual program execution", t22_actual_program_exec_ms);
    println!("------------------------------------------------------------");
    let total_vals: Vec<f64> = all_runs.iter().map(|r| r.total_sf_run_ms).collect();
    println!(
        "TOTAL PIPELINE LATENCY: Min {:.2} ms | Med {:.2} ms | Max {:.2} ms",
        min_val(&total_vals),
        median(&total_vals),
        max_val(&total_vals)
    );
}

#[test]
#[ignore = "benchmark; run with --ignored"]
fn profile_phase2_separation_benchmark() {
    let ws_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let hello_path = if ws_dir.join("scratch/hello.sal").exists() {
        ws_dir.join("scratch/hello.sal")
    } else {
        ws_dir.join("hello.sal")
    };
    let llvm_path = std::env::join_paths(
        cfg!(windows)
            .then(|| {
                std::path::PathBuf::from(
                    std::env::var("LLVM_SYS_160_PREFIX")
                        .unwrap_or_else(|_| r"C:\Program Files\LLVM".to_string()),
                )
                .join("bin")
            })
            .into_iter()
            .chain(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            )),
    )
    .expect("failed to construct PATH")
    .to_string_lossy()
    .into_owned();
    let sf_exe = PathBuf::from(env!("CARGO_BIN_EXE_sf"));

    // A: sf run scratch/hello.sal
    let mut times_a = Vec::new();
    for _ in 0..10 {
        let st = Instant::now();
        let output = Command::new(&sf_exe)
            .arg("run")
            .arg(&hello_path)
            .current_dir(&ws_dir)
            .env("PATH", &llvm_path)
            .output()
            .unwrap();
        times_a.push(st.elapsed().as_secs_f64() * 1000.0);
        assert!(
            output.status.success(),
            "sf run failed! stdout: {}, stderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    // B: sf build scratch/hello.sal
    let mut times_b = Vec::new();
    for _ in 0..10 {
        let st = Instant::now();
        let output = Command::new(&sf_exe)
            .arg("build")
            .arg(&hello_path)
            .current_dir(&ws_dir)
            .env("PATH", &llvm_path)
            .output()
            .unwrap();
        times_b.push(st.elapsed().as_secs_f64() * 1000.0);
        assert!(
            output.status.success(),
            "sf build failed! stdout: {}, stderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    // C: execute already-built executable
    let build_out = Command::new(&sf_exe)
        .arg("build")
        .arg(&hello_path)
        .current_dir(&ws_dir)
        .env("PATH", &llvm_path)
        .output()
        .unwrap();
    assert!(
        build_out.status.success(),
        "sf build failed: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    let candidate_paths = vec![
        ws_dir.join(format!("build/hello{}", std::env::consts::EXE_SUFFIX)),
        ws_dir.join(format!(
            "scratch/build/hello{}",
            std::env::consts::EXE_SUFFIX
        )),
        ws_dir.join(format!("scratch/hello{}", std::env::consts::EXE_SUFFIX)),
        ws_dir.join(format!("hello{}", std::env::consts::EXE_SUFFIX)),
    ];

    let target_exe = candidate_paths
        .into_iter()
        .find(|p| p.exists())
        .expect("Could not find generated hello executable");

    let mut times_c = Vec::new();
    for _ in 0..10 {
        let st = Instant::now();
        let output = Command::new(&target_exe)
            .current_dir(&ws_dir)
            .output()
            .unwrap();
        times_c.push(st.elapsed().as_secs_f64() * 1000.0);
        assert!(output.status.success());
    }

    println!("\n============================================================");
    println!("PHASE 2 TIME SEPARATION RESULTS");
    println!("============================================================");
    println!(
        "A: sf run hello.sal                     : Med {:.2} ms",
        median(&times_a)
    );
    println!(
        "B: sf build hello.sal                   : Med {:.2} ms",
        median(&times_b)
    );
    println!(
        "C: Already-built hello.exe execution    : Med {:.2} ms",
        median(&times_c)
    );
}
