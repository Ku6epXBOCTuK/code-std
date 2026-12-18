use serde::Serialize;

use crate::clone::CloneKind;
use crate::fingerprint;
use crate::metrics::MetricRow;
use crate::rule::RuleMeta;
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
    pub(crate) fn from_bytes(source: &str, start_byte: usize, end_byte: usize) -> Self {
        let (start_line, start_column) = line_column(source, start_byte);
        let (end_line, end_column) = line_column(source, end_byte);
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

fn line_column(source: &str, byte: usize) -> (usize, usize) {
    let prefix = &source[..byte];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map_or(0, |index| index + 1);
    let column = prefix[line_start..].chars().count() + 1;
    (line, column)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Severity {
    Advisory,
}

impl Severity {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Advisory => "advisory",
        }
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
    pub(crate) rule: RuleMeta,
    pub(crate) file: String,
    pub(crate) range: Range,
    pub(crate) message: String,
    pub(crate) fix: Option<Fix>,
    pub(crate) anchor: DiagnosticAnchor,
}

impl Diagnostic {
    pub(crate) fn new(
        rule: RuleMeta,
        file: &str,
        source: &str,
        start_byte: usize,
        end_byte: usize,
        message: &str,
    ) -> Self {
        Self {
            rule,
            file: file.to_owned(),
            range: Range::from_bytes(source, start_byte, end_byte),
            message: message.to_owned(),
            fix: None,
            anchor: DiagnosticAnchor::Span,
        }
    }

    pub(crate) fn file_level(rule: RuleMeta, file: &str, source: &str, message: &str) -> Self {
        Self {
            rule,
            file: file.to_owned(),
            range: Range::from_bytes(source, 0, source.len()),
            message: message.to_owned(),
            fix: None,
            anchor: DiagnosticAnchor::File,
        }
    }

    pub(crate) fn into_finding(self, tokens: &[Token]) -> Finding {
        let fingerprint = match self.anchor {
            DiagnosticAnchor::File => fingerprint::file(self.rule.id, &self.file),
            DiagnosticAnchor::Span => fingerprint::span(
                self.rule.id,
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
    pub(crate) rule: RuleMeta,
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
    const VERSION: u32 = 5;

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
        finding.rule.id,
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
