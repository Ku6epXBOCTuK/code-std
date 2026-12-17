use std::path::Path;

use tree_sitter::{Node, Parser, Tree};

use crate::clone::{CloneRule, CloneThreshold};
use crate::diagnostic::{Diagnostic, Severity};
use crate::rule::{Rule, TestPolicy};
use crate::token::{LiteralKind, Token, TokenKind};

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

pub(crate) fn tokens(tree: &Tree, source: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let root = tree.root_node();
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        collect_tokens(child, source, &mut tokens)?;
    }
    Ok(tokens)
}

fn collect_tokens(node: Node<'_>, source: &str, tokens: &mut Vec<Token>) -> Result<(), String> {
    let kind = node.kind();
    if matches!(kind, "comment" | "html_comment" | "hash_bang_line") {
        return Ok(());
    }

    if node.is_named()
        && kind != "template_string"
        && let Some(literal) = typescript_literal_kind(kind)
    {
        let text = node_text(node, source)?;
        tokens.push(Token::new(
            TokenKind::Literal(literal),
            text,
            node.start_byte(),
            node.end_byte(),
        ));
        return Ok(());
    }

    if node.child_count() == 0 {
        let text = node_text(node, source)?;
        if text.is_empty() {
            return Ok(());
        }
        let token_kind = if !node.is_named() {
            match kind {
                "true" | "false" => TokenKind::Literal(LiteralKind::Bool),
                "null" => TokenKind::Literal(LiteralKind::Null),
                "undefined" => TokenKind::Literal(LiteralKind::Undefined),
                _ => TokenKind::Symbol,
            }
        } else if matches!(
            kind,
            "identifier"
                | "property_identifier"
                | "private_property_identifier"
                | "shorthand_property_identifier"
                | "shorthand_property_identifier_pattern"
                | "type_identifier"
                | "statement_identifier"
        ) {
            TokenKind::Identifier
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
            TokenKind::Symbol
        } else {
            return Err(format!(
                "unsupported TypeScript token node `{kind}` at byte {}",
                node.start_byte()
            ));
        };
        tokens.push(Token::new(
            token_kind,
            text,
            node.start_byte(),
            node.end_byte(),
        ));
        return Ok(());
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_tokens(child, source, tokens)?;
    }
    Ok(())
}

fn node_text<'a>(node: Node<'_>, source: &'a str) -> Result<&'a str, String> {
    node.utf8_text(source.as_bytes())
        .map_err(|error| format!("cannot read TypeScript token text: {error}"))
}

fn typescript_literal_kind(kind: &str) -> Option<LiteralKind> {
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
