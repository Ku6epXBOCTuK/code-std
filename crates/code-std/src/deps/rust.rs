use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use crate::check::CheckError;
use crate::lang::Language;
use crate::rust_modules::{ModuleTargetKind, collect_module_targets};
use crate::source::{CachedSource, ProjectFile, rust_source};

use super::{Edge, EdgeKind};

struct ModuleIndex {
    entries: BTreeMap<(std::path::PathBuf, Vec<String>), std::path::PathBuf>,
    file_crates: BTreeMap<std::path::PathBuf, (std::path::PathBuf, Vec<String>)>,
    roots: BTreeSet<std::path::PathBuf>,
}

pub(crate) fn edges(
    files: &[ProjectFile],
    cache: &mut BTreeMap<std::path::PathBuf, CachedSource>,
    cargo_roots: &BTreeSet<std::path::PathBuf>,
    configured_roots: &BTreeSet<std::path::PathBuf>,
) -> Result<Vec<Edge>, CheckError> {
    let rust_files: Vec<&ProjectFile> = files
        .iter()
        .filter(|file| file.language == Language::Rust)
        .collect();
    if rust_files.is_empty() {
        return Ok(Vec::new());
    }

    let mut index = ModuleIndex {
        entries: BTreeMap::new(),
        file_crates: BTreeMap::new(),
        roots: BTreeSet::new(),
    };
    let scope: BTreeSet<std::path::PathBuf> = rust_files
        .iter()
        .map(|file| file.canonical.clone())
        .collect();
    let mut edges = Vec::new();

    let mut explicit_roots = cargo_roots.clone();
    explicit_roots.extend(configured_roots.iter().cloned());
    {
        let mut indexer = Indexer {
            cache,
            index: &mut index,
            edges: &mut edges,
            scope: &scope,
        };
        for root in &explicit_roots {
            indexer.index_crate(root)?;
        }

        for file in &rust_files {
            if indexer.index.file_crates.contains_key(&file.canonical) {
                continue;
            }
            let is_named_root = matches!(
                file.canonical.file_name().and_then(|name| name.to_str()),
                Some("lib.rs" | "main.rs")
            );
            if is_named_root {
                indexer.index_crate(&file.canonical)?;
            }
        }
        for file in &rust_files {
            if indexer.index.file_crates.contains_key(&file.canonical) {
                continue;
            }
            indexer.index_crate(&file.canonical)?;
        }
    }

    for file in rust_files {
        let Some((crate_root, module_path)) = index.file_crates.get(&file.canonical) else {
            continue;
        };
        let references = {
            let cached = rust_source(cache, &file.canonical)?;
            let root = cached.tree.root_node();
            let mut references = Vec::new();
            collect_references(root, &cached.source, module_path, &mut references);
            references
        };
        for reference in references {
            let Some((_, target)) =
                resolve_segments(&reference.segments, module_path, &index, crate_root)
            else {
                continue;
            };
            if target == file.canonical {
                continue;
            }
            edges.push(Edge {
                from: file.canonical.clone(),
                to: target,
                kind: EdgeKind::Use,
                start_byte: reference.start_byte,
                end_byte: reference.end_byte,
            });
        }
    }

    Ok(edges)
}

struct Indexer<'a> {
    cache: &'a mut BTreeMap<std::path::PathBuf, CachedSource>,
    index: &'a mut ModuleIndex,
    edges: &'a mut Vec<Edge>,
    scope: &'a BTreeSet<std::path::PathBuf>,
}

impl Indexer<'_> {
    fn index_crate(&mut self, root: &std::path::Path) -> Result<(), CheckError> {
        let mut visited = BTreeSet::new();
        self.visit(root, root, true, Vec::new(), &mut visited)
    }

    fn visit(
        &mut self,
        root: &std::path::Path,
        file: &std::path::Path,
        is_root: bool,
        module_path: Vec<String>,
        visited: &mut BTreeSet<(std::path::PathBuf, std::path::PathBuf, Vec<String>)>,
    ) -> Result<(), CheckError> {
        if !self.scope.contains(file) {
            return Ok(());
        }
        let visit_key = (root.to_path_buf(), file.to_path_buf(), module_path.clone());
        if !visited.insert(visit_key) {
            return Ok(());
        }
        self.index
            .entries
            .entry((root.to_path_buf(), module_path.clone()))
            .or_insert_with(|| file.to_path_buf());
        self.index
            .file_crates
            .entry(file.to_path_buf())
            .or_insert_with(|| (root.to_path_buf(), module_path.clone()));
        self.index.roots.insert(root.to_path_buf());

        let targets = {
            let cached = rust_source(self.cache, file)?;
            collect_module_targets(
                cached.tree.root_node(),
                &cached.source,
                file,
                is_root,
                &module_path,
                false,
            )?
        };

        for target in targets {
            let kind = match target.kind {
                ModuleTargetKind::Mod => EdgeKind::Mod,
                ModuleTargetKind::Include => EdgeKind::Include,
            };
            if target.file != file {
                self.edges.push(Edge {
                    from: file.to_path_buf(),
                    to: target.file.clone(),
                    kind,
                    start_byte: target.start_byte,
                    end_byte: target.end_byte,
                });
            }
            self.visit(root, &target.file, false, target.module_path, visited)?;
        }
        Ok(())
    }
}

