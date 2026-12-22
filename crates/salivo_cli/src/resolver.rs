// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::diagnostics::CompilerError;
use crate::lockfile::{LockedPackage, Lockfile};
use crate::manifest::{Dependency, Manifest};
use crate::semver::{SemVer, VersionReq};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

pub const SALIVO_COMPILER_VERSION: &str = "1.0.0";

#[derive(Debug, Clone)]
pub struct ResolvedNode {
    pub name: String,
    pub version: String,
    pub path: PathBuf,
    pub manifest: Manifest,
    pub dependencies: Vec<String>,
    pub active_features: HashSet<String>,
    pub is_dev_dependency: bool,
}

#[derive(Debug, Clone)]
pub struct DependencyGraph {
    pub root_name: String,
    pub nodes: HashMap<String, ResolvedNode>,
    pub build_order: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ResolveOptions {
    pub include_dev_deps: bool,
    pub direct_minimal_versions: bool,
    pub active_features: HashSet<String>,
    pub all_features: bool,
    pub no_default_features: bool,
    pub target_platform: Option<String>,
}

pub fn resolve_workspace_dependencies(
    root_dir: &Path,
) -> Result<(DependencyGraph, Lockfile), CompilerError> {
    resolve_workspace_dependencies_with_options(root_dir, &ResolveOptions::default())
}

pub fn resolve_workspace_dependencies_with_options(
    root_dir: &Path,
    opts: &ResolveOptions,
) -> Result<(DependencyGraph, Lockfile), CompilerError> {
    let root_toml = root_dir.join("salivo.toml");
    if !root_toml.exists() {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("salivo.toml not found in {}", root_dir.display()),
        )));
    }

    let root_content = fs::read_to_string(&root_toml).map_err(CompilerError::IoError)?;
    let root_manifest: Manifest = toml::from_str(&root_content).map_err(|e| {
        CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "Failed to parse salivo.toml in {}: {}",
                root_dir.display(),
                e
            ),
        ))
    })?;

    // Check root package MSRV
    if let Some(pkg) = &root_manifest.package {
        if let Some(msrv) = pkg.get_compiler_version() {
            if !semver_matches(SALIVO_COMPILER_VERSION, msrv) {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Package '{}' requires Salivo compiler version '{}', but current compiler version is '{}'",
                        pkg.name, msrv, SALIVO_COMPILER_VERSION
                    ),
                )));
            }
        }
    }

    let mut nodes = HashMap::new();
    let root_name = if let Some(pkg) = &root_manifest.package {
        pkg.name.clone()
    } else {
        "workspace_root".to_string()
    };

    let mut queue = VecDeque::new();
    let mut root_names: Vec<String> = Vec::new();
    // Re-expansions per node, bounded so a version that keeps flipping reports a conflict.
    let mut requeues: HashMap<String, usize> = HashMap::new();
    const MAX_REEXPANSIONS: usize = 64;
    let mut visited_paths = HashSet::new();
    let mut required_by: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut parent_chains: HashMap<String, String> = HashMap::new();
    parent_chains.insert(root_name.clone(), root_name.clone());

    let host_os = opts
        .target_platform
        .clone()
        .unwrap_or_else(|| std::env::consts::OS.to_string());

    if let Some(pkg) = &root_manifest.package {
        let active_feats = resolve_active_features(
            &root_manifest,
            &opts.active_features,
            opts.all_features,
            opts.no_default_features,
        );

        nodes.insert(
            pkg.name.clone(),
            ResolvedNode {
                name: pkg.name.clone(),
                version: pkg.version.clone(),
                path: root_dir.to_path_buf(),
                manifest: root_manifest.clone(),
                dependencies: Vec::new(),
                active_features: active_feats,
                is_dev_dependency: false,
            },
        );
        root_names.push(pkg.name.clone());
        queue.push_back((
            pkg.name.clone(),
            root_dir.to_path_buf(),
            root_manifest.clone(),
            true, // is_root
        ));
    } else if let Some(ws) = &root_manifest.workspace {
        let mut members = ws.members.clone();
        members.sort();
        for member in &members {
            let member_path = root_dir.join(member);
            let member_toml = member_path.join("salivo.toml");
            if member_toml.exists() {
                let content = fs::read_to_string(&member_toml).map_err(CompilerError::IoError)?;
                let manifest: Manifest = toml::from_str(&content).map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Failed to parse member salivo.toml in {}: {}",
                            member_path.display(),
                            e
                        ),
                    ))
                })?;
                if let Some(pkg) = &manifest.package {
                    if let Some(msrv) = pkg.get_compiler_version() {
                        if !semver_matches(SALIVO_COMPILER_VERSION, msrv) {
                            return Err(CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Package '{}' requires Salivo compiler version '{}', but current compiler version is '{}'",
                                    pkg.name, msrv, SALIVO_COMPILER_VERSION
                                ),
                            )));
                        }
                    }

                    let active_feats = resolve_active_features(
                        &manifest,
                        &opts.active_features,
                        opts.all_features,
                        opts.no_default_features,
                    );

                    nodes.insert(
                        pkg.name.clone(),
                        ResolvedNode {
                            name: pkg.name.clone(),
                            version: pkg.version.clone(),
                            path: member_path.clone(),
                            manifest: manifest.clone(),
                            dependencies: Vec::new(),
                            active_features: active_feats,
                            is_dev_dependency: false,
                        },
                    );
                    root_names.push(pkg.name.clone());
                    queue.push_back((pkg.name.clone(), member_path, manifest, true));
                }
            }
        }
    }

    // Traverse dependencies recursively
    let mut path_stack = Vec::new();
    while let Some((curr_name, curr_path, curr_manifest, is_root_node)) = queue.pop_front() {
        path_stack.push(curr_name.clone());

        let active_feats = if let Some(n) = nodes.get(&curr_name) {
            n.active_features.clone()
        } else {
            HashSet::new()
        };

        // Collect all eligible dependencies (normal + target + dev-dependencies if enabled)
        let mut deps_to_resolve: HashMap<String, (Dependency, bool)> = HashMap::new(); // name -> (spec, is_dev)

        // 1. Normal dependencies (filtering optional deps by active features)
        if let Some(deps) = &curr_manifest.dependencies {
            for (dep_name, dep_spec) in deps {
                if dep_spec.is_optional() {
                    let is_active = opts.all_features
                        || active_feats.contains(dep_name)
                        || active_feats
                            .iter()
                            .any(|f| f == &format!("dep:{}", dep_name) || f == dep_name);
                    if !is_active {
                        continue;
                    }
                }
                deps_to_resolve.insert(dep_name.clone(), (dep_spec.clone(), false));
            }
        }

        // 2. Target-specific dependencies
        if let Some(targets) = &curr_manifest.target {
            for (target_cfg, target_config) in targets {
                if target_cfg_matches(target_cfg, &host_os) {
                    if let Some(target_deps) = &target_config.dependencies {
                        for (dep_name, dep_spec) in target_deps {
                            if dep_spec.is_optional() {
                                let is_active = opts.all_features
                                    || active_feats.contains(dep_name)
                                    || active_feats.iter().any(|f| {
                                        f == &format!("dep:{}", dep_name) || f == dep_name
                                    });
                                if !is_active {
                                    continue;
                                }
                            }
                            deps_to_resolve.insert(dep_name.clone(), (dep_spec.clone(), false));
                        }
                    }
                }
            }
        }

        // 3. Dev-dependencies (only for root/workspace packages if include_dev_deps is true)
        if is_root_node && opts.include_dev_deps {
            if let Some(dev_deps) = &curr_manifest.dev_dependencies {
                for (dep_name, dep_spec) in dev_deps {
                    deps_to_resolve
                        .entry(dep_name.clone())
                        .or_insert_with(|| (dep_spec.clone(), true));
                }
            }
        }

        let mut dep_names = Vec::new();
        let mut sorted_deps: Vec<_> = deps_to_resolve.into_iter().collect();
        sorted_deps.sort_by(|a, b| a.0.cmp(&b.0));

        for (dep_name, (dep_spec, is_dev)) in sorted_deps {
            dep_names.push(dep_name.clone());

            let req_ver_str = dep_spec.get_version().unwrap_or("*").to_string();
            let parent_chain = parent_chains
                .get(&curr_name)
                .cloned()
                .unwrap_or_else(|| curr_name.clone());
            let full_chain = format!("{} -> {}", parent_chain, dep_name);
            parent_chains.entry(dep_name.clone()).or_insert(full_chain);
            required_by
                .entry(dep_name.clone())
                .or_default()
                .push((parent_chain, req_ver_str.clone()));

            if let Some(rel_path) = dep_spec.get_path() {
                let dep_dir = curr_path.join(rel_path);
                let dep_toml = dep_dir.join("salivo.toml");

                if !dep_toml.exists() {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!(
                            "Manifest salivo.toml not found for dependency '{}' at path {}",
                            dep_name,
                            dep_dir.display()
                        ),
                    )));
                }

                let canonical_dep_path = dep_dir.canonicalize().unwrap_or(dep_dir.clone());
                if !visited_paths.insert(canonical_dep_path.clone())
                    && path_stack.contains(&dep_name)
                {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Circular dependency detected: {} -> {}",
                            path_stack.join(" -> "),
                            dep_name
                        ),
                    )));
                }

                if !nodes.contains_key(&dep_name) {
                    let dep_content =
                        fs::read_to_string(&dep_toml).map_err(CompilerError::IoError)?;
                    let dep_manifest: Manifest = toml::from_str(&dep_content).map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!(
                                "Failed to parse dependency salivo.toml at {}: {}",
                                dep_toml.display(),
                                e
                            ),
                        ))
                    })?;

                    if let Some(dpkg) = &dep_manifest.package {
                        // Check MSRV
                        if let Some(msrv) = dpkg.get_compiler_version() {
                            if !semver_matches(SALIVO_COMPILER_VERSION, msrv) {
                                return Err(CompilerError::IoError(std::io::Error::new(
                                    std::io::ErrorKind::InvalidData,
                                    format!(
                                        "Package '{}' requires Salivo compiler version '{}', but current compiler version is '{}'",
                                        dpkg.name, msrv, SALIVO_COMPILER_VERSION
                                    ),
                                )));
                            }
                        }

                        // SemVer check
                        if let Some(req_ver) = dep_spec.get_version() {
                            if !semver_matches(&dpkg.version, req_ver) {
                                let mut conflict_prov = String::new();
                                if let Some(reqs) = required_by.get(&dep_name) {
                                    conflict_prov.push_str("\nResolution conflict path:\n");
                                    for (req_by, req_v) in reqs {
                                        conflict_prov.push_str(&format!(
                                            "  - '{}' requires {} = \"{}\"\n",
                                            req_by, dep_name, req_v
                                        ));
                                    }
                                }
                                return Err(CompilerError::IoError(std::io::Error::new(
                                    std::io::ErrorKind::InvalidData,
                                    format!(
                                        "Version conflict for package '{}': required {}, found {}{}",
                                        dep_name, req_ver, dpkg.version, conflict_prov
                                    ),
                                )));
                            }
                        }

                        let child_feats = resolve_active_features_for_dep(
                            &dep_manifest,
                            dep_spec.get_features(),
                            opts.all_features,
                            !dep_spec.get_default_features(),
                        );

                        nodes.insert(
                            dep_name.clone(),
                            ResolvedNode {
                                name: dep_name.clone(),
                                version: dpkg.version.clone(),
                                path: canonical_dep_path.clone(),
                                manifest: dep_manifest.clone(),
                                dependencies: Vec::new(),
                                active_features: child_feats,
                                is_dev_dependency: is_dev,
                            },
                        );
                        queue.push_back((
                            dep_name.clone(),
                            canonical_dep_path,
                            dep_manifest,
                            false,
                        ));
                    }
                } else if let Some(existing_node) = nodes.get(&dep_name) {
                    if let Some(req_ver) = dep_spec.get_version() {
                        if !semver_matches(&existing_node.version, req_ver) {
                            let mut conflict_prov = String::new();
                            if let Some(reqs) = required_by.get(&dep_name) {
                                conflict_prov.push_str("\nResolution conflict path:\n");
                                for (req_by, req_v) in reqs {
                                    conflict_prov.push_str(&format!(
                                        "  - '{}' requires {} = \"{}\"\n",
                                        req_by, dep_name, req_v
                                    ));
                                }
                            }
                            return Err(CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Version conflict for package '{}': required {}, found {}{}",
                                    dep_name, req_ver, existing_node.version, conflict_prov
                                ),
                            )));
                        }
                    }
                }
            } else {
                // Registry version dependency resolution
                let req_ver = dep_spec.get_version().unwrap_or("*");
                let client = crate::registry::RegistryClient::new(false);
                let reg_url = client.config.default_registry.clone();

                // Check if already pinned in existing lockfile (unless minimal versions requested)
                let existing_lock_file = root_dir.join("salivo.lock");
                let lock_pin = if existing_lock_file.exists() && !opts.direct_minimal_versions {
                    if let Ok(lock) = Lockfile::load_from_file(&existing_lock_file) {
                        lock.package
                            .into_iter()
                            .find(|p| p.name == dep_name && semver_matches(&p.version, req_ver))
                    } else {
                        None
                    }
                } else {
                    None
                };

                let (selected_version, _selected_checksum, _selected_sig, dep_manifest, pkg_path) =
                    if let Some(pin) = lock_pin {
                        let _pkg_dir = client.install_package_verified(
                            &dep_name,
                            &pin.version,
                            Some(&pin.checksum),
                            None,
                        )?;
                        let mat_dir =
                            client.materialize_package(&dep_name, &pin.version, root_dir)?;
                        let dep_toml = mat_dir.join("salivo.toml");
                        let dep_content =
                            fs::read_to_string(&dep_toml).map_err(CompilerError::IoError)?;
                        let dep_manifest: Manifest = toml::from_str(&dep_content).map_err(|e| {
                            CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Failed to parse salivo.toml for locked dependency '{}': {}",
                                    dep_name, e
                                ),
                            ))
                        })?;
                        (
                            pin.version,
                            pin.checksum,
                            String::new(),
                            dep_manifest,
                            mat_dir,
                        )
                    } else {
                        // Query registry for available versions
                        let versions_meta = match crate::registry_http_client::RegistryHttpClient::get_package_versions(&reg_url, &dep_name) {
                        Ok(vers) => vers,
                        Err(e) => {
                            return Err(CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::NotFound,
                                format!("Failed to resolve dependency '{}' from registry {}: {}", dep_name, reg_url, e),
                            )));
                        }
                    };

                        let all_reqs: Vec<&str> = required_by
                            .get(&dep_name)
                            .map(|v| v.iter().map(|(_, r)| r.as_str()).collect())
                            .unwrap_or_default();

                        // Filter unyanked versions matching all accumulated requirements
                        let mut matching: Vec<_> = versions_meta
                            .into_iter()
                            .filter(|m| {
                                if m.is_yanked || !semver_matches(&m.version, req_ver) {
                                    return false;
                                }
                                for other_req in &all_reqs {
                                    if !semver_matches(&m.version, other_req) {
                                        return false;
                                    }
                                }
                                true
                            })
                            .collect();

                        if matching.is_empty() {
                            return Err(CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::NotFound,
                            format!(
                                "No compatible version found for dependency '{}' matching requirement '{}'",
                                dep_name, req_ver
                            ),
                        )));
                        }

                        // Sort versions: ascending if direct_minimal_versions, descending otherwise
                        if opts.direct_minimal_versions {
                            matching.sort_by(|a, b| {
                                let ver_a = SemVer::parse(&a.version).ok();
                                let ver_b = SemVer::parse(&b.version).ok();
                                ver_a.cmp(&ver_b)
                            });
                        } else {
                            matching.sort_by(|a, b| {
                                let ver_a = SemVer::parse(&a.version).ok();
                                let ver_b = SemVer::parse(&b.version).ok();
                                ver_b.cmp(&ver_a)
                            });
                        }

                        let best = matching.remove(0);
                        let _pkg_dir = client.install_package_verified(
                            &dep_name,
                            &best.version,
                            Some(&best.checksum),
                            Some(&best.signature_hex),
                        )?;
                        let mat_dir =
                            client.materialize_package(&dep_name, &best.version, root_dir)?;
                        let dep_toml = mat_dir.join("salivo.toml");
                        let dep_content =
                            fs::read_to_string(&dep_toml).map_err(CompilerError::IoError)?;
                        let dep_manifest: Manifest = toml::from_str(&dep_content).map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("Failed to parse downloaded salivo.toml for dependency '{}': {}", dep_name, e),
                        ))
                    })?;

                        (
                            best.version,
                            best.checksum,
                            best.signature_hex,
                            dep_manifest,
                            mat_dir,
                        )
                    };

                // Check MSRV of resolved package
                if let Some(dpkg) = &dep_manifest.package {
                    if let Some(msrv) = dpkg.get_compiler_version() {
                        if !semver_matches(SALIVO_COMPILER_VERSION, msrv) {
                            return Err(CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Package '{}' requires Salivo compiler version '{}', but current compiler version is '{}'",
                                    dpkg.name, msrv, SALIVO_COMPILER_VERSION
                                ),
                            )));
                        }
                    }
                }

                if !visited_paths.insert(pkg_path.clone()) && path_stack.contains(&dep_name) {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Circular dependency detected: {} -> {}",
                            path_stack.join(" -> "),
                            dep_name
                        ),
                    )));
                }

                if let Some(existing_node) = nodes.get_mut(&dep_name) {
                    if existing_node.version != selected_version {
                        let all_satisfied = required_by
                            .get(&dep_name)
                            .map(|reqs| {
                                reqs.iter()
                                    .all(|(_, r)| semver_matches(&selected_version, r))
                            })
                            .unwrap_or(true);

                        if all_satisfied {
                            // The new version has its own dependencies: recompute them from its
                            // manifest (the node may already have been expanded from the old one).
                            let n = requeues.entry(dep_name.clone()).or_insert(0);
                            *n += 1;
                            if *n > MAX_REEXPANSIONS {
                                return Err(CompilerError::IoError(std::io::Error::new(
                                    std::io::ErrorKind::InvalidData,
                                    format!(
                                        "Dependency conflict for package '{}': resolution does not settle on one version",
                                        dep_name
                                    ),
                                )));
                            }
                            existing_node.version = selected_version.clone();
                            existing_node.path = pkg_path.clone();
                            existing_node.manifest = dep_manifest.clone();
                            existing_node.active_features = resolve_active_features_for_dep(
                                &dep_manifest,
                                dep_spec.get_features(),
                                opts.all_features,
                                !dep_spec.get_default_features(),
                            );
                            if !queue.iter().any(|(q, ..)| q == &dep_name) {
                                queue.push_back((
                                    dep_name.clone(),
                                    pkg_path.clone(),
                                    dep_manifest.clone(),
                                    false,
                                ));
                            }
                        } else {
                            let mut conflict_prov = String::new();
                            if let Some(reqs) = required_by.get(&dep_name) {
                                conflict_prov.push_str("\nResolution conflict path:\n");
                                for (req_by, req_v) in reqs {
                                    conflict_prov.push_str(&format!(
                                        "  - '{}' requires {} = \"{}\"\n",
                                        req_by, dep_name, req_v
                                    ));
                                }
                            }
                            return Err(CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Dependency conflict for package '{}': conflicting requirements resolved to {} and {}{}",
                                    dep_name, existing_node.version, selected_version, conflict_prov
                                ),
                            )));
                        }
                    }
                } else {
                    let child_feats = resolve_active_features_for_dep(
                        &dep_manifest,
                        dep_spec.get_features(),
                        opts.all_features,
                        !dep_spec.get_default_features(),
                    );

                    nodes.insert(
                        dep_name.clone(),
                        ResolvedNode {
                            name: dep_name.clone(),
                            version: selected_version,
                            path: pkg_path.clone(),
                            manifest: dep_manifest.clone(),
                            dependencies: Vec::new(),
                            active_features: child_feats,
                            is_dev_dependency: is_dev,
                        },
                    );
                    queue.push_back((dep_name.clone(), pkg_path, dep_manifest, false));
                }
            }
        }

        if let Some(node) = nodes.get_mut(&curr_name) {
            node.dependencies = dep_names;
        }

        path_stack.pop();
    }

    // A downgrade can orphan nodes only the old version needed: keep what the roots still reach.
    let mut reachable: HashSet<String> = HashSet::new();
    let mut stack: Vec<String> = root_names.clone();
    while let Some(name) = stack.pop() {
        if let Some(node) = nodes.get(&name) {
            if reachable.insert(name) {
                stack.extend(node.dependencies.iter().cloned());
            }
        }
    }
    nodes.retain(|name, _| reachable.contains(name));

    let build_order = topological_sort_nodes(&nodes)?;

    // Generate Lockfile
    let client = crate::registry::RegistryClient::new(false);
    let reg_url = client.config.default_registry.clone();
    let mut locked_packages = Vec::new();
    for name in &build_order {
        if let Some(node) = nodes.get(name) {
            let checksum = crate::archive::PackageArchive::create_from_dir(&node.path)?.checksum;
            let is_registry_pkg = node.path.components().any(|c| c.as_os_str() == "packages")
                || node.path.components().any(|c| c.as_os_str() == "cache");
            let is_root = name == &root_name;
            let source = if is_registry_pkg {
                format!("registry+{}", reg_url)
            } else if is_root {
                "local+root".to_string()
            } else {
                // Relative to the root package, also for a sibling (`../liba`), so the lock file is
                // the same on every machine; an absolute path only across drives.
                match relative_path(&node.path, root_dir) {
                    Some(rel) => format!("local+{}", rel.replace('\\', "/")),
                    None => format!("local+{}", strip_verbatim(&node.path)),
                }
            };
            locked_packages.push(LockedPackage {
                name: node.name.clone(),
                version: node.version.clone(),
                source,
                checksum,
                dependencies: node.dependencies.clone(),
            });
        }
    }

    let lockfile = Lockfile {
        package: locked_packages,
        metadata: Default::default(),
    };

    Ok((
        DependencyGraph {
            root_name,
            nodes,
            build_order,
        },
        lockfile,
    ))
}

