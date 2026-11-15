// SPDX-License-Identifier: FSL-1.1-ALv2
//! Scope-end destruction for locals that provably own a collection.
//!
//! The Rust pipeline frees heap values only through explicit `drop(...)` calls. This pass adds the
//! drops ownership would add, for the locals where ownership is certain without a full analysis:
//! a `Vec`/`HashMap`/`HashSet`/`Deque` of scalars, initialized by a fresh constructor, never
//! shadowed, and only used as the collection argument of a builtin that reads it, updates it in
//! place (`set`, `pop`), or hands it back to the same local (`v = push(v, x)`). Every other use (an
//! argument to another function, a return, a copy, a field) keeps the local undropped, as before.
//! Drops run at the end of the declaring block and before a `return`, `break` or `continue` that
//! leaves it; a returned expression is evaluated before them.

use crate::hir::{
    HirBlock, HirExpression, HirExpressionKind, HirFunction, HirStatement, HirVariable,
};
use salivo_semantic::types::SemanticType;
use std::collections::{HashMap, HashSet};

/// Builtins whose first argument is only read or updated in place
const READS: &[&str] = &[
    "veclen",
    "len",
    "get",
    "capacity",
    "isEmpty",
    "empty",
    "maplen",
    "lookup",
    "lookupOr",
    "has",
    "containsKey",
    "mapGet",
    "deqlen",
    "deqget",
    "setlen",
    "member",
    "contains",
    "set",
    "pop",
    "take",
    "popFront",
    "popBack",
    "popfront",
    "front",
    "back",
];
/// Builtins that hand their first argument (the collection) back
const UPDATES: &[&str] = &[
    "push",
    "insert",
    "remove",
    "swapRemove",
    "swap_remove",
    "truncate",
    "clear",
    "resize",
    "put",
    "mapPut",
    "delete",
    "pushBack",
    "pushFront",
    "pushback",
    "push_back",
    "push_front",
    "add",
];
/// Constructors returning a new collection
const FRESH: &[&str] = &[
    "vecNew",
    "vecnew",
    "vecCap",
    "veccap",
    "vecWithCapacity",
    "mapNew",
    "mapnew",
    "mapWithCapacity",
    "setNew",
    "dequeNew",
    "deqNew",
    "deqnew",
    "dequeWithCapacity",
];

fn base_matches(callee: &str, names: &[&str]) -> bool {
    let base = callee.rsplit('.').next().unwrap_or(callee);
    names.iter().any(|n| {
        base == *n
            || (base.len() > n.len() && base.starts_with(n) && base.as_bytes()[n.len()] == b'_')
    })
}

fn is_scalar(t: &SemanticType) -> bool {
    matches!(
        t,
        SemanticType::Int
            | SemanticType::Long
            | SemanticType::Short
            | SemanticType::Float
            | SemanticType::Double
            | SemanticType::Bool
            | SemanticType::Char
            | SemanticType::Byte
    )
}

/// A collection of scalars: dropping it frees only its own storage
fn is_scalar_collection(t: &SemanticType) -> bool {
    if let SemanticType::GenericInstance {
        base_name,
        type_args,
    } = t
    {
        let base = base_name.rsplit('.').next().unwrap_or(base_name);
        matches!(base, "Vec" | "HashMap" | "HashSet" | "Deque")
            && !type_args.is_empty()
            && type_args.iter().all(is_scalar)
    } else {
        false
    }
}

fn var_ref_name(e: &HirExpression) -> Option<&str> {
    if let HirExpressionKind::VariableRef(n) = &e.kind {
        Some(n.as_str())
    } else {
        None
    }
}

/// Records every use of a candidate that is not one of the allowed forms
struct UseScan<'a> {
    candidates: &'a HashSet<String>,
    bad: HashSet<String>,
}

impl<'a> UseScan<'a> {
    fn block(&mut self, b: &HirBlock) {
        for s in &b.statements {
            self.statement(s);
        }
    }

