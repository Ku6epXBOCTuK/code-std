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

impl LiteralKind {
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Number => 0,
            Self::String => 1,
            Self::Character => 2,
            Self::Byte => 3,
            Self::Bool => 4,
            Self::Null => 5,
            Self::Undefined => 6,
            Self::Regex => 7,
        }
    }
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
