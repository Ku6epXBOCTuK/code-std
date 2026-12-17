use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use tree_sitter::Node;

use crate::check::CheckError;
use crate::rust_lang;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileRole {
    Production,
    TestOnly,
    Untracked,
}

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
}

#[derive(Debug, Deserialize)]
struct CargoTarget {
    kind: Vec<String>,
    src_path: PathBuf,
}

pub(crate) fn classify(paths: &[&Path]) -> Result<BTreeMap<PathBuf, FileRole>, CheckError> {
    let mut manifests = BTreeSet::new();
    let mut resolved = Vec::with_capacity(paths.len());
    for path in paths {
        let canonical = fs::canonicalize(path).map_err(|source| CheckError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if let Some(manifest) = nearest_manifest(&canonical) {
            manifests.insert(manifest);
        }
        resolved.push((path.to_path_buf(), canonical));
    }

    let roots = load_roots(&manifests)?;
    let graph = build_graph(&roots)?;

    let mut roles = BTreeMap::new();
    for (original, canonical) in resolved {
        roles.insert(original, graph.role(&canonical));
    }
    Ok(roles)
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

fn load_roots(manifests: &BTreeSet<PathBuf>) -> Result<Vec<(PathBuf, Reach)>, CheckError> {
    let mut roots = Vec::new();
    for manifest in manifests {
        for (src_path, reach) in cargo_targets(manifest)? {
            let canonical = fs::canonicalize(&src_path).map_err(|source| CheckError::Cargo {
                manifest: manifest.clone(),
                message: format!("cannot resolve target `{}`: {source}", src_path.display()),
            })?;
            roots.push((canonical, reach));
        }
    }
    Ok(roots)
}

fn cargo_targets(manifest: &Path) -> Result<Vec<(PathBuf, Reach)>, CheckError> {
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
        for target in package.targets {
            let reach = if target.kind.iter().any(|kind| kind == "test") {
                Reach::TestOnly
            } else {
                Reach::Production
            };
            targets.push((target.src_path, reach));
        }
    }
    Ok(targets)
}

fn build_graph(roots: &[(PathBuf, Reach)]) -> Result<Graph, CheckError> {
    let root_paths: BTreeSet<PathBuf> = roots.iter().map(|(path, _)| path.clone()).collect();
    let mut reachability: BTreeMap<PathBuf, Reach> = BTreeMap::new();
    let mut propagated: BTreeMap<PathBuf, Reach> = BTreeMap::new();
    let mut file_test_only: BTreeMap<PathBuf, bool> = BTreeMap::new();
    let mut cache: BTreeMap<PathBuf, FileModules> = BTreeMap::new();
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

        if !cache.contains_key(&path) {
            let modules = load_file_modules(&path, root_paths.contains(&path))?;
            file_test_only.insert(path.clone(), modules.file_test_only);
            cache.insert(path.clone(), modules);
        }

        let modules = &cache[&path];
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

fn load_file_modules(path: &Path, is_root: bool) -> Result<FileModules, CheckError> {
    let source = read_source(path)?;
    let tree = rust_lang::parse(&source).map_err(|message| CheckError::Parse {
        path: path.to_path_buf(),
        message,
    })?;
    let root = tree.root_node();
    let file_test_only = rust_lang::node_has_test_only_attribute(root, &source);
    let base_dir = module_base_dir(path, is_root);
    let mut edges = Vec::new();
    let mut stack = Vec::new();
    collect_edges(
        root, &source, path, &base_dir, &mut stack, false, &mut edges,
    )?;
    Ok(FileModules {
        file_test_only,
        edges,
    })
}

fn read_source(path: &Path) -> Result<String, CheckError> {
    fs::read_to_string(path).map_err(|source| {
        if source.kind() == io::ErrorKind::InvalidData {
            CheckError::InvalidUtf8 {
                path: path.to_path_buf(),
            }
        } else {
            CheckError::Io {
                path: path.to_path_buf(),
                source,
            }
        }
    })
}

fn collect_edges(
    node: Node<'_>,
    source: &str,
    current_file: &Path,
    base_dir: &Path,
    inline_stack: &mut Vec<String>,
    inherited_test: bool,
    edges: &mut Vec<ModuleEdge>,
) -> Result<(), CheckError> {
    let syntax_test = inherited_test || rust_lang::node_has_test_only_attribute(node, source);
    match node.kind() {
        "mod_item" => {
            let Some(name_node) = node.child_by_field_name("name") else {
                return Ok(());
            };
            let Ok(name) = name_node.utf8_text(source.as_bytes()) else {
                return Ok(());
            };
            if let Some(body) = node.child_by_field_name("body") {
                inline_stack.push(name.to_owned());
                collect_edges(
                    body,
                    source,
                    current_file,
                    base_dir,
                    inline_stack,
                    syntax_test,
                    edges,
                )?;
                inline_stack.pop();
            } else {
                let path_override = mod_path_override(node, source);
                for target in resolve_module_file(
                    current_file,
                    base_dir,
                    inline_stack,
                    name,
                    path_override.as_deref(),
                )? {
                    edges.push(ModuleEdge {
                        target,
                        test_only: syntax_test,
                    });
                }
            }
        }
        "macro_invocation" => {
            if let Some(target) = include_target(node, source, current_file)? {
                edges.push(ModuleEdge {
                    target,
                    test_only: syntax_test,
                });
            }
        }
        _ => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_edges(
                    child,
                    source,
                    current_file,
                    base_dir,
                    inline_stack,
                    syntax_test,
                    edges,
                )?;
            }
        }
    }
    Ok(())
}

