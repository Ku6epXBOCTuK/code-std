use std::path::Path;

use super::{CorpusError, Expectation, require_tag};

pub(super) struct OpenLabel {
    id: String,
    kind: MarkerKind,
    start_byte: usize,
}

pub(super) enum MarkerKind {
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

pub(super) struct ParsedMarker {
    pub(super) id: String,
    pub(super) kind: MarkerKind,
    pub(super) path: String,
    pub(super) start_byte: usize,
    pub(super) end_byte: usize,
}

#[derive(Clone, Copy)]
enum MarkerSide {
    Left,
    Right,
}

pub(super) fn parse_markers(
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

fn marker_error(path: &Path, line_number: usize, message: &str) -> CorpusError {
    CorpusError::Invalid {
        path: path.to_path_buf(),
        message: format!("line {line_number}: {message}"),
    }
}
