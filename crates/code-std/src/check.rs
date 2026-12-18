use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::analysis::{self, AnalysisOptions, InputFile};
use crate::config::{self, Config};
use crate::diagnostic::Report;
use crate::lang::Language;

const SKIPPED_DIRS: [&str; 3] = [".git", "node_modules", "target"];

#[derive(Debug)]
pub(crate) enum CheckError {
    Io { path: PathBuf, source: io::Error },
    InvalidUtf8 { path: PathBuf },
    NonUtf8Path { path: PathBuf },
    Parse { path: PathBuf, message: String },
    Token { path: PathBuf, message: String },
    Cargo { manifest: PathBuf, message: String },
    Config { path: PathBuf, message: String },
    MissingSource { file: String },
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
            Self::Config { path, message } => {
                write!(
                    formatter,
                    "cannot load config `{}`: {message}",
                    path.display()
                )
            }
            Self::MissingSource { file } => {
                write!(formatter, "no analyzed source for finding in `{file}`")
            }
        }
    }
}

impl std::error::Error for CheckError {}

pub(crate) fn run(inputs: &[PathBuf], config_path: Option<&Path>) -> Result<Report, CheckError> {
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

    let config = load_config(config_path)?;
    let inputs: Vec<InputFile> = files
        .into_iter()
        .map(|(display, (path, language))| InputFile {
            display,
            path,
            language,
        })
        .collect();
    let analysis = analysis::analyze(
        &inputs,
        &AnalysisOptions {
            config: config.as_ref(),
            classify_rust: true,
        },
    )?;
    Ok(Report::new(analysis.findings, analysis.metrics))
}

fn load_config(explicit: Option<&Path>) -> Result<Option<Config>, CheckError> {
    if let Some(path) = explicit {
        let config = config::load(path).map_err(|message| CheckError::Config {
            path: path.to_path_buf(),
            message,
        })?;
        return Ok(Some(config));
    }
    let default = Path::new("code-std.json");
    if !default.is_file() {
        return Ok(None);
    }
    let config = config::load(default).map_err(|message| CheckError::Config {
        path: default.to_path_buf(),
        message,
    })?;
    Ok(Some(config))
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