fn resolve_active_features(
    manifest: &Manifest,
    user_features: &HashSet<String>,
    all_features: bool,
    no_default_features: bool,
) -> HashSet<String> {
    let mut active = HashSet::new();

    if let Some(features_map) = &manifest.features {
        if all_features {
            for k in features_map.keys() {
                active.insert(k.clone());
            }
        } else {
            if !no_default_features && features_map.contains_key("default") {
                active.insert("default".to_string());
            }
            for f in user_features {
                active.insert(f.clone());
            }
        }

        // Recursively expand feature dependencies
        let mut changed = true;
        while changed {
            changed = false;
            let current: Vec<String> = active.iter().cloned().collect();
            for feat in current {
                if let Some(sub_feats) = features_map.get(&feat) {
                    for sub in sub_feats {
                        if active.insert(sub.clone()) {
                            changed = true;
                        }
                    }
                }
            }
        }
    }

    active
}

fn resolve_active_features_for_dep(
    manifest: &Manifest,
    dep_features: &[String],
    all_features: bool,
    no_default_features: bool,
) -> HashSet<String> {
    let mut user_set = HashSet::new();
    for f in dep_features {
        user_set.insert(f.clone());
    }
    resolve_active_features(manifest, &user_set, all_features, no_default_features)
}

fn target_cfg_matches(cfg_str: &str, target_platform: &str) -> bool {
    let trimmed = cfg_str.trim();
    let target = target_platform.to_lowercase();

    // Extract target_arch and target_os from target_platform (e.g. "x86_64-linux", "aarch64-windows", "windows", "linux")
    let (target_arch, target_os) = if target.contains('-') {
        let parts: Vec<&str> = target.split('-').collect();
        if parts.len() >= 2 {
            (parts[0], parts[parts.len() - 1])
        } else {
            ("x86_64", target.as_str())
        }
    } else {
        (std::env::consts::ARCH, target.as_str())
    };

    if trimmed == "cfg(windows)" || trimmed == "windows" {
        return target_os == "windows";
    }
    if trimmed == "cfg(unix)" || trimmed == "unix" {
        return target_os != "windows";
    }
    if trimmed == "cfg(linux)" || trimmed == "linux" {
        return target_os == "linux";
    }
    if trimmed == "cfg(macos)" || trimmed == "macos" || trimmed == "darwin" {
        return target_os == "macos" || target_os == "darwin";
    }
    if trimmed.contains("target_os = \"windows\"") {
        return target_os == "windows";
    }
    if trimmed.contains("target_os = \"linux\"") {
        return target_os == "linux";
    }
    if trimmed.contains("target_os = \"macos\"") {
        return target_os == "macos" || target_os == "darwin";
    }
    if trimmed.contains("target_arch = \"x86_64\"")
        || trimmed == "cfg(x86_64)"
        || trimmed == "x86_64"
    {
        return target_arch == "x86_64";
    }
    if trimmed.contains("target_arch = \"aarch64\"")
        || trimmed == "cfg(aarch64)"
        || trimmed == "aarch64"
        || trimmed == "arm64"
    {
        return target_arch == "aarch64" || target_arch == "arm64";
    }
    if trimmed.contains("target_arch = \"wasm32\"")
        || trimmed == "cfg(wasm32)"
        || trimmed == "wasm32"
    {
        return target_arch == "wasm32";
    }
    // Default fallback: match if subslice equals target_platform, target_os, or target_arch
    trimmed.contains(&target) || trimmed.contains(target_os) || trimmed.contains(target_arch)
}

