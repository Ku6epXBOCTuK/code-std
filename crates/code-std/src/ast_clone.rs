use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tree_sitter::{Node, Tree};

use crate::clone::{
    CloneCandidate, CloneFinding, CloneKind, location_from_bytes, suppress_and_emit,
};
use crate::diagnostic::Location;
use crate::rule::RuleMeta;
use crate::syntax::{Syntax, node_text, unsupported_node};
use crate::token::TokenKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AstCloneThreshold(usize);

impl AstCloneThreshold {
    pub(crate) const fn new(min_nodes: usize) -> Self {
        assert!(
            min_nodes >= 2,
            "AST clone threshold must be at least two nodes"
        );
        Self(min_nodes)
    }

    fn allows(self, nodes: usize) -> bool {
        nodes >= self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AstCloneRule {
    pub(crate) meta: RuleMeta,
    pub(crate) threshold: AstCloneThreshold,
}

pub(crate) struct AstCloneInput<'a> {
    pub(crate) path: &'a Path,
    pub(crate) file: &'a str,
    pub(crate) source: &'a str,
    pub(crate) tree: &'a Tree,
}

#[derive(Debug)]
pub(crate) struct AstCloneError {
    pub(crate) path: PathBuf,
    pub(crate) message: String,
}

struct Occurrence {
    location: Location,
    nodes: usize,
}

pub(crate) fn detect<S: Syntax>(
    rule: AstCloneRule,
    files: &[AstCloneInput<'_>],
) -> Result<Vec<CloneFinding>, AstCloneError> {
    let mut groups: BTreeMap<Vec<u8>, Vec<Occurrence>> = BTreeMap::new();
    for file in files {
        collect::<S>(file.tree.root_node(), file, rule.threshold, &mut groups).map_err(
            |message| AstCloneError {
                path: file.path.to_path_buf(),
                message,
            },
        )?;
    }

    let mut candidates = Vec::new();
    for occurrences in groups.values() {
        for left_index in 0..occurrences.len() {
            for right_index in left_index + 1..occurrences.len() {
                let left = &occurrences[left_index];
                let right = &occurrences[right_index];
                candidates.push(CloneCandidate {
                    kind: CloneKind::Ast { nodes: left.nodes },
                    left: left.location.clone(),
                    right: right.location.clone(),
                    total_span: left.nodes + right.nodes,
                    matched: left.nodes,
                });
            }
        }
    }
    Ok(suppress_and_emit(rule.meta, candidates))
}

fn collect<S: Syntax>(
    node: Node<'_>,
    file: &AstCloneInput<'_>,
    threshold: AstCloneThreshold,
    groups: &mut BTreeMap<Vec<u8>, Vec<Occurrence>>,
) -> Result<usize, String> {
    let kind = node.kind();
    if S::is_skipped(kind) {
        return Ok(0);
    }
    if node.is_named() && S::literal_kind(kind).is_some() {
        return Ok(1);
    }
    if node.child_count() == 0 {
        let text = node_text::<S>(node, file.source)?;
        if text.is_empty() {
            return Ok(0);
        }
        if S::leaf_kind(node).is_none() {
            return Err(unsupported_node::<S>(node));
        }
        return Ok(1);
    }

    let mut count = 1;
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        count += collect::<S>(child, file, threshold, groups)?;
    }
    if threshold.allows(count) {
        let canonical = canonicalize::<S>(node, file.source)?;
        groups.entry(canonical).or_default().push(Occurrence {
            location: location_from_bytes(
                file.file,
                file.source,
                node.start_byte(),
                node.end_byte(),
            ),
            nodes: count,
        });
    }
    Ok(count)
}

fn canonicalize<S: Syntax>(node: Node<'_>, source: &str) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    let mut identifiers = BTreeMap::new();
    write_node::<S>(node, None, source, &mut identifiers, &mut output)?;
    Ok(output)
}

fn write_node<S: Syntax>(
    node: Node<'_>,
    field: Option<&str>,
    source: &str,
    identifiers: &mut BTreeMap<String, u32>,
    output: &mut Vec<u8>,
) -> Result<(), String> {
    let kind = node.kind();
    if S::is_skipped(kind) {
        return Ok(());
    }

    let mut payload = Vec::new();
    write_kind(&mut payload, kind);
    if node.is_named()
        && let Some(literal) = S::literal_kind(kind)
    {
        let text = node_text::<S>(node, source)?;
        let literal = S::refine_literal(literal, text);
        payload.push(b'l');
        payload.push(literal.code());
        write_bytes(&mut payload, text.as_bytes());
    } else if node.child_count() == 0 {
        let text = node_text::<S>(node, source)?;
        if text.is_empty() {
            return Ok(());
        }
        let Some(token_kind) = S::leaf_kind(node) else {
            return Err(unsupported_node::<S>(node));
        };
        match token_kind {
            TokenKind::Identifier => {
                payload.push(b'i');
                let next = identifiers.len() as u32;
                let ordinal = *identifiers.entry(text.to_owned()).or_insert(next);
                payload.extend_from_slice(&ordinal.to_le_bytes());
            }
            TokenKind::Literal(literal) => {
                payload.push(b'l');
                payload.push(literal.code());
                write_bytes(&mut payload, text.as_bytes());
            }
            TokenKind::Symbol => {
                payload.push(b's');
                write_bytes(&mut payload, text.as_bytes());
            }
        }
    } else {
        let mut children = Vec::new();
        let mut child_count = 0usize;
        let mut cursor = node.walk();
        for (index, child) in node.children(&mut cursor).enumerate() {
            let mut child_output = Vec::new();
            write_node::<S>(
                child,
                node.field_name_for_child(index as u32),
                source,
                identifiers,
                &mut child_output,
            )?;
            if child_output.is_empty() {
                continue;
            }
            child_count += 1;
            children.extend_from_slice(&child_output);
        }
        payload.push(b'b');
        payload.extend_from_slice(&(child_count as u32).to_le_bytes());
        payload.extend_from_slice(&children);
    }

    match field {
        Some(field) => {
            output.push(b'f');
            write_bytes(output, field.as_bytes());
        }
        None => output.push(b'n'),
    }
    output.extend_from_slice(&payload);
    Ok(())
}

fn write_kind(output: &mut Vec<u8>, kind: &str) {
    output.push(b'k');
    write_bytes(output, kind.as_bytes());
}

fn write_bytes(output: &mut Vec<u8>, bytes: &[u8]) {
    output.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    output.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rust_findings(min_nodes: usize, files: &[(&str, &str)]) -> Vec<CloneFinding> {
        let trees: Vec<Tree> = files
            .iter()
            .map(|(_, source)| crate::lang::rust::parse(source).expect("parse Rust test source"))
            .collect();
        let inputs: Vec<AstCloneInput<'_>> = files
            .iter()
            .zip(&trees)
            .map(|((file, source), tree)| AstCloneInput {
                path: Path::new(*file),
                file,
                source,
                tree,
            })
            .collect();
        let rule = AstCloneRule {
            meta: RuleMeta {
                id: "test.rust-ast-clone",
                pattern: "ast-clone",
                severity: crate::diagnostic::Severity::Advisory,
                gate: None,
                test_policy: crate::rule::TestPolicy::AllCode,
            },
            threshold: AstCloneThreshold::new(min_nodes),
        };
        detect::<crate::lang::rust::Syntax>(rule, &inputs).expect("detect Rust AST clones")
    }

    fn typescript_findings(min_nodes: usize, files: &[(&str, &str)]) -> Vec<CloneFinding> {
        let trees: Vec<Tree> = files
            .iter()
            .map(|(file, source)| {
                crate::lang::typescript::parse(Path::new(file), source)
                    .expect("parse TypeScript test source")
            })
            .collect();
        let inputs: Vec<AstCloneInput<'_>> = files
            .iter()
            .zip(&trees)
            .map(|((file, source), tree)| AstCloneInput {
                path: Path::new(*file),
                file,
                source,
                tree,
            })
            .collect();
        let rule = AstCloneRule {
            meta: RuleMeta {
                id: "test.typescript-ast-clone",
                pattern: "ast-clone",
                severity: crate::diagnostic::Severity::Advisory,
                gate: None,
                test_policy: crate::rule::TestPolicy::AllCode,
            },
            threshold: AstCloneThreshold::new(min_nodes),
        };
        detect::<crate::lang::typescript::Syntax>(rule, &inputs)
            .expect("detect TypeScript AST clones")
    }

    fn has_root_pair(findings: &[CloneFinding], left: &str, right: &str) -> bool {
        findings.iter().any(|finding| {
            finding.left.file == left
                && finding.right.file == right
                && finding.left.range.start_byte == 0
                && finding.right.range.start_byte == 0
        })
    }

    #[test]
    fn identifier_renaming_requires_a_bijection() {
        let copy = rust_findings(
            2,
            &[
                ("left.rs", "fn f(a: i64, b: i64) -> i64 { a + a + b }\n"),
                ("right.rs", "fn g(x: i64, y: i64) -> i64 { x + x + y }\n"),
            ],
        );
        assert!(has_root_pair(&copy, "left.rs", "right.rs"));

        let mismatch = rust_findings(
            2,
            &[
                ("left.rs", "fn f(a: i64, b: i64) -> i64 { a + a + b }\n"),
                ("right.rs", "fn g(x: i64, y: i64) -> i64 { x + y + y }\n"),
            ],
        );
        assert!(!has_root_pair(&mismatch, "left.rs", "right.rs"));
    }

    #[test]
    fn literal_values_are_part_of_structural_equality() {
        let copy = typescript_findings(
            2,
            &[
                ("left.ts", "function f(a) {\n  return a > 2;\n}\n"),
                ("right.ts", "function g(x) {\n  return x > 2;\n}\n"),
            ],
        );
        assert!(has_root_pair(&copy, "left.ts", "right.ts"));

        let mismatch = typescript_findings(
            2,
            &[
                ("left.ts", "function f(a) {\n  return a > 2;\n}\n"),
                ("right.ts", "function g(x) {\n  return x > 3;\n}\n"),
            ],
        );
        assert!(!has_root_pair(&mismatch, "left.ts", "right.ts"));
    }

    #[test]
    fn comments_and_whitespace_do_not_change_the_canonical_form() {
        let findings = typescript_findings(
            2,
            &[
                ("left.ts", "function f(a) {\n  return a + 1;\n}\n"),
                ("right.ts", "/* note */ function g(x) { return x + 1; }\n"),
            ],
        );
        assert!(has_root_pair(&findings, "left.ts", "right.ts"));
    }

    #[test]
    fn contained_subtrees_are_suppressed_and_order_is_stable() {
        let source = "fn first(a: i64, b: i64) -> i64 {\n    let mut total = a;\n    total += b;\n    total\n}\n\nfn second(x: i64, y: i64) -> i64 {\n    let mut sum = x;\n    sum += y;\n    sum\n}\n";
        let first = rust_findings(20, &[("moved.rs", source)]);
        let second = rust_findings(20, &[("moved.rs", source)]);
        assert_eq!(first, second);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].left.file, "moved.rs");
        assert_eq!(first[0].right.file, "moved.rs");
        assert!(first[0].left.range.start_byte < first[0].right.range.start_byte);
    }
}
