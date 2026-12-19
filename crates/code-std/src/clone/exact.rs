use std::collections::BTreeMap;

use crate::token::Token;

use super::class::{ClassCandidate, Occurrence};
use super::equivalence::normalized_key;
use super::{CloneInput, CloneKind, CloneRule};

pub(super) struct ExactPartition {
    pub(super) classes: Vec<ClassCandidate>,
    pub(super) singletons: Vec<Occurrence>,
}

pub(super) fn classes(rule: CloneRule, files: &[CloneInput<'_>]) -> ExactPartition {
    let occurrences = collect_occurrences(rule, files);
    let mut exact_groups: BTreeMap<Vec<u8>, Vec<Occurrence>> = BTreeMap::new();
    for occurrence in occurrences {
        exact_groups
            .entry(normalized_key(occurrence.tokens(files)))
            .or_default()
            .push(occurrence);
    }

    let mut classes = Vec::new();
    let mut singletons = Vec::new();
    for group in exact_groups.into_values() {
        if group.len() < 2 {
            singletons.extend(group);
            continue;
        }
        let first = group[0].tokens(files);
        let all_raw_equal = group
            .iter()
            .skip(1)
            .all(|occurrence| raw_equal(first, occurrence.tokens(files)));
        let tokens = first.len();
        let kind = if all_raw_equal {
            CloneKind::Type1 { tokens }
        } else {
            CloneKind::Type2 { tokens }
        };
        if let Some(candidate) = ClassCandidate::new(kind, group) {
            classes.push(candidate);
        }
    }

    singletons.sort();
    singletons.dedup();
    ExactPartition {
        classes,
        singletons,
    }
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
            if end - start < rule.threshold.min_tokens() {
                continue;
            }
            occurrences.push(Occurrence::new(stream, start, end));
        }
    }
    occurrences.sort();
    occurrences.dedup();
    occurrences
}

fn raw_equal(left: &[Token], right: &[Token]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| left.kind == right.kind && left.text == right.text)
}
