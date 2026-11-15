// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Stage 34.12: API Stability, Public API Snapshots, Semantic Diffing & ABI Verification
//!
//! Provides deterministic extraction of public API snapshots, semantic API diffing,
//! breaking change classification, ABI layout verification, and stability freezes.

use crate::diagnostics::CompilerError;
use salivo_frontend::ast::{Statement, Type};
use salivo_frontend::lexer::Lexer;
use salivo_frontend::parser::Parser;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs;
use std::path::Path;

/// Declared stability tier for an API or package
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum ApiStability {
    #[default]
    Experimental,
    Stable,
    Deprecated,
    Internal,
}

impl fmt::Display for ApiStability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiStability::Experimental => write!(f, "experimental"),
            ApiStability::Stable => write!(f, "stable"),
            ApiStability::Deprecated => write!(f, "deprecated"),
            ApiStability::Internal => write!(f, "internal"),
        }
    }
}

/// A single canonical public API item
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub enum ApiItem {
    Function {
        name: String,
        is_async: bool,
        type_params: Vec<String>,
        params: Vec<String>,
        return_type: Option<String>,
    },
    Struct {
        name: String,
        type_params: Vec<String>,
        fields: Vec<String>,
        methods: Vec<String>,
    },
    Enum {
        name: String,
        variants: Vec<String>,
    },
    Trait {
        name: String,
        methods: Vec<String>,
    },
    TypeAlias {
        name: String,
        target: String,
    },
    Constant {
        name: String,
        ty: Option<String>,
    },
}

impl ApiItem {
    pub fn name(&self) -> &str {
        self.item_name()
    }

    pub fn item_name(&self) -> &str {
        match self {
            ApiItem::Function { name, .. } => name,
            ApiItem::Struct { name, .. } => name,
            ApiItem::Enum { name, .. } => name,
            ApiItem::Trait { name, .. } => name,
            ApiItem::TypeAlias { name, .. } => name,
            ApiItem::Constant { name, .. } => name,
        }
    }

    pub fn item_kind(&self) -> &'static str {
        match self {
            ApiItem::Function { .. } => "function",
            ApiItem::Struct { .. } => "struct",
            ApiItem::Enum { .. } => "enum",
            ApiItem::Trait { .. } => "trait",
            ApiItem::TypeAlias { .. } => "type_alias",
            ApiItem::Constant { .. } => "constant",
        }
    }

    pub fn canonical_signature(&self) -> String {
        match self {
            ApiItem::Function {
                name,
                is_async,
                type_params,
                params,
                return_type,
            } => {
                let async_str = if *is_async { "async " } else { "" };
                let tparams_str = if !type_params.is_empty() {
                    format!("<{}>", type_params.join(", "))
                } else {
                    String::new()
                };
                let ret_str = if let Some(ref r) = return_type {
                    format!(" -> {}", r)
                } else {
                    String::new()
                };
                format!(
                    "{}pub fn {}{}({}){}",
                    async_str,
                    name,
                    tparams_str,
                    params.join(", "),
                    ret_str
                )
            }
            ApiItem::Struct {
                name,
                type_params,
                fields,
                methods,
            } => {
                let tparams_str = if !type_params.is_empty() {
                    format!("<{}>", type_params.join(", "))
                } else {
                    String::new()
                };
                format!(
                    "pub struct {}{} {{ fields: [{}], methods: [{}] }}",
                    name,
                    tparams_str,
                    fields.join(", "),
                    methods.join(", ")
                )
            }
            ApiItem::Enum { name, variants } => {
                format!("pub enum {} {{ {} }}", name, variants.join(", "))
            }
            ApiItem::Trait { name, methods } => {
                format!("pub trait {} {{ {} }}", name, methods.join("; "))
            }
            ApiItem::TypeAlias { name, target } => {
                format!("pub type {} = {}", name, target)
            }
            ApiItem::Constant { name, ty } => {
                if let Some(t) = ty {
                    format!("pub const {}: {}", name, t)
                } else {
                    format!("pub const {}", name)
                }
            }
        }
    }
}

/// A canonical, deterministic snapshot of a package's public API
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiSnapshot {
    pub package_name: String,
    pub version: String,
    pub stability: ApiStability,
    pub items: Vec<ApiItem>,
}

