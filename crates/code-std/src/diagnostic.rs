use serde::Serialize;

use crate::clone::CloneFinding;
use crate::metrics::MetricRow;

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Fix {
    pub(crate) replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Diagnostic {
    pub(crate) rule_id: String,
    pub(crate) severity: Severity,
    pub(crate) file: String,
    pub(crate) range: Range,
    pub(crate) message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) fix: Option<Fix>,
}

impl Diagnostic {
    pub(crate) fn new(
        rule_id: &str,
        severity: Severity,
        file: &str,
        source: &str,
        start_byte: usize,
        end_byte: usize,
        message: &str,
    ) -> Self {
        Self {
            rule_id: rule_id.to_owned(),
            severity,
            file: file.to_owned(),
            range: Range::from_bytes(source, start_byte, end_byte),
            message: message.to_owned(),
            fix: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Report {
    pub(crate) version: u32,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) clones: Vec<CloneFinding>,
    pub(crate) metrics: Vec<MetricRow>,
}

impl Report {
    const VERSION: u32 = 4;

    pub(crate) fn new(
        mut diagnostics: Vec<Diagnostic>,
        mut clones: Vec<CloneFinding>,
        mut metrics: Vec<MetricRow>,
    ) -> Self {
        diagnostics.sort_by(|left, right| {
            (
                left.file.as_str(),
                left.range.start_byte,
                left.range.end_byte,
                left.rule_id.as_str(),
                left.message.as_str(),
            )
                .cmp(&(
                    right.file.as_str(),
                    right.range.start_byte,
                    right.range.end_byte,
                    right.rule_id.as_str(),
                    right.message.as_str(),
                ))
        });
        crate::clone::sort_findings(&mut clones);
        metrics.sort_by(|left, right| metric_key(left).cmp(&metric_key(right)));
        Self {
            version: Self::VERSION,
            diagnostics,
            clones,
            metrics,
        }
    }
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
