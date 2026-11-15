// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// Escape Analysis for Salivo's SSA IR.
///
/// This pass performs a conservative data-flow analysis to determine whether each
/// SSA variable can remain on the stack or must escape to the heap. It does NOT
/// modify the IR — it only computes and stores metadata for consumption by future
/// passes (ARC Optimization, LLVM lowering).
///
/// # Algorithm
///
/// The analysis operates in two phases:
///
/// **Phase A — Initial Classification**
/// Every variable is walked once. Scalar primitives (Int, Float, Bool, Char) start
/// as `NoEscape`. Variables returned from the function are marked `Return`. Variables
/// passed as arguments to calls are marked `Argument`. Assignments create alias
/// edges that are tracked for Phase B.
///
/// **Phase B — Fixed-Point Propagation**
/// Because Phi nodes merge control-flow paths, and assignments create aliases,
/// escape information must propagate transitively. The analysis iterates until
/// no variable's escape state changes:
///   - Phi targets inherit the join (max) of all incoming variable states.
///   - Alias targets inherit the state of their source if it is higher.
///
/// # Complexity
///
/// O(V × I) in the worst case, where V is the number of variables and I is the
/// number of iterations until convergence. In practice, convergence is fast because
/// escape states can only increase (lattice monotonicity).
///
/// # Conservative Guarantees
///
/// - If uncertain, the analysis classifies a variable as `Unknown` (fully escaping).
/// - False positives (marking something as escaping when it doesn't) are acceptable.
/// - False negatives (marking something as non-escaping when it does) are not.
/// - All call arguments are assumed to escape unless the callee is proven pure.
///
/// # Future Integration
///
/// - **ARC Optimization**: Non-escaping reference-counted objects can have their
///   retain/release pairs elided entirely.
/// - **LLVM Backend**: Non-escaping allocations can be lowered to `alloca` instead
///   of heap allocation calls.
use crate::opt::{OptimizationPass, OptimizationStats};
use crate::ssa::{
    SsaFunction, SsaInstruction, SsaOperand, SsaProgram, SsaTerminator, SsaVariableId,
};
use salivo_semantic::types::SemanticType;
use std::collections::HashMap;
use std::time::Instant;

/// Represents how far a variable's value can escape from its defining function.
///
/// States form a lattice ordered by increasing severity:
/// `NoEscape < Local < Return < Argument < Global < Unknown`
///
/// When two states merge (e.g., at a Phi node), the result is always the
/// higher (more conservative) state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EscapeState {
    /// The variable stays entirely within the function and never aliases
    /// anything that escapes. Safe for stack allocation.
    NoEscape = 0,

    /// The variable escapes within the function (e.g., stored into another
    /// local struct field) but does not leave the function boundary.
    Local = 1,

    /// The variable escapes through a `return` statement. The caller
    /// receives the value, so it cannot be stack-allocated in this frame.
    Return = 2,

    /// The variable escapes through a function call argument. The callee
    /// may store it arbitrarily, so it must be treated as heap-allocated
    /// unless interprocedural analysis proves otherwise.
    Argument = 3,

    /// The variable escapes to globally reachable memory (e.g., stored
    /// into a global variable or a static field).
    Global = 4,

    /// The escape state cannot be determined. Treated conservatively as
    /// fully escaping.
    Unknown = 5,
}

impl EscapeState {
    /// Lattice join: returns the more conservative (higher) of two states.
    pub fn join(self, other: EscapeState) -> EscapeState {
        std::cmp::max(self, other)
    }

    /// Returns true if this state indicates the value definitely does not
    /// escape the function.
    pub fn is_non_escaping(self) -> bool {
        matches!(self, EscapeState::NoEscape | EscapeState::Local)
    }
}

/// The result of escape analysis for a single function.
#[derive(Debug, Clone)]
pub struct EscapeAnalysisResult {
    /// Maps every SSA variable to its computed escape state.
    pub variable_states: HashMap<SsaVariableId, EscapeState>,

    /// Number of variables that can safely remain on the stack.
    pub stack_candidates: usize,

    /// Number of variables that must escape to the heap.
    pub heap_candidates: usize,
}

