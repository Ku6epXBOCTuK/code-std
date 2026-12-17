use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tree_sitter::{Node, Parser, Tree};

use crate::check::CheckError;
use crate::clone::{CloneRule, CloneThreshold};
use crate::diagnostic::{Diagnostic, Severity};
use crate::lang::FileRole;
use crate::rule::{Rule, TestPolicy};
use crate::token::{LiteralKind, Token, TokenKind};

const UNWRAP_RULE: Rule = Rule {
    id: "rust.unwrap",
    pattern: "unwrap",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::SkipTests,
};

const EXPECT_RULE: Rule = Rule {
    id: "rust.expect",
    pattern: "expect",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::SkipTests,
};

pub(crate) const RULES: [Rule; 2] = [EXPECT_RULE, UNWRAP_RULE];

pub(crate) const CLONE_RULE: CloneRule = CloneRule {
    id: "rust.token-clone",
    severity: Severity::Advisory,
    threshold: CloneThreshold::new(50, 80),
};

pub(crate) fn classify(paths: &[&Path]) -> Result<BTreeMap<PathBuf, FileRole>, CheckError> {
    crate::context::classify(paths)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodeScope {
    Production,
    Test,
}

pub(crate) fn parse(source: &str) -> Result<Tree, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .map_err(|error| format!("cannot load Rust grammar: {error}"))?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| "Rust parser returned no syntax tree".to_owned())?;
    if tree.root_node().has_error() {
        return Err("file has Rust syntax errors".to_owned());
    }
    Ok(tree)
}

pub(crate) fn check(file: &str, source: &str, tree: &Tree, role: FileRole) -> Vec<Diagnostic> {
    let scope = match role {
        FileRole::TestOnly => CodeScope::Test,
        FileRole::Production | FileRole::Untracked => CodeScope::Production,
    };

    let mut diagnostics = Vec::new();
    visit(tree.root_node(), file, source, scope, &mut diagnostics);
    diagnostics
}

fn visit(
    node: Node<'_>,
    file: &str,
    source: &str,
    scope: CodeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let scope = if scope == CodeScope::Test || node_has_test_only_attribute(node, source) {
        CodeScope::Test
    } else {
        CodeScope::Production
    };

    if node.kind() == "call_expression" {
        record_panicking_call(node, file, source, scope, diagnostics);
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        visit(child, file, source, scope, diagnostics);
    }
}

