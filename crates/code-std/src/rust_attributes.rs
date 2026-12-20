use tree_sitter::Node;

use crate::text::unquote_string;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LintSuppressionKind {
    Allow,
    Expect,
}

impl LintSuppressionKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Expect => "expect",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LintSuppression {
    pub(crate) kind: LintSuppressionKind,
    pub(crate) has_reason: bool,
}

pub(crate) fn lint_suppression(item: Node<'_>, source: &str) -> Option<LintSuppression> {
    let attribute = attribute_node(item)?;
    let path = attribute_path(attribute, source)?;
    if path.len() != 1 {
        return None;
    }
    let kind = match path[0].as_str() {
        "allow" => LintSuppressionKind::Allow,
        "expect" => LintSuppressionKind::Expect,
        _ => return None,
    };
    let has_reason = attribute
        .child_by_field_name("arguments")
        .is_some_and(|arguments| reason_argument_present(arguments, source));
    Some(LintSuppression { kind, has_reason })
}

pub(crate) fn is_test_only(node: Node<'_>, source: &str) -> bool {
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

pub(crate) fn path_override(node: Node<'_>, source: &str) -> Option<String> {
    let mut result = None;
    let mut previous = node.prev_named_sibling();
    while let Some(sibling) = previous {
        match sibling.kind() {
            "attribute_item" => {
                if let Some(value) = path_attribute_value(sibling, source) {
                    result = Some(value);
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        previous = sibling.prev_named_sibling();
    }
    result
}

fn path_attribute_value(item: Node<'_>, source: &str) -> Option<String> {
    let attribute = attribute_node(item)?;
    let path = attribute_path(attribute, source)?;
    if path.len() != 1 || path[0] != "path" {
        return None;
    }
    let value = attribute.child_by_field_name("value")?;
    let text = value.utf8_text(source.as_bytes()).ok()?;
    unquote_string(text)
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

fn attribute_item_is_test_only(item: Node<'_>, source: &str) -> bool {
    let Some(attribute) = attribute_node(item) else {
        return false;
    };
    let Some(path) = attribute_path(attribute, source) else {
        return false;
    };
    if path.last().is_some_and(|segment| segment == "test") {
        return true;
    }
    if path.len() != 1 || path[0] != "cfg" {
        return false;
    }
    let Some(arguments) = attribute.child_by_field_name("arguments") else {
        return false;
    };
    cfg_arguments_require_test(arguments, source)
}

fn attribute_node(item: Node<'_>) -> Option<Node<'_>> {
    let attribute = item.named_child(0)?;
    (attribute.kind() == "attribute").then_some(attribute)
}

fn attribute_path(attribute: Node<'_>, source: &str) -> Option<Vec<String>> {
    let path = attribute.named_child(0)?;
    let mut segments = Vec::new();
    collect_path_segments(path, source, &mut segments)?;
    Some(segments)
}

fn collect_path_segments(node: Node<'_>, source: &str, segments: &mut Vec<String>) -> Option<()> {
    match node.kind() {
        "identifier" | "crate" | "self" | "super" => {
            let text = node.utf8_text(source.as_bytes()).ok()?;
            segments.push(text.to_owned());
            Some(())
        }
        "scoped_identifier" => {
            if let Some(path) = node.child_by_field_name("path") {
                collect_path_segments(path, source, segments)?;
            }
            let name = node.child_by_field_name("name")?;
            collect_path_segments(name, source, segments)
        }
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AttributeToken {
    Identifier(String),
    String { non_empty: bool },
    Group(Vec<AttributeToken>),
    Punctuation(String),
    Other,
}

fn group_tokens(group: Node<'_>, source: &str) -> Vec<AttributeToken> {
    let mut tokens = Vec::new();
    let mut cursor = group.walk();
    for child in group.children(&mut cursor) {
        if child.start_byte() == group.start_byte() || child.end_byte() == group.end_byte() {
            continue;
        }
        match child.kind() {
            "line_comment" | "block_comment" => {}
            "token_tree" => tokens.push(AttributeToken::Group(group_tokens(child, source))),
            "identifier" | "crate" | "self" | "super" | "mutable_specifier" | "primitive_type" => {
                match child.utf8_text(source.as_bytes()) {
                    Ok(text) => tokens.push(AttributeToken::Identifier(text.to_owned())),
                    Err(_) => tokens.push(AttributeToken::Other),
                }
            }
            "string_literal" | "raw_string_literal" => {
                tokens.push(string_token(child, source));
            }
            _ if child.is_named() => tokens.push(AttributeToken::Other),
            kind => tokens.push(AttributeToken::Punctuation(kind.to_owned())),
        }
    }
    tokens
}

fn string_token(node: Node<'_>, source: &str) -> AttributeToken {
    let Ok(text) = node.utf8_text(source.as_bytes()) else {
        return AttributeToken::Other;
    };
    let content = if node.kind() == "raw_string_literal" {
        let Some(open) = text.find('"') else {
            return AttributeToken::Other;
        };
        let Some(close) = text.rfind('"') else {
            return AttributeToken::Other;
        };
        if close <= open {
            return AttributeToken::Other;
        }
        &text[open + 1..close]
    } else {
        let Some(inner) = text
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
        else {
            return AttributeToken::Other;
        };
        inner
    };
    AttributeToken::String {
        non_empty: !content.trim().is_empty(),
    }
}

fn reason_argument_present(arguments: Node<'_>, source: &str) -> bool {
    let tokens = group_tokens(arguments, source);
    let mut start = 0usize;
    for index in 0..=tokens.len() {
        let at_end = index == tokens.len();
        let is_comma = matches!(
            tokens.get(index),
            Some(AttributeToken::Punctuation(token)) if token == ","
        );
        if !at_end && !is_comma {
            continue;
        }
        let part = &tokens[start..index];
        if matches!(
            part,
            [
                AttributeToken::Identifier(name),
                AttributeToken::Punctuation(equals),
                AttributeToken::String { non_empty: true },
            ] if name == "reason" && equals == "="
        ) {
            return true;
        }
        start = index + 1;
    }
    false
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

fn cfg_arguments_require_test(arguments: Node<'_>, source: &str) -> bool {
    let tokens = group_tokens(arguments, source);
    let mut parser = CfgParser {
        tokens: &tokens,
        index: 0,
    };
    parser.require_test_only().unwrap_or(false)
}

struct CfgParser<'a> {
    tokens: &'a [AttributeToken],
    index: usize,
}

impl<'a> CfgParser<'a> {
    fn require_test_only(&mut self) -> Option<bool> {
        let predicate = self.predicate()?;
        if self.index != self.tokens.len() {
            return None;
        }
        Some(predicate.requires_test)
    }

    fn predicate(&mut self) -> Option<CfgPredicate> {
        let name = match self.tokens.get(self.index)? {
            AttributeToken::Identifier(name) => name.clone(),
            _ => return None,
        };
        self.index += 1;

        if let Some(arguments) = self.group_argument() {
            if !matches!(name.as_str(), "all" | "any" | "not") {
                return None;
            }
            self.index += 1;
            let arguments = parse_predicate_arguments(arguments)?;
            if arguments.is_empty() {
                return Some(CfgPredicate::UNKNOWN);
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

        if self.consume_punctuation("=") {
            match self.tokens.get(self.index)? {
                AttributeToken::Identifier(_) | AttributeToken::String { .. } => self.index += 1,
                _ => return None,
            }
            return Some(CfgPredicate::UNKNOWN);
        }

        Some(CfgPredicate {
            requires_test: name == "test",
            requires_not_test: false,
        })
    }

    fn group_argument(&self) -> Option<&'a [AttributeToken]> {
        let tokens: &'a [AttributeToken] = self.tokens;
        match tokens.get(self.index) {
            Some(AttributeToken::Group(arguments)) => Some(arguments.as_slice()),
            _ => None,
        }
    }

    fn consume_punctuation(&mut self, punctuation: &str) -> bool {
        if matches!(
            self.tokens.get(self.index),
            Some(AttributeToken::Punctuation(token)) if token == punctuation
        ) {
            self.index += 1;
            true
        } else {
            false
        }
    }
}

fn parse_predicate_arguments(tokens: &[AttributeToken]) -> Option<Vec<CfgPredicate>> {
    if tokens.is_empty() {
        return Some(Vec::new());
    }
    let mut parser = CfgParser { tokens, index: 0 };
    let mut arguments = Vec::new();
    loop {
        arguments.push(parser.predicate()?);
        if parser.consume_punctuation(",") {
            if parser.index == tokens.len() {
                break;
            }
            continue;
        }
        if parser.index == tokens.len() {
            break;
        }
        return None;
    }
    Some(arguments)
}

#[cfg(test)]
mod tests {
    use tree_sitter::{Node, Tree};

    use super::*;

    fn parse(source: &str) -> Tree {
        crate::lang::rust::parse(source).expect("parse Rust source")
    }

    fn find_node<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
        if node.kind() == kind {
            return Some(node);
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if let Some(found) = find_node(child, kind) {
                return Some(found);
            }
        }
        None
    }

    fn function_is_test_only(attributes: &str) -> bool {
        let source = format!("{attributes}\nfn sample() {{}}\n");
        let tree = parse(&source);
        let function = find_node(tree.root_node(), "function_item").expect("function node");
        is_test_only(function, &source)
    }

    #[test]
    fn cfg_predicate_requires_test_only_when_every_branch_requires_test() {
        assert!(function_is_test_only("#[cfg(test)]"));
        assert!(function_is_test_only("#[cfg(all(test, unix))]"));
        assert!(function_is_test_only(
            "#[cfg(all(test, /* platform */ unix))]"
        ));
        assert!(function_is_test_only("#[cfg(any(test, all(test, unix)))]"));
        assert!(!function_is_test_only("#[cfg(not(test))]"));
        assert!(!function_is_test_only("#[cfg(any(test, unix))]"));
        assert!(!function_is_test_only("#[cfg(feature = \"x\")]"));
        assert!(!function_is_test_only("#[cfg(test, unix)]"));
        assert!(!function_is_test_only("#[cfg(other(test))]"));
        assert!(!function_is_test_only("#[cfg(not())]"));
    }

    #[test]
    fn test_markers_cover_plain_and_scoped_test_attributes() {
        assert!(function_is_test_only("#[test]"));
        assert!(function_is_test_only("#[tokio::test]"));
        assert!(!function_is_test_only("#[ignore]"));
    }

    #[test]
    fn inner_file_attribute_marks_root_as_test_only() {
        let source = "#![cfg(test)]\nfn sample() {}\n";
        let tree = parse(source);
        assert!(is_test_only(tree.root_node(), source));
    }

    #[test]
    fn lint_suppression_reports_kind_and_reason() {
        let source = "#[allow(dead_code)]\nfn sample() {}\n";
        let tree = parse(source);
        let item = find_node(tree.root_node(), "attribute_item").expect("attribute node");
        assert_eq!(
            lint_suppression(item, source),
            Some(LintSuppression {
                kind: LintSuppressionKind::Allow,
                has_reason: false,
            })
        );
        assert!(!is_test_only(item, source));
    }

    #[test]
    fn lint_suppression_accepts_nested_arguments_and_raw_strings() {
        let source = "#[expect(clippy::all, reason = r\"kept\")]\nfn sample() {}\n";
        let tree = parse(source);
        let item = find_node(tree.root_node(), "attribute_item").expect("attribute node");
        assert_eq!(
            lint_suppression(item, source),
            Some(LintSuppression {
                kind: LintSuppressionKind::Expect,
                has_reason: true,
            })
        );
    }

    #[test]
    fn lint_suppression_rejects_empty_reason() {
        let source = "#[allow(dead_code, reason = \"  \")]\nfn sample() {}\n";
        let tree = parse(source);
        let item = find_node(tree.root_node(), "attribute_item").expect("attribute node");
        assert_eq!(
            lint_suppression(item, source),
            Some(LintSuppression {
                kind: LintSuppressionKind::Allow,
                has_reason: false,
            })
        );
    }

    #[test]
    fn cfg_attribute_is_not_a_lint_suppression() {
        let source = "#[cfg(test)]\nfn sample() {}\n";
        let tree = parse(source);
        let item = find_node(tree.root_node(), "attribute_item").expect("attribute node");
        assert_eq!(lint_suppression(item, source), None);
    }

    #[test]
    fn path_override_reads_preceding_path_attribute() {
        let source = "#[cfg(test)]\n#[path = \"alt.rs\"]\nmod alt;\n";
        let tree = parse(source);
        let module = find_node(tree.root_node(), "mod_item").expect("module node");
        assert_eq!(path_override(module, source), Some("alt.rs".to_owned()));
    }

    #[test]
    fn missing_path_attribute_returns_none() {
        let source = "mod alt;\n";
        let tree = parse(source);
        let module = find_node(tree.root_node(), "mod_item").expect("module node");
        assert_eq!(path_override(module, source), None);
    }
}
