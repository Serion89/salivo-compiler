// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Manifest {
    pub package: Option<PackageManifest>,
    pub workspace: Option<WorkspaceManifest>,
    pub dependencies: Option<HashMap<String, Dependency>>,
    #[serde(rename = "dev-dependencies", alias = "dev_dependencies")]
    pub dev_dependencies: Option<HashMap<String, Dependency>>,
    #[serde(rename = "build-dependencies", alias = "build_dependencies")]
    pub build_dependencies: Option<HashMap<String, Dependency>>,
    pub features: Option<HashMap<String, Vec<String>>>,
    pub target: Option<HashMap<String, TargetConfig>>,
    pub bin: Option<Vec<TargetSpec>>,
    pub lib: Option<TargetSpec>,
    pub example: Option<Vec<TargetSpec>>,
    /// `[scripts]`: named shell commands run by `spm run <name>`.
    pub scripts: Option<std::collections::BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TargetConfig {
    pub dependencies: Option<HashMap<String, Dependency>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageManifest {
    pub name: String,
    pub version: String,
    pub edition: Option<String>,
    pub authors: Option<Vec<String>>,
    pub description: Option<String>,
    pub license: Option<String>,
    pub repository: Option<String>,
    pub keywords: Option<Vec<String>>,
    pub categories: Option<Vec<String>>,
    #[serde(alias = "compiler_version", alias = "compiler")]
    pub salivo_version: Option<String>,
    #[serde(rename = "type")]
    pub package_type: Option<PackageType>, // "lib" or "bin", defaults to checking src/main.sal
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecation: Option<crate::deprecation::PackageDeprecation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_stability: Option<crate::api_stability::ApiStability>,
}

impl PackageManifest {
    pub fn get_compiler_version(&self) -> Option<&str> {
        self.salivo_version.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageType {
    Lib,
    Bin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceManifest {
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetSpec {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Dependency {
    Version(String),
    Detailed {
        path: Option<String>,
        version: Option<String>,
        #[serde(default)]
        optional: Option<bool>,
        #[serde(default)]
        features: Option<Vec<String>>,
        #[serde(rename = "default-features", alias = "default_features", default)]
        default_features: Option<bool>,
    },
}

impl Dependency {
    pub fn get_path(&self) -> Option<&str> {
        match self {
            Dependency::Version(_) => None,
            Dependency::Detailed { path, .. } => path.as_deref(),
        }
    }

    pub fn get_version(&self) -> Option<&str> {
        match self {
            Dependency::Version(v) => Some(v.as_str()),
            Dependency::Detailed { version, .. } => version.as_deref(),
        }
    }

    pub fn is_optional(&self) -> bool {
        match self {
            Dependency::Version(_) => false,
            Dependency::Detailed { optional, .. } => optional.unwrap_or(false),
        }
    }

    pub fn get_features(&self) -> &[String] {
        match self {
            Dependency::Version(_) => &[],
            Dependency::Detailed { features, .. } => features.as_deref().unwrap_or(&[]),
        }
    }

    pub fn get_default_features(&self) -> bool {
        match self {
            Dependency::Version(_) => true,
            Dependency::Detailed {
                default_features, ..
            } => default_features.unwrap_or(true),
        }
    }
}

/// Validates package name against security and naming conventions, including scoped packages (`@org/pkg`).
pub fn validate_package_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Package name cannot be empty".to_string());
    }
    if name.len() > 128 {
        return Err("Package name exceeds maximum length of 128 characters".to_string());
    }
    if name == "." || name == ".." || name.contains('\\') || name.contains("..") {
        return Err(format!("Security violation: Invalid characters or path traversal sequence in package name '{}'", name));
    }

    if let Some(stripped) = name.strip_prefix('@') {
        let parts: Vec<&str> = stripped.split('/').collect();
        if parts.len() != 2 {
            return Err(format!(
                "Invalid scoped package name '{}': Must follow the format '@<org>/<package>'",
                name
            ));
        }
        let (org, pkg) = (parts[0], parts[1]);
        validate_unscoped_package_name(org)?;
        validate_unscoped_package_name(pkg)?;
        return Ok(());
    }

    if name.contains('/') {
        return Err(format!("Security violation: Invalid characters or path traversal sequence in package name '{}'", name));
    }

    validate_unscoped_package_name(name)
}

fn validate_unscoped_package_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Package name component cannot be empty".to_string());
    }
    if name.len() > 64 {
        return Err("Package name component exceeds maximum length of 64 characters".to_string());
    }
    let is_valid = name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if !is_valid {
        return Err(format!("Invalid package name '{}': Must contain only lowercase ASCII alphanumeric characters, hyphens, or underscores", name));
    }
    if name.starts_with('-') || name.starts_with('_') || name.ends_with('-') || name.ends_with('_')
    {
        return Err(format!(
            "Invalid package name '{}': Cannot start or end with hyphen or underscore",
            name
        ));
    }
    Ok(())
}
