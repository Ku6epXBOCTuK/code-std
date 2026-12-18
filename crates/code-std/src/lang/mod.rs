pub(crate) mod rust;
pub(crate) mod typescript;

use std::path::Path;

use serde::Deserialize;
use tree_sitter::Tree;

use crate::ast_clone::{self, AstCloneError, AstCloneInput, AstCloneRule};
use crate::clone::{CloneFinding, CloneRule};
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

    pub(crate) fn rules(self) -> Vec<RuleMeta> {
        match self {
            Self::Rust => rust::rule_metas(),
            Self::TypeScript => typescript::rule_metas(),
        }
    }

    pub(crate) fn report_rules(self) -> Vec<RuleMeta> {
        let mut rules = self.rules();
        rules.push(self.clone_rule().meta);
        rules.push(self.ast_clone_rule().meta);
        rules
    }
}

pub(crate) fn calibratable_rules() -> Vec<RuleMeta> {
    let mut rules: Vec<RuleMeta> = Language::ALL
        .into_iter()
        .flat_map(Language::rules)
        .collect();
    rules.extend(crate::deps::RULES);
    rules
}

pub(crate) fn all_rules() -> Vec<RuleMeta> {
    let mut rules: Vec<RuleMeta> = Language::ALL
        .into_iter()
        .flat_map(Language::report_rules)
        .collect();
    rules.extend(crate::deps::RULES);
    rules.sort_by_key(|rule| rule.id);
    rules.dedup_by_key(|rule| rule.id);
    rules
}
