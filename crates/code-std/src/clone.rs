use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::diagnostic::{CloneLocations, Finding, FindingKind, LineIndex, Location, Range};
use crate::fingerprint;
use crate::rule::RuleDefinition;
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
    min_nodes: usize,
    min_similarity: SimilarityPercent,
}

impl CloneThreshold {
    pub(crate) const fn new(
        min_tokens: usize,
        min_nodes: usize,
        min_similarity_percent: u8,
    ) -> Self {
        assert!(
            min_tokens >= K_GRAM,
            "minimum clone token count must be at least the fingerprint window"
        );
        assert!(
            min_nodes >= 1,
            "minimum clone named node count must be at least one"
        );
        Self {
            min_tokens,
            min_nodes,
            min_similarity: SimilarityPercent::new(min_similarity_percent),
        }
    }

    pub(crate) const fn min_nodes(self) -> usize {
        self.min_nodes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CloneRule {
    pub(crate) rule: &'static RuleDefinition,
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
}

impl CloneKind {
    fn rank(self) -> u8 {
        match self {
            Self::Type1 { .. } => 0,
            Self::Type2 { .. } => 1,
            Self::Type3 { .. } => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CloneFinding {
    pub(crate) rule: &'static RuleDefinition,
    pub(crate) kind: CloneKind,
    pub(crate) locations: CloneLocations,
    pub(crate) fingerprint: String,
}

impl CloneFinding {
    pub(crate) fn into_finding(self) -> Finding {
        let message = clone_message(self.kind);
        Finding {
            rule: self.rule,
            message,
            kind: FindingKind::Clone {
                kind: self.kind,
                locations: self.locations,
            },
            fingerprint: self.fingerprint,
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
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CloneUnit {
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
}

pub(crate) struct CloneInput<'a> {
    pub(crate) file: &'a str,
    pub(crate) source: &'a str,
    pub(crate) tokens: &'a [Token],
    pub(crate) units: &'a [CloneUnit],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Occurrence {
    stream: usize,
    token_start: usize,
    token_end: usize,
}

impl Occurrence {
    fn len(self) -> usize {
        self.token_end - self.token_start
    }
}

#[derive(Debug, Clone, Copy)]
struct Type3Metrics {
    matched_tokens: usize,
    right_tokens: usize,
}

struct ClassCandidate {
    kind: CloneKind,
    occurrences: Vec<Occurrence>,
    total_tokens: usize,
}

pub(crate) fn detect(rule: CloneRule, files: &[CloneInput<'_>]) -> Vec<CloneFinding> {
    let occurrences = collect_occurrences(rule, files);
    if occurrences.is_empty() {
        return Vec::new();
    }

    let mut exact_groups: BTreeMap<Vec<u8>, Vec<Occurrence>> = BTreeMap::new();
    for occurrence in &occurrences {
        let slice = occurrence_slice(files, *occurrence);
        exact_groups
            .entry(normalized_key(slice))
            .or_default()
            .push(*occurrence);
    }

    let mut candidates = Vec::new();
    let mut singletons = Vec::new();
    for group in exact_groups.into_values() {
        if group.len() < 2 {
            singletons.extend(group);
            continue;
        }
        let first = occurrence_slice(files, group[0]);
        let all_raw_equal = group
            .iter()
            .skip(1)
            .all(|occurrence| raw_equal(first, occurrence_slice(files, *occurrence)));
        let tokens = first.len();
        let kind = if all_raw_equal {
            CloneKind::Type1 { tokens }
        } else {
            CloneKind::Type2 { tokens }
        };
        let total_tokens = tokens * group.len();
        candidates.push(ClassCandidate {
            kind,
            occurrences: group,
            total_tokens,
        });
    }

    singletons.sort();
    singletons.dedup();
    candidates.extend(type3_classes(rule, files, &singletons));
    emit_findings(rule.rule, candidates, files)
}

fn collect_occurrences(rule: CloneRule, files: &[CloneInput<'_>]) -> Vec<Occurrence> {
    let mut occurrences = Vec::new();
    for (stream, file) in files.iter().enumerate() {
        for unit in file.units {
            let start = file
                .tokens
                .partition_point(|token| token.end_byte <= unit.start_byte);
            let end = start
                + file.tokens[start..].partition_point(|token| token.start_byte < unit.end_byte);
            if end - start < rule.threshold.min_tokens {
                continue;
            }
            occurrences.push(Occurrence {
                stream,
                token_start: start,
                token_end: end,
            });
        }
    }
    occurrences.sort();
    occurrences.dedup();
    occurrences
}

fn occurrence_slice<'a>(files: &'a [CloneInput<'_>], occurrence: Occurrence) -> &'a [Token] {
    &files[occurrence.stream].tokens[occurrence.token_start..occurrence.token_end]
}

fn raw_equal(left: &[Token], right: &[Token]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| left.kind == right.kind && left.text == right.text)
}

fn normalized_key(tokens: &[Token]) -> Vec<u8> {
    let mut seen: BTreeMap<&str, u32> = BTreeMap::new();
    let mut key = Vec::new();
    for token in tokens {
        match &token.kind {
            TokenKind::Identifier => {
                let next = seen.len() as u32;
                let ordinal = *seen.entry(token.text.as_str()).or_insert(next);
                key.push(0);
                key.extend_from_slice(&ordinal.to_le_bytes());
            }
            TokenKind::Literal(kind) => {
                key.push(1);
                key.push(kind.code());
            }
            TokenKind::Symbol => {
                key.push(2);
                key.extend_from_slice(&(token.text.len() as u32).to_le_bytes());
                key.extend_from_slice(token.text.as_bytes());
            }
        }
    }
    key
}

fn type3_classes(
    rule: CloneRule,
    files: &[CloneInput<'_>],
    candidates: &[Occurrence],
) -> Vec<ClassCandidate> {
    if candidates.len() < 2 {
        return Vec::new();
    }
    let mut windows: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (id, occurrence) in candidates.iter().enumerate() {
        let slice = occurrence_slice(files, *occurrence);
        for start in 0..=slice.len() - K_GRAM {
            let hash = hash_window(slice, start);
            windows.entry(hash).or_default().push(id);
        }
    }

    let mut pair_ids = BTreeSet::new();
    for bucket in windows.values() {
        if bucket.len() < 2 {
            continue;
        }
        for left_index in 0..bucket.len() {
            for right_index in left_index + 1..bucket.len() {
                let left = bucket[left_index];
                let right = bucket[right_index];
                if left == right {
                    continue;
                }
                pair_ids.insert((left.min(right), left.max(right)));
            }
        }
    }

    let mut edges: BTreeMap<(usize, usize), Type3Metrics> = BTreeMap::new();
    for (left_id, right_id) in pair_ids {
        let left = candidates[left_id];
        let right = candidates[right_id];
        if occurrences_overlap(left, right) {
            continue;
        }
        let left_slice = occurrence_slice(files, left);
        let right_slice = occurrence_slice(files, right);
        if p_equivalent(left_slice, right_slice) {
            continue;
        }
        if let Some(metrics) = type3_match(left_slice, right_slice, rule.threshold) {
            edges.insert((left_id, right_id), metrics);
        }
    }

    let mut assigned = vec![false; candidates.len()];
    let mut classes = Vec::new();
    for representative in 0..candidates.len() {
        if assigned[representative] {
            continue;
        }
        let mut members = Vec::new();
        for (member, assigned_member) in assigned.iter().enumerate().skip(representative + 1) {
            if *assigned_member {
                continue;
            }
            if let Some(metrics) = edges.get(&(representative, member)) {
                members.push((member, *metrics));
            }
        }
        if members.is_empty() {
            continue;
        }
        assigned[representative] = true;
        let representative_len = candidates[representative].len();
        let mut matched_tokens = 0usize;
        let mut right_tokens = 0usize;
        let mut occurrences = vec![candidates[representative]];
        let mut total_tokens = representative_len;
        for (member, metrics) in members {
            assigned[member] = true;
            matched_tokens += metrics.matched_tokens;
            right_tokens += metrics.right_tokens;
            let occurrence = candidates[member];
            total_tokens += occurrence.len();
            occurrences.push(occurrence);
        }
        let left_tokens = representative_len * (occurrences.len() - 1);
        classes.push(ClassCandidate {
            kind: CloneKind::Type3 {
                matched_tokens,
                left_tokens,
                right_tokens,
            },
            occurrences,
            total_tokens,
        });
    }
    classes
}

fn occurrences_overlap(left: Occurrence, right: Occurrence) -> bool {
    left.stream == right.stream
        && left.token_start < right.token_end
        && right.token_start < left.token_end
}

fn type3_match(left: &[Token], right: &[Token], threshold: CloneThreshold) -> Option<Type3Metrics> {
    if left.len() < K_GRAM || right.len() < K_GRAM {
        return None;
    }
    let mut right_windows: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for start in 0..=right.len() - K_GRAM {
        let hash = hash_window(right, start);
        right_windows.entry(hash).or_default().push(start);
    }
    let mut runs = BTreeSet::new();
    if let Some(run) = extend_prefix_run(left, right) {
        runs.insert(run);
    }
    if let Some(run) = extend_suffix_run(left, right) {
        runs.insert(run);
    }
    for left_start in 0..=left.len() - K_GRAM {
        let hash = hash_window(left, left_start);
        let Some(right_starts) = right_windows.get(&hash) else {
            continue;
        };
        for &right_start in right_starts {
            if let Some(run) = extend_bijective_run(left, left_start, right, right_start) {
                runs.insert(run);
            }
        }
    }
    if runs.is_empty() {
        return None;
    }
    let runs: Vec<Run> = runs.into_iter().collect();
    let mut best: Option<Type3Metrics> = None;
    for seed in 0..runs.len() {
        let seed_run = runs[seed];
        let mut left_end = seed_run.left_end;
        let mut right_end = seed_run.right_end;
        let mut matched_tokens = seed_run.left_end - seed_run.left_start;
        let mut selected = vec![seed_run];
        let mut current = seed;
        while let Some((next, skip)) = chain_next(&runs, current, left_end, right_end) {
            let run = runs[next];
            let append_left = run.left_start + skip;
            let append_right = run.right_start + skip;
            let remaining = (run.left_end - run.left_start) - skip;
            matched_tokens += remaining;
            selected.push(Run {
                left_start: append_left,
                left_end: append_left + remaining,
                right_start: append_right,
                right_end: append_right + remaining,
            });
            left_end = append_left + remaining;
            right_end = append_right + remaining;
            current = next;
        }
        let bijective = selected_bijection_holds(left, right, &selected);
        let allows = threshold
            .min_similarity
            .allows(matched_tokens, left.len().max(right.len()));
        if !bijective {
            continue;
        }
        if !allows {
            continue;
        }
        let metrics = Type3Metrics {
            matched_tokens,
            right_tokens: right.len(),
        };
        if best.is_none_or(|current| metrics.matched_tokens > current.matched_tokens) {
            best = Some(metrics);
        }
    }
    best
}

fn selected_bijection_holds(left: &[Token], right: &[Token], selected: &[Run]) -> bool {
    let mut renaming = Renaming::new();
    for run in selected {
        let length = run.left_end - run.left_start;
        for offset in 0..length {
            if !renaming.matches(
                &left[run.left_start + offset],
                &right[run.right_start + offset],
            ) {
                return false;
            }
        }
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Run {
    left_start: usize,
    left_end: usize,
    right_start: usize,
    right_end: usize,
}

fn extend_prefix_run(left: &[Token], right: &[Token]) -> Option<Run> {
    let mut renaming = Renaming::new();
    let mut left_end = 0usize;
    let mut right_end = 0usize;
    while left_end < left.len()
        && right_end < right.len()
        && renaming.matches(&left[left_end], &right[right_end])
    {
        left_end += 1;
        right_end += 1;
    }
    if left_end == 0 {
        return None;
    }
    Some(Run {
        left_start: 0,
        left_end,
        right_start: 0,
        right_end,
    })
}

fn extend_suffix_run(left: &[Token], right: &[Token]) -> Option<Run> {
    let mut renaming = Renaming::new();
    let mut left_start = left.len();
    let mut right_start = right.len();
    while left_start > 0
        && right_start > 0
        && renaming.matches(&left[left_start - 1], &right[right_start - 1])
    {
        left_start -= 1;
        right_start -= 1;
    }
    if left_start == left.len() {
        return None;
    }
    Some(Run {
        left_start,
        left_end: left.len(),
        right_start,
        right_end: right.len(),
    })
}

fn extend_bijective_run(
    left: &[Token],
    left_anchor: usize,
    right: &[Token],
    right_anchor: usize,
) -> Option<Run> {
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
    Some(Run {
        left_start,
        left_end,
        right_start,
        right_end,
    })
}

fn chain_next(
    runs: &[Run],
    current: usize,
    left_end: usize,
    right_end: usize,
) -> Option<(usize, usize)> {
    for (index, run) in runs.iter().enumerate().skip(current + 1) {
        let run_length = run.left_end - run.left_start;
        let skip = left_end
            .saturating_sub(run.left_start)
            .max(right_end.saturating_sub(run.right_start));
        if skip >= run_length {
            continue;
        }
        let new_left_start = run.left_start + skip;
        let new_right_start = run.right_start + skip;
        let gap = (new_left_start - left_end) + (new_right_start - right_end);
        if gap > 0 && gap <= MAX_GAP_TOKENS {
            return Some((index, skip));
        }
    }
    None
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

fn p_equivalent<'a>(left: &'a [Token], right: &'a [Token]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut renaming = Renaming::new();
    left.iter()
        .zip(right)
        .all(|(left, right)| renaming.matches(left, right))
}

fn emit_findings(
    rule: &'static RuleDefinition,
    mut candidates: Vec<ClassCandidate>,
    files: &[CloneInput<'_>],
) -> Vec<CloneFinding> {
    candidates.sort_by(|left, right| {
        right
            .total_tokens
            .cmp(&left.total_tokens)
            .then_with(|| left.kind.rank().cmp(&right.kind.rank()))
            .then_with(|| compare_occurrence_lists(&left.occurrences, &right.occurrences, files))
    });

    let mut accepted: Vec<ClassCandidate> = Vec::new();
    let mut accepted_occurrences: Vec<Occurrence> = Vec::new();
    for candidate in candidates {
        let contained = candidate.occurrences.iter().all(|occurrence| {
            accepted_occurrences.iter().any(|kept| {
                kept.stream == occurrence.stream
                    && kept.token_start <= occurrence.token_start
                    && kept.token_end >= occurrence.token_end
            })
        });
        if contained {
            continue;
        }
        accepted_occurrences.extend(candidate.occurrences.iter().copied());
        accepted.push(candidate);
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
        .filter_map(|candidate| {
            let mut occurrences = candidate.occurrences;
            occurrences.sort_by(|left, right| compare_occurrences(*left, *right, files));
            let locations: Vec<Location> = occurrences
                .iter()
                .map(|occurrence| {
                    let tokens = &files[occurrence.stream].tokens;
                    let start_byte = tokens[occurrence.token_start].start_byte;
                    let end_byte = tokens[occurrence.token_end - 1].end_byte;
                    materialize_location(files, &line_indexes, *occurrence, start_byte, end_byte)
                })
                .collect();
            let locations = CloneLocations::new(locations)?;
            let mut anchor_buffer = Vec::new();
            for occurrence in &occurrences {
                let tokens = &files[occurrence.stream].tokens;
                anchor_buffer.push(fingerprint::SpanAnchor {
                    file: files[occurrence.stream].file,
                    tokens,
                    start_byte: tokens[occurrence.token_start].start_byte,
                    end_byte: tokens[occurrence.token_end - 1].end_byte,
                });
            }
            let fingerprint = fingerprint::clone_class(rule.id(), &anchor_buffer);
            Some(CloneFinding {
                rule,
                kind: candidate.kind,
                locations,
                fingerprint,
            })
        })
        .collect();
    sort_findings(&mut findings);
    findings
}

fn compare_occurrences(left: Occurrence, right: Occurrence, files: &[CloneInput<'_>]) -> Ordering {
    files[left.stream]
        .file
        .cmp(files[right.stream].file)
        .then_with(|| left.stream.cmp(&right.stream))
        .then_with(|| {
            let left_tokens = &files[left.stream].tokens;
            let right_tokens = &files[right.stream].tokens;
            left_tokens[left.token_start]
                .start_byte
                .cmp(&right_tokens[right.token_start].start_byte)
                .then_with(|| {
                    left_tokens[left.token_end - 1]
                        .end_byte
                        .cmp(&right_tokens[right.token_end - 1].end_byte)
                })
        })
}

fn compare_occurrence_lists(
    left: &[Occurrence],
    right: &[Occurrence],
    files: &[CloneInput<'_>],
) -> Ordering {
    for (left, right) in left.iter().zip(right) {
        let ordering = compare_occurrences(*left, *right, files);
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    left.len().cmp(&right.len())
}

fn materialize_location(
    files: &[CloneInput<'_>],
    indexes: &[LineIndex],
    occurrence: Occurrence,
    start_byte: usize,
    end_byte: usize,
) -> Location {
    let file = &files[occurrence.stream];
    Location {
        file: file.file.to_owned(),
        range: Range::from_index(
            &indexes[occurrence.stream],
            file.source,
            start_byte,
            end_byte,
        ),
    }
}

fn sort_findings(findings: &mut [CloneFinding]) {
    findings.sort_by_key(clone_sort_key);
}

fn clone_sort_key(finding: &CloneFinding) -> (String, CloneKind) {
    let locations = finding
        .locations
        .as_slice()
        .iter()
        .map(|location| {
            format!(
                "{}:{}:{}",
                location.file, location.range.start_byte, location.range.end_byte
            )
        })
        .collect::<Vec<_>>()
        .join(";");
    (locations, finding.kind)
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

    fn whole_unit(tokens: &[Token]) -> Vec<CloneUnit> {
        vec![unit_for(tokens, 0, tokens.len())]
    }

    fn unit_for(tokens: &[Token], start: usize, end: usize) -> CloneUnit {
        CloneUnit {
            start_byte: tokens[start].start_byte,
            end_byte: tokens[end - 1].end_byte,
        }
    }

    fn rule(min_tokens: usize, min_nodes: usize, min_similarity_percent: u8) -> CloneRule {
        CloneRule {
            rule: &crate::rule::RUST_TOKEN_CLONE,
            threshold: CloneThreshold::new(min_tokens, min_nodes, min_similarity_percent),
        }
    }

    fn detect_prepared(
        min_tokens: usize,
        min_nodes: usize,
        min_similarity_percent: u8,
        streams: &[(&str, Vec<Token>, Vec<CloneUnit>)],
    ) -> Vec<CloneFinding> {
        let source_len = streams
            .iter()
            .flat_map(|(_, tokens, _)| tokens.iter().map(|token| token.end_byte))
            .max()
            .unwrap_or(0);
        let source = " ".repeat(source_len);
        let inputs: Vec<CloneInput<'_>> = streams
            .iter()
            .map(|(file, tokens, units)| CloneInput {
                file,
                source: &source,
                tokens,
                units,
            })
            .collect();
        detect(rule(min_tokens, min_nodes, min_similarity_percent), &inputs)
    }

    fn detect_whole(
        min_tokens: usize,
        min_nodes: usize,
        min_similarity_percent: u8,
        streams: Vec<(&str, Vec<Token>)>,
    ) -> Vec<CloneFinding> {
        let prepared: Vec<(&str, Vec<Token>, Vec<CloneUnit>)> = streams
            .into_iter()
            .map(|(file, tokens)| {
                let units = whole_unit(&tokens);
                (file, tokens, units)
            })
            .collect();
        detect_prepared(min_tokens, min_nodes, min_similarity_percent, &prepared)
    }

    #[test]
    fn type_2_requires_bijective_identifier_renaming() {
        let left = tokens(TokenKind::Identifier, &["a", "b", "a", "c"].repeat(5));
        let right = tokens(TokenKind::Identifier, &["x", "y", "x", "z"].repeat(5));
        let findings = detect_whole(16, 1, 100, vec![("left.rs", left), ("right.rs", right)]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, CloneKind::Type2 { tokens: 20 });
        assert_eq!(findings[0].locations.as_slice().len(), 2);

        let left = tokens(TokenKind::Identifier, &["a", "b", "a", "c"].repeat(5));
        let right = tokens(TokenKind::Identifier, &["x", "y", "x", "x"].repeat(5));
        let findings = detect_whole(16, 1, 100, vec![("left.rs", left), ("right.rs", right)]);
        assert!(findings.is_empty());
    }

    #[test]
    fn single_unit_does_not_match_itself() {
        let repeated = ["a"].repeat(34);
        let stream = tokens(TokenKind::Symbol, &repeated);
        let findings = detect_whole(16, 1, 80, vec![("only.rs", stream)]);
        assert!(findings.is_empty());
    }

    #[test]
    fn three_occurrences_form_one_class_with_three_locations() {
        let labels: Vec<String> = (0..16).map(|index| format!("s{index}")).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let findings = detect_whole(
            16,
            1,
            80,
            vec![
                ("a.rs", tokens(TokenKind::Symbol, &labels)),
                ("b.rs", tokens(TokenKind::Symbol, &labels)),
                ("c.rs", tokens(TokenKind::Symbol, &labels)),
            ],
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, CloneKind::Type1 { tokens: 16 });
        let files: Vec<&str> = findings[0]
            .locations
            .as_slice()
            .iter()
            .map(|location| location.file.as_str())
            .collect();
        assert_eq!(files, ["a.rs", "b.rs", "c.rs"]);
    }

    #[test]
    fn type_3_similarity_uses_integer_threshold() {
        let left_labels: Vec<String> = (0..40).map(|index| format!("s{index}")).collect();
        let mut right_labels: Vec<String> = (0..20).map(|index| format!("s{index}")).collect();
        right_labels.push("extra".to_owned());
        right_labels.extend((20..40).map(|index| format!("s{index}")));
        let left_refs: Vec<&str> = left_labels.iter().map(String::as_str).collect();
        let right_refs: Vec<&str> = right_labels.iter().map(String::as_str).collect();
        let findings = detect_whole(
            30,
            1,
            97,
            vec![
                ("left.rs", tokens(TokenKind::Symbol, &left_refs)),
                ("right.rs", tokens(TokenKind::Symbol, &right_refs)),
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

        let findings = detect_whole(
            30,
            1,
            98,
            vec![
                ("left.rs", tokens(TokenKind::Symbol, &left_refs)),
                ("right.rs", tokens(TokenKind::Symbol, &right_refs)),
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
        let left = tokens(
            TokenKind::Symbol,
            &left_labels.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        let right = tokens(
            TokenKind::Symbol,
            &right_labels.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        let findings = detect_whole(20, 1, 80, vec![("left.rs", left), ("right.rs", right)]);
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
    fn adjacent_copies_in_one_stream_are_one_class() {
        let mut labels: Vec<String> = (0..16).map(|index| format!("s{index}")).collect();
        labels.extend((0..16).map(|index| format!("s{index}")));
        labels.extend((0..14).map(|index| format!("t{index}")));
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let combined = tokens(TokenKind::Symbol, &refs);
        let units = vec![unit_for(&combined, 0, 16), unit_for(&combined, 16, 32)];
        let findings = detect_prepared(16, 1, 100, &[("one.rs", combined, units)]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, CloneKind::Type1 { tokens: 16 });
        assert_eq!(findings[0].locations.as_slice().len(), 2);
        assert_eq!(findings[0].locations.as_slice()[0].range.start_byte, 0);
        assert_eq!(findings[0].locations.as_slice()[0].range.end_byte, 16);
        assert_eq!(findings[0].locations.as_slice()[1].range.start_byte, 16);
        assert_eq!(findings[0].locations.as_slice()[1].range.end_byte, 32);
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
            .collect::<Vec<_>>();
        let units = vec![unit_for(&combined, 0, 16), unit_for(&combined, 16, 32)];
        let findings = detect_prepared(16, 1, 100, &[("one.rs", combined, units)]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, CloneKind::Type2 { tokens: 16 });
        assert_eq!(findings[0].locations.as_slice()[0].range.start_byte, 0);
        assert_eq!(findings[0].locations.as_slice()[0].range.end_byte, 16);
        assert_eq!(findings[0].locations.as_slice()[1].range.start_byte, 16);
        assert_eq!(findings[0].locations.as_slice()[1].range.end_byte, 32);
    }

    #[test]
    fn adjacent_type_3_copies_in_one_stream_are_reported() {
        let mut labels: Vec<String> = (0..40).map(|index| format!("s{index}")).collect();
        labels.extend((0..20).map(|index| format!("s{index}")));
        labels.push("extra".to_owned());
        labels.extend((20..40).map(|index| format!("s{index}")));
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let combined = tokens(TokenKind::Symbol, &refs);
        let units = vec![unit_for(&combined, 0, 40), unit_for(&combined, 40, 81)];
        let findings = detect_prepared(30, 1, 80, &[("one.rs", combined, units)]);
        assert_eq!(findings.len(), 1);
        assert_eq!(
            findings[0].kind,
            CloneKind::Type3 {
                matched_tokens: 40,
                left_tokens: 40,
                right_tokens: 41,
            }
        );
        assert_eq!(findings[0].locations.as_slice()[0].range.start_byte, 0);
        assert_eq!(findings[0].locations.as_slice()[0].range.end_byte, 40);
        assert_eq!(findings[0].locations.as_slice()[1].range.start_byte, 40);
        assert_eq!(findings[0].locations.as_slice()[1].range.end_byte, 81);
    }

    #[test]
    fn three_adjacent_copies_form_one_class_with_three_locations() {
        let mut labels = Vec::new();
        for _ in 0..3 {
            labels.extend((0..16).map(|index| format!("s{index}")));
        }
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let combined = tokens(TokenKind::Symbol, &refs);
        let units = vec![
            unit_for(&combined, 0, 16),
            unit_for(&combined, 16, 32),
            unit_for(&combined, 32, 48),
        ];
        let findings = detect_prepared(16, 1, 100, &[("one.rs", combined, units)]);
        assert_eq!(findings.len(), 1);
        assert_eq!(
            findings[0]
                .locations
                .as_slice()
                .iter()
                .map(|location| location.range.start_byte)
                .collect::<Vec<_>>(),
            [0, 16, 32]
        );
        assert_eq!(findings[0].kind, CloneKind::Type1 { tokens: 16 });
    }
}
