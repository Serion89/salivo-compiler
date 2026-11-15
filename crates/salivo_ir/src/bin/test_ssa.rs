// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use salivo_frontend::lexer::core::Lexer;
use salivo_frontend::parser::Parser;
use salivo_ir::cfg::CfgBuilder;
use salivo_ir::dom::DominatorTree;
use salivo_ir::dom_frontier::DominanceFrontier;
use salivo_ir::hir_lowering::HirLowering;
use salivo_ir::mir_lowering::MirLowering;
use salivo_ir::opt::OptimizationPipeline;
use salivo_ir::phi::PhiPlacement;
use salivo_ir::renamer::VariableRenamer;
use salivo_ir::ssa::SsaProgram;
use salivo_semantic::analyzer::SemanticAnalyzer;

fn main() {
    let src = "
func main() -> int {
    int a = 5;
    int b = 10;
    int score = 0;
    
    if a == 5 { score = score + 1; }
    if a != b { score = score + 1; }
    if a < b { score = score + 1; }
    if a <= 5 { score = score + 1; }
    if b > a { score = score + 1; }
    if b >= 10 { score = score + 1; }
    
    return score; // Should be 6
}
    ";
    let tokens = Lexer::new(src).lex().unwrap();
    let mut parser = Parser::new(tokens);
    let program = parser.parse().unwrap();
    let analyzer = SemanticAnalyzer::new();
    let model = analyzer.analyze(&program).unwrap();
    let hir = HirLowering::new(&model).lower(&program).unwrap();
    let mut mir_lowering = MirLowering::new();
    let mir = mir_lowering.lower(&hir).unwrap();

    let mut ssa_program = SsaProgram {
        functions: Vec::new(),
    };
    for mir_fn in &mir.functions {
        let cfg = CfgBuilder::build(mir_fn).unwrap();
        let dom = DominatorTree::build(&cfg).unwrap();
        let dom_frontier = DominanceFrontier::build(&cfg, &dom).unwrap();
        let placement = PhiPlacement::build(&cfg, &dom_frontier, mir_fn).unwrap();

        let ssa_func = VariableRenamer::rename(&cfg, &dom, &placement, mir_fn).unwrap();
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

    let optimized = opt_pipeline.optimize(ssa_program);
    println!("{:#?}", optimized.ssa.functions[0]);
}
