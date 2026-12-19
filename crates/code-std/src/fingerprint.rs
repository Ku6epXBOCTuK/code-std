use sha2::{Digest, Sha256};

use crate::token::{Token, TokenKind};

const DOMAIN: &[u8] = b"code-std/finding/v1";

fn feed_bytes(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn start(rule_id: &str, tag: &[u8]) -> Sha256 {
    let mut hasher = Sha256::new();
    feed_bytes(&mut hasher, DOMAIN);
    feed_bytes(&mut hasher, tag);
    feed_bytes(&mut hasher, rule_id.as_bytes());
    hasher
}

fn tokens_in_range(tokens: &[Token], start_byte: usize, end_byte: usize) -> &[Token] {
    let first = tokens.partition_point(|token| token.end_byte <= start_byte);
    let last = first + tokens[first..].partition_point(|token| token.start_byte < end_byte);
    &tokens[first..last]
}

fn feed_tokens(hasher: &mut Sha256, tokens: &[Token], start_byte: usize, end_byte: usize) {
    let selected = tokens_in_range(tokens, start_byte, end_byte);
    let count = selected.len() as u64;
    hasher.update(count.to_le_bytes());
    for token in selected {
        match &token.kind {
            TokenKind::Identifier => {
                hasher.update(b"i");
                feed_bytes(hasher, token.text.as_bytes());
            }
            TokenKind::Literal(kind) => {
                hasher.update([b'l', kind.code()]);
                feed_bytes(hasher, token.text.as_bytes());
            }
            TokenKind::Symbol => {
                hasher.update(b"s");
                feed_bytes(hasher, token.text.as_bytes());
            }
        }
    }
}

fn finish(hasher: Sha256) -> String {
    format!("{:x}", hasher.finalize())
}

pub(crate) fn file(rule_id: &str, file: &str) -> String {
    let mut hasher = start(rule_id, b"file");
    feed_bytes(&mut hasher, file.as_bytes());
    finish(hasher)
}

pub(crate) fn span(
    rule_id: &str,
    file: &str,
    tokens: &[Token],
    start_byte: usize,
    end_byte: usize,
) -> String {
    let mut hasher = start(rule_id, b"span");
    feed_bytes(&mut hasher, file.as_bytes());
    feed_tokens(&mut hasher, tokens, start_byte, end_byte);
    finish(hasher)
}

pub(crate) struct SpanAnchor<'a> {
    pub(crate) file: &'a str,
    pub(crate) tokens: &'a [Token],
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
}

pub(crate) fn pair(rule_id: &str, left: SpanAnchor<'_>, right: SpanAnchor<'_>) -> String {
    let mut hasher = start(rule_id, b"pair");
    feed_bytes(&mut hasher, left.file.as_bytes());
    feed_tokens(&mut hasher, left.tokens, left.start_byte, left.end_byte);
    feed_bytes(&mut hasher, right.file.as_bytes());
    feed_tokens(&mut hasher, right.tokens, right.start_byte, right.end_byte);
    finish(hasher)
}
