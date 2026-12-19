use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::analysis::{self, AnalysisOptions, InputFile};
use crate::config;
use crate::diagnostic::{Finding, Location};
use crate::lang::{Language, RuleEntry};
use crate::rule::{CalibrationGate, RuleShape, Severity, TestPolicy};

const SCHEMA_VERSION: u32 = 1;
const REPORT_VERSION: u32 = 5;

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
    language: Language,
    category: Category,
    good: LoadedSide,
    bad: LoadedSide,
}

struct LoadedSide {
    findings: Vec<Finding>,
    labels: Vec<Label>,
}

struct Span {
    path: String,
    start_byte: usize,
    end_byte: usize,
}

impl Span {
    fn overlaps(&self, location: &Location) -> bool {
        location.file == self.path
            && location.range.start_byte < self.end_byte
            && self.start_byte < location.range.end_byte
    }
}

enum LabelSpans {
    Single(Span),
    Pair { left: Span, right: Span },
}

struct Label {
    pattern: String,
    expect: Expectation,
    spans: LabelSpans,
}

impl Label {
    fn shape(&self) -> RuleShape {
        match self.spans {
            LabelSpans::Single(_) => RuleShape::Single,
            LabelSpans::Pair { .. } => RuleShape::Pair,
        }
    }

    fn matches(&self, finding: &Finding) -> bool {
        let locations = finding.locations();
        match &self.spans {
            LabelSpans::Single(span) => locations.len() == 1 && span.overlaps(locations[0]),
            LabelSpans::Pair { left, right } => {
                if locations.len() < 2 {
                    return false;
                }
                locations
                    .iter()
                    .enumerate()
                    .any(|(left_index, left_location)| {
                        locations
                            .iter()
                            .enumerate()
                            .any(|(right_index, right_location)| {
                                left_index != right_index
                                    && ((left.overlaps(left_location)
                                        && right.overlaps(right_location))
                                        || (left.overlaps(right_location)
                                            && right.overlaps(left_location)))
                            })
                    })
            }
        }
    }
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
    labels: usize,
    clean_labels: usize,
    true_positives: usize,
    false_positives: usize,
    false_negatives: usize,
    precision: Option<f64>,
    recall: Option<f64>,
    test_policy: TestPolicy,
    #[serde(skip_serializing_if = "Option::is_none")]
    gate: Option<CalibrationGate>,
}

impl CalibrationReport {
    pub(crate) fn gate_failure(&self) -> Option<String> {
        for rule in &self.rules {
            let Some(gate) = rule.gate else {
                if rule.labels > 0
                    && rule.clean_labels > 0
                    && rule.true_positives > 0
                    && rule.false_negatives == 0
                    && CalibrationGate::ZERO.allows(rule.false_positives)
                {
                    return Some(format!(
                        "rule `{}` passes calibration but is not blocking",
                        rule.rule_id
                    ));
                }
                continue;
            };
            if rule.labels == 0 {
                return Some(format!(
                    "rule `{}` declares blocking gate without calibration labels",
                    rule.rule_id
                ));
            }
            if rule.clean_labels == 0 {
                return Some(format!(
                    "rule `{}` declares blocking gate without clean calibration labels",
                    rule.rule_id
                ));
            }
            if rule.true_positives == 0 {
                return Some(format!(
                    "rule `{}` declares blocking gate without labeled findings",
                    rule.rule_id
                ));
            }
            if rule.false_negatives > 0 {
                return Some(format!(
                    "rule `{}` failed blocking gate: {} false negatives",
                    rule.rule_id, rule.false_negatives
                ));
            }
            if !gate.allows(rule.false_positives) {
                return Some(format!(
                    "rule `{}` failed blocking gate: {} false positives, limit {}",
                    rule.rule_id, rule.false_positives, gate.max_false_positives
                ));
            }
        }
        None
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
    let mut label_ids = HashSet::new();
    let good = load_side(
        &case_dir.join("good"),
        SideKind::Good,
        metadata.language,
        &mut label_ids,
    )?;
    let bad = load_side(
        &case_dir.join("bad"),
        SideKind::Bad,
        metadata.language,
        &mut label_ids,
    )?;

    Ok(LoadedCase {
        language: metadata.language,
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
    label_ids: &mut HashSet<String>,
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

    let mut markers = Vec::new();
    for (relative, path) in &file_paths {
        let source = fs::read_to_string(path).map_err(|source| CorpusError::Io {
            path: path.clone(),
            source,
        })?;
        markers.extend(parse_markers(relative, &source, path)?);
    }
    let labels = build_labels(markers, label_ids, side_dir, language)?;

    if labels.is_empty() {
        return Err(CorpusError::Invalid {
            path: side_dir.to_path_buf(),
            message: "side has no corpus labels".to_owned(),
        });
    }
    match kind {
        SideKind::Good => {
            if let Some(label) = labels
                .iter()
                .find(|label| label.expect == Expectation::Finding)
            {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!(
                        "good side has a finding label for pattern `{}`",
                        label.pattern
                    ),
                });
            }
        }
        SideKind::Bad => {
            if !labels
                .iter()
                .any(|label| label.expect == Expectation::Finding)
            {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: "bad side has no finding label".to_owned(),
                });
            }
        }
    }

    Ok(LoadedSide {
        findings: analysis.findings,
        labels,
    })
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

