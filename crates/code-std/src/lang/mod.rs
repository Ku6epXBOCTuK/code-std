pub(crate) mod rust;
pub(crate) mod typescript;

use std::path::Path;

use serde::Deserialize;
use tree_sitter::Tree;

use crate::clone::{CloneRule, CloneUnit};
use crate::metrics::{FileAnalysis, MetricRule};
use crate::rule::{RuleDefinition, RuleShape, TestPolicy};
use crate::syntax;
use crate::token::Token;

#[derive(Debug, Clone, Copy)]
pub(crate) enum RuleDescriptor {
    Single(&'static RuleDefinition),
    Metric(MetricRule),
    TokenClone(CloneRule),
}

impl RuleDescriptor {
    pub(crate) fn rule(self) -> &'static RuleDefinition {
        match self {
            Self::Single(rule) => rule,
            Self::Metric(MetricRule { rule, .. }) => rule,
            Self::TokenClone(rule) => rule.rule,
        }
    }

    pub(crate) fn shape(self) -> RuleShape {
        match self {
            Self::Single(_) | Self::Metric(_) => RuleShape::Single,
            Self::TokenClone(_) => RuleShape::Pair,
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
pub(crate) struct RuleEntry {
    pub(crate) rule: &'static RuleDefinition,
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
            "ts" => Some(Self::TypeScript),
            "js" if is_svelte_module(path) => Some(Self::TypeScript),
            _ => None,
        }
    }

    pub(crate) fn parse(self, source: &str) -> Result<Tree, String> {
        match self {
            Self::Rust => rust::parse(source),
            Self::TypeScript => typescript::parse(source),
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

    pub(crate) fn clone_units(
        self,
        source: &str,
        tree: &Tree,
        role: FileRole,
        test_policy: TestPolicy,
        min_nodes: usize,
    ) -> Vec<CloneUnit> {
        match self {
            Self::Rust => rust::clone_units(source, tree, role, test_policy, min_nodes),
            Self::TypeScript => typescript::clone_units(source, tree, test_policy, min_nodes),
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
}

pub(crate) fn inventory() -> Vec<RuleEntry> {
    let mut rules = Vec::new();
    for language in Language::ALL {
        for descriptor in language.rules() {
            rules.push(RuleEntry {
                rule: descriptor.rule(),
                scope: RuleScope::Language(language),
                shape: descriptor.shape(),
            });
        }
    }
    for (rule, scope) in [
        (&crate::rule::GRAPH_AREA_BOUNDARY, RuleScope::AnyLanguage),
        (
            &crate::rule::GRAPH_CYCLE,
            RuleScope::Language(Language::TypeScript),
        ),
        (&crate::rule::GRAPH_ORPHAN, RuleScope::AnyLanguage),
    ] {
        rules.push(RuleEntry {
            rule,
            scope,
            shape: RuleShape::Single,
        });
    }
    rules.sort_by_key(|entry| entry.rule.id());
    rules
}

fn is_declaration_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts")
        })
}

fn is_svelte_module(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".svelte.js"))
}

#[cfg(test)]
mod tests {
    use super::{Language, inventory};
    use crate::rule::ALL_RULES;
    use std::collections::BTreeSet;
    use std::path::Path;

    #[test]
    fn inventory_covers_every_catalog_rule_once() {
        let entries = inventory();
        let mut registered = BTreeSet::new();
        for entry in &entries {
            assert!(
                registered.insert(entry.rule.id()),
                "duplicate inventory entry for `{}`",
                entry.rule.id()
            );
        }
        let catalog: BTreeSet<&str> = ALL_RULES.iter().map(|rule| rule.id()).collect();
        assert_eq!(registered, catalog);
    }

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
            Language::from_path(Path::new("src/state.svelte.ts")),
            Some(Language::TypeScript)
        );
        assert_eq!(
            Language::from_path(Path::new("src/state.svelte.js")),
            Some(Language::TypeScript)
        );
        assert_eq!(Language::from_path(Path::new("src/legacy.tsx")), None);
        assert_eq!(Language::from_path(Path::new("src/script.js")), None);
        assert_eq!(Language::from_path(Path::new("src/App.svelte")), None);
        assert_eq!(
            Language::from_path(Path::new("src/main.rs")),
            Some(Language::Rust)
        );
    }
}
