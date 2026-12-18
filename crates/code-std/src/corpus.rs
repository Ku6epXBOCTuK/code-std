use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::analysis::{self, AnalysisOptions, InputFile};
use crate::config;
use crate::diagnostic::{Finding, FindingKind, Location, Severity};
use crate::lang::Language;
use crate::rule::{GatePolicy, RuleMeta, TestPolicy};

const SCHEMA_VERSION: u32 = 1;
const REPORT_VERSION: u32 = 2;

#[derive(Debug)]
pub(crate) enum CorpusError {
    Io { path: PathBuf, source: io::Error },
    Json { path: PathBuf, message: String },
    Invalid { path: PathBuf, message: String },
}

impl fmt::Display for CorpusError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(formatter, "cannot read `{}`: {source}", path.display())
            }
            Self::Json { path, message } => {
                write!(formatter, "cannot parse `{}`: {message}", path.display())
            }
            Self::Invalid { path, message } => {
                write!(
                    formatter,
                    "invalid corpus at `{}`: {message}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for CorpusError {}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseMetadata {
    schema_version: u32,
    id: String,
    title: String,
    category: Category,
    language: Language,
    source: Source,
    good: SideNote,
    bad: SideNote,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    repository: String,
    reference: String,
    path: String,
    relationship: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SideNote {
    rationale: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Category {
    Idiom,
    Duplication,
    ModuleStructure,
    LocalSlop,
}

impl Category {
    fn as_str(self) -> &'static str {
        match self {
            Self::Idiom => "idiom",
            Self::Duplication => "duplication",
            Self::ModuleStructure => "module_structure",
            Self::LocalSlop => "local_slop",
        }
    }
}

struct LoadedCase {
    category: Category,
    good: LoadedSide,
    bad: LoadedSide,
}

struct LoadedSide {
    files: Vec<LoadedFile>,
    regions: Vec<Region>,
}

struct LoadedFile {
    path: String,
    diagnostics: Vec<Finding>,
}

struct Region {
    path: String,
    start_byte: usize,
    end_byte: usize,
    pattern: String,
    expect: Expectation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expectation {
    Finding,
    Clean,
}

#[derive(Debug, Serialize)]
pub(crate) struct CalibrationReport {
    version: u32,
    cases: usize,
    categories: BTreeMap<String, usize>,
    rules: Vec<RuleReport>,
}

#[derive(Debug, Serialize)]
struct RuleReport {
    rule_id: String,
    pattern: String,
    severity: Severity,
    regions: usize,
    true_positives: usize,
    false_positives: usize,
    false_negatives: usize,
    precision: Option<f64>,
    recall: Option<f64>,
    test_policy: TestPolicy,
    #[serde(skip_serializing_if = "Option::is_none")]
    gate: Option<GatePolicy>,
}

impl CalibrationReport {
    pub(crate) fn gate_failure(&self) -> Option<String> {
        self.rules.iter().find_map(|rule| {
            let gate = rule.gate?;
            if gate.allows(rule.false_positives) {
                None
            } else {
                Some(format!(
                    "rule `{}` failed blocking gate: {} false positives, limit {}",
                    rule.rule_id, rule.false_positives, gate.max_false_positives
                ))
            }
        })
    }
}

pub(crate) fn calibrate(root: &Path) -> Result<CalibrationReport, CorpusError> {
    let cases = load_corpus(root)?;
    Ok(build_report(&cases))
}

fn load_corpus(root: &Path) -> Result<Vec<LoadedCase>, CorpusError> {
    let metadata = fs::metadata(root).map_err(|source| CorpusError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    if !metadata.is_dir() {
        return Err(CorpusError::Invalid {
            path: root.to_path_buf(),
            message: "corpus root must be a directory".to_owned(),
        });
    }

    let mut entries = fs::read_dir(root)
        .map_err(|source| CorpusError::Io {
            path: root.to_path_buf(),
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| CorpusError::Io {
            path: root.to_path_buf(),
            source,
        })?;
    entries.sort_by_key(|entry| entry.file_name());

    let mut cases = Vec::new();
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| CorpusError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            cases.push(load_case(&path)?);
        }
    }
    if cases.is_empty() {
        return Err(CorpusError::Invalid {
            path: root.to_path_buf(),
            message: "corpus has no case directories".to_owned(),
        });
    }
    Ok(cases)
}

fn load_case(case_dir: &Path) -> Result<LoadedCase, CorpusError> {
    let dir_name = case_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| CorpusError::Invalid {
            path: case_dir.to_path_buf(),
            message: "case directory name is not UTF-8".to_owned(),
        })?;
    let metadata_path = case_dir.join("case.json");
    let metadata_text = fs::read_to_string(&metadata_path).map_err(|source| CorpusError::Io {
        path: metadata_path.clone(),
        source,
    })?;
    let metadata: CaseMetadata =
        serde_json::from_str(&metadata_text).map_err(|error| CorpusError::Json {
            path: metadata_path.clone(),
            message: error.to_string(),
        })?;

    if metadata.schema_version != SCHEMA_VERSION {
        return Err(CorpusError::Invalid {
            path: metadata_path.clone(),
            message: format!(
                "unsupported schema_version {}; expected {SCHEMA_VERSION}",
                metadata.schema_version
            ),
        });
    }
    if metadata.id != dir_name {
        return Err(CorpusError::Invalid {
            path: metadata_path.clone(),
            message: format!(
                "case id `{}` does not match directory `{dir_name}`",
                metadata.id
            ),
        });
    }
    require_tag(&metadata_path, "id", &metadata.id)?;
    require_non_empty(&metadata_path, "title", &metadata.title)?;
    require_non_empty(&metadata_path, "good.rationale", &metadata.good.rationale)?;
    require_non_empty(&metadata_path, "bad.rationale", &metadata.bad.rationale)?;
    require_non_empty(
        &metadata_path,
        "source.repository",
        &metadata.source.repository,
    )?;
    require_non_empty(
        &metadata_path,
        "source.reference",
        &metadata.source.reference,
    )?;
    require_non_empty(&metadata_path, "source.path", &metadata.source.path)?;
    require_non_empty(
        &metadata_path,
        "source.relationship",
        &metadata.source.relationship,
    )?;
    let mut region_ids = HashSet::new();
    let good = load_side(
        &case_dir.join("good"),
        SideKind::Good,
        metadata.language,
        &mut region_ids,
    )?;
    let bad = load_side(
        &case_dir.join("bad"),
        SideKind::Bad,
        metadata.language,
        &mut region_ids,
    )?;

    Ok(LoadedCase {
        category: metadata.category,
        good,
        bad,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SideKind {
    Good,
    Bad,
}

fn load_side(
    side_dir: &Path,
    kind: SideKind,
    language: Language,
    region_ids: &mut HashSet<String>,
) -> Result<LoadedSide, CorpusError> {
    let mut file_paths = Vec::new();
    collect_language_files(side_dir, side_dir, language, &mut file_paths)?;
    if file_paths.is_empty() {
        return Err(CorpusError::Invalid {
            path: side_dir.to_path_buf(),
            message: "side has no files for the declared language".to_owned(),
        });
    }

    let config_path = side_dir.join("code-std.json");
    let config = if config_path.is_file() {
        Some(
            config::load(&config_path).map_err(|message| CorpusError::Invalid {
                path: config_path.clone(),
                message,
            })?,
        )
    } else {
        None
    };
    let inputs: Vec<InputFile> = file_paths
        .iter()
        .map(|(relative, path)| InputFile {
            display: relative.clone(),
            path: path.clone(),
            language,
        })
        .collect();
    let analysis = analysis::analyze(
        &inputs,
        &AnalysisOptions {
            config: config.as_ref(),
            classify_rust: false,
        },
    )
    .map_err(|error| CorpusError::Invalid {
        path: side_dir.to_path_buf(),
        message: error.to_string(),
    })?;
    let mut diagnostics_by_file: BTreeMap<String, Vec<Finding>> = BTreeMap::new();
    for finding in analysis.findings {
        if matches!(finding.kind, FindingKind::Diagnostic { .. }) {
            diagnostics_by_file
                .entry(finding.primary.file.clone())
                .or_default()
                .push(finding);
        }
    }

    let mut files = Vec::new();
    let mut regions = Vec::new();
    for (relative, path) in file_paths {
        let source = fs::read_to_string(&path).map_err(|source| CorpusError::Io {
            path: path.clone(),
            source,
        })?;
        let parsed = parse_markers(&relative, &source, &path, region_ids)?;
        regions.extend(parsed);
        let diagnostics = diagnostics_by_file.remove(&relative).unwrap_or_default();
        files.push(LoadedFile {
            path: relative,
            diagnostics,
        });
    }

    if regions.is_empty() {
        return Err(CorpusError::Invalid {
            path: side_dir.to_path_buf(),
            message: "side has no corpus regions".to_owned(),
        });
    }
    match kind {
        SideKind::Good => {
            if let Some(region) = regions
                .iter()
                .find(|region| region.expect == Expectation::Finding)
            {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!(
                        "good side has a finding region for pattern `{}`",
                        region.pattern
                    ),
                });
            }
        }
        SideKind::Bad => {
            if !regions
                .iter()
                .any(|region| region.expect == Expectation::Finding)
            {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: "bad side has no finding region".to_owned(),
                });
            }
        }
    }

    Ok(LoadedSide { files, regions })
}

fn collect_language_files(
    root: &Path,
    directory: &Path,
    language: Language,
    files: &mut Vec<(String, PathBuf)>,
) -> Result<(), CorpusError> {
    let mut entries = fs::read_dir(directory)
        .map_err(|source| CorpusError::Io {
            path: directory.to_path_buf(),
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| CorpusError::Io {
            path: directory.to_path_buf(),
            source,
        })?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| CorpusError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            collect_language_files(root, &path, language, files)?;
        } else if file_type.is_file() {
            if path.extension().and_then(|extension| extension.to_str()) == Some("json") {
                continue;
            }
            let Some(file_language) = Language::from_path(&path) else {
                return Err(CorpusError::Invalid {
                    path: path.clone(),
                    message: "side contains a file with an unsupported extension".to_owned(),
                });
            };
            if file_language != language {
                return Err(CorpusError::Invalid {
                    path: path.clone(),
                    message:
                        "side contains a file whose extension does not match the declared language"
                            .to_owned(),
                });
            }
            let relative = path
                .strip_prefix(root)
                .map_err(|_| CorpusError::Invalid {
                    path: path.clone(),
                    message: "file is outside the side directory".to_owned(),
                })?
                .to_str()
                .ok_or_else(|| CorpusError::Invalid {
                    path: path.clone(),
                    message: "file name is not UTF-8".to_owned(),
                })?
                .replace('\\', "/");
            files.push((relative, path));
        } else {
            return Err(CorpusError::Invalid {
                path: path.clone(),
                message: "side contains an unsupported entry".to_owned(),
            });
        }
    }
    Ok(())
}

