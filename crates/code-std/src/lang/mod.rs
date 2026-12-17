pub(crate) mod rust;
pub(crate) mod typescript;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::check::CheckError;
use crate::diagnostic::Diagnostic;
use crate::rule::Rule;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Language {
    Rust,
    TypeScript,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileRole {
    Production,
    TestOnly,
    Untracked,
}

impl Language {
    pub(crate) const ALL: [Self; 2] = [Self::Rust, Self::TypeScript];

    pub(crate) fn from_path(path: &Path) -> Option<Self> {
        match path.extension().and_then(|extension| extension.to_str())? {
            "rs" => Some(Self::Rust),
            "ts" | "tsx" => Some(Self::TypeScript),
            _ => None,
        }
    }

    pub(crate) fn analyze(
        self,
        file: &str,
        path: &Path,
        source: &str,
        role: FileRole,
    ) -> Result<Vec<Diagnostic>, String> {
        match self {
            Self::Rust => rust::analyze(file, source, role),
            Self::TypeScript => typescript::analyze(file, path, source, role),
        }
    }

    pub(crate) fn classify(
        self,
        paths: &[&Path],
    ) -> Result<BTreeMap<PathBuf, FileRole>, CheckError> {
        match self {
            Self::Rust => rust::classify(paths),
            Self::TypeScript => Ok(paths
                .iter()
                .map(|path| (path.to_path_buf(), FileRole::Untracked))
                .collect()),
        }
    }

    pub(crate) fn rules(self) -> &'static [Rule] {
        match self {
            Self::Rust => &rust::RULES,
            Self::TypeScript => &typescript::RULES,
        }
    }
}
