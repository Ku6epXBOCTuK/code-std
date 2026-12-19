mod class;
mod equivalence;
mod exact;
mod findings;
mod type3;

use serde::Serialize;

use crate::diagnostic::{CloneLocations, Finding, FindingKind};
use crate::rule::RuleDefinition;
use crate::token::Token;

const K_GRAM: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SimilarityPercent(u8);

impl SimilarityPercent {
    const fn new(value: u8) -> Self {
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

    fn min_tokens(self) -> usize {
        self.min_tokens
    }

    fn allows(self, matched: usize, total: usize) -> bool {
        self.min_similarity.allows(matched, total)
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

pub(crate) fn detect(rule: CloneRule, files: &[CloneInput<'_>]) -> Vec<CloneFinding> {
    let exact::ExactPartition {
        classes,
        singletons,
    } = exact::classes(rule, files);
    let mut candidates = classes;
    candidates.extend(type3::classes(rule, files, &singletons));
    findings::emit(rule.rule, candidates, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::TokenKind;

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
