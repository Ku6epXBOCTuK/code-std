use std::collections::BTreeSet;

use crate::token::Token;

use super::{CloneInput, CloneKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Occurrence {
    stream: usize,
    token_start: usize,
    token_end: usize,
}

impl Occurrence {
    pub(super) fn new(stream: usize, token_start: usize, token_end: usize) -> Self {
        Self {
            stream,
            token_start,
            token_end,
        }
    }

    pub(super) fn len(self) -> usize {
        self.token_end - self.token_start
    }

    pub(super) fn stream(self) -> usize {
        self.stream
    }

    pub(super) fn tokens<'a>(self, files: &'a [CloneInput<'_>]) -> &'a [Token] {
        &files[self.stream].tokens[self.token_start..self.token_end]
    }

    pub(super) fn file_tokens<'a>(self, files: &'a [CloneInput<'_>]) -> &'a [Token] {
        files[self.stream].tokens
    }

    pub(super) fn byte_range(self, files: &[CloneInput<'_>]) -> (usize, usize) {
        let tokens = self.tokens(files);
        (tokens[0].start_byte, tokens[tokens.len() - 1].end_byte)
    }

    pub(super) fn overlaps(self, other: Self) -> bool {
        self.stream == other.stream
            && self.token_start < other.token_end
            && other.token_start < self.token_end
    }

    pub(super) fn contains(self, other: Self) -> bool {
        self.stream == other.stream
            && self.token_start <= other.token_start
            && self.token_end >= other.token_end
    }
}

pub(super) struct ClassCandidate {
    kind: CloneKind,
    occurrences: Vec<Occurrence>,
}

impl ClassCandidate {
    pub(super) fn new(kind: CloneKind, occurrences: Vec<Occurrence>) -> Option<Self> {
        let distinct: BTreeSet<Occurrence> = occurrences.iter().copied().collect();
        if distinct.len() < 2 {
            return None;
        }
        Some(Self { kind, occurrences })
    }

    pub(super) fn kind(&self) -> CloneKind {
        self.kind
    }

    pub(super) fn occurrences(&self) -> &[Occurrence] {
        &self.occurrences
    }

    pub(super) fn total_tokens(&self) -> usize {
        self.occurrences
            .iter()
            .map(|occurrence| occurrence.len())
            .sum()
    }

    pub(super) fn into_parts(self) -> (CloneKind, Vec<Occurrence>) {
        (self.kind, self.occurrences)
    }
}
