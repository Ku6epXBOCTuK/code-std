use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::context;
use crate::diagnostic::Report;
use crate::rust_lang;

const SKIPPED_DIRS: [&str; 3] = [".git", "node_modules", "target"];

#[derive(Debug)]
pub(crate) enum CheckError {
    Io { path: PathBuf, source: io::Error },
    InvalidUtf8 { path: PathBuf },
    NonUtf8Path { path: PathBuf },
    Parse { path: PathBuf, message: String },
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
            if is_rust_file(input) {
                insert_file(input, &mut files)?;
            }
        } else if metadata.is_dir() {
            walk_dir(input, &mut files)?;
        }
    }

    let paths: Vec<&Path> = files.values().map(PathBuf::as_path).collect();
    let roles = context::classify(&paths)?;

    let mut diagnostics = Vec::new();
    for (display, path) in files {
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
        let role = roles
            .get(&path)
            .copied()
            .unwrap_or(context::FileRole::Untracked);
        let found =
            rust_lang::analyze(&display, &source, role).map_err(|message| CheckError::Parse {
                path: path.clone(),
                message,
            })?;
        diagnostics.extend(found);
    }

    Ok(Report::new(diagnostics))
}

fn is_rust_file(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()) == Some("rs")
}

fn insert_file(path: &Path, files: &mut BTreeMap<String, PathBuf>) -> Result<(), CheckError> {
    let display = display_path(path)?;
    files.entry(display).or_insert_with(|| path.to_path_buf());
    Ok(())
}

fn walk_dir(directory: &Path, files: &mut BTreeMap<String, PathBuf>) -> Result<(), CheckError> {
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
        } else if file_type.is_file() && is_rust_file(&path) {
            insert_file(&path, files)?;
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
