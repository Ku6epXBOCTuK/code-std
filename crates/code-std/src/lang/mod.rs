pub(crate) mod rust;
pub(crate) mod typescript;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use tree_sitter::Tree;

use crate::ast_clone::{self, AstCloneError, AstCloneInput, AstCloneRule};
use crate::check::CheckError;
use crate::clone::{CloneFinding, CloneRule};
use crate::diagnostic::Diagnostic;
use crate::metrics::FileAnalysis;
use crate::rule::RuleMeta;
use crate::syntax;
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

    pub(crate) fn analyze_file(
        self,
        file: &str,
        source: &str,
        tree: &Tree,
        role: FileRole,
    ) -> FileAnalysis {
        match self {
            Self::Rust => rust::analyze(file, source, tree, role),
            Self::TypeScript => typescript::analyze(file, source, tree),
        }
    }

    pub(crate) fn tokens(self, source: &str, tree: &Tree) -> Result<Vec<Token>, String> {
        match self {
            Self::Rust => syntax::tokens::<rust::Syntax>(tree, source),
            Self::TypeScript => syntax::tokens::<typescript::Syntax>(tree, source),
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
        Ok(self.analyze_file(file, source, &tree, role).diagnostics)
    }

    pub(crate) fn clone_rule(self) -> CloneRule {
        match self {
            Self::Rust => rust::CLONE_RULE,
            Self::TypeScript => typescript::CLONE_RULE,
        }
    }

    pub(crate) fn ast_clone_rule(self) -> AstCloneRule {
        match self {
            Self::Rust => rust::AST_CLONE_RULE,
            Self::TypeScript => typescript::AST_CLONE_RULE,
        }
    }

    pub(crate) fn ast_clones(
        self,
        rule: AstCloneRule,
        files: &[AstCloneInput<'_>],
    ) -> Result<Vec<CloneFinding>, AstCloneError> {
        match self {
            Self::Rust => ast_clone::detect::<rust::Syntax>(rule, files),
            Self::TypeScript => ast_clone::detect::<typescript::Syntax>(rule, files),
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

    pub(crate) fn rules(self) -> Vec<RuleMeta> {
        match self {
            Self::Rust => rust::rule_metas(),
            Self::TypeScript => typescript::rule_metas(),
        }
    }
}
