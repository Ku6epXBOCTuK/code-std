mod labels;
mod loader;
mod markers;
mod report;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::diagnostic::Finding;
use crate::lang::Language;

use labels::Label;
use loader::Category;

pub(crate) use report::CalibrationReport;

#[derive(Debug)]
pub(crate) enum CorpusError {
    Io { path: PathBuf, source: io::Error },
    Json { path: PathBuf, message: String },
    Invalid { path: PathBuf, message: String },
}

impl fmt::Display for CorpusError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(formatter, "cannot read `{}`: {source}", path.display())
            }
            Self::Json { path, message } => {
                write!(formatter, "cannot parse `{}`: {message}", path.display())
            }
            Self::Invalid { path, message } => {
                write!(
                    formatter,
                    "invalid corpus at `{}`: {message}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for CorpusError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expectation {
    Finding,
    Clean,
}

struct LoadedCase {
    language: Language,
    category: Category,
    good: LoadedSide,
    bad: LoadedSide,
}

struct LoadedSide {
    findings: Vec<Finding>,
    labels: Vec<Label>,
}

pub(crate) fn calibrate(root: &Path) -> Result<CalibrationReport, CorpusError> {
    let catalog = crate::lang::inventory();
    let cases = loader::load_corpus(root, &catalog)?;
    Ok(report::build_report(&cases, &catalog))
}

fn require_tag(path: &Path, field: &str, value: &str) -> Result<(), CorpusError> {
    let valid = !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_');
    if valid {
        Ok(())
    } else {
        Err(CorpusError::Invalid {
            path: path.to_path_buf(),
            message: format!(
                "field `{field}` must use lowercase ASCII letters, digits, `-` or `_`"
            ),
        })
    }
}