struct Reference {
    segments: Vec<String>,
    start_byte: usize,
    end_byte: usize,
}

fn collect_references(
    node: Node<'_>,
    source: &str,
    module_path: &[String],
    out: &mut Vec<Reference>,
) {
    match node.kind() {
        "mod_item" => {
            if let Some(body) = node.child_by_field_name("body") {
                let Some(name_node) = node.child_by_field_name("name") else {
                    return;
                };
                let Ok(name) = name_node.utf8_text(source.as_bytes()) else {
                    return;
                };
                let mut nested = module_path.to_vec();
                nested.push(name.to_owned());
                let mut cursor = body.walk();
                for child in body.named_children(&mut cursor) {
                    collect_references(child, source, &nested, out);
                }
            }
        }
        "use_declaration" => {
            let Some(argument) = node.child_by_field_name("argument") else {
                return;
            };
            let mut prefix = Vec::new();
            collect_use_tree(argument, source, &mut prefix, out);
        }
        "scoped_identifier" | "scoped_type_identifier" => {
            let parent_is_path = node.parent().is_some_and(|parent| {
                matches!(
                    parent.kind(),
                    "scoped_identifier" | "scoped_type_identifier"
                )
            });
            if !parent_is_path {
                collect_direct_path(node, source, out);
            }
        }
        _ => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_references(child, source, module_path, out);
            }
        }
    }
}

fn collect_direct_path(node: Node<'_>, source: &str, out: &mut Vec<Reference>) {
    let Ok(text) = node.utf8_text(source.as_bytes()) else {
        return;
    };
    let compact: String = text
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let first = compact.split("::").next().unwrap_or_default();
    if !matches!(first, "crate" | "self" | "super") {
        return;
    }
    let segments = compact
        .split("::")
        .map(|segment| {
            segment
                .trim_matches(|ch| matches!(ch, '<' | '>' | '(' | ')'))
                .to_owned()
        })
        .collect();
    out.push(Reference {
        segments,
        start_byte: node.start_byte(),
        end_byte: node.end_byte(),
    });
}

fn collect_use_tree(
    node: Node<'_>,
    source: &str,
    prefix: &mut Vec<String>,
    out: &mut Vec<Reference>,
) {
    match node.kind() {
        "use_list" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_use_tree(child, source, prefix, out);
            }
        }
        "scoped_use_list" => {
            let mut local = prefix.clone();
            if let Some(path) = node.child_by_field_name("path") {
                append_path_segments(path, source, &mut local);
            }
            if let Some(list) = node.child_by_field_name("list") {
                collect_use_tree(list, source, &mut local, out);
            }
        }
        "use_as_clause" => {
            let mut local = prefix.clone();
            if let Some(path) = node.child_by_field_name("path") {
                append_path_segments(path, source, &mut local);
            }
            out.push(Reference {
                segments: local,
                start_byte: node.start_byte(),
                end_byte: node.end_byte(),
            });
        }
        "use_wildcard" => {
            let mut local = prefix.clone();
            if let Some(child) = node.named_child(0) {
                append_path_segments(child, source, &mut local);
            }
            out.push(Reference {
                segments: local,
                start_byte: node.start_byte(),
                end_byte: node.end_byte(),
            });
        }
        "crate" | "self" | "super" | "identifier" | "scoped_identifier" => {
            let mut local = prefix.clone();
            append_path_segments(node, source, &mut local);
            out.push(Reference {
                segments: local,
                start_byte: node.start_byte(),
                end_byte: node.end_byte(),
            });
        }
        _ => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_use_tree(child, source, prefix, out);
            }
        }
    }
}

fn append_path_segments(node: Node<'_>, source: &str, segments: &mut Vec<String>) {
    let Ok(text) = node.utf8_text(source.as_bytes()) else {
        return;
    };
    let compact: String = text
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    for segment in compact.split("::") {
        if !segment.is_empty() {
            segments.push(segment.to_owned());
        }
    }
}

fn resolve_segments(
    segments: &[String],
    current_module: &[String],
    index: &ModuleIndex,
    crate_root: &std::path::Path,
) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let first = segments.first()?.as_str();
    let mut base = Vec::new();
    let rest = match first {
        "crate" => &segments[1..],
        "self" => {
            base = current_module.to_vec();
            &segments[1..]
        }
        "super" => {
            base = current_module.to_vec();
            let mut rest = segments;
            while rest.first().is_some_and(|segment| segment == "super") {
                base.pop()?;
                rest = &rest[1..];
            }
            rest
        }
        _ => return None,
    };
    let mut full = base.clone();
    full.extend(rest.iter().cloned());
    for length in (base.len()..=full.len()).rev() {
        let candidate = full[..length].to_vec();
        if let Some(file) = index
            .entries
            .get(&(crate_root.to_path_buf(), candidate.clone()))
        {
            return Some((crate_root.to_path_buf(), file.clone()));
        }
        if length == 0 {
            break;
        }
    }
    None
}
