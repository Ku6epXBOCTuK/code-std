use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read};

use crate::diagnostic::Finding;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LineRange {
    start: usize,
    end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChangeSet {
    files: BTreeMap<String, Vec<LineRange>>,
}

impl ChangeSet {
    pub(crate) fn allows(&self, finding: &Finding) -> bool {
        finding.locations().into_iter().any(|location| {
            self.files.get(&location.file).is_some_and(|ranges| {
                ranges
                    .iter()
                    .any(|range| intersects(&location.range, *range))
            })
        })
    }
}

fn intersects(range: &crate::diagnostic::Range, added: LineRange) -> bool {
    range.start_line <= added.end && added.start <= range.end_line
}

#[derive(Debug)]
pub(crate) enum DiffError {
    Io {
        source_label: String,
        source: io::Error,
    },
    Invalid {
        line: usize,
        message: String,
    },
}

impl fmt::Display for DiffError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io {
                source_label,
                source,
            } => write!(formatter, "cannot read diff `{source_label}`: {source}"),
            Self::Invalid { line, message } => {
                write!(formatter, "invalid diff at line {line}: {message}")
            }
        }
    }
}

impl std::error::Error for DiffError {}

pub(crate) fn load(path: &str) -> Result<ChangeSet, DiffError> {
    let text = if path == "-" {
        let mut text = String::new();
        io::stdin()
            .read_to_string(&mut text)
            .map_err(|source| DiffError::Io {
                source_label: "stdin".to_owned(),
                source,
            })?;
        text
    } else {
        fs::read_to_string(path).map_err(|source| DiffError::Io {
            source_label: path.to_owned(),
            source,
        })?
    };
    parse(&text)
}

pub(crate) fn parse(text: &str) -> Result<ChangeSet, DiffError> {
    let lines: Vec<&str> = text.lines().collect();
    let mut changes = ChangeSet {
        files: BTreeMap::new(),
    };
    let mut current_file: Option<String> = None;
    let mut saw_plus_header = false;
    let mut in_hunk = false;
    let mut old_remaining = 0usize;
    let mut new_remaining = 0usize;
    let mut new_line = 0usize;
    let mut index = 0usize;

    while index < lines.len() {
        let line = lines[index];
        let line_number = index + 1;
        if in_hunk {
            if old_remaining == 0 && new_remaining == 0 {
                in_hunk = false;
                continue;
            }
            if line.starts_with('\\') {
                index += 1;
                continue;
            }
            match line.chars().next() {
                Some('+') => {
                    if new_remaining == 0 {
                        return Err(invalid(line_number, "unexpected added line in hunk"));
                    }
                    if let Some(file) = &current_file {
                        add_line(&mut changes, file, new_line);
                    }
                    new_line += 1;
                    new_remaining -= 1;
                }
                Some('-') => {
                    if old_remaining == 0 {
                        return Err(invalid(line_number, "unexpected removed line in hunk"));
                    }
                    old_remaining -= 1;
                }
                Some(' ') => {
                    if old_remaining == 0 || new_remaining == 0 {
                        return Err(invalid(line_number, "unexpected context line in hunk"));
                    }
                    old_remaining -= 1;
                    new_remaining -= 1;
                    new_line += 1;
                }
                _ => {
                    return Err(invalid(line_number, "unexpected line inside hunk"));
                }
            }
            index += 1;
            continue;
        }

        if line.is_empty() {
            index += 1;
            continue;
        }
        if line.starts_with("diff --git ") {
            current_file = None;
            saw_plus_header = false;
            index += 1;
            continue;
        }
        if is_ignored_header(line) {
            index += 1;
            continue;
        }
        if line.starts_with("--- ") {
            index += 1;
            continue;
        }
        if let Some(rest) = line.strip_prefix("+++ ") {
            let target = parse_target_path(rest, line_number)?;
            current_file = match target.as_deref() {
                Some("/dev/null") | None => None,
                Some(path) => Some(path.to_owned()),
            };
            saw_plus_header = true;
            index += 1;
            continue;
        }
        if line.starts_with("@@ ") {
            if !saw_plus_header {
                return Err(invalid(line_number, "hunk without a +++ header"));
            }
            let (old_start, old_count, new_start, new_count) =
                parse_hunk_header(line, line_number)?;
            let _ = old_start;
            old_remaining = old_count;
            new_remaining = new_count;
            new_line = new_start;
            in_hunk = true;
            index += 1;
            continue;
        }
        if line.starts_with("rename from ")
            || line.starts_with("rename to ")
            || line.starts_with("copy from ")
            || line.starts_with("copy to ")
        {
            return Err(invalid(
                line_number,
                "rename and copy diffs are not supported",
            ));
        }
        if line.starts_with("Binary files ") || line == "GIT binary patch" {
            return Err(invalid(line_number, "binary diffs are not supported"));
        }
        return Err(invalid(line_number, "unrecognized diff line"));
    }

    if in_hunk && (old_remaining != 0 || new_remaining != 0) {
        return Err(invalid(lines.len(), "unterminated hunk"));
    }
    Ok(changes)
}

