use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Write};

use serde::Serialize;

use crate::clone::CloneKind;
use crate::diagnostic::{CloneLocations, Finding, FindingKind, Fix, Location, Range, Report};
use crate::lang;
use crate::metrics::MetricRow;
use crate::rule::Severity;

const SARIF_SCHEMA: &str =
    "https://docs.oasis-open.org/sarif/sarif/v2.1.0/errata01/os/schemas/sarif-schema-2.1.0.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutputFormat {
    Json,
    Sarif,
    Text,
}

impl OutputFormat {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "json" => Some(Self::Json),
            "sarif" => Some(Self::Sarif),
            "text" => Some(Self::Text),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub(crate) enum RenderError {
    Json(serde_json::Error),
    Io(io::Error),
}

impl fmt::Display for RenderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(error) => write!(formatter, "{error}"),
            Self::Io(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for RenderError {}

impl From<serde_json::Error> for RenderError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

impl From<io::Error> for RenderError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub(crate) fn write_json<T: Serialize>(
    value: &T,
    writer: &mut impl Write,
) -> Result<(), RenderError> {
    let json = serde_json::to_string_pretty(value)?;
    writeln!(writer, "{json}")?;
    Ok(())
}

pub(crate) fn write_report(
    report: &Report,
    format: OutputFormat,
    writer: &mut impl Write,
) -> Result<(), RenderError> {
    match format {
        OutputFormat::Json => write_json_report(report, writer),
        OutputFormat::Sarif => write_sarif(report, writer),
        OutputFormat::Text => write_text(report, writer),
    }
}

#[derive(Serialize)]
struct JsonReport<'a> {
    version: u32,
    findings: Vec<JsonFinding<'a>>,
    metrics: &'a [MetricRow],
}

#[derive(Serialize)]
struct JsonFinding<'a> {
    rule_id: &'a str,
    severity: Severity,
    fingerprint: &'a str,
    #[serde(flatten)]
    body: JsonFindingBody<'a>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum JsonFindingBody<'a> {
    Diagnostic {
        location: &'a Location,
        message: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        fix: Option<&'a Fix>,
    },
    Clone {
        locations: &'a CloneLocations,
        message: &'a str,
        #[serde(flatten)]
        clone_kind: &'a CloneKind,
    },
}

fn write_json_report(report: &Report, writer: &mut impl Write) -> Result<(), RenderError> {
    let findings = report
        .findings
        .iter()
        .map(|finding| JsonFinding {
            rule_id: finding.rule.id(),
            severity: finding.rule.policy().severity(),
            fingerprint: &finding.fingerprint,
            body: match &finding.kind {
                FindingKind::Diagnostic { location, fix } => JsonFindingBody::Diagnostic {
                    location,
                    message: &finding.message,
                    fix: fix.as_ref(),
                },
                FindingKind::Clone { kind, locations } => JsonFindingBody::Clone {
                    locations,
                    message: &finding.message,
                    clone_kind: kind,
                },
            },
        })
        .collect();
    let document = JsonReport {
        version: report.version,
        findings,
        metrics: &report.metrics,
    };
    write_json(&document, writer)
}

#[derive(Serialize)]
struct SarifLog<'a> {
    #[serde(rename = "$schema")]
    schema: &'static str,
    version: &'static str,
    runs: Vec<SarifRun<'a>>,
}

#[derive(Serialize)]
struct SarifRun<'a> {
    tool: SarifTool,
    results: Vec<SarifResult<'a>>,
}

#[derive(Serialize)]
struct SarifTool {
    driver: SarifDriver,
}

#[derive(Serialize)]
struct SarifDriver {
    name: &'static str,
    rules: Vec<SarifRule>,
}

#[derive(Serialize)]
struct SarifRule {
    id: &'static str,
    #[serde(rename = "shortDescription")]
    short_description: SarifMessage<'static>,
}

#[derive(Serialize)]
struct SarifMessage<'a> {
    text: &'a str,
}

#[derive(Serialize)]
struct SarifResult<'a> {
    #[serde(rename = "ruleId")]
    rule_id: &'a str,
    level: &'static str,
    message: SarifMessage<'a>,
    locations: Vec<SarifLocation<'a>>,
    #[serde(rename = "relatedLocations", skip_serializing_if = "Vec::is_empty")]
    related_locations: Vec<SarifRelatedLocation<'a>>,
    fingerprints: BTreeMap<&'static str, &'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fixes: Vec<SarifFix<'a>>,
}

#[derive(Serialize)]
struct SarifLocation<'a> {
    #[serde(rename = "physicalLocation")]
    physical_location: SarifPhysicalLocation<'a>,
}

#[derive(Serialize)]
struct SarifRelatedLocation<'a> {
    id: u32,
    #[serde(rename = "physicalLocation")]
    physical_location: SarifPhysicalLocation<'a>,
    message: SarifMessage<'static>,
}

#[derive(Serialize)]
struct SarifPhysicalLocation<'a> {
    #[serde(rename = "artifactLocation")]
    artifact_location: SarifArtifactLocation<'a>,
    region: SarifRegion,
}

