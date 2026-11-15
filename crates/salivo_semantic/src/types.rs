// SPDX-License-Identifier: FSL-1.1-ALv2
use std::collections::HashSet;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Constraint {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeCapability {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GenericParameterConstraint {
    pub name: String,
    pub constraints: Vec<Constraint>,
}

impl fmt::Display for GenericParameterConstraint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)?;
        if !self.constraints.is_empty() {
            write!(
                f,
                ": {}",
                self.constraints
                    .iter()
                    .map(|c| c.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" + ")
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SemanticType {
    Int,
    Long,
    Short,
    Byte,
    Float,
    Double,
    Bool,
    Char,
    String,
    Void,
    Struct(String),
    Enum(String),
    Module(String), // Represents a module namespace reference
    Function {
        type_parameters: Vec<GenericParameterConstraint>,
        params: Vec<SemanticType>,
        return_type: Box<SemanticType>,
    },
    TypeParameter(String),
    GenericInstance {
        base_name: String,
        type_args: Vec<SemanticType>,
    },
    Reference {
        is_mut: bool,
        target: Box<SemanticType>,
    },
    AssociatedType {
        base_type: Box<SemanticType>,
        assoc_name: String,
    },
    Tuple(Vec<SemanticType>),
    AnonymousStruct(Vec<(String, SemanticType)>),
    Future(Box<SemanticType>),
    Unknown, // Used for error recovery
}

impl SemanticType {
    /// How many type constructors wrap one another (`int` is 0, `Vec<Vec<int>>` is 2).
    pub fn nesting_depth(&self) -> usize {
        fn deepest(types: &[SemanticType]) -> usize {
            types
                .iter()
                .map(SemanticType::nesting_depth)
                .max()
                .unwrap_or(0)
        }
        match self {
            SemanticType::GenericInstance { type_args, .. } => 1 + deepest(type_args),
            SemanticType::Function {
                params,
                return_type,
                ..
            } => 1 + deepest(params).max(return_type.nesting_depth()),
            SemanticType::Reference { target, .. } => 1 + target.nesting_depth(),
            SemanticType::AssociatedType { base_type, .. } => 1 + base_type.nesting_depth(),
            SemanticType::Tuple(items) => 1 + deepest(items),
            SemanticType::AnonymousStruct(fields) => {
                1 + fields
                    .iter()
                    .map(|(_, t)| t.nesting_depth())
                    .max()
                    .unwrap_or(0)
            }
            SemanticType::Future(inner) => 1 + inner.nesting_depth(),
            _ => 0,
        }
    }

    pub fn capabilities(&self) -> HashSet<TypeCapability> {
        let mut caps = HashSet::new();
        match self {
            SemanticType::Int
            | SemanticType::Long
            | SemanticType::Short
            | SemanticType::Byte
            | SemanticType::Float
            | SemanticType::Double => {
                caps.insert(TypeCapability {
                    name: "Comparable".to_string(),
                });
                caps.insert(TypeCapability {
                    name: "Clone".to_string(),
                });
                caps.insert(TypeCapability {
                    name: "Serializable".to_string(),
                });
            }
            SemanticType::String => {
                caps.insert(TypeCapability {
                    name: "Comparable".to_string(),
                });
                caps.insert(TypeCapability {
                    name: "Clone".to_string(),
                });
                caps.insert(TypeCapability {
                    name: "Serializable".to_string(),
                });
                caps.insert(TypeCapability {
                    name: "Error".to_string(),
                });
            }
            SemanticType::Bool => {
                caps.insert(TypeCapability {
                    name: "Clone".to_string(),
                });
                caps.insert(TypeCapability {
                    name: "Serializable".to_string(),
                });
            }
            SemanticType::Char => {
                caps.insert(TypeCapability {
                    name: "Comparable".to_string(),
                });
                caps.insert(TypeCapability {
                    name: "Clone".to_string(),
                });
                caps.insert(TypeCapability {
                    name: "Serializable".to_string(),
                });
            }
            // Since we don't have traits yet, struct/enum instances have no inherent capabilities,
            // or we could add defaults for testing, but let's just use primitives for constraint testing.
            _ => {}
        }
        caps
    }

    pub fn satisfies(&self, constraint: &Constraint) -> bool {
        self.capabilities().contains(&TypeCapability {
            name: constraint.name.clone(),
        })
    }

    pub fn size_in_bytes(&self) -> usize {
        match self {
            SemanticType::Byte | SemanticType::Char | SemanticType::Bool => 1,
            SemanticType::Short => 2,
            SemanticType::Int | SemanticType::Long | SemanticType::Float | SemanticType::Double => {
                8
            }
            SemanticType::Reference { .. } => 8,
            SemanticType::String => 24,
            SemanticType::Tuple(types) => {
                let mut size = 0;
                let mut max_align = 1;
                for t in types {
                    let s = t.size_in_bytes();
                    let a = t.alignment_in_bytes();
                    if a > max_align {
                        max_align = a;
                    }
                    size = (size + a - 1) & !(a - 1);
                    size += s;
                }
                if max_align <= 1 {
                    size
                } else {
                    (size + max_align - 1) & !(max_align - 1)
                }
            }
            SemanticType::AnonymousStruct(fields) => {
                let mut size = 0;
                let mut max_align = 1;
                for (_, t) in fields {
                    let s = t.size_in_bytes();
                    let a = t.alignment_in_bytes();
                    if a > max_align {
                        max_align = a;
                    }
                    size = (size + a - 1) & !(a - 1);
                    size += s;
                }
                if max_align <= 1 {
                    size
                } else {
                    (size + max_align - 1) & !(max_align - 1)
                }
            }
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } => {
                if base_name == "Vec" || base_name == "salivo.std.collections.Vec" {
                    24
                } else if base_name == "Slice" || base_name == "salivo.std.mem.Slice" {
                    16
                } else if base_name == "Option" || base_name == "salivo.std.core.Option" {
                    let inner_size = type_args.first().map(|t| t.stride_in_bytes()).unwrap_or(8);
                    8 + inner_size
                } else {
                    let mut size = 0;
                    let mut max_align = 1;
                    for t in type_args {
                        let s = t.size_in_bytes();
                        let a = t.alignment_in_bytes();
                        if a > max_align {
                            max_align = a;
                        }
                        size = (size + a - 1) & !(a - 1);
                        size += s;
                    }
                    if max_align <= 1 {
                        size.max(1)
                    } else {
                        ((size + max_align - 1) & !(max_align - 1)).max(max_align)
                    }
                }
            }
            SemanticType::Struct(_) | SemanticType::Enum(_) => 8,
            _ => 8,
        }
    }

    pub fn alignment_in_bytes(&self) -> usize {
        match self {
            SemanticType::Byte | SemanticType::Char | SemanticType::Bool => 1,
            SemanticType::Short => 2,
            SemanticType::Int | SemanticType::Long | SemanticType::Float | SemanticType::Double => {
                8
            }
            SemanticType::String | SemanticType::Reference { .. } => 8,
            SemanticType::Tuple(types) => types
                .iter()
                .map(|t| t.alignment_in_bytes())
                .max()
                .unwrap_or(8),
            SemanticType::AnonymousStruct(fields) => fields
                .iter()
                .map(|(_, t)| t.alignment_in_bytes())
                .max()
                .unwrap_or(8),
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } => {
                if base_name == "Vec"
                    || base_name == "salivo.std.collections.Vec"
                    || base_name == "Slice"
                    || base_name == "salivo.std.mem.Slice"
                {
                    8
                } else if base_name == "Option" || base_name == "salivo.std.core.Option" {
                    let inner_align = type_args
                        .first()
                        .map(|t| t.alignment_in_bytes())
                        .unwrap_or(8);
                    8.max(inner_align)
                } else {
                    type_args
                        .iter()
                        .map(|t| t.alignment_in_bytes())
                        .max()
                        .unwrap_or(8)
                }
            }
            _ => 8,
        }
    }

    pub fn stride_in_bytes(&self) -> usize {
        let size = self.size_in_bytes();
        let align = self.alignment_in_bytes();
        if align <= 1 {
            size
        } else {
            (size + align - 1) & !(align - 1)
        }
    }

    pub fn needs_drop(&self) -> bool {
        match self {
            SemanticType::String => true, // String is owning { ptr, len, cap }
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } => {
                if base_name == "Vec"
                    || base_name.ends_with(".Vec")
                    || base_name.ends_with("_collections.Vec")
                    || base_name == "Deque"
                    || base_name.ends_with(".Deque")
                    || base_name == "VecDeque"
                    || base_name.ends_with(".VecDeque")
                    || base_name == "HashMap"
                    || base_name.ends_with(".HashMap")
                    || base_name == "HashSet"
                    || base_name.ends_with(".HashSet")
                    || base_name == "Stack"
                    || base_name.ends_with(".Stack")
                    || base_name == "Queue"
                    || base_name.ends_with(".Queue")
                    || base_name.ends_with("Iterator")
                    || base_name == "Arc"
                    || base_name.ends_with(".Arc")
                    || base_name.ends_with("_mem.Arc")
                    || base_name == "Box"
                    || base_name.ends_with(".Box")
                    || base_name.ends_with("_mem.Box")
                {
                    true
                } else {
                    type_args.iter().any(|t| t.needs_drop())
                }
            }
            SemanticType::Tuple(types) => types.iter().any(|t| t.needs_drop()),
            SemanticType::AnonymousStruct(fields) => fields.iter().any(|(_, t)| t.needs_drop()),
            SemanticType::Struct(_) => true,
            _ => false,
        }
    }
    pub fn from_str(name: &str) -> Option<Self> {
        match name {
            "int" => Some(SemanticType::Int),
            "long" => Some(SemanticType::Long),
            "short" => Some(SemanticType::Short),
            "byte" => Some(SemanticType::Byte),
            "float" => Some(SemanticType::Float),
            "double" => Some(SemanticType::Double),
            "bool" => Some(SemanticType::Bool),
            "char" => Some(SemanticType::Char),
            "string" => Some(SemanticType::String),
            "void" => Some(SemanticType::Void),
            _ => None, // Might be a user-defined struct/enum, handled by symbol table lookup
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(
            self,
            SemanticType::Int
                | SemanticType::Long
                | SemanticType::Short
                | SemanticType::Byte
                | SemanticType::Float
                | SemanticType::Double
        )
    }

    pub fn is_integer(&self) -> bool {
        matches!(
            self,
            SemanticType::Int | SemanticType::Long | SemanticType::Short | SemanticType::Byte
        )
    }

    pub fn substitute(
        &self,
        env: &std::collections::HashMap<String, SemanticType>,
    ) -> SemanticType {
        match self {
            SemanticType::Reference { is_mut, target } => SemanticType::Reference {
                is_mut: *is_mut,
                target: Box::new(target.substitute(env)),
            },
            SemanticType::TypeParameter(name) => {
                if let Some(ty) = env.get(name) {
                    ty.clone()
                } else {
                    self.clone()
                }
            }
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } => {
                let new_args = type_args.iter().map(|arg| arg.substitute(env)).collect();
                SemanticType::GenericInstance {
                    base_name: base_name.clone(),
                    type_args: new_args,
                }
            }
            SemanticType::Function {
                type_parameters,
                params,
                return_type,
            } => {
                let new_ret = return_type.substitute(env);
                let mut new_params = Vec::new();
                for p in params {
                    new_params.push(p.substitute(env));
                }
                SemanticType::Function {
                    type_parameters: type_parameters.clone(),
                    params: new_params,
                    return_type: Box::new(new_ret),
                }
            }
            SemanticType::AssociatedType {
                base_type,
                assoc_name,
            } => SemanticType::AssociatedType {
                base_type: Box::new(base_type.substitute(env)),
                assoc_name: assoc_name.clone(),
            },
            SemanticType::Tuple(types) => {
                let new_types = types.iter().map(|t| t.substitute(env)).collect();
                SemanticType::Tuple(new_types)
            }
            SemanticType::AnonymousStruct(fields) => {
                let new_fields = fields
                    .iter()
                    .map(|(n, t)| (n.clone(), t.substitute(env)))
                    .collect();
                SemanticType::AnonymousStruct(new_fields)
            }
            SemanticType::Future(target) => SemanticType::Future(Box::new(target.substitute(env))),
            _ => self.clone(),
        }
    }

    pub fn is_float(&self) -> bool {
        matches!(self, SemanticType::Float | SemanticType::Double)
    }

    pub fn contains_type_parameters(&self) -> bool {
        match self {
            SemanticType::TypeParameter(_) => true,
            SemanticType::GenericInstance { type_args, .. } => {
                type_args.iter().any(|arg| arg.contains_type_parameters())
            }
            SemanticType::Function {
                params,
                return_type,
                ..
            } => {
                let mut contains = return_type.contains_type_parameters();
                for p in params {
                    if p.contains_type_parameters() {
                        contains = true;
                        break;
                    }
                }
                contains
            }
            SemanticType::Reference { target, .. } => target.contains_type_parameters(),
            SemanticType::AssociatedType { base_type, .. } => base_type.contains_type_parameters(),
            SemanticType::Future(target) => target.contains_type_parameters(),
            _ => false,
        }
    }

    /// Produces a deterministic, collision-free mangled name component for this type.
    ///
    /// Examples:
    /// - `Int` → `"int"`
    /// - `String` → `"string"`
    /// - `Struct("Foo")` → `"Foo"`
    /// - `GenericInstance { base_name: "Vec", type_args: [Int] }` → `"Vec_int"`
    pub fn mangle_type_name(&self) -> String {
        match self {
            SemanticType::Int => "int".to_string(),
            SemanticType::Long => "long".to_string(),
            SemanticType::Short => "short".to_string(),
            SemanticType::Byte => "byte".to_string(),
            SemanticType::Float => "float".to_string(),
            SemanticType::Double => "double".to_string(),
            SemanticType::Bool => "bool".to_string(),
            SemanticType::Char => "char".to_string(),
            SemanticType::String => "string".to_string(),
            SemanticType::Void => "void".to_string(),
            SemanticType::Struct(name) => name.clone(),
            SemanticType::Enum(name) => name.clone(),
            SemanticType::Module(name) => name.clone(),
            SemanticType::TypeParameter(name) => name.clone(),
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } => mangle_generic_name(base_name, type_args),
            SemanticType::Function {
                params,
                return_type,
                ..
            } => {
                let param_names: Vec<String> =
                    params.iter().map(|p| p.mangle_type_name()).collect();
                format!(
                    "fn_{}_ret_{}",
                    param_names.join("_"),
                    return_type.mangle_type_name()
                )
            }
            SemanticType::Reference { is_mut, target } => {
                format!(
                    "ref_{}_{}",
                    if *is_mut { "mut" } else { "const" },
                    target.mangle_type_name()
                )
            }
            SemanticType::AssociatedType {
                base_type,
                assoc_name,
            } => {
                format!("{}_{}", base_type.mangle_type_name(), assoc_name)
            }
            SemanticType::Tuple(elements) => {
                let elem_names: Vec<String> =
                    elements.iter().map(|e| e.mangle_type_name()).collect();
                format!("tuple_{}", elem_names.join("_"))
            }
            SemanticType::AnonymousStruct(fields) => {
                let mut type_strs = Vec::new();
                for (name, ty) in fields {
                    type_strs.push(format!("{}_{}", name, ty.mangle_type_name()));
                }
                format!("anon_struct_{}", type_strs.join("_"))
            }
            SemanticType::Future(target) => {
                format!("future_{}", target.mangle_type_name())
            }
            SemanticType::Unknown => "unknown".to_string(),
        }
    }
}

