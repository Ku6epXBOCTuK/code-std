use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::analysis::{self, AnalysisOptions, InputFile};
use crate::config;
use crate::lang::{Language, RuleEntry};

use super::markers::parse_markers;
use super::{CorpusError, Expectation, LoadedCase, LoadedSide, labels, require_tag};

const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseMetadata {
    schema_version: u32,
    id: String,
    title: String,
    category: Category,
    language: Language,
    source: Source,
    good: SideNote,
    bad: SideNote,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    repository: String,
    reference: String,
    path: String,
    relationship: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SideNote {
    rationale: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Category {
    Idiom,
    Duplication,
    ModuleStructure,
    LocalSlop,
}

impl Category {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Idiom => "idiom",
            Self::Duplication => "duplication",
            Self::ModuleStructure => "module_structure",
            Self::LocalSlop => "local_slop",
        }
    }
}

pub(super) fn load_corpus(
    root: &Path,
    catalog: &[RuleEntry],
) -> Result<Vec<LoadedCase>, CorpusError> {
    let metadata = fs::metadata(root).map_err(|source| CorpusError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    if !metadata.is_dir() {
        return Err(CorpusError::Invalid {
            path: root.to_path_buf(),
            message: "corpus root must be a directory".to_owned(),
        });
    }

    let mut entries = fs::read_dir(root)
        .map_err(|source| CorpusError::Io {
            path: root.to_path_buf(),
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| CorpusError::Io {
            path: root.to_path_buf(),
            source,
        })?;
    entries.sort_by_key(|entry| entry.file_name());

    let mut cases = Vec::new();
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| CorpusError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            cases.push(load_case(&path, catalog)?);
        }
    }
    if cases.is_empty() {
        return Err(CorpusError::Invalid {
            path: root.to_path_buf(),
            message: "corpus has no case directories".to_owned(),
        });
    }
    Ok(cases)
}

fn load_case(case_dir: &Path, catalog: &[RuleEntry]) -> Result<LoadedCase, CorpusError> {
    let dir_name = case_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| CorpusError::Invalid {
            path: case_dir.to_path_buf(),
            message: "case directory name is not UTF-8".to_owned(),
        })?;
    let metadata_path = case_dir.join("case.json");
    let metadata_text = fs::read_to_string(&metadata_path).map_err(|source| CorpusError::Io {
        path: metadata_path.clone(),
        source,
    })?;
    let metadata: CaseMetadata =
        serde_json::from_str(&metadata_text).map_err(|error| CorpusError::Json {
            path: metadata_path.clone(),
            message: error.to_string(),
        })?;

    if metadata.schema_version != SCHEMA_VERSION {
        return Err(CorpusError::Invalid {
            path: metadata_path.clone(),
            message: format!(
                "unsupported schema_version {}; expected {SCHEMA_VERSION}",
                metadata.schema_version
            ),
        });
    }
    if metadata.id != dir_name {
        return Err(CorpusError::Invalid {
            path: metadata_path.clone(),
            message: format!(
                "case id `{}` does not match directory `{dir_name}`",
                metadata.id
            ),
        });
    }
    require_tag(&metadata_path, "id", &metadata.id)?;
    require_non_empty(&metadata_path, "title", &metadata.title)?;
    require_non_empty(&metadata_path, "good.rationale", &metadata.good.rationale)?;
    require_non_empty(&metadata_path, "bad.rationale", &metadata.bad.rationale)?;
    require_non_empty(
        &metadata_path,
        "source.repository",
        &metadata.source.repository,
    )?;
    require_non_empty(
        &metadata_path,
        "source.reference",
        &metadata.source.reference,
    )?;
    require_non_empty(&metadata_path, "source.path", &metadata.source.path)?;
    require_non_empty(
        &metadata_path,
        "source.relationship",
        &metadata.source.relationship,
    )?;
    let mut label_ids = HashSet::new();
    let good = load_side(
        &case_dir.join("good"),
        SideKind::Good,
        metadata.language,
        &mut label_ids,
        catalog,
    )?;
    let bad = load_side(
        &case_dir.join("bad"),
        SideKind::Bad,
        metadata.language,
        &mut label_ids,
        catalog,
    )?;

    Ok(LoadedCase {
        language: metadata.language,
        category: metadata.category,
        good,
        bad,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SideKind {
    Good,
    Bad,
}

fn load_side(
    side_dir: &Path,
    kind: SideKind,
    language: Language,
    label_ids: &mut HashSet<String>,
    catalog: &[RuleEntry],
) -> Result<LoadedSide, CorpusError> {
    let mut file_paths = Vec::new();
    collect_language_files(side_dir, side_dir, language, &mut file_paths)?;
    if file_paths.is_empty() {
        return Err(CorpusError::Invalid {
            path: side_dir.to_path_buf(),
            message: "side has no files for the declared language".to_owned(),
        });
    }

    let config_path = side_dir.join("code-std.json");
    let config = if config_path.is_file() {
        Some(
            config::load(&config_path).map_err(|message| CorpusError::Invalid {
                path: config_path.clone(),
                message,
            })?,
        )
    } else {
        None
    };
    let inputs: Vec<InputFile> = file_paths
        .iter()
        .map(|(relative, path)| InputFile {
            display: relative.clone(),
            path: path.clone(),
            language,
        })
        .collect();
    let analysis = analysis::analyze(
        &inputs,
        &AnalysisOptions {
            config: config.as_ref(),
            classify_rust: false,
        },
    )
    .map_err(|error| CorpusError::Invalid {
        path: side_dir.to_path_buf(),
        message: error.to_string(),
    })?;

    let mut markers = Vec::new();
    for (relative, path) in &file_paths {
        let source = fs::read_to_string(path).map_err(|source| CorpusError::Io {
            path: path.clone(),
            source,
        })?;
        markers.extend(parse_markers(relative, &source, path)?);
    }
    let labels = labels::build_labels(markers, label_ids, side_dir, language, catalog)?;

    if labels.is_empty() {
        return Err(CorpusError::Invalid {
            path: side_dir.to_path_buf(),
            message: "side has no corpus labels".to_owned(),
        });
    }
    match kind {
        SideKind::Good => {
            if let Some(label) = labels
                .iter()
                .find(|label| label.expectation() == Expectation::Finding)
            {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!(
                        "good side has a finding label for pattern `{}`",
                        label.pattern()
                    ),
                });
            }
        }
        SideKind::Bad => {
            if !labels
                .iter()
                .any(|label| label.expectation() == Expectation::Finding)
            {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: "bad side has no finding label".to_owned(),
                });
            }
        }
    }

    Ok(LoadedSide {
        findings: analysis.findings,
        labels,
    })
}