impl ApiSnapshot {
    /// Extracts public API items from Salivo source code deterministically
    pub fn generate_from_source(
        source: &str,
        package_name: &str,
        version: &str,
        stability: ApiStability,
    ) -> Result<Self, CompilerError> {
        let lexer = Lexer::new(source);
        let tokens = lexer
            .lex()
            .map_err(|e| CompilerError::LexError(vec![format!("{:?}", e)]))?;
        let mut parser = Parser::new(tokens);
        let program = parser.parse().map_err(|errors| {
            let err_strs: Vec<String> = errors.iter().map(|e| format!("{:?}", e)).collect();
            CompilerError::ParseError(err_strs)
        })?;

        let mut items = Vec::new();
        let mut impl_methods_map: HashMap<String, Vec<String>> = HashMap::new();

        for module in &program.modules {
            for stmt in &module.statements {
                match stmt {
                    Statement::Function(f) => {
                        if f.pub_span.is_some() {
                            let type_params = f
                                .type_parameters
                                .iter()
                                .map(|tp| tp.name.to_string())
                                .collect();
                            let params = f
                                .parameters
                                .iter()
                                .map(|p| format!("{}: {}", p.name, format_type(&p.ty)))
                                .collect();
                            let return_type = f.return_type.as_ref().map(format_type);

                            items.push(ApiItem::Function {
                                name: f.name.to_string(),
                                is_async: f.is_async,
                                type_params,
                                params,
                                return_type,
                            });
                        }
                    }
                    Statement::StructDeclaration(s) => {
                        if s.pub_span.is_some() {
                            let type_params = s
                                .type_parameters
                                .iter()
                                .map(|tp| tp.name.to_string())
                                .collect();
                            let fields = s
                                .fields
                                .iter()
                                .map(|field| format!("{}: {}", field.name, format_type(&field.ty)))
                                .collect();

                            items.push(ApiItem::Struct {
                                name: s.name.to_string(),
                                type_params,
                                fields,
                                methods: Vec::new(),
                            });
                        }
                    }
                    Statement::EnumDeclaration(e) => {
                        if e.pub_span.is_some() {
                            let variants = e
                                .variants
                                .iter()
                                .map(|v| match &v.payload {
                                    Some(salivo_frontend::ast::VariantPayload::Tuple(types)) => {
                                        let t_strs: Vec<String> =
                                            types.iter().map(format_type).collect();
                                        format!("{}({})", v.name, t_strs.join(", "))
                                    }
                                    Some(salivo_frontend::ast::VariantPayload::Struct(fields)) => {
                                        let f_strs: Vec<String> = fields
                                            .iter()
                                            .map(|f| format!("{}: {}", f.name, format_type(&f.ty)))
                                            .collect();
                                        format!("{} {{ {} }}", v.name, f_strs.join(", "))
                                    }
                                    None => v.name.to_string(),
                                })
                                .collect();
                            items.push(ApiItem::Enum {
                                name: e.name.to_string(),
                                variants,
                            });
                        }
                    }
                    Statement::TraitDeclaration(t) => {
                        if t.pub_span.is_some() {
                            let methods = t
                                .methods
                                .iter()
                                .map(|m| {
                                    let params = m
                                        .parameters
                                        .iter()
                                        .map(|p| format!("{}: {}", p.name, format_type(&p.ty)))
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    let ret = m
                                        .return_type
                                        .as_ref()
                                        .map(|r| format!(" -> {}", format_type(r)))
                                        .unwrap_or_default();
                                    format!("fn {}({}){}", m.name, params, ret)
                                })
                                .collect();

                            items.push(ApiItem::Trait {
                                name: t.name.to_string(),
                                methods,
                            });
                        }
                    }
                    Statement::ImplDeclaration(impl_decl) => {
                        let target_type_name = format_type(&impl_decl.target_type);
                        let trait_prefix = if !impl_decl.trait_name.is_empty() {
                            format!("/* {} */ ", impl_decl.trait_name)
                        } else {
                            String::new()
                        };
                        for method in &impl_decl.methods {
                            let async_str = if method.is_async { "async " } else { "" };
                            let mut param_strs = Vec::new();
                            if method.takes_self {
                                param_strs.push("self".to_string());
                            }
                            for p in &method.parameters {
                                param_strs.push(format!("{}: {}", p.name, format_type(&p.ty)));
                            }
                            let ret_str = method
                                .return_type
                                .as_ref()
                                .map(|r| format!(" -> {}", format_type(r)))
                                .unwrap_or_default();
                            let method_sig = format!(
                                "{}{}fn {}({}){}",
                                trait_prefix,
                                async_str,
                                method.name,
                                param_strs.join(", "),
                                ret_str
                            );
                            impl_methods_map
                                .entry(target_type_name.clone())
                                .or_default()
                                .push(method_sig);
                        }
                    }
                    Statement::TypeAliasDeclaration(t) => {
                        if t.pub_span.is_some() {
                            items.push(ApiItem::TypeAlias {
                                name: t.name.to_string(),
                                target: format_type(&t.target_type),
                            });
                        }
                    }
                    Statement::ConstantDeclaration(c) => {
                        if c.pub_span.is_some() {
                            items.push(ApiItem::Constant {
                                name: c.name.to_string(),
                                ty: c.ty.as_ref().map(format_type),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }

        // Attach extracted methods to their respective structs
        for item in &mut items {
            if let ApiItem::Struct { name, methods, .. } = item {
                if let Some(mut attached) = impl_methods_map.remove(name) {
                    attached.sort();
                    for m in attached {
                        if !methods.contains(&m) {
                            methods.push(m);
                        }
                    }
                }
            }
        }

        // Canonical deterministic sort
        items.sort();

        Ok(Self {
            package_name: package_name.to_string(),
            version: version.to_string(),
            stability,
            items,
        })
    }

    /// Saves snapshot atomically to disk
    pub fn save_to_file(&self, path: &Path) -> Result<(), CompilerError> {
        let json = serde_json::to_string_pretty(self).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize API snapshot: {}", e),
            ))
        })?;
        crate::registry_server::atomic_write_file(path, json.as_bytes())
            .map_err(CompilerError::IoError)
    }

    /// Loads snapshot from disk, failing closed on corrupted JSON
    pub fn load_from_file(path: &Path) -> Result<Self, CompilerError> {
        let content = fs::read_to_string(path).map_err(CompilerError::IoError)?;
        serde_json::from_str(&content).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Corrupted API snapshot at '{}': {}", path.display(), e),
            ))
        })
    }
}

