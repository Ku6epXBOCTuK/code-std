use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::diagnostic::Finding;

const VERSION: u32 = 2;

#[derive(Debug)]
pub(crate) enum BaselineError {
    Io { path: String, source: io::Error },
    Json { path: String, message: String },
    Version { path: String, found: u32 },
}

impl fmt::Display for BaselineError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(formatter, "cannot access baseline `{path}`: {source}")
            }
            Self::Json { path, message } => {
                write!(formatter, "cannot parse baseline `{path}`: {message}")
            }
            Self::Version { path, found } => {
                write!(
                    formatter,
                    "unsupported baseline version {found} in `{path}`; expected {VERSION}"
                )
            }
        }
    }
}

impl std::error::Error for BaselineError {}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BaselineFile {
    version: u32,
    findings: Vec<BaselineEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BaselineEntry {
    fingerprint: String,
    rule_id: String,
    file: String,
    line: usize,
}

pub(crate) struct Baseline {
    entries: Vec<BaselineEntry>,
}

impl Baseline {
    pub(crate) fn load(path: &Path) -> Result<Self, BaselineError> {
        let label = path.display().to_string();
        let text = fs::read_to_string(path).map_err(|source| BaselineError::Io {
            path: label.clone(),
            source,
        })?;
        let file: BaselineFile =
            serde_json::from_str(&text).map_err(|error| BaselineError::Json {
                path: label.clone(),
                message: error.to_string(),
            })?;
        if file.version != VERSION {
            return Err(BaselineError::Version {
                path: label,
                found: file.version,
            });
        }
        Ok(Self {
            entries: file.findings,
        })
    }

    pub(crate) fn suppress(&self, findings: Vec<Finding>) -> Vec<Finding> {
        let mut current: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (index, finding) in findings.iter().enumerate() {
            current
                .entry(finding.fingerprint.as_str())
                .or_default()
                .push(index);
        }
        let mut hints: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for entry in &self.entries {
            hints
                .entry(entry.fingerprint.as_str())
                .or_default()
                .push(entry.line);
        }
        let mut suppressed = BTreeSet::new();
        for (fingerprint, mut file_hints) in hints {
            let Some(candidates) = current.get(fingerprint) else {
                continue;
            };
            file_hints.sort_unstable();
            let mut used = BTreeSet::new();
            for hint in file_hints {
                let mut best: Option<(usize, usize, usize)> = None;
                for &candidate in candidates {
                    if used.contains(&candidate) {
                        continue;
                    }
                    let line = findings[candidate].primary().range.start_line;
                    let distance = line.abs_diff(hint);
                    let key = (distance, line, candidate);
                    if best.is_none_or(|best_key| key < best_key) {
                        best = Some(key);
                    }
                }
                if let Some((_, _, candidate)) = best {
                    used.insert(candidate);
                    suppressed.insert(candidate);
                }
            }
        }
        findings
            .into_iter()
            .enumerate()
            .filter(|(index, _)| !suppressed.contains(index))
            .map(|(_, finding)| finding)
            .collect()
    }
}

pub(crate) fn write(path: &Path, findings: &[Finding]) -> Result<(), BaselineError> {
    let label = path.display().to_string();
    let mut entries: Vec<BaselineEntry> = findings
        .iter()
        .map(|finding| BaselineEntry {
            fingerprint: finding.fingerprint.clone(),
            rule_id: finding.rule.id().to_owned(),
            file: finding.primary().file.clone(),
            line: finding.primary().range.start_line,
        })
        .collect();
    entries.sort_by(|left, right| {
        (
            left.rule_id.as_str(),
            left.file.as_str(),
            left.fingerprint.as_str(),
            left.line,
        )
            .cmp(&(
                right.rule_id.as_str(),
                right.file.as_str(),
                right.fingerprint.as_str(),
                right.line,
            ))
    });
    let file = BaselineFile {
        version: VERSION,
        findings: entries,
    };
    let text = serde_json::to_string_pretty(&file).map_err(|error| BaselineError::Json {
        path: label.clone(),
        message: error.to_string(),
    })?;
    fs::write(path, format!("{text}\n")).map_err(|source| BaselineError::Io {
        path: label,
        source,
    })
}
