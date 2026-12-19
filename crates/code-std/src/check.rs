use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::analysis::{self, AnalysisOptions, InputFile};
use crate::config::{self, Config};
use crate::diagnostic::Report;
use crate::lang::Language;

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
    let config = load_config(inputs, config_path)?;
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
            let canonical = fs::canonicalize(input).map_err(|source| CheckError::Io {
                path: input.clone(),
                source,
            })?;
            let root = ignore_root(&canonical, config.as_ref());
            let mut rules = load_ignore_chain(&root, &canonical)?;
            walk_dir(input, &canonical, &mut rules, config.as_ref(), &mut files)?;
        }
    }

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

fn load_config(inputs: &[PathBuf], explicit: Option<&Path>) -> Result<Option<Config>, CheckError> {
    if let Some(path) = explicit {
        return load_config_file(path);
    }

    let mut discovered = BTreeSet::new();
    for input in inputs {
        let canonical = fs::canonicalize(input).map_err(|source| CheckError::Io {
            path: input.clone(),
            source,
        })?;
        let start = if canonical.is_dir() {
            canonical
        } else {
            canonical
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or(canonical)
        };
        if let Some(path) = find_ancestor_file(&start, "code-std.json") {
            discovered.insert(path);
        }
    }

    let discovered: Vec<PathBuf> = discovered.into_iter().collect();
    match discovered.as_slice() {
        [] => {
            let default = Path::new("code-std.json");
            if !default.is_file() {
                return Ok(None);
            }
            load_config_file(default)
        }
        [path] => load_config_file(path),
        [first, ..] => {
            let paths: Vec<String> = discovered
                .iter()
                .map(|path| format!("`{}`", path.display()))
                .collect();
            Err(CheckError::Config {
                path: first.clone(),
                message: format!("inputs resolve to different configs: {}", paths.join(", ")),
            })
        }
    }
}

fn load_config_file(path: &Path) -> Result<Option<Config>, CheckError> {
    let config = config::load(path).map_err(|message| CheckError::Config {
        path: path.to_path_buf(),
        message,
    })?;
    Ok(Some(config))
}

fn find_ancestor_file(start: &Path, name: &str) -> Option<PathBuf> {
    let mut directory = Some(start);
    while let Some(current) = directory {
        let candidate = current.join(name);
        if candidate.is_file() {
            return Some(fs::canonicalize(&candidate).unwrap_or(candidate));
        }
        directory = current.parent();
    }
    None
}

fn find_ancestor_directory(start: &Path, name: &str) -> Option<PathBuf> {
    let mut directory = Some(start);
    while let Some(current) = directory {
        if current.join(name).exists() {
            return Some(current.to_path_buf());
        }
        directory = current.parent();
    }
    None
}

fn ignore_root(input: &Path, config: Option<&Config>) -> PathBuf {
    if let Some(root) = find_ancestor_directory(input, ".git") {
        return root;
    }
    if let Some(config) = config
        && input.starts_with(config.root())
    {
        return config.root().to_path_buf();
    }
    input.to_path_buf()
}

fn load_ignore_chain(root: &Path, input: &Path) -> Result<Vec<Gitignore>, CheckError> {
    let mut rules = Vec::new();
    let relative = input.strip_prefix(root).unwrap_or(Path::new(""));
    let mut current = root.to_path_buf();
    push_gitignore(&current, &mut rules)?;
    for component in relative.components() {
        if let Component::Normal(part) = component {
            current.push(part);
            push_gitignore(&current, &mut rules)?;
        }
    }
    Ok(rules)
}

fn push_gitignore(directory: &Path, rules: &mut Vec<Gitignore>) -> Result<bool, CheckError> {
    let path = directory.join(".gitignore");
    if !path.is_file() {
        return Ok(false);
    }
    let mut builder = GitignoreBuilder::new(directory);
    if let Some(error) = builder.add(&path) {
        return Err(CheckError::Config {
            path: path.clone(),
            message: format!("cannot load `.gitignore`: {error}"),
        });
    }
    let matcher = builder.build().map_err(|error| CheckError::Config {
        path: path.clone(),
        message: format!("cannot load `.gitignore`: {error}"),
    })?;
    rules.push(matcher);
    Ok(true)
}

fn is_ignored(path: &Path, is_dir: bool, rules: &[Gitignore], config: Option<&Config>) -> bool {
    let mut ignored = false;
    for rule in rules {
        match rule.matched(path, is_dir) {
            Match::Ignore(_) => ignored = true,
            Match::Whitelist(_) => ignored = false,
            Match::None => {}
        }
    }
    if let Some(config) = config
        && let Some(excluded) = config.excludes(path, is_dir)
    {
        ignored = excluded;
    }
    ignored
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
    canonical_directory: &Path,
    rules: &mut Vec<Gitignore>,
    config: Option<&Config>,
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
        let name = entry.file_name();
        let canonical_path = canonical_directory.join(&name);
        let file_type = entry.file_type().map_err(|source| CheckError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            if name == OsStr::new(".git") {
                continue;
            }
            if is_ignored(&canonical_path, true, rules, config) {
                continue;
            }
            let pushed = push_gitignore(&canonical_path, rules)?;
            walk_dir(&path, &canonical_path, rules, config, files)?;
            if pushed {
                rules.pop();
            }
        } else if file_type.is_file()
            && let Some(language) = Language::from_path(&path)
        {
            if is_ignored(&canonical_path, false, rules, config) {
                continue;
            }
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
