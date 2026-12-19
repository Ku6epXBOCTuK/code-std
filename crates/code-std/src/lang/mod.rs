pub(crate) mod rust;
pub(crate) mod typescript;

use std::path::Path;

use serde::Deserialize;
use tree_sitter::Tree;

use crate::ast_clone::{self, AstCloneError, AstCloneInput, AstCloneRule};
use crate::clone::{CloneFinding, CloneRule};
use crate::metrics::{FileAnalysis, MetricRule};
use crate::rule::{RuleMeta, RuleShape};
use crate::syntax;
use crate::token::Token;

#[derive(Debug, Clone, Copy)]
pub(crate) enum RuleDescriptor {
    Single(RuleMeta),
    Metric(MetricRule),
    TokenClone(CloneRule),
    AstClone(AstCloneRule),
}

impl RuleDescriptor {
    pub(crate) fn meta(self) -> RuleMeta {
        match self {
            Self::Single(meta) | Self::Metric(MetricRule { meta, .. }) => meta,
            Self::TokenClone(rule) => rule.meta,
            Self::AstClone(rule) => rule.meta,
        }
    }

    pub(crate) fn shape(self) -> RuleShape {
        match self {
            Self::Single(_) | Self::Metric(_) => RuleShape::Single,
            Self::TokenClone(_) | Self::AstClone(_) => RuleShape::Pair,
        }
    }

    pub(crate) fn metric(&self) -> Option<&MetricRule> {
        match self {
            Self::Metric(rule) => Some(rule),
            _ => None,
        }
    }

    pub(crate) fn token_clone(&self) -> Option<&CloneRule> {
        match self {
            Self::TokenClone(rule) => Some(rule),
            _ => None,
        }
    }

    pub(crate) fn ast_clone(&self) -> Option<&AstCloneRule> {
        match self {
            Self::AstClone(rule) => Some(rule),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuleScope {
    Language(Language),
    AnyLanguage,
}

impl RuleScope {
    pub(crate) fn applies_to(self, language: Language) -> bool {
        match self {
            Self::Language(scope) => scope == language,
            Self::AnyLanguage => true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CalibratableRule {
    pub(crate) meta: RuleMeta,
    pub(crate) scope: RuleScope,
    pub(crate) shape: RuleShape,
}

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
        if is_declaration_file(path) {
            return None;
        }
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
        line_index: &crate::diagnostic::LineIndex,
        role: FileRole,
    ) -> FileAnalysis {
        match self {
            Self::Rust => rust::analyze(file, source, tree, line_index, role),
            Self::TypeScript => typescript::analyze(file, source, tree, line_index),
        }
    }

    pub(crate) fn tokens(self, source: &str, tree: &Tree) -> Result<Vec<Token>, String> {
        match self {
            Self::Rust => syntax::tokens::<rust::Syntax>(tree, source),
            Self::TypeScript => syntax::tokens::<typescript::Syntax>(tree, source),
        }
    }

    pub(crate) fn rules(self) -> &'static [RuleDescriptor] {
        match self {
            Self::Rust => &rust::RULES,
            Self::TypeScript => &typescript::RULES,
        }
    }

    pub(crate) fn clone_rule(self) -> CloneRule {
        self.rules()
            .iter()
            .find_map(RuleDescriptor::token_clone)
            .copied()
            .expect("language rule inventory must include a token clone rule")
    }

    pub(crate) fn ast_clone_rule(self) -> AstCloneRule {
        self.rules()
            .iter()
            .find_map(RuleDescriptor::ast_clone)
            .copied()
            .expect("language rule inventory must include an AST clone rule")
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
}

pub(crate) fn calibration_rules() -> Vec<CalibratableRule> {
    let mut rules = Vec::new();
    for language in Language::ALL {
        for descriptor in language.rules() {
            rules.push(CalibratableRule {
                meta: descriptor.meta(),
                scope: RuleScope::Language(language),
                shape: descriptor.shape(),
            });
        }
    }
    for meta in crate::deps::RULES {
        rules.push(CalibratableRule {
            meta,
            scope: RuleScope::AnyLanguage,
            shape: RuleShape::Single,
        });
    }
    rules
}

pub(crate) fn all_rules() -> Vec<RuleMeta> {
    let mut rules: Vec<RuleMeta> = calibration_rules()
        .into_iter()
        .map(|rule| rule.meta)
        .collect();
    rules.sort_by_key(|rule| rule.id);
    rules.dedup_by_key(|rule| rule.id);
    rules
}

fn is_declaration_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts")
        })
}

#[cfg(test)]
mod tests {
    use super::Language;
    use std::path::Path;

    #[test]
    fn declaration_files_are_not_analyzed_sources() {
        assert_eq!(Language::from_path(Path::new("src/schema.d.ts")), None);
        assert_eq!(Language::from_path(Path::new("src/schema.d.mts")), None);
        assert_eq!(Language::from_path(Path::new("src/schema.d.cts")), None);
        assert_eq!(
            Language::from_path(Path::new("src/main.ts")),
            Some(Language::TypeScript)
        );
        assert_eq!(
            Language::from_path(Path::new("src/main.tsx")),
            Some(Language::TypeScript)
        );
        assert_eq!(
            Language::from_path(Path::new("src/main.rs")),
            Some(Language::Rust)
        );
    }
}