#[derive(Serialize)]
struct SarifArtifactLocation<'a> {
    uri: &'a str,
}

#[derive(Serialize, Clone, Copy)]
struct SarifRegion {
    #[serde(rename = "startLine")]
    start_line: usize,
    #[serde(rename = "startColumn")]
    start_column: usize,
    #[serde(rename = "endLine")]
    end_line: usize,
    #[serde(rename = "endColumn")]
    end_column: usize,
}

impl SarifRegion {
    fn from_range(range: &Range) -> Self {
        Self {
            start_line: range.start_line,
            start_column: range.start_column,
            end_line: range.end_line,
            end_column: range.end_column,
        }
    }
}

#[derive(Serialize)]
struct SarifFix<'a> {
    description: SarifMessage<'static>,
    #[serde(rename = "artifactChanges")]
    artifact_changes: Vec<SarifArtifactChange<'a>>,
}

#[derive(Serialize)]
struct SarifArtifactChange<'a> {
    #[serde(rename = "artifactLocation")]
    artifact_location: SarifArtifactLocation<'a>,
    replacements: Vec<SarifReplacement<'a>>,
}

#[derive(Serialize)]
struct SarifReplacement<'a> {
    #[serde(rename = "deletedRegion")]
    deleted_region: SarifRegion,
    #[serde(rename = "insertedContent")]
    inserted_content: SarifArtifactContent<'a>,
}

#[derive(Serialize)]
struct SarifArtifactContent<'a> {
    text: &'a str,
}

fn sarif_level(severity: Severity) -> &'static str {
    match severity {
        Severity::Advisory => "note",
        Severity::Error => "error",
    }
}

fn physical_location<'a>(location: &'a Location) -> SarifPhysicalLocation<'a> {
    SarifPhysicalLocation {
        artifact_location: SarifArtifactLocation {
            uri: &location.file,
        },
        region: SarifRegion::from_range(&location.range),
    }
}

fn sarif_result(finding: &Finding) -> SarifResult<'_> {
    let mut related_locations = Vec::new();
    let mut fixes = Vec::new();
    match &finding.kind {
        FindingKind::Diagnostic { location, fix } => {
            if let Some(fix) = fix {
                fixes.push(SarifFix {
                    description: SarifMessage {
                        text: "apply replacement",
                    },
                    artifact_changes: vec![SarifArtifactChange {
                        artifact_location: SarifArtifactLocation {
                            uri: &location.file,
                        },
                        replacements: vec![SarifReplacement {
                            deleted_region: SarifRegion::from_range(&fix.range),
                            inserted_content: SarifArtifactContent {
                                text: &fix.replacement,
                            },
                        }],
                    }],
                });
            }
        }
        FindingKind::Clone { locations, .. } => {
            for (index, location) in locations.as_slice().iter().enumerate().skip(1) {
                related_locations.push(SarifRelatedLocation {
                    id: index as u32,
                    physical_location: physical_location(location),
                    message: SarifMessage {
                        text: "related location",
                    },
                });
            }
        }
    }
    let mut fingerprints = BTreeMap::new();
    fingerprints.insert("code-std/v1", finding.fingerprint.as_str());
    SarifResult {
        rule_id: finding.rule.id(),
        level: sarif_level(finding.rule.policy().severity()),
        message: SarifMessage {
            text: &finding.message,
        },
        locations: vec![SarifLocation {
            physical_location: physical_location(finding.primary()),
        }],
        related_locations,
        fingerprints,
        fixes,
    }
}

fn write_sarif(report: &Report, writer: &mut impl Write) -> Result<(), RenderError> {
    let rules = lang::inventory()
        .into_iter()
        .map(|entry| SarifRule {
            id: entry.rule.id(),
            short_description: SarifMessage {
                text: entry.rule.pattern(),
            },
        })
        .collect();
    let results = report.findings.iter().map(sarif_result).collect();
    let document = SarifLog {
        schema: SARIF_SCHEMA,
        version: "2.1.0",
        runs: vec![SarifRun {
            tool: SarifTool {
                driver: SarifDriver {
                    name: "code-std",
                    rules,
                },
            },
            results,
        }],
    };
    write_json(&document, writer)
}

fn write_text(report: &Report, writer: &mut impl Write) -> Result<(), RenderError> {
    for finding in &report.findings {
        let primary = finding.primary();
        write!(
            writer,
            "{}:{}:{}: {} [{}] {}",
            primary.file,
            primary.range.start_line,
            primary.range.start_column,
            finding.rule.id(),
            finding.rule.policy().severity().as_str(),
            finding.message
        )?;
        if let FindingKind::Clone { locations, .. } = &finding.kind {
            write!(writer, " (related: ")?;
            for (index, location) in locations.as_slice().iter().skip(1).enumerate() {
                if index > 0 {
                    write!(writer, ", ")?;
                }
                write!(
                    writer,
                    "{}:{}:{}",
                    location.file, location.range.start_line, location.range.start_column
                )?;
            }
            write!(writer, ")")?;
        }
        writeln!(writer)?;
    }
    Ok(())
}
