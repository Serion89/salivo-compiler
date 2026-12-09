// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::types::{GenericParameterConstraint, SemanticType};
use std::collections::HashMap;

/// A struct's fields in declaration order: the order of its members in memory
pub type FieldMap = indexmap::IndexMap<String, SemanticType>;

/// The runtime structs of salivo.std (collections, core, mem, task, runtime, strings, sync): the
/// backend addresses their fields by fixed indices in alphabetical order
const RUNTIME_STRUCTS: &[&str] = &[
    "Vec",
    "VecIterator",
    "Deque",
    "VecDeque",
    "DequeIterator",
    "LinkedList",
    "HashMap",
    "MapIterator",
    "HashSet",
    "SetIterator",
    "BinaryHeap",
    "BTreeMap",
    "BTreeSet",
    "Queue",
    "Stack",
    "Option",
    "Result",
    "RawPtr",
    "NonNull",
    "Slice",
    "Span",
    "Box",
    "Arc",
    "Weak",
    "Arena",
    "Waker",
    "Context",
    "Task",
    "PendingTask",
    "TaskScope",
    "CancellationToken",
    "Runtime",
    "Channel",
    "TcpListener",
    "TcpStream",
    "UdpSocket",
    "AsyncFile",
    "Buffer",
    "Datagram",
    "TextChannel",
    "OwnedStream",
    "OwnedListener",
    "OwnedUdp",
    "OwnedFile",
    "OwnedChannel",
    "ScopedTask",
    "ByteSlice",
    "StrSlice",
    "String",
    "CharIterator",
    "Mutex",
    "MutexGuard",
    "RwLock",
    "ReadGuard",
    "WriteGuard",
    "Condvar",
    "Sender",
    "Receiver",
    "AtomicInt",
    "AtomicBool",
];

