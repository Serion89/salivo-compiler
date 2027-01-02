// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::pattern_analysis::{DeconstructedPattern, Matrix, PatternAnalyzer};
use crate::symbol_table::{Symbol, SymbolTable};
use crate::types::{
    mangle_generic_name, mangle_trait_method, Constraint, GenericParameterConstraint, SemanticType,
    TraitFormatterTarget,
};
use salivo_common::error::{SemanticError, SemanticErrorKind};
use salivo_common::span::Span;
use salivo_frontend::ast::*;
use std::collections::{HashMap, HashSet};

const MAX_INSTANTIATION_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub struct Instantiation {
    /// The mangled symbol name (e.g., `identity_int`, `Vec_int_string`).
    pub mangled_name: String,
    /// The original template name (e.g., `identity`, `Vec`).
    pub original_name: String,
    /// The type environment mapping type parameter names to concrete types.
    pub type_env: HashMap<String, SemanticType>,
    /// What kind of declaration was instantiated.
    pub kind: InstantiationKind,
}

/// Distinguishes function vs struct vs enum instantiations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstantiationKind {
    Function,
    Struct,
    Enum,
}

// ── Semantic Model ─────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct SemanticModel {
    pub expr_types: HashMap<(Span, String), SemanticType>,
    pub type_annotations: HashMap<Span, SemanticType>,
    pub resolved_symbols: HashMap<(Span, String), Symbol>,
    pub instantiations: Vec<Instantiation>,
    pub mangled_names: HashMap<Span, String>,
    pub formatters: HashMap<Span, TraitFormatterTarget>,
    pub types: HashMap<String, Symbol>,
    pub modules: HashSet<String>,
    pub global_variables: HashMap<String, SemanticType>,
}

impl Default for SemanticModel {
    fn default() -> Self {
        Self::new()
    }
}

impl SemanticModel {
    pub fn new() -> Self {
        Self {
            expr_types: HashMap::new(),
            type_annotations: HashMap::new(),
            resolved_symbols: HashMap::new(),
            instantiations: Vec::new(),
            mangled_names: HashMap::new(),
            formatters: HashMap::new(),
            types: HashMap::new(),
            modules: HashSet::new(),
            global_variables: HashMap::new(),
        }
    }
}

// ── Instantiation Cache ────────────────────────────────────────────────────

/// Cache key for a generic instantiation: (original_name, concrete_type_args).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct GenericSignature {
    name: String,
    type_args: Vec<SemanticType>,
}

/// The instantiation cache ensures each unique generic specialization is
/// created exactly once. Lookups are O(1) via `HashMap`.
struct InstantiationCache {
    /// Maps (template_name, type_args) → mangled_name.
    cache: HashMap<GenericSignature, String>,
}

impl InstantiationCache {
    fn new() -> Self {
        Self {
            cache: HashMap::new(),
        }
    }

    /// Returns `Some(mangled_name)` if this signature has already been instantiated.
    fn get(&self, name: &str, type_args: &[SemanticType]) -> Option<&String> {
        let key = GenericSignature {
            name: name.to_string(),
            type_args: type_args.to_vec(),
        };
        self.cache.get(&key)
    }

    /// Records a new instantiation. Returns `false` if it was already present.
    fn insert(&mut self, name: &str, type_args: &[SemanticType], mangled_name: String) -> bool {
        let key = GenericSignature {
            name: name.to_string(),
            type_args: type_args.to_vec(),
        };
        if let std::collections::hash_map::Entry::Vacant(e) = self.cache.entry(key) {
            e.insert(mangled_name);
            true
        } else {
            false
        }
    }

    /// Returns the number of cached specializations.
    #[allow(dead_code)]
    fn len(&self) -> usize {
        self.cache.len()
    }
}

// ── Semantic Analyzer ──────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BorrowOrigin {
    Static,
    Parameter(String),
    Local(String),
    Temporary(String),
}

pub struct SemanticAnalyzer<'a> {
    symbol_table: SymbolTable,
    errors: Vec<SemanticError>,
    current_return_type: Option<SemanticType>,
    is_async_context: bool,
    model: SemanticModel,
    current_context: String,
    type_env: HashMap<String, SemanticType>,
    type_aliases: HashMap<String, &'a TypeAliasDeclaration<'a>>,
    function_templates: HashMap<String, &'a Function<'a>>,
    struct_templates: HashMap<String, &'a StructDeclaration<'a>>,
    enum_templates: HashMap<String, &'a EnumDeclaration<'a>>,
    trait_templates: HashMap<String, &'a TraitDeclaration<'a>>,
    impl_registry: Vec<&'a ImplDeclaration<'a>>,
    /// Queue of pending instantiations: (original_name, type_args, mangled_name).
    instantiation_queue: Vec<(String, Vec<SemanticType>, String)>,
    /// Cache that prevents duplicate instantiations.
    instantiation_cache: InstantiationCache,
    /// Cache for constraint checking.
    constraint_cache: HashMap<(SemanticType, String), bool>,
    /// Cycle detection for associated type resolution
    resolving_associated_types: std::collections::HashSet<(String, String)>,
    /// Cache for trait method resolution.
    method_cache: HashMap<(SemanticType, String), SemanticType>,
    current_module_name: String,
    current_module_imports: HashMap<String, String>,
    global_variables: HashMap<String, SemanticType>,
    current_function_params: HashSet<String>,
    borrow_origins: HashMap<String, BorrowOrigin>,
}

