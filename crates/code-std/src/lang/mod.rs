pub(crate) mod rust;
pub(crate) mod typescript;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use tree_sitter::Tree;

use crate::check::CheckError;
use crate::clone::CloneRule;
use crate::diagnostic::Diagnostic;
use crate::rule::Rule;
use crate::token::Token;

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

    pub(crate) fn parse(self, path: &Path, source: &str) -> Result<Tree, String> {
        match self {
            Self::Rust => rust::parse(source),
            Self::TypeScript => typescript::parse(path, source),
        }
    }

    pub(crate) fn check(
        self,
        file: &str,
        source: &str,
        tree: &Tree,
        role: FileRole,
    ) -> Vec<Diagnostic> {
        match self {
            Self::Rust => rust::check(file, source, tree, role),
            Self::TypeScript => typescript::check(file, source, tree),
        }
    }

    pub(crate) fn tokens(self, source: &str, tree: &Tree) -> Result<Vec<Token>, String> {
        match self {
            Self::Rust => rust::tokens(tree, source),
            Self::TypeScript => typescript::tokens(tree, source),
        }
    }

    pub(crate) fn analyze(
        self,
        file: &str,
        path: &Path,
        source: &str,
        role: FileRole,
    ) -> Result<Vec<Diagnostic>, String> {
        let tree = self.parse(path, source)?;
        Ok(self.check(file, source, &tree, role))
    }

    pub(crate) fn clone_rule(self) -> CloneRule {
        match self {
            Self::Rust => rust::CLONE_RULE,
            Self::TypeScript => typescript::CLONE_RULE,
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