/// Puts a struct's fields in their memory order: declaration order, except the structs of salivo.std
/// (`salivo.std.collections.Vec`, `salivo.std.core.Option_T`) and the unqualified instantiations of its
/// runtime structs (`Option_string`), which keep the alphabetical order the backend indexes them by.
/// User structs and their instantiations are module-qualified (`app.Stack_int`).
pub fn order_struct_fields(struct_name: &str, fields: &mut FieldMap) {
    let base = struct_name.split(['_', '<']).next().unwrap_or(struct_name);
    if struct_name.starts_with("salivo.std.") || RUNTIME_STRUCTS.contains(&base) {
        fields.sort_keys();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnumVariantKind {
    Unit,
    Tuple(Vec<SemanticType>),
    Struct(HashMap<String, SemanticType>),
}

impl EnumVariantKind {
    pub fn substitute(&self, env: &HashMap<String, SemanticType>) -> Self {
        match self {
            EnumVariantKind::Unit => EnumVariantKind::Unit,
            EnumVariantKind::Tuple(tys) => {
                EnumVariantKind::Tuple(tys.iter().map(|ty| ty.substitute(env)).collect())
            }
            EnumVariantKind::Struct(fields) => {
                let mut new_fields = HashMap::new();
                for (name, ty) in fields {
                    new_fields.insert(name.clone(), ty.substitute(env));
                }
                EnumVariantKind::Struct(new_fields)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Symbol {
    Variable {
        name: String,
        ty: SemanticType,
        is_const: bool,
        is_pub: bool,
        immut_let_line: Option<usize>,
    },
    Function {
        name: String,
        type_parameters: Vec<GenericParameterConstraint>,
        params: Vec<SemanticType>,
        return_type: SemanticType,
        is_pub: bool,
    },
    Struct {
        name: String,
        type_parameters: Vec<GenericParameterConstraint>,
        fields: FieldMap,
        is_pub: bool,
    },
    Enum {
        name: String,
        type_parameters: Vec<GenericParameterConstraint>,
        variants: HashMap<String, EnumVariantKind>,
        is_pub: bool,
    },
    Trait {
        name: String,
        type_parameters: Vec<GenericParameterConstraint>,
        associated_types: Vec<String>,
        methods: HashMap<String, (SemanticType, bool)>, // Method signatures + has_default flag
    },
}

impl Symbol {
    pub fn get_type(&self) -> SemanticType {
        match self {
            Symbol::Variable { ty, .. } => ty.clone(),
            Symbol::Function {
                type_parameters,
                params,
                return_type,
                ..
            } => SemanticType::Function {
                type_parameters: type_parameters.clone(),
                params: params.clone(),
                return_type: Box::new(return_type.clone()),
            },
            Symbol::Struct { name, .. } => SemanticType::Struct(name.clone()),
            Symbol::Enum { name, .. } => SemanticType::Enum(name.clone()),
            Symbol::Trait { .. } => SemanticType::Unknown,
        }
    }

    pub fn is_pub(&self) -> bool {
        match self {
            Symbol::Variable { is_pub, .. } => *is_pub,
            Symbol::Function { is_pub, .. } => *is_pub,
            Symbol::Struct { is_pub, .. } => *is_pub,
            Symbol::Enum { is_pub, .. } => *is_pub,
            Symbol::Trait { .. } => true, // Traits are always public for now
        }
    }
}

#[derive(Debug, Clone)]
pub struct Scope {
    symbols: HashMap<String, Symbol>,
}

impl Default for Scope {
    fn default() -> Self {
        Self::new()
    }
}

impl Scope {
    pub fn new() -> Self {
        Self {
            symbols: HashMap::new(),
        }
    }

    pub fn declare(&mut self, name: String, symbol: Symbol) -> bool {
        if let std::collections::hash_map::Entry::Vacant(e) = self.symbols.entry(name) {
            e.insert(symbol);
            true
        } else {
            false
        }
    }

    pub fn update(&mut self, name: String, symbol: Symbol) {
        self.symbols.insert(name, symbol);
    }

    pub fn lookup(&self, name: &str) -> Option<&Symbol> {
        self.symbols.get(name)
    }
}

#[derive(Debug)]
pub struct SymbolTable {
    scopes: Vec<Scope>,
}

impl Default for SymbolTable {
    fn default() -> Self {
        Self::new()
    }
}

impl SymbolTable {
    pub fn new() -> Self {
        Self {
            scopes: vec![Scope::new()], // Global scope
        }
    }

    pub fn enter_scope(&mut self) {
        self.scopes.push(Scope::new());
    }

    pub fn depth(&self) -> usize {
        self.scopes.len()
    }

    pub fn exit_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    pub fn declare(&mut self, name: String, symbol: Symbol) -> bool {
        self.scopes.last_mut().unwrap().declare(name, symbol)
    }

    pub fn update(&mut self, name: String, symbol: Symbol) {
        self.scopes.last_mut().unwrap().update(name, symbol)
    }

    pub fn update_global(&mut self, name: String, symbol: Symbol) {
        self.scopes[0].update(name, symbol);
    }

    pub fn declare_global(&mut self, name: String, symbol: Symbol) -> bool {
        self.scopes[0].declare(name, symbol)
    }

    pub fn lookup_local(&self, name: &str) -> Option<&Symbol> {
        for scope in self.scopes.iter().skip(1).rev() {
            if let Some(symbol) = scope.lookup(name) {
                return Some(symbol);
            }
        }
        None
    }

    pub fn lookup(&self, name: &str) -> Option<&Symbol> {
        for scope in self.scopes.iter().rev() {
            if let Some(symbol) = scope.lookup(name) {
                return Some(symbol);
            }
        }
        None
    }

    pub fn lookup_global(&self, name: &str) -> Option<&Symbol> {
        self.scopes[0].lookup(name)
    }

    pub fn iter_global(&self) -> impl Iterator<Item = (&String, &Symbol)> {
        self.scopes.first().unwrap().symbols.iter()
    }
}
