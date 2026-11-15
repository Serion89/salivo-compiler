// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// Target machine configuration for the Salivo LLVM backend.
///
/// Encapsulates target triple detection, CPU feature selection, and
/// optimization level configuration. All LLVM target APIs are isolated here.
use crate::diagnostics::BackendError;
use inkwell::module::Module;
use inkwell::targets::{
    CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetMachine, TargetTriple,
};
use inkwell::OptimizationLevel;
use std::path::Path;

/// Salivo-native optimization level, decoupled from LLVM's representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SalivoOptLevel {
    /// No optimization (O0). Best for debugging.
    Debug,
    /// Light optimization (O1).
    Less,
    /// Standard optimization (O2). Default for release builds.
    Default,
    /// Aggressive optimization (O3). Maximum performance.
    Aggressive,
}

impl SalivoOptLevel {
    /// Convert to LLVM's OptimizationLevel.
    pub fn to_llvm(self) -> OptimizationLevel {
        match self {
            SalivoOptLevel::Debug => OptimizationLevel::None,
            SalivoOptLevel::Less => OptimizationLevel::Less,
            SalivoOptLevel::Default => OptimizationLevel::Default,
            SalivoOptLevel::Aggressive => OptimizationLevel::Aggressive,
        }
    }

    /// Convert to LLVM New Pass Manager pipeline string.
    pub fn to_pass_pipeline(self) -> &'static str {
        match self {
            SalivoOptLevel::Debug => "default<O0>",
            SalivoOptLevel::Less => "default<O1>",
            SalivoOptLevel::Default => "default<O3>",
            SalivoOptLevel::Aggressive => "default<O3>",
        }
    }
}

/// Configuration for native code generation.
#[derive(Debug, Clone)]
pub struct TargetConfig {
    pub opt_level: SalivoOptLevel,
    pub target_triple: Option<String>,
    pub cpu: String,
    pub features: String,
    pub reloc_mode: RelocMode,
    pub code_model: CodeModel,
}

impl Default for TargetConfig {
    fn default() -> Self {
        Self {
            opt_level: SalivoOptLevel::Aggressive,
            target_triple: None, // Use host default
            cpu: "native".to_string(),
            features: String::new(),
            reloc_mode: RelocMode::PIC,
            code_model: CodeModel::Default,
        }
    }
}

/// Manages LLVM target initialization and TargetMachine creation.
pub struct TargetManager;

impl TargetManager {
    /// Creates an LLVM TargetMachine from a TargetConfig.
    pub fn create_target_machine(config: &TargetConfig) -> Result<TargetMachine, BackendError> {
        Target::initialize_x86(&InitializationConfig::default());
        Target::initialize_aarch64(&InitializationConfig::default());

        let triple = match &config.target_triple {
            Some(t) => TargetTriple::create(t),
            None => TargetMachine::get_default_triple(),
        };

        let target =
            Target::from_triple(&triple).map_err(|e| BackendError::InternalCompilerError {
                message: format!("Invalid target triple '{}': {}", triple, e),
                location: "target.rs",
            })?;

        // SALIVO_CPU picks the CPU for binaries that run elsewhere (e.g. x86-64-v3 for Salivo OS)
        let cpu = std::env::var("SALIVO_CPU").unwrap_or_else(|_| config.cpu.clone());
        let cpu_name = if cpu == "native" {
            TargetMachine::get_host_cpu_name().to_string()
        } else {
            cpu.clone()
        };

        let cpu_features = if cpu == "native" {
            TargetMachine::get_host_cpu_features().to_string()
        } else {
            config.features.clone()
        };

        target
            .create_target_machine(
                &triple,
                &cpu_name,
                &cpu_features,
                config.opt_level.to_llvm(),
                config.reloc_mode,
                config.code_model,
            )
            .ok_or_else(|| BackendError::InternalCompilerError {
                message: format!("Failed to create TargetMachine for triple '{}'", triple),
                location: "target.rs",
            })
    }

    /// Attaches target triple and data layout from TargetMachine to the given Module.
    pub fn configure_module(target_machine: &TargetMachine, module: &Module<'_>) {
        module.set_data_layout(&target_machine.get_target_data().get_data_layout());
        module.set_triple(&target_machine.get_triple());
    }

    /// Runs LLVM's New Pass Manager optimization pipeline over the module.
    pub fn optimize_module(
        target_machine: &TargetMachine,
        module: &Module<'_>,
        opt_level: SalivoOptLevel,
    ) -> Result<(), BackendError> {
        if opt_level == SalivoOptLevel::Debug {
            return Ok(());
        }

        let pass_options = inkwell::passes::PassBuilderOptions::create();
        pass_options.set_loop_vectorization(true);
        pass_options.set_loop_slp_vectorization(true);
        pass_options.set_loop_unrolling(true);
        pass_options.set_merge_functions(true);

        let pipeline = opt_level.to_pass_pipeline();
        module
            .run_passes(pipeline, target_machine, pass_options)
            .map_err(|e| BackendError::InternalCompilerError {
                message: format!(
                    "LLVM pass optimization failed (pipeline '{}'): {}",
                    pipeline, e
                ),
                location: "target.rs",
            })?;
        Ok(())
    }
}

/// Legacy helper for target machine creation.
pub fn create_target_machine(config: &TargetConfig) -> Result<TargetMachine, BackendError> {
    TargetManager::create_target_machine(config)
}

/// Emit a native object file from an LLVM Module.
pub fn emit_object_file(
    target_machine: &TargetMachine,
    module: &Module<'_>,
    output_path: &Path,
) -> Result<(), BackendError> {
    target_machine
        .write_to_file(module, FileType::Object, output_path)
        .map_err(|e| BackendError::ObjectEmissionFailed(e.to_string()))
}

/// Emit assembly text from an LLVM Module.
pub fn emit_assembly(
    target_machine: &TargetMachine,
    module: &Module<'_>,
    output_path: &Path,
) -> Result<(), BackendError> {
    target_machine
        .write_to_file(module, FileType::Assembly, output_path)
        .map_err(|e| BackendError::ObjectEmissionFailed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_opt_level_mapping() {
        assert_eq!(SalivoOptLevel::Debug.to_llvm(), OptimizationLevel::None);
        assert_eq!(SalivoOptLevel::Less.to_llvm(), OptimizationLevel::Less);
        assert_eq!(
            SalivoOptLevel::Default.to_llvm(),
            OptimizationLevel::Default
        );
        assert_eq!(
            SalivoOptLevel::Aggressive.to_llvm(),
            OptimizationLevel::Aggressive
        );
    }

    #[test]
    fn test_target_machine_creation() {
        let config = TargetConfig::default();
        let tm = TargetManager::create_target_machine(&config);
        assert!(tm.is_ok());
    }
}
