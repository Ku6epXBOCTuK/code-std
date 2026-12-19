use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::diagnostic::{Finding, FindingKind, LineIndex, Location, Range};
use crate::fingerprint;
use crate::rule::RuleMeta;
use crate::token::{Token, TokenKind};

const K_GRAM: usize = 16;
const MAX_GAP_TOKENS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SimilarityPercent(u8);

impl SimilarityPercent {
    pub(crate) const fn new(value: u8) -> Self {
        assert!(
            value >= 1 && value <= 100,
            "similarity percent must be between 1 and 100"
        );
        Self(value)
    }

    fn allows(self, matched: usize, total: usize) -> bool {
        matched as u64 * 100 >= self.0 as u64 * total as u64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CloneThreshold {
    min_tokens: usize,
    min_similarity: SimilarityPercent,
}

impl CloneThreshold {
    pub(crate) const fn new(min_tokens: usize, min_similarity_percent: u8) -> Self {
        assert!(
            min_tokens >= K_GRAM,
            "minimum clone token count must be at least the fingerprint window"
        );
        Self {
            min_tokens,
            min_similarity: SimilarityPercent::new(min_similarity_percent),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CloneRule {
    pub(crate) meta: RuleMeta,
    pub(crate) threshold: CloneThreshold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(tag = "clone_type")]
pub(crate) enum CloneKind {
    #[serde(rename = "type_1")]
    Type1 { tokens: usize },
    #[serde(rename = "type_2")]
    Type2 { tokens: usize },
    #[serde(rename = "type_3")]
    Type3 {
        matched_tokens: usize,
        left_tokens: usize,
        right_tokens: usize,
    },
    #[serde(rename = "ast")]
    Ast { nodes: usize },
}

impl CloneKind {
    fn rank(self) -> u8 {
        match self {
            Self::Type1 { .. } => 0,
            Self::Type2 { .. } => 1,
            Self::Type3 { .. } => 2,
            Self::Ast { .. } => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CloneFinding {
    pub(crate) rule: RuleMeta,
    pub(crate) kind: CloneKind,
    pub(crate) left: Location,
    pub(crate) right: Location,
}

impl CloneFinding {
    pub(crate) fn into_finding(self, left_tokens: &[Token], right_tokens: &[Token]) -> Finding {
        let fingerprint = fingerprint::pair(
            self.rule.id,
            fingerprint::SpanAnchor {
                file: &self.left.file,
                tokens: left_tokens,
                start_byte: self.left.range.start_byte,
                end_byte: self.left.range.end_byte,
            },
            fingerprint::SpanAnchor {
                file: &self.right.file,
                tokens: right_tokens,
                start_byte: self.right.range.start_byte,
                end_byte: self.right.range.end_byte,
            },
        );
        let message = clone_message(self.kind);
        Finding {
            rule: self.rule,
            primary: self.left,
            message,
            kind: FindingKind::Clone {
                kind: self.kind,
                right: self.right,
            },
            fingerprint,
        }
    }
}

fn clone_message(kind: CloneKind) -> String {
    match kind {
        CloneKind::Type1 { tokens } => format!("type_1 clone of {tokens} tokens"),
        CloneKind::Type2 { tokens } => format!("type_2 clone of {tokens} tokens"),
        CloneKind::Type3 {
            matched_tokens,
            left_tokens,
            right_tokens,
        } => format!(
            "type_3 clone with {matched_tokens} matched tokens ({left_tokens} left, {right_tokens} right)"
        ),
        CloneKind::Ast { nodes } => format!("AST clone of {nodes} nodes"),
    }
}

pub(crate) struct CloneInput<'a> {
    pub(crate) file: &'a str,
    pub(crate) source: &'a str,
    pub(crate) tokens: &'a [Token],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpanRef {
    pub(crate) file: usize,
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CloneCandidate {
    pub(crate) kind: CloneKind,
    pub(crate) left: SpanRef,
    pub(crate) right: SpanRef,
    pub(crate) total_span: usize,
    pub(crate) matched: usize,
}

pub(crate) struct CloneFile<'a> {
    pub(crate) file: &'a str,
    pub(crate) source: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Occurrence {
    stream: usize,
    start: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Span {
    stream: usize,
    start: usize,
    end: usize,
}

impl Span {
    fn len(self) -> usize {
        self.end - self.start
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct DisjointMatch {
    left: Span,
    right: Span,
}

impl DisjointMatch {
    fn new(left: Span, right: Span) -> Option<Self> {
        if left.start >= left.end || right.start >= right.end {
            return None;
        }
        let (left, right) = if left.stream > right.stream
            || (left.stream == right.stream && left.start > right.start)
        {
            (right, left)
        } else {
            (left, right)
        };
        if left.stream == right.stream && left.end > right.start {
            return None;
        }
        Some(Self { left, right })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MatchLimit {
    Independent,
    Disjoint { offset: usize },
}

struct Candidate {
    pair: DisjointMatch,
    kind: CloneKind,
}

impl Candidate {
    fn matched_tokens(&self) -> usize {
        match self.kind {
            CloneKind::Type1 { tokens } | CloneKind::Type2 { tokens } => tokens,
            CloneKind::Type3 { matched_tokens, .. } => matched_tokens,
            CloneKind::Ast { nodes } => nodes,
        }
    }

    fn total_span(&self) -> usize {
        self.pair.left.len() + self.pair.right.len()
    }
}

pub(crate) fn detect(rule: CloneRule, files: &[CloneInput<'_>]) -> Vec<CloneFinding> {
    let mut index: BTreeMap<u64, Vec<Occurrence>> = BTreeMap::new();
    for (stream, file) in files.iter().enumerate() {
        if file.tokens.len() < K_GRAM {
            continue;
        }
        for start in 0..=file.tokens.len() - K_GRAM {
            let hash = hash_window(file.tokens, start);
            index
                .entry(hash)
                .or_default()
                .push(Occurrence { stream, start });
        }
    }

    let mut runs = BTreeSet::new();
    for occurrences in index.values() {
        for left_index in 0..occurrences.len() {
            for right_index in left_index + 1..occurrences.len() {
                let left = occurrences[left_index];
                let right = occurrences[right_index];
                let limit = if left.stream == right.stream {
                    let Some(offset) = right.start.checked_sub(left.start) else {
                        continue;
                    };
                    if offset < rule.threshold.min_tokens {
                        continue;
                    }
                    MatchLimit::Disjoint { offset }
                } else {
                    MatchLimit::Independent
                };
                let Some(run) = extend_match(files, left, right, limit) else {
                    continue;
                };
                runs.insert(run);
            }
        }
    }

    let mut candidates = Vec::new();
    for run in &runs {
        let length = run.left.len();
        if length < rule.threshold.min_tokens {
            continue;
        }
        let left = &files[run.left.stream].tokens[run.left.start..run.left.end];
        let right = &files[run.right.stream].tokens[run.right.start..run.right.end];
        let kind = if raw_equal(left, right) {
            CloneKind::Type1 { tokens: length }
        } else {
            CloneKind::Type2 { tokens: length }
        };
        candidates.push(Candidate { pair: *run, kind });
    }

    let mut groups: BTreeMap<(usize, usize), Vec<DisjointMatch>> = BTreeMap::new();
    for run in &runs {
        groups
            .entry((run.left.stream, run.right.stream))
            .or_default()
            .push(*run);
    }
    for ((left_stream, right_stream), group) in &groups {
        let same_stream = left_stream == right_stream;
        for seed in 0..group.len() {
            let seed_run = group[seed];
            let left_start = seed_run.left.start;
            let right_start = seed_run.right.start;
            let mut left_end = seed_run.left.end;
            let mut right_end = seed_run.right.end;
            let mut matched_tokens = seed_run.left.len();
            let mut current = seed;
            let mut selected = 1usize;
            while let Some((next, skip)) = chain_next(group, current, left_end, right_end) {
                let run = group[next];
                let append_left = run.left.start + skip;
                let append_right = run.right.start + skip;
                let remaining = run.left.len() - skip;
                let mut take = remaining;
                if same_stream {
                    if append_left >= right_start {
                        break;
                    }
                    take = take.min(right_start - append_left);
                }
                matched_tokens += take;
                left_end = append_left + take;
                right_end = append_right + take;
                current = next;
                selected += 1;
                if take < remaining {
                    break;
                }
            }
            if selected < 2 {
                continue;
            }
            let Some(pair) = DisjointMatch::new(
                Span {
                    stream: *left_stream,
                    start: left_start,
                    end: left_end,
                },
                Span {
                    stream: *right_stream,
                    start: right_start,
                    end: right_end,
                },
            ) else {
                continue;
            };
            let left_len = pair.left.len();
            let right_len = pair.right.len();
            if left_len < rule.threshold.min_tokens || right_len < rule.threshold.min_tokens {
                continue;
            }
            if !rule
                .threshold
                .min_similarity
                .allows(matched_tokens, left_len.max(right_len))
            {
                continue;
            }
            let left_slice = &files[pair.left.stream].tokens[pair.left.start..pair.left.end];
            let right_slice = &files[pair.right.stream].tokens[pair.right.start..pair.right.end];
            if p_equivalent(left_slice, right_slice) {
                continue;
            }
            candidates.push(Candidate {
                pair,
                kind: CloneKind::Type3 {
                    matched_tokens,
                    left_tokens: left_len,
                    right_tokens: right_len,
                },
            });
        }
    }

    let candidates = candidates
        .into_iter()
        .map(|candidate| CloneCandidate {
            kind: candidate.kind,
            left: token_span(files, candidate.pair.left),
            right: token_span(files, candidate.pair.right),
            total_span: candidate.total_span(),
            matched: candidate.matched_tokens(),
        })
        .collect();
    let clone_files: Vec<CloneFile<'_>> = files
        .iter()
        .map(|file| CloneFile {
            file: file.file,
            source: file.source,
        })
        .collect();
    emit_findings(rule.meta, candidates, &clone_files)
}

fn token_span(files: &[CloneInput<'_>], span: Span) -> SpanRef {
    let tokens = &files[span.stream].tokens;
    SpanRef {
        file: span.stream,
        start_byte: tokens[span.start].start_byte,
        end_byte: tokens[span.end - 1].end_byte,
    }
}

fn raw_equal(left: &[Token], right: &[Token]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| left.kind == right.kind && left.text == right.text)
}

fn hash_window(tokens: &[Token], start: usize) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    fn feed(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash ^= *byte as u64;
            *hash = hash.wrapping_mul(FNV_PRIME);
        }
    }

    let mut seen: BTreeMap<&str, u16> = BTreeMap::new();
    let mut hash = FNV_OFFSET;
    for token in &tokens[start..start + K_GRAM] {
        match &token.kind {
            TokenKind::Identifier => {
                let next = seen.len() as u16;
                let ordinal = *seen.entry(token.text.as_str()).or_insert(next);
                feed(&mut hash, &[0]);
                feed(&mut hash, &ordinal.to_le_bytes());
            }
            TokenKind::Literal(kind) => {
                feed(&mut hash, &[1, kind.code()]);
            }
            TokenKind::Symbol => {
                feed(&mut hash, &[2]);
                feed(&mut hash, &(token.text.len() as u64).to_le_bytes());
                feed(&mut hash, token.text.as_bytes());
            }
        }
    }
    hash
}

struct Renaming<'a> {
    forward: BTreeMap<&'a str, &'a str>,
    backward: BTreeMap<&'a str, &'a str>,
}

impl<'a> Renaming<'a> {
    fn new() -> Self {
        Self {
            forward: BTreeMap::new(),
            backward: BTreeMap::new(),
        }
    }

    fn matches(&mut self, left: &'a Token, right: &'a Token) -> bool {
        match (&left.kind, &right.kind) {
            (TokenKind::Identifier, TokenKind::Identifier) => {
                let left_text = left.text.as_str();
                let right_text = right.text.as_str();
                match (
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
                }
            }
            (TokenKind::Literal(left_kind), TokenKind::Literal(right_kind)) => {
                left_kind == right_kind
            }
            (TokenKind::Symbol, TokenKind::Symbol) => left.text == right.text,
            _ => false,
        }
    }
}

fn extend_match(
    files: &[CloneInput<'_>],
    left_anchor: Occurrence,
    right_anchor: Occurrence,
    limit: MatchLimit,
) -> Option<DisjointMatch> {
    let left = &files[left_anchor.stream].tokens;
    let right = &files[right_anchor.stream].tokens;
    let (left_start, left_end, right_start, right_end) =
        extend_raw(left, left_anchor.start, right, right_anchor.start)?;
    match limit {
        MatchLimit::Independent => DisjointMatch::new(
            Span {
                stream: left_anchor.stream,
                start: left_start,
                end: left_end,
            },
            Span {
                stream: right_anchor.stream,
                start: right_start,
                end: right_end,
            },
        ),
        MatchLimit::Disjoint { offset } => {
            let raw_len = left_end - left_start;
            let tile_start = if raw_len <= offset {
                left_start
            } else {
                let tile_index = (left_anchor.start - left_start) / offset;
                left_start + tile_index * offset
            };
            let tile_len = (left_end - tile_start).min(offset);
            DisjointMatch::new(
                Span {
                    stream: left_anchor.stream,
                    start: tile_start,
                    end: tile_start + tile_len,
                },
                Span {
                    stream: right_anchor.stream,
                    start: tile_start + offset,
                    end: tile_start + offset + tile_len,
                },
            )
        }
    }
}

fn extend_raw(
    left: &[Token],
    left_anchor: usize,
    right: &[Token],
    right_anchor: usize,
) -> Option<(usize, usize, usize, usize)> {
    let mut renaming = Renaming::new();
    let mut left_end = left_anchor;
    let mut right_end = right_anchor;
    for _ in 0..K_GRAM {
        if left_end >= left.len() || right_end >= right.len() {
            return None;
        }
        if !renaming.matches(&left[left_end], &right[right_end]) {
            return None;
        }
        left_end += 1;
        right_end += 1;
    }
    while left_end < left.len()
        && right_end < right.len()
        && renaming.matches(&left[left_end], &right[right_end])
    {
        left_end += 1;
        right_end += 1;
    }
    let mut left_start = left_anchor;
    let mut right_start = right_anchor;
    while left_start > 0
        && right_start > 0
        && renaming.matches(&left[left_start - 1], &right[right_start - 1])
    {
        left_start -= 1;
        right_start -= 1;
    }
    Some((left_start, left_end, right_start, right_end))
}

fn p_equivalent(left: &[Token], right: &[Token]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut renaming = Renaming::new();
    left.iter()
        .zip(right)
        .all(|(left, right)| renaming.matches(left, right))
}

fn chain_next(
    group: &[DisjointMatch],
    current: usize,
    left_end: usize,
    right_end: usize,
) -> Option<(usize, usize)> {
    for (index, run) in group.iter().enumerate().skip(current + 1) {
        let run_length = run.left.len();
        let skip = left_end
            .saturating_sub(run.left.start)
            .max(right_end.saturating_sub(run.right.start));
        if skip >= run_length {
            continue;
        }
        let new_left_start = run.left.start + skip;
        let new_right_start = run.right.start + skip;
        let gap = (new_left_start - left_end) + (new_right_start - right_end);
        if gap > 0 && gap <= MAX_GAP_TOKENS {
            return Some((index, skip));
        }
    }
    None
}

struct ContainmentIndex {
    coords: Vec<usize>,
    size: usize,
    max_end: Vec<usize>,
    entries: Vec<Vec<(SpanRef, SpanRef)>>,
}

impl ContainmentIndex {
    fn new(coords: Vec<usize>) -> Self {
        let size = coords.len().next_power_of_two().max(1);
        Self {
            coords,
            size,
            max_end: vec![0; size * 2],
            entries: vec![Vec::new(); size],
        }
    }

    fn contains_and_insert(&mut self, left: SpanRef, right: SpanRef) -> bool {
        let count = self
            .coords
            .partition_point(|start| *start <= left.start_byte);
        if count > 0 && self.contains_in(1, 0, self.size, count, left, right) {
            return true;
        }
        let index = self
            .coords
            .binary_search(&left.start_byte)
            .expect("candidate left start is indexed");
        self.entries[index].push((left, right));
        let mut node = self.size + index;
        while node > 0 {
            if left.end_byte > self.max_end[node] {
                self.max_end[node] = left.end_byte;
            }
            node /= 2;
        }
        false
    }

    fn contains_in(
        &self,
        node: usize,
        start: usize,
        end: usize,
        limit: usize,
        left: SpanRef,
        right: SpanRef,
    ) -> bool {
        if start >= limit || self.max_end[node] < left.end_byte {
            return false;
        }
        if end - start == 1 {
            return self.entries[start].iter().any(|(kept_left, kept_right)| {
                kept_left.end_byte >= left.end_byte
                    && kept_right.start_byte <= right.start_byte
                    && kept_right.end_byte >= right.end_byte
            });
        }
        let middle = (start + end) / 2;
        self.contains_in(node * 2, start, middle, limit, left, right)
            || self.contains_in(node * 2 + 1, middle, end, limit, left, right)
    }
}

pub(crate) fn emit_findings(
    rule: RuleMeta,
    mut candidates: Vec<CloneCandidate>,
    files: &[CloneFile<'_>],
) -> Vec<CloneFinding> {
    candidates.sort_by(|left, right| {
        right
            .total_span
            .cmp(&left.total_span)
            .then_with(|| right.matched.cmp(&left.matched))
            .then_with(|| left.kind.rank().cmp(&right.kind.rank()))
            .then_with(|| compare_spans(&left.left, &right.left, files))
            .then_with(|| compare_spans(&left.right, &right.right, files))
    });
    let mut starts_by_key: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for candidate in &candidates {
        starts_by_key
            .entry((candidate.left.file, candidate.right.file))
            .or_default()
            .push(candidate.left.start_byte);
    }
    let mut indexes: BTreeMap<(usize, usize), ContainmentIndex> = starts_by_key
        .into_iter()
        .map(|(key, mut starts)| {
            starts.sort_unstable();
            starts.dedup();
            (key, ContainmentIndex::new(starts))
        })
        .collect();
    let mut accepted: Vec<CloneCandidate> = Vec::new();
    for candidate in candidates {
        let key = (candidate.left.file, candidate.right.file);
        let index = indexes
            .get_mut(&key)
            .expect("candidate file pair has a containment index");
        if !index.contains_and_insert(candidate.left, candidate.right) {
            accepted.push(candidate);
        }
    }
    if accepted.is_empty() {
        return Vec::new();
    }
    let line_indexes: Vec<LineIndex> = files
        .iter()
        .map(|file| LineIndex::new(file.source))
        .collect();
    let mut findings: Vec<CloneFinding> = accepted
        .into_iter()
        .map(|candidate| CloneFinding {
            rule,
            kind: candidate.kind,
            left: materialize_location(files, &line_indexes, candidate.left),
            right: materialize_location(files, &line_indexes, candidate.right),
        })
        .collect();
    sort_findings(&mut findings);
    findings
}

pub(crate) fn sort_findings(findings: &mut [CloneFinding]) {
    findings.sort_by(|left, right| clone_sort_key(left).cmp(&clone_sort_key(right)));
}

fn compare_spans(left: &SpanRef, right: &SpanRef, files: &[CloneFile<'_>]) -> Ordering {
    files[left.file]
        .file
        .cmp(files[right.file].file)
        .then_with(|| left.start_byte.cmp(&right.start_byte))
        .then_with(|| left.end_byte.cmp(&right.end_byte))
}

fn materialize_location(files: &[CloneFile<'_>], indexes: &[LineIndex], span: SpanRef) -> Location {
    let file = &files[span.file];
    Location {
        file: file.file.to_owned(),
        range: Range::from_index(
            &indexes[span.file],
            file.source,
            span.start_byte,
            span.end_byte,
        ),
    }
}

fn clone_sort_key(
    finding: &CloneFinding,
) -> (&str, usize, usize, &str, usize, usize, &str, CloneKind) {
    (
        finding.left.file.as_str(),
        finding.left.range.start_byte,
        finding.left.range.end_byte,
        finding.right.file.as_str(),
        finding.right.range.start_byte,
        finding.right.range.end_byte,
        finding.rule.id,
        finding.kind,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(kind: TokenKind, labels: &[&str]) -> Vec<Token> {
        labels
            .iter()
            .enumerate()
            .map(|(index, label)| Token::new(kind.clone(), label, index, index + 1))
            .collect()
    }

    fn detect_streams(
        min_tokens: usize,
        min_similarity_percent: u8,
        streams: &[(&str, Vec<Token>)],
    ) -> Vec<CloneFinding> {
        let rule = CloneRule {
            meta: RuleMeta {
                id: "test.token-clone",
                pattern: "token-clone",
                severity: crate::diagnostic::Severity::Advisory,
                gate: None,
                test_policy: crate::rule::TestPolicy::AllCode,
            },
            threshold: CloneThreshold::new(min_tokens, min_similarity_percent),
        };
        let source_len = streams
            .iter()
            .flat_map(|(_, tokens)| tokens.iter().map(|token| token.end_byte))
            .max()
            .unwrap_or(0);
        let source = " ".repeat(source_len);
        let inputs: Vec<CloneInput<'_>> = streams
            .iter()
            .map(|(file, tokens)| CloneInput {
                file,
                source: &source,
                tokens,
            })
            .collect();
        detect(rule, &inputs)
    }

    #[test]
    fn type_2_requires_bijective_identifier_renaming() {
        let left_labels = ["a", "b", "a", "c"].repeat(5);
        let right_labels = ["x", "y", "x", "z"].repeat(5);
        let left = tokens(TokenKind::Identifier, &left_labels);
        let right = tokens(TokenKind::Identifier, &right_labels);
        let findings = detect_streams(16, 100, &[("left.rs", left), ("right.rs", right)]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, CloneKind::Type2 { tokens: 20 });

        let left_labels = ["a", "b", "a", "c"].repeat(5);
        let right_labels = ["x", "y", "x", "x"].repeat(5);
        let left = tokens(TokenKind::Identifier, &left_labels);
        let right = tokens(TokenKind::Identifier, &right_labels);
        let findings = detect_streams(16, 100, &[("left.rs", left), ("right.rs", right)]);
        assert!(findings.is_empty());
    }

    #[test]
    fn single_stream_repeated_tokens_do_not_match_themselves() {
        let repeated = ["a"].repeat(17);
        let stream = tokens(TokenKind::Symbol, &repeated);
        let findings = detect_streams(16, 80, &[("only.rs", stream)]);
        assert!(findings.is_empty());
    }

    #[test]
    fn three_occurrences_report_each_pair_once() {
        let labels: Vec<String> = (0..16).map(|index| format!("s{index}")).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let findings = detect_streams(
            16,
            80,
            &[
                ("a.rs", tokens(TokenKind::Symbol, &labels)),
                ("b.rs", tokens(TokenKind::Symbol, &labels)),
                ("c.rs", tokens(TokenKind::Symbol, &labels)),
            ],
        );
        assert_eq!(findings.len(), 3);
        let pairs: Vec<(&str, &str)> = findings
            .iter()
            .map(|finding| (finding.left.file.as_str(), finding.right.file.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [("a.rs", "b.rs"), ("a.rs", "c.rs"), ("b.rs", "c.rs")]
        );
        assert!(
            findings
                .iter()
                .all(|finding| finding.kind == CloneKind::Type1 { tokens: 16 })
        );
    }

    #[test]
    fn type_3_similarity_uses_integer_threshold_and_gap_budget() {
        let left_labels: Vec<String> = (0..40).map(|index| format!("s{index}")).collect();
        let mut right_labels: Vec<String> = (0..20).map(|index| format!("s{index}")).collect();
        right_labels.push("extra".to_owned());
        right_labels.extend((20..40).map(|index| format!("s{index}")));
        let left: Vec<&str> = left_labels.iter().map(String::as_str).collect();
        let right: Vec<&str> = right_labels.iter().map(String::as_str).collect();
        let findings = detect_streams(
            30,
            97,
            &[
                ("left.rs", tokens(TokenKind::Symbol, &left)),
                ("right.rs", tokens(TokenKind::Symbol, &right)),
            ],
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(
            findings[0].kind,
            CloneKind::Type3 {
                matched_tokens: 40,
                left_tokens: 40,
                right_tokens: 41,
            }
        );

        let findings = detect_streams(
            30,
            98,
            &[
                ("left.rs", tokens(TokenKind::Symbol, &left)),
                ("right.rs", tokens(TokenKind::Symbol, &right)),
            ],
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn contained_type_3_suffix_is_suppressed() {
        let run_a: Vec<String> = (0..16).map(|index| format!("a{index}")).collect();
        let run_b: Vec<String> = (0..16).map(|index| format!("b{index}")).collect();
        let run_c: Vec<String> = (0..16).map(|index| format!("c{index}")).collect();
        let mut left_labels = run_a;
        left_labels.push("left-gap-one".to_owned());
        left_labels.extend(run_b);
        left_labels.push("left-gap-two".to_owned());
        left_labels.extend(run_c);
        let mut right_labels: Vec<String> = (0..16).map(|index| format!("a{index}")).collect();
        right_labels.push("right-gap-one".to_owned());
        right_labels.extend((0..16).map(|index| format!("b{index}")));
        right_labels.push("right-gap-two".to_owned());
        right_labels.extend((0..16).map(|index| format!("c{index}")));
        let left: Vec<&str> = left_labels.iter().map(String::as_str).collect();
        let right: Vec<&str> = right_labels.iter().map(String::as_str).collect();
        let findings = detect_streams(
            20,
            80,
            &[
                ("left.rs", tokens(TokenKind::Symbol, &left)),
                ("right.rs", tokens(TokenKind::Symbol, &right)),
            ],
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(
            findings[0].kind,
            CloneKind::Type3 {
                matched_tokens: 48,
                left_tokens: 50,
                right_tokens: 50,
            }
        );
    }

    #[test]
    fn adjacent_copies_in_one_stream_survive_a_shared_following_prefix() {
        let mut labels: Vec<String> = (0..16).map(|index| format!("s{index}")).collect();
        labels.extend((0..16).map(|index| format!("s{index}")));
        labels.push("s0".to_owned());
        labels.push("s1".to_owned());
        labels.extend((0..14).map(|index| format!("t{index}")));
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let findings = detect_streams(16, 100, &[("one.rs", tokens(TokenKind::Symbol, &refs))]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, CloneKind::Type1 { tokens: 16 });
        assert_eq!(findings[0].left.file, "one.rs");
        assert_eq!(findings[0].right.file, "one.rs");
        assert_eq!(findings[0].left.range.start_byte, 0);
        assert_eq!(findings[0].left.range.end_byte, 16);
        assert_eq!(findings[0].right.range.start_byte, 16);
        assert_eq!(findings[0].right.range.end_byte, 32);
    }

    #[test]
    fn adjacent_renamed_copies_in_one_stream_are_reported() {
        let mut entries: Vec<(TokenKind, String)> = Vec::new();
        for prefix in ["a", "b"] {
            entries.push((TokenKind::Symbol, "pub".to_owned()));
            entries.push((TokenKind::Symbol, "fn".to_owned()));
            entries
                .extend((0..14).map(|index| (TokenKind::Identifier, format!("{prefix}{index}"))));
        }
        entries.push((TokenKind::Symbol, "pub".to_owned()));
        entries.push((TokenKind::Symbol, "fn".to_owned()));
        entries.extend((0..14).map(|index| (TokenKind::Symbol, format!("g{index}"))));
        let combined = entries
            .into_iter()
            .enumerate()
            .map(|(index, (kind, text))| Token::new(kind, &text, index, index + 1))
            .collect();
        let findings = detect_streams(16, 100, &[("one.rs", combined)]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, CloneKind::Type2 { tokens: 16 });
        assert_eq!(findings[0].left.range.start_byte, 0);
        assert_eq!(findings[0].left.range.end_byte, 16);
        assert_eq!(findings[0].right.range.start_byte, 16);
        assert_eq!(findings[0].right.range.end_byte, 32);
    }

    #[test]
    fn adjacent_type_3_copies_stop_at_the_disjoint_boundary() {
        let mut labels: Vec<String> = (0..40).map(|index| format!("s{index}")).collect();
        labels.extend((0..20).map(|index| format!("s{index}")));
        labels.push("extra".to_owned());
        labels.extend((20..40).map(|index| format!("s{index}")));
        labels.push("s0".to_owned());
        labels.push("s1".to_owned());
        labels.extend((0..14).map(|index| format!("g{index}")));
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let findings = detect_streams(30, 80, &[("one.rs", tokens(TokenKind::Symbol, &refs))]);
        assert_eq!(findings.len(), 1);
        assert_eq!(
            findings[0].kind,
            CloneKind::Type3 {
                matched_tokens: 40,
                left_tokens: 40,
                right_tokens: 41,
            }
        );
        assert_eq!(findings[0].left.range.start_byte, 0);
        assert_eq!(findings[0].left.range.end_byte, 40);
        assert_eq!(findings[0].right.range.start_byte, 40);
        assert_eq!(findings[0].right.range.end_byte, 81);
    }

    #[test]
    fn three_adjacent_copies_report_each_pair_once() {
        let mut labels = Vec::new();
        for _ in 0..3 {
            labels.extend((0..16).map(|index| format!("s{index}")));
        }
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let findings = detect_streams(16, 100, &[("one.rs", tokens(TokenKind::Symbol, &refs))]);
        assert_eq!(findings.len(), 3);
        let pairs: Vec<(usize, usize)> = findings
            .iter()
            .map(|finding| {
                assert!(finding.left.range.end_byte <= finding.right.range.start_byte);
                (
                    finding.left.range.start_byte,
                    finding.right.range.start_byte,
                )
            })
            .collect();
        assert_eq!(pairs, [(0, 16), (0, 32), (16, 32)]);
        assert!(
            findings
                .iter()
                .all(|finding| finding.kind == CloneKind::Type1 { tokens: 16 })
        );
    }
}
