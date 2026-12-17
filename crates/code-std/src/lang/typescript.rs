use std::path::Path;

use tree_sitter::{Node, Parser, Tree};

use crate::ast_clone::{AstCloneRule, AstCloneThreshold};
use crate::clone::{CloneRule, CloneThreshold};
use crate::diagnostic::{Diagnostic, Severity};
use crate::rule::{Rule, TestPolicy};
use crate::token::{LiteralKind, TokenKind};

const AS_RULE: Rule = Rule {
    id: "typescript.as",
    pattern: "as",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::AllCode,
};

pub(crate) const RULES: [Rule; 1] = [AS_RULE];

pub(crate) const CLONE_RULE: CloneRule = CloneRule {
    id: "typescript.token-clone",
    severity: Severity::Advisory,
    threshold: CloneThreshold::new(40, 75),
};

pub(crate) const AST_CLONE_RULE: AstCloneRule = AstCloneRule {
    id: "typescript.ast-clone",
    severity: Severity::Advisory,
    threshold: AstCloneThreshold::new(32),
};

pub(crate) fn parse(path: &Path, source: &str) -> Result<Tree, String> {
    let grammar = if path.extension().and_then(|extension| extension.to_str()) == Some("tsx") {
        tree_sitter_typescript::LANGUAGE_TSX
    } else {
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT
    };
    let mut parser = Parser::new();
    parser
        .set_language(&grammar.into())
        .map_err(|error| format!("cannot load TypeScript grammar: {error}"))?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| "TypeScript parser returned no syntax tree".to_owned())?;
    if tree.root_node().has_error() {
        return Err("file has TypeScript syntax errors".to_owned());
    }
    Ok(tree)
}

pub(crate) fn check(file: &str, source: &str, tree: &Tree) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    visit(tree.root_node(), file, source, &mut diagnostics);
    diagnostics
}

pub(crate) struct Syntax;

impl crate::syntax::Syntax for Syntax {
    fn language_name() -> &'static str {
        "TypeScript"
    }

    fn is_skipped(kind: &str) -> bool {
        matches!(kind, "comment" | "html_comment" | "hash_bang_line")
    }

    fn literal_kind(kind: &str) -> Option<LiteralKind> {
        if kind == "template_string" {
            return None;
        }
        match kind {
            "string"
            | "string_fragment"
            | "escape_sequence"
            | "jsx_text"
            | "html_character_reference" => Some(LiteralKind::String),
            "number" => Some(LiteralKind::Number),
            "regex" => Some(LiteralKind::Regex),
            "true" | "false" => Some(LiteralKind::Bool),
            "null" => Some(LiteralKind::Null),
            "undefined" => Some(LiteralKind::Undefined),
            _ => None,
        }
    }

    fn leaf_kind(node: Node<'_>) -> Option<TokenKind> {
        let kind = node.kind();
        if !node.is_named() {
            return Some(match kind {
                "true" | "false" => TokenKind::Literal(LiteralKind::Bool),
                "null" => TokenKind::Literal(LiteralKind::Null),
                "undefined" => TokenKind::Literal(LiteralKind::Undefined),
                _ => TokenKind::Symbol,
            });
        }
        if matches!(
            kind,
            "identifier"
                | "property_identifier"
                | "private_property_identifier"
                | "shorthand_property_identifier"
                | "shorthand_property_identifier_pattern"
                | "type_identifier"
                | "statement_identifier"
        ) {
            Some(TokenKind::Identifier)
        } else if matches!(
            kind,
            "accessibility_modifier"
                | "debugger_statement"
                | "empty_statement"
                | "existential_type"
                | "import"
                | "meta_property"
                | "optional_chain"
                | "override_modifier"
                | "predefined_type"
                | "super"
                | "this"
                | "this_type"
        ) {
            Some(TokenKind::Symbol)
        } else {
            None
        }
    }
}

fn visit(node: Node<'_>, file: &str, source: &str, diagnostics: &mut Vec<Diagnostic>) {
    if node.kind() == "as_expression" {
        diagnostics.push(Diagnostic::new(
            AS_RULE.id,
            AS_RULE.severity,
            file,
            source,
            node.start_byte(),
            node.end_byte(),
            "`as` assertion skips type checking; narrow the value explicitly",
        ));
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        visit(child, file, source, diagnostics);
    }
}
