use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::PathBuf;

use crate::ast_clone::AstCloneInput;
use crate::check::CheckError;
use crate::clone::{self, CloneFinding, CloneInput};
use crate::config::Config;
use crate::context;
use crate::deps;
use crate::diagnostic::Diagnostic;
use crate::lang::{FileRole, Language};
use crate::metrics::MetricRow;
use crate::source::{CachedSource, ProjectFile};

pub(crate) struct InputFile {
    pub(crate) display: String,
    pub(crate) path: PathBuf,
    pub(crate) language: Language,
}

pub(crate) struct AnalysisOptions<'a> {
    pub(crate) config: Option<&'a Config>,
    pub(crate) classify_rust: bool,
}

pub(crate) struct AnalysisResult {
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) clones: Vec<CloneFinding>,
    pub(crate) metrics: Vec<MetricRow>,
}

pub(crate) fn analyze(
    inputs: &[InputFile],
    options: &AnalysisOptions<'_>,
) -> Result<AnalysisResult, CheckError> {
    let mut cache: BTreeMap<PathBuf, CachedSource> = BTreeMap::new();
    let mut files = Vec::with_capacity(inputs.len());
    for input in inputs {
        let canonical = fs::canonicalize(&input.path).map_err(|source| CheckError::Io {
            path: input.path.clone(),
            source,
        })?;
        if cache.contains_key(&canonical) {
            continue;
        }
        let source = fs::read_to_string(&input.path).map_err(|source| {
            if source.kind() == io::ErrorKind::InvalidData {
                CheckError::InvalidUtf8 {
                    path: input.path.clone(),
                }
            } else {
                CheckError::Io {
                    path: input.path.clone(),
                    source,
                }
            }
        })?;
        let tree = input
            .language
            .parse(&input.path, &source)
            .map_err(|message| CheckError::Parse {
                path: input.path.clone(),
                message,
            })?;
        cache.insert(canonical.clone(), CachedSource { source, tree });
        files.push(ProjectFile {
            display: input.display.clone(),
            path: input.path.clone(),
            canonical,
            language: input.language,
            role: FileRole::Untracked,
        });
    }

    let mut rust_reachable = None;
    let mut cargo_roots = BTreeSet::new();
    let mut rust_package_dirs = BTreeSet::new();
    if options.classify_rust {
        let rust_paths: Vec<PathBuf> = files
            .iter()
            .filter(|file| file.language == Language::Rust)
            .map(|file| file.canonical.clone())
            .collect();
        if !rust_paths.is_empty() {
            let classification = context::classify(&rust_paths, &mut cache)?;
            for file in &mut files {
                if let Some(role) = classification.roles.get(&file.canonical) {
                    file.role = *role;
                }
            }
            rust_reachable = classification.reachable;
            cargo_roots = classification.roots;
            rust_package_dirs = classification.package_dirs;
        }
    }

    let mut diagnostics = Vec::new();
    let mut metrics = Vec::new();
    for file in &files {
        let cached = &cache[&file.canonical];
        let analysis =
            file.language
                .analyze_file(&file.display, &cached.source, &cached.tree, file.role);
        diagnostics.extend(analysis.diagnostics);
        metrics.extend(analysis.metrics);
    }

    let mut clones = Vec::new();
    for language in Language::ALL {
        let selected: Vec<&ProjectFile> = files
            .iter()
            .filter(|file| file.language == language)
            .collect();
        if selected.is_empty() {
            continue;
        }
        let mut token_sets = Vec::with_capacity(selected.len());
        for file in &selected {
            let cached = &cache[&file.canonical];
            let tokens = language
                .tokens(&cached.source, &cached.tree)
                .map_err(|message| CheckError::Token {
                    path: file.path.clone(),
                    message,
                })?;
            token_sets.push(tokens);
        }
        let inputs: Vec<CloneInput<'_>> = selected
            .iter()
            .zip(&token_sets)
            .map(|(file, tokens)| {
                let cached = &cache[&file.canonical];
                CloneInput {
                    file: &file.display,
                    source: &cached.source,
                    tokens,
                }
            })
            .collect();
        clones.extend(clone::detect(language.clone_rule(), &inputs));

        let ast_inputs: Vec<AstCloneInput<'_>> = selected
            .iter()
            .map(|file| {
                let cached = &cache[&file.canonical];
                AstCloneInput {
                    path: &file.path,
                    file: &file.display,
                    source: &cached.source,
                    tree: &cached.tree,
                }
            })
            .collect();
        clones.extend(
            language
                .ast_clones(language.ast_clone_rule(), &ast_inputs)
                .map_err(|error| CheckError::Token {
                    path: error.path,
                    message: error.message,
                })?,
        );
    }

    diagnostics.extend(deps::analyze(
        &files,
        &mut cache,
        options.config,
        rust_reachable.as_ref(),
        &cargo_roots,
        &rust_package_dirs,
    )?);

    Ok(AnalysisResult {
        diagnostics,
        clones,
        metrics,
    })
}
