mod rust;
mod typescript;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use crate::check::CheckError;
use crate::config::Config;
use crate::diagnostic::{Diagnostic, Severity};
use crate::rule::{RuleMeta, TestPolicy};
use crate::source::{CachedSource, ProjectFile};

const CYCLE_RULE: RuleMeta = RuleMeta {
    id: "graph.cycle",
    pattern: "module-cycle",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::AllCode,
};

const AREA_RULE: RuleMeta = RuleMeta {
    id: "graph.area-boundary",
    pattern: "area-boundary",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::AllCode,
};

const ORPHAN_RULE: RuleMeta = RuleMeta {
    id: "graph.orphan",
    pattern: "orphan-file",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::AllCode,
};

pub(crate) const RULES: [RuleMeta; 3] = [AREA_RULE, CYCLE_RULE, ORPHAN_RULE];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EdgeKind {
    Mod,
    Include,
    Use,
    Import,
    ExportFrom,
    DynamicImport,
    Require,
}

#[derive(Debug, Clone)]
pub(crate) struct Edge {
    pub(crate) from: PathBuf,
    pub(crate) to: PathBuf,
    pub(crate) kind: EdgeKind,
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
}

pub(crate) fn analyze(
    files: &[ProjectFile],
    cache: &mut BTreeMap<PathBuf, CachedSource>,
    config: Option<&Config>,
    rust_reachable: Option<&BTreeSet<PathBuf>>,
    cargo_roots: &BTreeSet<PathBuf>,
    rust_package_dirs: &BTreeSet<PathBuf>,
) -> Result<Vec<Diagnostic>, CheckError> {
    let analyzed: BTreeMap<PathBuf, &ProjectFile> = files
        .iter()
        .map(|file| (file.canonical.clone(), file))
        .collect();
    let configured_roots: BTreeSet<PathBuf> = config
        .and_then(|config| config.entries.as_ref())
        .map(|entries| {
            entries
                .iter()
                .filter(|entry| analyzed.contains_key(*entry))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let configured_rust_roots: BTreeSet<PathBuf> = configured_roots
        .iter()
        .filter(|entry| {
            analyzed
                .get(*entry)
                .is_some_and(|file| file.language == crate::lang::Language::Rust)
        })
        .cloned()
        .collect();

    let mut edges = rust::edges(files, cache, cargo_roots, &configured_rust_roots)?;
    edges.extend(typescript::edges(files, cache)?);
    edges.retain(|edge| analyzed.contains_key(&edge.from) && analyzed.contains_key(&edge.to));
    edges.sort_by(|left, right| {
        (
            analyzed[&left.from].display.as_str(),
            left.start_byte,
            left.end_byte,
            analyzed[&left.to].display.as_str(),
            left.kind,
        )
            .cmp(&(
                analyzed[&right.from].display.as_str(),
                right.start_byte,
                right.end_byte,
                analyzed[&right.to].display.as_str(),
                right.kind,
            ))
    });
    edges.dedup_by(|left, right| {
        left.from == right.from
            && left.to == right.to
            && left.kind == right.kind
            && left.start_byte == right.start_byte
            && left.end_byte == right.end_byte
    });

    let mut diagnostics = Vec::new();
    diagnostics.extend(cycles(&edges, &analyzed, cache));
    if let Some(config) = config {
        diagnostics.extend(areas(&edges, &analyzed, cache, config));
    }
    diagnostics.extend(orphans(
        files,
        &edges,
        &analyzed,
        cache,
        config,
        rust_reachable,
        rust_package_dirs,
    ));
    Ok(diagnostics)
}

fn cycles(
    edges: &[Edge],
    analyzed: &BTreeMap<PathBuf, &ProjectFile>,
    cache: &BTreeMap<PathBuf, CachedSource>,
) -> Vec<Diagnostic> {
    let mut nodes: Vec<&ProjectFile> = analyzed.values().copied().collect();
    nodes.sort_by(|left, right| {
        (left.display.as_str(), &left.canonical).cmp(&(right.display.as_str(), &right.canonical))
    });
    let index: BTreeMap<&Path, usize> = nodes
        .iter()
        .enumerate()
        .map(|(position, file)| (file.canonical.as_path(), position))
        .collect();
    let mut adjacency = vec![Vec::new(); nodes.len()];
    let mut reverse = vec![Vec::new(); nodes.len()];
    for edge in edges {
        let from = index[edge.from.as_path()];
        let to = index[edge.to.as_path()];
        adjacency[from].push(to);
        reverse[to].push(from);
    }
    for targets in &mut adjacency {
        targets.sort_unstable();
        targets.dedup();
    }
    for targets in &mut reverse {
        targets.sort_unstable();
        targets.dedup();
    }

    let mut visited = vec![false; nodes.len()];
    let mut order = Vec::new();
    for start in 0..nodes.len() {
        if visited[start] {
            continue;
        }
        let mut stack = vec![(start, 0usize)];
        visited[start] = true;
        while let Some((node, next)) = stack.last_mut() {
            if *next < adjacency[*node].len() {
                let child = adjacency[*node][*next];
                *next += 1;
                if !visited[child] {
                    visited[child] = true;
                    stack.push((child, 0));
                }
            } else {
                order.push(*node);
                stack.pop();
            }
        }
    }

    let mut components = Vec::new();
    let mut assigned = vec![false; nodes.len()];
    for start in order.into_iter().rev() {
        if assigned[start] {
            continue;
        }
        let mut component = Vec::new();
        let mut stack = vec![start];
        assigned[start] = true;
        while let Some(node) = stack.pop() {
            component.push(node);
            for &parent in &reverse[node] {
                if !assigned[parent] {
                    assigned[parent] = true;
                    stack.push(parent);
                }
            }
        }
        components.push(component);
    }

    let mut diagnostics = Vec::new();
    for mut component in components {
        component.sort_by(|left, right| {
            (nodes[*left].display.as_str(), &nodes[*left].canonical)
                .cmp(&(nodes[*right].display.as_str(), &nodes[*right].canonical))
        });
        let comp_set: BTreeSet<usize> = component.iter().copied().collect();
        let has_self = component.iter().any(|node| {
            edges.iter().any(|edge| {
                index[edge.from.as_path()] == *node && index[edge.to.as_path()] == *node
            })
        });
        if component.len() == 1 && !has_self {
            continue;
        }
        let names: Vec<&str> = component
            .iter()
            .map(|node| nodes[*node].display.as_str())
            .collect();
        for node in &component {
            let mut internal: Vec<&Edge> = edges
                .iter()
                .filter(|edge| {
                    index[edge.from.as_path()] == *node
                        && comp_set.contains(&index[edge.to.as_path()])
                })
                .collect();
            internal.sort_by(|left, right| {
                (
                    left.start_byte,
                    left.end_byte,
                    analyzed[&left.to].display.as_str(),
                )
                    .cmp(&(
                        right.start_byte,
                        right.end_byte,
                        analyzed[&right.to].display.as_str(),
                    ))
            });
            let Some(edge) = internal.first() else {
                continue;
            };
            let file = &nodes[*node];
            let cached = &cache[&file.canonical];
            let source = &cached.source;
            let message = if component.len() == 1 {
                format!("dependency cycle: {}", file.display)
            } else {
                format!("dependency cycle between: {}", names.join(", "))
            };
            diagnostics.push(Diagnostic::new(
                CYCLE_RULE,
                &file.display,
                source,
                &cached.line_index,
                edge.start_byte,
                edge.end_byte,
                &message,
            ));
        }
    }
    diagnostics
}

fn areas(
    edges: &[Edge],
    analyzed: &BTreeMap<PathBuf, &ProjectFile>,
    cache: &BTreeMap<PathBuf, CachedSource>,
    config: &Config,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for edge in edges {
        let Some(from_components) = config.relative_components(&edge.from) else {
            continue;
        };
        let Some(to_components) = config.relative_components(&edge.to) else {
            continue;
        };
        for rule in &config.areas {
            if !rule.from.matches(&from_components) {
                continue;
            }
            let Some(forbidden) = rule
                .forbid
                .iter()
                .find(|prefix| prefix.matches(&to_components))
            else {
                continue;
            };
            let file = &analyzed[&edge.from];
            let cached = &cache[&file.canonical];
            let source = &cached.source;
            let message = format!(
                "dependency from area `{}` reaches forbidden prefix `{}`",
                rule.name, forbidden.text
            );
            diagnostics.push(Diagnostic::new(
                AREA_RULE,
                &file.display,
                source,
                &cached.line_index,
                edge.start_byte,
                edge.end_byte,
                &message,
            ));
        }
    }
    diagnostics
}

fn orphans(
    files: &[ProjectFile],
    edges: &[Edge],
    analyzed: &BTreeMap<PathBuf, &ProjectFile>,
    cache: &BTreeMap<PathBuf, CachedSource>,
    config: Option<&Config>,
    rust_reachable: Option<&BTreeSet<PathBuf>>,
    rust_package_dirs: &BTreeSet<PathBuf>,
) -> Vec<Diagnostic> {
    let entries = config
        .and_then(|config| config.entries.as_ref())
        .cloned()
        .unwrap_or_default();
    let mut diagnostics = Vec::new();
    for language in crate::lang::Language::ALL {
        let language_files: Vec<&ProjectFile> = files
            .iter()
            .filter(|file| file.language == language)
            .collect();
        if language_files.is_empty() {
            continue;
        }
        let language_set: BTreeSet<PathBuf> = language_files
            .iter()
            .map(|file| file.canonical.clone())
            .collect();
        let config_seeds: BTreeSet<PathBuf> = entries
            .iter()
            .filter(|entry| language_set.contains(*entry))
            .cloned()
            .collect();
        let config_known = !config_seeds.is_empty()
            && config.is_some_and(|config| {
                language_files
                    .iter()
                    .any(|file| config.relative_components(&file.canonical).is_some())
            });
        let cargo_known = language == crate::lang::Language::Rust
            && rust_reachable.is_some()
            && language_files.iter().any(|file| {
                rust_package_dirs
                    .iter()
                    .any(|dir| file.canonical.starts_with(dir))
            });
        if !config_known && !cargo_known {
            continue;
        }
        let eligible = |file: &ProjectFile| {
            (config_known
                && config
                    .is_some_and(|config| config.relative_components(&file.canonical).is_some()))
                || (cargo_known
                    && rust_package_dirs
                        .iter()
                        .any(|dir| file.canonical.starts_with(dir)))
        };
        let mut seeds = config_seeds;
        if let Some(reachable) = rust_reachable {
            seeds.extend(
                language_files
                    .iter()
                    .filter(|file| reachable.contains(&file.canonical) && eligible(file))
                    .map(|file| file.canonical.clone()),
            );
        }
        let mut adjacency: BTreeMap<&Path, Vec<&Path>> = BTreeMap::new();
        for edge in edges {
            if language_set.contains(&edge.from) && language_set.contains(&edge.to) {
                adjacency
                    .entry(edge.from.as_path())
                    .or_default()
                    .push(edge.to.as_path());
            }
        }
        let mut visited: BTreeSet<&Path> = BTreeSet::new();
        let mut queue: VecDeque<&Path> = VecDeque::new();
        for seed in &seeds {
            if let Some(file) = analyzed.get(seed)
                && eligible(file)
                && visited.insert(file.canonical.as_path())
            {
                queue.push_back(file.canonical.as_path());
            }
        }
        while let Some(current) = queue.pop_front() {
            if let Some(targets) = adjacency.get(current) {
                for target in targets {
                    if let Some(file) = analyzed.get(*target)
                        && eligible(file)
                        && visited.insert(target)
                    {
                        queue.push_back(target);
                    }
                }
            }
        }
        for file in language_files {
            if !eligible(file) || visited.contains(file.canonical.as_path()) {
                continue;
            }
            let cached = &cache[&file.canonical];
            let source = &cached.source;
            diagnostics.push(Diagnostic::file_level(
                ORPHAN_RULE,
                &file.display,
                source,
                &cached.line_index,
                "file is not reachable from any root",
            ));
        }
    }
    diagnostics
}
