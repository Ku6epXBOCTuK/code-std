use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tree_sitter::Node;

use crate::check::CheckError;
use crate::lang::Language;
use crate::rust_modules::canonical_file;
use crate::source::{CachedSource, ProjectFile};
use crate::text::unquote_string;

use super::{Edge, EdgeKind};

#[derive(Clone)]
struct AliasPattern {
    prefix: String,
    suffix: String,
    wildcard: bool,
    targets: Vec<String>,
    target_dir: PathBuf,
}

#[derive(Clone)]
struct TsConfig {
    base_url: Option<PathBuf>,
    aliases: Vec<AliasPattern>,
}

#[derive(Default)]
struct TsConfigLoader {
    cache: BTreeMap<PathBuf, TsConfig>,
    stack: BTreeSet<PathBuf>,
}

pub(crate) fn edges(
    files: &[ProjectFile],
    cache: &BTreeMap<PathBuf, CachedSource>,
) -> Result<Vec<Edge>, CheckError> {
    let ts_files: Vec<&ProjectFile> = files
        .iter()
        .filter(|file| file.language == Language::TypeScript)
        .collect();
    if ts_files.is_empty() {
        return Ok(Vec::new());
    }
    let analyzed: BTreeMap<PathBuf, &ProjectFile> = ts_files
        .iter()
        .map(|file| (file.canonical.clone(), *file))
        .collect();
    let mut loader = TsConfigLoader::default();
    let mut edges = Vec::new();

    for file in ts_files {
        let config = nearest_tsconfig(&file.canonical, &mut loader)?;
        let Some(cached) = cache.get(&file.canonical) else {
            continue;
        };
        let references = collect_imports(cached.tree.root_node(), &cached.source);
        for reference in references {
            let resolved = resolve_specifier(
                &reference.specifier,
                &file.canonical,
                config.as_ref(),
                &analyzed,
            )?;
            let Some(target) = resolved else {
                continue;
            };
            if target == file.canonical {
                continue;
            }
            edges.push(Edge {
                from: file.canonical.clone(),
                to: target,
                kind: reference.kind,
                start_byte: reference.start_byte,
                end_byte: reference.end_byte,
            });
        }
    }
    Ok(edges)
}

struct ImportReference {
    specifier: String,
    kind: EdgeKind,
    start_byte: usize,
    end_byte: usize,
}

fn collect_imports(node: Node<'_>, source: &str) -> Vec<ImportReference> {
    let mut references = Vec::new();
    collect_imports_into(node, source, &mut references);
    references
}

fn collect_imports_into(node: Node<'_>, source: &str, out: &mut Vec<ImportReference>) {
    match node.kind() {
        "import_statement" => {
            if let Some(source_node) = node.child_by_field_name("source")
                && let Some(specifier) = literal_text(source_node, source)
            {
                out.push(ImportReference {
                    specifier,
                    kind: EdgeKind::Import,
                    start_byte: source_node.start_byte(),
                    end_byte: source_node.end_byte(),
                });
            }
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_imports_into(child, source, out);
            }
            return;
        }
        "export_statement" => {
            if let Some(source_node) = node.child_by_field_name("source")
                && let Some(specifier) = literal_text(source_node, source)
            {
                out.push(ImportReference {
                    specifier,
                    kind: EdgeKind::ExportFrom,
                    start_byte: source_node.start_byte(),
                    end_byte: source_node.end_byte(),
                });
            }
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_imports_into(child, source, out);
            }
            return;
        }
        "import_require_clause" => {
            if let Some(source_node) = node.child_by_field_name("source")
                && let Some(specifier) = literal_text(source_node, source)
            {
                out.push(ImportReference {
                    specifier,
                    kind: EdgeKind::Require,
                    start_byte: source_node.start_byte(),
                    end_byte: source_node.end_byte(),
                });
            }
        }
        "call_expression" => {
            if let Some(function) = node.child_by_field_name("function")
                && let Some(arguments) = node.child_by_field_name("arguments")
            {
                let function_text = function
                    .utf8_text(source.as_bytes())
                    .map(|text| {
                        text.chars()
                            .filter(|character| !character.is_whitespace())
                            .collect::<String>()
                    })
                    .unwrap_or_default();
                let kind = match function_text.as_str() {
                    "import" => Some(EdgeKind::DynamicImport),
                    "require" => Some(EdgeKind::Require),
                    _ => None,
                };
                if let Some(kind) = kind
                    && let Some((specifier, start_byte, end_byte)) =
                        first_literal_argument(arguments, source)
                {
                    out.push(ImportReference {
                        specifier,
                        kind,
                        start_byte,
                        end_byte,
                    });
                }
            }
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_imports_into(child, source, out);
    }
}

fn first_literal_argument(arguments: Node<'_>, source: &str) -> Option<(String, usize, usize)> {
    let mut cursor = arguments.walk();
    let child = arguments.named_children(&mut cursor).next()?;
    let text = literal_text(child, source)?;
    Some((text, child.start_byte(), child.end_byte()))
}

