// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::diagnostics::CompilerError;
use crate::resolver::DependencyGraph;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct BuildStep {
    pub package_name: String,
    pub version: String,
    pub source_path: PathBuf,
    pub entry_point: PathBuf,
    pub output_binary: PathBuf,
    pub needs_rebuild: bool,
}

#[derive(Debug, Clone)]
pub struct BuildPlan {
    pub target_dir: PathBuf,
    pub release_mode: bool,
    pub steps: Vec<BuildStep>,
}

impl BuildPlan {
    pub fn create(
        graph: &DependencyGraph,
        workspace_root: &Path,
        release: bool,
    ) -> Result<Self, CompilerError> {
        let mode_name = if release { "release" } else { "debug" };
        let target_dir = workspace_root.join("target").join(mode_name);
        fs::create_dir_all(&target_dir).map_err(CompilerError::IoError)?;

        let mut steps = Vec::new();

        for pkg_name in &graph.build_order {
            if let Some(node) = graph.nodes.get(pkg_name) {
                let main_sal = node.path.join("src").join("main.sal");
                let lib_sal = node.path.join("src").join("lib.sal");
                let entry_point = if main_sal.exists() {
                    main_sal
                } else if lib_sal.exists() {
                    lib_sal
                } else {
                    continue;
                };

                let bin_name = if cfg!(windows) {
                    format!("{}.exe", node.name)
                } else {
                    node.name.clone()
                };

                let output_binary = target_dir.join(bin_name);

                // Incremental rebuild determination
                let needs_rebuild = if !output_binary.exists() {
                    true
                } else {
                    let bin_meta = fs::metadata(&output_binary).ok();
                    let bin_mtime = bin_meta.and_then(|m| m.modified().ok());

                    let entry_meta = fs::metadata(&entry_point).ok();
                    let entry_mtime = entry_meta.and_then(|m| m.modified().ok());

                    match (bin_mtime, entry_mtime) {
                        (Some(bm), Some(em)) => em > bm,
                        _ => true,
                    }
                };

                steps.push(BuildStep {
                    package_name: node.name.clone(),
                    version: node.version.clone(),
                    source_path: node.path.clone(),
                    entry_point,
                    output_binary,
                    needs_rebuild,
                });
            }
        }

        Ok(BuildPlan {
            target_dir,
            release_mode: release,
            steps,
        })
    }
}
