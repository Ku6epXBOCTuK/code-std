use std::collections::{BTreeMap, BTreeSet};

use crate::token::Token;

use super::class::{ClassCandidate, Occurrence};
use super::equivalence::{Renaming, hash_window, p_equivalent};
use super::{CloneInput, CloneKind, CloneRule, K_GRAM};

const MAX_GAP_TOKENS: usize = 8;

#[derive(Debug, Clone, Copy)]
struct Type3Metrics {
    matched_tokens: usize,
    right_tokens: usize,
}

pub(super) fn classes(
    rule: CloneRule,
    files: &[CloneInput<'_>],
    candidates: &[Occurrence],
) -> Vec<ClassCandidate> {
    if candidates.len() < 2 {
        return Vec::new();
    }
    let mut windows: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (id, occurrence) in candidates.iter().enumerate() {
        let slice = occurrence.tokens(files);
        for start in 0..=slice.len() - K_GRAM {
            let hash = hash_window(&slice[start..start + K_GRAM]);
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
        if left.overlaps(right) {
            continue;
        }
        let left_slice = left.tokens(files);
        let right_slice = right.tokens(files);
        if p_equivalent(left_slice, right_slice) {
            continue;
        }
        if let Some(metrics) = type3_match(left_slice, right_slice, rule.threshold) {
            edges.insert((left_id, right_id), metrics);
        }
    }

    let mut assigned = vec![false; candidates.len()];
    let mut result = Vec::new();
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
        for (member, metrics) in members {
            assigned[member] = true;
            matched_tokens += metrics.matched_tokens;
            right_tokens += metrics.right_tokens;
            occurrences.push(candidates[member]);
        }
        let left_tokens = representative_len * (occurrences.len() - 1);
        let kind = CloneKind::Type3 {
            matched_tokens,
            left_tokens,
            right_tokens,
        };
        if let Some(candidate) = ClassCandidate::new(kind, occurrences) {
            result.push(candidate);
        }
    }
    result
}

fn type3_match(
    left: &[Token],
    right: &[Token],
    threshold: super::CloneThreshold,
) -> Option<Type3Metrics> {
    if left.len() < K_GRAM || right.len() < K_GRAM {
        return None;
    }
    let mut right_windows: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for start in 0..=right.len() - K_GRAM {
        let hash = hash_window(&right[start..start + K_GRAM]);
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
        let hash = hash_window(&left[left_start..left_start + K_GRAM]);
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
        let allows = threshold.allows(matched_tokens, left.len().max(right.len()));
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