fn record_panicking_call(
    node: Node<'_>,
    file: &str,
    source: &str,
    scope: CodeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(function) = node.child_by_field_name("function") else {
        return;
    };
    if function.kind() != "field_expression" {
        return;
    }
    let Some(field) = function.child_by_field_name("field") else {
        return;
    };
    let Ok(method) = field.utf8_text(source.as_bytes()) else {
        return;
    };
    let (rule, message) = match method {
        "unwrap" => (
            UNWRAP_RULE,
            "`unwrap()` can panic; handle the value explicitly",
        ),
        "expect" => (
            EXPECT_RULE,
            "`expect()` can panic; handle the value explicitly",
        ),
        _ => return,
    };
    if scope == CodeScope::Test && rule.test_policy == TestPolicy::SkipTests {
        return;
    }
    diagnostics.push(Diagnostic::new(
        rule.id,
        rule.severity,
        file,
        source,
        node.start_byte(),
        node.end_byte(),
        message,
    ));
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
    if matches!(
        kind,
        "line_comment"
            | "block_comment"
            | "doc_comment"
            | "inner_doc_comment_marker"
            | "outer_doc_comment_marker"
            | "shebang"
    ) {
        return Ok(());
    }

    if node.is_named()
        && let Some(literal) = rust_literal_kind(kind)
    {
        let text = node_text(node, source)?;
        let literal = refine_literal(literal, text);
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
            TokenKind::Symbol
        } else if matches!(
            kind,
            "identifier"
                | "type_identifier"
                | "field_identifier"
                | "shorthand_field_identifier"
                | "metavariable"
                | "lifetime"
        ) {
            TokenKind::Identifier
        } else if matches!(
            kind,
            "empty_statement"
                | "fragment_specifier"
                | "never_type"
                | "remaining_field_pattern"
                | "unit_expression"
                | "unit_type"
                | "crate"
                | "mutable_specifier"
                | "primitive_type"
                | "self"
                | "super"
        ) {
            TokenKind::Symbol
        } else {
            return Err(format!(
                "unsupported Rust token node `{kind}` at byte {}",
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
        .map_err(|error| format!("cannot read Rust token text: {error}"))
}

fn rust_literal_kind(kind: &str) -> Option<LiteralKind> {
    match kind {
        "integer_literal" | "float_literal" => Some(LiteralKind::Number),
        "boolean_literal" => Some(LiteralKind::Bool),
        "char_literal" => Some(LiteralKind::Character),
        "string_literal" | "raw_string_literal" => Some(LiteralKind::String),
        _ => None,
    }
}

fn refine_literal(kind: LiteralKind, text: &str) -> LiteralKind {
    match kind {
        LiteralKind::Character | LiteralKind::String
            if text.starts_with("b\"") || text.starts_with("br") || text.starts_with("b'") =>
        {
            LiteralKind::Byte
        }
        other => other,
    }
}

pub(crate) fn node_has_test_only_attribute(node: Node<'_>, source: &str) -> bool {
    let mut previous = node.prev_named_sibling();
    while let Some(sibling) = previous {
        match sibling.kind() {
            "attribute_item" => {
                if attribute_item_is_test_only(sibling, source) {
                    return true;
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        previous = sibling.prev_named_sibling();
    }

    if matches!(
        node.kind(),
        "match_arm" | "field_initializer" | "shorthand_field_initializer"
    ) && has_test_attribute_child(node, source)
    {
        return true;
    }

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "inner_attribute_item" => {
                if attribute_item_is_test_only(child, source) {
                    return true;
                }
            }
            "shebang" | "line_comment" | "block_comment" => {}
            _ => break,
        }
    }
    false
}

fn has_test_attribute_child(node: Node<'_>, source: &str) -> bool {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "attribute_item" | "inner_attribute_item" => {
                if attribute_item_is_test_only(child, source) {
                    return true;
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
    }
    false
}

pub(crate) fn attribute_item_path(item: Node<'_>, source: &str) -> Option<String> {
    let attribute = item.named_child(0)?;
    if attribute.kind() != "attribute" {
        return None;
    }
    let path = attribute.named_child(0)?;
    let text = path.utf8_text(source.as_bytes()).ok()?;
    Some(text.chars().filter(|ch| !ch.is_whitespace()).collect())
}

fn attribute_item_is_test_only(item: Node<'_>, source: &str) -> bool {
    let Some(path) = attribute_item_path(item, source) else {
        return false;
    };
    if path == "test" || path.ends_with("::test") {
        return true;
    }
    if path != "cfg" {
        return false;
    }
    let Some(attribute) = item.named_child(0) else {
        return false;
    };
    let Some(arguments) = attribute.child_by_field_name("arguments") else {
        return false;
    };
    let Ok(text) = arguments.utf8_text(source.as_bytes()) else {
        return false;
    };
    cfg_arguments_require_test(text)
}

#[derive(Clone, Copy)]
struct CfgPredicate {
    requires_test: bool,
    requires_not_test: bool,
}

impl CfgPredicate {
    const UNKNOWN: Self = Self {
        requires_test: false,
        requires_not_test: false,
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CfgToken {
    Identifier(String),
    String,
    Open,
    Close,
    Comma,
    Equals,
}

fn cfg_arguments_require_test(text: &str) -> bool {
    let Some(tokens) = tokenize_cfg(text) else {
        return false;
    };
    let mut parser = CfgParser {
        tokens: &tokens,
        index: 0,
    };
    parser.require_test_only().unwrap_or(false)
}

struct CfgParser<'a> {
    tokens: &'a [CfgToken],
    index: usize,
}

impl CfgParser<'_> {
    fn require_test_only(&mut self) -> Option<bool> {
        if !self.consume(&CfgToken::Open) {
            return None;
        }
        let predicate = self.predicate()?;
        if !self.consume(&CfgToken::Close) || self.index != self.tokens.len() {
            return None;
        }
        Some(predicate.requires_test)
    }

    fn predicate(&mut self) -> Option<CfgPredicate> {
        let name = match self.tokens.get(self.index)? {
            CfgToken::Identifier(name) => name.clone(),
            _ => return None,
        };
        self.index += 1;

        if self.peek_is(&CfgToken::Open) {
            if !matches!(name.as_str(), "all" | "any" | "not") {
                return None;
            }
            self.index += 1;
            if self.consume(&CfgToken::Close) {
                return Some(CfgPredicate::UNKNOWN);
            }
            let mut arguments = Vec::new();
            loop {
                arguments.push(self.predicate()?);
                if self.consume(&CfgToken::Comma) {
                    if self.consume(&CfgToken::Close) {
                        break;
                    }
                    continue;
                }
                if self.consume(&CfgToken::Close) {
                    break;
                }
                return None;
            }
            return match name.as_str() {
                "all" => Some(CfgPredicate {
                    requires_test: arguments.iter().any(|argument| argument.requires_test),
                    requires_not_test: arguments.iter().any(|argument| argument.requires_not_test),
                }),
                "any" => Some(CfgPredicate {
                    requires_test: arguments.iter().all(|argument| argument.requires_test),
                    requires_not_test: arguments.iter().all(|argument| argument.requires_not_test),
                }),
                "not" => {
                    let argument = arguments.first().copied()?;
                    if arguments.len() != 1 {
                        return None;
                    }
                    Some(CfgPredicate {
                        requires_test: argument.requires_not_test,
                        requires_not_test: argument.requires_test,
                    })
                }
                _ => None,
            };
        }

        if self.consume(&CfgToken::Equals) {
            match self.tokens.get(self.index)? {
                CfgToken::Identifier(_) | CfgToken::String => self.index += 1,
                _ => return None,
            }
            return Some(CfgPredicate::UNKNOWN);
        }

        Some(CfgPredicate {
            requires_test: name == "test",
            requires_not_test: false,
        })
    }

    fn consume(&mut self, token: &CfgToken) -> bool {
        if self.tokens.get(self.index) == Some(token) {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn peek_is(&self, token: &CfgToken) -> bool {
        self.tokens.get(self.index) == Some(token)
    }
}

fn tokenize_cfg(text: &str) -> Option<Vec<CfgToken>> {
    let mut tokens = Vec::new();
    let mut characters = text.chars().peekable();
    while let Some(&character) = characters.peek() {
        if character.is_whitespace() {
            characters.next();
            continue;
        }
        match character {
            '(' => {
                characters.next();
                tokens.push(CfgToken::Open);
            }
            ')' => {
                characters.next();
                tokens.push(CfgToken::Close);
            }
            ',' => {
                characters.next();
                tokens.push(CfgToken::Comma);
            }
            '=' => {
                characters.next();
                tokens.push(CfgToken::Equals);
            }
            '"' => {
                characters.next();
                consume_quoted(&mut characters)?;
                tokens.push(CfgToken::String);
            }
            character if character.is_alphanumeric() || matches!(character, '_' | ':' | '-') => {
                let mut identifier = String::new();
                while let Some(&next) = characters.peek() {
                    if next.is_alphanumeric() || matches!(next, '_' | ':' | '-') {
                        identifier.push(next);
                        characters.next();
                    } else {
                        break;
                    }
                }
                tokens.push(CfgToken::Identifier(identifier));
            }
            _ => return None,
        }
    }
    Some(tokens)
}

fn consume_quoted(characters: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<()> {
    let mut escaped = false;
    for character in characters.by_ref() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            continue;
        }
        if character == '"' {
            return Some(());
        }
    }
    None
}
