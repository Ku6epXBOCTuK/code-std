use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::check::CheckError;
use crate::lang::FileRole;
use crate::rust_attributes;
use crate::rust_modules::collect_module_targets;
use crate::source::{CachedSource, rust_source};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    TestOnly,
    Production,
}

impl Reach {
    fn merge(self, other: Self) -> Self {
        if self == Self::Production || other == Self::Production {
            Self::Production
        } else {
            Self::TestOnly
        }
    }
}

struct ModuleEdge {
    target: PathBuf,
    test_only: bool,
}

struct FileModules {
    file_test_only: bool,
    edges: Vec<ModuleEdge>,
}

struct Graph {
    reachability: BTreeMap<PathBuf, Reach>,
    file_test_only: BTreeMap<PathBuf, bool>,
}

impl Graph {
    fn role(&self, path: &Path) -> FileRole {
        let Some(reachability) = self.reachability.get(path) else {
            return FileRole::Untracked;
        };
        if self.file_test_only.get(path).copied().unwrap_or(false) {
            return FileRole::TestOnly;
        }
        match reachability {
            Reach::TestOnly => FileRole::TestOnly,
            Reach::Production => FileRole::Production,
        }
    }
}

#[derive(Debug, Deserialize)]
struct CargoMetadata {
    packages: Vec<CargoPackage>,
}

#[derive(Debug, Deserialize)]
struct CargoPackage {
    targets: Vec<CargoTarget>,
    manifest_path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct CargoTarget {
    kind: Vec<String>,
    src_path: PathBuf,
}

pub(crate) struct Classification {
    pub(crate) roles: BTreeMap<PathBuf, FileRole>,
    pub(crate) reachable: Option<BTreeSet<PathBuf>>,
    pub(crate) roots: BTreeSet<PathBuf>,
    pub(crate) package_dirs: BTreeSet<PathBuf>,
}

struct LoadedRoots {
    roots: Vec<(PathBuf, Reach)>,
    package_dirs: BTreeSet<PathBuf>,
}

pub(crate) fn classify(
    paths: &[PathBuf],
    cache: &mut BTreeMap<PathBuf, CachedSource>,
) -> Result<Classification, CheckError> {
    let mut manifests = BTreeSet::new();
    let mut resolved = Vec::with_capacity(paths.len());
    for path in paths {
        let canonical = fs::canonicalize(path).map_err(|source| CheckError::Io {
            path: path.clone(),
            source,
        })?;
        if let Some(manifest) = nearest_manifest(&canonical) {
            manifests.insert(manifest);
        }
        resolved.push(canonical);
    }

    let scope: BTreeSet<PathBuf> = resolved.iter().cloned().collect();
    let loaded = load_roots(&manifests, &scope)?;
    let roots = loaded.roots;
    let package_dirs = loaded.package_dirs;
    let graph = build_graph(&roots, cache, &scope)?;

    let mut roles = BTreeMap::new();
    for canonical in resolved {
        roles.insert(canonical.clone(), graph.role(&canonical));
    }
    let reachable = if roots.is_empty() {
        None
    } else {
        Some(graph.reachability.keys().cloned().collect())
    };
    let roots = roots.into_iter().map(|(path, _)| path).collect();
    Ok(Classification {
        roles,
        reachable,
        roots,
        package_dirs,
    })
}

fn nearest_manifest(file: &Path) -> Option<PathBuf> {
    let mut directory = file.parent()?;
    loop {
        let candidate = directory.join("Cargo.toml");
        if candidate.is_file() {
            return Some(candidate);
        }
        directory = directory.parent()?;
    }
}

fn load_roots(
    manifests: &BTreeSet<PathBuf>,
    scope: &BTreeSet<PathBuf>,
) -> Result<LoadedRoots, CheckError> {
    let mut roots = Vec::new();
    let mut package_dirs = BTreeSet::new();
    for manifest in manifests {
        for target in cargo_targets(manifest)? {
            let canonical =
                fs::canonicalize(&target.src_path).map_err(|source| CheckError::Cargo {
                    manifest: manifest.clone(),
                    message: format!(
                        "cannot resolve target `{}`: {source}",
                        target.src_path.display()
                    ),
                })?;
            if scope.contains(&canonical) {
                roots.push((canonical, target.reach));
            }
            package_dirs.insert(target.package_dir);
        }
    }
    Ok(LoadedRoots {
        roots,
        package_dirs,
    })
}

struct CargoRoot {
    src_path: PathBuf,
    reach: Reach,
    package_dir: PathBuf,
}

fn cargo_targets(manifest: &Path) -> Result<Vec<CargoRoot>, CheckError> {
    let current_dir = manifest.parent().unwrap_or_else(|| Path::new("."));
    let output = Command::new("cargo")
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--offline",
            "--manifest-path",
        ])
        .arg(manifest)
        .current_dir(current_dir)
        .output()
        .map_err(|source| CheckError::Cargo {
            manifest: manifest.to_path_buf(),
            message: format!("cannot run cargo: {source}"),
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(CheckError::Cargo {
            manifest: manifest.to_path_buf(),
            message: format!("cargo metadata failed: {stderr}"),
        });
    }
    let metadata: CargoMetadata =
        serde_json::from_slice(&output.stdout).map_err(|error| CheckError::Cargo {
            manifest: manifest.to_path_buf(),
            message: format!("cannot parse cargo metadata: {error}"),
        })?;

    let mut targets = Vec::new();
    for package in metadata.packages {
        let package_dir = package
            .manifest_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let package_dir = fs::canonicalize(&package_dir).map_err(|source| CheckError::Cargo {
            manifest: manifest.to_path_buf(),
            message: format!(
                "cannot resolve package directory `{}`: {source}",
                package_dir.display()
            ),
        })?;
        for target in package.targets {
            let reach = if target.kind.iter().any(|kind| kind == "test") {
                Reach::TestOnly
            } else {
                Reach::Production
            };
            targets.push(CargoRoot {
                src_path: target.src_path,
                reach,
                package_dir: package_dir.clone(),
            });
        }
    }
    Ok(targets)
}