impl<'a> Default for SemanticAnalyzer<'a> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> SemanticAnalyzer<'a> {
    pub fn new() -> Self {
        let mut analyzer = Self {
            symbol_table: SymbolTable::new(),
            errors: Vec::new(),
            current_return_type: None,
            is_async_context: false,
            model: SemanticModel::new(),
            current_context: String::new(),
            type_env: HashMap::new(),
            type_aliases: HashMap::new(),
            function_templates: HashMap::new(),
            struct_templates: HashMap::new(),
            enum_templates: HashMap::new(),
            trait_templates: HashMap::new(),
            impl_registry: Vec::new(),
            instantiation_queue: Vec::new(),
            instantiation_cache: InstantiationCache::new(),
            constraint_cache: HashMap::new(),
            resolving_associated_types: std::collections::HashSet::new(),
            method_cache: HashMap::new(),
            current_module_name: "main".to_string(),
            current_module_imports: HashMap::new(),
            global_variables: HashMap::new(),
            current_function_params: HashSet::new(),
            borrow_origins: HashMap::new(),
        };
        analyzer.inject_builtins();
        analyzer
    }

    fn inject_builtins(&mut self) {
        // Stage 36.1 async runtime intrinsics come from the canonical ABI definition.
        for f in salivo_common::aio_abi::functions() {
            let ty = |t: &str| {
                if t == "string" {
                    SemanticType::String
                } else {
                    SemanticType::Int
                }
            };
            self.symbol_table.declare(
                f.intrinsic.to_string(),
                Symbol::Function {
                    name: f.intrinsic.to_string(),
                    type_parameters: Vec::new(),
                    params: f.params.iter().map(|p| ty(p)).collect(),
                    return_type: ty(f.ret),
                    is_pub: true,
                },
            );
        }
        // out and outln standard built-in functions
        self.symbol_table.declare(
            "out".to_string(),
            Symbol::Function {
                name: "out".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String], // Using simplified params for now
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "outln".to_string(),
            Symbol::Function {
                name: "outln".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "debug".to_string(),
            Symbol::Function {
                name: "debug".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsubstr".to_string(),
            Symbol::Function {
                name: "rtsubstr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtupper".to_string(),
            Symbol::Function {
                name: "rtupper".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtlower".to_string(),
            Symbol::Function {
                name: "rtlower".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttrim".to_string(),
            Symbol::Function {
                name: "rttrim".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtstrlen".to_string(),
            Symbol::Function {
                name: "rtstrlen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtptrtostr".to_string(),
            Symbol::Function {
                name: "rtptrtostr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        // std/runtime/oserror*.sal: why a system call failed
        for (name, params, return_type) in [
            ("salivo_oserror_clear", vec![], SemanticType::Void),
            ("salivo_oserror_code", vec![], SemanticType::Int),
            (
                "salivo_oserror_text",
                vec![SemanticType::Int],
                SemanticType::Int,
            ),
            (
                "salivo_oserror_kind",
                vec![SemanticType::Int],
                SemanticType::Int,
            ),
        ] {
            self.symbol_table.declare(
                name.to_string(),
                Symbol::Function {
                    name: name.to_string(),
                    type_parameters: Vec::new(),
                    params,
                    return_type,
                    is_pub: true,
                },
            );
        }
        self.symbol_table.declare(
            "rtstrtoptr".to_string(),
            Symbol::Function {
                name: "rtstrtoptr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsubstr".to_string(),
            Symbol::Function {
                name: "rtsubstr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcharat".to_string(),
            Symbol::Function {
                name: "rtcharat".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtintstr".to_string(),
            Symbol::Function {
                name: "rtintstr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "intstr".to_string(),
            Symbol::Function {
                name: "rtintstr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtstrint".to_string(),
            Symbol::Function {
                name: "rtstrint".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "strint".to_string(),
            Symbol::Function {
                name: "rtstrint".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtstrfloat".to_string(),
            Symbol::Function {
                name: "rtstrfloat".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Float,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "strfloat".to_string(),
            Symbol::Function {
                name: "rtstrfloat".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Float,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfloatstr".to_string(),
            Symbol::Function {
                name: "rtfloatstr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Float],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "floatstr".to_string(),
            Symbol::Function {
                name: "rtfloatstr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Float],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtdebugstr".to_string(),
            Symbol::Function {
                name: "rtdebugstr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtdebugchar".to_string(),
            Symbol::Function {
                name: "rtdebugchar".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Char],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtreadline".to_string(),
            Symbol::Function {
                name: "rtreadline".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtgetenv".to_string(),
            Symbol::Function {
                name: "rtgetenv".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "inln".to_string(),
            Symbol::Function {
                name: "inln".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtreadint".to_string(),
            Symbol::Function {
                name: "rtreadint".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "in_int".to_string(),
            Symbol::Function {
                name: "in_int".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtreadfloat".to_string(),
            Symbol::Function {
                name: "rtreadfloat".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Float,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "in_float".to_string(),
            Symbol::Function {
                name: "in_float".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Float,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfloattoint".to_string(),
            Symbol::Function {
                name: "rtfloattoint".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Float],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtinttofloat".to_string(),
            Symbol::Function {
                name: "rtinttofloat".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Float,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtstrlen".to_string(),
            Symbol::Function {
                name: "rtstrlen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        self.symbol_table.declare(
            "rtclocknanos".to_string(),
            Symbol::Function {
                name: "rtclocknanos".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsleepnanos".to_string(),
            Symbol::Function {
                name: "rtsleepnanos".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtprocesscwd".to_string(),
            Symbol::Function {
                name: "rtprocesscwd".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtexit".to_string(),
            Symbol::Function {
                name: "rtexit".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetlisten".to_string(),
            Symbol::Function {
                name: "rtnetlisten".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetresolve".to_string(),
            Symbol::Function {
                name: "rtnetresolve".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetconnect".to_string(),
            Symbol::Function {
                name: "rtnetconnect".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetaccept".to_string(),
            Symbol::Function {
                name: "rtnetaccept".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetsend".to_string(),
            Symbol::Function {
                name: "rtnetsend".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetrecv".to_string(),
            Symbol::Function {
                name: "rtnetrecv".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetclose".to_string(),
            Symbol::Function {
                name: "rtnetclose".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetreverselookup".to_string(),
            Symbol::Function {
                name: "rtnetreverselookup".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetsendbuf".to_string(),
            Symbol::Function {
                name: "rtnetsendbuf".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetrecvbuf".to_string(),
            Symbol::Function {
                name: "rtnetrecvbuf".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        // salivo.std.compress (salivo_compress.inc)
        self.symbol_table.declare(
            "rtdeflate".to_string(),
            Symbol::Function {
                name: "rtdeflate".to_string(),
                type_parameters: Vec::new(),
                params: vec![
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                ],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtdeflatebound".to_string(),
            Symbol::Function {
                name: "rtdeflatebound".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtinflate".to_string(),
            Symbol::Function {
                name: "rtinflate".to_string(),
                type_parameters: Vec::new(),
                params: vec![
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                ],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcrc32".to_string(),
            Symbol::Function {
                name: "rtcrc32".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtadler32".to_string(),
            Symbol::Function {
                name: "rtadler32".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtbufstr".to_string(),
            Symbol::Function {
                name: "rtbufstr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        // salivo.std.fs / salivo.std.process extensions (salivo_fsx.inc)
        self.symbol_table.declare(
            "rtenvlist".to_string(),
            Symbol::Function {
                name: "rtenvlist".to_string(),
                type_parameters: Vec::new(),
                params: vec![],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtenvset".to_string(),
            Symbol::Function {
                name: "rtenvset".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtenvunset".to_string(),
            Symbol::Function {
                name: "rtenvunset".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttempdir".to_string(),
            Symbol::Function {
                name: "rttempdir".to_string(),
                type_parameters: Vec::new(),
                params: vec![],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttempfile".to_string(),
            Symbol::Function {
                name: "rttempfile".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfsrename".to_string(),
            Symbol::Function {
                name: "rtfsrename".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfschmod".to_string(),
            Symbol::Function {
                name: "rtfschmod".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfssymlink".to_string(),
            Symbol::Function {
                name: "rtfssymlink".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfsreadlink".to_string(),
            Symbol::Function {
                name: "rtfsreadlink".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfsissymlink".to_string(),
            Symbol::Function {
                name: "rtfsissymlink".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtwatchopen".to_string(),
            Symbol::Function {
                name: "rtwatchopen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtwatchnext".to_string(),
            Symbol::Function {
                name: "rtwatchnext".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtwatchclose".to_string(),
            Symbol::Function {
                name: "rtwatchclose".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmmapopen".to_string(),
            Symbol::Function {
                name: "rtmmapopen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmmapaddr".to_string(),
            Symbol::Function {
                name: "rtmmapaddr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmmaplen".to_string(),
            Symbol::Function {
                name: "rtmmaplen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmmapclose".to_string(),
            Symbol::Function {
                name: "rtmmapclose".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetlastrecv".to_string(),
            Symbol::Function {
                name: "rtnetlastrecv".to_string(),
                type_parameters: Vec::new(),
                params: vec![],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttempmkdir".to_string(),
            Symbol::Function {
                name: "rttempmkdir".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildopen".to_string(),
            Symbol::Function {
                name: "rtchildopen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildwrite".to_string(),
            Symbol::Function {
                name: "rtchildwrite".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildcloseinput".to_string(),
            Symbol::Function {
                name: "rtchildcloseinput".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildread".to_string(),
            Symbol::Function {
                name: "rtchildread".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildeof".to_string(),
            Symbol::Function {
                name: "rtchildeof".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildwait".to_string(),
            Symbol::Function {
                name: "rtchildwait".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildkill".to_string(),
            Symbol::Function {
                name: "rtchildkill".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildfree".to_string(),
            Symbol::Function {
                name: "rtchildfree".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        // RS256 (salivo_rsa.inc)
        self.symbol_table.declare(
            "rtrsakeypem".to_string(),
            Symbol::Function {
                name: "rtrsakeypem".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrsakeyjwk".to_string(),
            Symbol::Function {
                name: "rtrsakeyjwk".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrs256verify".to_string(),
            Symbol::Function {
                name: "rtrs256verify".to_string(),
                type_parameters: Vec::new(),
                params: vec![
                    SemanticType::String,
                    SemanticType::String,
                    SemanticType::String,
                ],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrs256sign".to_string(),
            Symbol::Function {
                name: "rtrs256sign".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        // Indirect calls of function values (std iter: map, filter, reduce, sortBy)
        self.symbol_table.declare(
            "rtcallfn1".to_string(),
            Symbol::Function {
                name: "rtcallfn1".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcallfn2".to_string(),
            Symbol::Function {
                name: "rtcallfn2".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        // salivo.std.hash: FNV-1a of a raw byte range (salivo_hash_bytes in salivo_task_runtime.c)
        self.symbol_table.declare(
            "rthashbytes".to_string(),
            Symbol::Function {
                name: "rthashbytes".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetgetpeerip".to_string(),
            Symbol::Function {
                name: "rtnetgetpeerip".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetgetpeerport".to_string(),
            Symbol::Function {
                name: "rtnetgetpeerport".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqliteopen".to_string(),
            Symbol::Function {
                name: "rtsqliteopen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqliteclose".to_string(),
            Symbol::Function {
                name: "rtsqliteclose".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqliteexecute".to_string(),
            Symbol::Function {
                name: "rtsqliteexecute".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqlitequeryjson".to_string(),
            Symbol::Function {
                name: "rtsqlitequeryjson".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqliteprepare".to_string(),
            Symbol::Function {
                name: "rtsqliteprepare".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqlitestep".to_string(),
            Symbol::Function {
                name: "rtsqlitestep".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqlitecolumncount".to_string(),
            Symbol::Function {
                name: "rtsqlitecolumncount".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqlitecolumnname".to_string(),
            Symbol::Function {
                name: "rtsqlitecolumnname".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqlitecolumntext".to_string(),
            Symbol::Function {
                name: "rtsqlitecolumntext".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqlitecolumnint".to_string(),
            Symbol::Function {
                name: "rtsqlitecolumnint".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqliterowsaffected".to_string(),
            Symbol::Function {
                name: "rtsqliterowsaffected".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqlitelastinsertid".to_string(),
            Symbol::Function {
                name: "rtsqlitelastinsertid".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqlitebegin".to_string(),
            Symbol::Function {
                name: "rtsqlitebegin".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqlitecommit".to_string(),
            Symbol::Function {
                name: "rtsqlitecommit".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqliterollback".to_string(),
            Symbol::Function {
                name: "rtsqliterollback".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        self.symbol_table.declare(
            "rtcfileopen".to_string(),
            Symbol::Function {
                name: "rtcfileopen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileclose".to_string(),
            Symbol::Function {
                name: "rtcfileclose".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileread".to_string(),
            Symbol::Function {
                name: "rtcfileread".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilewrite".to_string(),
            Symbol::Function {
                name: "rtcfilewrite".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilereadbyte".to_string(),
            Symbol::Function {
                name: "rtcfilereadbyte".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilewritebyte".to_string(),
            Symbol::Function {
                name: "rtcfilewritebyte".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileseek".to_string(),
            Symbol::Function {
                name: "rtcfileseek".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfiletell".to_string(),
            Symbol::Function {
                name: "rtcfiletell".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileeof".to_string(),
            Symbol::Function {
                name: "rtcfileeof".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilereadstring".to_string(),
            Symbol::Function {
                name: "rtcfilereadstring".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilewritebuf".to_string(),
            Symbol::Function {
                name: "rtcfilewritebuf".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilesync".to_string(),
            Symbol::Function {
                name: "rtcfilesync".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfiletruncate".to_string(),
            Symbol::Function {
                name: "rtcfiletruncate".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilemetadatasize".to_string(),
            Symbol::Function {
                name: "rtcfilemetadatasize".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilemetadatamtime".to_string(),
            Symbol::Function {
                name: "rtcfilemetadatamtime".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilemetadatactime".to_string(),
            Symbol::Function {
                name: "rtcfilemetadatactime".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilemetadatapermissions".to_string(),
            Symbol::Function {
                name: "rtcfilemetadatapermissions".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilemetadatatype".to_string(),
            Symbol::Function {
                name: "rtcfilemetadatatype".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilemetadataisdir".to_string(),
            Symbol::Function {
                name: "rtcfilemetadataisdir".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcdirlist".to_string(),
            Symbol::Function {
                name: "rtcdirlist".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcdirliststring".to_string(),
            Symbol::Function {
                name: "rtcdirliststring".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileisopen".to_string(),
            Symbol::Function {
                name: "rtcfileisopen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchannelisclosed".to_string(),
            Symbol::Function {
                name: "rtchannelisclosed".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Bool,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilecopy".to_string(),
            Symbol::Function {
                name: "rtcfilecopy".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileremove".to_string(),
            Symbol::Function {
                name: "rtcfileremove".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsplitirmodule".to_string(),
            Symbol::Function {
                name: "rtsplitirmodule".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrunparallel".to_string(),
            Symbol::Function {
                name: "rtrunparallel".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsystem".to_string(),
            Symbol::Function {
                name: "rtsystem".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtactiveallocations".to_string(),
            Symbol::Function {
                name: "rtactiveallocations".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintcreate".to_string(),
            Symbol::Function {
                name: "rtatomicintcreate".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintload".to_string(),
            Symbol::Function {
                name: "rtatomicintload".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintstore".to_string(),
            Symbol::Function {
                name: "rtatomicintstore".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintfetchadd".to_string(),
            Symbol::Function {
                name: "rtatomicintfetchadd".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintswap".to_string(),
            Symbol::Function {
                name: "rtatomicintswap".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintcompareexchange".to_string(),
            Symbol::Function {
                name: "rtatomicintcompareexchange".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintfetchsub".to_string(),
            Symbol::Function {
                name: "rtatomicintfetchsub".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicboolcreate".to_string(),
            Symbol::Function {
                name: "rtatomicboolcreate".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Bool],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicboolload".to_string(),
            Symbol::Function {
                name: "rtatomicboolload".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Bool,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicboolstore".to_string(),
            Symbol::Function {
                name: "rtatomicboolstore".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Bool],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicboolswap".to_string(),
            Symbol::Function {
                name: "rtatomicboolswap".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Bool],
                return_type: SemanticType::Bool,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmutexcreate".to_string(),
            Symbol::Function {
                name: "rtmutexcreate".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmutexlock".to_string(),
            Symbol::Function {
                name: "rtmutexlock".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmutextrylock".to_string(),
            Symbol::Function {
                name: "rtmutextrylock".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmutexunlock".to_string(),
            Symbol::Function {
                name: "rtmutexunlock".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmutexislocked".to_string(),
            Symbol::Function {
                name: "rtmutexislocked".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmutexowner".to_string(),
            Symbol::Function {
                name: "rtmutexowner".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockcreate".to_string(),
            Symbol::Function {
                name: "rtrwlockcreate".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockread".to_string(),
            Symbol::Function {
                name: "rtrwlockread".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlocktryread".to_string(),
            Symbol::Function {
                name: "rtrwlocktryread".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockwrite".to_string(),
            Symbol::Function {
                name: "rtrwlockwrite".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlocktrywrite".to_string(),
            Symbol::Function {
                name: "rtrwlocktrywrite".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockunlockread".to_string(),
            Symbol::Function {
                name: "rtrwlockunlockread".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockunlockwrite".to_string(),
            Symbol::Function {
                name: "rtrwlockunlockwrite".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockreadercount".to_string(),
            Symbol::Function {
                name: "rtrwlockreadercount".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockiswritelocked".to_string(),
            Symbol::Function {
                name: "rtrwlockiswritelocked".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcondvarcreate".to_string(),
            Symbol::Function {
                name: "rtcondvarcreate".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcondvarwait".to_string(),
            Symbol::Function {
                name: "rtcondvarwait".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcondvarnotifyone".to_string(),
            Symbol::Function {
                name: "rtcondvarnotifyone".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcondvarnotifyall".to_string(),
            Symbol::Function {
                name: "rtcondvarnotifyall".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcondvarwaitercount".to_string(),
            Symbol::Function {
                name: "rtcondvarwaitercount".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileflush".to_string(),
            Symbol::Function {
                name: "rtcfileflush".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcdirchangedirectory".to_string(),
            Symbol::Function {
                name: "rtcdirchangedirectory".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcdircreate".to_string(),
            Symbol::Function {
                name: "rtcdircreate".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcdirremove".to_string(),
            Symbol::Function {
                name: "rtcdirremove".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcdirexists".to_string(),
            Symbol::Function {
                name: "rtcdirexists".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileexists".to_string(),
            Symbol::Function {
                name: "rtcfileexists".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilesize".to_string(),
            Symbol::Function {
                name: "rtcfilesize".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        self.symbol_table.declare(
            "rttaskspawnval".to_string(),
            Symbol::Function {
                name: "rttaskspawnval".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskspawnfn".to_string(),
            Symbol::Function {
                name: "rttaskspawnfn".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskfail".to_string(),
            Symbol::Function {
                name: "rttaskfail".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskisfailed".to_string(),
            Symbol::Function {
                name: "rttaskisfailed".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskexecute".to_string(),
            Symbol::Function {
                name: "rttaskexecute".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskgetresult".to_string(),
            Symbol::Function {
                name: "rttaskgetresult".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttasksetresult".to_string(),
            Symbol::Function {
                name: "rttasksetresult".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskcancel".to_string(),
            Symbol::Function {
                name: "rttaskcancel".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskiscancelled".to_string(),
            Symbol::Function {
                name: "rttaskiscancelled".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskgetlastpollresult".to_string(),
            Symbol::Function {
                name: "rttaskgetlastpollresult".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        self.symbol_table.declare(
            "rtscopecreate".to_string(),
            Symbol::Function {
                name: "rtscopecreate".to_string(),
                type_parameters: Vec::new(),
                params: vec![],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtscopespawn".to_string(),
            Symbol::Function {
                name: "rtscopespawn".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtscopejoin".to_string(),
            Symbol::Function {
                name: "rtscopejoin".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtscopecancel".to_string(),
            Symbol::Function {
                name: "rtscopecancel".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtscopewait".to_string(),
            Symbol::Function {
                name: "rtscopewait".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtscopejoinall".to_string(),
            Symbol::Function {
                name: "rtscopejoinall".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtscopewaitany".to_string(),
            Symbol::Function {
                name: "rtscopewaitany".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtscopewaitall".to_string(),
            Symbol::Function {
                name: "rtscopewaitall".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        self.symbol_table.declare(
            "rttokencreate".to_string(),
            Symbol::Function {
                name: "rttokencreate".to_string(),
                type_parameters: Vec::new(),
                params: vec![],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttokencancel".to_string(),
            Symbol::Function {
                name: "rttokencancel".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttokeniscancelled".to_string(),
            Symbol::Function {
                name: "rttokeniscancelled".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        self.symbol_table.declare(
            "rtpanic".to_string(),
            Symbol::Function {
                name: "rtpanic".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqlitefinalize".to_string(),
            Symbol::Function {
                name: "rtsqlitefinalize".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        self.symbol_table.declare(
            "rttaskspawn".to_string(),
            Symbol::Function {
                name: "rttaskspawn".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskenqueueready".to_string(),
            Symbol::Function {
                name: "rttaskenqueueready".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskdequeueready".to_string(),
            Symbol::Function {
                name: "rttaskdequeueready".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskreadyqueueempty".to_string(),
            Symbol::Function {
                name: "rttaskreadyqueueempty".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskreadyqueuesize".to_string(),
            Symbol::Function {
                name: "rttaskreadyqueuesize".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskgetstate".to_string(),
            Symbol::Function {
                name: "rttaskgetstate".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttasksetstate".to_string(),
            Symbol::Function {
                name: "rttasksetstate".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttaskdestroy".to_string(),
            Symbol::Function {
                name: "rttaskdestroy".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        self.symbol_table.declare(
            "rtchannelcreate".to_string(),
            Symbol::Function {
                name: "rtchannelcreate".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchannelsend".to_string(),
            Symbol::Function {
                name: "rtchannelsend".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchannelsendi64".to_string(),
            Symbol::Function {
                name: "rtchannelsendi64".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "salivo_channel_try_recv_i64".to_string(),
            Symbol::Function {
                name: "salivo_channel_try_recv_i64".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchannelrecv".to_string(),
            Symbol::Function {
                name: "rtchannelrecv".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchannelrecvi64".to_string(),
            Symbol::Function {
                name: "rtchannelrecvi64".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchannelpeek".to_string(),
            Symbol::Function {
                name: "rtchannelpeek".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchannelsize".to_string(),
            Symbol::Function {
                name: "rtchannelsize".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchannelclose".to_string(),
            Symbol::Function {
                name: "rtchannelclose".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        // Memory Runtime Builtins
        self.symbol_table.declare(
            "rtalloc".to_string(),
            Symbol::Function {
                name: "rtalloc".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtalloczeroed".to_string(),
            Symbol::Function {
                name: "rtalloczeroed".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtdeallocate".to_string(),
            Symbol::Function {
                name: "rtdeallocate".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtisallocated".to_string(),
            Symbol::Function {
                name: "rtisallocated".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "is_allocated".to_string(),
            Symbol::Function {
                name: "is_allocated".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Bool,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "fmtTempFreeCount".to_string(),
            Symbol::Function {
                name: "fmtTempFreeCount".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "fmt_temp_free_count".to_string(),
            Symbol::Function {
                name: "fmt_temp_free_count".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "salivo_get_format_temp_free_count".to_string(),
            Symbol::Function {
                name: "salivo_get_format_temp_free_count".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtreallocate".to_string(),
            Symbol::Function {
                name: "rtreallocate".to_string(),
                type_parameters: Vec::new(),
                params: vec![
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                ],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsqrt".to_string(),
            Symbol::Function {
                name: "rtsqrt".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Float],
                return_type: SemanticType::Float,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemreadbyte".to_string(),
            Symbol::Function {
                name: "rtmemreadbyte".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemtrim".to_string(),
            Symbol::Function {
                name: "rtmemtrim".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemlean".to_string(),
            Symbol::Function {
                name: "rtmemlean".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemwritebyte".to_string(),
            Symbol::Function {
                name: "rtmemwritebyte".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemreadi64".to_string(),
            Symbol::Function {
                name: "rtmemreadi64".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemwritei64".to_string(),
            Symbol::Function {
                name: "rtmemwritei64".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemreadval".to_string(),
            Symbol::Function {
                name: "rtmemreadval".to_string(),
                type_parameters: vec![crate::types::GenericParameterConstraint {
                    name: "T".to_string(),
                    constraints: Vec::new(),
                }],
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::TypeParameter("T".to_string()),
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemcloneval".to_string(),
            Symbol::Function {
                name: "rtmemcloneval".to_string(),
                type_parameters: vec![crate::types::GenericParameterConstraint {
                    name: "T".to_string(),
                    constraints: Vec::new(),
                }],
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::TypeParameter("T".to_string()),
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemmoveval".to_string(),
            Symbol::Function {
                name: "rtmemmoveval".to_string(),
                type_parameters: vec![crate::types::GenericParameterConstraint {
                    name: "T".to_string(),
                    constraints: Vec::new(),
                }],
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::TypeParameter("T".to_string()),
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemwriteval".to_string(),
            Symbol::Function {
                name: "rtmemwriteval".to_string(),
                type_parameters: vec![crate::types::GenericParameterConstraint {
                    name: "T".to_string(),
                    constraints: Vec::new(),
                }],
                params: vec![
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::TypeParameter("T".to_string()),
                ],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemcopy".to_string(),
            Symbol::Function {
                name: "rtmemcopy".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemmove".to_string(),
            Symbol::Function {
                name: "rtmemmove".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtarcinit".to_string(),
            Symbol::Function {
                name: "rtarcinit".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtarcretain".to_string(),
            Symbol::Function {
                name: "rtarcretain".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtarcrelease".to_string(),
            Symbol::Function {
                name: "rtarcrelease".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtarccount".to_string(),
            Symbol::Function {
                name: "rtarccount".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmemfill".to_string(),
            Symbol::Function {
                name: "rtmemfill".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrandomint".to_string(),
            Symbol::Function {
                name: "rtrandomint".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileopen".to_string(),
            Symbol::Function {
                name: "rtcfileopen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileclose".to_string(),
            Symbol::Function {
                name: "rtcfileclose".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileread".to_string(),
            Symbol::Function {
                name: "rtcfileread".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilewrite".to_string(),
            Symbol::Function {
                name: "rtcfilewrite".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilereadbyte".to_string(),
            Symbol::Function {
                name: "rtcfilereadbyte".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilewritebyte".to_string(),
            Symbol::Function {
                name: "rtcfilewritebyte".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintcreate".to_string(),
            Symbol::Function {
                name: "rtatomicintcreate".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintload".to_string(),
            Symbol::Function {
                name: "rtatomicintload".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintstore".to_string(),
            Symbol::Function {
                name: "rtatomicintstore".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintfetchadd".to_string(),
            Symbol::Function {
                name: "rtatomicintfetchadd".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintswap".to_string(),
            Symbol::Function {
                name: "rtatomicintswap".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintcompareexchange".to_string(),
            Symbol::Function {
                name: "rtatomicintcompareexchange".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicintfetchsub".to_string(),
            Symbol::Function {
                name: "rtatomicintfetchsub".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicboolcreate".to_string(),
            Symbol::Function {
                name: "rtatomicboolcreate".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Bool],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicboolload".to_string(),
            Symbol::Function {
                name: "rtatomicboolload".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Bool,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicboolstore".to_string(),
            Symbol::Function {
                name: "rtatomicboolstore".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Bool],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicboolswap".to_string(),
            Symbol::Function {
                name: "rtatomicboolswap".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Bool],
                return_type: SemanticType::Bool,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchanneltryrecv".to_string(),
            Symbol::Function {
                name: "rtchanneltryrecv".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileflush".to_string(),
            Symbol::Function {
                name: "rtcfileflush".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcdirchangedirectory".to_string(),
            Symbol::Function {
                name: "rtcdirchangedirectory".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetgetpeeripv4".to_string(),
            Symbol::Function {
                name: "rtnetgetpeeripv4".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmutexdestroy".to_string(),
            Symbol::Function {
                name: "rtmutexdestroy".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtatomicdestroy".to_string(),
            Symbol::Function {
                name: "rtatomicdestroy".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcondvardestroy".to_string(),
            Symbol::Function {
                name: "rtcondvardestroy".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockdestroy".to_string(),
            Symbol::Function {
                name: "rtrwlockdestroy".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtarcdowngrade".to_string(),
            Symbol::Function {
                name: "rtarcdowngrade".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtarcupgrade".to_string(),
            Symbol::Function {
                name: "rtarcupgrade".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtarcweakrelease".to_string(),
            Symbol::Function {
                name: "rtarcweakrelease".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtarcweakcount".to_string(),
            Symbol::Function {
                name: "rtarcweakcount".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcpstr".to_string(),
            Symbol::Function {
                name: "rtcpstr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcryptohmacsha256str".to_string(),
            Symbol::Function {
                name: "rtcryptohmacsha256str".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcryptoctequal".to_string(),
            Symbol::Function {
                name: "rtcryptoctequal".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcryptosha256str".to_string(),
            Symbol::Function {
                name: "rtcryptosha256str".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcryptosha256buf".to_string(),
            Symbol::Function {
                name: "rtcryptosha256buf".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcryptosha256state".to_string(),
            Symbol::Function {
                name: "rtcryptosha256state".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcryptorandombytes".to_string(),
            Symbol::Function {
                name: "rtcryptorandombytes".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcryptoaes256encrypt".to_string(),
            Symbol::Function {
                name: "rtcryptoaes256encrypt".to_string(),
                type_parameters: Vec::new(),
                params: vec![
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                ],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcryptoaes256decrypt".to_string(),
            Symbol::Function {
                name: "rtcryptoaes256decrypt".to_string(),
                type_parameters: Vec::new(),
                params: vec![
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                ],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcondvarcreate".to_string(),
            Symbol::Function {
                name: "rtcondvarcreate".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcondvarwait".to_string(),
            Symbol::Function {
                name: "rtcondvarwait".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcondvarnotifyone".to_string(),
            Symbol::Function {
                name: "rtcondvarnotifyone".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcondvarnotifyall".to_string(),
            Symbol::Function {
                name: "rtcondvarnotifyall".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcondvarwaitercount".to_string(),
            Symbol::Function {
                name: "rtcondvarwaitercount".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockcreate".to_string(),
            Symbol::Function {
                name: "rtrwlockcreate".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockread".to_string(),
            Symbol::Function {
                name: "rtrwlockread".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlocktryread".to_string(),
            Symbol::Function {
                name: "rtrwlocktryread".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockwrite".to_string(),
            Symbol::Function {
                name: "rtrwlockwrite".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlocktrywrite".to_string(),
            Symbol::Function {
                name: "rtrwlocktrywrite".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockunlockread".to_string(),
            Symbol::Function {
                name: "rtrwlockunlockread".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockunlockwrite".to_string(),
            Symbol::Function {
                name: "rtrwlockunlockwrite".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockreadercount".to_string(),
            Symbol::Function {
                name: "rtrwlockreadercount".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrwlockiswritelocked".to_string(),
            Symbol::Function {
                name: "rtrwlockiswritelocked".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttimenowms".to_string(),
            Symbol::Function {
                name: "rttimenowms".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtsleepms".to_string(),
            Symbol::Function {
                name: "rtsleepms".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtruntimeprocesstimers".to_string(),
            Symbol::Function {
                name: "rtruntimeprocesstimers".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttimercreate".to_string(),
            Symbol::Function {
                name: "rttimercreate".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttimerisactive".to_string(),
            Symbol::Function {
                name: "rttimerisactive".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttimercancel".to_string(),
            Symbol::Function {
                name: "rttimercancel".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfiletell".to_string(),
            Symbol::Function {
                name: "rtcfiletell".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileeof".to_string(),
            Symbol::Function {
                name: "rtcfileeof".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfilecopy".to_string(),
            Symbol::Function {
                name: "rtcfilecopy".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcfileremove".to_string(),
            Symbol::Function {
                name: "rtcfileremove".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtactiveallocations".to_string(),
            Symbol::Function {
                name: "rtactiveallocations".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        self.symbol_table.declare(
            "rtguicreatewindow".to_string(),
            Symbol::Function {
                name: "rtguicreatewindow".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtguishowwindow".to_string(),
            Symbol::Function {
                name: "rtguishowwindow".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtguipollevents".to_string(),
            Symbol::Function {
                name: "rtguipollevents".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtguipollinput".to_string(),
            Symbol::Function {
                name: "rtguipollinput".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtguiiswindowopen".to_string(),
            Symbol::Function {
                name: "rtguiiswindowopen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtguisetwindowtitle".to_string(),
            Symbol::Function {
                name: "rtguisetwindowtitle".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtguisetclipboard".to_string(),
            Symbol::Function {
                name: "rtguisetclipboard".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtguigetclipboard".to_string(),
            Symbol::Function {
                name: "rtguigetclipboard".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtguimessagebox".to_string(),
            Symbol::Function {
                name: "rtguimessagebox".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtguiclosewindow".to_string(),
            Symbol::Function {
                name: "rtguiclosewindow".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        // Native Network Symbols
        self.symbol_table.declare(
            "rtnetlisten".to_string(),
            Symbol::Function {
                name: "rtnetlisten".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetlistenaddr".to_string(),
            Symbol::Function {
                name: "rtnetlistenaddr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetconnect".to_string(),
            Symbol::Function {
                name: "rtnetconnect".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetconnectaddr".to_string(),
            Symbol::Function {
                name: "rtnetconnectaddr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetaccept".to_string(),
            Symbol::Function {
                name: "rtnetaccept".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetsend".to_string(),
            Symbol::Function {
                name: "rtnetsend".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetrecv".to_string(),
            Symbol::Function {
                name: "rtnetrecv".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetsendbuf".to_string(),
            Symbol::Function {
                name: "rtnetsendbuf".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetrecvbuf".to_string(),
            Symbol::Function {
                name: "rtnetrecvbuf".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        // salivo.std.compress (salivo_compress.inc)
        self.symbol_table.declare(
            "rtdeflate".to_string(),
            Symbol::Function {
                name: "rtdeflate".to_string(),
                type_parameters: Vec::new(),
                params: vec![
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                ],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtdeflatebound".to_string(),
            Symbol::Function {
                name: "rtdeflatebound".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtinflate".to_string(),
            Symbol::Function {
                name: "rtinflate".to_string(),
                type_parameters: Vec::new(),
                params: vec![
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                    SemanticType::Int,
                ],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcrc32".to_string(),
            Symbol::Function {
                name: "rtcrc32".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtadler32".to_string(),
            Symbol::Function {
                name: "rtadler32".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtbufstr".to_string(),
            Symbol::Function {
                name: "rtbufstr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        // salivo.std.fs / salivo.std.process extensions (salivo_fsx.inc)
        self.symbol_table.declare(
            "rtenvlist".to_string(),
            Symbol::Function {
                name: "rtenvlist".to_string(),
                type_parameters: Vec::new(),
                params: vec![],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtenvset".to_string(),
            Symbol::Function {
                name: "rtenvset".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtenvunset".to_string(),
            Symbol::Function {
                name: "rtenvunset".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttempdir".to_string(),
            Symbol::Function {
                name: "rttempdir".to_string(),
                type_parameters: Vec::new(),
                params: vec![],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttempfile".to_string(),
            Symbol::Function {
                name: "rttempfile".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfsrename".to_string(),
            Symbol::Function {
                name: "rtfsrename".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfschmod".to_string(),
            Symbol::Function {
                name: "rtfschmod".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfssymlink".to_string(),
            Symbol::Function {
                name: "rtfssymlink".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfsreadlink".to_string(),
            Symbol::Function {
                name: "rtfsreadlink".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtfsissymlink".to_string(),
            Symbol::Function {
                name: "rtfsissymlink".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtwatchopen".to_string(),
            Symbol::Function {
                name: "rtwatchopen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtwatchnext".to_string(),
            Symbol::Function {
                name: "rtwatchnext".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtwatchclose".to_string(),
            Symbol::Function {
                name: "rtwatchclose".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmmapopen".to_string(),
            Symbol::Function {
                name: "rtmmapopen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmmapaddr".to_string(),
            Symbol::Function {
                name: "rtmmapaddr".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmmaplen".to_string(),
            Symbol::Function {
                name: "rtmmaplen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtmmapclose".to_string(),
            Symbol::Function {
                name: "rtmmapclose".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetlastrecv".to_string(),
            Symbol::Function {
                name: "rtnetlastrecv".to_string(),
                type_parameters: Vec::new(),
                params: vec![],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rttempmkdir".to_string(),
            Symbol::Function {
                name: "rttempmkdir".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildopen".to_string(),
            Symbol::Function {
                name: "rtchildopen".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildwrite".to_string(),
            Symbol::Function {
                name: "rtchildwrite".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::String],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildcloseinput".to_string(),
            Symbol::Function {
                name: "rtchildcloseinput".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildread".to_string(),
            Symbol::Function {
                name: "rtchildread".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildeof".to_string(),
            Symbol::Function {
                name: "rtchildeof".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildwait".to_string(),
            Symbol::Function {
                name: "rtchildwait".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildkill".to_string(),
            Symbol::Function {
                name: "rtchildkill".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtchildfree".to_string(),
            Symbol::Function {
                name: "rtchildfree".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        // RS256 (salivo_rsa.inc)
        self.symbol_table.declare(
            "rtrsakeypem".to_string(),
            Symbol::Function {
                name: "rtrsakeypem".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrsakeyjwk".to_string(),
            Symbol::Function {
                name: "rtrsakeyjwk".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrs256verify".to_string(),
            Symbol::Function {
                name: "rtrs256verify".to_string(),
                type_parameters: Vec::new(),
                params: vec![
                    SemanticType::String,
                    SemanticType::String,
                    SemanticType::String,
                ],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtrs256sign".to_string(),
            Symbol::Function {
                name: "rtrs256sign".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String, SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        // Indirect calls of function values (std iter: map, filter, reduce, sortBy)
        self.symbol_table.declare(
            "rtcallfn1".to_string(),
            Symbol::Function {
                name: "rtcallfn1".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtcallfn2".to_string(),
            Symbol::Function {
                name: "rtcallfn2".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        // salivo.std.hash: FNV-1a of a raw byte range (salivo_hash_bytes in salivo_task_runtime.c)
        self.symbol_table.declare(
            "rthashbytes".to_string(),
            Symbol::Function {
                name: "rthashbytes".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetclose".to_string(),
            Symbol::Function {
                name: "rtnetclose".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetresolve".to_string(),
            Symbol::Function {
                name: "rtnetresolve".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetreverselookup".to_string(),
            Symbol::Function {
                name: "rtnetreverselookup".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::String],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetgetpeerip".to_string(),
            Symbol::Function {
                name: "rtnetgetpeerip".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::String,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtnetgetpeerport".to_string(),
            Symbol::Function {
                name: "rtnetgetpeerport".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );

        // Native OS Thread Symbols
        self.symbol_table.declare(
            "rtthreadspawn".to_string(),
            Symbol::Function {
                name: "rtthreadspawn".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int, SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtthreadjoin".to_string(),
            Symbol::Function {
                name: "rtthreadjoin".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtthreadcurrentid".to_string(),
            Symbol::Function {
                name: "rtthreadcurrentid".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Int,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtthreadyield".to_string(),
            Symbol::Function {
                name: "rtthreadyield".to_string(),
                type_parameters: Vec::new(),
                params: Vec::new(),
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );
        self.symbol_table.declare(
            "rtthreadsleep".to_string(),
            Symbol::Function {
                name: "rtthreadsleep".to_string(),
                type_parameters: Vec::new(),
                params: vec![SemanticType::Int],
                return_type: SemanticType::Void,
                is_pub: true,
            },
        );

        self.inject_operator_traits();
    }

    fn inject_operator_traits(&mut self) {
        let binary_traits = [
            ("Add", "add", "Rhs", "Output"),
            ("Sub", "sub", "Rhs", "Output"),
            ("Mul", "mul", "Rhs", "Output"),
            ("Div", "div", "Rhs", "Output"),
            ("Rem", "rem", "Rhs", "Output"),
        ];

        for (trait_name, method_name, param_name, output_name) in binary_traits {
            let mut methods = std::collections::HashMap::new();

            let func_ty = SemanticType::Function {
                type_parameters: Vec::new(),
                params: vec![
                    SemanticType::Unknown, // Self
                    SemanticType::TypeParameter(param_name.to_string()),
                ],
                return_type: Box::new(SemanticType::AssociatedType {
                    base_type: Box::new(SemanticType::TypeParameter("Self".to_string())),
                    assoc_name: output_name.to_string(),
                }),
            };

            methods.insert(method_name.to_string(), (func_ty, false));

            self.symbol_table.declare(
                trait_name.to_string(),
                Symbol::Trait {
                    name: trait_name.to_string(),
                    type_parameters: vec![crate::types::GenericParameterConstraint {
                        name: param_name.to_string(),
                        constraints: vec![],
                    }],
                    associated_types: vec![output_name.to_string()],
                    methods,
                },
            );
        }

        let mut neg_methods = std::collections::HashMap::new();
        let neg_func_ty = SemanticType::Function {
            type_parameters: Vec::new(),
            params: vec![SemanticType::Unknown],
            return_type: Box::new(SemanticType::AssociatedType {
                base_type: Box::new(SemanticType::TypeParameter("Self".to_string())),
                assoc_name: "Output".to_string(),
            }),
        };
        neg_methods.insert("neg".to_string(), (neg_func_ty, false));
        self.symbol_table.declare(
            "Neg".to_string(),
            Symbol::Trait {
                name: "Neg".to_string(),
                type_parameters: vec![],
                associated_types: vec!["Output".to_string()],
                methods: neg_methods,
            },
        );

        let mut peq_methods = std::collections::HashMap::new();
        let peq_func_ty = SemanticType::Function {
            type_parameters: Vec::new(),
            params: vec![
                SemanticType::Unknown,
                SemanticType::TypeParameter("Self".to_string()),
            ],
            return_type: Box::new(SemanticType::Bool),
        };
        peq_methods.insert("eq".to_string(), (peq_func_ty, false));
        self.symbol_table.declare(
            "PartialEq".to_string(),
            Symbol::Trait {
                name: "PartialEq".to_string(),
                type_parameters: vec![],
                associated_types: vec![],
                methods: peq_methods,
            },
        );

        let mut pord_methods = std::collections::HashMap::new();
        let pord_func_ty = SemanticType::Function {
            type_parameters: Vec::new(),
            params: vec![
                SemanticType::Unknown,
                SemanticType::TypeParameter("Self".to_string()),
            ],
            return_type: Box::new(SemanticType::Bool),
        };
        pord_methods.insert("lt".to_string(), (pord_func_ty.clone(), false));
        pord_methods.insert("le".to_string(), (pord_func_ty.clone(), false));
        pord_methods.insert("gt".to_string(), (pord_func_ty.clone(), false));
        pord_methods.insert("ge".to_string(), (pord_func_ty.clone(), false));
        self.symbol_table.declare(
            "PartialOrd".to_string(),
            Symbol::Trait {
                name: "PartialOrd".to_string(),
                type_parameters: vec![],
                associated_types: vec![],
                methods: pord_methods,
            },
        );

        let mut idx_methods = std::collections::HashMap::new();
        let idx_func_ty = SemanticType::Function {
            type_parameters: Vec::new(),
            params: vec![
                SemanticType::Unknown,
                SemanticType::TypeParameter("Idx".to_string()),
            ],
            return_type: Box::new(SemanticType::AssociatedType {
                base_type: Box::new(SemanticType::TypeParameter("Self".to_string())),
                assoc_name: "Output".to_string(),
            }),
        };
        idx_methods.insert("index".to_string(), (idx_func_ty, false));
        self.symbol_table.declare(
            "Index".to_string(),
            Symbol::Trait {
                name: "Index".to_string(),
                type_parameters: vec![crate::types::GenericParameterConstraint {
                    name: "Idx".to_string(),
                    constraints: vec![],
                }],
                associated_types: vec!["Output".to_string()],
                methods: idx_methods,
            },
        );

        let mut idx_mut_methods = std::collections::HashMap::new();
        let idx_mut_func_ty = SemanticType::Function {
            type_parameters: Vec::new(),
            params: vec![
                SemanticType::Unknown,
                SemanticType::TypeParameter("Idx".to_string()),
            ],
            return_type: Box::new(SemanticType::Reference {
                is_mut: true,
                target: Box::new(SemanticType::AssociatedType {
                    base_type: Box::new(SemanticType::TypeParameter("Self".to_string())),
                    assoc_name: "Output".to_string(),
                }),
            }),
        };
        idx_mut_methods.insert("index_mut".to_string(), (idx_mut_func_ty, false));
        self.symbol_table.declare(
            "IndexMut".to_string(),
            Symbol::Trait {
                name: "IndexMut".to_string(),
                type_parameters: vec![crate::types::GenericParameterConstraint {
                    name: "Idx".to_string(),
                    constraints: vec![],
                }],
                associated_types: vec![],
                methods: idx_mut_methods,
            },
        );
    }

    // ── Main Analysis Pipeline ─────────────────────────────────────────────

    pub fn analyze(
        mut self,
        program: &'a Program<'a>,
    ) -> Result<SemanticModel, Vec<SemanticError>> {
        // Pass 0.1: Collect modules and check for duplicates
        let mut module_decls = std::collections::HashSet::new();
        for block in &program.modules {
            let mod_name = block
                .decl
                .as_ref()
                .map(|d| d.name.join("."))
                .unwrap_or_else(|| "main".to_string());
            if let Some(decl) = &block.decl {
                if !module_decls.insert(mod_name.clone()) {
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::Custom(format!(
                            "Duplicate module declaration '{}'",
                            mod_name
                        )),
                        decl.span,
                    ));
                }
            }
            self.model.modules.insert(mod_name.clone());
        }

        // Pass 0.2: Check for import cycles and ambiguous imports
        let mut dependency_graph = std::collections::HashMap::new();
        for block in &program.modules {
            let mod_name = block
                .decl
                .as_ref()
                .map(|d| d.name.join("."))
                .unwrap_or_else(|| "main".to_string());
            let mut seen_aliases = std::collections::HashSet::new();
            let mut imports = Vec::new();

            for import in &block.imports {
                let alias = import
                    .alias
                    .unwrap_or_else(|| *import.path.last().unwrap())
                    .to_string();
                let full_path = import.path.join(".");

                if full_path.starts_with("std_")
                    || full_path.starts_with("std.")
                    || full_path == "std"
                {
                    let suggested = full_path
                        .strip_prefix("std_")
                        .or_else(|| full_path.strip_prefix("std."))
                        .unwrap_or(&full_path);
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::Custom(format!(
                            "Banned legacy import '><{}'. Standard library modules must strictly use the canonical '><salivo.std.{}' format.",
                            full_path,
                            suggested
                        )),
                        import.span,
                    ));
                }

                // Duplicate/Ambiguous import
                if !seen_aliases.insert(alias.clone()) {
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::Custom(format!(
                            "Ambiguous or duplicate import alias '{}'",
                            alias
                        )),
                        import.span,
                    ));
                }

                // If it's a module, add to dependency graph
                if self.model.modules.contains(&full_path) {
                    imports.push(full_path.clone());
                } else if self.symbol_table.lookup_global(&full_path).is_none() {
                    // We can't definitively check unknown imports here because symbols aren't collected yet,
                    // but we can check it later during Pass 1.5!
                }
            }
            dependency_graph.insert(mod_name, imports);
        }
        self.check_import_targets(program);

        // Cycle Detection (DFS)
        fn detect_cycle(
            node: &str,
            graph: &std::collections::HashMap<String, Vec<String>>,
            visited: &mut std::collections::HashSet<String>,
            stack: &mut std::collections::HashSet<String>,
            path: &mut Vec<String>,
        ) -> Option<Vec<String>> {
            visited.insert(node.to_string());
            stack.insert(node.to_string());
            path.push(node.to_string());

            if let Some(neighbors) = graph.get(node) {
                for neighbor in neighbors {
                    if !visited.contains(neighbor) {
                        if let Some(cycle) = detect_cycle(neighbor, graph, visited, stack, path) {
                            return Some(cycle);
                        }
                    } else if stack.contains(neighbor) {
                        let mut cycle = path.clone();
                        cycle.push(neighbor.to_string());
                        return Some(cycle);
                    }
                }
            }

            stack.remove(node);
            path.pop();
            None
        }

        let mut visited = std::collections::HashSet::new();
        let mut stack = std::collections::HashSet::new();
        let mut path = Vec::new();

        for node in dependency_graph.keys() {
            if !visited.contains(node) {
                if let Some(cycle) =
                    detect_cycle(node, &dependency_graph, &mut visited, &mut stack, &mut path)
                {
                    let cycle_str = cycle.join(" -> ");
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::Custom(format!(
                            "Circular module dependency detected: {}",
                            cycle_str
                        )),
                        Span::new(0, 0, 0, 0),
                    ));
                    break;
                }
            }
        }

        if !self.errors.is_empty() {
            return Err(self.errors);
        }

        // Pass 1: Collect generic templates (functions, structs, enums)
        for block in &program.modules {
            let mod_name = block
                .decl
                .as_ref()
                .map(|d| d.name.join("."))
                .unwrap_or_else(|| "main".to_string());
            for stmt in &block.statements {
                match stmt {
                    Statement::Function(f) if !f.type_parameters.is_empty() => {
                        self.function_templates
                            .insert(format!("{}.{}", mod_name, f.name), f);
                        self.function_templates.insert(f.name.to_string(), f);
                    }
                    Statement::StructDeclaration(s) if !s.type_parameters.is_empty() => {
                        self.struct_templates
                            .insert(format!("{}.{}", mod_name, s.name), s);
                        self.struct_templates.insert(s.name.to_string(), s);
                    }
                    Statement::EnumDeclaration(e) if !e.type_parameters.is_empty() => {
                        self.enum_templates
                            .insert(format!("{}.{}", mod_name, e.name), e);
                        self.enum_templates.insert(e.name.to_string(), e);
                    }
                    Statement::TypeAliasDeclaration(t) => {
                        self.type_aliases
                            .insert(format!("{}.{}", mod_name, t.name), t);
                        self.type_aliases.insert(t.name.to_string(), t);
                    }
                    Statement::TraitDeclaration(t) => {
                        self.trait_templates
                            .insert(format!("{}.{}", mod_name, t.name), t);
                        self.trait_templates.insert(t.name.to_string(), t);
                    }
                    Statement::ImplDeclaration(i) => {
                        self.impl_registry.push(i);
                    }
                    _ => {}
                }
            }
        }

        // Pass 1.5: Forward-declare all concrete (non-generic) top-level symbols
        // across all modules. This enables cross-module references regardless
        // of file ordering in the merged source.
        // Pass 1.5a: Pre-declare all struct/enum/function names across all modules
        for block in &program.modules {
            let mod_name = block
                .decl
                .as_ref()
                .map(|d| d.name.join("."))
                .unwrap_or_else(|| "main".to_string());
            for stmt in &block.statements {
                match stmt {
                    Statement::StructDeclaration(s) => {
                        let name = format!("{}.{}", mod_name, s.name);
                        let symbol = crate::symbol_table::Symbol::Struct {
                            name: name.clone(),
                            type_parameters: s
                                .type_parameters
                                .iter()
                                .map(|tp| crate::types::GenericParameterConstraint {
                                    name: tp.name.to_string(),
                                    constraints: tp
                                        .constraints
                                        .iter()
                                        .map(|c| crate::types::Constraint {
                                            name: c.to_string(),
                                        })
                                        .collect(),
                                })
                                .collect(),
                            fields: crate::symbol_table::FieldMap::new(),
                            is_pub: s.pub_span.is_some(),
                        };
                        self.symbol_table.declare(name, symbol);
                    }
                    Statement::EnumDeclaration(e) => {
                        let name = format!("{}.{}", mod_name, e.name);
                        let symbol = crate::symbol_table::Symbol::Enum {
                            name: name.clone(),
                            type_parameters: e
                                .type_parameters
                                .iter()
                                .map(|tp| crate::types::GenericParameterConstraint {
                                    name: tp.name.to_string(),
                                    constraints: tp
                                        .constraints
                                        .iter()
                                        .map(|c| crate::types::Constraint {
                                            name: c.to_string(),
                                        })
                                        .collect(),
                                })
                                .collect(),
                            variants: std::collections::HashMap::new(),
                            is_pub: e.pub_span.is_some(),
                        };
                        self.symbol_table.declare(name, symbol);
                    }
                    Statement::TraitDeclaration(t) => {
                        let name = format!("{}.{}", mod_name, t.name);
                        let symbol = crate::symbol_table::Symbol::Trait {
                            name: name.clone(),
                            type_parameters: t
                                .type_parameters
                                .iter()
                                .map(|tp| crate::types::GenericParameterConstraint {
                                    name: tp.name.to_string(),
                                    constraints: tp
                                        .constraints
                                        .iter()
                                        .map(|c| crate::types::Constraint {
                                            name: c.to_string(),
                                        })
                                        .collect(),
                                })
                                .collect(),
                            associated_types: t
                                .associated_types
                                .iter()
                                .map(|a| a.to_string())
                                .collect(),
                            methods: HashMap::new(),
                        };
                        self.symbol_table.declare(name, symbol);
                    }
                    _ => {}
                }
            }
        }

        // Pass 1.5b: Populate field types and function signatures across all modules
        for block in &program.modules {
            let mod_name = block
                .decl
                .as_ref()
                .map(|d| d.name.join("."))
                .unwrap_or_else(|| "main".to_string());
            self.current_module_name = mod_name.clone();
            self.current_module_imports.clear();
            for import in &block.imports {
                let import_path = import.path.join(".");
                let alias = import
                    .alias
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| import.path.last().unwrap_or(&"").to_string());
                self.current_module_imports
                    .insert(alias.clone(), import_path.clone());
                self.current_module_imports
                    .insert(format!("raw_{}", alias), import_path);
            }
            for stmt in &block.statements {
                match stmt {
                    Statement::Function(f) => {
                        let mut added_params = Vec::new();
                        for tp in &f.type_parameters {
                            if !self.type_env.contains_key(tp.name) {
                                self.type_env.insert(
                                    tp.name.to_string(),
                                    SemanticType::TypeParameter(tp.name.to_string()),
                                );
                                added_params.push(tp.name.to_string());
                            }
                        }

                        let mut params = Vec::new();
                        for param in &f.parameters {
                            params.push(self.resolve_type(&param.ty));
                        }
                        let mut return_type = if let Some(rt) = &f.return_type {
                            self.resolve_type(rt)
                        } else {
                            SemanticType::Void
                        };
                        if f.is_async {
                            return_type = SemanticType::Future(Box::new(return_type));
                        }
                        let name = format!("{}.{}", mod_name, f.name);
                        let symbol = crate::symbol_table::Symbol::Function {
                            name: name.clone(),
                            type_parameters: f
                                .type_parameters
                                .iter()
                                .map(|tp| crate::types::GenericParameterConstraint {
                                    name: tp.name.to_string(),
                                    constraints: tp
                                        .constraints
                                        .iter()
                                        .map(|c| crate::types::Constraint {
                                            name: c.to_string(),
                                        })
                                        .collect(),
                                })
                                .collect(),
                            params,
                            return_type,
                            is_pub: f.pub_span.is_some(),
                        };
                        self.symbol_table.update_global(name, symbol);

                        for p in added_params {
                            self.type_env.remove(&p);
                        }
                    }
                    Statement::StructDeclaration(s) => {
                        let mut added_params = Vec::new();
                        for tp in &s.type_parameters {
                            if !self.type_env.contains_key(tp.name) {
                                self.type_env.insert(
                                    tp.name.to_string(),
                                    SemanticType::TypeParameter(tp.name.to_string()),
                                );
                                added_params.push(tp.name.to_string());
                            }
                        }

                        let mut fields = crate::symbol_table::FieldMap::new();
                        for field in &s.fields {
                            let ty = self.resolve_type(&field.ty);
                            fields.insert(field.name.to_string(), ty);
                        }
                        let name = format!("{}.{}", mod_name, s.name);
                        crate::symbol_table::order_struct_fields(&name, &mut fields);
                        let symbol = crate::symbol_table::Symbol::Struct {
                            name: name.clone(),
                            type_parameters: s
                                .type_parameters
                                .iter()
                                .map(|tp| crate::types::GenericParameterConstraint {
                                    name: tp.name.to_string(),
                                    constraints: tp
                                        .constraints
                                        .iter()
                                        .map(|c| crate::types::Constraint {
                                            name: c.to_string(),
                                        })
                                        .collect(),
                                })
                                .collect(),
                            fields,
                            is_pub: s.pub_span.is_some(),
                        };
                        self.symbol_table
                            .update_global(name.clone(), symbol.clone());
                        self.model.types.insert(name, symbol);
                        for p in added_params {
                            self.type_env.remove(&p);
                        }
                    }
                    Statement::EnumDeclaration(e) => {
                        let mut added_params = Vec::new();
                        for tp in &e.type_parameters {
                            if !self.type_env.contains_key(tp.name) {
                                self.type_env.insert(
                                    tp.name.to_string(),
                                    SemanticType::TypeParameter(tp.name.to_string()),
                                );
                                added_params.push(tp.name.to_string());
                            }
                        }

                        let name = format!("{}.{}", mod_name, e.name);
                        let mut variants = HashMap::new();
                        for v in &e.variants {
                            let kind = match &v.payload {
                                None => crate::symbol_table::EnumVariantKind::Unit,
                                Some(salivo_frontend::ast::VariantPayload::Tuple(tys)) => {
                                    crate::symbol_table::EnumVariantKind::Tuple(
                                        tys.iter().map(|t| self.resolve_type(t)).collect(),
                                    )
                                }
                                Some(salivo_frontend::ast::VariantPayload::Struct(fields)) => {
                                    crate::symbol_table::EnumVariantKind::Struct(
                                        fields
                                            .iter()
                                            .map(|f| (f.name.to_string(), self.resolve_type(&f.ty)))
                                            .collect(),
                                    )
                                }
                            };
                            variants.insert(v.name.to_string(), kind);
                        }
                        let symbol = crate::symbol_table::Symbol::Enum {
                            name: name.clone(),
                            type_parameters: e
                                .type_parameters
                                .iter()
                                .map(|tp| crate::types::GenericParameterConstraint {
                                    name: tp.name.to_string(),
                                    constraints: tp
                                        .constraints
                                        .iter()
                                        .map(|c| crate::types::Constraint {
                                            name: c.to_string(),
                                        })
                                        .collect(),
                                })
                                .collect(),
                            variants,
                            is_pub: e.pub_span.is_some(),
                        };
                        self.symbol_table
                            .update_global(name.clone(), symbol.clone());
                        self.model.types.insert(name, symbol);
                        for p in added_params {
                            self.type_env.remove(&p);
                        }
                    }
                    Statement::TraitDeclaration(t) => {
                        let mut added_params = Vec::new();
                        for tp in &t.type_parameters {
                            if !self.type_env.contains_key(tp.name) {
                                self.type_env.insert(
                                    tp.name.to_string(),
                                    SemanticType::TypeParameter(tp.name.to_string()),
                                );
                                added_params.push(tp.name.to_string());
                            }
                        }

                        let old_self = self.type_env.insert(
                            "Self".to_string(),
                            SemanticType::TypeParameter("Self".to_string()),
                        );

                        let mut methods = HashMap::new();
                        for m in &t.methods {
                            let mut params = Vec::new();
                            if m.takes_self {
                                params.push(SemanticType::Unknown);
                            }
                            for p in &m.parameters {
                                params.push(self.resolve_type(&p.ty));
                            }
                            let return_type = m
                                .return_type
                                .as_ref()
                                .map(|rt| self.resolve_type(rt))
                                .unwrap_or(SemanticType::Void);
                            let func_ty = SemanticType::Function {
                                type_parameters: Vec::new(),
                                params,
                                return_type: Box::new(return_type),
                            };
                            methods.insert(m.name.to_string(), (func_ty, m.body.is_some()));
                        }

                        if let Some(old) = old_self {
                            self.type_env.insert("Self".to_string(), old);
                        } else {
                            self.type_env.remove("Self");
                        }

                        let name = format!("{}.{}", mod_name, t.name);
                        let symbol = crate::symbol_table::Symbol::Trait {
                            name: name.clone(),
                            type_parameters: t
                                .type_parameters
                                .iter()
                                .map(|tp| crate::types::GenericParameterConstraint {
                                    name: tp.name.to_string(),
                                    constraints: tp
                                        .constraints
                                        .iter()
                                        .map(|c| crate::types::Constraint {
                                            name: c.to_string(),
                                        })
                                        .collect(),
                                })
                                .collect(),
                            associated_types: t
                                .associated_types
                                .iter()
                                .map(|a| a.to_string())
                                .collect(),
                            methods,
                        };
                        self.symbol_table
                            .update_global(name.clone(), symbol.clone());
                        self.model.types.insert(name, symbol);
                        for p in added_params {
                            self.type_env.remove(&p);
                        }
                    }
                    Statement::VariableDeclaration(v) if v.is_global => {
                        let declared_ty = if let Some(ty) = &v.ty {
                            self.resolve_type(ty)
                        } else {
                            SemanticType::Unknown
                        };
                        let name = format!("{}.{}", mod_name, v.name);

                        let symbol = crate::symbol_table::Symbol::Variable {
                            name: name.clone(),
                            ty: declared_ty.clone(),
                            is_const: !v.is_let,
                            is_pub: v.pub_span.is_some(),
                            immut_let_line: None,
                        };
                        self.symbol_table
                            .declare_global(name.clone(), symbol.clone());
                        self.symbol_table.declare_global(v.name.to_string(), symbol);
                        self.global_variables.insert(name, declared_ty.clone());
                        self.global_variables
                            .insert(v.name.to_string(), declared_ty);
                    }
                    Statement::ConstantDeclaration(c) => {
                        let declared_ty = if let Some(ty) = &c.ty {
                            self.resolve_type(ty)
                        } else {
                            SemanticType::Int
                        };
                        let name = format!("{}.{}", mod_name, c.name);

                        let symbol = crate::symbol_table::Symbol::Variable {
                            name: name.clone(),
                            ty: declared_ty.clone(),
                            is_const: true,
                            is_pub: c.pub_span.is_some(),
                            immut_let_line: None,
                        };
                        self.symbol_table
                            .declare_global(name.clone(), symbol.clone());
                        self.symbol_table.declare_global(c.name.to_string(), symbol);
                        self.global_variables.insert(name, declared_ty.clone());
                        self.global_variables
                            .insert(c.name.to_string(), declared_ty);
                    }
                    _ => {}
                }
            }
        }

        // Pass 2: Visit all statements (type-check concrete code, queue instantiations)
        for block in &program.modules {
            // Set the current module context
            if let Some(decl) = &block.decl {
                self.current_module_name = decl.name.join(".");
            } else {
                self.current_module_name = "main".to_string();
            }
            // Populate imports for this module
            self.current_module_imports.clear();
            for import in &block.imports {
                let import_path = import.path.join(".");
                let alias = import
                    .alias
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| import.path.last().unwrap_or(&"").to_string());
                self.current_module_imports
                    .insert(alias.clone(), import_path.clone());
                self.current_module_imports
                    .insert(format!("raw_{}", alias), import_path);
            }
            for stmt in &block.statements {
                self.visit_statement(stmt);
            }
        }

        // Pass 3: Process the instantiation queue (monomorphization engine)
        self.process_instantiations();

        // Export declared structs, enums, and aliases to the SemanticModel
        for (name, symbol) in self.symbol_table.iter_global() {
            if matches!(symbol, Symbol::Struct { .. } | Symbol::Enum { .. }) {
                self.model.types.insert(name.clone(), symbol.clone());
            }
        }

        // Export global variables to the SemanticModel
        self.model.global_variables = self.global_variables.clone();

        if self.errors.is_empty() {
            Ok(self.model)
        } else {
            Err(self.errors)
        }
    }

    // ── Monomorphization Engine ────────────────────────────────────────────

    /// Processes all queued instantiations. The queue may grow as instantiated
    /// functions/structs themselves reference other generic types.
    ///
    /// Uses a work-list algorithm with depth tracking to prevent infinite loops.
    fn process_instantiations(&mut self) {
        let mut index = 0;
        while index < self.instantiation_queue.len() {
            let (original_name, type_args, mangled_name) = self.instantiation_queue[index].clone();
            index += 1;

            // Skip if already instantiated (cache hit)
            if self
                .instantiation_cache
                .get(&original_name, &type_args)
                .is_some()
            {
                continue;
            }

            // This is a work queue, so unbounded generic recursion (`f<T>` calling `f<Vec<T>>`) shows
            // up as ever deeper type arguments, not as a call stack: stop it there.
            if type_args
                .iter()
                .any(|t| t.nesting_depth() > MAX_INSTANTIATION_DEPTH)
            {
                self.errors.push(SemanticError::new(
                    SemanticErrorKind::RecursiveInstantiationLimit {
                        name: original_name.clone(),
                        depth: MAX_INSTANTIATION_DEPTH,
                    },
                    Span::new(0, 0, 0, 0),
                ));
                continue;
            }

            // Record in cache
            self.instantiation_cache
                .insert(&original_name, &type_args, mangled_name.clone());

            // Dispatch to the appropriate instantiation handler
            let mut resolved_template_name = original_name.clone();
            if !self
                .function_templates
                .contains_key(&resolved_template_name)
                && !self.struct_templates.contains_key(&resolved_template_name)
                && !self.enum_templates.contains_key(&resolved_template_name)
                && !self.trait_templates.contains_key(&resolved_template_name)
            {
                if let Some(alias) = self.current_module_imports.get(&original_name) {
                    if self.function_templates.contains_key(alias)
                        || self.struct_templates.contains_key(alias)
                        || self.enum_templates.contains_key(alias)
                        || self.trait_templates.contains_key(alias)
                    {
                        resolved_template_name = alias.clone();
                    }
                }
                if !self
                    .function_templates
                    .contains_key(&resolved_template_name)
                    && !self.struct_templates.contains_key(&resolved_template_name)
                    && !self.enum_templates.contains_key(&resolved_template_name)
                    && !self.trait_templates.contains_key(&resolved_template_name)
                {
                    let salivo_std_prefixed = format!("salivo.std.{}", original_name);
                    if self.function_templates.contains_key(&salivo_std_prefixed)
                        || self.struct_templates.contains_key(&salivo_std_prefixed)
                        || self.enum_templates.contains_key(&salivo_std_prefixed)
                        || self.trait_templates.contains_key(&salivo_std_prefixed)
                    {
                        resolved_template_name = salivo_std_prefixed;
                    } else {
                        for std_mod in &[
                            "salivo.std.core",
                            "salivo.std.option",
                            "salivo.std.result",
                            "salivo.std.collections",
                            "salivo.std.mem",
                            "salivo.std.iter",
                            "salivo.std.math",
                            "salivo.std.time",
                            "salivo.std.strings",
                        ] {
                            let prefixed = format!("{}.{}", std_mod, original_name);
                            if self.struct_templates.contains_key(&prefixed)
                                || self.enum_templates.contains_key(&prefixed)
                                || self.function_templates.contains_key(&prefixed)
                                || self.trait_templates.contains_key(&prefixed)
                            {
                                resolved_template_name = prefixed;
                                break;
                            }
                        }
                    }
                }
            }

            if let Some(f) = self
                .function_templates
                .get(&resolved_template_name)
                .copied()
            {
                self.instantiate_function(f, type_args, mangled_name, &resolved_template_name);
            } else if let Some(s) = self.struct_templates.get(&resolved_template_name).copied() {
                self.instantiate_struct(s, type_args, mangled_name, &resolved_template_name);
            } else if let Some(e) = self.enum_templates.get(&resolved_template_name).copied() {
                self.instantiate_enum(e, type_args, mangled_name, &resolved_template_name);
            } else if self.trait_templates.contains_key(&resolved_template_name) {
                // Trait template instantiation (e.g. Iterator<T>)
            } else if self.type_aliases.contains_key(&resolved_template_name)
                || self.type_aliases.contains_key(original_name.as_str())
            {
                // Type alias template instantiation
            } else if resolved_template_name.starts_with("salivo_mem_")
                || original_name.starts_with("salivo_mem_")
                || resolved_template_name.starts_with("rtmem")
                || original_name.starts_with("rtmem")
            {
                // Builtin intrinsic generic template - lowered directly by backend
            } else if matches!(
                original_name
                    .rsplit('.')
                    .next()
                    .unwrap_or(original_name.as_str()),
                "size_of" | "align_of" | "stride_of" | "sizeof" | "alignof" | "strideof" | "drop"
            ) || matches!(
                resolved_template_name
                    .rsplit('.')
                    .next()
                    .unwrap_or(resolved_template_name.as_str()),
                "size_of" | "align_of" | "stride_of" | "sizeof" | "alignof" | "strideof" | "drop"
            ) {
                // Compiler layout intrinsics (size_of/align_of/stride_of) are folded
                // to constants by HIR lowering. drop is handled by backend codegen.
                // No monomorphized function body is needed.
            } else {
                // No template found — report diagnostic
                self.errors.push(SemanticError::new(
                    SemanticErrorKind::UnknownGenericType(original_name.clone()),
                    Span::new(0, 0, 0, 0),
                ));
            }
        }
    }

    /// Instantiates a generic function template with concrete type arguments.
    fn instantiate_function(
        &mut self,
        f: &'a Function<'a>,
        type_args: Vec<SemanticType>,
        mangled_name: String,
        original_name: &str,
    ) {
        if f.type_parameters.len() != type_args.len() {
            self.report_error(
                SemanticErrorKind::GenericArgumentMismatch {
                    expected: f.type_parameters.len(),
                    found: type_args.len(),
                },
                f.span,
            );
            return;
        }

        let old_context = self.current_context.clone();
        let old_env = self.type_env.clone();
        let old_module = self.current_module_name.clone();

        if let Some(idx) = original_name.rfind('.') {
            self.current_module_name = original_name[..idx].to_string();
        }

        self.current_context = mangled_name.clone();
        let mut env = HashMap::new();
        for (i, tp) in f.type_parameters.iter().enumerate() {
            self.type_env
                .insert(tp.name.to_string(), type_args[i].clone());
            env.insert(tp.name.to_string(), type_args[i].clone());
        }

        // Register instantiation in model for HIR to pick up
        self.model.instantiations.push(Instantiation {
            mangled_name: mangled_name.clone(),
            original_name: f.name.to_string(),
            type_env: env,
            kind: InstantiationKind::Function,
        });

        // Visit function with the concrete type environment
        self.visit_function(f);

        self.current_context = old_context;
        self.type_env = old_env;
        self.current_module_name = old_module;
    }

    /// Instantiates a generic struct template with concrete type arguments.
    fn instantiate_struct(
        &mut self,
        s: &StructDeclaration,
        type_args: Vec<SemanticType>,
        mangled_name: String,
        original_name: &str,
    ) {
        if s.type_parameters.len() != type_args.len() {
            self.report_error(
                SemanticErrorKind::GenericArgumentMismatch {
                    expected: s.type_parameters.len(),
                    found: type_args.len(),
                },
                s.span,
            );
            return;
        }

        let old_context = self.current_context.clone();
        let old_env = self.type_env.clone();
        let old_module = self.current_module_name.clone();

        if let Some(idx) = original_name.rfind('.') {
            self.current_module_name = original_name[..idx].to_string();
        }

        self.current_context = mangled_name.clone();
        let mut env = HashMap::new();
        for (i, tp) in s.type_parameters.iter().enumerate() {
            self.type_env
                .insert(tp.name.to_string(), type_args[i].clone());
            env.insert(tp.name.to_string(), type_args[i].clone());
        }

        // Register struct instantiation in model
        self.model.instantiations.push(Instantiation {
            mangled_name: mangled_name.clone(),
            original_name: s.name.to_string(),
            type_env: env,
            kind: InstantiationKind::Struct,
        });

        // Visit struct with the concrete type environment
        self.visit_struct_declaration(s);

        self.current_context = old_context;
        self.type_env = old_env;
        self.current_module_name = old_module;
    }

    /// Instantiates a generic enum template with concrete type arguments.
    fn instantiate_enum(
        &mut self,
        e: &EnumDeclaration,
        type_args: Vec<SemanticType>,
        mangled_name: String,
        original_name: &str,
    ) {
        if e.type_parameters.len() != type_args.len() {
            self.report_error(
                SemanticErrorKind::GenericArgumentMismatch {
                    expected: e.type_parameters.len(),
                    found: type_args.len(),
                },
                e.span,
            );
            return;
        }

        let old_context = self.current_context.clone();
        let old_env = self.type_env.clone();
        let _old_module = self.current_module_name.clone();

        if let Some(idx) = original_name.rfind('.') {
            self.current_module_name = original_name[..idx].to_string();
        }

        self.current_context = mangled_name.clone();
        let mut env = HashMap::new();
        for (i, tp) in e.type_parameters.iter().enumerate() {
            self.type_env
                .insert(tp.name.to_string(), type_args[i].clone());
            env.insert(tp.name.to_string(), type_args[i].clone());
        }

        // Register enum instantiation in model
        self.model.instantiations.push(Instantiation {
            mangled_name: mangled_name.clone(),
            original_name: e.name.to_string(),
            type_env: env,
            kind: InstantiationKind::Enum,
        });

        // Visit enum with the concrete type environment
        self.visit_enum_declaration(e);

        self.current_context = old_context;
        self.type_env = old_env;
    }

    // ── Queue Management ───────────────────────────────────────────────────

    /// Queues a generic instantiation for processing. Uses the centralized
    /// `mangle_generic_name` function for deterministic name generation.
    ///
    /// Returns the mangled name.
    fn queue_instantiation(
        &mut self,
        original_name: &str,
        type_args: Vec<SemanticType>,
        span: Span,
    ) -> String {
        let mangled_name = mangle_generic_name(original_name, &type_args);

        let type_params = if let Some(f) = self.function_templates.get(original_name) {
            Some(&f.type_parameters)
        } else if let Some(s) = self.struct_templates.get(original_name) {
            Some(&s.type_parameters)
        } else if let Some(e) = self.enum_templates.get(original_name) {
            Some(&e.type_parameters)
        } else {
            self.type_aliases
                .get(original_name)
                .map(|a| &a.type_parameters)
        };

        if let Some(params) = type_params {
            for (i, tp) in params.iter().enumerate() {
                if let Some(arg_ty) = type_args.get(i) {
                    for constraint in &tp.constraints {
                        let c = Constraint {
                            name: constraint.to_string(),
                        };
                        if !self.satisfies_constraint(arg_ty, &c) {
                            self.report_error(
                                SemanticErrorKind::UnsatisfiedConstraint {
                                    type_name: arg_ty.to_string(),
                                    constraint: c.name.clone(),
                                    expected_capability: c.name.clone(),
                                },
                                span,
                            );
                        }
                    }
                }
            }
        }

        // Only enqueue if not already cached
        if self
            .instantiation_cache
            .get(original_name, &type_args)
            .is_none()
        {
            self.instantiation_queue.push((
                original_name.to_string(),
                type_args,
                mangled_name.clone(),
            ));
        }

        mangled_name
    }

    // ── Constraints ────────────────────────────────────────────────────────

    fn check_generic_parameters(
        &mut self,
        type_parameters: &[salivo_frontend::ast::TypeParameter],
        _span: Span,
    ) -> Vec<GenericParameterConstraint> {
        let mut generic_params = Vec::new();
        let mut seen_names = HashSet::new();

        for tp in type_parameters {
            if !seen_names.insert(tp.name) {
                // Duplicate generic parameter handled elsewhere or ignored
            }

            let mut constraints = Vec::new();
            let mut seen_constraints = HashSet::new();

            for c in &tp.constraints {
                if !seen_constraints.insert(*c) {
                    self.report_error(
                        SemanticErrorKind::DuplicateConstraint {
                            param: tp.name.to_string(),
                            constraint: c.to_string(),
                        },
                        tp.span,
                    );
                } else if !self.is_valid_constraint(c) {
                    self.report_error(
                        SemanticErrorKind::UnknownConstraint {
                            name: c.to_string(),
                        },
                        tp.span,
                    );
                } else {
                    constraints.push(Constraint {
                        name: c.to_string(),
                    });
                }
            }

            generic_params.push(GenericParameterConstraint {
                name: tp.name.to_string(),
                constraints,
            });
        }

        generic_params
    }

    fn is_valid_constraint(&self, name: &str) -> bool {
        matches!(self.resolve_symbol(name), Some(Symbol::Trait { .. }))
            || matches!(name, "Comparable" | "Clone" | "Serializable" | "Error")
    }

    // ── Error Reporting ────────────────────────────────────────────────────

    fn report_error(&mut self, kind: SemanticErrorKind, span: Span) {
        self.errors.push(SemanticError::new(kind, span));
    }

    // ── Type Inference ───────────────────────────────────────────────────────

    fn unify(
        &mut self,
        pattern: &SemanticType,
        actual: &SemanticType,
        inferred: &mut HashMap<String, SemanticType>,
    ) -> bool {
        if let SemanticType::TypeParameter(name) = pattern {
            if let Some(existing) = inferred.get(name) {
                if existing != actual
                    && *existing != SemanticType::Unknown
                    && *actual != SemanticType::Unknown
                {
                    return false;
                }
            } else {
                inferred.insert(name.clone(), actual.clone());
            }
            return true;
        }

        match (pattern, actual) {
            (
                SemanticType::GenericInstance {
                    base_name: p_base,
                    type_args: p_args,
                },
                SemanticType::GenericInstance {
                    base_name: a_base,
                    type_args: a_args,
                },
            ) => {
                if p_base != a_base || p_args.len() != a_args.len() {
                    return false;
                }
                for (p_arg, a_arg) in p_args.iter().zip(a_args.iter()) {
                    if !self.unify(p_arg, a_arg, inferred) {
                        return false;
                    }
                }
                true
            }
            (
                SemanticType::Function {
                    type_parameters: p_tp,
                    params: p_params,
                    return_type: p_ret,
                },
                SemanticType::Function {
                    type_parameters: a_tp,
                    params: a_params,
                    return_type: a_ret,
                },
            ) => {
                if p_tp.len() != a_tp.len() || p_params.len() != a_params.len() {
                    return false;
                }
                for (p_param, a_param) in p_params.iter().zip(a_params.iter()) {
                    if !self.unify(p_param, a_param, inferred) {
                        return false;
                    }
                }
                self.unify(p_ret, a_ret, inferred)
            }
            (p, a) => p == a,
        }
    }

    // ── Type Resolution ────────────────────────────────────────────────────

    fn resolve_type(&mut self, ast_ty: &Type) -> SemanticType {
        let mut resolved = if let Some(concrete_ty) = self.type_env.get(ast_ty.name) {
            concrete_ty.clone()
        } else if let Some(alias) = self.type_aliases.get(ast_ty.name).copied() {
            if ast_ty.type_arguments.len() != alias.type_parameters.len() {
                self.report_error(
                    SemanticErrorKind::GenericArgumentMismatch {
                        expected: alias.type_parameters.len(),
                        found: ast_ty.type_arguments.len(),
                    },
                    ast_ty.span,
                );
                return SemanticType::Unknown;
            }
            // Every argument resolves in the caller's environment before any parameter is bound, and
            // each parameter is unbound again afterwards (it must not leak into later generic code)
            let resolved_args: Vec<SemanticType> = ast_ty
                .type_arguments
                .iter()
                .map(|a| self.resolve_type(a))
                .collect();
            let mut backup_env: Vec<(String, Option<SemanticType>)> = Vec::new();
            for (i, tp) in alias.type_parameters.iter().enumerate() {
                let resolved_arg = resolved_args[i].clone();
                let old = self
                    .type_env
                    .insert(tp.name.to_string(), resolved_arg.clone());
                backup_env.push((tp.name.to_string(), old));

                // Check constraints
                for constraint in &tp.constraints {
                    let c = Constraint {
                        name: constraint.to_string(),
                    };
                    if !self.satisfies_constraint(&resolved_arg, &c) {
                        self.report_error(
                            SemanticErrorKind::UnsatisfiedConstraint {
                                type_name: resolved_arg.to_string(),
                                constraint: c.name.clone(),
                                expected_capability: c.name.clone(),
                            },
                            ast_ty.span,
                        );
                    }
                }
            }
            let resolved_target = self.resolve_type(&alias.target_type);
            for (k, old) in backup_env.into_iter().rev() {
                match old {
                    Some(v) => {
                        self.type_env.insert(k, v);
                    }
                    None => {
                        self.type_env.remove(&k);
                    }
                }
            }
            resolved_target
        } else if !ast_ty.type_arguments.is_empty() {
            let mut type_args = Vec::new();
            for arg in &ast_ty.type_arguments {
                type_args.push(self.resolve_type(arg));
            }

            let base_name = if let Some(symbol) = self.resolve_symbol(ast_ty.name) {
                match symbol {
                    Symbol::Struct { name, .. } | Symbol::Enum { name, .. } => name.clone(),
                    _ => ast_ty.name.to_string(),
                }
            } else {
                ast_ty.name.to_string()
            };

            // Queue the instantiation using the centralized engine
            self.queue_instantiation(&base_name, type_args.clone(), ast_ty.span);

            SemanticType::GenericInstance {
                base_name,
                type_args,
            }
        } else if ast_ty.name == "&" || ast_ty.name == "&mut" {
            let target = self.resolve_type(&ast_ty.type_arguments[0]);
            SemanticType::Reference {
                is_mut: ast_ty.name == "&mut",
                target: Box::new(target),
            }
        } else if let Some(prim_ty) = SemanticType::from_str(ast_ty.name) {
            prim_ty
        } else {
            // Check if it's a known struct, enum, or import alias (like String -> stdstring.String)
            if let Some(symbol) = self.resolve_symbol(ast_ty.name) {
                match symbol {
                    Symbol::Struct { .. } | Symbol::Enum { .. } => symbol.get_type(),
                    _ => {
                        if self.model.modules.contains(ast_ty.name)
                            || ast_ty.name.starts_with("bootstrap_")
                            || ast_ty.name.starts_with("salivo.")
                        {
                            SemanticType::Module(ast_ty.name.to_string())
                        } else {
                            self.report_error(
                                SemanticErrorKind::UnknownType(ast_ty.name.to_string()),
                                ast_ty.span,
                            );
                            SemanticType::Unknown
                        }
                    }
                }
            } else if let Some(symbol) = self.symbol_table.lookup_global(ast_ty.name) {
                symbol.get_type()
            } else if self.model.modules.contains(ast_ty.name)
                || ast_ty.name.starts_with("bootstrap_")
                || ast_ty.name.starts_with("salivo.")
            {
                SemanticType::Module(ast_ty.name.to_string())
            } else if ast_ty.name == "String" {
                SemanticType::String
            } else {
                self.report_error(
                    SemanticErrorKind::UnknownType(ast_ty.name.to_string()),
                    ast_ty.span,
                );
                SemanticType::Unknown
            }
        };

        if let Some(assoc_name) = ast_ty.associated_name {
            resolved = self.normalize_associated_type(resolved, assoc_name, ast_ty.span);
        }

        self.model
            .type_annotations
            .insert(ast_ty.span, resolved.clone());

        resolved
    }

    fn normalize_associated_type(
        &mut self,
        base_type: SemanticType,
        assoc_name: &str,
        span: Span,
    ) -> SemanticType {
        match &base_type {
            SemanticType::Module(mod_name) => {
                let mapped_mod = self.resolve_module_name(mod_name);
                let full_type_name = format!("{}.{}", mapped_mod, assoc_name);
                if let Some(symbol) = self.resolve_symbol(&full_type_name) {
                    symbol.get_type()
                } else if let Some(symbol) = self.symbol_table.lookup_global(&full_type_name) {
                    symbol.get_type()
                } else {
                    SemanticType::Struct(full_type_name)
                }
            }
            SemanticType::TypeParameter(_) => SemanticType::AssociatedType {
                base_type: Box::new(base_type.clone()),
                assoc_name: assoc_name.to_string(),
            },
            SemanticType::Struct(_)
            | SemanticType::Enum(_)
            | SemanticType::GenericInstance { .. }
            | SemanticType::Int
            | SemanticType::Long
            | SemanticType::Short
            | SemanticType::Byte
            | SemanticType::Float
            | SemanticType::Double
            | SemanticType::Bool
            | SemanticType::Char
            | SemanticType::String => {
                let cycle_key = (base_type.to_string(), assoc_name.to_string());
                if !self.resolving_associated_types.insert(cycle_key.clone()) {
                    self.report_error(
                        SemanticErrorKind::InvalidAssociatedTypeBase {
                            base_type: base_type.to_string(),
                            assoc_name: format!(
                                "Cycle detected resolving '{}::{}'",
                                base_type, assoc_name
                            ),
                        },
                        span,
                    );
                    return SemanticType::Unknown;
                }

                let registry = self.impl_registry.clone();
                let mut matched_type = None;
                for impl_decl in &registry {
                    let mut target_ty = SemanticType::Unknown;
                    if let Some(concrete_ty) = SemanticType::from_str(impl_decl.target_type.name) {
                        target_ty = concrete_ty;
                    } else if let Some(symbol) =
                        self.symbol_table.lookup(impl_decl.target_type.name)
                    {
                        target_ty = symbol.get_type();
                        if !impl_decl.target_type.type_arguments.is_empty() {
                            let mut args = Vec::new();
                            for arg in &impl_decl.target_type.type_arguments {
                                args.push(self.resolve_type(arg));
                            }
                            target_ty = SemanticType::GenericInstance {
                                base_name: impl_decl.target_type.name.to_string(),
                                type_args: args,
                            };
                        }
                    }

                    let match_target = match (&base_type, &target_ty) {
                        (SemanticType::Struct(n1), SemanticType::Struct(n2)) => n1 == n2,
                        (SemanticType::Enum(n1), SemanticType::Enum(n2)) => n1 == n2,
                        (
                            SemanticType::GenericInstance { base_name: b1, .. },
                            SemanticType::Struct(b2),
                        ) => b1 == b2,
                        (
                            SemanticType::GenericInstance { base_name: b1, .. },
                            SemanticType::Enum(b2),
                        ) => b1 == b2,
                        (t1, t2) => t1 == t2,
                    };

                    if match_target {
                        if let Some(assoc_ty) = impl_decl
                            .associated_types
                            .iter()
                            .find(|at| at.name == assoc_name)
                        {
                            if matched_type.is_some() {
                                self.report_error(
                                    SemanticErrorKind::AmbiguousAssociatedType {
                                        base_type: base_type.to_string(),
                                        assoc_name: assoc_name.to_string(),
                                    },
                                    span,
                                );
                                return SemanticType::Unknown;
                            }
                            matched_type = Some(self.resolve_type(&assoc_ty.target_type));
                        }
                    }
                }

                self.resolving_associated_types.remove(&cycle_key);

                if let Some(ty) = matched_type {
                    ty
                } else {
                    self.report_error(
                        SemanticErrorKind::UnknownAssociatedType {
                            base_type: base_type.to_string(),
                            assoc_name: assoc_name.to_string(),
                        },
                        span,
                    );
                    SemanticType::Unknown
                }
            }
            SemanticType::AssociatedType { .. } => SemanticType::AssociatedType {
                base_type: Box::new(base_type.clone()),
                assoc_name: assoc_name.to_string(),
            },
            _ => {
                self.report_error(
                    SemanticErrorKind::InvalidAssociatedTypeBase {
                        base_type: base_type.to_string(),
                        assoc_name: assoc_name.to_string(),
                    },
                    span,
                );
                SemanticType::Unknown
            }
        }
    }

    pub fn normalize_type(&mut self, ty: SemanticType, span: Span) -> SemanticType {
        match ty {
            SemanticType::AssociatedType {
                base_type,
                assoc_name,
            } => {
                let norm_base = self.normalize_type(*base_type, span);
                self.normalize_associated_type(norm_base, &assoc_name, span)
            }
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } => {
                let norm_args = type_args
                    .into_iter()
                    .map(|arg| self.normalize_type(arg, span))
                    .collect();
                SemanticType::GenericInstance {
                    base_name,
                    type_args: norm_args,
                }
            }
            SemanticType::Function {
                type_parameters,
                params,
                return_type,
            } => {
                let norm_params = params
                    .into_iter()
                    .map(|p| self.normalize_type(p, span))
                    .collect();
                let norm_ret = self.normalize_type(*return_type, span);
                SemanticType::Function {
                    type_parameters,
                    params: norm_params,
                    return_type: Box::new(norm_ret),
                }
            }
            _ => ty,
        }
    }

    // ── Statement Visitors ─────────────────────────────────────────────────

    fn visit_statement(&mut self, stmt: &'a Statement<'a>) {
        match stmt {
            Statement::Function(f) => self.visit_function(f),
            Statement::VariableDeclaration(v) => self.visit_variable_declaration(v),
            Statement::ConstantDeclaration(c) => self.visit_constant_declaration(c),
            Statement::StructDeclaration(s) => self.visit_struct_declaration(s),
            Statement::EnumDeclaration(e) => self.visit_enum_declaration(e),
            Statement::TypeAliasDeclaration(_) => {} // Handled in pass 1
            Statement::TraitDeclaration(t) => self.visit_trait_declaration(t),
            Statement::ImplDeclaration(i) => self.visit_impl_declaration(i),
            Statement::If(i) => self.visit_if(i),
            Statement::While(w) => self.visit_while(w),
            Statement::For(f) => self.visit_for(f),
            Statement::Return(r) => self.visit_return(r),
            Statement::Break(_) | Statement::Continue(_) => {
                // Should check if we are inside a loop
            }
            Statement::Expression(e) => {
                self.visit_expression(e);
            }
            Statement::Block(b) => {
                self.symbol_table.enter_scope();
                self.visit_block(b);
                self.symbol_table.exit_scope();
            }
        }
    }

    fn visit_function(&mut self, f: &'a Function<'a>) {
        // Temporarily add type parameters to environment for template registration
        let mut added_params = Vec::new();
        if self.current_context.is_empty() {
            for tp in &f.type_parameters {
                if !self.type_env.contains_key(tp.name) {
                    self.type_env.insert(
                        tp.name.to_string(),
                        SemanticType::TypeParameter(tp.name.to_string()),
                    );
                    added_params.push(tp.name.to_string());
                }
            }
        }

        let mut params = Vec::new();
        for param in &f.parameters {
            params.push(self.resolve_type(&param.ty));
        }

        let return_type = if let Some(rt) = &f.return_type {
            self.resolve_type(rt)
        } else {
            SemanticType::Void
        };

        let signature_return = if f.is_async {
            SemanticType::Future(Box::new(return_type.clone()))
        } else {
            return_type.clone()
        };

        let name = if self.current_context.is_empty() {
            format!("{}.{}", self.current_module_name, f.name)
        } else {
            self.current_context.clone()
        };

        let symbol = crate::symbol_table::Symbol::Function {
            name: name.clone(),
            type_parameters: self.check_generic_parameters(&f.type_parameters, f.span),
            params: params.clone(),
            return_type: signature_return,
            is_pub: f.pub_span.is_some(),
        };

        if self.current_context.is_empty() {
            if !self
                .symbol_table
                .declare_global(name.clone(), symbol.clone())
            {
                self.symbol_table.update_global(name.clone(), symbol);
            }
        } else {
            if !self.symbol_table.declare(name.clone(), symbol.clone()) {
                self.report_error(SemanticErrorKind::DuplicateDeclaration(name), f.span);
            }
        }

        if !f.type_parameters.is_empty() && self.current_context.is_empty() {
            // Remove temporary type parameters
            for tp in added_params {
                self.type_env.remove(&tp);
            }
            // Only type check uninstantiated templates during instantiation phase
            return;
        }

        // Remove temporary type parameters if we continue
        for tp in added_params {
            self.type_env.remove(&tp);
        }

        self.symbol_table.enter_scope();

        let previous_return_type = self.current_return_type.take();
        self.current_return_type = Some(return_type.clone());
        let previous_is_async = self.is_async_context;
        self.is_async_context = f.is_async;
        let previous_params = std::mem::replace(
            &mut self.current_function_params,
            f.parameters.iter().map(|p| p.name.to_string()).collect(),
        );
        let previous_origins = std::mem::take(&mut self.borrow_origins);
        if f.is_async {
            self.errors.push(SemanticError::new(
                SemanticErrorKind::Custom(
                    "async/await is not yet supported by this compiler backend".to_string(),
                ),
                f.span,
            ));
        }

        for (i, param) in f.parameters.iter().enumerate() {
            let ty = params[i].clone();
            self.symbol_table.declare(
                param.name.to_string(),
                Symbol::Variable {
                    name: param.name.to_string(),
                    ty,
                    is_const: false,
                    is_pub: false,
                    immut_let_line: None,
                },
            );
        }

        self.visit_block(&f.body);
        self.check_iterator_invalidation_in_block(&f.body);

        if return_type != SemanticType::Void
            && return_type != SemanticType::Unknown
            && !function_body_returns(&f.body)
        {
            self.report_error(SemanticErrorKind::MissingReturn, f.span);
        }

        self.borrow_origins = previous_origins;
        self.current_function_params = previous_params;
        self.current_return_type = previous_return_type;
        self.is_async_context = previous_is_async;
        self.symbol_table.exit_scope();
    }

    fn is_constant_expression(&self, expr: &Expression) -> bool {
        match expr {
            Expression::Literal(_) => true,
            // a `const` is a constant expression (`global let G = B + 1`)
            Expression::Identifier(id) => matches!(
                self.symbol_table.lookup(id.name),
                Some(crate::symbol_table::Symbol::Variable { is_const: true, .. })
            ),
            Expression::Unary(u) => self.is_constant_expression(&u.right),
            Expression::Binary(b) => {
                self.is_constant_expression(&b.left) && self.is_constant_expression(&b.right)
            }
            Expression::StructConstruction(s) => s
                .fields
                .iter()
                .all(|f| self.is_constant_expression(&f.value)),
            Expression::EnumConstruction(e) => {
                if let Some(payload) = &e.payload {
                    match payload {
                        salivo_frontend::ast::VariantConstructionPayload::Tuple(exprs) => {
                            exprs.iter().all(|expr| self.is_constant_expression(expr))
                        }
                        salivo_frontend::ast::VariantConstructionPayload::Struct(fields) => {
                            fields.iter().all(|f| self.is_constant_expression(&f.value))
                        }
                    }
                } else {
                    true
                }
            }
            Expression::Try(_) => false,
            _ => false,
        }
    }

    fn visit_variable_declaration(&mut self, v: &VariableDeclaration) {
        let declared_ty = v.ty.as_ref().map(|ty| self.resolve_type(ty));

        let mut init_ty = None;
        if let Some(init) = &v.initializer {
            if v.is_global && !self.is_constant_expression(init) {
                self.report_error(
                    SemanticErrorKind::IllegalGlobalInitialization(
                        "Global variables must be initialized with constant expressions"
                            .to_string(),
                    ),
                    init.span(),
                );
            }
            init_ty = Some(self.visit_expression_ctx(init, declared_ty.as_ref()));
        }

        let final_ty = if let Some(dt) = declared_ty {
            if let Some(it) = &init_ty {
                let is_mem_read_to_val = *it == SemanticType::Int
                    && (matches!(dt, SemanticType::Struct(_))
                        || matches!(dt, SemanticType::GenericInstance { .. })
                        || matches!(dt, SemanticType::TypeParameter(_)));
                let is_string_coercion = (*it == SemanticType::String
                    && match &dt {
                        SemanticType::Struct(name) => {
                            name.ends_with("StrSlice") || name.ends_with("String")
                        }
                        _ => false,
                    })
                    || (dt == SemanticType::String
                        && match it {
                            SemanticType::Struct(name) => {
                                name.ends_with("StrSlice") || name.ends_with("String")
                            }
                            _ => false,
                        });
                if dt != *it
                    && dt != SemanticType::Unknown
                    && *it != SemanticType::Unknown
                    && !is_mem_read_to_val
                    && !is_string_coercion
                {
                    self.report_error(
                        SemanticErrorKind::TypeMismatch {
                            expected: dt.to_string(),
                            found: it.to_string(),
                        },
                        v.span,
                    );
                }
            }
            dt
        } else if let Some(it) = init_ty {
            it
        } else {
            self.report_error(
                SemanticErrorKind::UnknownType("Cannot infer type without initializer".to_string()),
                v.span,
            );
            SemanticType::Unknown
        };

        let symbol = Symbol::Variable {
            name: v.name.to_string(),
            ty: final_ty.clone(),
            is_const: false,
            is_pub: v.pub_span.is_some(),
            immut_let_line: if !v.is_global && v.is_let && !v.is_mut {
                Some(v.span.line)
            } else {
                None
            },
        };

        if let Some(init) = &v.initializer {
            let mut origin = self.determine_expression_origin(init);
            // An owned buffer (`let s = fromStr("x")`) is this frame's allocation whatever its
            // initializer's arguments were: a slice of it must not be returned
            if Self::is_owned_buffer_type(&final_ty)
                && !matches!(origin, BorrowOrigin::Parameter(_))
            {
                origin = BorrowOrigin::Local(v.name.to_string());
            }
            self.borrow_origins.insert(v.name.to_string(), origin);
        }

        if v.is_global {
            self.symbol_table
                .update_global(v.name.to_string(), symbol.clone());
            self.symbol_table
                .update_global(format!("{}.{}", self.current_module_name, v.name), symbol);
            self.global_variables
                .insert(v.name.to_string(), final_ty.clone());
            self.global_variables
                .insert(format!("{}.{}", self.current_module_name, v.name), final_ty);
        } else if !self.symbol_table.declare(v.name.to_string(), symbol) {
            self.report_error(
                SemanticErrorKind::DuplicateDeclaration(v.name.to_string()),
                v.span,
            );
        }
    }

    fn visit_constant_declaration(&mut self, c: &ConstantDeclaration) {
        let declared_ty = c.ty.as_ref().map(|ty| self.resolve_type(ty));
        let init_ty = self.visit_expression(&c.initializer);

        let final_ty = if let Some(dt) = declared_ty {
            if dt != init_ty && dt != SemanticType::Unknown && init_ty != SemanticType::Unknown {
                self.report_error(
                    SemanticErrorKind::TypeMismatch {
                        expected: dt.to_string(),
                        found: init_ty.to_string(),
                    },
                    c.span,
                );
            }
            dt
        } else {
            init_ty
        };

        let symbol = Symbol::Variable {
            name: c.name.to_string(),
            ty: final_ty.clone(),
            is_const: true,
            is_pub: c.pub_span.is_some(),
            immut_let_line: None,
        };
        if self.symbol_table.depth() <= 1 {
            self.symbol_table
                .update_global(c.name.to_string(), symbol.clone());
            self.symbol_table
                .update_global(format!("{}.{}", self.current_module_name, c.name), symbol);
            self.global_variables
                .insert(c.name.to_string(), final_ty.clone());
            self.global_variables
                .insert(format!("{}.{}", self.current_module_name, c.name), final_ty);
        } else if !self.symbol_table.declare(c.name.to_string(), symbol) {
            self.report_error(
                SemanticErrorKind::DuplicateDeclaration(c.name.to_string()),
                c.span,
            );
        }
    }

    fn visit_struct_declaration(&mut self, s: &StructDeclaration) {
        let mut added_params = Vec::new();
        if self.current_context.is_empty() {
            for tp in &s.type_parameters {
                if !self.type_env.contains_key(tp.name) {
                    self.type_env.insert(
                        tp.name.to_string(),
                        SemanticType::TypeParameter(tp.name.to_string()),
                    );
                    added_params.push(tp.name.to_string());
                }
            }
        }

        let mut fields = crate::symbol_table::FieldMap::new();
        for field in &s.fields {
            let ty = self.resolve_type(&field.ty);
            if fields.contains_key(field.name) {
                self.report_error(
                    SemanticErrorKind::DuplicateDeclaration(field.name.to_string()),
                    field.span,
                );
            } else {
                fields.insert(field.name.to_string(), ty);
            }
        }

        let name = if self.current_context.is_empty() {
            format!("{}.{}", self.current_module_name, s.name)
        } else {
            self.current_context.clone()
        };

        let type_parameters = self.check_generic_parameters(&s.type_parameters, s.span);
        crate::symbol_table::order_struct_fields(&name, &mut fields);

        let symbol = Symbol::Struct {
            name: name.clone(),
            type_parameters,
            fields,
            is_pub: s.pub_span.is_some(),
        };

        self.symbol_table.update(name.clone(), symbol);

        if !s.type_parameters.is_empty() && self.current_context.is_empty() {
            for tp in added_params {
                self.type_env.remove(&tp);
            }
            // Skip uninstantiated struct templates
            return;
        }

        for tp in added_params {
            self.type_env.remove(&tp);
        }
    }

    fn visit_enum_declaration(&mut self, e: &EnumDeclaration) {
        let mut seen_variants = std::collections::HashSet::new();
        for v in &e.variants {
            if !seen_variants.insert(v.name) {
                self.report_error(
                    SemanticErrorKind::Custom(format!(
                        "Duplicate variant '{}' in enum '{}'",
                        v.name, e.name
                    )),
                    v.span,
                );
            }
        }
        let mut added_params = Vec::new();
        if self.current_context.is_empty() {
            for tp in &e.type_parameters {
                if !self.type_env.contains_key(tp.name) {
                    self.type_env.insert(
                        tp.name.to_string(),
                        SemanticType::TypeParameter(tp.name.to_string()),
                    );
                    added_params.push(tp.name.to_string());
                }
            }
        }

        let name = if self.current_context.is_empty() {
            format!("{}.{}", self.current_module_name, e.name)
        } else {
            self.current_context.clone()
        };

        let type_parameters = self.check_generic_parameters(&e.type_parameters, e.span);
        // Forward declare to support recursive variants
        self.symbol_table.declare(
            name.clone(),
            crate::symbol_table::Symbol::Enum {
                name: name.clone(),
                type_parameters: type_parameters.clone(),
                variants: std::collections::HashMap::new(),
                is_pub: e.pub_span.is_some(),
            },
        );

        let mut variants = std::collections::HashMap::new();
        for variant in &e.variants {
            let variant_kind = match &variant.payload {
                None => crate::symbol_table::EnumVariantKind::Unit,
                Some(salivo_frontend::ast::VariantPayload::Tuple(tys)) => {
                    let mut sem_tys = Vec::new();
                    for ty in tys {
                        sem_tys.push(self.resolve_type(ty));
                    }
                    crate::symbol_table::EnumVariantKind::Tuple(sem_tys)
                }
                Some(salivo_frontend::ast::VariantPayload::Struct(fields)) => {
                    let mut sem_fields = std::collections::HashMap::new();
                    for field in fields {
                        sem_fields.insert(field.name.to_string(), self.resolve_type(&field.ty));
                    }
                    crate::symbol_table::EnumVariantKind::Struct(sem_fields)
                }
            };
            variants.insert(variant.name.to_string(), variant_kind);
        }

        let symbol = crate::symbol_table::Symbol::Enum {
            name: name.clone(),
            type_parameters: self.check_generic_parameters(&e.type_parameters, e.span),
            variants,
            is_pub: e.pub_span.is_some(),
        };

        self.symbol_table.update(name.clone(), symbol);

        if !e.type_parameters.is_empty() && self.current_context.is_empty() {
            for tp in added_params {
                self.type_env.remove(&tp);
            }
            // Skip uninstantiated enum templates
            return;
        }

        for tp in added_params {
            self.type_env.remove(&tp);
        }
    }

    fn visit_trait_declaration(&mut self, t: &'a TraitDeclaration<'a>) {
        let mut added_params = Vec::new();
        for tp in &t.type_parameters {
            if !self.type_env.contains_key(tp.name) {
                self.type_env.insert(
                    tp.name.to_string(),
                    SemanticType::TypeParameter(tp.name.to_string()),
                );
                added_params.push(tp.name.to_string());
            }
        }
        let old_self = self.type_env.insert(
            "Self".to_string(),
            SemanticType::TypeParameter("Self".to_string()),
        );
        let mut methods = HashMap::new();
        for method in &t.methods {
            if methods.contains_key(method.name) {
                self.report_error(
                    SemanticErrorKind::DuplicateDeclaration(method.name.to_string()),
                    method.span,
                );
                continue;
            }

            let mut params = Vec::new();
            if method.takes_self {
                params.push(SemanticType::Unknown); // Placeholders for self type
            }
            for param in &method.parameters {
                params.push(self.resolve_type(&param.ty));
            }
            let mut return_type = method
                .return_type
                .as_ref()
                .map(|rt| self.resolve_type(rt))
                .unwrap_or(SemanticType::Void);
            if method.is_async {
                return_type = SemanticType::Future(Box::new(return_type));
            }

            let func_ty = SemanticType::Function {
                type_parameters: Vec::new(),
                params,
                return_type: Box::new(return_type),
            };

            methods.insert(method.name.to_string(), (func_ty, method.body.is_some()));
        }

        let mut associated_types = Vec::new();
        for assoc_name in &t.associated_types {
            if associated_types.contains(&assoc_name.to_string()) {
                self.report_error(
                    SemanticErrorKind::DuplicateDeclaration(assoc_name.to_string()),
                    t.span,
                );
            } else {
                associated_types.push(assoc_name.to_string());
            }
        }

        let type_parameters = self.check_generic_parameters(&t.type_parameters, t.span);

        let name = if self.current_context.is_empty() {
            format!("{}.{}", self.current_module_name, t.name)
        } else {
            t.name.to_string()
        };

        let symbol = crate::symbol_table::Symbol::Trait {
            name: name.clone(),
            type_parameters,
            associated_types,
            methods,
        };

        if self.current_context.is_empty() {
            self.symbol_table.update_global(name.clone(), symbol);
        } else {
            if !self.symbol_table.declare(name.clone(), symbol) {
                self.report_error(
                    SemanticErrorKind::DuplicateDeclaration(t.name.to_string()),
                    t.span,
                );
            }
        }

        if let Some(old) = old_self {
            self.type_env.insert("Self".to_string(), old);
        } else {
            self.type_env.remove("Self");
        }
        for param in added_params {
            self.type_env.remove(&param);
        }
    }

    fn visit_impl_declaration(&mut self, i: &'a ImplDeclaration<'a>) {
        let target_ty = self.resolve_type(&i.target_type);

        let registry = self.impl_registry.clone();
        for other in registry {
            if std::ptr::eq(other, i) {
                break;
            }
            if !i.trait_name.is_empty() && other.trait_name == i.trait_name {
                // `other` may be in a module whose types this one does not import: not an error here,
                // its own visit reports a type that really is unknown
                let reported = self.errors.len();
                let other_ty = self.resolve_type(&other.target_type);
                self.errors.truncate(reported);
                if other_ty == target_ty {
                    self.report_error(
                        SemanticErrorKind::ConflictingImplementations {
                            trait_name: i.trait_name.to_string(),
                            type_name: target_ty.to_string(),
                        },
                        i.span,
                    );
                    return;
                }
            }
        }

        // An inherent impl (`impl Dog { ... }`) has no trait: its methods are only type-checked
        let trait_symbol = if i.trait_name.is_empty() {
            Symbol::Trait {
                name: String::new(),
                type_parameters: Vec::new(),
                associated_types: Vec::new(),
                methods: HashMap::new(),
            }
        } else {
            // Ensure trait exists
            match self.resolve_symbol(i.trait_name) {
                Some(sym) => sym.clone(),
                None => {
                    self.report_error(
                        SemanticErrorKind::UnknownType(i.trait_name.to_string()),
                        i.span,
                    );
                    return;
                }
            }
        };

        let (trait_fqn, trait_type_params, expected_methods, expected_associated_types) =
            if let Symbol::Trait {
                name,
                type_parameters,
                methods,
                associated_types,
                ..
            } = trait_symbol
            {
                (name, type_parameters, methods, associated_types)
            } else {
                self.report_error(
                    SemanticErrorKind::UnknownType(format!("{} is not a trait", i.trait_name)),
                    i.span,
                );
                return;
            };

        let old_self = self.type_env.insert("Self".to_string(), target_ty.clone());

        // Check associated types
        let mut seen_assoc = std::collections::HashSet::new();
        for assoc in &i.associated_types {
            if !expected_associated_types.contains(&assoc.name.to_string()) {
                self.report_error(
                    SemanticErrorKind::UnknownAssociatedType {
                        base_type: target_ty.to_string(),
                        assoc_name: assoc.name.to_string(),
                    },
                    assoc.span,
                );
                continue;
            }
            if !seen_assoc.insert(assoc.name) {
                self.report_error(
                    SemanticErrorKind::DuplicateAssociatedType(assoc.name.to_string()),
                    assoc.span,
                );
                continue;
            }
            let target_assoc_ty = self.resolve_type(&assoc.target_type);
            self.type_env
                .insert(assoc.name.to_string(), target_assoc_ty);
        }

        if let Some(old) = old_self {
            self.type_env.insert("Self".to_string(), old);
        } else {
            self.type_env.remove("Self");
        }

        // Type check the methods inside the impl block
        let mut seen_methods = std::collections::HashSet::new();
        for method in &i.methods {
            if !seen_methods.insert(method.name) {
                self.report_error(
                    SemanticErrorKind::DuplicateDeclaration(method.name.to_string()),
                    method.span,
                );
                continue;
            }

            if let Some((trait_ty, _has_default)) = expected_methods.get(method.name) {
                // Build the implemented method type
                let mut params = Vec::new();
                if method.takes_self {
                    params.push(SemanticType::Unknown); // Match the trait's placeholder
                }
                for param in &method.parameters {
                    params.push(self.resolve_type(&param.ty));
                }
                let mut return_type = method
                    .return_type
                    .as_ref()
                    .map(|rt| self.resolve_type(rt))
                    .unwrap_or(SemanticType::Void);
                if method.is_async {
                    return_type = SemanticType::Future(Box::new(return_type));
                }

                let impl_func_ty = SemanticType::Function {
                    type_parameters: Vec::new(),
                    params,
                    return_type: Box::new(return_type),
                };

                let mut env = HashMap::new();
                env.insert("Self".to_string(), target_ty.clone());
                for (tp, arg) in trait_type_params.iter().zip(i.trait_arguments.iter()) {
                    env.insert(tp.name.clone(), self.resolve_type(arg));
                }
                let mut expected_ty = trait_ty.substitute(&env);
                expected_ty = self.normalize_type(expected_ty, method.span);

                let is_str_type = |t: &SemanticType| {
                    *t == SemanticType::String
                        || matches!(t, SemanticType::Struct(n) if n == "String" || n.ends_with(".String"))
                };
                let is_sig_compatible = if impl_func_ty == expected_ty {
                    true
                } else if let (
                    SemanticType::Function {
                        params: p1,
                        return_type: r1,
                        ..
                    },
                    SemanticType::Function {
                        params: p2,
                        return_type: r2,
                        ..
                    },
                ) = (&impl_func_ty, &expected_ty)
                {
                    p1.len() == p2.len()
                        && p1
                            .iter()
                            .zip(p2.iter())
                            .all(|(a, b)| a == b || (is_str_type(a) && is_str_type(b)))
                        && (r1 == r2 || (is_str_type(r1) && is_str_type(r2)))
                } else {
                    false
                };

                if !is_sig_compatible {
                    self.report_error(
                        SemanticErrorKind::SignatureMismatch {
                            method_name: method.name.to_string(),
                            expected: expected_ty.to_string(),
                            found: impl_func_ty.to_string(),
                        },
                        method.span,
                    );
                }
            } else {
                // Not in trait - we could report an error if we had one for extra methods
            }

            self.symbol_table.enter_scope();

            if method.takes_self {
                self.symbol_table.declare(
                    "self".to_string(),
                    Symbol::Variable {
                        name: "self".to_string(),
                        ty: target_ty.clone(),
                        is_const: true,
                        is_pub: false,
                        immut_let_line: None,
                    },
                );
            }

            for param in &method.parameters {
                let ty = self.resolve_type(&param.ty);
                self.symbol_table.declare(
                    param.name.to_string(),
                    Symbol::Variable {
                        name: param.name.to_string(),
                        ty,
                        is_const: false,
                        is_pub: false,
                        immut_let_line: None,
                    },
                );
            }

            let expected_return = method
                .return_type
                .as_ref()
                .map(|rt| self.resolve_type(rt))
                .unwrap_or(SemanticType::Void);
            let prev_return = self.current_return_type.clone();
            self.current_return_type = Some(expected_return);
            let prev_is_async = self.is_async_context;
            self.is_async_context = method.is_async;

            self.current_context = format!(
                "impl_{}_for_{}_{}",
                i.trait_name,
                target_ty.mangle_type_name(),
                method.name
            );
            self.visit_block(&method.body);
            self.current_context = String::new();
            if let Some(rt) = &self.current_return_type {
                if *rt != SemanticType::Void
                    && *rt != SemanticType::Unknown
                    && !function_body_returns(&method.body)
                {
                    self.report_error(SemanticErrorKind::MissingReturn, method.span);
                }
            }

            self.current_return_type = prev_return;
            self.is_async_context = prev_is_async;

            self.symbol_table.exit_scope();
        }

        // Verify all non-default methods are implemented
        for (name, (_method_ty, has_default)) in &expected_methods {
            if !seen_methods.contains(name.as_str()) {
                if !*has_default {
                    self.report_error(
                        SemanticErrorKind::MissingTraitMethod {
                            trait_name: i.trait_name.to_string(),
                            method_name: name.clone(),
                        },
                        i.span,
                    );
                } else {
                    // Type-check the default method body for this specific impl target
                    let trait_decl = self.trait_templates.get(&trait_fqn);
                    if let Some(t_decl) = trait_decl {
                        if let Some(default_method) = t_decl
                            .methods
                            .iter()
                            .find(|m| m.name == *name && m.body.is_some())
                        {
                            let body = default_method.body.as_ref().unwrap();

                            self.symbol_table.enter_scope();
                            self.current_context = format!(
                                "impl_{}_for_{}_{}",
                                i.trait_name,
                                target_ty.mangle_type_name(),
                                name
                            );

                            if default_method.takes_self {
                                self.symbol_table.declare(
                                    "self".to_string(),
                                    Symbol::Variable {
                                        name: "self".to_string(),
                                        ty: target_ty.clone(),
                                        is_const: true,
                                        is_pub: false,
                                        immut_let_line: None,
                                    },
                                );
                            }

                            for param in &default_method.parameters {
                                let param_ty = self.resolve_type(&param.ty);
                                self.symbol_table.declare(
                                    param.name.to_string(),
                                    Symbol::Variable {
                                        name: param.name.to_string(),
                                        ty: param_ty,
                                        is_const: false,
                                        is_pub: false,
                                        immut_let_line: None,
                                    },
                                );
                            }
                            let ret_ty = default_method
                                .return_type
                                .as_ref()
                                .map(|rt| self.resolve_type(rt))
                                .unwrap_or(SemanticType::Void);
                            let old_return = self.current_return_type.take();
                            self.current_return_type = Some(ret_ty);
                            let prev_is_async = self.is_async_context;
                            self.is_async_context = default_method.is_async;

                            self.visit_block(body);

                            self.current_return_type = old_return;
                            self.is_async_context = prev_is_async;
                            self.symbol_table.exit_scope();
                            self.current_context = String::new();
                        }
                    }
                }
            }
        }

        // Impl is already registered in Pass 1
    }

    fn visit_if(&mut self, i: &'a IfStatement<'a>) {
        let cond_ty = self.visit_expression(&i.condition);
        if cond_ty != SemanticType::Bool && cond_ty != SemanticType::Unknown {
            self.report_error(
                SemanticErrorKind::TypeMismatch {
                    expected: "bool".to_string(),
                    found: cond_ty.to_string(),
                },
                i.condition.span(),
            );
        }

        self.symbol_table.enter_scope();
        self.visit_block(&i.then_branch);
        self.symbol_table.exit_scope();

        if let Some(else_b) = &i.else_branch {
            self.symbol_table.enter_scope();
            self.visit_statement(else_b);
            self.symbol_table.exit_scope();
        }
    }

    fn visit_while(&mut self, w: &'a WhileStatement<'a>) {
        let cond_ty = self.visit_expression(&w.condition);
        if cond_ty != SemanticType::Bool && cond_ty != SemanticType::Unknown {
            self.report_error(
                SemanticErrorKind::TypeMismatch {
                    expected: "bool".to_string(),
                    found: cond_ty.to_string(),
                },
                w.condition.span(),
            );
        }

        self.symbol_table.enter_scope();
        self.visit_block(&w.body);
        self.symbol_table.exit_scope();
    }

    fn visit_for(&mut self, f: &'a ForStatement<'a>) {
        self.symbol_table.enter_scope();

        if let Some(init) = &f.initializer {
            self.visit_statement(init);
        }

        if let Some(cond) = &f.condition {
            let cond_ty = self.visit_expression(cond);
            if cond_ty != SemanticType::Bool && cond_ty != SemanticType::Unknown {
                self.report_error(
                    SemanticErrorKind::TypeMismatch {
                        expected: "bool".to_string(),
                        found: cond_ty.to_string(),
                    },
                    cond.span(),
                );
            }
        }

        if let Some(inc) = &f.increment {
            self.visit_expression(inc);
        }

        self.visit_block(&f.body);
        self.symbol_table.exit_scope();
    }

    /// Every `><a.b` / `><a.b::{sym}` must name a module of the program, and `sym` a `pub` item of it
    fn check_import_targets(&mut self, program: &Program) {
        let module_name = |block: &ModuleBlock| {
            block
                .decl
                .as_ref()
                .map(|d| d.name.join("."))
                .unwrap_or_else(|| "main".to_string())
        };
        // module -> top-level item -> is pub (a name declared twice is pub when any declaration is)
        let mut items: HashMap<String, HashMap<String, bool>> = HashMap::new();
        for block in &program.modules {
            let entry = items.entry(module_name(block)).or_default();
            for stmt in &block.statements {
                let (name, is_pub) = match stmt {
                    Statement::Function(f) => (f.name, f.pub_span.is_some()),
                    Statement::VariableDeclaration(v) => (v.name, v.pub_span.is_some()),
                    Statement::ConstantDeclaration(c) => (c.name, c.pub_span.is_some()),
                    Statement::StructDeclaration(d) => (d.name, d.pub_span.is_some()),
                    Statement::EnumDeclaration(d) => (d.name, d.pub_span.is_some()),
                    Statement::TypeAliasDeclaration(d) => (d.name, d.pub_span.is_some()),
                    Statement::TraitDeclaration(d) => (d.name, d.pub_span.is_some()),
                    _ => continue,
                };
                *entry.entry(name.to_string()).or_insert(false) |= is_pub;
            }
        }
        for block in &program.modules {
            let importer = module_name(block);
            for import in &block.imports {
                let full = import.path.join(".");
                if items.contains_key(&full) {
                    continue;
                }
                let n = import.path.len();
                let parent = import.path[..n.saturating_sub(1)].join(".");
                let message = match (n >= 2).then(|| items.get(&parent)).flatten() {
                    Some(module_items) => match module_items.get(import.path[n - 1]) {
                        // compiler built-ins (`outln`, `len`, ...) are imported by name from the std module
                        // that documents them, and `drop` from `core` (its trait method), without a declaration
                        // there: any declaration of the name elsewhere, or a built-in, is enough
                        None if self
                            .symbol_table
                            .lookup_global(import.path[n - 1])
                            .is_some()
                            || items.values().any(|m| m.contains_key(import.path[n - 1])) =>
                        {
                            continue
                        }
                        None => {
                            format!("Module '{}' has no symbol '{}'", parent, import.path[n - 1])
                        }
                        Some(false) if parent != importer => format!(
                            "Cannot import private symbol '{}' from module '{}'",
                            import.path[n - 1],
                            parent
                        ),
                        Some(_) => continue,
                    },
                    None if n >= 2 => format!(
                        "Unresolved import '{}': no module '{}' or '{}'",
                        full, full, parent
                    ),
                    None => format!("Unresolved import '{}': no module '{}'", full, full),
                };
                self.errors.push(SemanticError::new(
                    SemanticErrorKind::Custom(message),
                    import.span,
                ));
            }
        }
    }

    fn visit_return(&mut self, r: &ReturnStatement) {
        let value_ty = if let Some(expr) = &r.value {
            self.visit_expression_ctx(expr, self.current_return_type.clone().as_ref())
        } else {
            SemanticType::Void
        };

        // Slice Lifetime Safety Check:
        if let Some(expr) = &r.value {
            let is_slice_ret = matches!(&value_ty, SemanticType::GenericInstance { base_name, .. } if base_name == "Slice" || base_name.ends_with(".Slice") || base_name.ends_with("_mem.Slice"))
                || matches!(&value_ty, SemanticType::Struct(sname) if sname == "StrSlice" || sname.ends_with(".StrSlice") || sname == "ByteSlice" || sname.ends_with(".ByteSlice"))
                || matches!(&value_ty, SemanticType::Reference { .. });
            if is_slice_ret {
                match self.determine_expression_origin(expr) {
                    BorrowOrigin::Local(source_name) => {
                        self.report_error(
                            SemanticErrorKind::LifetimeViolation(format!(
                                "Cannot return a slice referencing local allocation '{}'; slice would outlive local allocation",
                                source_name
                            )),
                            r.span,
                        );
                    }
                    BorrowOrigin::Temporary(desc) => {
                        self.report_error(
                            SemanticErrorKind::LifetimeViolation(format!(
                                "Cannot return a slice referencing temporary allocation '{}'; slice would outlive local allocation",
                                desc
                            )),
                            r.span,
                        );
                    }
                    BorrowOrigin::Parameter(_) | BorrowOrigin::Static => {
                        // Valid: parameter lifetime and static lifetime can safely be returned from function scope
                    }
                }
            }
        }

        if let Some(expected_rt) = &self.current_return_type {
            if value_ty != *expected_rt
                && value_ty != SemanticType::Unknown
                && *expected_rt != SemanticType::Unknown
                && !same_type_up_to_std_module(&value_ty, expected_rt)
            {
                // Allow implicit numeric promotion (float -> int coercion, int -> float promotion)
                let is_numeric_coercion = expected_rt.is_numeric() && value_ty.is_numeric();
                let is_mem_read_to_val = value_ty == SemanticType::Int
                    && (matches!(expected_rt, SemanticType::Struct(_))
                        || matches!(expected_rt, SemanticType::GenericInstance { .. })
                        || matches!(expected_rt, SemanticType::TypeParameter(_)));
                let is_string_coercion = (value_ty == SemanticType::String
                    && match expected_rt {
                        SemanticType::Struct(name) => {
                            name.ends_with("StrSlice") || name.ends_with("String")
                        }
                        _ => false,
                    })
                    || (*expected_rt == SemanticType::String
                        && match &value_ty {
                            SemanticType::Struct(name) => {
                                name.ends_with("StrSlice") || name.ends_with("String")
                            }
                            _ => false,
                        });
                if !is_numeric_coercion && !is_mem_read_to_val && !is_string_coercion {
                    self.report_error(
                        SemanticErrorKind::InvalidReturnType {
                            expected: expected_rt.to_string(),
                            found: value_ty.to_string(),
                        },
                        r.span,
                    );
                }
            }
        } else {
            // Return statement outside of a function
            self.report_error(
                SemanticErrorKind::InvalidReturnType {
                    expected: "none (not in function)".to_string(),
                    found: value_ty.to_string(),
                },
                r.span,
            );
        }
    }

    /// Types whose value owns a heap buffer that dies with the binding (String, Vec, HashMap, Deque)
    fn is_owned_buffer_type(ty: &SemanticType) -> bool {
        let is = |name: &str, want: &str| name == want || name.ends_with(&format!(".{}", want));
        match ty {
            SemanticType::Struct(name) => is(name, "String"),
            SemanticType::GenericInstance { base_name, .. } => {
                is(base_name, "Vec") || is(base_name, "HashMap") || is(base_name, "Deque")
            }
            _ => false,
        }
    }

    fn determine_expression_origin(&self, expr: &Expression) -> BorrowOrigin {
        match expr {
            Expression::Literal(Literal::String(..)) => BorrowOrigin::Static,
            Expression::Literal(_) => BorrowOrigin::Static,
            Expression::Identifier(id) => {
                if self.current_function_params.contains(id.name) {
                    BorrowOrigin::Parameter(id.name.to_string())
                } else if self.global_variables.contains_key(id.name) {
                    BorrowOrigin::Static
                } else if let Some(orig) = self.borrow_origins.get(id.name) {
                    orig.clone()
                } else {
                    BorrowOrigin::Local(id.name.to_string())
                }
            }
            Expression::StructConstruction(c) => {
                // For slice struct constructions (e.g. StrSlice { ptr, len }, ByteSlice { ptr, len }),
                // trace the origin of the pointer field!
                for field in &c.fields {
                    if field.name == "ptr" || field.name == "data" || field.name == "buf" {
                        return self.determine_expression_origin(&field.value);
                    }
                }
                let mut has_local = None;
                for field in &c.fields {
                    match self.determine_expression_origin(&field.value) {
                        BorrowOrigin::Local(l) => {
                            has_local = Some(BorrowOrigin::Local(l));
                            break;
                        }
                        BorrowOrigin::Temporary(t) => {
                            has_local = Some(BorrowOrigin::Temporary(t));
                            break;
                        }
                        _ => {}
                    }
                }
                has_local.unwrap_or(BorrowOrigin::Static)
            }
            Expression::Binary(b) => {
                let left_orig = self.determine_expression_origin(&b.left);
                if left_orig != BorrowOrigin::Static {
                    left_orig
                } else {
                    self.determine_expression_origin(&b.right)
                }
            }
            Expression::FunctionCall(c) => {
                if let Expression::MemberAccess(m) = &*c.callee {
                    if m.member == "as_slice"
                        || m.member == "subslice"
                        || m.member == "asstr"
                        || m.member == "slicestr"
                        || m.member == "slice"
                        || m.member == "asbytes"
                        || m.member == "subslicestr"
                        || m.member == "slicebytes"
                    {
                        return self.determine_expression_origin(&m.object);
                    }
                } else if let Expression::Identifier(id) = &*c.callee {
                    let name = id.name;
                    let base_fn = name.rsplit('.').next().unwrap_or(name);
                    if base_fn == "fromcstringview" {
                        return BorrowOrigin::Static;
                    }
                    if base_fn == "vec_new"
                        || base_fn == "vec_with_capacity"
                        || base_fn == "vecnew"
                        || base_fn == "veccap"
                        || base_fn == "stringfrom"
                        || base_fn == "stringnew"
                        || base_fn == "stringwithcap"
                        || base_fn == "fromcstring"
                    {
                        return BorrowOrigin::Temporary("temporary allocation".to_string());
                    }
                    for arg in &c.arguments {
                        let arg_orig = self.determine_expression_origin(arg);
                        if arg_orig != BorrowOrigin::Static {
                            return arg_orig;
                        }
                    }
                    return BorrowOrigin::Static;
                }
                BorrowOrigin::Static
            }
            Expression::Index(idx) => self.determine_expression_origin(&idx.left),
            Expression::MemberAccess(m) => self.determine_expression_origin(&m.object),
            Expression::Unary(u) => self.determine_expression_origin(&u.right),
            Expression::Try(t) => self.determine_expression_origin(&t.expr),
            _ => BorrowOrigin::Static,
        }
    }

    fn visit_block(&mut self, block: &'a Block<'a>) {
        for stmt in &block.statements {
            self.visit_statement(stmt);
        }
    }

    // ── Expression Visitors ────────────────────────────────────────────────

    fn visit_expression(&mut self, expr: &Expression) -> SemanticType {
        self.visit_expression_ctx(expr, None)
    }

    fn visit_expression_ctx(
        &mut self,
        expr: &Expression,
        expected: Option<&SemanticType>,
    ) -> SemanticType {
        let ty = match expr {
            Expression::Literal(l) => self.visit_literal(l),
            Expression::Identifier(i) => self.visit_identifier(i),
            Expression::Binary(b) => self.visit_binary(b),
            Expression::Unary(u) => self.visit_unary(u),
            Expression::FunctionCall(c) => self.visit_function_call(c, expected),
            Expression::Assignment(a) => self.visit_assignment(a),
            Expression::MemberAccess(m) => self.visit_member_access(m),
            Expression::Index(i) => self.visit_index(i),
            Expression::Range(r) => self.visit_range(r),
            Expression::StructConstruction(c) => self.visit_struct_construction(c, expected),
            Expression::EnumConstruction(c) => self.visit_enum_construction(c, expected),
            Expression::Match(m) => self.visit_match_expression(m, expected),
            Expression::Await(a) => self.visit_await(a),
            Expression::Format(f) => self.visit_format(f),
            Expression::Try(t) => self.visit_try(t),
            Expression::Block(b) => {
                // SAFETY: every expression the analyzer visits is part of the program AST, which lives
                // for 'a; visit_block needs the 'a reference that expression visitors do not carry
                let block: &'a Block<'a> = unsafe { std::mem::transmute(&b.block) };
                self.symbol_table.enter_scope();
                self.visit_block(block);
                self.symbol_table.exit_scope();
                SemanticType::Void
            }
        };
        self.model
            .expr_types
            .insert((expr.span(), self.current_context.clone()), ty.clone());
        ty
    }

    fn visit_try(&mut self, t: &salivo_frontend::ast::TryExpression) -> SemanticType {
        let inner_ty = self.visit_expression(&t.expr);
        match &inner_ty {
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } => {
                if (base_name.ends_with("Result") || base_name.ends_with("Option"))
                    && !type_args.is_empty()
                {
                    type_args[0].clone()
                } else {
                    inner_ty
                }
            }
            SemanticType::Struct(name) if name.ends_with("Result") || name.ends_with("Option") => {
                SemanticType::Int
            }
            _ => inner_ty,
        }
    }

    fn visit_format(&mut self, f: &salivo_frontend::ast::FormatExpression) -> SemanticType {
        for seg in &f.segments {
            match seg {
                salivo_frontend::ast::FormatSegment::Literal(_) => {}
                salivo_frontend::ast::FormatSegment::Expression(e)
                | salivo_frontend::ast::FormatSegment::DebugExpression(e) => {
                    let ty = self.visit_expression_ctx(e, None);
                    if ty == SemanticType::Unknown {
                        continue;
                    }
                    let trait_name = match seg {
                        salivo_frontend::ast::FormatSegment::DebugExpression(_) => "Debug",
                        _ => "Display",
                    };
                    if let Some(target) = self.resolve_trait_implementation(&ty, trait_name) {
                        self.model.formatters.insert(e.span(), target);
                    } else {
                        self.errors.push(SemanticError {
                            kind: SemanticErrorKind::Custom(format!(
                                "Type '{}' does not implement the '{}' trait required for formatting",
                                ty.mangle_type_name(),
                                trait_name
                            )),
                            span: e.span(),
                        });
                    }
                }
            }
        }
        SemanticType::String
    }

    fn visit_literal(&mut self, l: &Literal) -> SemanticType {
        match l {
            Literal::Integer(_, _) => SemanticType::Int,
            Literal::Float(_, _) => SemanticType::Float,
            Literal::Boolean(_, _) => SemanticType::Bool,
            Literal::Character(_, _) => SemanticType::Char,
            Literal::String(_, _) => SemanticType::String,
        }
    }

    fn resolve_symbol(&self, name: &str) -> Option<Symbol> {
        self._resolve_symbol_internal(name)
    }

    fn _resolve_symbol_internal(&self, name: &str) -> Option<Symbol> {
        if name.contains("::") {
            let parts: Vec<&str> = name.split("::").collect();
            if parts.len() == 2 {
                if let Some(enum_sym) = self.resolve_symbol(parts[0]) {
                    if let Symbol::Enum {
                        name: enum_name, ..
                    } = enum_sym
                    {
                        return Some(Symbol::Variable {
                            name: format!("{}.{}", enum_name, parts[1]),
                            ty: SemanticType::Enum(enum_name),
                            is_const: true,
                            is_pub: true,
                            immut_let_line: None,
                        });
                    }
                }
            }
        }

        // 1. Local scope lookup (shadows globals and templates)
        if let Some(symbol) = self.symbol_table.lookup_local(name) {
            return Some(symbol.clone());
        }

        // 2. Current module global lookup (shadows external globals and stdlib)
        let mod_prefixed = format!("{}.{}", self.current_module_name, name);
        if let Some(symbol) = self
            .symbol_table
            .lookup_global(&mod_prefixed)
            .cloned()
            .or_else(|| self.model.types.get(&mod_prefixed).cloned())
            .or_else(|| self.symbol_from_templates(&mod_prefixed))
        {
            return Some(symbol);
        }

        // 3. Import alias lookup for specific symbols
        if let Some(full_path) = self.current_module_imports.get(name) {
            if let Some(symbol) = self
                .symbol_table
                .lookup_global(full_path)
                .cloned()
                .or_else(|| self.model.types.get(full_path).cloned())
                .or_else(|| self.symbol_from_templates(full_path))
            {
                return Some(symbol);
            }
            if let Some(symbol) = self.symbol_table.lookup(full_path) {
                return Some(symbol.clone());
            }
            if full_path.contains('.') {
                let parts: Vec<&str> = full_path.rsplitn(2, '.').collect();
                if parts.len() == 2 {
                    let short_name = parts[0];
                    if short_name.chars().next().is_some_and(|c| c.is_uppercase()) {
                        return Some(Symbol::Enum {
                            name: full_path.clone(),
                            type_parameters: Vec::new(),
                            variants: HashMap::new(),
                            is_pub: true,
                        });
                    }
                }
            }
        }

        // 4. Direct global lookup for fully-qualified names
        if let Some(symbol) = self
            .symbol_table
            .lookup_global(name)
            .cloned()
            .or_else(|| self.model.types.get(name).cloned())
            .or_else(|| self.symbol_from_templates(name))
        {
            return Some(symbol);
        }

        // 5. Prelude global lookup
        let prelude_prefixed = format!("salivo.std.prelude.{}", name);
        if let Some(symbol) = self
            .symbol_table
            .lookup_global(&prelude_prefixed)
            .cloned()
            .or_else(|| self.model.types.get(&prelude_prefixed).cloned())
            .or_else(|| self.symbol_from_templates(&prelude_prefixed))
        {
            return Some(symbol);
        }

        // 5. Standard library module fallbacks
        for std_mod in &[
            "salivo.std.core",
            "salivo.std.mem",
            "salivo.std.string",
            "salivo.std.strings",
            "salivo.std.collections",
            "salivo.std.io",
            "salivo.std.fs",
            "salivo.std.net",
            "salivo.std.time",
            "salivo.std.math",
            "salivo.std.crypto",
            "salivo.std.thread",
            "salivo.std.task",
            "salivo.std.sync",
            "salivo.std.convert",
            "salivo.std.option",
            "salivo.std.result",
            "salivo.std.iter",
            "salivo.std.process",
            "salivo.std.random",
            "salivo.std.hash",
        ] {
            let std_prefixed = format!("{}.{}", std_mod, name);
            if let Some(symbol) = self
                .symbol_table
                .lookup_global(&std_prefixed)
                .cloned()
                .or_else(|| self.model.types.get(&std_prefixed).cloned())
                .or_else(|| self.symbol_from_templates(&std_prefixed))
            {
                return Some(symbol);
            }
        }

        if let Some(symbol) = self
            .model
            .types
            .get(name)
            .cloned()
            .or_else(|| self.symbol_from_templates(name))
        {
            return Some(symbol);
        }

        None
    }

    fn resolve_type_read_only(&self, ast_ty: &Type, local_type_params: &[String]) -> SemanticType {
        let name = ast_ty.name;
        let base_ty = if local_type_params.iter().any(|tp| tp == name) {
            SemanticType::TypeParameter(name.to_string())
        } else {
            match name {
                "int" => SemanticType::Int,
                "float" => SemanticType::Float,
                "bool" => SemanticType::Bool,
                "string" | "String" => SemanticType::String,
                "char" => SemanticType::Char,
                "void" => SemanticType::Void,
                "&" | "&mut" => {
                    if let Some(inner) = ast_ty.type_arguments.first() {
                        SemanticType::Reference {
                            target: Box::new(self.resolve_type_read_only(inner, local_type_params)),
                            is_mut: name == "&mut",
                        }
                    } else {
                        SemanticType::Unknown
                    }
                }
                "Slice" => {
                    if let Some(inner) = ast_ty.type_arguments.first() {
                        SemanticType::GenericInstance {
                            base_name: "Slice".to_string(),
                            type_args: vec![self.resolve_type_read_only(inner, local_type_params)],
                        }
                    } else {
                        SemanticType::Unknown
                    }
                }
                _ => {
                    if let Some(tp) = self.type_env.get(name) {
                        tp.clone()
                    } else if !ast_ty.type_arguments.is_empty() {
                        let mut args = Vec::new();
                        for a in &ast_ty.type_arguments {
                            args.push(self.resolve_type_read_only(a, local_type_params));
                        }
                        let base_name = if let Some(symbol) = self.resolve_symbol(name) {
                            match symbol {
                                Symbol::Struct { name: ref n, .. }
                                | Symbol::Enum { name: ref n, .. } => n.clone(),
                                _ => name.to_string(),
                            }
                        } else {
                            name.to_string()
                        };
                        SemanticType::GenericInstance {
                            base_name,
                            type_args: args,
                        }
                    } else {
                        let struct_name = if let Some(symbol) = self.resolve_symbol(name) {
                            match symbol {
                                Symbol::Struct { name: ref n, .. }
                                | Symbol::Enum { name: ref n, .. } => n.clone(),
                                _ => name.to_string(),
                            }
                        } else {
                            name.to_string()
                        };
                        SemanticType::Struct(struct_name)
                    }
                }
            }
        };

        if let Some(assoc_name) = ast_ty.associated_name {
            SemanticType::AssociatedType {
                base_type: Box::new(base_ty),
                assoc_name: assoc_name.to_string(),
            }
        } else {
            base_ty
        }
    }

    fn symbol_from_templates(&self, name: &str) -> Option<Symbol> {
        if let Some(func_decl) = self.function_templates.get(name).copied() {
            let tp_names: Vec<String> = func_decl
                .type_parameters
                .iter()
                .map(|tp| tp.name.to_string())
                .collect();
            let type_params: Vec<crate::types::GenericParameterConstraint> = func_decl
                .type_parameters
                .iter()
                .map(|tp| crate::types::GenericParameterConstraint {
                    name: tp.name.to_string(),
                    constraints: tp
                        .constraints
                        .iter()
                        .map(|c| crate::types::Constraint {
                            name: c.to_string(),
                        })
                        .collect(),
                })
                .collect();
            let params: Vec<SemanticType> = func_decl
                .parameters
                .iter()
                .map(|p| self.resolve_type_read_only(&p.ty, &tp_names))
                .collect();
            let return_type = func_decl
                .return_type
                .as_ref()
                .map(|rt| self.resolve_type_read_only(rt, &tp_names))
                .unwrap_or(SemanticType::Void);
            return Some(Symbol::Function {
                name: name.to_string(),
                type_parameters: type_params,
                params,
                return_type,
                is_pub: func_decl.pub_span.is_some(),
            });
        }
        if let Some(s) = self.struct_templates.get(name).copied() {
            let type_params: Vec<crate::types::GenericParameterConstraint> = s
                .type_parameters
                .iter()
                .map(|tp| crate::types::GenericParameterConstraint {
                    name: tp.name.to_string(),
                    constraints: tp
                        .constraints
                        .iter()
                        .map(|c| crate::types::Constraint {
                            name: c.to_string(),
                        })
                        .collect(),
                })
                .collect();
            return Some(Symbol::Struct {
                name: name.to_string(),
                type_parameters: type_params,
                fields: crate::symbol_table::FieldMap::new(),
                is_pub: s.pub_span.is_some(),
            });
        }
        if let Some(e) = self.enum_templates.get(name).copied() {
            let type_params: Vec<crate::types::GenericParameterConstraint> = e
                .type_parameters
                .iter()
                .map(|tp| crate::types::GenericParameterConstraint {
                    name: tp.name.to_string(),
                    constraints: tp
                        .constraints
                        .iter()
                        .map(|c| crate::types::Constraint {
                            name: c.to_string(),
                        })
                        .collect(),
                })
                .collect();
            return Some(Symbol::Enum {
                name: name.to_string(),
                type_parameters: type_params,
                variants: HashMap::new(),
                is_pub: e.pub_span.is_some(),
            });
        }
        if let Some(t) = self.trait_templates.get(name).copied() {
            let tp_names: Vec<String> = t
                .type_parameters
                .iter()
                .map(|tp| tp.name.to_string())
                .collect();
            let type_params: Vec<crate::types::GenericParameterConstraint> = t
                .type_parameters
                .iter()
                .map(|tp| crate::types::GenericParameterConstraint {
                    name: tp.name.to_string(),
                    constraints: tp
                        .constraints
                        .iter()
                        .map(|c| crate::types::Constraint {
                            name: c.to_string(),
                        })
                        .collect(),
                })
                .collect();
            let mut methods = HashMap::new();
            for m in &t.methods {
                let mut params = Vec::new();
                if m.takes_self {
                    params.push(SemanticType::Unknown);
                }
                for p in &m.parameters {
                    params.push(self.resolve_type_read_only(&p.ty, &tp_names));
                }
                let return_type = m
                    .return_type
                    .as_ref()
                    .map(|rt| self.resolve_type_read_only(rt, &tp_names))
                    .unwrap_or(SemanticType::Void);
                let func_ty = SemanticType::Function {
                    type_parameters: Vec::new(),
                    params,
                    return_type: Box::new(return_type),
                };
                methods.insert(m.name.to_string(), (func_ty, m.body.is_some()));
            }
            return Some(Symbol::Trait {
                name: name.to_string(),
                type_parameters: type_params,
                associated_types: t.associated_types.iter().map(|a| a.to_string()).collect(),
                methods,
            });
        }
        None
    }

    /// Resolve a public module path to the canonical declared name.
    fn resolve_module_name(&self, module_name: &str) -> String {
        if self.model.modules.contains(module_name) {
            return module_name.to_string();
        }

        if let Some(canonical) = self.current_module_imports.get(module_name) {
            return canonical.clone();
        }

        let std_canonical = format!("salivo.std.{}", module_name);
        if self.model.modules.contains(&std_canonical) {
            return std_canonical;
        }

        module_name.to_string()
    }

    fn visit_identifier(&mut self, i: &Identifier) -> SemanticType {
        if let Some(symbol) = self.resolve_symbol(i.name) {
            self.model
                .resolved_symbols
                .insert((i.span, self.current_context.clone()), symbol.clone());
            symbol.get_type()
        } else if let Some(full_mod) = self.current_module_imports.get(i.name) {
            if let Some(sym) = self.resolve_symbol(full_mod) {
                self.model
                    .resolved_symbols
                    .insert((i.span, self.current_context.clone()), sym.clone());
                sym.get_type()
            } else {
                let mapped = self.resolve_module_name(full_mod);
                if self.model.modules.contains(full_mod)
                    || self.model.modules.contains(&mapped)
                    || self
                        .model
                        .modules
                        .iter()
                        .any(|m| m.starts_with(&format!("{}.", mapped)))
                {
                    SemanticType::Module(mapped)
                } else {
                    self.report_error(
                        SemanticErrorKind::UndeclaredVariable(i.name.to_string()),
                        i.span,
                    );
                    SemanticType::Unknown
                }
            }
        } else {
            let mapped_name = self.resolve_module_name(i.name);
            if self.model.modules.contains(i.name)
                || self.model.modules.contains(&mapped_name)
                || i.name == "salivo"
                || i.name.starts_with("bootstrap_")
                || self.model.modules.iter().any(|m| {
                    m.starts_with(&format!("{}.", i.name))
                        || m.starts_with(&format!("{}.", mapped_name))
                })
            {
                SemanticType::Module(mapped_name)
            } else {
                self.report_error(
                    SemanticErrorKind::UndeclaredVariable(i.name.to_string()),
                    i.span,
                );
                SemanticType::Unknown
            }
        }
    }

    fn visit_binary(&mut self, b: &BinaryExpression) -> SemanticType {
        let left_ty = self.visit_expression(&b.left);
        let right_ty = self.visit_expression(&b.right);

        if left_ty == SemanticType::Unknown || right_ty == SemanticType::Unknown {
            return SemanticType::Unknown;
        }

        let (trait_name, method_name) = match b.operator {
            BinaryOperator::Add => ("Add", "add"),
            BinaryOperator::Sub => ("Sub", "sub"),
            BinaryOperator::Mul => ("Mul", "mul"),
            BinaryOperator::Div => ("Div", "div"),
            BinaryOperator::Mod => ("Rem", "rem"),
            BinaryOperator::Equal => ("PartialEq", "eq"),
            BinaryOperator::NotEqual => ("PartialEq", "eq"), // NotEqual is !(a.eq(b)), so it calls eq
            BinaryOperator::Greater => ("PartialOrd", "gt"),
            BinaryOperator::Less => ("PartialOrd", "lt"),
            BinaryOperator::GreaterEqual => ("PartialOrd", "ge"),
            BinaryOperator::LessEqual => ("PartialOrd", "le"),
            BinaryOperator::BitOr => ("BitOr", "bitor"),
            BinaryOperator::BitXor => ("BitXor", "bitxor"),
            BinaryOperator::BitAnd => ("BitAnd", "bitand"),
            BinaryOperator::Shl => ("Shl", "shl"),
            BinaryOperator::Shr => ("Shr", "shr"),
            BinaryOperator::And | BinaryOperator::Or => {
                if left_ty == SemanticType::Bool && right_ty == SemanticType::Bool {
                    return SemanticType::Bool;
                } else {
                    self.report_error(
                        SemanticErrorKind::InvalidBinaryOperation {
                            op: format!("{:?}", b.operator),
                            left: left_ty.to_string(),
                            right: right_ty.to_string(),
                        },
                        b.span,
                    );
                    return SemanticType::Unknown;
                }
            }
        };

        self.resolve_operator_trait(trait_name, method_name, &left_ty, Some(&right_ty), b.span)
    }

    fn resolve_operator_trait(
        &mut self,
        trait_name: &str,
        method_name: &str,
        left_ty: &SemanticType,
        right_ty: Option<&SemanticType>,
        span: Span,
    ) -> SemanticType {
        if trait_name == "PartialEq" || trait_name == "PartialOrd" {
            let is_primitive_cmp = match (left_ty, right_ty) {
                (SemanticType::Bool, Some(SemanticType::Bool)) => true,
                (SemanticType::Char, Some(SemanticType::Char)) => true,
                (SemanticType::String, Some(SemanticType::String)) => true,
                (SemanticType::Enum(e1), Some(SemanticType::Enum(e2))) => e1 == e2,
                (SemanticType::Struct(s1), Some(SemanticType::Struct(s2))) => s1 == s2,
                (
                    SemanticType::GenericInstance { base_name: b1, .. },
                    Some(SemanticType::GenericInstance { base_name: b2, .. }),
                ) => b1 == b2,
                (SemanticType::TypeParameter(t1), Some(SemanticType::TypeParameter(t2))) => {
                    t1 == t2
                }
                _ => false,
            };
            if is_primitive_cmp || left_ty.is_numeric() {
                let mangled_name = format!(
                    "impl_{}_for_{}_{}",
                    trait_name,
                    left_ty.mangle_type_name(),
                    method_name
                );
                self.model.mangled_names.insert(span, mangled_name);
                return SemanticType::Bool;
            }
        }
        if left_ty.is_numeric() {
            let matches = match right_ty {
                Some(rty) => left_ty == rty,
                None => true,
            };
            if matches {
                let mangled_name = format!(
                    "impl_{}_for_{}_{}",
                    trait_name,
                    left_ty.mangle_type_name(),
                    method_name
                );
                self.model.mangled_names.insert(span, mangled_name);
                return left_ty.clone();
            }
            // Implicit numeric promotion: int + float -> float, float + int -> float
            if let Some(rty) = right_ty {
                if rty.is_numeric() && left_ty != rty {
                    let promoted = SemanticType::Float;
                    let mangled_name = format!(
                        "impl_{}_for_{}_{}",
                        trait_name,
                        promoted.mangle_type_name(),
                        method_name
                    );
                    self.model.mangled_names.insert(span, mangled_name);
                    return promoted;
                }
            }
        }
        if trait_name == "Add" {
            if left_ty == &SemanticType::String && right_ty == Some(&SemanticType::String) {
                let mangled_name = format!(
                    "impl_{}_for_{}_{}",
                    trait_name,
                    left_ty.mangle_type_name(),
                    method_name
                );
                self.model.mangled_names.insert(span, mangled_name);
                return SemanticType::String;
            }
            if left_ty == &SemanticType::String && right_ty == Some(&SemanticType::Int) {
                self.model
                    .mangled_names
                    .insert(span, "impl_Add_for_string_int_add".to_string());
                return SemanticType::String;
            }
            if left_ty == &SemanticType::Int && right_ty == Some(&SemanticType::String) {
                self.model
                    .mangled_names
                    .insert(span, "impl_Add_for_int_string_add".to_string());
                return SemanticType::String;
            }
            if left_ty == &SemanticType::String && right_ty == Some(&SemanticType::Float) {
                self.model
                    .mangled_names
                    .insert(span, "impl_Add_for_string_float_add".to_string());
                return SemanticType::String;
            }
            if left_ty == &SemanticType::Float && right_ty == Some(&SemanticType::String) {
                self.model
                    .mangled_names
                    .insert(span, "impl_Add_for_float_string_add".to_string());
                return SemanticType::String;
            }
            if left_ty == &SemanticType::String && right_ty == Some(&SemanticType::Bool) {
                self.model
                    .mangled_names
                    .insert(span, "impl_Add_for_string_bool_add".to_string());
                return SemanticType::String;
            }
            if left_ty == &SemanticType::Bool && right_ty == Some(&SemanticType::String) {
                self.model
                    .mangled_names
                    .insert(span, "impl_Add_for_bool_string_add".to_string());
                return SemanticType::String;
            }
            let is_str_left = matches!(left_ty, SemanticType::String)
                || matches!(left_ty, SemanticType::Struct(n) if n == "String" || n == "StrSlice" || n == "salivo.std.strings.String" || n == "salivo.std.strings.StrSlice" || n == "std_strings.String" || n == "std_strings.StrSlice");
            let is_str_right = match right_ty {
                Some(SemanticType::String) => true,
                Some(SemanticType::Struct(n)) => {
                    n == "String"
                        || n == "StrSlice"
                        || n == "salivo.std.strings.String"
                        || n == "salivo.std.strings.StrSlice"
                        || n == "std_strings.String"
                        || n == "std_strings.StrSlice"
                }
                _ => false,
            };
            if is_str_left && is_str_right {
                self.model
                    .mangled_names
                    .insert(span, "impl_Add_for_string_string_add".to_string());
                return SemanticType::String;
            }
            if is_str_left {
                if let Some(rty) = right_ty {
                    if let Some(target) = self.resolve_trait_implementation(rty, "Display") {
                        let sym = match target {
                            TraitFormatterTarget::Custom(s) => s,
                            TraitFormatterTarget::DebugEscape => "rtdebugstr".to_string(),
                            TraitFormatterTarget::Primitive => "rtidentitystr".to_string(),
                        };
                        self.model
                            .mangled_names
                            .insert(span, format!("call_display_right:{}", sym));
                        return SemanticType::String;
                    } else if let Some(target) = self.resolve_trait_implementation(rty, "Debug") {
                        let sym = match target {
                            TraitFormatterTarget::Custom(s) => s,
                            TraitFormatterTarget::DebugEscape => "rtdebugstr".to_string(),
                            TraitFormatterTarget::Primitive => "rtidentitystr".to_string(),
                        };
                        self.model
                            .mangled_names
                            .insert(span, format!("call_display_right:{}", sym));
                        return SemanticType::String;
                    }
                }
            }
            if is_str_right {
                if let Some(target) = self.resolve_trait_implementation(left_ty, "Display") {
                    let sym = match target {
                        TraitFormatterTarget::Custom(s) => s,
                        TraitFormatterTarget::DebugEscape => "rtdebugstr".to_string(),
                        TraitFormatterTarget::Primitive => "rtidentitystr".to_string(),
                    };
                    self.model
                        .mangled_names
                        .insert(span, format!("call_display_left:{}", sym));
                    return SemanticType::String;
                } else if let Some(target) = self.resolve_trait_implementation(left_ty, "Debug") {
                    let sym = match target {
                        TraitFormatterTarget::Custom(s) => s,
                        TraitFormatterTarget::DebugEscape => "rtdebugstr".to_string(),
                        TraitFormatterTarget::Primitive => "rtidentitystr".to_string(),
                    };
                    self.model
                        .mangled_names
                        .insert(span, format!("call_display_left:{}", sym));
                    return SemanticType::String;
                }
            }
        }

        let registry = self.impl_registry.clone();
        for impl_decl in registry {
            if impl_decl.trait_name == trait_name {
                let target_ty = self.resolve_type(&impl_decl.target_type);
                if target_ty == *left_ty {
                    if let Some(rty) = right_ty {
                        if !impl_decl.trait_arguments.is_empty() {
                            let arg_ty = self.resolve_type(&impl_decl.trait_arguments[0]);
                            if arg_ty != *rty {
                                continue;
                            }
                        } else {
                            if target_ty != *rty {
                                continue;
                            }
                        }
                    }

                    let output_assoc_name = if trait_name == "IndexMut" {
                        None
                    } else {
                        Some("Output")
                    };
                    let mut ret_ty = SemanticType::Void;

                    if let Some(assoc) = output_assoc_name {
                        if let Some(assoc_decl) =
                            impl_decl.associated_types.iter().find(|a| a.name == assoc)
                        {
                            ret_ty = self.resolve_type(&assoc_decl.target_type);
                        } else {
                            ret_ty = SemanticType::Unknown;
                        }
                    }

                    if trait_name == "PartialEq" || trait_name == "PartialOrd" {
                        ret_ty = SemanticType::Bool;
                    }

                    if trait_name == "IndexMut" {
                        if let Some(assoc_decl) = impl_decl
                            .associated_types
                            .iter()
                            .find(|a| a.name == "Output")
                        {
                            let output_ty = self.resolve_type(&assoc_decl.target_type);
                            ret_ty = SemanticType::Reference {
                                is_mut: true,
                                target: Box::new(output_ty),
                            };
                        }
                    }

                    let mangled_name = format!(
                        "impl_{}_for_{}_{}",
                        trait_name,
                        left_ty.mangle_type_name(),
                        method_name
                    );
                    self.model.mangled_names.insert(span, mangled_name);
                    return ret_ty;
                }
            }
        }

        self.report_error(
            SemanticErrorKind::InvalidBinaryOperation {
                op: trait_name.to_string(),
                left: left_ty.to_string(),
                right: right_ty.map(|r| r.to_string()).unwrap_or_default(),
            },
            span,
        );
        SemanticType::Unknown
    }

    fn visit_unary(&mut self, u: &UnaryExpression) -> SemanticType {
        let right_ty = self.visit_expression(&u.right);

        if right_ty == SemanticType::Unknown {
            return SemanticType::Unknown;
        }

        match u.operator {
            UnaryOperator::Negate => {
                self.resolve_operator_trait("Neg", "neg", &right_ty, None, u.span)
            }
            UnaryOperator::BitNot => {
                self.resolve_operator_trait("Not", "not", &right_ty, None, u.span)
            }
            UnaryOperator::Not => {
                if right_ty == SemanticType::Bool {
                    SemanticType::Bool
                } else {
                    self.report_error(
                        SemanticErrorKind::InvalidUnaryOperation {
                            op: "!".to_string(),
                            right: right_ty.to_string(),
                        },
                        u.span,
                    );
                    SemanticType::Unknown
                }
            }
            UnaryOperator::PreIncrement
            | UnaryOperator::PreDecrement
            | UnaryOperator::PostIncrement
            | UnaryOperator::PostDecrement => {
                if right_ty.is_numeric() {
                    right_ty
                } else {
                    self.report_error(
                        SemanticErrorKind::InvalidUnaryOperation {
                            op: "++ or --".to_string(),
                            right: right_ty.to_string(),
                        },
                        u.span,
                    );
                    SemanticType::Unknown
                }
            }
        }
    }

    fn visit_range(&mut self, r: &salivo_frontend::ast::RangeExpression) -> SemanticType {
        if let Some(start) = &r.start {
            let start_ty = self.visit_expression(start);
            if start_ty != SemanticType::Int && start_ty != SemanticType::Unknown {
                self.report_error(
                    SemanticErrorKind::TypeMismatch {
                        expected: "int".to_string(),
                        found: start_ty.to_string(),
                    },
                    start.span(),
                );
            }
        }
        if let Some(end) = &r.end {
            let end_ty = self.visit_expression(end);
            if end_ty != SemanticType::Int && end_ty != SemanticType::Unknown {
                self.report_error(
                    SemanticErrorKind::TypeMismatch {
                        expected: "int".to_string(),
                        found: end_ty.to_string(),
                    },
                    end.span(),
                );
            }
        }
        SemanticType::GenericInstance {
            base_name: "Range".to_string(),
            type_args: vec![SemanticType::Int],
        }
    }

    fn visit_index(&mut self, i: &salivo_frontend::ast::IndexExpression) -> SemanticType {
        let left_ty = self.visit_expression(&i.left);
        let index_ty = self.visit_expression(&i.index);

        if left_ty == SemanticType::Unknown || index_ty == SemanticType::Unknown {
            return SemanticType::Unknown;
        }

        if let SemanticType::GenericInstance {
            base_name,
            type_args,
        } = &left_ty
        {
            let is_vec = base_name == "Vec"
                || base_name.ends_with(".Vec")
                || base_name.ends_with("_collections.Vec");
            let is_slice = base_name == "Slice"
                || base_name.ends_with(".Slice")
                || base_name.ends_with("_mem.Slice");
            if is_vec || is_slice {
                let elem_ty = type_args.first().cloned().unwrap_or(SemanticType::Unknown);
                let is_range = match &index_ty {
                    SemanticType::GenericInstance {
                        base_name: r_base, ..
                    } => {
                        r_base == "Range"
                            || r_base.ends_with(".Range")
                            || r_base.ends_with("RangeFrom")
                            || r_base.ends_with("RangeTo")
                            || r_base.ends_with("RangeFull")
                    }
                    SemanticType::Struct(s_name) => {
                        s_name == "Range"
                            || s_name.ends_with(".Range")
                            || s_name.ends_with("RangeFrom")
                            || s_name.ends_with("RangeTo")
                            || s_name.ends_with("RangeFull")
                    }
                    _ => false,
                };
                if index_ty == SemanticType::Int {
                    let fn_name = if is_vec {
                        if self.function_templates.contains_key("get")
                            || self
                                .function_templates
                                .contains_key("salivo.std.collections.get")
                        {
                            "get"
                        } else {
                            "vec_get"
                        }
                    } else {
                        if self.function_templates.contains_key("sliceget")
                            || self
                                .function_templates
                                .contains_key("salivo.std.mem.sliceget")
                        {
                            "sliceget"
                        } else {
                            "slice_get"
                        }
                    };
                    let full_fn_name = if base_name.starts_with("salivo.std.") {
                        if is_vec {
                            "salivo.std.collections.get"
                        } else {
                            "salivo.std.mem.sliceget"
                        }
                    } else if base_name.contains('.') {
                        if is_vec {
                            "std_collections.get"
                        } else {
                            "std_mem.sliceget"
                        }
                    } else {
                        fn_name
                    };
                    let mangled = if self.function_templates.contains_key(full_fn_name) {
                        self.queue_instantiation(full_fn_name, vec![elem_ty.clone()], i.span)
                    } else {
                        self.queue_instantiation(fn_name, vec![elem_ty.clone()], i.span)
                    };
                    self.model.mangled_names.insert(i.span, mangled);
                    return elem_ty;
                } else if is_range {
                    let fn_name = if is_vec {
                        if self.function_templates.contains_key("subslice")
                            || self
                                .function_templates
                                .contains_key("salivo.std.collections.subslice")
                        {
                            "subslice"
                        } else {
                            "vec_subslice"
                        }
                    } else {
                        if self.function_templates.contains_key("slicesub")
                            || self
                                .function_templates
                                .contains_key("salivo.std.mem.slicesub")
                        {
                            "slicesub"
                        } else {
                            "slice_subslice"
                        }
                    };
                    let full_fn_name = if is_vec {
                        "salivo.std.collections.subslice"
                    } else {
                        "salivo.std.mem.slicesub"
                    };
                    let mangled = if self.function_templates.contains_key(full_fn_name) {
                        self.queue_instantiation(full_fn_name, vec![elem_ty.clone()], i.span)
                    } else {
                        self.queue_instantiation(fn_name, vec![elem_ty.clone()], i.span)
                    };
                    self.model.mangled_names.insert(i.span, mangled);

                    let slice_base = if base_name.starts_with("salivo.std.") {
                        "salivo.std.mem.Slice".to_string()
                    } else {
                        "Slice".to_string()
                    };
                    let slice_ty = SemanticType::GenericInstance {
                        base_name: slice_base,
                        type_args: vec![elem_ty],
                    };
                    return slice_ty;
                }
            }
        }

        self.resolve_operator_trait("Index", "index", &left_ty, Some(&index_ty), i.span)
    }

    fn visit_function_call(
        &mut self,
        c: &FunctionCall,
        expected: Option<&SemanticType>,
    ) -> SemanticType {
        let callee_ty = self.visit_expression(&c.callee);

        if callee_ty == SemanticType::Unknown {
            return SemanticType::Unknown;
        }

        if let SemanticType::Function {
            type_parameters,
            params,
            return_type,
        } = callee_ty
        {
            // Simplified outln / out variadic handling
            let is_builtin_print = if let Expression::Identifier(id) = &*c.callee {
                id.name == "outln" || id.name == "out"
            } else {
                false
            };

            if is_builtin_print {
                for arg in &c.arguments {
                    self.visit_expression(arg);
                }
                return *return_type;
            }

            if let Expression::Identifier(id) = &*c.callee {
                // `x:str` / str(x) / intstr(x) on a float formats the float
                if (id.name == "str" || id.name == "intstr") && c.arguments.len() == 1 {
                    let errors_before = self.errors.len();
                    let arg_ty = self.visit_expression(&c.arguments[0]);
                    if arg_ty == SemanticType::Float {
                        self.model
                            .mangled_names
                            .insert(c.span, "rtfloatstr".to_string());
                        return SemanticType::String;
                    }
                    if arg_ty == SemanticType::Bool {
                        self.model
                            .mangled_names
                            .insert(c.span, "rtboolstr".to_string());
                        return SemanticType::String;
                    }
                    // the ordinary call check below visits the argument again and reports its errors
                    self.errors.truncate(errors_before);
                }
                // `f:int` on a float truncates it, `n:float` on an int converts it
                // (on a string they parse it, through the ordinary call below)
                if (id.name == "strint" || id.name == "strfloat") && c.arguments.len() == 1 {
                    let errors_before = self.errors.len();
                    let arg_ty = self.visit_expression(&c.arguments[0]);
                    if id.name == "strint" && arg_ty == SemanticType::Float {
                        self.model
                            .mangled_names
                            .insert(c.span, "rtfloattoint".to_string());
                        return SemanticType::Int;
                    }
                    if id.name == "strfloat" && arg_ty == SemanticType::Int {
                        self.model
                            .mangled_names
                            .insert(c.span, "rtinttofloat".to_string());
                        return SemanticType::Float;
                    }
                    self.errors.truncate(errors_before);
                }
                if id.name == "debug" && c.arguments.len() == 1 {
                    let arg_ty = self.visit_expression(&c.arguments[0]);
                    if let Some(target) = self.resolve_trait_implementation(&arg_ty, "Debug") {
                        let sym = match target {
                            TraitFormatterTarget::Custom(s) => s,
                            TraitFormatterTarget::DebugEscape => "rtdebugstr".to_string(),
                            TraitFormatterTarget::Primitive => "rtidentitystr".to_string(),
                        };
                        self.model.mangled_names.insert(c.span, sym);
                        return SemanticType::String;
                    } else if let Some(target) =
                        self.resolve_trait_implementation(&arg_ty, "Display")
                    {
                        let sym = match target {
                            TraitFormatterTarget::Custom(s) => s,
                            TraitFormatterTarget::DebugEscape => "rtdebugstr".to_string(),
                            TraitFormatterTarget::Primitive => "rtidentitystr".to_string(),
                        };
                        self.model.mangled_names.insert(c.span, sym);
                        return SemanticType::String;
                    }
                }
            }

            let mut env: HashMap<String, SemanticType> = HashMap::new();
            let is_method_call = if let Expression::MemberAccess(m) = &*c.callee {
                let obj_ty = self
                    .model
                    .expr_types
                    .get(&(m.object.span(), self.current_context.clone()));
                !matches!(obj_ty, Some(SemanticType::Module(_)))
            } else {
                false
            };
            let param_offset = if is_method_call { 1 } else { 0 };
            let expected_args_len = params.len().saturating_sub(param_offset);

            if is_method_call {
                if let Some(mangled) = self.model.mangled_names.get(&c.callee.span()).cloned() {
                    self.model.mangled_names.insert(c.span, mangled);
                }
            }

            if !type_parameters.is_empty() {
                if c.type_arguments.is_empty() {
                    // INFERENCE MODE
                    if let Some(expected_rt) = expected {
                        self.unify(&return_type, expected_rt, &mut env);
                    }

                    if expected_args_len != c.arguments.len() {
                        self.report_error(
                            SemanticErrorKind::WrongArgumentCount {
                                expected: expected_args_len,
                                found: c.arguments.len(),
                            },
                            c.span,
                        );
                    }

                    let mut evaluated_args = Vec::new();
                    for (i, arg) in c.arguments.iter().enumerate() {
                        let param_idx = i + param_offset;
                        let expected_arg_ty = if param_idx < params.len() {
                            let subst = params[param_idx].substitute(&env);
                            Some(self.normalize_type(subst, c.span))
                        } else {
                            None
                        };

                        let arg_ty = self.visit_expression_ctx(arg, expected_arg_ty.as_ref());
                        evaluated_args.push(arg_ty.clone());

                        if param_idx < params.len()
                            && !self.unify(&params[param_idx], &arg_ty, &mut env)
                        {
                            // Conflicting types will be handled if multiple args enforce different ones
                        }
                    }

                    let mut type_args = Vec::new();
                    let mut inferred_all = true;
                    for tp in type_parameters {
                        if let Some(inferred_ty) = env.get(&tp.name) {
                            if inferred_ty == &SemanticType::Unknown
                                || inferred_ty.contains_type_parameters()
                            {
                                inferred_all = false;
                                self.report_error(
                                    SemanticErrorKind::AmbiguousTypeInference {
                                        type_param: tp.name.clone(),
                                    },
                                    c.span,
                                );
                            } else {
                                type_args.push(inferred_ty.clone());
                            }
                        } else {
                            inferred_all = false;
                            self.report_error(
                                SemanticErrorKind::InferenceFailed {
                                    reason: format!("Could not infer type parameter '{}'", tp.name),
                                },
                                c.span,
                            );
                        }
                    }

                    if inferred_all {
                        if let Expression::Identifier(id) = &*c.callee {
                            let full_func_name = if let Some(sym) = self.resolve_symbol(id.name) {
                                match sym {
                                    Symbol::Function { name, .. } => name,
                                    _ => id.name.to_string(),
                                }
                            } else {
                                id.name.to_string()
                            };
                            let mangled_name =
                                self.queue_instantiation(&full_func_name, type_args, c.span);
                            self.model.mangled_names.insert(c.span, mangled_name);
                        }
                    }

                    for (i, arg_ty) in evaluated_args.iter().enumerate() {
                        let param_idx = i + param_offset;
                        if param_idx < params.len() {
                            let expected_ty =
                                self.normalize_type(params[param_idx].substitute(&env), c.span);
                            if arg_ty != &expected_ty
                                && *arg_ty != SemanticType::Unknown
                                && expected_ty != SemanticType::Unknown
                            {
                                let mut is_future_to_task = false;
                                if let SemanticType::Future(_) = arg_ty {
                                    if let SemanticType::Struct(name) = &expected_ty {
                                        if name == "salivo.std.task.Task" {
                                            is_future_to_task = true;
                                        }
                                    }
                                }
                                let is_string_coercion = (arg_ty == &SemanticType::String
                                    && match &expected_ty {
                                        SemanticType::Struct(name) => {
                                            name.ends_with("StrSlice") || name.ends_with("String")
                                        }
                                        _ => false,
                                    })
                                    || (expected_ty == SemanticType::String
                                        && match arg_ty {
                                            SemanticType::Struct(name) => {
                                                name.ends_with("StrSlice")
                                                    || name.ends_with("String")
                                            }
                                            _ => false,
                                        });
                                if !is_future_to_task && !is_string_coercion {
                                    self.report_error(
                                        SemanticErrorKind::TypeMismatch {
                                            expected: expected_ty.to_string(),
                                            found: arg_ty.to_string(),
                                        },
                                        c.arguments[i].span(),
                                    );
                                }
                            }
                        }
                    }

                    let mut final_ret = return_type.substitute(&env);
                    final_ret = self.normalize_type(final_ret, c.span);
                    return final_ret;
                } else if c.type_arguments.len() != type_parameters.len() {
                    self.report_error(
                        SemanticErrorKind::GenericArgumentMismatch {
                            expected: type_parameters.len(),
                            found: c.type_arguments.len(),
                        },
                        c.span,
                    );
                } else {
                    let mut type_args = Vec::new();
                    for arg in &c.type_arguments {
                        type_args.push(self.resolve_type(arg));
                    }

                    for (i, tp) in type_parameters.iter().enumerate() {
                        env.insert(tp.name.to_string(), type_args[i].clone());
                    }

                    // Queue instantiation using the centralized engine
                    let full_func_name = match &*c.callee {
                        Expression::Identifier(id) => {
                            if let Some(sym) = self.resolve_symbol(id.name) {
                                match sym {
                                    Symbol::Function { name, .. } => name,
                                    _ => id.name.to_string(),
                                }
                            } else {
                                id.name.to_string()
                            }
                        }
                        Expression::MemberAccess(m) => {
                            if let Expression::Identifier(obj_id) = &*m.object {
                                let mapped_obj = self.resolve_module_name(obj_id.name);
                                let qual = format!("{}.{}", mapped_obj, m.member);
                                if let Some(sym) = self.resolve_symbol(&qual) {
                                    match sym {
                                        Symbol::Function { name, .. } => name,
                                        _ => qual,
                                    }
                                } else {
                                    qual
                                }
                            } else {
                                m.member.to_string()
                            }
                        }
                        _ => String::new(),
                    };
                    if !full_func_name.is_empty() {
                        let mangled_name =
                            self.queue_instantiation(&full_func_name, type_args, c.span);
                        self.model.mangled_names.insert(c.span, mangled_name);
                    }
                }
            } else if !c.type_arguments.is_empty() {
                let id_name = match &*c.callee {
                    Expression::Identifier(id) => id.name,
                    _ => "",
                };
                let has_builtin_conflict = self
                    .function_templates
                    .keys()
                    .any(|k| k.ends_with(&format!(".{}", id_name)) || k == id_name);

                if has_builtin_conflict {
                    self.report_error(
                        SemanticErrorKind::Custom(format!(
                            "Local function '{}' is non-generic and shadows standard library generic function. Rename the local function or qualify the call.",
                            id_name
                        )),
                        c.span,
                    );
                } else {
                    self.report_error(
                        SemanticErrorKind::GenericArgumentMismatch {
                            expected: 0,
                            found: c.type_arguments.len(),
                        },
                        c.span,
                    );
                }
            }

            if expected_args_len != c.arguments.len() {
                self.report_error(
                    SemanticErrorKind::WrongArgumentCount {
                        expected: expected_args_len,
                        found: c.arguments.len(),
                    },
                    c.span,
                );
            }

            for (i, arg) in c.arguments.iter().enumerate() {
                let param_idx = i + param_offset;
                let expected_arg_ty = if param_idx < params.len() {
                    let subst = params[param_idx].substitute(&env);
                    Some(self.normalize_type(subst, c.span))
                } else {
                    None
                };
                let arg_ty = self.visit_expression_ctx(arg, expected_arg_ty.as_ref());
                if param_idx < params.len() {
                    let expected_ty =
                        self.normalize_type(params[param_idx].substitute(&env), c.span);
                    // both sides qualified the same way: a bare `Result<T, E>` from the caller's code
                    // names the same type as a callee module's `salivo.std.core.Result<T, E>`
                    let arg_ty = self.normalize_type(arg_ty, c.span);
                    if !same_type_up_to_std_module(&arg_ty, &expected_ty)
                        && arg_ty != SemanticType::Unknown
                        && expected_ty != SemanticType::Unknown
                    {
                        let mut is_future_to_task = false;
                        if let SemanticType::Future(_) = &arg_ty {
                            if let SemanticType::Struct(name) = &expected_ty {
                                if name == "salivo.std.task.Task" {
                                    is_future_to_task = true;
                                }
                            }
                        }
                        let is_func_to_int = matches!(arg_ty, SemanticType::Function { .. })
                            && expected_ty == SemanticType::Int;
                        let is_val_to_mem_write = expected_ty == SemanticType::Int
                            && (matches!(arg_ty, SemanticType::Struct(_))
                                || matches!(arg_ty, SemanticType::GenericInstance { .. })
                                || matches!(arg_ty, SemanticType::TypeParameter(_)));
                        let is_string_coercion = (arg_ty == SemanticType::String
                            && match &expected_ty {
                                SemanticType::Struct(name) => {
                                    name.ends_with("StrSlice") || name.ends_with("String")
                                }
                                _ => false,
                            })
                            || (expected_ty == SemanticType::String
                                && match &arg_ty {
                                    SemanticType::Struct(name) => {
                                        name.ends_with("StrSlice") || name.ends_with("String")
                                    }
                                    _ => false,
                                });
                        // rtcallfn1/rtcallfn2 pass any 64-bit value (string, handle) to a function value
                        let is_fn_value_arg = matches!(&*c.callee, Expression::Identifier(id) if id.name == "rtcallfn1" || id.name == "rtcallfn2")
                            && expected_ty == SemanticType::Int
                            && arg_ty != SemanticType::Float;
                        if !is_future_to_task
                            && !is_func_to_int
                            && !is_val_to_mem_write
                            && !is_string_coercion
                            && !is_fn_value_arg
                        {
                            self.report_error(
                                SemanticErrorKind::TypeMismatch {
                                    expected: expected_ty.to_string(),
                                    found: arg_ty.to_string(),
                                },
                                arg.span(),
                            );
                        }
                    }
                }
            }

            if type_parameters.is_empty() && !is_method_call {
                if let Expression::Identifier(id) = &*c.callee {
                    if let Some(sym) = self.resolve_symbol(id.name) {
                        if let Symbol::Function { name, .. } = sym {
                            self.model.mangled_names.insert(c.span, name);
                        }
                    }
                } else if let Expression::MemberAccess(m) = &*c.callee {
                    if let Some(SemanticType::Module(mod_name)) = self
                        .model
                        .expr_types
                        .get(&(m.object.span(), self.current_context.clone()))
                    {
                        let mapped_mod = self.resolve_module_name(mod_name);
                        let full_name = format!("{}.{}", mapped_mod, m.member);
                        self.model.mangled_names.insert(c.span, full_name);
                    }
                }
            }

            let mut final_ret = return_type.substitute(&env);
            final_ret = self.normalize_type(final_ret, c.span);
            final_ret
        } else {
            let name = match &*c.callee {
                Expression::Identifier(id) => id.name.to_string(),
                _ => "<expr>".to_string(),
            };
            self.report_error(SemanticErrorKind::NotCallable(name), c.callee.span());
            SemanticType::Unknown
        }
    }

    fn visit_assignment(&mut self, a: &Assignment) -> SemanticType {
        let target_ty = self.visit_expression(&a.target);
        let value_ty = self.visit_expression_ctx(&a.value, Some(&target_ty));

        if target_ty == SemanticType::Unknown || value_ty == SemanticType::Unknown {
            return SemanticType::Unknown;
        }

        // Check if target is assignable (Identifier, MemberAccess, Index) and not const
        let mut current = &*a.target;
        let mut is_member_or_index = false;
        let mut saw_index = false;
        let mut last_member = String::new();

        loop {
            match current {
                Expression::MemberAccess(ma) => {
                    is_member_or_index = true;
                    if last_member.is_empty() {
                        last_member = ma.member.to_string();
                    }
                    current = &*ma.object;
                }
                Expression::Index(idx) => {
                    is_member_or_index = true;
                    saw_index = true;
                    current = &*idx.left;
                }
                Expression::Identifier(id) => {
                    if let Some(crate::symbol_table::Symbol::Variable {
                        is_const,
                        immut_let_line,
                        ..
                    }) = self.symbol_table.lookup(id.name)
                    {
                        if *is_const {
                            if is_member_or_index && !last_member.is_empty() {
                                self.report_error(
                                    SemanticErrorKind::ImmutableFieldAssignment(
                                        last_member.clone(),
                                    ),
                                    a.target.span(),
                                );
                            } else {
                                self.report_error(
                                    SemanticErrorKind::ConstantReassignment(id.name.to_string()),
                                    a.target.span(),
                                );
                            }
                        } else if !is_member_or_index {
                            if let Some(decl_line) = *immut_let_line {
                                self.report_error(
                                    SemanticErrorKind::ImmutableLetReassignment {
                                        name: id.name.to_string(),
                                        decl_line,
                                    },
                                    a.target.span(),
                                );
                            }
                        } else if !saw_index {
                            // `p.x = v` through a plain `let p`
                            if let Some(decl_line) = *immut_let_line {
                                self.report_error(
                                    SemanticErrorKind::ImmutableLetFieldWrite {
                                        name: id.name.to_string(),
                                        decl_line,
                                    },
                                    a.target.span(),
                                );
                            }
                        }
                    }
                    // a binding that owns its buffer stays a local allocation when reassigned
                    let owns = matches!(self.borrow_origins.get(id.name), Some(BorrowOrigin::Local(l)) if l.as_str() == id.name);
                    if !owns {
                        let origin = self.determine_expression_origin(&a.value);
                        self.borrow_origins.insert(id.name.to_string(), origin);
                    }
                    break;
                }
                _ => {
                    self.report_error(SemanticErrorKind::InvalidAssignmentTarget, a.target.span());
                    break;
                }
            }
        }

        if let Expression::Index(idx) = &*a.target {
            let left_ty = self.visit_expression(&idx.left);
            let _index_ty = self.visit_expression(&idx.index);
            if let SemanticType::GenericInstance {
                base_name,
                type_args,
            } = &left_ty
            {
                if base_name == "Vec"
                    || base_name.ends_with(".Vec")
                    || base_name == "Slice"
                    || base_name.ends_with(".Slice")
                {
                    let is_vec = base_name == "Vec" || base_name.ends_with(".Vec");
                    let elem_ty = type_args.first().cloned().unwrap_or(SemanticType::Unknown);
                    let fn_name = if is_vec {
                        if self.function_templates.contains_key("set")
                            || self
                                .function_templates
                                .contains_key("salivo.std.collections.set")
                        {
                            "set"
                        } else {
                            "vec_set"
                        }
                    } else {
                        if self.function_templates.contains_key("sliceset")
                            || self
                                .function_templates
                                .contains_key("salivo.std.mem.sliceset")
                        {
                            "sliceset"
                        } else {
                            "slice_set"
                        }
                    };
                    let full_fn_name = if base_name.starts_with("salivo.std.") {
                        if is_vec {
                            "salivo.std.collections.set"
                        } else {
                            "salivo.std.mem.sliceset"
                        }
                    } else if base_name.contains('.') {
                        if is_vec {
                            "std_collections.set"
                        } else {
                            "std_mem.sliceset"
                        }
                    } else {
                        fn_name
                    };
                    let mangled = if self.function_templates.contains_key(full_fn_name) {
                        self.queue_instantiation(full_fn_name, vec![elem_ty], a.span)
                    } else {
                        self.queue_instantiation(fn_name, vec![elem_ty], a.span)
                    };
                    self.model.mangled_names.insert(a.span, mangled);
                }
            }
        }

        let is_mem_write_int = target_ty == SemanticType::Int
            && (matches!(value_ty, SemanticType::Struct(_))
                || matches!(value_ty, SemanticType::GenericInstance { .. })
                || matches!(value_ty, SemanticType::TypeParameter(_)));
        let is_string_coercion = (value_ty == SemanticType::String
            && match &target_ty {
                SemanticType::Struct(name) => {
                    name.ends_with("StrSlice") || name.ends_with("String")
                }
                _ => false,
            })
            || (target_ty == SemanticType::String
                && match &value_ty {
                    SemanticType::Struct(name) => {
                        name.ends_with("StrSlice") || name.ends_with("String")
                    }
                    _ => false,
                });
        if target_ty != value_ty && !is_mem_write_int && !is_string_coercion {
            self.report_error(
                SemanticErrorKind::TypeMismatch {
                    expected: target_ty.to_string(),
                    found: value_ty.to_string(),
                },
                a.value.span(),
            );
        }

        target_ty
    }

    fn visit_member_access(&mut self, m: &MemberAccess) -> SemanticType {
        let obj_ty = self.visit_expression(&m.object);

        if obj_ty == SemanticType::Unknown {
            return SemanticType::Unknown;
        }

        let mut struct_field_ty = None;
        if matches!(&obj_ty, SemanticType::String)
            || matches!(&obj_ty, SemanticType::Struct(name) if name == "stdstring.String" || name == "String")
        {
            if m.member == "length_bytes"
                || m.member == "capacity_bytes"
                || m.member == "buffer_address"
                || m.member == "length"
                || m.member == "len"
                || m.member == "bytes"
                || m.member == "ptr"
            {
                return SemanticType::Int;
            }
            if m.member == "data" {
                return SemanticType::String;
            }
        }
        if let SemanticType::Struct(name) = obj_ty.clone() {
            if let Some(Symbol::Struct { fields, .. }) = self.symbol_table.lookup(&name) {
                if let Some(field_ty) = fields.get(m.member) {
                    struct_field_ty = Some(field_ty.clone());
                }
            }
        } else if let SemanticType::GenericInstance {
            base_name,
            type_args,
        } = obj_ty.clone()
        {
            if let Some(expected_fields) = self.get_struct_template_fields(&base_name) {
                if let Some(s) = self.struct_templates.get(&base_name).copied() {
                    let mut env = HashMap::new();
                    for (i, tp) in s.type_parameters.iter().enumerate() {
                        env.insert(tp.name.to_string(), type_args[i].clone());
                    }
                    if let Some(field_ty) = expected_fields.get(m.member) {
                        struct_field_ty = Some(field_ty.substitute(&env));
                    }
                }
            }
        } else if let SemanticType::Enum(enum_name) = obj_ty.clone() {
            // `Kind.Dog` names a variant; any other member (`k.name()`) is a trait method and
            // goes through the impl registry below.
            let is_other_member = match self
                .resolve_symbol(&enum_name)
                .or_else(|| self.symbol_table.lookup_global(&enum_name).cloned())
            {
                Some(Symbol::Enum { variants, .. }) => !variants.contains_key(m.member),
                _ => false,
            };
            if !is_other_member {
                struct_field_ty = Some(SemanticType::Enum(enum_name));
            }
        } else if let SemanticType::Module(mod_name) = obj_ty.clone() {
            let mapped_mod = self.resolve_module_name(&mod_name);

            let full_name = format!("{}.{}", mapped_mod, m.member);
            let symbol_lookup = self
                .resolve_symbol(&full_name)
                .or_else(|| self.symbol_table.lookup_global(&full_name).cloned());
            if let Some(symbol) = symbol_lookup {
                if !symbol.is_pub() && mapped_mod != self.current_module_name {
                    self.report_error(
                        SemanticErrorKind::PrivateSymbolAccess {
                            symbol_name: m.member.to_string(),
                            module_name: mapped_mod.clone(),
                        },
                        m.span,
                    );
                }
                struct_field_ty = Some(symbol.get_type());
            } else if let Some(func_decl) = self.function_templates.get(&full_name).copied() {
                let type_params =
                    self.check_generic_parameters(&func_decl.type_parameters, func_decl.span);
                let params: Vec<SemanticType> = func_decl
                    .parameters
                    .iter()
                    .map(|p| self.resolve_type(&p.ty))
                    .collect();
                let return_type = func_decl
                    .return_type
                    .as_ref()
                    .map(|rt| self.resolve_type(rt))
                    .unwrap_or(SemanticType::Void);
                struct_field_ty = Some(SemanticType::Function {
                    type_parameters: type_params,
                    params,
                    return_type: Box::new(return_type),
                });
            } else if let Some(_s_decl) = self.struct_templates.get(&full_name).copied() {
                struct_field_ty = Some(SemanticType::Struct(full_name.clone()));
            } else if let Some(_e_decl) = self.enum_templates.get(&full_name).copied() {
                struct_field_ty = Some(SemanticType::Enum(full_name.clone()));
            } else if self.model.modules.contains(&full_name)
                || self
                    .model
                    .modules
                    .iter()
                    .any(|m| m.starts_with(&format!("{}.", full_name)))
                || self
                    .current_module_imports
                    .values()
                    .any(|imp| imp == &full_name || imp.starts_with(&format!("{}.", full_name)))
            {
                return SemanticType::Module(full_name);
            } else if m.member == "process_timers" {
                struct_field_ty = Some(SemanticType::Function {
                    type_parameters: Vec::new(),
                    params: Vec::new(),
                    return_type: Box::new(SemanticType::Int),
                });
            } else {
                self.report_error(
                    SemanticErrorKind::UndeclaredVariable(format!("{}.{}", mod_name, m.member)),
                    m.span,
                );
            }
        }

        if let Some(ty) = struct_field_ty {
            return ty;
        }

        if let SemanticType::GenericInstance {
            base_name,
            type_args,
        } = &obj_ty
        {
            if base_name == "Vec" || base_name == "salivo.std.collections.Vec" {
                let elem_ty = type_args.first().cloned().unwrap_or(SemanticType::Unknown);
                let func_ty = match m.member {
                    "push" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone(), elem_ty.clone()],
                        return_type: Box::new(SemanticType::Void),
                    }),
                    "pop" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone()],
                        return_type: Box::new(elem_ty.clone()),
                    }),
                    "len" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone()],
                        return_type: Box::new(SemanticType::Int),
                    }),
                    "capacity" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone()],
                        return_type: Box::new(SemanticType::Int),
                    }),
                    "is_empty" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone()],
                        return_type: Box::new(SemanticType::Bool),
                    }),
                    "reserve" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone(), SemanticType::Int],
                        return_type: Box::new(SemanticType::Void),
                    }),
                    "clear" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone()],
                        return_type: Box::new(SemanticType::Void),
                    }),
                    "as_slice" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone()],
                        return_type: Box::new(SemanticType::GenericInstance {
                            base_name: "Slice".to_string(),
                            type_args: vec![elem_ty.clone()],
                        }),
                    }),
                    "get" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone(), SemanticType::Int],
                        return_type: Box::new(elem_ty.clone()),
                    }),
                    "set" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone(), SemanticType::Int, elem_ty.clone()],
                        return_type: Box::new(SemanticType::Void),
                    }),
                    _ => None,
                };
                if let Some(f_ty) = func_ty {
                    let mangled = format!("{}_{}", obj_ty.mangle_type_name(), m.member);
                    self.model.mangled_names.insert(m.span, mangled);
                    return f_ty;
                }
            } else if base_name == "Slice" || base_name == "salivo.std.mem.Slice" {
                let elem_ty = type_args.first().cloned().unwrap_or(SemanticType::Unknown);
                let func_ty = match m.member {
                    "len" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone()],
                        return_type: Box::new(SemanticType::Int),
                    }),
                    "is_empty" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone()],
                        return_type: Box::new(SemanticType::Bool),
                    }),
                    "get" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone(), SemanticType::Int],
                        return_type: Box::new(elem_ty.clone()),
                    }),
                    "subslice" => Some(SemanticType::Function {
                        type_parameters: Vec::new(),
                        params: vec![obj_ty.clone(), SemanticType::Int, SemanticType::Int],
                        return_type: Box::new(SemanticType::GenericInstance {
                            base_name: "Slice".to_string(),
                            type_args: vec![elem_ty.clone()],
                        }),
                    }),
                    _ => None,
                };
                if let Some(f_ty) = func_ty {
                    let mangled = format!("{}_{}", obj_ty.mangle_type_name(), m.member);
                    self.model.mangled_names.insert(m.span, mangled);
                    return f_ty;
                }
            }
        }

        if let Expression::Identifier(id) = &*m.object {
            if id.name == "Vec" {
                if m.member == "new" {
                    let func_ty = SemanticType::Function {
                        type_parameters: vec![GenericParameterConstraint {
                            name: "T".to_string(),
                            constraints: Vec::new(),
                        }],
                        params: Vec::new(),
                        return_type: Box::new(SemanticType::GenericInstance {
                            base_name: "Vec".to_string(),
                            type_args: vec![SemanticType::TypeParameter("T".to_string())],
                        }),
                    };
                    self.model
                        .mangled_names
                        .insert(m.span, "vec_new".to_string());
                    return func_ty;
                } else if m.member == "with_capacity" {
                    let func_ty = SemanticType::Function {
                        type_parameters: vec![GenericParameterConstraint {
                            name: "T".to_string(),
                            constraints: Vec::new(),
                        }],
                        params: vec![SemanticType::Int],
                        return_type: Box::new(SemanticType::GenericInstance {
                            base_name: "Vec".to_string(),
                            type_args: vec![SemanticType::TypeParameter("T".to_string())],
                        }),
                    };
                    self.model
                        .mangled_names
                        .insert(m.span, "vec_with_capacity".to_string());
                    return func_ty;
                }
            }
        }

        // Method resolution via traits
        // Search the impl_registry for an impl for obj_ty that has the method m.member
        let registry = self.impl_registry.clone();

        let mut matched_methods = Vec::new();

        for impl_decl in registry {
            let target_ty = self.resolve_type(&impl_decl.target_type);
            let match_target = match (&obj_ty, &target_ty) {
                (SemanticType::Struct(n1), SemanticType::Struct(n2)) => n1 == n2,
                (SemanticType::Enum(n1), SemanticType::Enum(n2)) => n1 == n2,
                (SemanticType::GenericInstance { base_name: b1, .. }, SemanticType::Struct(b2)) => {
                    b1 == b2
                }
                (SemanticType::GenericInstance { base_name: b1, .. }, SemanticType::Enum(b2)) => {
                    b1 == b2
                }
                (t1, t2) => t1 == t2,
            };

            if match_target {
                let mut method_opt = None;
                if let Some(method_decl) = impl_decl.methods.iter().find(|md| md.name == m.member) {
                    method_opt = Some((
                        method_decl.takes_self,
                        &method_decl.parameters,
                        &method_decl.return_type,
                    ));
                } else {
                    let trait_fqn = if let Some(Symbol::Trait { name, .. }) =
                        self.resolve_symbol(impl_decl.trait_name)
                    {
                        name.clone()
                    } else {
                        impl_decl.trait_name.to_string()
                    };
                    if let Some(trait_decl) = self.trait_templates.get(&trait_fqn) {
                        if let Some(default_method) = trait_decl
                            .methods
                            .iter()
                            .find(|md| md.name == m.member && md.body.is_some())
                        {
                            method_opt = Some((
                                default_method.takes_self,
                                &default_method.parameters,
                                &default_method.return_type,
                            ));
                        }
                    }
                }

                if let Some((takes_self, parameters, return_type_ast)) = method_opt {
                    let mut params = Vec::new();
                    if takes_self {
                        params.push(obj_ty.clone());
                    }
                    for p in parameters {
                        params.push(self.resolve_type(&p.ty));
                    }
                    let return_type = return_type_ast
                        .as_ref()
                        .map(|rt| self.resolve_type(rt))
                        .unwrap_or(SemanticType::Void);

                    let func_ty = SemanticType::Function {
                        type_parameters: Vec::new(),
                        params,
                        return_type: Box::new(return_type),
                    };
                    matched_methods.push((impl_decl.trait_name, func_ty));
                }
            }
        }

        if matched_methods.len() > 1 {
            let trait_names: Vec<_> = matched_methods
                .iter()
                .map(|(tn, _)| (*tn).to_string())
                .collect();
            self.report_error(
                SemanticErrorKind::AmbiguousMethodResolution {
                    type_name: obj_ty.to_string(),
                    method_name: m.member.to_string(),
                    trait_names,
                },
                m.span,
            );
            return SemanticType::Unknown;
        } else if matched_methods.len() == 1 {
            let (trait_name, func_ty) = matched_methods.into_iter().next().unwrap();

            let base_type_str = match &obj_ty {
                SemanticType::Struct(n) => n.clone(),
                SemanticType::Enum(n) => n.clone(),
                SemanticType::GenericInstance { base_name, .. } => base_name.clone(),
                _ => obj_ty.to_string(),
            };

            let mangled = format!("{}_{}_{}", base_type_str, trait_name, m.member);
            self.model.mangled_names.insert(m.span, mangled);

            self.method_cache
                .insert((obj_ty.clone(), m.member.to_string()), func_ty.clone());
            return func_ty;
        }

        self.report_error(
            SemanticErrorKind::NoSuchMember(obj_ty.to_string(), m.member.to_string()),
            m.span,
        );
        SemanticType::Unknown
    }

    fn get_struct_template_fields(&mut self, name: &str) -> Option<HashMap<String, SemanticType>> {
        let s = self.struct_templates.get(name).copied()?;
        // Bind the struct's own parameters to themselves, even when the enclosing generic
        // function uses the same names (`func swap<A, B>(p: Pair<A, B>)`): callers substitute
        // the type arguments once, so resolving through the caller's `type_env` would apply
        // them twice.
        let mut saved = Vec::new();
        for tp in &s.type_parameters {
            let prev = self.type_env.insert(
                tp.name.to_string(),
                SemanticType::TypeParameter(tp.name.to_string()),
            );
            saved.push((tp.name.to_string(), prev));
        }
        let mut fields = HashMap::new();
        for field in &s.fields {
            fields.insert(field.name.to_string(), self.resolve_type(&field.ty));
        }
        for (tp, prev) in saved.into_iter().rev() {
            match prev {
                Some(ty) => {
                    self.type_env.insert(tp, ty);
                }
                None => {
                    self.type_env.remove(&tp);
                }
            }
        }
        Some(fields)
    }

    fn get_enum_template_variants(
        &mut self,
        name: &str,
    ) -> Option<HashMap<String, crate::symbol_table::EnumVariantKind>> {
        let e = self.enum_templates.get(name).copied()?;
        // Same as get_struct_template_fields: the enum's own parameters bind to themselves even
        // when the enclosing generic function uses the same names.
        let mut saved = Vec::new();
        for tp in &e.type_parameters {
            let prev = self.type_env.insert(
                tp.name.to_string(),
                SemanticType::TypeParameter(tp.name.to_string()),
            );
            saved.push((tp.name.to_string(), prev));
        }
        let mut variants = HashMap::new();
        for variant in &e.variants {
            let variant_kind = match &variant.payload {
                None => crate::symbol_table::EnumVariantKind::Unit,
                Some(salivo_frontend::ast::VariantPayload::Tuple(tys)) => {
                    let mut sem_tys = Vec::new();
                    for ty in tys {
                        sem_tys.push(self.resolve_type(ty));
                    }
                    crate::symbol_table::EnumVariantKind::Tuple(sem_tys)
                }
                Some(salivo_frontend::ast::VariantPayload::Struct(fields)) => {
                    let mut sem_fields = std::collections::HashMap::new();
                    for field in fields {
                        sem_fields.insert(field.name.to_string(), self.resolve_type(&field.ty));
                    }
                    crate::symbol_table::EnumVariantKind::Struct(sem_fields)
                }
            };
            variants.insert(variant.name.to_string(), variant_kind);
        }
        for (tp, prev) in saved.into_iter().rev() {
            match prev {
                Some(ty) => {
                    self.type_env.insert(tp, ty);
                }
                None => {
                    self.type_env.remove(&tp);
                }
            }
        }
        Some(variants)
    }

    fn visit_struct_construction(
        &mut self,
        c: &StructConstruction,
        expected: Option<&SemanticType>,
    ) -> SemanticType {
        if c.target_type.type_arguments.is_empty() {
            let full_target_name = if let Some(sym) = self.resolve_symbol(c.target_type.name) {
                match sym {
                    Symbol::Struct { name, .. } => name,
                    _ => c.target_type.name.to_string(),
                }
            } else {
                c.target_type.name.to_string()
            };
            if let Some(s) = self.struct_templates.get(&full_target_name).copied() {
                let mut env: HashMap<String, SemanticType> = HashMap::new();
                if let Some(SemanticType::GenericInstance {
                    base_name,
                    type_args,
                }) = expected
                {
                    if base_name == &full_target_name {
                        for (i, tp) in s.type_parameters.iter().enumerate() {
                            env.insert(tp.name.to_string(), type_args[i].clone());
                        }
                    }
                }
                if let Some(expected_fields) = self.get_struct_template_fields(c.target_type.name) {
                    let mut evaluated_fields = HashMap::new();
                    for field in &c.fields {
                        let expected_field_ty = expected_fields
                            .get(field.name)
                            .map(|ty| ty.substitute(&env));
                        let val_ty =
                            self.visit_expression_ctx(&field.value, expected_field_ty.as_ref());
                        evaluated_fields.insert(field.name.to_string(), val_ty.clone());

                        if let Some(expected_ty) = expected_fields.get(field.name) {
                            self.unify(expected_ty, &val_ty, &mut env);
                        } else {
                            self.report_error(
                                SemanticErrorKind::NoSuchMember(
                                    s.name.to_string(),
                                    field.name.to_string(),
                                ),
                                field.span,
                            );
                        }
                    }

                    let mut missing: Vec<&String> = expected_fields
                        .keys()
                        .filter(|k| !c.fields.iter().any(|f| f.name == k.as_str()))
                        .collect();
                    missing.sort();
                    for name in missing {
                        self.report_error(
                            SemanticErrorKind::MissingStructField(name.clone()),
                            c.span,
                        );
                    }

                    let mut type_args = Vec::new();
                    let mut inferred_all = true;
                    for tp in &s.type_parameters {
                        if let Some(inferred_ty) = env.get(tp.name) {
                            if inferred_ty == &SemanticType::Unknown
                                || inferred_ty.contains_type_parameters()
                            {
                                inferred_all = false;
                                self.report_error(
                                    SemanticErrorKind::AmbiguousTypeInference {
                                        type_param: tp.name.to_string(),
                                    },
                                    c.span,
                                );
                            } else {
                                type_args.push(inferred_ty.clone());
                            }
                        } else {
                            inferred_all = false;
                            self.report_error(
                                SemanticErrorKind::InferenceFailed {
                                    reason: format!("Could not infer type parameter '{}'", tp.name),
                                },
                                c.span,
                            );
                        }
                    }

                    if inferred_all {
                        let full_base_name = if let Some(sym) = self.resolve_symbol(s.name) {
                            match sym {
                                Symbol::Struct { name, .. } => name,
                                _ => s.name.to_string(),
                            }
                        } else {
                            s.name.to_string()
                        };
                        self.queue_instantiation(&full_base_name, type_args.clone(), c.span);
                        for field in &c.fields {
                            if let Some(expected_ty) = expected_fields.get(field.name) {
                                let expected_ty_sub = expected_ty.substitute(&env);
                                let val_ty = evaluated_fields.get(field.name).unwrap();
                                if val_ty != &expected_ty_sub
                                    && *val_ty != SemanticType::Unknown
                                    && expected_ty_sub != SemanticType::Unknown
                                {
                                    self.report_error(
                                        SemanticErrorKind::TypeMismatch {
                                            expected: expected_ty_sub.to_string(),
                                            found: val_ty.to_string(),
                                        },
                                        field.span,
                                    );
                                }
                            }
                        }
                        let full_base_name = if let Some(sym) = self.resolve_symbol(s.name) {
                            match sym {
                                Symbol::Struct { name, .. } => name,
                                _ => s.name.to_string(),
                            }
                        } else {
                            s.name.to_string()
                        };
                        return SemanticType::GenericInstance {
                            base_name: full_base_name,
                            type_args,
                        };
                    } else {
                        return SemanticType::Unknown;
                    }
                }
            }
        }

        let ty = self.resolve_type(&c.target_type);
        if let SemanticType::Struct(name) = ty.clone() {
            let fields_opt = if let Some(Symbol::Struct { fields, .. }) = self
                .resolve_symbol(&name)
                .or_else(|| self.symbol_table.lookup_global(&name).cloned())
            {
                Some(fields.clone())
            } else {
                None
            };

            if let Some(fields) = fields_opt {
                // Check fields
                for field in &c.fields {
                    let val_ty = self.visit_expression_ctx(&field.value, fields.get(field.name));
                    if let Some(expected_ty) = fields.get(field.name) {
                        if val_ty != *expected_ty
                            && val_ty != SemanticType::Unknown
                            && *expected_ty != SemanticType::Unknown
                        {
                            let is_func_to_int = matches!(val_ty, SemanticType::Function { .. })
                                && *expected_ty == SemanticType::Int;
                            if !is_func_to_int {
                                self.report_error(
                                    SemanticErrorKind::TypeMismatch {
                                        expected: expected_ty.to_string(),
                                        found: val_ty.to_string(),
                                    },
                                    field.span,
                                );
                            }
                        }
                    } else {
                        self.report_error(
                            SemanticErrorKind::NoSuchMember(name.clone(), field.name.to_string()),
                            field.span,
                        );
                    }
                }
                // every declared field needs a value
                let mut missing: Vec<&String> = fields
                    .keys()
                    .filter(|k| !c.fields.iter().any(|f| f.name == k.as_str()))
                    .collect();
                missing.sort();
                for name in missing {
                    self.report_error(SemanticErrorKind::MissingStructField(name.clone()), c.span);
                }
                return ty;
            } else {
                for field in &c.fields {
                    self.visit_expression_ctx(&field.value, None);
                }
                return ty;
            }
        } else if let SemanticType::GenericInstance {
            base_name,
            type_args,
        } = ty.clone()
        {
            // Re-resolve using get_struct_template_fields for explicit generic calls
            if let Some(s) = self.struct_templates.get(&base_name).copied() {
                let mut env: HashMap<String, SemanticType> = HashMap::new();
                for (i, tp) in s.type_parameters.iter().enumerate() {
                    env.insert(tp.name.to_string(), type_args[i].clone());
                }
                if let Some(expected_fields) = self.get_struct_template_fields(&base_name) {
                    for field in &c.fields {
                        let expected_field_ty = expected_fields
                            .get(field.name)
                            .map(|ty| ty.substitute(&env));
                        let val_ty =
                            self.visit_expression_ctx(&field.value, expected_field_ty.as_ref());
                        if let Some(expected_ty) = expected_fields.get(field.name) {
                            let expected_ty_sub = expected_ty.substitute(&env);
                            if val_ty != expected_ty_sub
                                && val_ty != SemanticType::Unknown
                                && expected_ty_sub != SemanticType::Unknown
                            {
                                self.report_error(
                                    SemanticErrorKind::TypeMismatch {
                                        expected: expected_ty_sub.to_string(),
                                        found: val_ty.to_string(),
                                    },
                                    field.span,
                                );
                            }
                        } else {
                            self.report_error(
                                SemanticErrorKind::NoSuchMember(
                                    base_name.clone(),
                                    field.name.to_string(),
                                ),
                                field.span,
                            );
                        }
                    }
                    let mut missing: Vec<&String> = expected_fields
                        .keys()
                        .filter(|k| !c.fields.iter().any(|f| f.name == k.as_str()))
                        .collect();
                    missing.sort();
                    for name in missing {
                        self.report_error(
                            SemanticErrorKind::MissingStructField(name.clone()),
                            c.span,
                        );
                    }
                }
            } else {
                for field in &c.fields {
                    self.visit_expression_ctx(&field.value, None);
                }
            }
            return ty;
        }
        self.report_error(
            SemanticErrorKind::UnknownType(c.target_type.name.to_string()),
            c.span,
        );
        SemanticType::Unknown
    }

    fn check_enum_payload(
        &mut self,
        payload_expr: &Option<salivo_frontend::ast::VariantConstructionPayload>,
        expected_kind: &crate::symbol_table::EnumVariantKind,
        env: &mut HashMap<String, SemanticType>,
        c_span: Span,
    ) {
        match (payload_expr, expected_kind) {
            (None, crate::symbol_table::EnumVariantKind::Unit) => {}
            (None, _) => {
                self.report_error(
                    SemanticErrorKind::MissingStructField("payload".to_string()),
                    c_span,
                );
            }
            (
                Some(salivo_frontend::ast::VariantConstructionPayload::Tuple(args)),
                crate::symbol_table::EnumVariantKind::Tuple(expected_tys),
            ) => {
                if args.len() != expected_tys.len() {
                    self.report_error(
                        SemanticErrorKind::Custom(format!(
                            "Expected {} payload arguments, got {}",
                            expected_tys.len(),
                            args.len()
                        )),
                        c_span,
                    );
                } else {
                    for (arg, expected_ty) in args.iter().zip(expected_tys.iter()) {
                        let expected_sub = expected_ty.substitute(env);
                        let val_ty = self.visit_expression_ctx(arg, Some(&expected_sub));
                        self.unify(&expected_sub, &val_ty, env);
                    }
                }
            }
            (
                Some(salivo_frontend::ast::VariantConstructionPayload::Struct(fields)),
                crate::symbol_table::EnumVariantKind::Struct(expected_fields),
            ) => {
                for (name, expected_ty) in expected_fields {
                    let expected_sub = expected_ty.substitute(env);
                    if let Some(field) = fields.iter().find(|f| f.name == name) {
                        let val_ty = self.visit_expression_ctx(&field.value, Some(&expected_sub));
                        self.unify(&expected_sub, &val_ty, env);
                    } else {
                        self.report_error(
                            SemanticErrorKind::MissingStructField(name.clone()),
                            c_span,
                        );
                    }
                }
                for field in fields {
                    if !expected_fields.contains_key(field.name) {
                        self.report_error(
                            SemanticErrorKind::NoSuchMember(
                                "EnumVariant".to_string(),
                                field.name.to_string(),
                            ),
                            field.span,
                        );
                    }
                }
            }
            (Some(_), crate::symbol_table::EnumVariantKind::Unit) => {
                self.report_error(
                    SemanticErrorKind::Custom("Enum variant takes no payload".to_string()),
                    c_span,
                );
            }
            (Some(_), _) => {
                self.report_error(
                    SemanticErrorKind::Custom("Enum variant payload type mismatch".to_string()),
                    c_span,
                );
            }
        }
    }

    fn visit_enum_construction(
        &mut self,
        c: &EnumConstruction,
        expected: Option<&SemanticType>,
    ) -> SemanticType {
        if c.target_type.type_arguments.is_empty() {
            let full_target_name = if let Some(sym) = self.resolve_symbol(c.target_type.name) {
                match sym {
                    Symbol::Enum { name, .. } => name,
                    _ => c.target_type.name.to_string(),
                }
            } else {
                c.target_type.name.to_string()
            };
            if let Some(e) = self.enum_templates.get(&full_target_name).copied() {
                let mut env: HashMap<String, SemanticType> = HashMap::new();
                if let Some(SemanticType::GenericInstance {
                    base_name,
                    type_args,
                }) = expected
                {
                    if base_name == &full_target_name {
                        for (i, tp) in e.type_parameters.iter().enumerate() {
                            env.insert(tp.name.to_string(), type_args[i].clone());
                        }
                    }
                }

                if let Some(expected_variants) = self.get_enum_template_variants(&full_target_name)
                {
                    if let Some(expected_payload) = expected_variants.get(c.variant_name) {
                        self.check_enum_payload(&c.payload, expected_payload, &mut env, c.span);

                        let mut type_args = Vec::new();
                        let mut inferred_all = true;
                        for tp in &e.type_parameters {
                            if let Some(inferred_ty) = env.get(tp.name) {
                                if inferred_ty == &SemanticType::Unknown
                                    || inferred_ty.contains_type_parameters()
                                {
                                    inferred_all = false;
                                    self.report_error(
                                        SemanticErrorKind::AmbiguousTypeInference {
                                            type_param: tp.name.to_string(),
                                        },
                                        c.span,
                                    );
                                } else {
                                    type_args.push(inferred_ty.clone());
                                }
                            } else {
                                inferred_all = false;
                                self.report_error(
                                    SemanticErrorKind::InferenceFailed {
                                        reason: format!(
                                            "Could not infer type parameter '{}'",
                                            tp.name
                                        ),
                                    },
                                    c.span,
                                );
                            }
                        }

                        if inferred_all {
                            let full_base_name = if let Some(sym) = self.resolve_symbol(e.name) {
                                match sym {
                                    Symbol::Enum { name, .. } => name,
                                    _ => e.name.to_string(),
                                }
                            } else {
                                e.name.to_string()
                            };
                            self.queue_instantiation(&full_base_name, type_args.clone(), c.span);
                            return SemanticType::GenericInstance {
                                base_name: full_base_name,
                                type_args,
                            };
                        } else {
                            return SemanticType::Unknown;
                        }
                    } else {
                        self.report_error(
                            SemanticErrorKind::NoSuchMember(
                                e.name.to_string(),
                                c.variant_name.to_string(),
                            ),
                            c.span,
                        );
                        return SemanticType::Unknown;
                    }
                }
            }
        }

        let ty = self.resolve_type(&c.target_type);
        if let SemanticType::Enum(name) = ty.clone() {
            let variants_opt = if let Some(Symbol::Enum { variants, .. }) = self
                .resolve_symbol(&name)
                .or_else(|| self.symbol_table.lookup_global(&name).cloned())
            {
                Some(variants.clone())
            } else {
                None
            };

            if let Some(variants) = variants_opt {
                if let Some(expected_payload) = variants.get(c.variant_name) {
                    let mut env = HashMap::new();
                    self.check_enum_payload(&c.payload, expected_payload, &mut env, c.span);
                    return ty;
                } else {
                    self.report_error(
                        SemanticErrorKind::NoSuchMember(name.clone(), c.variant_name.to_string()),
                        c.span,
                    );
                }
            } else {
                if let Some(payload_expr) = &c.payload {
                    match payload_expr {
                        salivo_frontend::ast::VariantConstructionPayload::Tuple(args) => {
                            for arg in args {
                                self.visit_expression_ctx(arg, None);
                            }
                        }
                        salivo_frontend::ast::VariantConstructionPayload::Struct(fields) => {
                            for field in fields {
                                self.visit_expression_ctx(&field.value, None);
                            }
                        }
                    }
                }
            }
            return ty;
        } else if let SemanticType::GenericInstance {
            base_name,
            type_args,
        } = ty.clone()
        {
            if let Some(e) = self.enum_templates.get(&base_name).copied() {
                let mut env: HashMap<String, SemanticType> = HashMap::new();
                for (i, tp) in e.type_parameters.iter().enumerate() {
                    env.insert(tp.name.to_string(), type_args[i].clone());
                }
                if let Some(expected_variants) = self.get_enum_template_variants(&base_name) {
                    if let Some(expected_payload) = expected_variants.get(c.variant_name) {
                        self.check_enum_payload(&c.payload, expected_payload, &mut env, c.span);
                        return ty;
                    } else {
                        self.report_error(
                            SemanticErrorKind::NoSuchMember(
                                base_name.clone(),
                                c.variant_name.to_string(),
                            ),
                            c.span,
                        );
                    }
                }
            }

            if let Some(payload_expr) = &c.payload {
                match payload_expr {
                    salivo_frontend::ast::VariantConstructionPayload::Tuple(args) => {
                        for arg in args {
                            self.visit_expression_ctx(arg, None);
                        }
                    }
                    salivo_frontend::ast::VariantConstructionPayload::Struct(fields) => {
                        for field in fields {
                            self.visit_expression_ctx(&field.value, None);
                        }
                    }
                }
            }
            return ty;
        } else if let SemanticType::Module(mod_name) = ty.clone() {
            let full_name = format!("{}.{}", mod_name, c.variant_name);
            let symbol_lookup = self
                .resolve_symbol(&full_name)
                .or_else(|| self.symbol_table.lookup_global(&full_name).cloned());
            if let Some(Symbol::Function { return_type, .. }) = symbol_lookup {
                if let Some(payload_expr) = &c.payload {
                    match payload_expr {
                        salivo_frontend::ast::VariantConstructionPayload::Tuple(args) => {
                            for arg in args {
                                self.visit_expression_ctx(arg, None);
                            }
                        }
                        salivo_frontend::ast::VariantConstructionPayload::Struct(fields) => {
                            for field in fields {
                                self.visit_expression_ctx(&field.value, None);
                            }
                        }
                    }
                }
                return return_type;
            } else if let Some(sym) = symbol_lookup {
                return sym.get_type();
            } else {
                if let Some(payload_expr) = &c.payload {
                    match payload_expr {
                        salivo_frontend::ast::VariantConstructionPayload::Tuple(args) => {
                            for arg in args {
                                self.visit_expression_ctx(arg, None);
                            }
                        }
                        salivo_frontend::ast::VariantConstructionPayload::Struct(fields) => {
                            for field in fields {
                                self.visit_expression_ctx(&field.value, None);
                            }
                        }
                    }
                }
                return SemanticType::Unknown;
            }
        } else {
            self.report_error(
                SemanticErrorKind::UnknownType(c.target_type.name.to_string()),
                c.span,
            );
        }
        SemanticType::Unknown
    }

    fn satisfies_constraint(&mut self, ty: &SemanticType, constraint: &Constraint) -> bool {
        let key = (ty.clone(), constraint.name.to_string());
        if let Some(result) = self.constraint_cache.get(&key) {
            return *result;
        }

        // First check inherent capabilities (e.g. primitives)
        if ty.satisfies(constraint) {
            self.constraint_cache.insert(key, true);
            return true;
        }

        // Then check explicit trait implementations
        let registry = self.impl_registry.clone();
        for impl_decl in registry {
            if impl_decl.trait_name == constraint.name {
                let target_ty = self.resolve_type(&impl_decl.target_type);
                // Wait, for generic types, we need a looser check or exact match for now.
                // Simplified: exact match on base type
                let match_target = match (ty, &target_ty) {
                    (SemanticType::Struct(n1), SemanticType::Struct(n2)) => n1 == n2,
                    (SemanticType::Enum(n1), SemanticType::Enum(n2)) => n1 == n2,
                    (
                        SemanticType::GenericInstance { base_name: b1, .. },
                        SemanticType::Struct(b2),
                    ) => b1 == b2,
                    (
                        SemanticType::GenericInstance { base_name: b1, .. },
                        SemanticType::Enum(b2),
                    ) => b1 == b2,
                    (t1, t2) => t1 == t2,
                };
                if match_target {
                    self.constraint_cache.insert(key, true);
                    return true;
                }
            }
        }

        self.constraint_cache.insert(key, false);
        false
    }

    fn visit_await(&mut self, a: &salivo_frontend::ast::AwaitExpression) -> SemanticType {
        self.errors.push(SemanticError::new(
            SemanticErrorKind::Custom(
                "async/await is not yet supported by this compiler backend".to_string(),
            ),
            a.span,
        ));
        SemanticType::Unknown
    }

    fn visit_match_expression(
        &mut self,
        m: &salivo_frontend::ast::MatchExpression,
        expected: Option<&SemanticType>,
    ) -> SemanticType {
        let target_ty = self.visit_expression(&m.target);
        if target_ty == SemanticType::Unknown {
            return SemanticType::Unknown;
        }

        let mut unified_ty = SemanticType::Unknown;
        let mut has_block_arm = false;

        let mut matrix_rows = Vec::new();
        let analyzer = PatternAnalyzer::new();

        for arm in &m.arms {
            let deconstructed_pats = DeconstructedPattern::from_ast(&arm.pattern);
            let mut _any_useful = false;

            for deconstructed in deconstructed_pats {
                let row = vec![deconstructed.clone()];

                let is_useful = analyzer.is_useful(
                    &Matrix::new(matrix_rows.clone()),
                    &row,
                    &[target_ty.clone()],
                    &self.symbol_table,
                );
                if !is_useful {
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::Custom("Unreachable pattern".to_string()),
                        deconstructed.span, // Point exactly to the unreachable alternative
                    ));
                } else {
                    _any_useful = true;
                    if arm.guard.is_none() {
                        matrix_rows.push(row);
                    }
                }
            }

            // Push a new scope for bindings in this arm
            self.symbol_table.enter_scope();

            self.check_pattern(&arm.pattern, &target_ty);

            if let Some(guard) = &arm.guard {
                let guard_ty = self.visit_expression_ctx(guard, Some(&SemanticType::Bool));
                if guard_ty != SemanticType::Bool && guard_ty != SemanticType::Unknown {
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::TypeMismatch {
                            expected: SemanticType::Bool.to_string(),
                            found: guard_ty.to_string(),
                        },
                        guard.span(),
                    ));
                }
            }

            let arm_ty = self.visit_expression_ctx(&arm.expression, expected);

            if matches!(arm.expression, Expression::Block(_)) {
                // a block arm makes the match a statement: arm values are not compared
                has_block_arm = true;
            } else if unified_ty == SemanticType::Unknown {
                unified_ty = arm_ty;
            } else if arm_ty != SemanticType::Unknown && arm_ty != unified_ty {
                self.errors.push(SemanticError::new(
                    SemanticErrorKind::TypeMismatch {
                        expected: unified_ty.to_string(),
                        found: arm_ty.to_string(),
                    },
                    arm.expression.span(),
                ));
            }

            self.symbol_table.exit_scope();
        }

        let matrix = Matrix::new(matrix_rows);
        let missing = analyzer.compute_missing(&matrix, &[target_ty.clone()], &self.symbol_table);

        if !missing.is_empty() {
            let mut missing_str = String::new();
            for m_pat in missing {
                missing_str.push_str(&format!("{}, ", m_pat[0]));
            }
            // Remove trailing ", "
            if missing_str.ends_with(", ") {
                missing_str.truncate(missing_str.len() - 2);
            }

            self.errors.push(SemanticError::new(
                SemanticErrorKind::Custom(format!(
                    "Non-exhaustive match. Missing patterns: {}",
                    missing_str
                )),
                m.span,
            ));
        }

        if has_block_arm {
            return SemanticType::Void;
        }
        unified_ty
    }

    /// Checks if a pattern matches the expected type and binds variables to the current scope.
    /// Returns true if it's a wildcard pattern.
    fn check_pattern(
        &mut self,
        pattern: &salivo_frontend::ast::Pattern,
        expected: &SemanticType,
    ) -> bool {
        use salivo_frontend::ast::Pattern;

        match pattern {
            Pattern::Wildcard(_) => true,
            Pattern::Identifier(id) => {
                // For now, assume any identifier pattern just binds the variable
                let symbol = crate::symbol_table::Symbol::Variable {
                    name: id.name.to_string(),
                    ty: expected.clone(),
                    is_const: false,
                    is_pub: false,
                    immut_let_line: None,
                };
                if !self
                    .symbol_table
                    .declare(id.name.to_string(), symbol.clone())
                {
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::Custom(format!("Duplicate binding '{}'", id.name)),
                        id.span,
                    ));
                } else {
                    self.model
                        .resolved_symbols
                        .insert((id.span, self.current_context.clone()), symbol);
                }
                false
            }
            Pattern::Literal(lit) => {
                let lit_ty = self.visit_literal(lit);
                if lit_ty != *expected
                    && lit_ty != SemanticType::Unknown
                    && *expected != SemanticType::Unknown
                {
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::TypeMismatch {
                            expected: expected.to_string(),
                            found: lit_ty.to_string(),
                        },
                        lit.span(),
                    ));
                }
                false
            }
            Pattern::Range(r) => {
                let mut start_ty = SemanticType::Unknown;
                if let Pattern::Literal(lit) = &*r.start {
                    start_ty = self.visit_literal(lit);
                } else {
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::Custom("Range boundaries must be literals".to_string()),
                        r.start.span(),
                    ));
                }

                let mut end_ty = SemanticType::Unknown;
                if let Pattern::Literal(lit) = &*r.end {
                    end_ty = self.visit_literal(lit);
                } else {
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::Custom("Range boundaries must be literals".to_string()),
                        r.end.span(),
                    ));
                }

                if start_ty != SemanticType::Unknown && end_ty != SemanticType::Unknown {
                    if start_ty != end_ty {
                        self.errors.push(SemanticError::new(
                            SemanticErrorKind::Custom(format!(
                                "Mismatched types in range pattern: {} and {}",
                                start_ty, end_ty
                            )),
                            r.span,
                        ));
                    } else if !matches!(
                        start_ty,
                        SemanticType::Int
                            | SemanticType::Long
                            | SemanticType::Short
                            | SemanticType::Byte
                            | SemanticType::Char
                    ) {
                        self.errors.push(SemanticError::new(
                            SemanticErrorKind::Custom(format!(
                                "Type {} is not supported in range patterns",
                                start_ty
                            )),
                            r.span,
                        ));
                    } else if start_ty != *expected && *expected != SemanticType::Unknown {
                        self.errors.push(SemanticError::new(
                            SemanticErrorKind::TypeMismatch {
                                expected: expected.to_string(),
                                found: start_ty.to_string(),
                            },
                            r.span,
                        ));
                    }
                }

                // TODO: Bound checking for start <= end is somewhat complex to do robustly here for all sizes,
                // but we could just do it during interval calculation in exhaustiveness.
                // For now, let interval computation handle inverted bounds (it will create empty segments).
                false
            }
            Pattern::Tuple(tup) => {
                if let SemanticType::Tuple(ref element_types) = expected {
                    if tup.elements.len() != element_types.len() {
                        self.errors.push(SemanticError::new(
                            SemanticErrorKind::Custom(format!(
                                "Tuple pattern has {} elements but expected {}",
                                tup.elements.len(),
                                element_types.len()
                            )),
                            tup.span,
                        ));
                    } else {
                        for (elem_pat, elem_ty) in tup.elements.iter().zip(element_types.iter()) {
                            self.check_pattern(elem_pat, elem_ty);
                        }
                    }
                } else {
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::TypeMismatch {
                            expected: expected.to_string(),
                            found: "tuple".to_string(),
                        },
                        tup.span,
                    ));
                }
                false
            }
            Pattern::Struct(str_pat) => {
                // Lookup struct type
                let mut struct_type_opt = None;
                if let Some(crate::symbol_table::Symbol::Struct { name, .. }) =
                    self.symbol_table.lookup(str_pat.struct_name)
                {
                    struct_type_opt = Some(SemanticType::Struct(name.clone()));
                }

                if let Some(SemanticType::Struct(name)) = struct_type_opt {
                    if *expected != SemanticType::Struct(name.clone())
                        && *expected != SemanticType::Unknown
                    {
                        self.errors.push(SemanticError::new(
                            SemanticErrorKind::TypeMismatch {
                                expected: expected.to_string(),
                                found: SemanticType::Struct(name.clone()).to_string(),
                            },
                            str_pat.span,
                        ));
                    }

                    // Note: Basic struct field checking here if we wanted to
                    // For now, accept fields as long as they match the pattern checking
                    for field in &str_pat.fields {
                        let mut field_ty = SemanticType::Unknown;
                        if let Some(crate::symbol_table::Symbol::Struct {
                            fields: struct_fields,
                            ..
                        }) = self.symbol_table.lookup(&name)
                        {
                            if let Some(fty) = struct_fields.get(field.field_name) {
                                field_ty = fty.clone();
                            }
                        }

                        if let Some(ref p) = field.pattern {
                            self.check_pattern(p, &field_ty);
                        } else {
                            let symbol = crate::symbol_table::Symbol::Variable {
                                name: field.field_name.to_string(),
                                ty: field_ty,
                                is_const: false,
                                is_pub: false,
                                immut_let_line: None,
                            };
                            if self
                                .symbol_table
                                .declare(field.field_name.to_string(), symbol.clone())
                            {
                                self.model
                                    .resolved_symbols
                                    .insert((field.span, self.current_context.clone()), symbol);
                            }
                        }
                    }
                }
                false
            }
            Pattern::Enum(enum_pat) => {
                let mut type_env_for_substitution = None;
                if let SemanticType::GenericInstance {
                    ref base_name,
                    ref type_args,
                } = expected
                {
                    if let Some(crate::symbol_table::Symbol::Enum {
                        ref type_parameters,
                        ..
                    }) = self
                        .symbol_table
                        .lookup(base_name)
                        .or_else(|| self.model.types.get(base_name))
                    {
                        let mut env = std::collections::HashMap::new();
                        for (i, tp) in type_parameters.iter().enumerate() {
                            if i < type_args.len() {
                                env.insert(tp.name.clone(), type_args[i].clone());
                            }
                        }
                        type_env_for_substitution = Some(env);
                    }
                }

                if let Some(ref p) = enum_pat.payload {
                    let mut payload_ty = SemanticType::Unknown;
                    let enum_name_opt = if let SemanticType::Enum(ref name) = expected {
                        Some(name.clone())
                    } else if let SemanticType::GenericInstance { ref base_name, .. } = expected {
                        Some(base_name.clone())
                    } else {
                        enum_pat.enum_name.as_ref().map(|n| n.to_string())
                    };

                    if let Some(enum_name) = &enum_name_opt {
                        let variant_kind_opt = self
                            .symbol_table
                            .lookup(enum_name)
                            .or_else(|| self.model.types.get(enum_name))
                            .and_then(|sym| {
                                if let crate::symbol_table::Symbol::Enum { variants, .. } = sym {
                                    variants.get(enum_pat.variant_name).cloned()
                                } else {
                                    None
                                }
                            });
                        if let Some(variant_kind) = variant_kind_opt {
                            if let crate::symbol_table::EnumVariantKind::Tuple(types) = variant_kind
                            {
                                if types.len() == 1 {
                                    payload_ty = types[0].clone();
                                } else if types.len() > 1 {
                                    payload_ty = SemanticType::Tuple(types.clone());
                                }
                                if let Some(env) = &type_env_for_substitution {
                                    payload_ty = payload_ty.substitute(env);
                                }
                                let payload_sym = crate::symbol_table::Symbol::Variable {
                                    name: "$payload".to_string(),
                                    ty: payload_ty.clone(),
                                    is_const: false,
                                    is_pub: false,
                                    immut_let_line: None,
                                };
                                self.model.resolved_symbols.insert(
                                    (enum_pat.span, self.current_context.clone()),
                                    payload_sym,
                                );
                            } else if let crate::symbol_table::EnumVariantKind::Struct(fields) =
                                variant_kind
                            {
                                let mut anon_fields = Vec::new();
                                // We want deterministic order in the AnonymousStruct
                                let mut sorted_fields: Vec<_> = fields.iter().collect();
                                sorted_fields.sort_by_key(|(k, _)| *k);

                                for (k, v) in sorted_fields {
                                    let mut fty = v.clone();
                                    if let Some(env) = &type_env_for_substitution {
                                        fty = fty.substitute(env);
                                    }
                                    anon_fields.push((k.clone(), fty));
                                }
                                let payload_ty = SemanticType::AnonymousStruct(anon_fields);
                                let payload_sym = crate::symbol_table::Symbol::Variable {
                                    name: "$payload".to_string(),
                                    ty: payload_ty,
                                    is_const: false,
                                    is_pub: false,
                                    immut_let_line: None,
                                };
                                self.model.resolved_symbols.insert(
                                    (enum_pat.span, self.current_context.clone()),
                                    payload_sym,
                                );

                                if let Pattern::Struct(ref str_pat) = **p {
                                    for field in &str_pat.fields {
                                        let mut field_ty = SemanticType::Unknown;
                                        if let Some(fty) = fields.get(field.field_name) {
                                            field_ty = fty.clone();
                                            if let Some(env) = &type_env_for_substitution {
                                                field_ty = field_ty.substitute(env);
                                            }
                                        }
                                        if let Some(ref inner_p) = field.pattern {
                                            self.check_pattern(inner_p, &field_ty);
                                        } else {
                                            let symbol = crate::symbol_table::Symbol::Variable {
                                                name: field.field_name.to_string(),
                                                ty: field_ty,
                                                is_const: false,
                                                is_pub: false,
                                                immut_let_line: None,
                                            };
                                            if self.symbol_table.declare(
                                                field.field_name.to_string(),
                                                symbol.clone(),
                                            ) {
                                                self.model.resolved_symbols.insert(
                                                    (field.span, self.current_context.clone()),
                                                    symbol,
                                                );
                                            }
                                        }
                                    }
                                } else if let Pattern::Wildcard(_) = **p {
                                    // Ignore wildcard
                                }
                                return true;
                            }
                        }
                    }

                    // std Option/Result are structs: Some/Ok carry type arg 0, Err type arg 1.
                    if let SemanticType::GenericInstance {
                        base_name,
                        type_args,
                    } = expected
                    {
                        let idx = match (base_name.as_str(), enum_pat.variant_name) {
                            ("salivo.std.core.Option", "Some")
                            | ("salivo.std.core.Result", "Ok") => Some(0),
                            ("salivo.std.core.Result", "Err") => Some(1),
                            _ => None,
                        };
                        if let Some(t) = idx.and_then(|i| type_args.get(i)) {
                            payload_ty = t.clone();
                        }
                    }
                    if let Some(env) = &type_env_for_substitution {
                        payload_ty = payload_ty.substitute(env);
                    }
                    // Store the resolved payload type in resolved_symbols for the enum pattern
                    let payload_sym = crate::symbol_table::Symbol::Variable {
                        name: "$payload".to_string(),
                        ty: payload_ty.clone(),
                        is_const: false,
                        is_pub: false,
                        immut_let_line: None,
                    };
                    self.model
                        .resolved_symbols
                        .insert((enum_pat.span, self.current_context.clone()), payload_sym);
                    self.check_pattern(p, &payload_ty);
                }
                false
            }
            Pattern::Or(pats, span) => {
                if pats.is_empty() {
                    return false;
                }

                // First alternative populates the symbol table
                self.check_pattern(&pats[0], expected);

                // Collect the variables bound by the first alternative
                let mut first_vars = HashMap::new();
                Self::collect_pattern_vars(&pats[0], expected, self, &mut first_vars);

                // Check subsequent alternatives
                for pat in &pats[1..] {
                    let mut alt_vars = HashMap::new();
                    Self::collect_pattern_vars(pat, expected, self, &mut alt_vars);

                    if first_vars.len() != alt_vars.len() {
                        self.errors.push(SemanticError::new(
                            SemanticErrorKind::Custom(
                                "All alternatives in an or-pattern must bind the same variables"
                                    .to_string(),
                            ),
                            *span,
                        ));
                    } else {
                        for (name, ty) in &first_vars {
                            if let Some(alt_ty) = alt_vars.get(name) {
                                if ty != alt_ty
                                    && ty != &SemanticType::Unknown
                                    && alt_ty != &SemanticType::Unknown
                                {
                                    self.errors.push(SemanticError::new(
                                        SemanticErrorKind::TypeMismatch {
                                            expected: ty.to_string(),
                                            found: alt_ty.to_string(),
                                        },
                                        *span,
                                    ));
                                }
                            } else {
                                self.errors.push(SemanticError::new(
                                    SemanticErrorKind::Custom(format!(
                                        "Variable '{}' is not bound in all alternatives",
                                        name
                                    )),
                                    *span,
                                ));
                            }
                        }
                    }

                    // We must still type-check the alternative to ensure literals/structs match the expected type,
                    // but without polluting the symbol table with duplicate bindings.
                    // We can just run check_pattern in a dummy scope!
                    self.symbol_table.enter_scope();
                    self.check_pattern(pat, expected);
                    self.symbol_table.exit_scope();
                }

                false
            }
        }
    }

    /// Helper to collect variable bindings without modifying the main symbol table
    fn collect_pattern_vars(
        pattern: &salivo_frontend::ast::Pattern,
        expected: &SemanticType,
        analyzer: &mut SemanticAnalyzer,
        vars: &mut HashMap<String, SemanticType>,
    ) {
        use salivo_frontend::ast::Pattern;
        match pattern {
            Pattern::Identifier(id) => {
                vars.insert(id.name.to_string(), expected.clone());
            }
            Pattern::Tuple(tup) => {
                if let SemanticType::Tuple(ref element_types) = expected {
                    if tup.elements.len() == element_types.len() {
                        for (elem_pat, elem_ty) in tup.elements.iter().zip(element_types.iter()) {
                            Self::collect_pattern_vars(elem_pat, elem_ty, analyzer, vars);
                        }
                    }
                }
            }
            Pattern::Struct(str_pat) => {
                let mut struct_type_opt = None;
                if let Some(crate::symbol_table::Symbol::Struct { name, .. }) =
                    analyzer.symbol_table.lookup(str_pat.struct_name)
                {
                    struct_type_opt = Some(SemanticType::Struct(name.clone()));
                }
                if let Some(SemanticType::Struct(name)) = struct_type_opt {
                    for field in &str_pat.fields {
                        let mut field_ty = SemanticType::Unknown;
                        if let Some(crate::symbol_table::Symbol::Struct {
                            fields: struct_fields,
                            ..
                        }) = analyzer.symbol_table.lookup(&name)
                        {
                            if let Some(fty) = struct_fields.get(field.field_name) {
                                field_ty = fty.clone();
                            }
                        }
                        if let Some(ref p) = field.pattern {
                            Self::collect_pattern_vars(p, &field_ty, analyzer, vars);
                        } else {
                            vars.insert(field.field_name.to_string(), field_ty);
                        }
                    }
                }
            }
            Pattern::Enum(enum_pat) => {
                let mut type_env_for_substitution = None;
                if let SemanticType::GenericInstance {
                    ref base_name,
                    ref type_args,
                } = expected
                {
                    if let Some(crate::symbol_table::Symbol::Enum {
                        ref type_parameters,
                        ..
                    }) = analyzer
                        .symbol_table
                        .lookup(base_name)
                        .or_else(|| analyzer.model.types.get(base_name))
                    {
                        let mut env = std::collections::HashMap::new();
                        for (i, tp) in type_parameters.iter().enumerate() {
                            if i < type_args.len() {
                                env.insert(tp.name.clone(), type_args[i].clone());
                            }
                        }
                        type_env_for_substitution = Some(env);
                    }
                }

                if let Some(ref p) = enum_pat.payload {
                    let mut payload_ty = SemanticType::Unknown;
                    let enum_name_opt = if let SemanticType::Enum(ref name) = expected {
                        Some(name.clone())
                    } else if let SemanticType::GenericInstance { ref base_name, .. } = expected {
                        Some(base_name.clone())
                    } else {
                        enum_pat.enum_name.as_ref().map(|n| n.to_string())
                    };

                    if let Some(enum_name) = &enum_name_opt {
                        let variant_kind_opt = analyzer
                            .symbol_table
                            .lookup(enum_name)
                            .or_else(|| analyzer.model.types.get(enum_name))
                            .and_then(|sym| {
                                if let crate::symbol_table::Symbol::Enum { variants, .. } = sym {
                                    variants.get(enum_pat.variant_name).cloned()
                                } else {
                                    None
                                }
                            });

                        if let Some(variant_kind) = variant_kind_opt {
                            if let crate::symbol_table::EnumVariantKind::Tuple(types) = variant_kind
                            {
                                if types.len() == 1 {
                                    payload_ty = types[0].clone();
                                } else if types.len() > 1 {
                                    payload_ty = SemanticType::Tuple(types.clone());
                                }
                            } else if let crate::symbol_table::EnumVariantKind::Struct(fields) =
                                variant_kind
                            {
                                let mut anon_fields = Vec::new();
                                let mut sorted_fields: Vec<_> = fields.iter().collect();
                                sorted_fields.sort_by_key(|(k, _)| *k);
                                for (k, v) in sorted_fields {
                                    let mut fty = v.clone();
                                    if let Some(env) = &type_env_for_substitution {
                                        fty = fty.substitute(env);
                                    }
                                    anon_fields.push((k.clone(), fty));
                                }
                                payload_ty = SemanticType::AnonymousStruct(anon_fields);
                                let _ = &payload_ty;

                                if let Pattern::Struct(ref str_pat) = **p {
                                    for field in &str_pat.fields {
                                        let mut field_ty = SemanticType::Unknown;
                                        if let Some(fty) = fields.get(field.field_name) {
                                            field_ty = fty.clone();
                                            if let Some(env) = &type_env_for_substitution {
                                                field_ty = field_ty.substitute(env);
                                            }
                                        }
                                        if let Some(ref inner_p) = field.pattern {
                                            Self::collect_pattern_vars(
                                                inner_p, &field_ty, analyzer, vars,
                                            );
                                        } else {
                                            vars.insert(field.field_name.to_string(), field_ty);
                                        }
                                    }
                                }
                                return;
                            }
                        }
                    }
                    if let Some(env) = &type_env_for_substitution {
                        payload_ty = payload_ty.substitute(env);
                    }
                    Self::collect_pattern_vars(p, &payload_ty, analyzer, vars);
                }
            }
            Pattern::Or(pats, _) => {
                if !pats.is_empty() {
                    Self::collect_pattern_vars(&pats[0], expected, analyzer, vars);
                }
            }
            Pattern::Wildcard(_) | Pattern::Literal(_) | Pattern::Range(_) => {}
        }
    }

    pub fn resolve_trait_implementation(
        &self,
        target_ty: &SemanticType,
        expected_trait: &str,
    ) -> Option<TraitFormatterTarget> {
        let clean_name = match target_ty {
            SemanticType::Struct(n) => n.split('.').last().unwrap_or(n.as_str()),
            SemanticType::Enum(n) => n.split('.').last().unwrap_or(n.as_str()),
            SemanticType::GenericInstance { base_name, .. } => {
                base_name.split('.').last().unwrap_or(base_name.as_str())
            }
            SemanticType::Int => "int",
            SemanticType::Long => "long",
            SemanticType::Short => "short",
            SemanticType::Byte => "byte",
            SemanticType::Float => "float",
            SemanticType::Double => "double",
            SemanticType::Bool => "bool",
            SemanticType::Char => "char",
            SemanticType::String => "string",
            _ => return None,
        };
        // ── Short-circuit: String + Display/Debug → Primitive ──────────────
        // The `impl Display for String` returns `self` (a borrowed pointer),
        // but the backend assumes Custom formatters return freshly-allocated
        // memory and frees the result after interpolation.  Routing String
        // through the Primitive path avoids this use-after-free corruption.
        if matches!(target_ty, SemanticType::String)
            && (expected_trait == "Display" || expected_trait == "Debug")
        {
            if expected_trait == "Debug" {
                return Some(TraitFormatterTarget::DebugEscape);
            }
            return Some(TraitFormatterTarget::Primitive);
        }

        for impl_decl in &self.impl_registry {
            let matches_target = impl_decl.target_type.name == clean_name
                || impl_decl.target_type.name == target_ty.mangle_type_name()
                || (matches!(target_ty, SemanticType::String)
                    && (impl_decl.target_type.name == "String"
                        || impl_decl.target_type.name.ends_with(".String")));
            if matches_target
                && (impl_decl.trait_name == expected_trait
                    || impl_decl
                        .trait_name
                        .ends_with(&format!(".{}", expected_trait)))
            {
                let method_name = expected_trait.to_lowercase();
                let symbol = mangle_trait_method(clean_name, &impl_decl.trait_name, &method_name);
                return Some(TraitFormatterTarget::Custom(symbol));
            }
        }
        if matches!(
            target_ty,
            SemanticType::Int
                | SemanticType::Long
                | SemanticType::Short
                | SemanticType::Byte
                | SemanticType::Float
                | SemanticType::Double
                | SemanticType::Bool
                | SemanticType::Char
                | SemanticType::String
        ) {
            if expected_trait == "Debug"
                && matches!(target_ty, SemanticType::String | SemanticType::Char)
            {
                return Some(TraitFormatterTarget::DebugEscape);
            }
            if expected_trait == "Display" || expected_trait == "Debug" {
                return Some(TraitFormatterTarget::Primitive);
            }
        }
        None
    }

    // ── Iterator Invalidation Borrow Checker ─────────────────────────────────

    fn check_iterator_invalidation_in_block(&mut self, block: &'a Block<'a>) {
        let mut active_iterators: Vec<(String, String)> = Vec::new();
        let mut reported_spans = std::collections::HashSet::new();
        self.check_block_iterator_internal(block, &mut active_iterators, &mut reported_spans);
    }

    fn check_block_iterator_internal(
        &mut self,
        block: &'a Block<'a>,
        active_iterators: &mut Vec<(String, String)>,
        reported_spans: &mut std::collections::HashSet<Span>,
    ) {
        let initial_iter_count = active_iterators.len();

        for (i, stmt) in block.statements.iter().enumerate() {
            // 1. Register iterator creation or propagation
            match stmt {
                Statement::VariableDeclaration(v) => {
                    if let Some(init) = &v.initializer {
                        if let Some(src) = Self::get_iterator_source(init) {
                            active_iterators.push((v.name.to_string(), src.to_string()));
                        } else if let Expression::Identifier(id) = init {
                            if let Some((_, src)) =
                                active_iterators.iter().find(|(it, _)| it == id.name)
                            {
                                active_iterators.push((v.name.to_string(), src.clone()));
                            }
                        }
                    }
                }
                Statement::Expression(Expression::Assignment(a)) => {
                    if let Expression::Identifier(target_id) = &*a.target {
                        if let Some(src) = Self::get_iterator_source(&a.value) {
                            active_iterators.push((target_id.name.to_string(), src.to_string()));
                        } else if let Expression::Identifier(id) = &*a.value {
                            if let Some((_, src)) =
                                active_iterators.iter().find(|(it, _)| it == id.name)
                            {
                                active_iterators.push((target_id.name.to_string(), src.clone()));
                            }
                        }
                    }
                }
                _ => {}
            }

            // 2. Check if stmt mutates any collection currently borrowed by an active iterator
            for (it_name, coll_name) in active_iterators.iter() {
                let mutations = Self::find_mutations_in_stmt(stmt, coll_name);
                if !mutations.is_empty() {
                    // Condition A: it_name is referenced in any subsequent statement in this block
                    let used_later_in_block = block.statements[i + 1..]
                        .iter()
                        .any(|sub_stmt| Self::stmt_references_var(sub_stmt, it_name));

                    // Condition B: The current statement is a loop (while / for), and it_name is referenced in that loop
                    let used_in_loop = match stmt {
                        Statement::While(w) => {
                            Self::expr_references_var(&w.condition, it_name)
                                || Self::block_references_var(&w.body, it_name)
                        }
                        Statement::For(f) => {
                            f.condition
                                .as_ref()
                                .map_or(false, |c| Self::expr_references_var(c, it_name))
                                || f.increment
                                    .as_ref()
                                    .map_or(false, |inc| Self::expr_references_var(inc, it_name))
                                || Self::block_references_var(&f.body, it_name)
                        }
                        _ => false,
                    };

                    if used_later_in_block || used_in_loop {
                        for span in mutations {
                            if reported_spans.insert(span) {
                                self.report_error(
                                    SemanticErrorKind::LifetimeViolation(format!(
                                        "Cannot mutate collection '{}' while borrowed by active iterator '{}'; iterator would be invalidated",
                                        coll_name, it_name
                                    )),
                                    span,
                                );
                            }
                        }
                    }
                }
            }

            // 3. Recurse into nested blocks and control flow
            match stmt {
                Statement::If(if_stmt) => {
                    self.check_block_iterator_internal(
                        &if_stmt.then_branch,
                        active_iterators,
                        reported_spans,
                    );
                    if let Some(else_branch) = &if_stmt.else_branch {
                        if let Statement::Block(else_block) = &**else_branch {
                            self.check_block_iterator_internal(
                                else_block,
                                active_iterators,
                                reported_spans,
                            );
                        }
                    }
                }
                Statement::While(w) => {
                    self.check_block_iterator_internal(&w.body, active_iterators, reported_spans);
                }
                Statement::For(f) => {
                    self.check_block_iterator_internal(&f.body, active_iterators, reported_spans);
                }
                Statement::Block(b) => {
                    self.check_block_iterator_internal(b, active_iterators, reported_spans);
                }
                _ => {}
            }
        }

        active_iterators.truncate(initial_iter_count);
    }

    fn get_iterator_source<'b>(expr: &'b Expression<'b>) -> Option<&'b str> {
        match expr {
            Expression::FunctionCall(c) => {
                let iter_fn_names = [
                    "iter",
                    "vecIter",
                    "vec_iter",
                    "deqIter",
                    "deq_iter",
                    "dequeIter",
                    "deque_iter",
                    "mapIter",
                    "map_iter",
                    "setIter",
                    "set_iter",
                ];
                if let Expression::MemberAccess(m) = &*c.callee {
                    if iter_fn_names.contains(&m.member) {
                        if let Expression::Identifier(id) = &*m.object {
                            return Some(id.name);
                        }
                    }
                }
                let fn_name = match &*c.callee {
                    Expression::Identifier(id) => id.name.rsplit('.').next().unwrap_or(id.name),
                    Expression::MemberAccess(m) => m.member,
                    _ => "",
                };
                if iter_fn_names.contains(&fn_name) {
                    if let Some(first_arg) = c.arguments.first() {
                        match first_arg {
                            Expression::Identifier(id) => return Some(id.name),
                            Expression::MemberAccess(m) => {
                                if let Expression::Identifier(id) = &*m.object {
                                    return Some(id.name);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn find_mutations_in_stmt<'b>(stmt: &'b Statement<'b>, coll: &str) -> Vec<Span> {
        let mut spans = Vec::new();
        match stmt {
            Statement::Expression(Expression::Assignment(a)) => {
                if Self::is_target_var(&a.target, coll) {
                    spans.push(a.target.span());
                }
            }
            Statement::Expression(Expression::FunctionCall(c)) => {
                if Self::is_mutating_call(c, coll) {
                    spans.push(c.span);
                }
            }
            Statement::If(i) => {
                spans.extend(Self::find_mutations_in_block(&i.then_branch, coll));
                if let Some(el) = &i.else_branch {
                    spans.extend(Self::find_mutations_in_stmt(el, coll));
                }
            }
            Statement::While(w) => {
                spans.extend(Self::find_mutations_in_block(&w.body, coll));
            }
            Statement::For(f) => {
                if let Some(init) = &f.initializer {
                    spans.extend(Self::find_mutations_in_stmt(init, coll));
                }
                if let Some(inc) = &f.increment {
                    if let Expression::Assignment(a) = inc {
                        if Self::is_target_var(&a.target, coll) {
                            spans.push(a.target.span());
                        }
                    }
                }
                spans.extend(Self::find_mutations_in_block(&f.body, coll));
            }
            Statement::Block(b) => {
                spans.extend(Self::find_mutations_in_block(b, coll));
            }
            _ => {}
        }
        spans
    }

    fn find_mutations_in_block<'b>(block: &'b Block<'b>, coll: &str) -> Vec<Span> {
        let mut spans = Vec::new();
        for stmt in &block.statements {
            spans.extend(Self::find_mutations_in_stmt(stmt, coll));
        }
        spans
    }

    fn is_target_var(expr: &Expression, var: &str) -> bool {
        match expr {
            Expression::Identifier(id) => id.name == var,
            Expression::MemberAccess(m) => Self::is_target_var(&m.object, var),
            Expression::Index(idx) => Self::is_target_var(&idx.left, var),
            _ => false,
        }
    }

    fn is_mutating_call(c: &FunctionCall, coll: &str) -> bool {
        let fn_name = match &*c.callee {
            Expression::Identifier(id) => id.name.rsplit('.').next().unwrap_or(id.name),
            Expression::MemberAccess(m) => m.member,
            _ => return false,
        };
        let mutating_names = [
            "set",
            "vec_set",
            "sliceset",
            "slice_set",
            "push",
            "vec_push",
            "pushBack",
            "push_back",
            "pushFront",
            "push_front",
            "pop",
            "vec_pop",
            "popFront",
            "pop_front",
            "popBack",
            "pop_back",
            "remove",
            "swapRemove",
            "swap_remove",
            "insert",
            "take",
            "mapTake",
            "map_take",
            "put",
            "mapPut",
            "map_put",
            "delete",
            "mapDelete",
            "map_delete",
            "clear",
            "dequeClear",
            "deque_clear",
            "mapClear",
            "map_clear",
            "truncate",
            "reserve",
            "reserveExact",
            "reserve_exact",
            "resize",
            "add",
            "discard",
        ];
        if mutating_names.contains(&fn_name) {
            if let Some(first_arg) = c.arguments.first() {
                return Self::is_target_var(first_arg, coll);
            }
        }
        false
    }

    fn expr_references_var(expr: &Expression, var: &str) -> bool {
        match expr {
            Expression::Identifier(id) => id.name == var,
            Expression::Binary(b) => {
                Self::expr_references_var(&b.left, var) || Self::expr_references_var(&b.right, var)
            }
            Expression::Unary(u) => Self::expr_references_var(&u.right, var),
            Expression::Literal(_) => false,
            Expression::FunctionCall(c) => {
                Self::expr_references_var(&c.callee, var)
                    || c.arguments
                        .iter()
                        .any(|arg| Self::expr_references_var(arg, var))
            }
            Expression::MemberAccess(m) => Self::expr_references_var(&m.object, var),
            Expression::Assignment(a) => {
                Self::expr_references_var(&a.target, var)
                    || Self::expr_references_var(&a.value, var)
            }
            Expression::StructConstruction(s) => s
                .fields
                .iter()
                .any(|f| Self::expr_references_var(&f.value, var)),
            Expression::EnumConstruction(e) => match &e.payload {
                Some(salivo_frontend::ast::VariantConstructionPayload::Tuple(args)) => {
                    args.iter().any(|arg| Self::expr_references_var(arg, var))
                }
                Some(salivo_frontend::ast::VariantConstructionPayload::Struct(fields)) => fields
                    .iter()
                    .any(|f| Self::expr_references_var(&f.value, var)),
                None => false,
            },
            Expression::Index(idx) => {
                Self::expr_references_var(&idx.left, var)
                    || Self::expr_references_var(&idx.index, var)
            }
            Expression::Range(r) => {
                r.start
                    .as_ref()
                    .map_or(false, |s| Self::expr_references_var(s, var))
                    || r.end
                        .as_ref()
                        .map_or(false, |e| Self::expr_references_var(e, var))
            }
            Expression::Match(m) => {
                Self::expr_references_var(&m.target, var)
                    || m.arms
                        .iter()
                        .any(|arm| Self::expr_references_var(&arm.expression, var))
            }
            Expression::Await(a) => Self::expr_references_var(&a.target, var),
            Expression::Format(f) => f.segments.iter().any(|seg| match seg {
                salivo_frontend::ast::FormatSegment::Expression(e)
                | salivo_frontend::ast::FormatSegment::DebugExpression(e) => {
                    Self::expr_references_var(e, var)
                }
                salivo_frontend::ast::FormatSegment::Literal(_) => false,
            }),
            Expression::Try(t) => Self::expr_references_var(&t.expr, var),
            Expression::Block(b) => b
                .block
                .statements
                .iter()
                .any(|s| Self::stmt_references_var(s, var)),
        }
    }

    fn stmt_references_var(stmt: &Statement, var: &str) -> bool {
        match stmt {
            Statement::Expression(e) => Self::expr_references_var(e, var),
            Statement::VariableDeclaration(v) => v
                .initializer
                .as_ref()
                .map_or(false, |init| Self::expr_references_var(init, var)),
            Statement::ConstantDeclaration(c) => Self::expr_references_var(&c.initializer, var),
            Statement::Return(r) => r
                .value
                .as_ref()
                .map_or(false, |v| Self::expr_references_var(v, var)),
            Statement::If(i) => {
                Self::expr_references_var(&i.condition, var)
                    || Self::block_references_var(&i.then_branch, var)
                    || i.else_branch
                        .as_ref()
                        .map_or(false, |el| Self::stmt_references_var(el, var))
            }
            Statement::While(w) => {
                Self::expr_references_var(&w.condition, var)
                    || Self::block_references_var(&w.body, var)
            }
            Statement::For(f) => {
                f.initializer
                    .as_ref()
                    .map_or(false, |init| Self::stmt_references_var(init, var))
                    || f.condition
                        .as_ref()
                        .map_or(false, |c| Self::expr_references_var(c, var))
                    || f.increment
                        .as_ref()
                        .map_or(false, |inc| Self::expr_references_var(inc, var))
                    || Self::block_references_var(&f.body, var)
            }
            Statement::Block(b) => Self::block_references_var(b, var),
            _ => false,
        }
    }

    fn block_references_var(block: &Block, var: &str) -> bool {
        block
            .statements
            .iter()
            .any(|s| Self::stmt_references_var(s, var))
    }
}

// ── Tests ──────────────────────────────────────────────────────────────────

/// True when control cannot fall off the end of the block: a `return`, an `if`/`else` or `match` whose
/// every branch exits, an endless loop (`while (true)`, `for (;;)`) or a call that never returns
fn block_always_exits(block: &Block) -> bool {
    block.statements.iter().any(statement_always_exits)
}

/// A function body that ends in a `match` expression returns its value (no `return` needed)
fn function_body_returns(body: &Block) -> bool {
    block_always_exits(body)
        || matches!(
            body.statements.last(),
            Some(Statement::Expression(Expression::Match(_)))
        )
}

fn statement_always_exits(stmt: &Statement) -> bool {
    match stmt {
        Statement::Return(_) => true,
        Statement::Block(b) => block_always_exits(b),
        Statement::If(i) => {
            block_always_exits(&i.then_branch)
                && i.else_branch
                    .as_ref()
                    .is_some_and(|e| statement_always_exits(e))
        }
        Statement::While(w) => {
            matches!(&w.condition, Expression::Literal(Literal::Boolean(true, _)))
        }
        Statement::For(f) => {
            f.condition.is_none()
                || matches!(
                    &f.condition,
                    Some(Expression::Literal(Literal::Boolean(true, _)))
                )
        }
        Statement::Expression(e) => expression_always_exits(e),
        _ => false,
    }
}

fn expression_always_exits(expr: &Expression) -> bool {
    match expr {
        Expression::FunctionCall(c) => match &*c.callee {
            Expression::Identifier(id) => matches!(
                id.name,
                "panic" | "unreachable" | "abort" | "exit" | "todo" | "unimplemented"
            ),
            Expression::MemberAccess(m) => matches!(m.member, "panic" | "exit" | "abort"),
            _ => false,
        },
        Expression::Block(b) => block_always_exits(&b.block),
        Expression::Match(m) => {
            !m.arms.is_empty()
                && m.arms
                    .iter()
                    .all(|a| expression_always_exits(&a.expression))
        }
        _ => false,
    }
}

/// Type equality where a bare std type name (`Result`, `Vec`) equals the same name qualified by a
/// `salivo.std.*` module (`salivo.std.core.Result`): user code that does not import a std type by name
/// still names the std type, which a std function's signature spells qualified
fn same_type_up_to_std_module(a: &SemanticType, b: &SemanticType) -> bool {
    fn names_match(x: &str, y: &str) -> bool {
        if x == y {
            return true;
        }
        let (bare, qualified) = if x.contains('.') { (y, x) } else { (x, y) };
        !bare.contains('.')
            && qualified.starts_with("salivo.std.")
            && qualified.rsplit('.').next() == Some(bare)
    }
    match (a, b) {
        (
            SemanticType::GenericInstance {
                base_name: na,
                type_args: ta,
            },
            SemanticType::GenericInstance {
                base_name: nb,
                type_args: tb,
            },
        ) => {
            names_match(na, nb)
                && ta.len() == tb.len()
                && ta
                    .iter()
                    .zip(tb)
                    .all(|(x, y)| same_type_up_to_std_module(x, y))
        }
        (SemanticType::Struct(na), SemanticType::Struct(nb)) => names_match(na, nb),
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use salivo_frontend::lexer::core::Lexer;
    use salivo_frontend::parser::Parser;

    fn analyze_code(source: &str) -> Vec<SemanticError> {
        let lexer = Lexer::new(source);
        let tokens = lexer.lex().unwrap();
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("Failed to parse");
        let analyzer = SemanticAnalyzer::new();
        match analyzer.analyze(&program) {
            Ok(_) => vec![],
            Err(e) => e,
        }
    }

    fn analyze_code_model(source: &str) -> Result<SemanticModel, Vec<SemanticError>> {
        let lexer = Lexer::new(source);
        let tokens = lexer.lex().unwrap();
        let mut parser = Parser::new(tokens);
        let program = parser.parse().expect("Failed to parse");
        let analyzer = SemanticAnalyzer::new();
        analyzer.analyze(&program)
    }

    // ── Existing Tests ─────────────────────────────────────────────────────

    #[test]
    fn test_valid_declarations_and_types() {
        let errs = analyze_code(
            r#"
            int age = 20;
            string name = "alex";
            bool is_admin = true;
            
            func add(int a, int b) -> int {
                return a + b;
            }
            
            func main() {
                int sum = add(age, 10);
                outln(name);
            }
        "#,
        );
        assert!(
            errs.is_empty(),
            "Expected no semantic errors, got {:?}",
            errs
        );
    }

    #[test]
    fn test_type_mismatch() {
        let errs = analyze_code("int age = \"hello\";");
        assert_eq!(errs.len(), 1);
        assert!(matches!(
            errs[0].kind,
            SemanticErrorKind::TypeMismatch { .. }
        ));
    }

    #[test]
    fn test_undeclared_variable() {
        let errs = analyze_code("outln(missing_var);");
        assert_eq!(errs.len(), 1);
        assert!(matches!(
            errs[0].kind,
            SemanticErrorKind::UndeclaredVariable(_)
        ));
    }

    #[test]
    fn test_constant_reassignment() {
        let errs = analyze_code(
            r#"
            const PI = 3.14;
            func main() {
                PI = 3.14159;
            }
        "#,
        );
        assert_eq!(errs.len(), 1);
        assert!(matches!(
            errs[0].kind,
            SemanticErrorKind::ConstantReassignment(_)
        ));
    }

    #[test]
    fn test_wrong_argument_count() {
        let errs = analyze_code(
            r#"
            func add(int a, int b) -> int { return a + b; }
            func main() {
                add(1);
            }
        "#,
        );
        assert_eq!(errs.len(), 1);
        assert!(matches!(
            errs[0].kind,
            SemanticErrorKind::WrongArgumentCount {
                expected: 2,
                found: 1
            }
        ));
    }

    #[test]
    fn test_struct_member_access() {
        let errs = analyze_code(
            r#"
            struct User {
                string name,
                int age
            }
            func main() {
                User u;
                u.age = 30;
            }
        "#,
        );
        assert!(
            errs.is_empty(),
            "Expected no semantic errors, got {:?}",
            errs
        );
    }

    #[test]
    fn test_invalid_member_access() {
        let errs = analyze_code(
            r#"
            struct User {
                string name
            }
            func main() {
                User u;
                u.age = 30;
            }
        "#,
        );
        assert_eq!(errs.len(), 1);
        assert!(matches!(errs[0].kind, SemanticErrorKind::NoSuchMember(..)));
    }

    // ── Trait System Tests ─────────────────────────────────────────────────────────────────

    #[test]
    fn test_trait_conflicting_implementations() {
        let errs = analyze_code(
            r#"
            trait Display { func show(self); }
            struct A {}
            impl Display for A { func show(self) {} }
            impl Display for A { func show(self) {} }
        "#,
        );
        assert_eq!(errs.len(), 1);
        assert!(matches!(
            errs[0].kind,
            SemanticErrorKind::ConflictingImplementations { .. }
        ));
    }

    #[test]
    fn test_trait_duplicate_method() {
        let errs = analyze_code(
            r#"
            trait Display {
                func show(self);
                func show(self);
            }
        "#,
        );
        assert_eq!(errs.len(), 1);
        assert!(matches!(
            errs[0].kind,
            SemanticErrorKind::DuplicateDeclaration(..)
        ));
    }

    #[test]
    fn test_impl_duplicate_method() {
        let errs = analyze_code(
            r#"
            trait Display { func show(self); }
            struct A {}
            impl Display for A {
                func show(self) {}
                func show(self) {}
            }
        "#,
        );
        assert_eq!(errs.len(), 1);
        assert!(matches!(
            errs[0].kind,
            SemanticErrorKind::DuplicateDeclaration(..)
        ));
    }

    #[test]
    fn test_ambiguous_method() {
        let errs = analyze_code(
            r#"
            trait Display { func show(self); }
            trait Debug { func show(self); }
            struct A {}
            impl Display for A { func show(self) {} }
            impl Debug for A { func show(self) {} }
            
            func main() {
                A a;
                a.show();
            }
        "#,
        );
        assert_eq!(errs.len(), 1);
        assert!(matches!(
            errs[0].kind,
            SemanticErrorKind::AmbiguousMethodResolution { .. }
        ));
    }

    #[test]
    fn test_trait_missing_method() {
        let errs = analyze_code(
            r#"
            trait Display { func show(self); }
            struct A {}
            impl Display for A {}
        "#,
        );
        assert_eq!(errs.len(), 1);
        assert!(matches!(
            errs[0].kind,
            SemanticErrorKind::MissingTraitMethod { .. }
        ));
    }

    #[test]
    fn test_trait_signature_mismatch() {
        let errs = analyze_code(
            r#"
            trait Clone { func clone(self) -> int; }
            struct A {}
            impl Clone for A {
                func clone(self, int extra) -> int { return 0; }
            }
        "#,
        );
        assert_eq!(errs.len(), 1);
        assert!(matches!(
            errs[0].kind,
            SemanticErrorKind::SignatureMismatch { .. }
        ));
    }

    #[test]
    fn test_trait_method_resolution() {
        let errs = analyze_code(
            r#"
            trait Display { func show(self); }
            struct A {}
            impl Display for A { func show(self) {} }
            func main() {
                A a;
                a.show();
            }
        "#,
        );
        assert!(
            errs.is_empty(),
            "Expected no semantic errors, got {:?}",
            errs
        );
    }

    // ── Generic Monomorphization Tests ─────────────────────────────────────

    #[test]
    fn test_generic_identity_function() {
        let model = analyze_code_model(
            r#"
            func identity<T>(T x) -> T {
                return x;
            }
            func main() {
                int a = identity::<int>(42);
            }
        "#,
        )
        .expect("Should analyze without errors");

        // Should produce exactly one instantiation: identity_int
        let func_insts: Vec<_> = model
            .instantiations
            .iter()
            .filter(|i| i.kind == InstantiationKind::Function)
            .collect();
        assert_eq!(func_insts.len(), 1);
        assert!(func_insts[0].mangled_name.ends_with("identity_int"));
        assert_eq!(func_insts[0].original_name, "identity");
    }

    #[test]
    fn test_generic_multiple_instantiations() {
        let model = analyze_code_model(
            r#"
            func identity<T>(T x) -> T {
                return x;
            }
            func main() {
                int a = identity::<int>(42);
                float b = identity::<float>(3.14);
            }
        "#,
        )
        .expect("Should analyze without errors");

        let func_insts: Vec<_> = model
            .instantiations
            .iter()
            .filter(|i| i.kind == InstantiationKind::Function)
            .collect();
        assert_eq!(func_insts.len(), 2);

        let names: Vec<_> = func_insts.iter().map(|i| i.mangled_name.as_str()).collect();
        assert!(names.iter().any(|n| n.ends_with("identity_int")));
        assert!(names.iter().any(|n| n.ends_with("identity_float")));
    }

    #[test]
    fn test_generic_repeated_instantiations_cached() {
        let model = analyze_code_model(
            r#"
            func identity<T>(T x) -> T {
                return x;
            }
            func main() {
                int a = identity::<int>(1);
                int b = identity::<int>(2);
                int c = identity::<int>(3);
            }
        "#,
        )
        .expect("Should analyze without errors");

        // Even though identity::<int> is called 3 times, only 1 instantiation
        let func_insts: Vec<_> = model
            .instantiations
            .iter()
            .filter(|i| i.kind == InstantiationKind::Function)
            .collect();
        assert_eq!(
            func_insts.len(),
            1,
            "Cache should prevent duplicate instantiations"
        );
        assert!(func_insts[0].mangled_name.ends_with("identity_int"));
    }

    #[test]
    fn test_generic_multiple_type_parameters() {
        let model = analyze_code_model(
            r#"
            func pair<A, B>(A a, B b) -> A {
                return a;
            }
            func main() {
                int x = pair::<int, string>(42, "hello");
            }
        "#,
        )
        .expect("Should analyze without errors");

        let func_insts: Vec<_> = model
            .instantiations
            .iter()
            .filter(|i| i.kind == InstantiationKind::Function)
            .collect();
        assert_eq!(func_insts.len(), 1);
        assert!(func_insts[0].mangled_name.ends_with("pair_int_string"));
    }

    #[test]
    fn test_generic_argument_mismatch() {
        let errs = analyze_code(
            r#"
            func identity<T>(T x) -> T {
                return x;
            }
            func main() {
                identity::<int, string>(42);
            }
        "#,
        );
        assert!(!errs.is_empty());
        assert!(errs
            .iter()
            .any(|e| matches!(e.kind, SemanticErrorKind::GenericArgumentMismatch { .. })));
    }

    #[test]
    fn test_generic_return_type_substitution() {
        let errs = analyze_code(
            r#"
            func identity<T>(T x) -> T {
                return x;
            }
            func main() {
                int a = identity::<int>(42);
            }
        "#,
        );
        assert!(errs.is_empty(), "Expected no errors, got {:?}", errs);
    }

    #[test]
    fn test_name_mangling_deterministic() {
        // Verify the mangling function directly
        assert_eq!(mangle_generic_name("Vec", &[SemanticType::Int]), "Vec_int");
        assert_eq!(
            mangle_generic_name("Result", &[SemanticType::Int, SemanticType::String]),
            "Result_int_string"
        );
        assert_eq!(
            mangle_generic_name(
                "HashMap",
                &[
                    SemanticType::String,
                    SemanticType::GenericInstance {
                        base_name: "Vec".to_string(),
                        type_args: vec![SemanticType::Int],
                    }
                ]
            ),
            "HashMap_string_Vec_int"
        );
    }

    #[test]
    fn test_generic_struct_instantiation() {
        // The parser currently doesn't support `Wrapper<int> w;` as a variable declaration.
        // Instead, we test that struct templates with type params are correctly collected
        // and that the mangling function works correctly for structs.
        let model = analyze_code_model(
            r#"
            struct Wrapper<T> {
                T value
            }
            func main() {
                outln("hello");
            }
        "#,
        )
        .expect("Should analyze without errors");

        // The struct template should be collected but not instantiated
        // (no code actually uses Wrapper<int>)
        let struct_insts: Vec<_> = model
            .instantiations
            .iter()
            .filter(|i| i.kind == InstantiationKind::Struct)
            .collect();
        assert_eq!(
            struct_insts.len(),
            0,
            "No struct instantiation without usage"
        );
    }

    #[test]
    fn test_mangle_type_name() {
        assert_eq!(SemanticType::Int.mangle_type_name(), "int");
        assert_eq!(SemanticType::Float.mangle_type_name(), "float");
        assert_eq!(SemanticType::Double.mangle_type_name(), "double");
        assert_eq!(SemanticType::String.mangle_type_name(), "string");
        assert_eq!(SemanticType::Bool.mangle_type_name(), "bool");
        assert_eq!(SemanticType::Void.mangle_type_name(), "void");
        assert_eq!(
            SemanticType::Struct("Foo".to_string()).mangle_type_name(),
            "Foo"
        );

        let nested = SemanticType::GenericInstance {
            base_name: "Vec".to_string(),
            type_args: vec![SemanticType::Int],
        };
        assert_eq!(nested.mangle_type_name(), "Vec_int");
    }

    #[test]
    fn test_exhaustiveness_missing_pattern() {
        let errs = analyze_code(
            r#"
            func main() {
                bool flag = true;
                int x = match flag {
                    true => 1,
                };
            }
        "#,
        );
        assert!(!errs.is_empty(), "Expected error for missing pattern");
        assert!(errs.iter().any(|e| matches!(e.kind, SemanticErrorKind::Custom(ref msg) if msg.contains("Non-exhaustive"))));
    }

    #[test]
    fn test_exhaustiveness_unreachable_pattern() {
        let errs = analyze_code(
            r#"
            func main() {
                int code = match 1 {
                    _ => 1,
                    5 => 5,
                };
            }
        "#,
        );
        assert!(!errs.is_empty(), "Expected error for unreachable pattern");
        assert!(errs.iter().any(
            |e| matches!(e.kind, SemanticErrorKind::Custom(ref msg) if msg.contains("Unreachable"))
        ));
    }

    #[test]
    #[ignore]
    fn test_exhaustiveness_nested_struct() {
        let errs = analyze_code(
            r#"
            struct Pair { bool a, bool b }
            func main() {
                Pair p;
                int x = match p {
                    Pair { a: true, b: true } => 1,
                    Pair { a: true, b: false } => 2,
                    Pair { a: false, b: _ } => 3,
                };
            }
        "#,
        );
        assert!(errs.is_empty(), "Expected no error, got {:?}", errs);
    }

    #[test]
    fn test_exhaustiveness_nested_struct_missing() {
        let errs = analyze_code(
            r#"
            struct Pair { bool a, bool b }
            func main() {
                Pair p;
                int x = match p {
                    Pair { a: true, b: true } => 1,
                    Pair { a: false, b: _ } => 3,
                };
            }
        "#,
        );
        assert!(!errs.is_empty());
        assert!(errs.iter().any(|e| matches!(e.kind, SemanticErrorKind::Custom(ref msg) if msg.contains("Non-exhaustive"))));
    }

    #[test]
    #[ignore]
    fn test_exhaustiveness_nested_enum() {
        let errs = analyze_code(
            r#"
            enum Result { Ok(bool), Err }
            enum Option { Some(Result), None }
            
            func main() {
                Option opt;
                int x = match opt {
                    Option::Some(Result::Ok(true)) => 1,
                    Option::Some(Result::Ok(false)) => 2,
                    Option::Some(Result::Err) => 3,
                    Option::None => 4,
                };
            }
        "#,
        );
        assert!(errs.is_empty(), "Expected no error, got {:?}", errs);
    }

    #[test]
    fn test_exhaustiveness_nested_enum_missing() {
        let errs = analyze_code(
            r#"
            enum Result { Ok(bool), Err }
            enum Option { Some(Result), None }
            
            func main() {
                Option opt;
                int x = match opt {
                    Option::Some(Result::Ok(true)) => 1,
                    Option::Some(Result::Err) => 3,
                    Option::None => 4,
                };
            }
        "#,
        );
        assert!(!errs.is_empty());
        assert!(errs.iter().any(|e| matches!(e.kind, SemanticErrorKind::Custom(ref msg) if msg.contains("Non-exhaustive"))));
    }

    #[test]
    fn test_iterator_invalidation_detected() {
        let errs = analyze_code(
            r#"
            struct Vec { int buf }
            struct VecIterator { int cursor }
            func iter(v: Vec) -> VecIterator { return VecIterator { cursor: 0 }; }
            func push(v: Vec, x: int) -> Vec { return v; }
            func next(it: VecIterator) -> int { return 0; }

            func main() {
                let mut v = Vec { buf: 0 };
                v = push(v, 1);
                let it = iter(v);
                v = push(v, 2);
                let n = next(it);
            }
        "#,
        );
        assert!(
            !errs.is_empty(),
            "Expected error for mutating collection while borrowed by iterator"
        );
        assert!(errs.iter().any(|e| matches!(e.kind, SemanticErrorKind::LifetimeViolation(ref msg) if msg.contains("Cannot mutate collection 'v' while borrowed by active iterator 'it'"))));
    }

    #[test]
    fn test_iterator_invalidation_nll_allowed() {
        let errs = analyze_code(
            r#"
            struct Vec { int buf }
            struct VecIterator { int cursor }
            func iter(v: Vec) -> VecIterator { return VecIterator { cursor: 0 }; }
            func push(v: Vec, x: int) -> Vec { return v; }
            func next(it: VecIterator) -> int { return 0; }

            func main() {
                let mut v = Vec { buf: 0 };
                v = push(v, 1);
                let it = iter(v);
                let n = next(it);
                v = push(v, 2);
            }
        "#,
        );
        assert!(errs.is_empty(), "Expected no error under NLL: {:?}", errs);
    }

    #[test]
    fn test_shadowed_non_generic_function_with_type_arguments() {
        let errs = analyze_code(
            r#"
            func add(int a, int b) -> int { return a + b; }
            func main() {
                add<int>(1, 2);
            }
        "#,
        );
        assert!(!errs.is_empty());
        assert!(errs.iter().any(|e| matches!(
            e.kind,
            SemanticErrorKind::GenericArgumentMismatch {
                expected: 0,
                found: 1
            } | SemanticErrorKind::Custom(_)
        )));
    }

    #[test]
    fn test_iterator_invalidation_loop_detected() {
        let errs = analyze_code(
            r#"
            struct Vec { int buf }
            struct VecIterator { int cursor }
            func iter(v: Vec) -> VecIterator { return VecIterator { cursor: 0 }; }
            func push(v: Vec, x: int) -> Vec { return v; }
            func next(it: VecIterator) -> int { return 0; }

            func main() {
                let mut v = Vec { buf: 0 };
                let it = iter(v);
                while (true) {
                    let n = next(it);
                    v = push(v, 1);
                }
            }
        "#,
        );
        assert!(
            !errs.is_empty(),
            "Expected error for mutating collection in loop with active iterator"
        );
        assert!(errs.iter().any(|e| matches!(e.kind, SemanticErrorKind::LifetimeViolation(ref msg) if msg.contains("Cannot mutate collection 'v' while borrowed by active iterator 'it'"))));
    }

    #[test]
    fn test_iterator_invalidation_hashmap_detected() {
        let errs = analyze_code(
            r#"
            struct Map { int table }
            struct MapIterator { int cursor }
            func mapIter(m: Map) -> MapIterator { return MapIterator { cursor: 0 }; }
            func put(m: Map, k: string, v: int) -> Map { return m; }
            func next(it: MapIterator) -> int { return 0; }

            func main() {
                let mut m = Map { table: 0 };
                m = put(m, "a", 1);
                let it = mapIter(m);
                m = put(m, "b", 2);
                let n = next(it);
            }
        "#,
        );
        assert!(
            !errs.is_empty(),
            "Expected error for mutating hashmap with active iterator"
        );
        assert!(errs.iter().any(|e| matches!(e.kind, SemanticErrorKind::LifetimeViolation(ref msg) if msg.contains("Cannot mutate collection 'm' while borrowed by active iterator 'it'"))));
    }

    #[test]
    fn test_iterator_invalidation_inplace_mutation_detected() {
        let errs = analyze_code(
            r#"
            struct Vec { int buf }
            struct VecIterator { int cursor }
            func iter(v: Vec) -> VecIterator { return VecIterator { cursor: 0 }; }
            func set(v: Vec, idx: int, x: int) { }
            func next(it: VecIterator) -> int { return 0; }

            func main() {
                let mut v = Vec { buf: 0 };
                let it = iter(v);
                set(v, 0, 99);
                let n = next(it);
            }
        "#,
        );
        assert!(
            !errs.is_empty(),
            "Expected error for in-place mutation of collection with active iterator"
        );
        assert!(errs.iter().any(|e| matches!(e.kind, SemanticErrorKind::LifetimeViolation(ref msg) if msg.contains("Cannot mutate collection 'v' while borrowed by active iterator 'it'"))));
    }
}
