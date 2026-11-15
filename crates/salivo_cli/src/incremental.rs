// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntry {
    pub source_hash: String,
    pub module_name: String,
    pub timestamp: u64,
    pub artifact_path: Option<String>,
    pub executable_path: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CacheManifest {
    pub compiler_version: String,
    pub entries: HashMap<String, CacheEntry>,
    pub module_dependencies: HashMap<String, Vec<String>>,
}

pub struct BuildCache {
    pub cache_dir: PathBuf,
    pub artifacts_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub manifest: CacheManifest,
}

impl BuildCache {
    pub fn new(project_root: &Path) -> Self {
        let cache_dir = project_root.join(".salivo").join("cache");
        let artifacts_dir = cache_dir.join("artifacts");
        let manifest_path = cache_dir.join("cache_manifest.json");

        let _ = fs::create_dir_all(&artifacts_dir);

        let manifest = if manifest_path.exists() {
            fs::read_to_string(&manifest_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default()
        } else {
            CacheManifest {
                compiler_version: "1.0.0".to_string(),
                entries: HashMap::new(),
                module_dependencies: HashMap::new(),
            }
        };

        Self {
            cache_dir,
            artifacts_dir,
            manifest_path,
            manifest,
        }
    }

    pub fn get_entry(&self, source_hash: &str) -> Option<&CacheEntry> {
        self.manifest.entries.get(source_hash)
    }

    pub fn store_entry(&mut self, entry: CacheEntry) {
        self.manifest
            .entries
            .insert(entry.source_hash.clone(), entry);
        self.save_manifest();
    }

    pub fn store_artifact(&self, source_hash: &str, bytes: &[u8]) -> PathBuf {
        let path = self.artifacts_dir.join(format!("{}.o", source_hash));
        let _ = fs::write(&path, bytes);
        path
    }

    pub fn update_dependencies(&mut self, module: &str, imports: Vec<String>) {
        self.manifest
            .module_dependencies
            .insert(module.to_string(), imports);
        self.save_manifest();
    }

    pub fn invalidate_module(&mut self, module: &str) {
        let mut to_remove = Vec::new();
        for (hash, entry) in &self.manifest.entries {
            if entry.module_name == module {
                to_remove.push(hash.clone());
            }
        }
        for hash in to_remove {
            self.manifest.entries.remove(&hash);
        }
        self.save_manifest();
    }

    pub fn clear(&mut self) -> Result<(), std::io::Error> {
        self.manifest.entries.clear();
        self.manifest.module_dependencies.clear();
        if self.cache_dir.exists() {
            fs::remove_dir_all(&self.cache_dir)?;
        }
        fs::create_dir_all(&self.artifacts_dir)?;
        self.save_manifest();
        Ok(())
    }

    fn save_manifest(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.manifest) {
            let _ = fs::write(&self.manifest_path, json);
        }
    }
}

pub struct ContentFingerprint;

impl ContentFingerprint {
    pub fn compute_source_hash(source: &str, opt_level: &str) -> String {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        use std::hash::Hasher;
        hasher.write(source.as_bytes());
        hasher.write(opt_level.as_bytes());
        hasher.write(b"salivoc_1.0.0");
        format!("{:016x}", hasher.finish())
    }
}

#[derive(Debug, Clone)]
pub struct DependencyNode {
    pub module_name: String,
    pub file_path: PathBuf,
    pub imports: Vec<String>,
    pub dependents: Vec<String>,
}

pub struct CompilerDependencyGraph {
    pub nodes: HashMap<String, DependencyNode>,
}

impl Default for CompilerDependencyGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl CompilerDependencyGraph {
    pub fn new() -> Self {
        Self {
            nodes: HashMap::new(),
        }
    }

    pub fn add_node(&mut self, module_name: &str, file_path: &Path, imports: Vec<String>) {
        self.nodes.insert(
            module_name.to_string(),
            DependencyNode {
                module_name: module_name.to_string(),
                file_path: file_path.to_path_buf(),
                imports: imports.clone(),
                dependents: Vec::new(),
            },
        );

        // Update reverse dependency edges
        for imp in imports {
            if let Some(dep_node) = self.nodes.get_mut(&imp) {
                if !dep_node.dependents.contains(&module_name.to_string()) {
                    dep_node.dependents.push(module_name.to_string());
                }
            }
        }
    }

    pub fn find_transitive_dependents(&self, root_module: &str) -> HashSet<String> {
        let mut visited = HashSet::new();
        let mut queue = vec![root_module.to_string()];

        while let Some(current) = queue.pop() {
            if visited.insert(current.clone()) {
                if let Some(node) = self.nodes.get(&current) {
                    for dep in &node.dependents {
                        queue.push(dep.clone());
                    }
                }
            }
        }

        visited
    }
}

#[derive(Debug, Clone)]
pub struct BuildPlanSummary {
    pub hits: usize,
    pub misses: usize,
    pub recompiled_modules: Vec<String>,
}

pub struct IncrementalBuildPlanner;

impl IncrementalBuildPlanner {
    pub fn plan(
        cache: &BuildCache,
        graph: &CompilerDependencyGraph,
        sources: &[(PathBuf, String)],
    ) -> BuildPlanSummary {
        let mut hits = 0;
        let mut misses = 0;
        let mut recompiled = Vec::new();

        for (path, source) in sources {
            let mod_name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let hash = ContentFingerprint::compute_source_hash(source, "debug");

            if let Some(entry) = cache.get_entry(&hash) {
                if entry.status == "Hit" {
                    hits += 1;
                    continue;
                }
            }

            misses += 1;
            recompiled.push(mod_name.clone());

            // Invalidate downstream dependents
            let dependents = graph.find_transitive_dependents(&mod_name);
            for dep in dependents {
                if !recompiled.contains(&dep) {
                    recompiled.push(dep);
                }
            }
        }

        BuildPlanSummary {
            hits,
            misses,
            recompiled_modules: recompiled,
        }
    }
}
