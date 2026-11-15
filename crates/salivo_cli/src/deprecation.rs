// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Stage 34.12: Package Deprecation Machinery, Lifecycle Management & Migration Diagnostics
//!
//! Provides structured deprecation representations, SemVer-aware migration diagnostics,
//! transitive dependency chain tracking, and removal boundary enforcement.

use crate::semver::SemVer;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Structured reasons for package or API deprecation
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DeprecationReason {
    #[default]
    Deprecated,
    Security,
    Superseded,
    Unsupported,
    APIReplacement,
    MaintenanceEnded,
}

impl fmt::Display for DeprecationReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeprecationReason::Deprecated => write!(f, "deprecated"),
            DeprecationReason::Security => write!(f, "security vulnerability or risk"),
            DeprecationReason::Superseded => {
                write!(f, "superseded by newer package or architecture")
            }
            DeprecationReason::Unsupported => write!(f, "platform or feature no longer supported"),
            DeprecationReason::APIReplacement => write!(f, "replaced by modernized API contract"),
            DeprecationReason::MaintenanceEnded => {
                write!(f, "end of life / maintenance discontinued")
            }
        }
    }
}

/// Package deprecation metadata attached to a specific version or package
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageDeprecation {
    pub is_deprecated: bool,
    pub reason: DeprecationReason,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecated_since: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal_version: Option<String>,
}

impl Default for PackageDeprecation {
    fn default() -> Self {
        Self {
            is_deprecated: true,
            reason: DeprecationReason::Deprecated,
            message: "This package version is deprecated.".to_string(),
            replacement: None,
            deprecated_since: None,
            removal_version: None,
        }
    }
}

/// Explicit lifecycle states for packages
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackageLifecycleState {
    Active,
    Deprecated(PackageDeprecation),
    Yanked { reason: String },
}

impl fmt::Display for PackageLifecycleState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackageLifecycleState::Active => write!(f, "ACTIVE"),
            PackageLifecycleState::Deprecated(_) => write!(f, "DEPRECATED"),
            PackageLifecycleState::Yanked { .. } => write!(f, "YANKED"),
        }
    }
}

/// Migration delta category based on SemVer
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MigrationKind {
    Patch,
    Minor,
    Major,
    Unknown,
}

impl fmt::Display for MigrationKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MigrationKind::Patch => write!(f, "patch migration (backwards-compatible bugfixes)"),
            MigrationKind::Minor => {
                write!(f, "minor migration (backwards-compatible new features)")
            }
            MigrationKind::Major => write!(f, "major migration (breaking API transition)"),
            MigrationKind::Unknown => write!(f, "package replacement migration"),
        }
    }
}

/// Severity level for deprecation diagnostics
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeprecationSeverity {
    Info,
    Warning,
    FutureIncompatible,
    Error,
}

impl fmt::Display for DeprecationSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeprecationSeverity::Info => write!(f, "info"),
            DeprecationSeverity::Warning => write!(f, "warning"),
            DeprecationSeverity::FutureIncompatible => write!(f, "future-incompatible"),
            DeprecationSeverity::Error => write!(f, "error"),
        }
    }
}

/// Rich, actionable SemVer-aware migration diagnostic
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationDiagnostic {
    pub package_name: String,
    pub version: String,
    pub severity: DeprecationSeverity,
    pub deprecation: PackageDeprecation,
    pub dependency_chain: Vec<String>,
    pub migration_kind: MigrationKind,
    pub formatted_message: String,
}

impl fmt::Display for MigrationDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.formatted_message)
    }
}

