use std::collections::BTreeMap;

use crate::token::{LiteralKind, Token, TokenKind};

#[derive(Clone, Copy)]
enum TokenKey<'a> {
    Identifier(&'a str),
    Literal(LiteralKind),
    Symbol(&'a str),
}

impl<'a> TokenKey<'a> {
    fn of(token: &'a Token) -> Self {
        match &token.kind {
            TokenKind::Identifier => Self::Identifier(token.text.as_str()),
            TokenKind::Literal(kind) => Self::Literal(*kind),
            TokenKind::Symbol => Self::Symbol(token.text.as_str()),
        }
    }
}

enum NormalizedToken<'a> {
    Identifier(u32),
    Literal(LiteralKind),
    Symbol(&'a str),
}

impl NormalizedToken<'_> {
    fn encode(&self, mut sink: impl FnMut(&[u8])) {
        match self {
            Self::Identifier(ordinal) => {
                sink(&[0]);
                sink(&ordinal.to_le_bytes());
            }
            Self::Literal(kind) => sink(&[1, kind.code()]),
            Self::Symbol(text) => {
                sink(&[2]);
                sink(&(text.len() as u32).to_le_bytes());
                sink(text.as_bytes());
            }
        }
    }
}

struct NormalizedTokens<'a> {
    tokens: std::slice::Iter<'a, Token>,
    seen: BTreeMap<&'a str, u32>,
}

impl<'a> NormalizedTokens<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self {
            tokens: tokens.iter(),
            seen: BTreeMap::new(),
        }
    }
}

impl<'a> Iterator for NormalizedTokens<'a> {
    type Item = NormalizedToken<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let token = self.tokens.next()?;
        Some(match TokenKey::of(token) {
            TokenKey::Identifier(text) => {
                let next = self.seen.len() as u32;
                let ordinal = *self.seen.entry(text).or_insert(next);
                NormalizedToken::Identifier(ordinal)
            }
            TokenKey::Literal(kind) => NormalizedToken::Literal(kind),
            TokenKey::Symbol(text) => NormalizedToken::Symbol(text),
        })
    }
}

pub(super) fn normalized_key(tokens: &[Token]) -> Vec<u8> {
    let mut key = Vec::new();
    for token in NormalizedTokens::new(tokens) {
        token.encode(|bytes| key.extend_from_slice(bytes));
    }
    key
}

pub(super) fn hash_window(tokens: &[Token]) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let mut hash = FNV_OFFSET;
    for token in NormalizedTokens::new(tokens) {
        token.encode(|bytes| {
            for byte in bytes {
                hash ^= *byte as u64;
                hash = hash.wrapping_mul(FNV_PRIME);
            }
        });
    }
    hash
}

pub(super) struct Renaming<'a> {
    forward: BTreeMap<&'a str, &'a str>,
    backward: BTreeMap<&'a str, &'a str>,
}

impl<'a> Renaming<'a> {
    pub(super) fn new() -> Self {
        Self {
            forward: BTreeMap::new(),
            backward: BTreeMap::new(),
        }
    }

    pub(super) fn matches(&mut self, left: &'a Token, right: &'a Token) -> bool {
        match (TokenKey::of(left), TokenKey::of(right)) {
            (TokenKey::Identifier(left_text), TokenKey::Identifier(right_text)) => match (
                self.forward.get(left_text).copied(),
                self.backward.get(right_text).copied(),
            ) {
                (Some(mapped_right), Some(mapped_left)) => {
                    mapped_right == right_text && mapped_left == left_text
                }
                (Some(_), None) | (None, Some(_)) => false,
                (None, None) => {
                    self.forward.insert(left_text, right_text);
                    self.backward.insert(right_text, left_text);
                    true
                }
            },
            (TokenKey::Literal(left_kind), TokenKey::Literal(right_kind)) => {
                left_kind == right_kind
            }
            (TokenKey::Symbol(left_text), TokenKey::Symbol(right_text)) => left_text == right_text,
            _ => false,
        }
    }
}

pub(super) fn p_equivalent<'a>(left: &'a [Token], right: &'a [Token]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut renaming = Renaming::new();
    left.iter()
        .zip(right)
        .all(|(left, right)| renaming.matches(left, right))
}
