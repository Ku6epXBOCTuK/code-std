use std::cmp::Ordering;

use crate::diagnostic::{CloneLocations, LineIndex, Location, Range};
use crate::fingerprint;
use crate::rule::RuleDefinition;

use super::class::{ClassCandidate, Occurrence};
use super::{CloneFinding, CloneInput};

pub(super) fn emit(
    rule: &'static RuleDefinition,
    mut candidates: Vec<ClassCandidate>,
    files: &[CloneInput<'_>],
) -> Vec<CloneFinding> {
    candidates.sort_by(|left, right| {
        right
            .total_tokens()
            .cmp(&left.total_tokens())
            .then_with(|| left.kind().rank().cmp(&right.kind().rank()))
            .then_with(|| compare_occurrence_lists(left.occurrences(), right.occurrences(), files))
    });

    let mut accepted: Vec<ClassCandidate> = Vec::new();
    let mut accepted_occurrences: Vec<Occurrence> = Vec::new();
    for candidate in candidates {
        let contained = candidate.occurrences().iter().all(|occurrence| {
            accepted_occurrences
                .iter()
                .any(|kept| kept.contains(*occurrence))
        });
        if contained {
            continue;
        }
        accepted_occurrences.extend(candidate.occurrences().iter().copied());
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
            let (kind, mut occurrences) = candidate.into_parts();
            occurrences.sort_by(|left, right| compare_occurrences(*left, *right, files));
            let locations: Vec<Location> = occurrences
                .iter()
                .map(|occurrence| {
                    let (start_byte, end_byte) = occurrence.byte_range(files);
                    materialize_location(files, &line_indexes, *occurrence, start_byte, end_byte)
                })
                .collect();
            let locations = CloneLocations::new(locations)?;
            let mut anchor_buffer = Vec::new();
            for occurrence in &occurrences {
                let tokens = occurrence.file_tokens(files);
                let (start_byte, end_byte) = occurrence.byte_range(files);
                anchor_buffer.push(fingerprint::SpanAnchor {
                    file: files[occurrence.stream()].file,
                    tokens,
                    start_byte,
                    end_byte,
                });
            }
            let fingerprint = fingerprint::clone_class(rule.id(), &anchor_buffer);
            Some(CloneFinding {
                rule,
                kind,
                locations,
                fingerprint,
            })
        })
        .collect();
    sort_findings(&mut findings);
    findings
}

fn compare_occurrences(left: Occurrence, right: Occurrence, files: &[CloneInput<'_>]) -> Ordering {
    let (left_start, left_end) = left.byte_range(files);
    let (right_start, right_end) = right.byte_range(files);
    files[left.stream()]
        .file
        .cmp(files[right.stream()].file)
        .then_with(|| left.stream().cmp(&right.stream()))
        .then_with(|| left_start.cmp(&right_start))
        .then_with(|| left_end.cmp(&right_end))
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
    let file = &files[occurrence.stream()];
    Location {
        file: file.file.to_owned(),
        range: Range::from_index(
            &indexes[occurrence.stream()],
            file.source,
            start_byte,
            end_byte,
        ),
    }
}

fn sort_findings(findings: &mut [CloneFinding]) {
    findings.sort_by_key(clone_sort_key);
}

fn clone_sort_key(finding: &CloneFinding) -> (String, super::CloneKind) {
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