fn format_type(ty: &Type) -> String {
    let mut s = ty.name.to_string();
    if let Some(assoc) = ty.associated_name {
        s.push_str("::");
        s.push_str(assoc);
    }
    if !ty.type_arguments.is_empty() {
        s.push('<');
        let args: Vec<String> = ty.type_arguments.iter().map(format_type).collect();
        s.push_str(&args.join(", "));
        s.push('>');
    }
    s
}

/// Nature of change in an API item
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApiChangeKind {
    Added,
    Removed,
    Modified {
        old_signature: String,
        new_signature: String,
    },
    StabilityChanged {
        old: ApiStability,
        new: ApiStability,
    },
}

/// Single API diff entry
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiChange {
    pub item_kind: String,
    pub item_name: String,
    pub change_kind: ApiChangeKind,
    pub is_breaking: bool,
}

/// Overall API compatibility classification
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApiCompatibility {
    Identical,
    Compatible,
    Breaking { reasons: Vec<String> },
}

impl ApiCompatibility {
    pub fn is_breaking(&self) -> bool {
        matches!(self, ApiCompatibility::Breaking { .. })
    }
}

/// Full API comparison report between two snapshots
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiDiff {
    pub package_name: String,
    pub old_version: String,
    pub new_version: String,
    pub changes: Vec<ApiChange>,
    pub compatibility: ApiCompatibility,
}

