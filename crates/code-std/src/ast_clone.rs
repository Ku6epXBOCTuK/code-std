use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tree_sitter::{Node, Tree};

use crate::clone::{CloneCandidate, CloneFile, CloneFinding, CloneKind, SpanRef, emit_findings};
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
    file: usize,
    start_byte: usize,
    end_byte: usize,
    nodes: usize,
}

struct PendingOccurrence {
    file: usize,
    start_byte: usize,
    end_byte: usize,
    nodes: usize,
    start_event: usize,
    end_event: usize,
}

struct Event {
    bytes: Vec<u8>,
    identifier_prev: Option<Option<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CanonicalKey {
    events: usize,
    nodes: usize,
    a: u64,
    b: u64,
}

#[derive(Clone, Copy, Default)]
struct HashValue {
    len: usize,
    a: u64,
    b: u64,
}

struct Powers {
    a: Vec<u64>,
    b: Vec<u64>,
}

struct EventTree {
    size: usize,
    nodes: Vec<HashValue>,
    powers: Powers,
}

const BASE_A: u64 = 0x100000001b3;
const BASE_B: u64 = 0x9e3779b185ebca87;
const HASH_A_OFFSET: u64 = 0xcbf29ce484222325;
const HASH_A_PRIME: u64 = 0x100000001b3;
const HASH_B_OFFSET: u64 = 0x84222325cbf29ce4;
const HASH_B_PRIME: u64 = 0x9e3779b185ebca87;

impl Powers {
    fn new(length: usize) -> Self {
        let mut a: Vec<u64> = vec![1; length + 1];
        let mut b: Vec<u64> = vec![1; length + 1];
        for index in 1..=length {
            a[index] = a[index - 1].wrapping_mul(BASE_A);
            b[index] = b[index - 1].wrapping_mul(BASE_B);
        }
        Self { a, b }
    }
}

impl HashValue {
    fn single(a: u64, b: u64) -> Self {
        Self { len: 1, a, b }
    }
}

fn combine(left: HashValue, right: HashValue, powers: &Powers) -> HashValue {
    HashValue {
        len: left.len + right.len,
        a: left
            .a
            .wrapping_mul(powers.a[right.len])
            .wrapping_add(right.a),
        b: left
            .b
            .wrapping_mul(powers.b[right.len])
            .wrapping_add(right.b),
    }
}

impl EventTree {
    fn new(leaves: Vec<HashValue>, powers: Powers) -> Self {
        let size = leaves.len().next_power_of_two().max(1);
        let mut nodes = vec![HashValue::default(); size * 2];
        nodes[size..size + leaves.len()].copy_from_slice(&leaves);
        for index in (1..size).rev() {
            nodes[index] = combine(nodes[index * 2], nodes[index * 2 + 1], &powers);
        }
        Self {
            size,
            nodes,
            powers,
        }
    }

    fn update(&mut self, index: usize, value: HashValue) {
        let mut node = self.size + index;
        self.nodes[node] = value;
        node /= 2;
        while node > 0 {
            self.nodes[node] =
                combine(self.nodes[node * 2], self.nodes[node * 2 + 1], &self.powers);
            node /= 2;
        }
    }

