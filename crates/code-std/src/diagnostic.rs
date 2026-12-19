use serde::Serialize;

use crate::clone::CloneKind;
use crate::fingerprint;
use crate::metrics::MetricRow;
use crate::rule::RuleDefinition;
use crate::token::Token;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Range {
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
    pub(crate) start_line: usize,
    pub(crate) start_column: usize,
    pub(crate) end_line: usize,
    pub(crate) end_column: usize,
}

impl Range {
    pub(crate) fn from_index(
        index: &LineIndex,
        source: &str,
        start_byte: usize,
        end_byte: usize,
    ) -> Self {
        let (start_line, start_column) = index.line_column(source, start_byte);
        let (end_line, end_column) = index.line_column(source, end_byte);
        Self {
            start_byte,
            end_byte,
            start_line,
            start_column,
            end_line,
            end_column,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LineIndex {
    line_starts: Vec<usize>,
}

impl LineIndex {
    pub(crate) fn new(source: &str) -> Self {
        let mut line_starts = vec![0];
        for (position, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(position + 1);
            }
        }
        Self { line_starts }
    }

    fn line_column(&self, source: &str, byte: usize) -> (usize, usize) {
        let line_index = self
            .line_starts
            .partition_point(|start| *start <= byte)
            .saturating_sub(1);
        let line_start = self.line_starts[line_index];
        let column = source[line_start..byte].chars().count() + 1;
        (line_index + 1, column)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Location {
    pub(crate) file: String,
    pub(crate) range: Range,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Fix {
    pub(crate) range: Range,
    pub(crate) replacement: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiagnosticAnchor {
    Span,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Diagnostic {
    pub(crate) rule: &'static RuleDefinition,
    pub(crate) file: String,
    pub(crate) range: Range,
    pub(crate) message: String,
    pub(crate) fix: Option<Fix>,
    pub(crate) anchor: DiagnosticAnchor,
}

impl Diagnostic {
    pub(crate) fn new(
        rule: &'static RuleDefinition,
        file: &str,
        source: &str,
        index: &LineIndex,
        start_byte: usize,
        end_byte: usize,
        message: &str,
    ) -> Self {
        Self {
            rule,
            file: file.to_owned(),
            range: Range::from_index(index, source, start_byte, end_byte),
            message: message.to_owned(),
            fix: None,
            anchor: DiagnosticAnchor::Span,
        }
    }

    pub(crate) fn file_level(
        rule: &'static RuleDefinition,
        file: &str,
        source: &str,
        index: &LineIndex,
        message: &str,
    ) -> Self {
        Self {
            rule,
            file: file.to_owned(),
            range: Range::from_index(index, source, 0, source.len()),
            message: message.to_owned(),
            fix: None,
            anchor: DiagnosticAnchor::File,
        }
    }

    pub(crate) fn into_finding(self, tokens: &[Token]) -> Finding {
        let fingerprint = match self.anchor {
            DiagnosticAnchor::File => fingerprint::file(self.rule.id(), &self.file),
            DiagnosticAnchor::Span => fingerprint::span(
                self.rule.id(),
                &self.file,
                tokens,
                self.range.start_byte,
                self.range.end_byte,
            ),
        };
        Finding {
            rule: self.rule,
            primary: Location {
                file: self.file,
                range: self.range,
            },
            message: self.message,
            kind: FindingKind::Diagnostic { fix: self.fix },
            fingerprint,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FindingKind {
    Diagnostic { fix: Option<Fix> },
    Clone { kind: CloneKind, right: Location },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) rule: &'static RuleDefinition,
    pub(crate) primary: Location,
    pub(crate) message: String,
    pub(crate) kind: FindingKind,
    pub(crate) fingerprint: String,
}

impl Finding {
    pub(crate) fn locations(&self) -> Vec<&Location> {
        match &self.kind {
            FindingKind::Diagnostic { .. } => vec![&self.primary],
            FindingKind::Clone { right, .. } => vec![&self.primary, right],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) version: u32,
    pub(crate) findings: Vec<Finding>,
    pub(crate) metrics: Vec<MetricRow>,
}

impl Report {
    const VERSION: u32 = 6;

    pub(crate) fn new(mut findings: Vec<Finding>, mut metrics: Vec<MetricRow>) -> Self {
        findings.sort_by(|left, right| finding_key(left).cmp(&finding_key(right)));
        metrics.sort_by(|left, right| metric_key(left).cmp(&metric_key(right)));
        Self {
            version: Self::VERSION,
            findings,
            metrics,
        }
    }

    pub(crate) fn retain_findings(&mut self, mut keep: impl FnMut(&Finding) -> bool) {
        self.findings.retain(|finding| keep(finding));
    }

    pub(crate) fn gate_failure(&self) -> Option<String> {
        let count = self
            .findings
            .iter()
            .filter(|finding| finding.rule.policy().blocks_check())
            .count();
        if count == 0 {
            None
        } else {
            Some(format!("check failed with {count} blocking findings"))
        }
    }
}

fn finding_key(finding: &Finding) -> (&str, usize, usize, &str, usize, usize, &str, &str, &str) {
    let (right_file, right_start, right_end) = match &finding.kind {
        FindingKind::Diagnostic { .. } => ("", 0, 0),
        FindingKind::Clone { right, .. } => (
            right.file.as_str(),
            right.range.start_byte,
            right.range.end_byte,
        ),
    };
    (
        finding.primary.file.as_str(),
        finding.primary.range.start_byte,
        finding.primary.range.end_byte,
        right_file,
        right_start,
        right_end,
        finding.rule.id(),
        finding.message.as_str(),
        finding.fingerprint.as_str(),
    )
}

fn metric_key(row: &MetricRow) -> (&str, u8, usize, usize, &str) {
    match row {
        MetricRow::File(file) => (&file.file, 0, 0, 0, ""),
        MetricRow::Function(function) => (
            &function.file,
            1,
            function.range.start_byte,
            function.range.end_byte,
            function.name.as_str(),
        ),
    }
}
