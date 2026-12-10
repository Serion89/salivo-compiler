// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::diagnostics::CompilerError;
use crate::manifest::{Manifest, PackageType};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Package {
    pub name: String,
    pub path: PathBuf,
    pub manifest: Manifest,
    pub package_type: PackageType,
    pub entry_point: PathBuf, // src/main.sal or src/lib.sal
    pub dependencies: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Workspace {
    pub root_path: PathBuf,
    pub packages: HashMap<String, Package>,
    pub build_order: Vec<String>,
}

pub fn load_workspace(root: &Path) -> Result<Workspace, CompilerError> {
    let toml_path = root.join("salivo.toml");
    if !toml_path.exists() {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("salivo.toml not found in {}", root.display()),
        )));
    }

    let content = fs::read_to_string(&toml_path).map_err(CompilerError::IoError)?;
    let manifest: Manifest = toml::from_str(&content).map_err(|e| {
        CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("Failed to parse salivo.toml: {}", e),
        ))
    })?;

    let mut packages = HashMap::new();

    if let Some(workspace_manifest) = &manifest.workspace {
        // It's a workspace, load members
        for member in &workspace_manifest.members {
            let member_path = root.join(member);
            if member_path.is_dir() {
                // Read member salivo.toml
                let member_toml = member_path.join("salivo.toml");
                if member_toml.exists() {
                    let member_content =
                        fs::read_to_string(&member_toml).map_err(CompilerError::IoError)?;
                    let member_manifest: Manifest =
                        toml::from_str(&member_content).map_err(|e| {
                            CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Failed to parse member salivo.toml in {}: {}",
                                    member_path.display(),
                                    e
                                ),
                            ))
                        })?;

                    if let Some(pkg) = &member_manifest.package {
                        let pkg_name = pkg.name.clone();
                        let parsed_pkg =
                            parse_package(pkg_name.clone(), &member_path, member_manifest)?;
                        if packages.insert(pkg_name.clone(), parsed_pkg).is_some() {
                            return Err(CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!("Duplicate package name '{}' in workspace", pkg_name),
                            )));
                        }
                    }
                }
            } else {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Workspace member '{}' must be a valid directory", member),
                )));
            }
        }
    } else if let Some(pkg) = &manifest.package {
        // Single package
        let pkg_name = pkg.name.clone();
        let parsed_pkg = parse_package(pkg_name.clone(), root, manifest)?;
        packages.insert(pkg_name, parsed_pkg);
    } else {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "salivo.toml must contain [package] or [workspace]",
        )));
    }

    // Path dependencies that are not members (building one member, or a package outside a
    // workspace), and registry dependencies `spm install` placed in <root>/packages/<name>: load
    // them too, so their sources are there to compile
    loop {
        let mut missing = Vec::new();
        for pkg in packages.values() {
            for (dep_name, dep) in pkg.manifest.dependencies.iter().flatten() {
                if packages.contains_key(dep_name) {
                    continue;
                }
                if let Some(rel) = dep.get_path() {
                    missing.push((dep_name.clone(), pkg.path.join(rel)));
                } else {
                    let installed = root.join("packages").join(dep_name);
                    if installed.join("salivo.toml").is_file() {
                        missing.push((dep_name.clone(), installed));
                    }
                }
            }
        }
        if missing.is_empty() {
            break;
        }
        for (dep_name, dep_path) in missing {
            if packages.contains_key(&dep_name) {
                continue;
            }
            let dep_toml = dep_path.join("salivo.toml");
            let dep_content = fs::read_to_string(&dep_toml).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    e.kind(),
                    format!(
                        "path dependency '{}': cannot read {}",
                        dep_name,
                        dep_toml.display()
                    ),
                ))
            })?;
            let dep_manifest: Manifest = toml::from_str(&dep_content).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Failed to parse {}: {}", dep_toml.display(), e),
                ))
            })?;
            let parsed = parse_package(dep_name.clone(), &dep_path, dep_manifest)?;
            packages.insert(dep_name, parsed);
        }
    }

    let build_order = topological_sort(&packages)?;

    Ok(Workspace {
        root_path: root.to_path_buf(),
        packages,
        build_order,
    })
}

fn parse_package(name: String, path: &Path, manifest: Manifest) -> Result<Package, CompilerError> {
    let src_dir = path.join("src");
    if !src_dir.exists() {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("Missing src directory in package {}", name),
        )));
    }

    let main_sal = src_dir.join("main.sal");
    let lib_sal = src_dir.join("lib.sal");

    let (package_type, entry_point) = if let Some(ref pkg) = manifest.package {
        if let Some(ref t) = pkg.package_type {
            match t {
                PackageType::Bin => {
                    if !main_sal.exists() {
                        return Err(CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::NotFound,
                            format!("Package {} is type 'bin' but missing src/main.sal", name),
                        )));
                    }
                    (PackageType::Bin, main_sal)
                }
                PackageType::Lib => {
                    if !lib_sal.exists() {
                        return Err(CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::NotFound,
                            format!("Package {} is type 'lib' but missing src/lib.sal", name),
                        )));
                    }
                    if main_sal.exists() {
                        return Err(CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("Package {} is type 'lib' but contains multiple executable entry points (main.sal)", name),
                        )));
                    }
                    (PackageType::Lib, lib_sal)
                }
            }
        } else {
            // Infer type
            if main_sal.exists() && lib_sal.exists() {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Package {} contains multiple entry points (main.sal and lib.sal) but no type is specified", name),
                )));
            } else if main_sal.exists() {
                (PackageType::Bin, main_sal)
            } else if lib_sal.exists() {
                (PackageType::Lib, lib_sal)
            } else {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!(
                        "Package {} missing entry point (src/main.sal or src/lib.sal)",
                        name
                    ),
                )));
            }
        }
    } else {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Package manifest missing [package] section",
        )));
    };

    let mut dependencies = Vec::new();
    if let Some(deps) = &manifest.dependencies {
        for dep_name in deps.keys() {
            dependencies.push(dep_name.clone());
        }
    }

    Ok(Package {
        name,
        path: path.to_path_buf(),
        manifest,
        package_type,
        entry_point,
        dependencies,
    })
}

fn topological_sort(packages: &HashMap<String, Package>) -> Result<Vec<String>, CompilerError> {
    let mut order = Vec::new();
    let mut visited = HashSet::new();
    let mut stack = HashSet::new();

    fn dfs(
        node: &str,
        packages: &HashMap<String, Package>,
        visited: &mut HashSet<String>,
        stack: &mut HashSet<String>,
        order: &mut Vec<String>,
    ) -> Result<(), CompilerError> {
        visited.insert(node.to_string());
        stack.insert(node.to_string());

        if let Some(pkg) = packages.get(node) {
            for dep in &pkg.dependencies {
                if !visited.contains(dep) {
                    dfs(dep, packages, visited, stack, order)?;
                } else if stack.contains(dep) {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("Circular dependency detected involving package {}", node),
                    )));
                }
            }
        }

        stack.remove(node);
        order.push(node.to_string());
        Ok(())
    }

    for name in packages.keys() {
        if !visited.contains(name) {
            dfs(name, packages, &mut visited, &mut stack, &mut order)?;
        }
    }

    Ok(order)
}