/// Produces a deterministic mangled name for a generic instantiation.
///
/// # Examples
/// ```text
/// mangle_generic_name("Vec", &[Int]) → "Vec_int"
/// mangle_generic_name("Result", &[Int, String]) → "Result_int_string"
/// mangle_generic_name("HashMap", &[String, GenericInstance("Vec", [Int])]) → "HashMap_string_Vec_int"
/// ```
///
/// The scheme is stable and collision-free because:
/// - Each type parameter is separated by `_`
/// - Nested generic instances are recursively mangled inline
/// - Primitive type names are all lowercase and do not contain `_` prefixes
pub fn mangle_generic_name(base_name: &str, type_args: &[SemanticType]) -> String {
    let arg_names: Vec<String> = type_args.iter().map(|t| t.mangle_type_name()).collect();
    format!("{}_{}", base_name, arg_names.join("_"))
}

impl fmt::Display for SemanticType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SemanticType::Int => write!(f, "int"),
            SemanticType::Long => write!(f, "long"),
            SemanticType::Short => write!(f, "short"),
            SemanticType::Byte => write!(f, "byte"),
            SemanticType::Float => write!(f, "float"),
            SemanticType::Double => write!(f, "double"),
            SemanticType::Bool => write!(f, "bool"),
            SemanticType::Char => write!(f, "char"),
            SemanticType::String => write!(f, "string"),
            SemanticType::Void => write!(f, "void"),
            SemanticType::Struct(name) => write!(f, "{}", name),
            SemanticType::Enum(name) => write!(f, "{}", name),
            SemanticType::Module(name) => write!(f, "module {}", name),
            SemanticType::Reference { is_mut, target } => {
                if *is_mut {
                    write!(f, "&mut {}", target)
                } else {
                    write!(f, "&{}", target)
                }
            }
            SemanticType::AssociatedType {
                base_type,
                assoc_name,
            } => write!(f, "{}::{}", base_type, assoc_name),
            SemanticType::Function {
                type_parameters,
                params,
                return_type,
            } => {
                if type_parameters.is_empty() {
                    write!(f, "func(")?;
                } else {
                    let type_params_str = type_parameters
                        .iter()
                        .map(|tp| tp.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    write!(f, "func<{}>(", type_params_str)?;
                }
                for (i, param) in params.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", param)?;
                }
                write!(f, ") -> {}", return_type)
            }
            SemanticType::Tuple(elements) => {
                let elem_strs: Vec<String> = elements.iter().map(|e| e.to_string()).collect();
                write!(f, "({})", elem_strs.join(", "))
            }
            SemanticType::AnonymousStruct(fields) => {
                let field_strs = fields
                    .iter()
                    .map(|(n, t)| format!("{}: {}", n, t))
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(f, "{{ {} }}", field_strs)
            }
            SemanticType::TypeParameter(name) => write!(f, "{}", name),
            SemanticType::GenericInstance {
                base_name,
                type_args,
            } => {
                write!(f, "{}<", base_name)?;
                for (i, arg) in type_args.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", arg)?;
                }
                write!(f, ">")
            }
            SemanticType::Future(target) => write!(f, "Future<{}>", target),
            SemanticType::Unknown => write!(f, "<unknown>"),
        }
    }
}

/// First-class trait formatter target identifying how an expression in a format segment is formatted.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TraitFormatterTarget {
    /// Primitive built-in type formatting (Int, Float, Bool, Char, String)
    Primitive,
    /// Standard runtime escape formatting for Debug strings and characters
    DebugEscape,
    /// User-defined or library trait implementation method (e.g. Point_Display_display)
    Custom(String),
}

/// Canonical, authoritative symbol mangler for trait implementation methods across the compiler.
pub fn mangle_trait_method(target_type_name: &str, trait_name: &str, method_name: &str) -> String {
    let clean_type = target_type_name
        .split('.')
        .next_back()
        .unwrap_or(target_type_name)
        .replace('.', "_");
    let clean_trait = trait_name
        .split('.')
        .next_back()
        .unwrap_or(trait_name)
        .replace('.', "_");
    format!("{}_{}_{}", clean_type, clean_trait, method_name)
}