pub fn semver_matches(actual: &str, required: &str) -> bool {
    let ver = match SemVer::parse(actual) {
        Ok(v) => v,
        Err(_) => return actual == required || required == "*",
    };
    let req = match VersionReq::parse(required) {
        Ok(r) => r,
        Err(_) => return actual == required || required == "*",
    };
    req.matches(&ver)
}

fn topological_sort_nodes(
    nodes: &HashMap<String, ResolvedNode>,
) -> Result<Vec<String>, CompilerError> {
    let mut order = Vec::new();
    let mut visited = HashSet::new();
    let mut stack = HashSet::new();

    fn dfs(
        node_name: &str,
        nodes: &HashMap<String, ResolvedNode>,
        visited: &mut HashSet<String>,
        stack: &mut HashSet<String>,
        order: &mut Vec<String>,
    ) -> Result<(), CompilerError> {
        visited.insert(node_name.to_string());
        stack.insert(node_name.to_string());

        if let Some(node) = nodes.get(node_name) {
            for dep in &node.dependencies {
                if !visited.contains(dep) {
                    dfs(dep, nodes, visited, stack, order)?;
                } else if stack.contains(dep) {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Circular dependency detected involving package {}",
                            node_name
                        ),
                    )));
                }
            }
        }

        stack.remove(node_name);
        order.push(node_name.to_string());
        Ok(())
    }

    let mut node_names: Vec<_> = nodes.keys().collect();
    node_names.sort();
    for name in node_names {
        if !visited.contains(name) {
            dfs(name, nodes, &mut visited, &mut stack, &mut order)?;
        }
    }

    Ok(order)
}

