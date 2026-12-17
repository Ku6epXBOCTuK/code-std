use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tree_sitter::Tree;

use crate::ast_clone::AstCloneInput;
use crate::clone::{self, CloneInput};
use crate::diagnostic::Report;
use crate::lang::{FileRole, Language};

const SKIPPED_DIRS: [&str; 3] = [".git", "node_modules", "target"];

#[derive(Debug)]
pub(crate) enum CheckError {
    Io { path: PathBuf, source: io::Error },
    InvalidUtf8 { path: PathBuf },
    NonUtf8Path { path: PathBuf },
    Parse { path: PathBuf, message: String },
    Token { path: PathBuf, message: String },
    Cargo { manifest: PathBuf, message: String },
}

impl fmt::Display for CheckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(formatter, "cannot read `{}`: {source}", path.display())
            }
            Self::InvalidUtf8 { path } => {
                write!(formatter, "`{}` is not valid UTF-8", path.display())
            }
            Self::NonUtf8Path { path } => {
                write!(formatter, "`{}` is not valid UTF-8", path.display())
            }
            Self::Parse { path, message } => {
                write!(formatter, "cannot parse `{}`: {message}", path.display())
            }
            Self::Token { path, message } => {
                write!(formatter, "cannot tokenize `{}`: {message}", path.display())
            }
            Self::Cargo { manifest, message } => {
                write!(
                    formatter,
                    "cannot load Cargo metadata for `{}`: {message}",
                    manifest.display()
                )
            }
        }
    }
}

impl std::error::Error for CheckError {}

pub(crate) fn run(inputs: &[PathBuf]) -> Result<Report, CheckError> {
    let mut files = BTreeMap::new();
    for input in inputs {
        let metadata = fs::metadata(input).map_err(|source| CheckError::Io {
            path: input.clone(),
            source,
        })?;
        if metadata.is_file() {
            if let Some(language) = Language::from_path(input) {
                insert_file(input, language, &mut files)?;
            }
        } else if metadata.is_dir() {
            walk_dir(input, &mut files)?;
        }
    }

    let mut roles = BTreeMap::new();
    for language in Language::ALL {
        let paths: Vec<&Path> = files
            .values()
            .filter(|(_, file_language)| *file_language == language)
            .map(|(path, _)| path.as_path())
            .collect();
        if paths.is_empty() {
            continue;
        }
        roles.extend(language.classify(&paths)?);
    }

    let mut parsed = Vec::with_capacity(files.len());
    for (display, (path, language)) in files {
        let source = fs::read_to_string(&path).map_err(|source| {
            if source.kind() == io::ErrorKind::InvalidData {
                CheckError::InvalidUtf8 { path: path.clone() }
            } else {
                CheckError::Io {
                    path: path.clone(),
                    source,
                }
            }
        })?;
        let role = roles.get(&path).copied().unwrap_or(FileRole::Untracked);
        let tree = language
            .parse(&path, &source)
            .map_err(|message| CheckError::Parse {
                path: path.clone(),
                message,
            })?;
        parsed.push(ParsedSource {
            display,
            path,
            language,
            role,
            source,
            tree,
        });
    }

    let mut diagnostics = Vec::new();
    let mut metrics = Vec::new();
    for file in &parsed {
        let analysis =
            file.language
                .analyze_file(&file.display, &file.source, &file.tree, file.role);
        diagnostics.extend(analysis.diagnostics);
        metrics.extend(analysis.metrics);
    }

    let mut clones = Vec::new();
    for language in Language::ALL {
        let mut selected = Vec::new();
        let mut token_sets = Vec::new();
        for file in &parsed {
            if file.language != language {
                continue;
            }
            let tokens = language
                .tokens(&file.source, &file.tree)
                .map_err(|message| CheckError::Token {
                    path: file.path.clone(),
                    message,
                })?;
            selected.push(file);
            token_sets.push(tokens);
        }
        if selected.is_empty() {
            continue;
        }
        let inputs: Vec<CloneInput<'_>> = selected
            .iter()
            .zip(&token_sets)
            .map(|(file, tokens)| CloneInput {
                file: &file.display,
                source: &file.source,
                tokens,
            })
            .collect();
        clones.extend(clone::detect(language.clone_rule(), &inputs));

        let ast_inputs: Vec<AstCloneInput<'_>> = selected
            .iter()
            .map(|file| AstCloneInput {
                path: &file.path,
                file: &file.display,
                source: &file.source,
                tree: &file.tree,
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

    Ok(Report::new(diagnostics, clones, metrics))
}

struct ParsedSource {
    display: String,
    path: PathBuf,
    language: Language,
    role: FileRole,
    source: String,
    tree: Tree,
}

fn insert_file(
    path: &Path,
    language: Language,
    files: &mut BTreeMap<String, (PathBuf, Language)>,
) -> Result<(), CheckError> {
    let display = display_path(path)?;
    files
        .entry(display)
        .or_insert_with(|| (path.to_path_buf(), language));
    Ok(())
}

fn walk_dir(
    directory: &Path,
    files: &mut BTreeMap<String, (PathBuf, Language)>,
) -> Result<(), CheckError> {
    let mut entries = fs::read_dir(directory)
        .map_err(|source| CheckError::Io {
            path: directory.to_path_buf(),
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| CheckError::Io {
            path: directory.to_path_buf(),
            source,
        })?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| CheckError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            let skipped = entry
                .file_name()
                .to_str()
                .is_some_and(|name| SKIPPED_DIRS.contains(&name));
            if !skipped {
                walk_dir(&path, files)?;
            }
        } else if file_type.is_file()
            && let Some(language) = Language::from_path(&path)
        {
            insert_file(&path, language, files)?;
        }
    }
    Ok(())
}

fn display_path(path: &Path) -> Result<String, CheckError> {
    let text = path
        .to_str()
        .ok_or_else(|| CheckError::NonUtf8Path {
            path: path.to_path_buf(),
        })?
        .replace('\\', "/");
    let mut normalized = text.as_str();
    while let Some(rest) = normalized.strip_prefix("./") {
        normalized = rest;
    }
    Ok(normalized.to_owned())
}