struct OpenLabel {
    id: String,
    kind: MarkerKind,
    start_byte: usize,
}

enum MarkerKind {
    Single {
        pattern: String,
        expect: Expectation,
    },
    PairLeft {
        pattern: String,
        expect: Expectation,
    },
    PairRight,
}

struct ParsedMarker {
    id: String,
    kind: MarkerKind,
    path: String,
    start_byte: usize,
    end_byte: usize,
}

#[derive(Clone, Copy)]
enum MarkerSide {
    Left,
    Right,
}

fn parse_markers(
    relative: &str,
    source: &str,
    path: &Path,
) -> Result<Vec<ParsedMarker>, CorpusError> {
    let mut markers = Vec::new();
    let mut open: Option<OpenLabel> = None;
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
                let Some(id) = tokens.get(4).copied() else {
                    return Err(marker_error(
                        path,
                        line_number,
                        "expected `// NOTE: corpus begin <id> pattern=<tag> expect=<finding|clean>`",
                    ));
                };
                require_tag(path, "region id", id)?;
                if open.is_some() {
                    return Err(marker_error(path, line_number, "nested region"));
                }
                let kind = parse_begin_fields(path, line_number, &tokens[5..])?;
                open = Some(OpenLabel {
                    id: id.to_owned(),
                    kind,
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
                markers.push(ParsedMarker {
                    id: current.id,
                    kind: current.kind,
                    path: relative.to_owned(),
                    start_byte: current.start_byte,
                    end_byte: line_start,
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
    Ok(markers)
}

fn parse_begin_fields(
    path: &Path,
    line_number: usize,
    tokens: &[&str],
) -> Result<MarkerKind, CorpusError> {
    let mut side: Option<MarkerSide> = None;
    let mut pattern: Option<String> = None;
    let mut expect: Option<Expectation> = None;

    for token in tokens {
        let Some((key, value)) = token.split_once('=') else {
            return Err(marker_error(
                path,
                line_number,
                &format!("unexpected marker field `{token}`"),
            ));
        };
        match key {
            "side" => {
                if side.is_some() {
                    return Err(marker_error(path, line_number, "duplicate `side` field"));
                }
                side = Some(match value {
                    "left" => MarkerSide::Left,
                    "right" => MarkerSide::Right,
                    _ => {
                        return Err(marker_error(
                            path,
                            line_number,
                            "expected `side=left` or `side=right`",
                        ));
                    }
                });
            }
            "pattern" => {
                if pattern.is_some() {
                    return Err(marker_error(path, line_number, "duplicate `pattern` field"));
                }
                require_tag(path, "pattern", value)?;
                pattern = Some(value.to_owned());
            }
            "expect" => {
                if expect.is_some() {
                    return Err(marker_error(path, line_number, "duplicate `expect` field"));
                }
                expect = Some(match value {
                    "finding" => Expectation::Finding,
                    "clean" => Expectation::Clean,
                    _ => {
                        return Err(marker_error(
                            path,
                            line_number,
                            "expected `expect=finding` or `expect=clean`",
                        ));
                    }
                });
            }
            _ => {
                return Err(marker_error(
                    path,
                    line_number,
                    &format!("unknown marker field `{key}`"),
                ));
            }
        }
    }

    match side {
        None => {
            let pattern = pattern.ok_or_else(|| {
                marker_error(
                    path,
                    line_number,
                    "expected `// NOTE: corpus begin <id> pattern=<tag> expect=<finding|clean>`",
                )
            })?;
            let expect = expect.ok_or_else(|| {
                marker_error(
                    path,
                    line_number,
                    "expected `// NOTE: corpus begin <id> pattern=<tag> expect=<finding|clean>`",
                )
            })?;
            Ok(MarkerKind::Single { pattern, expect })
        }
        Some(MarkerSide::Left) => {
            let pattern = pattern.ok_or_else(|| {
                marker_error(
                    path,
                    line_number,
                    "expected `side=left` with `pattern=<tag>` and `expect=<finding|clean>`",
                )
            })?;
            let expect = expect.ok_or_else(|| {
                marker_error(
                    path,
                    line_number,
                    "expected `side=left` with `pattern=<tag>` and `expect=<finding|clean>`",
                )
            })?;
            Ok(MarkerKind::PairLeft { pattern, expect })
        }
        Some(MarkerSide::Right) => {
            if pattern.is_some() || expect.is_some() {
                return Err(marker_error(
                    path,
                    line_number,
                    "right side must not declare `pattern` or `expect`",
                ));
            }
            Ok(MarkerKind::PairRight)
        }
    }
}

enum LabelBuild {
    Single(Label),
    Pair {
        left: Option<(String, Expectation, Span)>,
        right: Option<Span>,
    },
}

fn build_labels(
    markers: Vec<ParsedMarker>,
    label_ids: &mut HashSet<String>,
    side_dir: &Path,
    language: Language,
) -> Result<Vec<Label>, CorpusError> {
    let mut builds: BTreeMap<String, LabelBuild> = BTreeMap::new();
    let mut local_ids = HashSet::new();

    for marker in markers {
        let id = marker.id;
        if local_ids.insert(id.clone()) && !label_ids.insert(id.clone()) {
            return Err(CorpusError::Invalid {
                path: side_dir.to_path_buf(),
                message: format!("duplicate label id `{id}`"),
            });
        }
        let span = Span {
            path: marker.path,
            start_byte: marker.start_byte,
            end_byte: marker.end_byte,
        };
        match marker.kind {
            MarkerKind::Single { pattern, expect } => {
                if builds.contains_key(&id) {
                    return Err(CorpusError::Invalid {
                        path: side_dir.to_path_buf(),
                        message: format!("duplicate label id `{id}`"),
                    });
                }
                builds.insert(
                    id,
                    LabelBuild::Single(Label {
                        pattern,
                        expect,
                        spans: LabelSpans::Single(span),
                    }),
                );
            }
            MarkerKind::PairLeft { pattern, expect } => match builds.entry(id.clone()) {
                Entry::Vacant(entry) => {
                    entry.insert(LabelBuild::Pair {
                        left: Some((pattern, expect, span)),
                        right: None,
                    });
                }
                Entry::Occupied(mut entry) => match entry.get_mut() {
                    LabelBuild::Pair { left, .. } => {
                        if left.is_some() {
                            return Err(CorpusError::Invalid {
                                path: side_dir.to_path_buf(),
                                message: format!("pair label `{id}` has duplicate left side"),
                            });
                        }
                        *left = Some((pattern, expect, span));
                    }
                    LabelBuild::Single(_) => {
                        return Err(CorpusError::Invalid {
                            path: side_dir.to_path_buf(),
                            message: format!("label `{id}` mixes single and pair markers"),
                        });
                    }
                },
            },
            MarkerKind::PairRight => match builds.entry(id.clone()) {
                Entry::Vacant(entry) => {
                    entry.insert(LabelBuild::Pair {
                        left: None,
                        right: Some(span),
                    });
                }
                Entry::Occupied(mut entry) => match entry.get_mut() {
                    LabelBuild::Pair { right, .. } => {
                        if right.is_some() {
                            return Err(CorpusError::Invalid {
                                path: side_dir.to_path_buf(),
                                message: format!("pair label `{id}` has duplicate right side"),
                            });
                        }
                        *right = Some(span);
                    }
                    LabelBuild::Single(_) => {
                        return Err(CorpusError::Invalid {
                            path: side_dir.to_path_buf(),
                            message: format!("label `{id}` mixes single and pair markers"),
                        });
                    }
                },
            },
        }
    }

    let catalog = crate::lang::inventory();
    let mut labels = Vec::new();
    for (id, build) in builds {
        let label = match build {
            LabelBuild::Single(label) => label,
            LabelBuild::Pair {
                left: Some((pattern, expect, left)),
                right: Some(right),
            } => Label {
                pattern,
                expect,
                spans: LabelSpans::Pair { left, right },
            },
            LabelBuild::Pair {
                left: Some(_),
                right: None,
            } => {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!("pair label `{id}` has no right side"),
                });
            }
            LabelBuild::Pair {
                left: None,
                right: Some(_),
            } => {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!("pair label `{id}` has no left side"),
                });
            }
            LabelBuild::Pair {
                left: None,
                right: None,
            } => {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!("pair label `{id}` has no spans"),
                });
            }
        };
        for entry in catalog.iter().filter(|entry| {
            entry.rule.pattern() == label.pattern && entry.scope.applies_to(language)
        }) {
            if entry.shape != label.shape() {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!(
                        "label for pattern `{}` does not match the location count of rule `{}`",
                        label.pattern,
                        entry.rule.id()
                    ),
                });
            }
        }
        labels.push(label);
    }
    Ok(labels)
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
    let rules: Vec<RuleReport> = crate::lang::inventory()
        .into_iter()
        .map(|entry| evaluate_rule(entry, cases))
        .collect();
    CalibrationReport {
        version: REPORT_VERSION,
        cases: cases.len(),
        categories,
        rules,
    }
}