fn module_base_dir(path: &Path, is_root: bool) -> PathBuf {
    let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
    if is_root || path.file_name() == Some(OsStr::new("mod.rs")) {
        parent
    } else {
        parent.join(path.file_stem().unwrap_or_default())
    }
}

fn mod_path_override(node: Node<'_>, source: &str) -> Option<String> {
    let mut result = None;
    let mut previous = node.prev_named_sibling();
    while let Some(sibling) = previous {
        match sibling.kind() {
            "attribute_item" => {
                if let Some(value) = path_attribute_value(sibling, source) {
                    result = Some(value);
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        previous = sibling.prev_named_sibling();
    }
    result
}

fn path_attribute_value(attribute_item: Node<'_>, source: &str) -> Option<String> {
    if rust_lang::attribute_item_path(attribute_item, source).as_deref() != Some("path") {
        return None;
    }
    let attribute = attribute_item.named_child(0)?;
    let value = attribute.child_by_field_name("value")?;
    let text = value.utf8_text(source.as_bytes()).ok()?;
    unquote_string(text)
}

fn resolve_module_file(
    current_file: &Path,
    base_dir: &Path,
    inline_stack: &[String],
    name: &str,
    path_override: Option<&str>,
) -> Result<Vec<PathBuf>, CheckError> {
    let mut targets = Vec::new();
    if let Some(relative) = path_override {
        let directory = if inline_stack.is_empty() {
            current_file
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| base_dir.to_path_buf())
        } else {
            let mut directory = base_dir.to_path_buf();
            for part in inline_stack {
                directory.push(part);
            }
            directory
        };
        if let Some(target) = canonical_file(&directory.join(relative))? {
            targets.push(target);
        }
        return Ok(targets);
    }

    let mut directory = base_dir.to_path_buf();
    for part in inline_stack {
        directory.push(part);
    }
    if let Some(target) = canonical_file(&directory.join(format!("{name}.rs")))? {
        targets.push(target);
    }
    if let Some(target) = canonical_file(&directory.join(name).join("mod.rs"))? {
        targets.push(target);
    }
    Ok(targets)
}

fn canonical_file(path: &Path) -> Result<Option<PathBuf>, CheckError> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            fs::canonicalize(path)
                .map(Some)
                .map_err(|source| CheckError::Io {
                    path: path.to_path_buf(),
                    source,
                })
        }
        Ok(_) => Ok(None),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(CheckError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn include_target(
    node: Node<'_>,
    source: &str,
    current_file: &Path,
) -> Result<Option<PathBuf>, CheckError> {
    let Some(macro_node) = node.child_by_field_name("macro") else {
        return Ok(None);
    };
    let Ok(macro_text) = macro_node.utf8_text(source.as_bytes()) else {
        return Ok(None);
    };
    let compact: String = macro_text
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    if compact != "include" && !compact.ends_with("::include") {
        return Ok(None);
    }
    let mut cursor = node.walk();
    let Some(token_tree) = node
        .named_children(&mut cursor)
        .find(|child| child.kind() == "token_tree")
    else {
        return Ok(None);
    };
    let Some(literal) = first_string_literal(token_tree) else {
        return Ok(None);
    };
    let Ok(text) = literal.utf8_text(source.as_bytes()) else {
        return Ok(None);
    };
    let Some(relative) = unquote_string(text) else {
        return Ok(None);
    };
    let Some(directory) = current_file.parent() else {
        return Ok(None);
    };
    canonical_file(&directory.join(relative))
}

fn first_string_literal(node: Node<'_>) -> Option<Node<'_>> {
    if node.kind() == "string_literal" {
        return Some(node);
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if let Some(found) = first_string_literal(child) {
            return Some(found);
        }
    }
    None
}

fn unquote_string(text: &str) -> Option<String> {
    let inner = text.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut value = String::new();
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            value.push(character);
            continue;
        }
        match characters.next()? {
            '\\' => value.push('\\'),
            '"' => value.push('"'),
            'n' => value.push('\n'),
            'r' => value.push('\r'),
            't' => value.push('\t'),
            other => value.push(other),
        }
    }
    Some(value)
}