struct OpenRegion {
    id: String,
    pattern: String,
    expect: Expectation,
    start_byte: usize,
}

fn parse_markers(
    relative: &str,
    source: &str,
    path: &Path,
    region_ids: &mut HashSet<String>,
) -> Result<Vec<Region>, CorpusError> {
    let mut regions = Vec::new();
    let mut open: Option<OpenRegion> = None;
    let mut offset = 0usize;

    for (line_index, raw_line) in source.split_inclusive('\n').enumerate() {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let line = line.strip_suffix('\r').unwrap_or(line);
        let line_start = offset;
        offset += raw_line.len();
        let line_number = line_index + 1;
        let trimmed = line.trim_start();
        if !trimmed.starts_with("//") {
            continue;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.get(1) != Some(&"NOTE:") || tokens.get(2) != Some(&"corpus") {
            continue;
        }

        match tokens.get(3).copied() {
            Some("begin") => {
                if tokens.len() != 7 {
                    return Err(marker_error(
                        path,
                        line_number,
                        "expected `// NOTE: corpus begin <id> pattern=<tag> expect=<finding|clean>`",
                    ));
                }
                if open.is_some() {
                    return Err(marker_error(path, line_number, "nested region"));
                }
                let id = tokens[4];
                require_tag(path, "region id", id)?;
                if !region_ids.insert(id.to_owned()) {
                    return Err(marker_error(
                        path,
                        line_number,
                        &format!("duplicate region id `{id}`"),
                    ));
                }
                let pattern = tokens[5]
                    .strip_prefix("pattern=")
                    .ok_or_else(|| marker_error(path, line_number, "expected `pattern=<tag>`"))?;
                require_tag(path, "pattern", pattern)?;
                let expect = match tokens[6].strip_prefix("expect=") {
                    Some("finding") => Expectation::Finding,
                    Some("clean") => Expectation::Clean,
                    _ => {
                        return Err(marker_error(
                            path,
                            line_number,
                            "expected `expect=finding` or `expect=clean`",
                        ));
                    }
                };
                open = Some(OpenRegion {
                    id: id.to_owned(),
                    pattern: pattern.to_owned(),
                    expect,
                    start_byte: offset,
                });
            }
            Some("end") => {
                if tokens.len() != 5 {
                    return Err(marker_error(
                        path,
                        line_number,
                        "expected `// NOTE: corpus end <id>`",
                    ));
                }
                let Some(current) = open.take() else {
                    return Err(marker_error(
                        path,
                        line_number,
                        "end marker without a begin marker",
                    ));
                };
                if current.id != tokens[4] {
                    return Err(marker_error(
                        path,
                        line_number,
                        &format!(
                            "end marker `{}` does not match open region `{}`",
                            tokens[4], current.id
                        ),
                    ));
                }
                if source[current.start_byte..line_start].trim().is_empty() {
                    return Err(marker_error(
                        path,
                        line_number,
                        &format!("region `{}` contains no code", current.id),
                    ));
                }
                regions.push(Region {
                    path: relative.to_owned(),
                    start_byte: current.start_byte,
                    end_byte: line_start,
                    pattern: current.pattern,
                    expect: current.expect,
                });
            }
            _ => {
                return Err(marker_error(
                    path,
                    line_number,
                    "expected `begin` or `end` after `// NOTE: corpus`",
                ));
            }
        }
    }

    if let Some(current) = open {
        return Err(CorpusError::Invalid {
            path: path.to_path_buf(),
            message: format!("region `{}` has no end marker", current.id),
        });
    }
    Ok(regions)
}

fn require_tag(path: &Path, field: &str, value: &str) -> Result<(), CorpusError> {
    let valid = !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_');
    if valid {
        Ok(())
    } else {
        Err(CorpusError::Invalid {
            path: path.to_path_buf(),
            message: format!(
                "field `{field}` must use lowercase ASCII letters, digits, `-` or `_`"
            ),
        })
    }
}

fn require_non_empty(path: &Path, field: &str, value: &str) -> Result<(), CorpusError> {
    if value.trim().is_empty() {
        Err(CorpusError::Invalid {
            path: path.to_path_buf(),
            message: format!("field `{field}` must not be empty"),
        })
    } else {
        Ok(())
    }
}

fn marker_error(path: &Path, line_number: usize, message: &str) -> CorpusError {
    CorpusError::Invalid {
        path: path.to_path_buf(),
        message: format!("line {line_number}: {message}"),
    }
}

fn build_report(cases: &[LoadedCase]) -> CalibrationReport {
    let mut categories = BTreeMap::new();
    for case in cases {
        *categories
            .entry(case.category.as_str().to_owned())
            .or_insert(0) += 1;
    }
    let mut rules: Vec<RuleReport> = crate::lang::calibratable_rules()
        .into_iter()
        .map(|rule| evaluate_rule(&rule, cases))
        .collect();
    rules.sort_by(|left, right| left.rule_id.cmp(&right.rule_id));
    CalibrationReport {
        version: REPORT_VERSION,
        cases: cases.len(),
        categories,
        rules,
    }
}

fn evaluate_rule(rule: &RuleMeta, cases: &[LoadedCase]) -> RuleReport {
    let mut regions = 0usize;
    let mut true_positives = 0usize;
    let mut false_positives = 0usize;
    let mut false_negatives = 0usize;

    for case in cases {
        for side in [&case.good, &case.bad] {
            for region in side
                .regions
                .iter()
                .filter(|region| region.pattern == rule.pattern)
            {
                regions += 1;
                let matched = side
                    .files
                    .iter()
                    .filter(|file| file.path == region.path)
                    .flat_map(|file| &file.diagnostics)
                    .filter(|diagnostic| {
                        diagnostic.rule.id == rule.id && overlaps(&diagnostic.primary, region)
                    })
                    .count();
                match region.expect {
                    Expectation::Clean => false_positives += matched,
                    Expectation::Finding => {
                        if matched == 0 {
                            false_negatives += 1;
                        } else {
                            true_positives += 1;
                            false_positives += matched - 1;
                        }
                    }
                }
            }
        }
    }

    RuleReport {
        rule_id: rule.id.to_owned(),
        pattern: rule.pattern.to_owned(),
        severity: rule.severity,
        regions,
        true_positives,
        false_positives,
        false_negatives,
        precision: ratio(true_positives, true_positives + false_positives),
        recall: ratio(true_positives, true_positives + false_negatives),
        test_policy: rule.test_policy,
        gate: rule.gate,
    }
}

fn overlaps(location: &Location, region: &Region) -> bool {
    location.range.start_byte < region.end_byte && region.start_byte < location.range.end_byte
}

fn ratio(hits: usize, total: usize) -> Option<f64> {
    if total == 0 {
        None
    } else {
        Some(hits as f64 / total as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_policy_rejects_false_positives_above_limit() {
        let policy = GatePolicy {
            max_false_positives: 1,
        };
        assert!(policy.allows(0));
        assert!(policy.allows(1));
        assert!(!policy.allows(2));
    }
}
