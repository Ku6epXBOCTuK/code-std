#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum LiteralKind {
    Number,
    String,
    Character,
    Byte,
    Bool,
    Null,
    Undefined,
    Regex,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TokenKind {
    Identifier,
    Literal(LiteralKind),
    Symbol,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) kind: TokenKind,
    pub(crate) text: String,
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
}

impl Token {
    pub(crate) fn new(kind: TokenKind, text: &str, start_byte: usize, end_byte: usize) -> Self {
        Self {
            kind,
            text: text.to_owned(),
            start_byte,
            end_byte,
        }
    }
}