impl ApiDiff {
    /// Compares two API snapshots and determines compatibility
    pub fn diff(old: &ApiSnapshot, new: &ApiSnapshot) -> Self {
        let mut old_map: BTreeMap<(&str, &str), &ApiItem> = BTreeMap::new();
        for item in &old.items {
            old_map.insert((item.item_kind(), item.item_name()), item);
        }

        let mut new_map: BTreeMap<(&str, &str), &ApiItem> = BTreeMap::new();
        for item in &new.items {
            new_map.insert((item.item_kind(), item.item_name()), item);
        }

        let mut changes = Vec::new();
        let mut breaking_reasons = Vec::new();

        // Check for stability tier regressions (e.g. Stable -> Experimental is breaking)
        if old.stability == ApiStability::Stable && new.stability != ApiStability::Stable {
            let reason = format!(
                "Package API stability regressed from '{}' to '{}'",
                old.stability, new.stability
            );
            breaking_reasons.push(reason);
            changes.push(ApiChange {
                item_kind: "package".to_string(),
                item_name: old.package_name.clone(),
                change_kind: ApiChangeKind::StabilityChanged {
                    old: old.stability,
                    new: new.stability,
                },
                is_breaking: true,
            });
        } else if old.stability != new.stability {
            changes.push(ApiChange {
                item_kind: "package".to_string(),
                item_name: old.package_name.clone(),
                change_kind: ApiChangeKind::StabilityChanged {
                    old: old.stability,
                    new: new.stability,
                },
                is_breaking: false,
            });
        }

        // Check for removed or modified items
        for ((kind, name), old_item) in &old_map {
            if let Some(new_item) = new_map.get(&(*kind, *name)) {
                let old_sig = old_item.canonical_signature();
                let new_sig = new_item.canonical_signature();
                if old_sig != new_sig {
                    let is_breaking = old.stability == ApiStability::Stable;
                    if is_breaking {
                        breaking_reasons.push(format!(
                            "Modified public {} '{}': was `{}` but changed to `{}`",
                            kind, name, old_sig, new_sig
                        ));
                    }
                    changes.push(ApiChange {
                        item_kind: kind.to_string(),
                        item_name: name.to_string(),
                        change_kind: ApiChangeKind::Modified {
                            old_signature: old_sig,
                            new_signature: new_sig,
                        },
                        is_breaking,
                    });
                }
            } else {
                // Item removed
                let is_breaking = old.stability == ApiStability::Stable;
                if is_breaking {
                    breaking_reasons.push(format!("Removed public {} '{}'", kind, name));
                }
                changes.push(ApiChange {
                    item_kind: kind.to_string(),
                    item_name: name.to_string(),
                    change_kind: ApiChangeKind::Removed,
                    is_breaking,
                });
            }
        }

        // Check for newly added items
        for ((kind, name), _) in &new_map {
            if !old_map.contains_key(&(*kind, *name)) {
                changes.push(ApiChange {
                    item_kind: kind.to_string(),
                    item_name: name.to_string(),
                    change_kind: ApiChangeKind::Added,
                    is_breaking: false,
                });
            }
        }

        let compatibility = if changes.is_empty() {
            ApiCompatibility::Identical
        } else if !breaking_reasons.is_empty() {
            ApiCompatibility::Breaking {
                reasons: breaking_reasons,
            }
        } else {
            ApiCompatibility::Compatible
        };

        Self {
            package_name: new.package_name.clone(),
            old_version: old.version.clone(),
            new_version: new.version.clone(),
            changes,
            compatibility,
        }
    }
}

// ------------------------------------------------------------------------------------------------
// ABI Boundary Representation & Verification
// ------------------------------------------------------------------------------------------------

/// Exported ABI symbol descriptor
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub struct AbiSymbol {
    pub name: String,
    pub mangled_symbol: String,
    pub signature: String,
    pub calling_convention: String,
}

/// Type layout for ABI contract verification
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub struct AbiTypeLayout {
    pub type_name: String,
    pub size_bytes: usize,
    pub align_bytes: usize,
    pub field_offsets: Vec<(String, usize)>,
}

/// ABI metadata for a compiled binary, native library, or toolchain component
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbiMetadata {
    pub abi_version: String,
    pub target_triple: String,
    pub exported_symbols: Vec<AbiSymbol>,
    pub type_layouts: Vec<AbiTypeLayout>,
}

/// ABI Compatibility status
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AbiCompatibility {
    Compatible,
    Breaking { reasons: Vec<String> },
    Unknown { reason: String },
}

