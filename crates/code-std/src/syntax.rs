use tree_sitter::{Node, Tree};

use crate::token::{LiteralKind, Token, TokenKind};

pub(crate) trait Syntax {
    fn language_name() -> &'static str;

    fn is_skipped(kind: &str) -> bool;

    fn literal_kind(kind: &str) -> Option<LiteralKind>;

    fn refine_literal(kind: LiteralKind, _text: &str) -> LiteralKind {
        kind
    }

    fn leaf_kind(node: Node<'_>) -> Option<TokenKind>;
}

pub(crate) fn tokens<S: Syntax>(tree: &Tree, source: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let root = tree.root_node();
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        collect_tokens::<S>(child, source, &mut tokens)?;
    }
    Ok(tokens)
}

fn collect_tokens<S: Syntax>(
    node: Node<'_>,
    source: &str,
    tokens: &mut Vec<Token>,
) -> Result<(), String> {
    let kind = node.kind();
    if S::is_skipped(kind) {
        return Ok(());
    }

    if node.is_named()
        && let Some(literal) = S::literal_kind(kind)
    {
        let text = node_text::<S>(node, source)?;
        let literal = S::refine_literal(literal, text);
        tokens.push(Token::new(
            TokenKind::Literal(literal),
            text,
            node.start_byte(),
            node.end_byte(),
        ));
        return Ok(());
    }

    if node.child_count() == 0 {
        let text = node_text::<S>(node, source)?;
        if text.is_empty() {
            return Ok(());
        }
        let Some(token_kind) = S::leaf_kind(node) else {
            return Err(unsupported_node::<S>(node));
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
        collect_tokens::<S>(child, source, tokens)?;
    }
    Ok(())
}

pub(crate) fn node_text<'a, S: Syntax>(node: Node<'_>, source: &'a str) -> Result<&'a str, String> {
    node.utf8_text(source.as_bytes())
        .map_err(|error| format!("cannot read {} token text: {error}", S::language_name()))
}

pub(crate) fn unsupported_node<S: Syntax>(node: Node<'_>) -> String {
    format!(
        "unsupported {} token node `{}` at byte {}",
        S::language_name(),
        node.kind(),
        node.start_byte()
    )
}

pub(crate) fn named_node_count<S: Syntax>(node: Node<'_>) -> usize {
    if S::is_skipped(node.kind()) {
        return 0;
    }
    let mut count = usize::from(node.is_named());
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        count += named_node_count::<S>(child);
    }
    count
}
