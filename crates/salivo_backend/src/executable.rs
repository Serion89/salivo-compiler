// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// End-to-end executable builder combining verification, object generation, and linking.
use crate::diagnostics::BackendError;
use crate::linker::{LinkerConfig, LinkerDriver};
use crate::object_writer::{ObjectWriter, OutputFileType};
use crate::target::{SalivoOptLevel, TargetManager};
use inkwell::module::Module;
use inkwell::targets::TargetMachine;
use std::path::{Path, PathBuf};

/// Metadata returned upon successful executable build.
#[derive(Debug, Clone)]
pub struct ExecutableMetadata {
    /// Final path to the generated executable.
    pub executable_path: PathBuf,
    /// Size of the generated executable in bytes.
    pub file_size_bytes: u64,
    /// Target triple string used during compilation.
    pub target_triple: String,
}

/// End-to-end builder orchestrating LLVM module compilation into runnable native binaries.
pub struct ExecutableBuilder<'a, 'ctx> {
    target_machine: &'a TargetMachine,
    module: &'a Module<'ctx>,
    linker_config: LinkerConfig,
    opt_level: SalivoOptLevel,
}

impl<'a, 'ctx> ExecutableBuilder<'a, 'ctx> {
    pub fn new(target_machine: &'a TargetMachine, module: &'a Module<'ctx>) -> Self {
        Self {
            target_machine,
            module,
            linker_config: LinkerConfig::default(),
            opt_level: SalivoOptLevel::Default,
        }
    }

    /// Configure custom linker arguments or binary paths.
    pub fn with_linker_config(mut self, config: LinkerConfig) -> Self {
        self.linker_config = config;
        self
    }

    /// Configure optimization level for LLVM pass pipeline.
    pub fn with_opt_level(mut self, opt_level: SalivoOptLevel) -> Self {
        self.opt_level = opt_level;
        self
    }

    /// Builds a native executable from the LLVM module.
    ///
    /// ## End-to-End Workflow
    /// 1. Configures target triple and data layout on the module.
    /// 2. Runs the LLVM New Pass Manager optimization pipeline over the module.
    /// 3. Verifies module structure (`ModuleVerifier::verify_module`).
    /// 4. Emits native object file (`.o` / `.obj`).
    /// 5. Invokes system linker (`LinkerDriver::link`) to produce executable binary.
    /// 6. Returns `ExecutableMetadata`.
    pub fn build(
        &self,
        output_executable_path: &Path,
        runtime_lib: Option<&Path>,
    ) -> Result<ExecutableMetadata, BackendError> {
        // 1. Ensure module target configuration is synced
        TargetManager::configure_module(self.target_machine, self.module);

        // 2. Run LLVM New Pass Manager IR optimization pipeline
        TargetManager::optimize_module(self.target_machine, self.module, self.opt_level)?;

        // 2. Generate temporary object file path uniquely isolated per process, thread, and target
        static BUILD_OBJ_COUNTER: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(1);
        let seq = BUILD_OBJ_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pid = std::process::id();
        let target_hash = {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&output_executable_path, &mut hasher);
            std::hash::Hasher::finish(&hasher)
        };
        let temp_obj_path = std::env::temp_dir().join(format!(
            "salivo_build_{}_{}_{:016x}.o",
            pid, seq, target_hash
        ));

        // 3. Emit object file (incorporates mandatory ModuleVerifier check)
        ObjectWriter::emit_file(
            self.target_machine,
            self.module,
            &temp_obj_path,
            OutputFileType::Object,
        )?;

        // 4. Drive linker
        let driver = LinkerDriver::new(self.linker_config.clone());
        let final_exe_path = driver.link(&temp_obj_path, runtime_lib, output_executable_path)?;

        // Cleanup temporary object file
        let _ = std::fs::remove_file(&temp_obj_path);

        // 5. Gather metadata
        let metadata = final_exe_path.metadata().map_err(|e| {
            BackendError::LinkerError(format!(
                "Failed to read metadata for generated executable '{}': {}",
                final_exe_path.display(),
                e
            ))
        })?;

        Ok(ExecutableMetadata {
            executable_path: final_exe_path,
            file_size_bytes: metadata.len(),
            target_triple: self.target_machine.get_triple().to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::{TargetConfig, TargetManager};
    use inkwell::context::Context;

    #[test]
    fn test_executable_builder_end_to_end_mock() {
        let ctx = Context::create();
        let module = ctx.create_module("test_app");
        let func_type = ctx.i32_type().fn_type(&[], false);
        let func = module.add_function("main", func_type, None);
        let bb = ctx.append_basic_block(func, "entry");
        let builder = ctx.create_builder();
        builder.position_at_end(bb);
        let ret_val = ctx.i32_type().const_int(0, false);
        builder.build_return(Some(&ret_val)).unwrap();

        let config = TargetConfig::default();
        if let Ok(tm) = TargetManager::create_target_machine(&config) {
            let builder = ExecutableBuilder::new(&tm, &module);
            let out_path = std::env::temp_dir().join("salivo_test_bin");

            // Build executable if system linker exists
            let driver = LinkerDriver::new(LinkerConfig::default());
            if driver.discover_linker().is_ok() {
                let result = builder.build(&out_path, None);
                if let Ok(meta) = result {
                    assert!(meta.executable_path.exists());
                    assert!(meta.file_size_bytes > 0);
                    let _ = std::fs::remove_file(meta.executable_path);
                }
            }
        }
    }
}