fn evaluate_rule(entry: RuleEntry, cases: &[LoadedCase]) -> RuleReport {
    let mut labels = 0usize;
    let mut clean_labels = 0usize;
    let mut true_positives = 0usize;
    let mut false_positives = 0usize;
    let mut false_negatives = 0usize;

    for case in cases {
        if !entry.scope.applies_to(case.language) {
            continue;
        }
        for side in [&case.good, &case.bad] {
            for label in side.labels.iter().filter(|label| {
                label.pattern == entry.rule.pattern() && label.shape() == entry.shape
            }) {
                labels += 1;
                let matched = side
                    .findings
                    .iter()
                    .filter(|finding| {
                        finding.rule.id() == entry.rule.id() && label.matches(finding)
                    })
                    .count();
                match label.expect {
                    Expectation::Clean => {
                        clean_labels += 1;
                        false_positives += matched;
                    }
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
        rule_id: entry.rule.id().to_owned(),
        pattern: entry.rule.pattern().to_owned(),
        severity: entry.rule.policy().severity(),
        labels,
        clean_labels,
        true_positives,
        false_positives,
        false_negatives,
        precision: ratio(true_positives, true_positives + false_positives),
        recall: ratio(true_positives, true_positives + false_negatives),
        test_policy: entry.rule.test_policy(),
        gate: entry.rule.policy().calibration_gate(),
    }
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

    fn calibration_report(rule_id: &str, gate: Option<CalibrationGate>) -> CalibrationReport {
        CalibrationReport {
            version: REPORT_VERSION,
            cases: 1,
            categories: BTreeMap::new(),
            rules: vec![RuleReport {
                rule_id: rule_id.to_owned(),
                pattern: "unwrap".to_owned(),
                severity: Severity::Advisory,
                labels: 2,
                clean_labels: 1,
                true_positives: 1,
                false_positives: 0,
                false_negatives: 0,
                precision: Some(1.0),
                recall: Some(1.0),
                test_policy: TestPolicy::SkipTests,
                gate,
            }],
        }
    }

    #[test]
    fn calibration_gate_rejects_false_positives_above_limit() {
        let gate = CalibrationGate {
            max_false_positives: 1,
        };
        assert!(gate.allows(0));
        assert!(gate.allows(1));
        assert!(!gate.allows(2));
    }

    #[test]
    fn advisory_rule_that_passes_calibration_fails_gate() {
        let report = calibration_report("rust.unwrap", None);
        assert_eq!(
            report.gate_failure().as_deref(),
            Some("rule `rust.unwrap` passes calibration but is not blocking")
        );
    }

    #[test]
    fn advisory_rule_with_false_positives_does_not_fail_gate() {
        let mut report = calibration_report("rust.unwrap", None);
        report.rules[0].false_positives = 1;
        assert_eq!(report.gate_failure(), None);
    }
}