impl MigrationDiagnostic {
    pub fn new(
        package_name: &str,
        version: &str,
        deprecation: &PackageDeprecation,
        dependency_chain: &[String],
        is_locked_resolution: bool,
    ) -> Self {
        let migration_kind = if let Some(ref repl) = deprecation.replacement {
            // Check if replacement is in the form "pkg@version" or same package name with version
            if let Some((_, repl_ver)) = repl.split_once('@') {
                classify_semver_migration(version, repl_ver)
            } else {
                MigrationKind::Unknown
            }
        } else if let Some(ref removal) = deprecation.removal_version {
            classify_semver_migration(version, removal)
        } else {
            MigrationKind::Unknown
        };

        let is_past_removal = if let Some(ref removal) = deprecation.removal_version {
            if let (Ok(curr), Ok(rem)) = (SemVer::parse(version), SemVer::parse(removal)) {
                curr >= rem
            } else {
                false
            }
        } else {
            false
        };

        // If fresh resolution and past removal boundary, severity is ERROR.
        // If locked resolution, keep as WARNING to preserve lockfile reproducibility.
        // If approaching/declared future removal version, severity is FutureIncompatible.
        // Otherwise, standard deprecation severity is WARNING.
        let severity = if is_past_removal {
            if is_locked_resolution {
                DeprecationSeverity::Warning
            } else {
                DeprecationSeverity::Error
            }
        } else if deprecation.removal_version.is_some() {
            DeprecationSeverity::FutureIncompatible
        } else {
            DeprecationSeverity::Warning
        };

        let mut out = String::new();
        let chain_str = if dependency_chain.len() > 1 {
            let chain_display = dependency_chain.join(" -> ");
            format!("\n      = dependency chain: {}", chain_display)
        } else {
            String::new()
        };

        let since_str = if let Some(ref since) = deprecation.deprecated_since {
            format!("\n      = since: {}", since)
        } else {
            String::new()
        };

        let repl_str = if let Some(ref repl) = deprecation.replacement {
            format!("\n      = replacement: '{}' ({})", repl, migration_kind)
        } else {
            String::new()
        };

        let removal_str = if let Some(ref removal) = deprecation.removal_version {
            if is_past_removal {
                format!(
                    "\n      = removal boundary: EXCEEDED declared removal version '{}'",
                    removal
                )
            } else {
                format!("\n      = planned removal: {}", removal)
            }
        } else {
            String::new()
        };

        let msg_str = if !deprecation.message.is_empty() {
            format!("\n      = note: {}", deprecation.message)
        } else {
            String::new()
        };

        out.push_str(&format!(
            "{}: package '{}@{}' is deprecated\n      |{}\n      = reason: {}{}{}{}{}",
            severity,
            package_name,
            version,
            chain_str,
            deprecation.reason,
            since_str,
            repl_str,
            removal_str,
            msg_str,
        ));

        Self {
            package_name: package_name.to_string(),
            version: version.to_string(),
            severity,
            deprecation: deprecation.clone(),
            dependency_chain: dependency_chain.to_vec(),
            migration_kind,
            formatted_message: out,
        }
    }
}

/// Classifies the SemVer delta between two versions
pub fn classify_semver_migration(from_ver: &str, to_ver: &str) -> MigrationKind {
    let from = match SemVer::parse(from_ver) {
        Ok(v) => v,
        Err(_) => return MigrationKind::Unknown,
    };
    let to = match SemVer::parse(to_ver) {
        Ok(v) => v,
        Err(_) => return MigrationKind::Unknown,
    };

    if from.major != to.major {
        MigrationKind::Major
    } else if from.minor != to.minor {
        MigrationKind::Minor
    } else if from.patch != to.patch {
        MigrationKind::Patch
    } else {
        MigrationKind::Unknown
    }
}

/// Helper to format language-level compiler deprecation diagnostics
pub fn format_compiler_deprecation_warning(
    item_kind: &str,
    item_name: &str,
    since: Option<&str>,
    replacement: Option<&str>,
    removal_version: Option<&str>,
    message: Option<&str>,
) -> String {
    let mut out = format!("warning: {} '{}' is deprecated\n  |", item_kind, item_name);
    if let Some(s) = since {
        out.push_str(&format!("\n  = since: {}", s));
    }
    if let Some(r) = replacement {
        out.push_str(&format!("\n  = replacement: '{}'", r));
    }
    if let Some(rem) = removal_version {
        out.push_str(&format!(
            "\n  = note: '{}' is scheduled for removal in {}",
            item_name, rem
        ));
    }
    if let Some(m) = message {
        out.push_str(&format!("\n  = note: {}", m));
    }
    out
}