    fn query(&self, start: usize, end: usize) -> HashValue {
        let mut left = HashValue::default();
        let mut right = HashValue::default();
        let mut left_index = start + self.size;
        let mut right_index = end + self.size;
        while left_index < right_index {
            if left_index % 2 == 1 {
                left = combine(left, self.nodes[left_index], &self.powers);
                left_index += 1;
            }
            if right_index % 2 == 1 {
                right_index -= 1;
                right = combine(self.nodes[right_index], right, &self.powers);
            }
            left_index /= 2;
            right_index /= 2;
        }
        combine(left, right, &self.powers)
    }
}

fn hash_chunks(chunks: &[&[u8]]) -> (u64, u64) {
    let mut a = HASH_A_OFFSET;
    let mut b = HASH_B_OFFSET;
    for chunk in chunks {
        for byte in *chunk {
            a = (a ^ u64::from(*byte)).wrapping_mul(HASH_A_PRIME);
            b = (b ^ u64::from(*byte)).wrapping_mul(HASH_B_PRIME);
        }
    }
    (a, b)
}

fn identifier_event_hash(prefix: &[u8], active_delta: Option<u64>) -> (u64, u64) {
    let mut suffix = [0u8; 9];
    if let Some(delta) = active_delta {
        suffix[0] = 1;
        suffix[1..].copy_from_slice(&delta.to_le_bytes());
        hash_chunks(&[prefix, &suffix])
    } else {
        hash_chunks(&[prefix, &suffix[..1]])
    }
}

fn initial_event_hash(event: &Event) -> HashValue {
    let (a, b) = if event.identifier_prev.is_some() {
        identifier_event_hash(&event.bytes, None)
    } else {
        hash_chunks(&[&event.bytes])
    };
    HashValue::single(a, b)
}

fn write_field_kind(bytes: &mut Vec<u8>, field: Option<&str>, kind: &str) {
    match field {
        Some(name) => {
            bytes.push(b'f');
            write_bytes(bytes, name.as_bytes());
        }
        None => bytes.push(b'n'),
    }
    bytes.push(b'k');
    write_bytes(bytes, kind.as_bytes());
}

pub(crate) fn detect<S: Syntax>(
    rule: AstCloneRule,
    files: &[AstCloneInput<'_>],
) -> Result<Vec<CloneFinding>, AstCloneError> {
    let mut groups: BTreeMap<CanonicalKey, Vec<Occurrence>> = BTreeMap::new();
    for (file_index, file) in files.iter().enumerate() {
        let mut collector = EventCollector::new(file.source, file_index, rule.threshold);
        collector
            .collect::<S>(file.tree.root_node(), None)
            .map_err(|message| AstCloneError {
                path: file.path.to_path_buf(),
                message,
            })?;
        if collector.pending.is_empty() {
            continue;
        }
        collect_groups(&collector.events, &collector.pending, &mut groups);
    }

    let mut candidates = Vec::new();
    for occurrences in groups.values() {
        for left_index in 0..occurrences.len() {
            for right_index in left_index + 1..occurrences.len() {
                let left = &occurrences[left_index];
                let right = &occurrences[right_index];
                candidates.push(CloneCandidate {
                    kind: CloneKind::Ast { nodes: left.nodes },
                    left: SpanRef {
                        file: left.file,
                        start_byte: left.start_byte,
                        end_byte: left.end_byte,
                    },
                    right: SpanRef {
                        file: right.file,
                        start_byte: right.start_byte,
                        end_byte: right.end_byte,
                    },
                    total_span: left.nodes + right.nodes,
                    matched: left.nodes,
                });
            }
        }
    }
    let clone_files: Vec<CloneFile<'_>> = files
        .iter()
        .map(|file| CloneFile {
            file: file.file,
            source: file.source,
        })
        .collect();
    Ok(emit_findings(rule.meta, candidates, &clone_files))
}

fn collect_groups(
    events: &[Event],
    pending: &[PendingOccurrence],
    groups: &mut BTreeMap<CanonicalKey, Vec<Occurrence>>,
) {
    let powers = Powers::new(events.len());
    let leaves: Vec<HashValue> = events.iter().map(initial_event_hash).collect();
    let mut tree = EventTree::new(leaves, powers);
    let mut activations = Vec::new();
    for (event_index, event) in events.iter().enumerate() {
        if let Some(Some(prev)) = event.identifier_prev {
            activations.push((prev, event_index));
        }
    }
    activations.sort_by_key(|occurrence| std::cmp::Reverse(occurrence.0));
    let mut order: Vec<usize> = (0..pending.len()).collect();
    order.sort_by(|left, right| {
        pending[*right]
            .start_event
            .cmp(&pending[*left].start_event)
            .then_with(|| left.cmp(right))
    });
    let mut keys: Vec<Option<CanonicalKey>> = vec![None; pending.len()];
    let mut activation_index = 0usize;
    for pending_index in order {
        let start = pending[pending_index].start_event;
        while activation_index < activations.len() && activations[activation_index].0 >= start {
            let (prev, event_index) = activations[activation_index];
            let delta = (event_index - prev) as u64;
            let (a, b) = identifier_event_hash(&events[event_index].bytes, Some(delta));
            tree.update(event_index, HashValue::single(a, b));
            activation_index += 1;
        }
        let hash = tree.query(start, pending[pending_index].end_event);
        keys[pending_index] = Some(CanonicalKey {
            events: hash.len,
            nodes: pending[pending_index].nodes,
            a: hash.a,
            b: hash.b,
        });
    }
    for (index, occurrence) in pending.iter().enumerate() {
        let key = keys[index].expect("pending occurrence has a canonical key");
        groups.entry(key).or_default().push(Occurrence {
            file: occurrence.file,
            start_byte: occurrence.start_byte,
            end_byte: occurrence.end_byte,
            nodes: occurrence.nodes,
        });
    }
}

struct EventCollector<'a> {
    source: &'a str,
    file_index: usize,
    threshold: AstCloneThreshold,
    events: Vec<Event>,
    identifiers: BTreeMap<String, usize>,
    pending: Vec<PendingOccurrence>,
}

impl<'a> EventCollector<'a> {
    fn new(source: &'a str, file_index: usize, threshold: AstCloneThreshold) -> Self {
        Self {
            source,
            file_index,
            threshold,
            events: Vec::new(),
            identifiers: BTreeMap::new(),
            pending: Vec::new(),
        }
    }

