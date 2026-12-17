use serde::Serialize;
use tree_sitter::{Node, Parser, Tree};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rule {
    pub(crate) id: &'static str,
    pub(crate) pattern: &'static str,
    pub(crate) severity: Severity,
    pub(crate) gate: Option<GatePolicy>,
}

const UNWRAP_RULE: Rule = Rule {
    id: "rust.unwrap",
    pattern: "unwrap",
    severity: Severity::Advisory,
    gate: None,
};

const EXPECT_RULE: Rule = Rule {
    id: "rust.expect",
    pattern: "expect",
    severity: Severity::Advisory,
    gate: None,
};

pub(crate) const RULES: [Rule; 2] = [EXPECT_RULE, UNWRAP_RULE];

fn parse(source: &str) -> Result<Tree, String> {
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

pub(crate) fn analyze(file: &str, source: &str) -> Result<Vec<Diagnostic>, String> {
    let tree = parse(source)?;

    let mut diagnostics = Vec::new();
    visit(tree.root_node(), file, source, false, &mut diagnostics);
    Ok(diagnostics)
}

fn visit(
    node: Node<'_>,
    file: &str,
    source: &str,
    in_test: bool,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let in_test = in_test || item_is_test(node, source);

    if !in_test && node.kind() == "call_expression" {
        record_panicking_call(node, file, source, diagnostics);
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        visit(child, file, source, in_test, diagnostics);
    }
}

fn record_panicking_call(
    node: Node<'_>,
    file: &str,
    source: &str,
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

fn item_is_test(node: Node<'_>, source: &str) -> bool {
    if !matches!(node.kind(), "function_item" | "mod_item") {
        return false;
    }
    let mut previous = node.prev_named_sibling();
    while let Some(sibling) = previous {
        if sibling.kind() == "attribute_item" {
            if attribute_is_test_only(sibling, source) {
                return true;
            }
        } else if !matches!(sibling.kind(), "line_comment" | "block_comment") {
            break;
        }
        previous = sibling.prev_named_sibling();
    }
    false
}

fn attribute_is_test_only(attribute: Node<'_>, source: &str) -> bool {
    let Ok(text) = attribute.utf8_text(source.as_bytes()) else {
        return false;
    };
    let compact: String = text.chars().filter(|ch| !ch.is_whitespace()).collect();
    let Some(inner) = compact
        .strip_prefix("#[")
        .and_then(|value| value.strip_suffix(']'))
    else {
        return false;
    };
    let head = inner.split('(').next().unwrap_or(inner);
    if head == "test" || head.ends_with("::test") {
        return true;
    }
    inner.starts_with("cfg(") && has_test_identifier(attribute, source)
}

fn has_test_identifier(node: Node<'_>, source: &str) -> bool {
    if node.kind() == "identifier" && node.utf8_text(source.as_bytes()) == Ok("test") {
        return true;
    }
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|child| has_test_identifier(child, source))
}