fn invalid(line: usize, message: &str) -> DiffError {
    DiffError::Invalid {
        line,
        message: message.to_owned(),
    }
}

fn is_ignored_header(line: &str) -> bool {
    line.starts_with("index ")
        || line.starts_with("old mode ")
        || line.starts_with("new mode ")
        || line.starts_with("new file mode ")
        || line.starts_with("deleted file mode ")
        || line.starts_with("similarity index ")
        || line.starts_with("dissimilarity index ")
}

fn parse_target_path(rest: &str, line: usize) -> Result<Option<String>, DiffError> {
    let path = rest.split('\t').next().unwrap_or(rest).trim();
    if path.is_empty() {
        return Err(invalid(line, "missing path after +++"));
    }
    if path.starts_with('"') {
        return Err(invalid(line, "quoted paths are not supported"));
    }
    if path == "/dev/null" {
        return Ok(Some("/dev/null".to_owned()));
    }
    let mut normalized = path.replace('\\', "/");
    if let Some(stripped) = normalized.strip_prefix("b/") {
        normalized = stripped.to_owned();
    }
    while let Some(stripped) = normalized.strip_prefix("./") {
        normalized = stripped.to_owned();
    }
    Ok(Some(normalized))
}

fn parse_hunk_header(
    line: &str,
    line_number: usize,
) -> Result<(usize, usize, usize, usize), DiffError> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 4 || tokens[0] != "@@" || !tokens[3].starts_with("@@") {
        return Err(invalid(line_number, "malformed hunk header"));
    }
    let old = tokens[1]
        .strip_prefix('-')
        .ok_or_else(|| invalid(line_number, "malformed old range in hunk header"))?;
    let new = tokens[2]
        .strip_prefix('+')
        .ok_or_else(|| invalid(line_number, "malformed new range in hunk header"))?;
    let (old_start, old_count) = parse_range(old, line_number)?;
    let (new_start, new_count) = parse_range(new, line_number)?;
    Ok((old_start, old_count, new_start, new_count))
}

fn parse_range(spec: &str, line_number: usize) -> Result<(usize, usize), DiffError> {
    let (start, count) = match spec.split_once(',') {
        Some((start, count)) => (start, count),
        None => (spec, "1"),
    };
    let start = start
        .parse::<usize>()
        .map_err(|_| invalid(line_number, "invalid range start in hunk header"))?;
    let count = count
        .parse::<usize>()
        .map_err(|_| invalid(line_number, "invalid range count in hunk header"))?;
    Ok((start, count))
}

fn add_line(changes: &mut ChangeSet, file: &str, line: usize) {
    let ranges = changes.files.entry(file.to_owned()).or_default();
    if let Some(last) = ranges.last_mut()
        && last.end + 1 == line
    {
        last.end = line;
        return;
    }
    ranges.push(LineRange {
        start: line,
        end: line,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_ranges(changes: &ChangeSet, file: &str) -> Vec<(usize, usize)> {
        changes
            .files
            .get(file)
            .map(|ranges| {
                ranges
                    .iter()
                    .map(|range| (range.start, range.end))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn parse_tracks_added_lines_and_ignores_removed_and_context() {
        let diff = concat!(
            "diff --git a/src/lib.rs b/src/lib.rs\n",
            "index 111..222 100644\n",
            "--- a/src/lib.rs\n",
            "+++ b/src/lib.rs\n",
            "@@ -1,3 +2,4 @@ fn sample()\n",
            " context\n",
            "-old\n",
            "+new one\n",
            "+new two\n",
            " context\n",
        );
        let changes = parse(diff).expect("parse diff");
        assert_eq!(line_ranges(&changes, "src/lib.rs"), vec![(3, 4)]);
    }

    #[test]
    fn parse_rejects_binary_and_rename_diffs() {
        let binary = "diff --git a/a.rs b/a.rs\nBinary files a/a.rs and b/a.rs differ\n";
        assert!(matches!(parse(binary), Err(DiffError::Invalid { .. })));
        let rename = "diff --git a/a.rs b/b.rs\nrename from a.rs\nrename to b.rs\n";
        assert!(matches!(parse(rename), Err(DiffError::Invalid { .. })));
    }
}