    fn statement(&mut self, s: &HirStatement) {
        match s {
            HirStatement::VariableDeclaration { initializer, .. } => {
                if let Some(e) = initializer {
                    self.expr(e);
                }
            }
            HirStatement::GlobalDeclaration { initializer, .. } => {
                if let Some(e) = initializer {
                    self.expr(e);
                }
            }
            HirStatement::Expression(e) => self.expr(e),
            HirStatement::Return(e, _) => {
                if let Some(e) = e {
                    self.expr(e);
                }
            }
            HirStatement::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.expr(condition);
                self.block(then_branch);
                if let Some(b) = else_branch {
                    self.block(b);
                }
            }
            HirStatement::While {
                condition,
                body,
                step,
                ..
            } => {
                self.expr(condition);
                self.block(body);
                if let Some(e) = step {
                    self.expr(e);
                }
            }
            HirStatement::Block(b) => self.block(b),
            HirStatement::Break(_) | HirStatement::Continue(_) => {}
        }
    }

    /// Visits the arguments of a call, letting the first one be a candidate when allowed
    fn call_args(&mut self, args: &[HirExpression], first_ok: bool) {
        for (i, a) in args.iter().enumerate() {
            if i == 0 && first_ok && var_ref_name(a).map_or(false, |n| self.candidates.contains(n))
            {
                continue;
            }
            self.expr(a);
        }
    }

    fn expr(&mut self, e: &HirExpression) {
        match &e.kind {
            HirExpressionKind::VariableRef(n) => {
                if self.candidates.contains(n) {
                    self.bad.insert(n.clone());
                }
            }
            HirExpressionKind::Call { callee, args } => {
                self.call_args(args, base_matches(callee, READS));
            }
            HirExpressionKind::Assignment { target, value } => {
                // `x = update(x, ...)` keeps x's storage in x
                if let HirExpressionKind::Call { callee, args } = &value.kind {
                    let self_update = base_matches(callee, UPDATES)
                        && args.first().and_then(var_ref_name) == Some(target.as_str());
                    if self_update {
                        self.call_args(args, true);
                        return;
                    }
                }
                if self.candidates.contains(target) {
                    self.bad.insert(target.clone());
                }
                self.expr(value);
            }
            HirExpressionKind::BinaryOp { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            HirExpressionKind::UnaryOp { right, .. } => self.expr(right),
            HirExpressionKind::MemberAssignment { object, value, .. } => {
                self.expr(object);
                self.expr(value);
            }
            HirExpressionKind::StoreGlobal { value, .. } => self.expr(value),
            HirExpressionKind::MemberAccess { object, .. } => self.expr(object),
            HirExpressionKind::StructConstruction { fields, .. } => {
                for v in fields.values() {
                    self.expr(v);
                }
            }
            HirExpressionKind::EnumConstruction { payload, .. } => match payload {
                Some(crate::hir::HirVariantPayload::Tuple(items)) => {
                    for v in items {
                        self.expr(v);
                    }
                }
                Some(crate::hir::HirVariantPayload::Struct(fields)) => {
                    for v in fields.values() {
                        self.expr(v);
                    }
                }
                None => {}
            },
            HirExpressionKind::Match { target, arms } => {
                self.expr(target);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        self.expr(g);
                    }
                    self.expr(&arm.expression);
                }
            }
            HirExpressionKind::Await { target } => self.expr(target),
            HirExpressionKind::Block(b) => self.block(b),
            HirExpressionKind::Format { segments } => {
                for seg in segments {
                    match seg {
                        crate::hir::HirFormatSegment::Display { expr, .. }
                        | crate::hir::HirFormatSegment::Debug { expr, .. } => self.expr(expr),
                        crate::hir::HirFormatSegment::Literal(_) => {}
                    }
                }
            }
            HirExpressionKind::Literal(_) | HirExpressionKind::LoadGlobal(_) => {}
        }
    }
}

/// Collects candidate declarations (a fresh scalar collection, declared once)
fn collect_decls(b: &HirBlock, decls: &mut HashMap<String, (SemanticType, usize)>) {
    for s in &b.statements {
        match s {
            HirStatement::VariableDeclaration {
                variable,
                initializer,
                ..
            } => {
                let fresh = matches!(initializer.as_ref().map(|e| &e.kind), Some(HirExpressionKind::Call { callee, .. }) if base_matches(callee, FRESH));
                let entry = decls
                    .entry(variable.name.clone())
                    .or_insert((variable.ty.clone(), 0));
                entry.1 += if fresh && is_scalar_collection(&variable.ty) {
                    1
                } else {
                    100
                };
            }
            HirStatement::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_decls(then_branch, decls);
                if let Some(e) = else_branch {
                    collect_decls(e, decls);
                }
            }
            HirStatement::While { body, .. } => collect_decls(body, decls),
            HirStatement::Block(b) => collect_decls(b, decls),
            _ => {}
        }
    }
}

