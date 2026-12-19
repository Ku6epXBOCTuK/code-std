use std::collections::BTreeMap;
use std::num::NonZeroU32;

use serde::Serialize;

use crate::diagnostic::{Diagnostic, LineIndex, Range};
use crate::rule::RuleMeta;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FunctionKind {
    Function,
    Method,
    Closure,
    Arrow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EscapeKind {
    Unwrap,
    Expect,
    Panic,
    Unsafe,
    Allow,
    LintExpect,
    Any,
    As,
    NonNull,
    TsIgnore,
    TsExpectError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct EscapeCount {
    pub(crate) kind: EscapeKind,
    pub(crate) count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct FunctionMetricRow {
    pub(crate) file: String,
    pub(crate) name: String,
    pub(crate) kind: FunctionKind,
    pub(crate) range: Range,
    pub(crate) length_lines: usize,
    pub(crate) parameter_count: usize,
    pub(crate) branch_count: usize,
    pub(crate) cognitive_complexity: usize,
    pub(crate) nesting_depth: usize,
    pub(crate) escape_hatches: Vec<EscapeCount>,
    pub(crate) escape_hatch_density: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct FileMetricRow {
    pub(crate) file: String,
    pub(crate) length_lines: usize,
    pub(crate) escape_hatches: Vec<EscapeCount>,
    pub(crate) escape_hatch_density: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub(crate) enum MetricRow {
    Function(FunctionMetricRow),
    File(FileMetricRow),
}

#[derive(Debug, Default)]
pub(crate) struct FileAnalysis {
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) metrics: Vec<MetricRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MetricKind {
    CognitiveComplexity,
    NestingDepth,
    FunctionLength,
    ParameterCount,
    BranchCount,
}

impl MetricKind {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::CognitiveComplexity => "cognitive complexity",
            Self::NestingDepth => "nesting depth",
            Self::FunctionLength => "function length",
            Self::ParameterCount => "parameter count",
            Self::BranchCount => "branch count",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MetricRule {
    pub(crate) meta: RuleMeta,
    pub(crate) metric: MetricKind,
    pub(crate) max: Option<NonZeroU32>,
}

pub(crate) const fn threshold(value: u32) -> Option<NonZeroU32> {
    match NonZeroU32::new(value) {
        Some(value) => Some(value),
        None => panic!("metric threshold must be non-zero"),
    }
}

impl MetricRule {
    fn value(self, row: &FunctionMetricRow) -> usize {
        match self.metric {
            MetricKind::CognitiveComplexity => row.cognitive_complexity,
            MetricKind::NestingDepth => row.nesting_depth,
            MetricKind::FunctionLength => row.length_lines,
            MetricKind::ParameterCount => row.parameter_count,
            MetricKind::BranchCount => row.branch_count,
        }
    }
}

pub(crate) fn threshold_diagnostic(
    rule: &MetricRule,
    row: &FunctionMetricRow,
    source: &str,
    index: &LineIndex,
) -> Option<Diagnostic> {
    let max = rule.max?;
    let value = rule.value(row);
    let limit = max.get() as usize;
    if value <= limit {
        return None;
    }
    Some(Diagnostic::new(
        rule.meta,
        &row.file,
        source,
        index,
        row.range.start_byte,
        row.range.end_byte,
        &format!("{} {} exceeds limit {}", rule.metric.label(), value, limit),
    ))
}

pub(crate) fn escape_counts(counts: &BTreeMap<EscapeKind, usize>) -> Vec<EscapeCount> {
    counts
        .iter()
        .filter(|(_, count)| **count > 0)
        .map(|(kind, count)| EscapeCount {
            kind: *kind,
            count: *count,
        })
        .collect()
}

pub(crate) fn density(count: usize, lines: usize) -> usize {
    (count * 100).checked_div(lines).unwrap_or(0)
}

pub(crate) fn line_count(source: &str) -> usize {
    source.lines().count()
}

pub(crate) fn function_lines(
    index: &LineIndex,
    source: &str,
    start_byte: usize,
    end_byte: usize,
) -> usize {
    let range = Range::from_index(index, source, start_byte, end_byte);
    range.end_line - range.start_line + 1
}

pub(crate) fn synthetic_name(prefix: &str, range: &Range) -> String {
    format!("<{prefix}@{}:{}>", range.start_line, range.start_column)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::Severity;
    use crate::rule::{RuleMeta, TestPolicy};

    #[test]
    fn density_is_escape_count_per_hundred_lines() {
        assert_eq!(density(2, 40), 5);
        assert_eq!(density(1, 3), 33);
        assert_eq!(density(1, 0), 0);
    }

    #[test]
    fn threshold_diagnostic_emits_only_above_the_limit() {
        let rule = MetricRule {
            meta: RuleMeta {
                id: "test.cognitive-complexity",
                pattern: "cognitive-complexity",
                severity: Severity::Advisory,
                gate: None,
                test_policy: TestPolicy::AllCode,
            },
            metric: MetricKind::CognitiveComplexity,
            max: threshold(15),
        };
        let sample_source = "fn sample() {}";
        let sample_index = LineIndex::new(sample_source);
        let mut row = FunctionMetricRow {
            file: "src/lib.rs".to_owned(),
            name: "sample".to_owned(),
            kind: FunctionKind::Function,
            range: Range::from_index(&sample_index, sample_source, 0, 14),
            length_lines: 1,
            parameter_count: 0,
            branch_count: 0,
            cognitive_complexity: 15,
            nesting_depth: 0,
            escape_hatches: Vec::new(),
            escape_hatch_density: 0,
        };
        let source = "fn sample() {}";
        let index = LineIndex::new(source);
        assert!(threshold_diagnostic(&rule, &row, source, &index).is_none());
        row.cognitive_complexity = 16;
        let finding = threshold_diagnostic(&rule, &row, source, &index).expect("threshold finding");
        assert_eq!(finding.rule.id, "test.cognitive-complexity");
        assert_eq!(finding.message, "cognitive complexity 16 exceeds limit 15");
        let unlimited = MetricRule { max: None, ..rule };
        assert!(threshold_diagnostic(&unlimited, &row, source, &index).is_none());
    }
}