/// The Escape Analysis optimization pass.
///
/// Despite implementing `OptimizationPass`, this pass does not modify
/// any instructions — it only computes metadata and stores it on the
/// `SsaFunction` for consumption by later passes.
pub struct EscapeAnalysis;

impl OptimizationPass for EscapeAnalysis {
    fn name(&self) -> &'static str {
        "Escape Analysis"
    }

    fn run(&mut self, program: &mut SsaProgram) -> OptimizationStats {
        let start = Instant::now();
        let mut stats = OptimizationStats::default();

        for func in &mut program.functions {
            let result = Self::analyze_function(func);

            stats.allocations_analyzed += result.variable_states.len();
            stats.stack_candidates += result.stack_candidates;
            stats.heap_candidates += result.heap_candidates;

            for state in result.variable_states.values() {
                match state {
                    EscapeState::NoEscape | EscapeState::Local => {}
                    EscapeState::Unknown => stats.unknown_values += 1,
                    _ => stats.escaping_values += 1,
                }
            }

            func.escape_analysis = Some(result);
        }

        stats.time = start.elapsed();
        stats
    }
}

impl EscapeAnalysis {
    pub fn analyze_function(func: &SsaFunction) -> EscapeAnalysisResult {
        let mut states: HashMap<SsaVariableId, EscapeState> = HashMap::new();
        // Track alias edges: if v_target = v_source, then alias_edges maps target -> source
        let mut alias_edges: Vec<(SsaVariableId, SsaVariableId)> = Vec::new();
        // Track phi edges: phi_target -> [incoming vars]
        let mut phi_edges: Vec<(SsaVariableId, Vec<SsaVariableId>)> = Vec::new();

        // Initialize all variables to NoEscape
        for var in &func.variables {
            states.insert(var.id, EscapeState::NoEscape);
        }

        // ─── Phase A: Initial Classification ───

        for block in &func.blocks {
            // Process Phi nodes
            for phi in &block.phi_nodes {
                let incoming_vars: Vec<SsaVariableId> =
                    phi.incoming.iter().map(|(_, v)| *v).collect();
                phi_edges.push((phi.target, incoming_vars));
            }

            // Process instructions
            for inst in &block.instructions {
                match inst {
                    SsaInstruction::Assign(target, operand) => {
                        // Assignment creates an alias: target = source
                        if let SsaOperand::Variable(source) = operand {
                            alias_edges.push((*target, *source));
                        }
                        // If assigned from a constant, the target stays NoEscape (default)
                    }

                    SsaInstruction::BinaryOp { target, .. } => {
                        // Arithmetic produces a new scalar value — always NoEscape
                        // (already initialized to NoEscape)
                        let _ = target;
                    }

                    SsaInstruction::UnaryOp { target, .. } => {
                        // Same as binary: new scalar value
                        let _ = target;
                    }

                    SsaInstruction::Call {
                        target: _,
                        callee,
                        args,
                    } => {
                        // ARC retain/release intrinsic calls do not cause objects to escape
                        let is_arc_intrinsic = callee == "arc_retain"
                            || callee == "retain"
                            || callee == "arc_release"
                            || callee == "release";
                        if !is_arc_intrinsic {
                            // All arguments to non-ARC calls escape conservatively
                            for arg in args {
                                if let SsaOperand::Variable(v) = arg {
                                    let current =
                                        states.get(v).copied().unwrap_or(EscapeState::Unknown);
                                    states.insert(*v, current.join(EscapeState::Argument));
                                }
                            }
                        }
                    }
                    SsaInstruction::Tuple { target, elements } => {
                        let _ = target;
                        for arg in elements {
                            if let SsaOperand::Variable(v) = arg {
                                let current =
                                    states.get(v).copied().unwrap_or(EscapeState::Unknown);
                                states.insert(*v, current.join(EscapeState::Global));
                                // Conservative
                            }
                        }
                    }
                    SsaInstruction::Struct { target, fields } => {
                        let _ = target;
                        for op in fields.values() {
                            if let SsaOperand::Variable(v) = op {
                                let current =
                                    states.get(v).copied().unwrap_or(EscapeState::Unknown);
                                states.insert(*v, current.join(EscapeState::Global));
                            }
                        }
                    }
                    SsaInstruction::Enum {
                        target, payload, ..
                    } => {
                        let _ = target;
                        if let Some(p) = payload {
                            match p {
                                crate::ssa::SsaVariantPayload::Tuple(args) => {
                                    for arg in args {
                                        if let SsaOperand::Variable(v) = arg {
                                            let current = states
                                                .get(v)
                                                .copied()
                                                .unwrap_or(EscapeState::Unknown);
                                            states.insert(*v, current.join(EscapeState::Global));
                                        }
                                    }
                                }
                                crate::ssa::SsaVariantPayload::Struct(fields) => {
                                    for op in fields.values() {
                                        if let SsaOperand::Variable(v) = op {
                                            let current = states
                                                .get(v)
                                                .copied()
                                                .unwrap_or(EscapeState::Unknown);
                                            states.insert(*v, current.join(EscapeState::Global));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    SsaInstruction::FieldAccess { target, object, .. } => {
                        if let SsaOperand::Variable(v) = object {
                            alias_edges.push((*target, *v));
                        }
                    }
                    SsaInstruction::Discriminant { target, .. } => {
                        let _ = target; // Just produces an int
                    }
                    SsaInstruction::DiscriminantTest { target, .. } => {
                        let _ = target; // Just produces a bool
                    }
                    SsaInstruction::VariantPayload { target, object, .. } => {
                        if let SsaOperand::Variable(v) = object {
                            alias_edges.push((*target, *v));
                        }
                    }
                    SsaInstruction::TupleExtract { target, object, .. } => {
                        if let SsaOperand::Variable(v) = object {
                            alias_edges.push((*target, *v));
                        }
                    }
                    SsaInstruction::Await { target, future } => {
                        if let SsaOperand::Variable(v) = future {
                            alias_edges.push((*target, *v));
                        }
                    }
                    SsaInstruction::Suspend { state: _ } => {
                        // state is yielded but not aliased to a local return
                    }
                    SsaInstruction::Resume { state: _ } => {
                        // state is consumed
                    }
                    SsaInstruction::FieldAssign {
                        object: _,
                        path: _,
                        value,
                    } => {
                        // Values assigned to fields might escape if the object escapes
                        if let SsaOperand::Variable(v) = value {
                            let current = states.get(v).copied().unwrap_or(EscapeState::Unknown);
                            states.insert(*v, current.join(EscapeState::Global));
                            // Conservative for now
                        }
                    }
                    SsaInstruction::LoadGlobal { target, name: _ } => {
                        states.insert(*target, EscapeState::Global);
                    }
                    SsaInstruction::StoreGlobal(_, value) => {
                        if let SsaOperand::Variable(v) = value {
                            let current = states.get(v).copied().unwrap_or(EscapeState::Unknown);
                            states.insert(*v, current.join(EscapeState::Global));
                        }
                    }

                    SsaInstruction::Format { target, .. } => {
                        let _ = target;
                    }
                }
            }

            // Process terminator
            match &block.terminator {
                SsaTerminator::Return(Some(SsaOperand::Variable(v))) => {
                    let current = states.get(v).copied().unwrap_or(EscapeState::Unknown);
                    states.insert(*v, current.join(EscapeState::Return));
                }
                SsaTerminator::Return(Some(SsaOperand::Constant(_))) => {
                    // Returning a constant — nothing escapes
                }
                _ => {}
            }
        }

        // ─── Phase B: Fixed-Point Propagation ───
        //
        // Propagate escape states through alias edges and phi edges until
        // convergence. Because states can only increase (lattice monotonicity)
        // and the lattice has finite height (6 levels), this always terminates.

        let mut changed = true;
        while changed {
            changed = false;

            // Propagate through alias edges: if source escapes, target must too
            for (target, source) in &alias_edges {
                let source_state = states.get(source).copied().unwrap_or(EscapeState::Unknown);
                let target_state = states.get(target).copied().unwrap_or(EscapeState::Unknown);
                let joined = target_state.join(source_state);
                if joined != target_state {
                    states.insert(*target, joined);
                    changed = true;
                }
            }

            // Reverse alias propagation: if target escapes, source must too
            // (because they alias the same value)
            for (target, source) in &alias_edges {
                let target_state = states.get(target).copied().unwrap_or(EscapeState::Unknown);
                let source_state = states.get(source).copied().unwrap_or(EscapeState::Unknown);
                let joined = source_state.join(target_state);
                if joined != source_state {
                    states.insert(*source, joined);
                    changed = true;
                }
            }

            // Propagate through phi edges: target = join(all incoming)
            for (target, incoming) in &phi_edges {
                let mut joined = states.get(target).copied().unwrap_or(EscapeState::Unknown);
                for inc in incoming {
                    let inc_state = states.get(inc).copied().unwrap_or(EscapeState::Unknown);
                    joined = joined.join(inc_state);
                }
                if joined != states.get(target).copied().unwrap_or(EscapeState::Unknown) {
                    states.insert(*target, joined);
                    changed = true;
                }

                // Reverse: if the phi target escapes, all incoming values escape too
                let target_state = states.get(target).copied().unwrap_or(EscapeState::Unknown);
                for inc in incoming {
                    let inc_state = states.get(inc).copied().unwrap_or(EscapeState::Unknown);
                    let joined = inc_state.join(target_state);
                    if joined != inc_state {
                        states.insert(*inc, joined);
                        changed = true;
                    }
                }
            }
        }

        // ─── Compute Summary Statistics ───

        let mut stack_candidates = 0;
        let mut heap_candidates = 0;

        for (var_id, state) in &states {
            // Only count non-parameter variables for allocation decisions
            let var_idx = func.variables.iter().position(|v| v.id == *var_id);
            if let Some(idx) = var_idx {
                if idx >= func.param_count {
                    let ty = &func.variables[idx].ty;
                    // Scalars are always stack — only count reference/composite types
                    if Self::is_potentially_heap_allocated(ty) {
                        if state.is_non_escaping() {
                            stack_candidates += 1;
                        } else {
                            heap_candidates += 1;
                        }
                    }
                }
            }
        }

        EscapeAnalysisResult {
            variable_states: states,
            stack_candidates,
            heap_candidates,
        }
    }

    /// Returns true if the given type could potentially be heap-allocated.
    /// Scalar primitives are always stack-allocated regardless of escape state.
    fn is_potentially_heap_allocated(ty: &SemanticType) -> bool {
        match ty {
            SemanticType::Int
            | SemanticType::Long
            | SemanticType::Short
            | SemanticType::Byte
            | SemanticType::Float
            | SemanticType::Double
            | SemanticType::Bool
            | SemanticType::Char
            | SemanticType::Void
            | SemanticType::Reference { .. } => false,

            // String, Struct, Enum, Function types, and Unknown may require heap allocation
            SemanticType::String
            | SemanticType::Struct(_)
            | SemanticType::Enum(_)
            | SemanticType::Function { .. }
            | SemanticType::TypeParameter(_)
            | SemanticType::GenericInstance { .. }
            | SemanticType::AssociatedType { .. }
            | SemanticType::Unknown => true,
            SemanticType::Tuple(_) => true,
            SemanticType::AnonymousStruct(_) => true,
            SemanticType::Module(_) => false,
            SemanticType::Future(inner) => Self::is_potentially_heap_allocated(inner),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfg::CfgBuilder;
    use crate::dom::DominatorTree;
    use crate::dom_frontier::DominanceFrontier;
    use crate::hir_lowering::HirLowering;
    use crate::mir_lowering::MirLowering;
    use crate::opt::OptimizationPipeline;
    use crate::phi::PhiPlacement;
    use crate::renamer::VariableRenamer;
    use salivo_frontend::lexer::core::Lexer;
    use salivo_frontend::parser::Parser;
    use salivo_semantic::analyzer::SemanticAnalyzer;

    fn compile_to_ssa(source: &str) -> SsaProgram {
        let lexer = Lexer::new(source);
        let tokens = lexer.lex().unwrap();
        let mut parser = Parser::new(tokens);
        let program = parser.parse().unwrap();

        let analyzer = SemanticAnalyzer::new();
        let model = analyzer.analyze(&program).unwrap();

        let hir_lowering = HirLowering::new(&model);
        let hir = hir_lowering.lower(&program).unwrap();

        let mut mir_lowering = MirLowering::new();
        let mir = mir_lowering.lower(&hir).unwrap();

        let mut ssa_funcs = Vec::new();

        for func in mir.functions {
            let cfg = CfgBuilder::build(&func).unwrap();
            let dom = DominatorTree::build(&cfg).unwrap();
            let dom_frontier = DominanceFrontier::build(&cfg, &dom).unwrap();
            let placement = PhiPlacement::build(&cfg, &dom_frontier, &func).unwrap();

            let ssa_func = VariableRenamer::rename(&cfg, &dom, &placement, &func).unwrap();
            ssa_funcs.push(ssa_func);
        }

        SsaProgram {
            functions: ssa_funcs,
        }
    }

    #[test]
    fn test_local_scalars_no_escape() {
        let ssa = compile_to_ssa(
            r#"
            func main() -> int {
                int a = 5;
                int b = 10;
                int c = a + b;
                return c;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(EscapeAnalysis));
        let opt = pipeline.optimize(ssa).ssa;

        let func = &opt.functions[0];
        let result = func.escape_analysis.as_ref().unwrap();

        // The return variable should be marked Return
        // All other locals should be NoEscape or Return (for the one that's returned)
        let mut has_return = false;
        let mut all_classified = true;
        for state in result.variable_states.values() {
            if *state == EscapeState::Return {
                has_return = true;
            }
            if *state == EscapeState::Unknown {
                all_classified = false;
            }
        }

        assert!(
            has_return,
            "The returned variable should have Return escape state"
        );
        assert!(
            all_classified,
            "No variable should be Unknown in a simple function"
        );
    }

    #[test]
    fn test_call_argument_escapes() {
        let ssa = compile_to_ssa(
            r#"
            func callee(int x) -> int {
                return x;
            }

            func main() -> int {
                int a = 42;
                int b = callee(a);
                return b;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(EscapeAnalysis));
        let opt = pipeline.optimize(ssa).ssa;

        let main_func = opt.functions.iter().find(|f| f.name == "main").unwrap();
        let result = main_func.escape_analysis.as_ref().unwrap();

        // Variable 'a' is passed to callee() — should be at least Argument
        let mut found_argument = false;
        for state in result.variable_states.values() {
            if *state >= EscapeState::Argument {
                found_argument = true;
            }
        }

        assert!(
            found_argument,
            "A variable passed to a call should escape as Argument"
        );
    }

    #[test]
    fn test_phi_merge_propagation() {
        let ssa = compile_to_ssa(
            r#"
            func test(bool cond) -> int {
                int x = 0;
                if (cond) {
                    x = 10;
                } else {
                    x = 20;
                }
                return x;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(EscapeAnalysis));
        let opt = pipeline.optimize(ssa).ssa;

        let func = &opt.functions[0];
        let result = func.escape_analysis.as_ref().unwrap();

        // The phi-merged x is returned, so it should be Return.
        // Because of reverse propagation, the incoming values should also be Return.
        let mut return_count = 0;
        for state in result.variable_states.values() {
            if *state == EscapeState::Return {
                return_count += 1;
            }
        }

        assert!(
            return_count >= 1,
            "At least the returned phi-merged variable should be Return"
        );
    }

    #[test]
    fn test_analysis_completeness() {
        let ssa = compile_to_ssa(
            r#"
            func main() -> int {
                int a = 1;
                int b = 2;
                int c = a + b;
                return c;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(EscapeAnalysis));
        let opt = pipeline.optimize(ssa).ssa;

        let func = &opt.functions[0];
        let result = func.escape_analysis.as_ref().unwrap();

        // Every variable should have exactly one state
        for var in &func.variables {
            assert!(
                result.variable_states.contains_key(&var.id),
                "Variable {:?} should have an escape state",
                var.id
            );
        }
    }
}