impl AbiCompatibility {
    pub fn is_breaking(&self) -> bool {
        matches!(self, AbiCompatibility::Breaking { .. })
    }
}

impl AbiMetadata {
    pub fn save_to_file(&self, path: &Path) -> Result<(), CompilerError> {
        let json = serde_json::to_string_pretty(self).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize ABI metadata: {}", e),
            ))
        })?;
        crate::registry_server::atomic_write_file(path, json.as_bytes())
            .map_err(CompilerError::IoError)
    }

    pub fn load_from_file(path: &Path) -> Result<Self, CompilerError> {
        let content = fs::read_to_string(path).map_err(CompilerError::IoError)?;
        serde_json::from_str(&content).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Corrupted ABI metadata at '{}': {}", path.display(), e),
            ))
        })
    }

    /// Verifies ABI compatibility against a baseline ABI
    pub fn verify_compatibility(old: &AbiMetadata, new: &AbiMetadata) -> AbiCompatibility {
        if old.target_triple != new.target_triple {
            return AbiCompatibility::Unknown {
                reason: format!(
                    "Target triple mismatch: '{}' vs '{}'",
                    old.target_triple, new.target_triple
                ),
            };
        }

        if old.abi_version != new.abi_version {
            return AbiCompatibility::Breaking {
                reasons: vec![format!(
                    "Incompatible ABI version bump from '{}' to '{}'",
                    old.abi_version, new.abi_version
                )],
            };
        }

        let mut breaking_reasons = Vec::new();

        let new_symbols: HashMap<&str, &AbiSymbol> = new
            .exported_symbols
            .iter()
            .map(|s| (s.name.as_str(), s))
            .collect();

        for old_sym in &old.exported_symbols {
            if let Some(new_sym) = new_symbols.get(old_sym.name.as_str()) {
                if old_sym.mangled_symbol != new_sym.mangled_symbol {
                    breaking_reasons.push(format!(
                        "Mangled symbol name for '{}' changed from '{}' to '{}'",
                        old_sym.name, old_sym.mangled_symbol, new_sym.mangled_symbol
                    ));
                }
                if old_sym.calling_convention != new_sym.calling_convention {
                    breaking_reasons.push(format!(
                        "Calling convention for symbol '{}' changed from '{}' to '{}'",
                        old_sym.name, old_sym.calling_convention, new_sym.calling_convention
                    ));
                }
                if old_sym.signature != new_sym.signature {
                    breaking_reasons.push(format!(
                        "Signature for symbol '{}' changed from '{}' to '{}'",
                        old_sym.name, old_sym.signature, new_sym.signature
                    ));
                }
            } else {
                breaking_reasons.push(format!(
                    "Exported ABI symbol '{}' was removed",
                    old_sym.name
                ));
            }
        }

        let new_layouts: HashMap<&str, &AbiTypeLayout> = new
            .type_layouts
            .iter()
            .map(|l| (l.type_name.as_str(), l))
            .collect();

        for old_layout in &old.type_layouts {
            if let Some(new_layout) = new_layouts.get(old_layout.type_name.as_str()) {
                if old_layout.size_bytes != new_layout.size_bytes {
                    breaking_reasons.push(format!(
                        "Layout size for type '{}' changed from {} to {} bytes",
                        old_layout.type_name, old_layout.size_bytes, new_layout.size_bytes
                    ));
                }
                if old_layout.align_bytes != new_layout.align_bytes {
                    breaking_reasons.push(format!(
                        "Layout alignment for type '{}' changed from {} to {} bytes",
                        old_layout.type_name, old_layout.align_bytes, new_layout.align_bytes
                    ));
                }
                if old_layout.field_offsets != new_layout.field_offsets {
                    breaking_reasons.push(format!(
                        "Field offsets for type '{}' were modified",
                        old_layout.type_name
                    ));
                }
            } else {
                breaking_reasons.push(format!(
                    "ABI type layout for '{}' was removed",
                    old_layout.type_name
                ));
            }
        }

        if !breaking_reasons.is_empty() {
            AbiCompatibility::Breaking {
                reasons: breaking_reasons,
            }
        } else {
            AbiCompatibility::Compatible
        }
    }
}