fn collect_language_files(
    root: &Path,
    directory: &Path,
    language: Language,
    files: &mut Vec<(String, PathBuf)>,
) -> Result<(), CorpusError> {
    let mut entries = fs::read_dir(directory)
        .map_err(|source| CorpusError::Io {
            path: directory.to_path_buf(),
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| CorpusError::Io {
            path: directory.to_path_buf(),
            source,
        })?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| CorpusError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            collect_language_files(root, &path, language, files)?;
        } else if file_type.is_file() {
            if path.extension().and_then(|extension| extension.to_str()) == Some("json") {
                continue;
            }
            let Some(file_language) = Language::from_path(&path) else {
                return Err(CorpusError::Invalid {
                    path: path.clone(),
                    message: "side contains a file with an unsupported extension".to_owned(),
                });
            };
            if file_language != language {
                return Err(CorpusError::Invalid {
                    path: path.clone(),
                    message:
                        "side contains a file whose extension does not match the declared language"
                            .to_owned(),
                });
            }
            let relative = path
                .strip_prefix(root)
                .map_err(|_| CorpusError::Invalid {
                    path: path.clone(),
                    message: "file is outside the side directory".to_owned(),
                })?
                .to_str()
                .ok_or_else(|| CorpusError::Invalid {
                    path: path.clone(),
                    message: "file name is not UTF-8".to_owned(),
                })?
                .replace('\\', "/");
            files.push((relative, path));
        } else {
            return Err(CorpusError::Invalid {
                path: path.clone(),
                message: "side contains an unsupported entry".to_owned(),
            });
        }
    }
    Ok(())
}

fn require_non_empty(path: &Path, field: &str, value: &str) -> Result<(), CorpusError> {
    if value.trim().is_empty() {
        Err(CorpusError::Invalid {
            path: path.to_path_buf(),
            message: format!("field `{field}` must not be empty"),
        })
    } else {
        Ok(())
    }
}