fn drop_stmt(name: &str, ty: &SemanticType, span: salivo_common::span::Span) -> HirStatement {
    HirStatement::Expression(HirExpression {
        kind: HirExpressionKind::Call {
            callee: "drop".to_string(),
            args: vec![HirExpression {
                kind: HirExpressionKind::VariableRef(name.to_string()),
                ty: ty.clone(),
                span,
            }],
        },
        ty: SemanticType::Void,
        span,
    })
}

struct Inserter<'a> {
    owned: &'a HashMap<String, SemanticType>,
    /// Owned locals declared so far, per open block; `true` marks a loop body boundary
    scopes: Vec<(Vec<String>, bool)>,
    return_type: SemanticType,
    counter: usize,
}

impl<'a> Inserter<'a> {
    fn drops_for(&self, upto_loop: bool, span: salivo_common::span::Span) -> Vec<HirStatement> {
        let mut out = Vec::new();
        for (names, is_loop) in self.scopes.iter().rev() {
            for n in names.iter().rev() {
                out.push(drop_stmt(n, &self.owned[n], span));
            }
            if upto_loop && *is_loop {
                break;
            }
        }
        out
    }

    fn block(&mut self, b: &mut HirBlock, is_loop: bool) {
        self.scopes.push((Vec::new(), is_loop));
        let old = std::mem::take(&mut b.statements);
        let mut out = Vec::with_capacity(old.len());
        let mut terminated = false;
        for mut s in old {
            if terminated {
                // unreachable after a return/break/continue: kept as is
                out.push(s);
                continue;
            }
            match &mut s {
                HirStatement::VariableDeclaration { variable, .. } => {
                    if self.owned.contains_key(&variable.name) {
                        self.scopes
                            .last_mut()
                            .unwrap()
                            .0
                            .push(variable.name.clone());
                    }
                    out.push(s);
                }
                HirStatement::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    self.block(then_branch, false);
                    if let Some(e) = else_branch {
                        self.block(e, false);
                    }
                    out.push(s);
                }
                HirStatement::While { body, .. } => {
                    self.block(body, true);
                    out.push(s);
                }
                HirStatement::Block(inner) => {
                    self.block(inner, false);
                    out.push(s);
                }
                HirStatement::Return(value, span) => {
                    let span = *span;
                    let drops = self.drops_for(false, span);
                    if drops.is_empty() {
                        out.push(s);
                    } else if let Some(v) = value.take() {
                        // Evaluate the returned value before the drops
                        self.counter += 1;
                        let tmp = format!("__salivo_ret_{}", self.counter);
                        out.push(HirStatement::VariableDeclaration {
                            variable: HirVariable {
                                name: tmp.clone(),
                                ty: self.return_type.clone(),
                                is_const: true,
                            },
                            initializer: Some(v),
                            span,
                        });
                        out.extend(drops);
                        out.push(HirStatement::Return(
                            Some(HirExpression {
                                kind: HirExpressionKind::VariableRef(tmp),
                                ty: self.return_type.clone(),
                                span,
                            }),
                            span,
                        ));
                    } else {
                        out.extend(drops);
                        out.push(s);
                    }
                    terminated = true;
                }
                HirStatement::Break(span) | HirStatement::Continue(span) => {
                    let span = *span;
                    out.extend(self.drops_for(true, span));
                    out.push(s);
                    terminated = true;
                }
                _ => out.push(s),
            }
        }
        let (names, _) = self.scopes.pop().unwrap();
        if !terminated {
            for n in names.iter().rev() {
                out.push(drop_stmt(n, &self.owned[n], b.span));
            }
        }
        b.statements = out;
    }
}

/// Adds scope-end drops to a function (see the module documentation)
pub fn insert_scope_drops(f: &mut HirFunction) {
    let mut decls = HashMap::new();
    collect_decls(&f.body, &mut decls);
    let params: HashSet<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    let candidates: HashSet<String> = decls
        .iter()
        .filter(|(n, (_, count))| *count == 1 && !params.contains(n.as_str()))
        .map(|(n, _)| n.clone())
        .collect();
    if candidates.is_empty() {
        return;
    }
    let mut scan = UseScan {
        candidates: &candidates,
        bad: HashSet::new(),
    };
    scan.block(&f.body);
    let owned: HashMap<String, SemanticType> = candidates
        .iter()
        .filter(|n| !scan.bad.contains(*n))
        .map(|n| (n.clone(), decls[n].0.clone()))
        .collect();
    if owned.is_empty() {
        return;
    }
    let mut ins = Inserter {
        owned: &owned,
        scopes: Vec::new(),
        return_type: f.return_type.clone(),
        counter: 0,
    };
    ins.block(&mut f.body, false);
}