    fn collect<S: Syntax>(&mut self, node: Node<'_>, field: Option<&str>) -> Result<usize, String> {
        let kind = node.kind();
        if S::is_skipped(kind) {
            return Ok(0);
        }
        if node.is_named()
            && let Some(literal) = S::literal_kind(kind)
        {
            let text = node_text::<S>(node, self.source)?;
            let literal = S::refine_literal(literal, text);
            let mut bytes = Vec::new();
            write_field_kind(&mut bytes, field, kind);
            bytes.push(b'l');
            bytes.push(literal.code());
            write_bytes(&mut bytes, text.as_bytes());
            let start_event = self.events.len();
            self.events.push(Event {
                bytes,
                identifier_prev: None,
            });
            let end_event = self.events.len();
            if self.threshold.allows(1) {
                self.push_pending(node, 1, start_event, end_event);
            }
            return Ok(1);
        }
        if node.child_count() == 0 {
            let text = node_text::<S>(node, self.source)?;
            if text.is_empty() {
                return Ok(0);
            }
            let Some(token_kind) = S::leaf_kind(node) else {
                return Err(unsupported_node::<S>(node));
            };
            let mut bytes = Vec::new();
            write_field_kind(&mut bytes, field, kind);
            let identifier_prev = match token_kind {
                TokenKind::Identifier => {
                    bytes.push(b'i');
                    let event_index = self.events.len();
                    let prev = self.identifiers.insert(text.to_owned(), event_index);
                    Some(prev)
                }
                TokenKind::Literal(literal) => {
                    bytes.push(b'l');
                    bytes.push(literal.code());
                    write_bytes(&mut bytes, text.as_bytes());
                    None
                }
                TokenKind::Symbol => {
                    bytes.push(b's');
                    write_bytes(&mut bytes, text.as_bytes());
                    None
                }
            };
            let start_event = self.events.len();
            self.events.push(Event {
                bytes,
                identifier_prev,
            });
            let end_event = self.events.len();
            if self.threshold.allows(1) {
                self.push_pending(node, 1, start_event, end_event);
            }
            return Ok(1);
        }

        let start_event = self.events.len();
        let mut bytes = Vec::new();
        write_field_kind(&mut bytes, field, kind);
        bytes.push(b'b');
        self.events.push(Event {
            bytes,
            identifier_prev: None,
        });
        let mut count = 1usize;
        let mut cursor = node.walk();
        for (index, child) in node.children(&mut cursor).enumerate() {
            let child_field = node.field_name_for_child(index as u32);
            count += self.collect::<S>(child, child_field)?;
        }
        self.events.push(Event {
            bytes: vec![b'c'],
            identifier_prev: None,
        });
        let end_event = self.events.len();
        if self.threshold.allows(count) {
            self.push_pending(node, count, start_event, end_event);
        }
        Ok(count)
    }

    fn push_pending(&mut self, node: Node<'_>, nodes: usize, start_event: usize, end_event: usize) {
        self.pending.push(PendingOccurrence {
            file: self.file_index,
            start_byte: node.start_byte(),
            end_byte: node.end_byte(),
            nodes,
            start_event,
            end_event,
        });
    }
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
