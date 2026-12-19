use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use crate::diagnostic::{Finding, Location};
use crate::lang::{Language, RuleEntry};
use crate::rule::RuleShape;

use super::markers::{MarkerKind, ParsedMarker};
use super::{CorpusError, Expectation};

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

pub(super) struct Label {
    pattern: String,
    expect: Expectation,
    spans: LabelSpans,
}

impl Label {
    pub(super) fn pattern(&self) -> &str {
        &self.pattern
    }

    pub(super) fn expectation(&self) -> Expectation {
        self.expect
    }

    pub(super) fn shape(&self) -> RuleShape {
        match self.spans {
            LabelSpans::Single(_) => RuleShape::Single,
            LabelSpans::Pair { .. } => RuleShape::Pair,
        }
    }

    pub(super) fn matches(&self, finding: &Finding) -> bool {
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

struct PairLeft {
    pattern: String,
    expect: Expectation,
    span: Span,
}

enum LabelBuild {
    Single(Label),
    LeftOnly(PairLeft),
    RightOnly(Span),
    Complete(Label),
}

pub(super) fn build_labels(
    markers: Vec<ParsedMarker>,
    label_ids: &mut HashSet<String>,
    side_dir: &Path,
    language: Language,
    catalog: &[RuleEntry],
) -> Result<Vec<Label>, CorpusError> {
    let mut builds: BTreeMap<String, LabelBuild> = BTreeMap::new();
    let mut local_ids = HashSet::new();

    for marker in markers {
        let ParsedMarker {
            id,
            kind,
            path,
            start_byte,
            end_byte,
        } = marker;
        if local_ids.insert(id.clone()) && !label_ids.insert(id.clone()) {
            return Err(CorpusError::Invalid {
                path: side_dir.to_path_buf(),
                message: format!("duplicate label id `{id}`"),
            });
        }
        let span = Span {
            path,
            start_byte,
            end_byte,
        };
        let next = match (builds.remove(&id), kind) {
            (None, MarkerKind::Single { pattern, expect }) => LabelBuild::Single(Label {
                pattern,
                expect,
                spans: LabelSpans::Single(span),
            }),
            (Some(_), MarkerKind::Single { .. }) => {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!("duplicate label id `{id}`"),
                });
            }
            (None, MarkerKind::PairLeft { pattern, expect }) => LabelBuild::LeftOnly(PairLeft {
                pattern,
                expect,
                span,
            }),
            (Some(LabelBuild::Single(_)), MarkerKind::PairLeft { .. }) => {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!("label `{id}` mixes single and pair markers"),
                });
            }
            (
                Some(LabelBuild::LeftOnly(_) | LabelBuild::Complete(_)),
                MarkerKind::PairLeft { .. },
            ) => {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!("pair label `{id}` has duplicate left side"),
                });
            }
            (Some(LabelBuild::RightOnly(right)), MarkerKind::PairLeft { pattern, expect }) => {
                LabelBuild::Complete(Label {
                    pattern,
                    expect,
                    spans: LabelSpans::Pair { left: span, right },
                })
            }
            (None, MarkerKind::PairRight) => LabelBuild::RightOnly(span),
            (Some(LabelBuild::Single(_)), MarkerKind::PairRight) => {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!("label `{id}` mixes single and pair markers"),
                });
            }
            (Some(LabelBuild::RightOnly(_) | LabelBuild::Complete(_)), MarkerKind::PairRight) => {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!("pair label `{id}` has duplicate right side"),
                });
            }
            (
                Some(LabelBuild::LeftOnly(PairLeft {
                    pattern,
                    expect,
                    span: left,
                })),
                MarkerKind::PairRight,
            ) => LabelBuild::Complete(Label {
                pattern,
                expect,
                spans: LabelSpans::Pair { left, right: span },
            }),
        };
        builds.insert(id, next);
    }

    let mut labels = Vec::new();
    for (id, build) in builds {
        let label = match build {
            LabelBuild::Single(label) | LabelBuild::Complete(label) => label,
            LabelBuild::LeftOnly(_) => {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!("pair label `{id}` has no right side"),
                });
            }
            LabelBuild::RightOnly(_) => {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!("pair label `{id}` has no left side"),
                });
            }
        };
        for entry in catalog.iter().filter(|entry| {
            entry.rule.pattern() == label.pattern() && entry.scope.applies_to(language)
        }) {
            if entry.shape != label.shape() {
                return Err(CorpusError::Invalid {
                    path: side_dir.to_path_buf(),
                    message: format!(
                        "label for pattern `{}` does not match the location count of rule `{}`",
                        label.pattern(),
                        entry.rule.id()
                    ),
                });
            }
        }
        labels.push(label);
    }
    Ok(labels)
}
