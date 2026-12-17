use serde::Serialize;
use tree_sitter::{Node, Parser, Tree};

use crate::context::FileRole;
use crate::diagnostic::{Diagnostic, Severity};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct GatePolicy {
    pub(crate) max_false_positives: usize,
}

impl GatePolicy {
    pub(crate) fn allows(&self, false_positives: usize) -> bool {
        false_positives <= self.max_false_positives
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TestPolicy {
    SkipTests,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rule {
    pub(crate) id: &'static str,
    pub(crate) pattern: &'static str,
    pub(crate) severity: Severity,
    pub(crate) gate: Option<GatePolicy>,
    pub(crate) test_policy: TestPolicy,
}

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
    parser
        .parse(source, None)
        .ok_or_else(|| "Rust parser returned no syntax tree".to_owned())
}

pub(crate) fn has_syntax_error(source: &str) -> Result<bool, String> {
    Ok(parse(source)?.root_node().has_error())
}

pub(crate) fn analyze(file: &str, source: &str, role: FileRole) -> Result<Vec<Diagnostic>, String> {
    let tree = parse(source)?;
    let scope = match role {
        FileRole::TestOnly => CodeScope::Test,
        FileRole::Production | FileRole::Untracked => CodeScope::Production,
    };

    let mut diagnostics = Vec::new();
    visit(tree.root_node(), file, source, scope, &mut diagnostics);
    Ok(diagnostics)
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