fn build_graph(
    roots: &[(PathBuf, Reach)],
    cache: &mut BTreeMap<PathBuf, CachedSource>,
    scope: &BTreeSet<PathBuf>,
) -> Result<Graph, CheckError> {
    let root_paths: BTreeSet<PathBuf> = roots.iter().map(|(path, _)| path.clone()).collect();
    let mut reachability: BTreeMap<PathBuf, Reach> = BTreeMap::new();
    let mut propagated: BTreeMap<PathBuf, Reach> = BTreeMap::new();
    let mut file_test_only: BTreeMap<PathBuf, bool> = BTreeMap::new();
    let mut cache_modules: BTreeMap<PathBuf, FileModules> = BTreeMap::new();
    let mut pending: VecDeque<(PathBuf, Reach)> = roots.iter().cloned().collect();

    while let Some((path, incoming)) = pending.pop_front() {
        let merged = match reachability.get(&path).copied() {
            Some(current) => current.merge(incoming),
            None => incoming,
        };
        if reachability.get(&path).copied() == Some(merged) {
            continue;
        }
        reachability.insert(path.clone(), merged);

        if !cache_modules.contains_key(&path) {
            let modules = load_file_modules(&path, root_paths.contains(&path), cache, scope)?;
            file_test_only.insert(path.clone(), modules.file_test_only);
            cache_modules.insert(path.clone(), modules);
        }

        let modules = &cache_modules[&path];
        let effective = if modules.file_test_only {
            Reach::TestOnly
        } else {
            merged
        };
        if propagated.get(&path).copied() == Some(effective) {
            continue;
        }
        propagated.insert(path.clone(), effective);

        for edge in &modules.edges {
            let child = match effective {
                Reach::TestOnly => Reach::TestOnly,
                Reach::Production => {
                    if edge.test_only {
                        Reach::TestOnly
                    } else {
                        Reach::Production
                    }
                }
            };
            pending.push_back((edge.target.clone(), child));
        }
    }

    Ok(Graph {
        reachability,
        file_test_only,
    })
}

fn load_file_modules(
    path: &Path,
    is_root: bool,
    cache: &mut BTreeMap<PathBuf, CachedSource>,
    scope: &BTreeSet<PathBuf>,
) -> Result<FileModules, CheckError> {
    let cached = rust_source(cache, path)?;
    let root = cached.tree.root_node();
    let file_test_only = rust_attributes::is_test_only(root, &cached.source);
    let targets = collect_module_targets(root, &cached.source, path, is_root, &[], false)?;
    let edges = targets
        .into_iter()
        .filter(|target| scope.contains(&target.file))
        .map(|target| ModuleEdge {
            target: target.file,
            test_only: target.test_only,
        })
        .collect();
    Ok(FileModules {
        file_test_only,
        edges,
    })
}