/// Traverses a resolved dependency graph and collects deprecation diagnostics
pub fn check_graph_deprecations(
    graph: &DependencyGraph,
    is_locked_resolution: bool,
) -> Vec<crate::deprecation::MigrationDiagnostic> {
    let mut diagnostics = Vec::new();
    let mut visited = HashSet::new();

    // Map each node to its ancestors/dependency chain from root
    let mut chains: HashMap<String, Vec<String>> = HashMap::new();
    chains.insert(graph.root_name.clone(), vec![graph.root_name.clone()]);

    let mut queue = VecDeque::new();
    queue.push_back(graph.root_name.clone());

    while let Some(curr) = queue.pop_front() {
        if let Some(node) = graph.nodes.get(&curr) {
            let current_chain = chains
                .get(&curr)
                .cloned()
                .unwrap_or_else(|| vec![curr.clone()]);
            for dep in &node.dependencies {
                if !chains.contains_key(dep) {
                    let mut dep_chain = current_chain.clone();
                    dep_chain.push(dep.clone());
                    chains.insert(dep.clone(), dep_chain);
                    queue.push_back(dep.clone());
                }
            }
        }
    }

    for (node_name, node) in &graph.nodes {
        if node_name == &graph.root_name {
            continue;
        }
        if let Some(ref pkg) = node.manifest.package {
            if let Some(ref dep) = pkg.deprecation {
                if dep.is_deprecated && visited.insert(node_name.clone()) {
                    let chain = chains
                        .get(node_name)
                        .cloned()
                        .unwrap_or_else(|| vec![node_name.clone()]);
                    let diag = crate::deprecation::MigrationDiagnostic::new(
                        &pkg.name,
                        &pkg.version,
                        dep,
                        &chain,
                        is_locked_resolution,
                    );
                    diagnostics.push(diag);
                }
            }
        }
    }

    diagnostics.sort_by(|a, b| a.package_name.cmp(&b.package_name));
    diagnostics
}