fn literal_text(node: Node<'_>, source: &str) -> Option<String> {
    let text = node.utf8_text(source.as_bytes()).ok()?;
    match node.kind() {
        "string" | "string_literal" => unquote_string(text),
        "template_string" => {
            let mut cursor = node.walk();
            if node
                .named_children(&mut cursor)
                .any(|child| child.kind() == "template_substitution")
            {
                return None;
            }
            let inner = text.strip_prefix('`')?.strip_suffix('`')?;
            Some(inner.to_owned())
        }
        _ => None,
    }
}

fn nearest_tsconfig(
    file: &Path,
    loader: &mut TsConfigLoader,
) -> Result<Option<TsConfig>, CheckError> {
    let mut directory = file.parent();
    while let Some(current) = directory {
        let candidate = current.join("tsconfig.json");
        if candidate.is_file() {
            let config = load_tsconfig(&candidate, loader)?;
            return Ok(Some(config));
        }
        directory = current.parent();
    }
    Ok(None)
}

fn load_tsconfig(path: &Path, loader: &mut TsConfigLoader) -> Result<TsConfig, CheckError> {
    let canonical = fs::canonicalize(path).map_err(|source| CheckError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if let Some(cached) = loader.cache.get(&canonical) {
        return Ok(cached.clone());
    }
    if !loader.stack.insert(canonical.clone()) {
        return Err(CheckError::Config {
            path: canonical,
            message: "cyclic tsconfig extends".to_owned(),
        });
    }
    let result = parse_tsconfig(&canonical, loader);
    loader.stack.remove(&canonical);
    let config = result?;
    loader.cache.insert(canonical, config.clone());
    Ok(config)
}

fn parse_tsconfig(path: &Path, loader: &mut TsConfigLoader) -> Result<TsConfig, CheckError> {
    let text = fs::read_to_string(path).map_err(|source| match source.kind() {
        std::io::ErrorKind::InvalidData => CheckError::InvalidUtf8 {
            path: path.to_path_buf(),
        },
        _ => CheckError::Io {
            path: path.to_path_buf(),
            source,
        },
    })?;
    let value: Value =
        jsonc_parser::parse_to_serde_value(&text, &Default::default()).map_err(|error| {
            CheckError::Config {
                path: path.to_path_buf(),
                message: format!("cannot parse tsconfig: {error}"),
            }
        })?;
    let Some(object) = value.as_object() else {
        return Err(CheckError::Config {
            path: path.to_path_buf(),
            message: "tsconfig root must be an object".to_owned(),
        });
    };
    let directory = path.parent().unwrap_or_else(|| Path::new("."));

    let mut config = TsConfig {
        base_url: None,
        aliases: Vec::new(),
    };

    if let Some(extends) = object.get("extends") {
        let specs = match extends {
            Value::String(value) => vec![value.clone()],
            Value::Array(values) => {
                let mut specs = Vec::new();
                for value in values {
                    let Some(spec) = value.as_str() else {
                        return Err(CheckError::Config {
                            path: path.to_path_buf(),
                            message: "tsconfig extends must contain strings".to_owned(),
                        });
                    };
                    specs.push(spec.to_owned());
                }
                specs
            }
            _ => {
                return Err(CheckError::Config {
                    path: path.to_path_buf(),
                    message: "tsconfig extends must be a string or array".to_owned(),
                });
            }
        };
        for spec in specs {
            let parent_path =
                resolve_extends(&spec, directory).map_err(|message| CheckError::Config {
                    path: path.to_path_buf(),
                    message,
                })?;
            let parent = load_tsconfig(&parent_path, loader)?;
            if let Some(base_url) = parent.base_url {
                config.base_url = Some(base_url);
            }
            if !parent.aliases.is_empty() {
                config.aliases = parent.aliases;
            }
        }
    }

    let Some(compiler_options) = object.get("compilerOptions") else {
        return Ok(config);
    };
    let Some(options) = compiler_options.as_object() else {
        return Err(CheckError::Config {
            path: path.to_path_buf(),
            message: "tsconfig compilerOptions must be an object".to_owned(),
        });
    };

    if let Some(base_url) = options.get("baseUrl") {
        let Some(base_url) = base_url.as_str() else {
            return Err(CheckError::Config {
                path: path.to_path_buf(),
                message: "tsconfig baseUrl must be a string".to_owned(),
            });
        };
        config.base_url = Some(normalize_join(directory, base_url));
    }

    if let Some(paths) = options.get("paths") {
        let Some(paths) = paths.as_object() else {
            return Err(CheckError::Config {
                path: path.to_path_buf(),
                message: "tsconfig paths must be an object".to_owned(),
            });
        };
        let target_dir = config
            .base_url
            .clone()
            .unwrap_or_else(|| directory.to_path_buf());
        let mut aliases = Vec::new();
        for (pattern, targets) in paths {
            let Some(targets) = targets.as_array() else {
                return Err(CheckError::Config {
                    path: path.to_path_buf(),
                    message: format!("tsconfig paths entry `{pattern}` must be an array"),
                });
            };
            let mut resolved_targets = Vec::new();
            for target in targets {
                let Some(target) = target.as_str() else {
                    return Err(CheckError::Config {
                        path: path.to_path_buf(),
                        message: format!("tsconfig paths entry `{pattern}` must contain strings"),
                    });
                };
                resolved_targets.push(target.to_owned());
            }
            let (prefix, suffix, wildcard) = match pattern.find('*') {
                Some(index) => (
                    pattern[..index].to_owned(),
                    pattern[index + 1..].to_owned(),
                    true,
                ),
                None => (pattern.clone(), String::new(), false),
            };
            aliases.push(AliasPattern {
                prefix,
                suffix,
                wildcard,
                targets: resolved_targets,
                target_dir: target_dir.clone(),
            });
        }
        aliases.sort_by(|left, right| {
            (
                left.wildcard,
                std::cmp::Reverse(left.prefix.len()),
                &left.prefix,
                &left.suffix,
            )
                .cmp(&(
                    right.wildcard,
                    std::cmp::Reverse(right.prefix.len()),
                    &right.prefix,
                    &right.suffix,
                ))
        });
        config.aliases = aliases;
    }

    Ok(config)
}

fn normalize_join(directory: &Path, relative: &str) -> PathBuf {
    directory.join(relative.replace('\\', "/"))
}

fn resolve_extends(spec: &str, directory: &Path) -> Result<PathBuf, String> {
    if spec.starts_with('.') || spec.starts_with('/') {
        let base = directory.join(spec);
        return extends_candidates(&base)
            .ok_or_else(|| format!("cannot resolve tsconfig extends `{spec}`"));
    }
    let mut current = Some(directory);
    while let Some(dir) = current {
        let base = dir.join("node_modules").join(spec);
        if let Some(found) = extends_candidates(&base) {
            return Ok(found);
        }
        if let Some(found) = package_tsconfig(&base) {
            return Ok(found);
        }
        current = dir.parent();
    }
    Err(format!("cannot resolve tsconfig extends `{spec}`"))
}

fn extends_candidates(base: &Path) -> Option<PathBuf> {
    let mut candidates = vec![base.to_path_buf()];
    if base.extension().is_none() {
        let mut with_ext = base.as_os_str().to_os_string();
        with_ext.push(".json");
        candidates.push(PathBuf::from(with_ext));
    }
    candidates.push(base.join("tsconfig.json"));
    candidates.into_iter().find(|candidate| candidate.is_file())
}

fn package_tsconfig(package: &Path) -> Option<PathBuf> {
    let package_json = package.join("package.json");
    let text = fs::read_to_string(package_json).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let tsconfig = value.get("tsconfig")?.as_str()?;
    let candidate = package.join(tsconfig);
    candidate.is_file().then_some(candidate)
}

fn resolve_specifier(
    specifier: &str,
    current_file: &Path,
    config: Option<&TsConfig>,
    analyzed: &BTreeMap<PathBuf, &ProjectFile>,
) -> Result<Option<PathBuf>, CheckError> {
    if specifier.starts_with("./") || specifier.starts_with("../") {
        let Some(directory) = current_file.parent() else {
            return Ok(None);
        };
        return resolve_in_analyzed(&directory.join(specifier), analyzed);
    }
    if specifier.starts_with('/') || specifier.starts_with('.') {
        return Ok(None);
    }
    let Some(config) = config else {
        return Ok(None);
    };
    for alias in &config.aliases {
        let Some(rest) = match_alias(alias, specifier) else {
            continue;
        };
        for target in &alias.targets {
            let substituted = target.replace('*', &rest);
            let candidate = alias.target_dir.join(substituted);
            if let Some(found) = resolve_in_analyzed(&candidate, analyzed)? {
                return Ok(Some(found));
            }
        }
        return Ok(None);
    }
    if let Some(base_url) = &config.base_url {
        return resolve_in_analyzed(&base_url.join(specifier), analyzed);
    }
    Ok(None)
}

fn match_alias(alias: &AliasPattern, specifier: &str) -> Option<String> {
    if !alias.wildcard {
        return (alias.prefix == specifier).then(String::new);
    }
    if specifier.starts_with(&alias.prefix)
        && specifier.ends_with(&alias.suffix)
        && specifier.len() >= alias.prefix.len() + alias.suffix.len()
    {
        let start = alias.prefix.len();
        let end = specifier.len() - alias.suffix.len();
        return Some(specifier[start..end].to_owned());
    }
    None
}

fn resolve_in_analyzed(
    base: &Path,
    analyzed: &BTreeMap<PathBuf, &ProjectFile>,
) -> Result<Option<PathBuf>, CheckError> {
    for candidate in candidate_paths(base) {
        let Some(canonical) = canonical_file(&candidate)? else {
            continue;
        };
        if analyzed.contains_key(&canonical) {
            return Ok(Some(canonical));
        }
    }
    Ok(None)
}

fn candidate_paths(base: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    candidates.push(base.to_path_buf());
    for extension in ["ts", "tsx"] {
        let mut name = base.as_os_str().to_os_string();
        name.push(".");
        name.push(extension);
        candidates.push(PathBuf::from(name));
    }
    candidates.push(base.join("index.ts"));
    candidates.push(base.join("index.tsx"));
    candidates
}