/// `path` relative to `base` (both may be canonical `\\?\` paths), or None when they share no root.
fn relative_path(path: &Path, base: &Path) -> Option<String> {
    let p: Vec<String> = Path::new(&strip_verbatim(path))
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let b: Vec<String> = Path::new(&strip_verbatim(base))
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if p.is_empty() || b.is_empty() || !p[0].eq_ignore_ascii_case(&b[0]) {
        return None;
    }
    let common = p
        .iter()
        .zip(b.iter())
        .take_while(|(x, y)| x.eq_ignore_ascii_case(y))
        .count();
    let mut parts: Vec<String> = vec!["..".to_string(); b.len() - common];
    parts.extend(p[common..].iter().cloned());
    Some(parts.join("/"))
}

/// A path without the Windows verbatim prefix `\\?\` that `canonicalize` adds.
fn strip_verbatim(path: &Path) -> String {
    let s = path.to_string_lossy();
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
}

#[cfg(test)]
mod lock_path_tests {
    use super::relative_path;
    use std::path::Path;

    #[cfg(not(windows))]
    #[test]
    fn lock_paths_are_relative_to_the_root_package() {
        let root = Path::new("/work/app");
        assert_eq!(
            relative_path(Path::new("/work/app/libs/a"), root).as_deref(),
            Some("libs/a")
        );
        assert_eq!(
            relative_path(Path::new("/work/liba"), root).as_deref(),
            Some("../liba")
        );
    }

    #[cfg(windows)]
    #[test]
    fn lock_paths_are_relative_to_the_root_package() {
        let root = Path::new(r"\\?\C:\work\app");
        assert_eq!(
            relative_path(Path::new(r"\\?\C:\work\app\libs\a"), root).as_deref(),
            Some("libs/a")
        );
        assert_eq!(
            relative_path(Path::new(r"\\?\C:\work\liba"), root).as_deref(),
            Some("../liba")
        );
        assert_eq!(relative_path(Path::new(r"\\?\D:\liba"), root), None);
    }
}
