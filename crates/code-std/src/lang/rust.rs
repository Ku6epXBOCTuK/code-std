use tree_sitter::{Node, Tree};

use crate::clone::{CloneRule, CloneThreshold, CloneUnit};
use crate::diagnostic::{Diagnostic, LineIndex, Range};
use crate::lang::analysis;
use crate::lang::{FileRole, RuleDescriptor};
use crate::metrics::{self, EscapeKind, FileAnalysis, FunctionKind, MetricKind, MetricRule};
#[cfg(test)]
use crate::metrics::{FunctionMetricRow, MetricRow};
use crate::rule::{
    RUST_BRANCH_COUNT, RUST_COGNITIVE_COMPLEXITY, RUST_EXPECT, RUST_FUNCTION_LENGTH,
    RUST_LINT_WITHOUT_REASON, RUST_NESTING_DEPTH, RUST_PARAMETER_COUNT, RUST_TOKEN_CLONE,
    RUST_UNWRAP, TestPolicy,
};
use crate::rust_attributes::{self, LintSuppressionKind};
use crate::token::{LiteralKind, TokenKind};

const COGNITIVE_RULE: MetricRule = MetricRule {
    rule: &RUST_COGNITIVE_COMPLEXITY,
    metric: MetricKind::CognitiveComplexity,
    max: metrics::threshold(15),
};

const NESTING_RULE: MetricRule = MetricRule {
    rule: &RUST_NESTING_DEPTH,
    metric: MetricKind::NestingDepth,
    max: None,
};

const LENGTH_RULE: MetricRule = MetricRule {
    rule: &RUST_FUNCTION_LENGTH,
    metric: MetricKind::FunctionLength,
    max: None,
};

const PARAMETER_RULE: MetricRule = MetricRule {
    rule: &RUST_PARAMETER_COUNT,
    metric: MetricKind::ParameterCount,
    max: None,
};

const BRANCH_RULE: MetricRule = MetricRule {
    rule: &RUST_BRANCH_COUNT,
    metric: MetricKind::BranchCount,
    max: None,
};

pub(crate) const CLONE_RULE: CloneRule = CloneRule {
    rule: &RUST_TOKEN_CLONE,
    threshold: CloneThreshold::new(80, 20, 85),
};

pub(crate) static RULES: [RuleDescriptor; 8] = [
    RuleDescriptor::Single(&RUST_EXPECT),
    RuleDescriptor::Single(&RUST_UNWRAP),
    RuleDescriptor::Single(&RUST_LINT_WITHOUT_REASON),
    RuleDescriptor::Metric(BRANCH_RULE),
    RuleDescriptor::Metric(COGNITIVE_RULE),
    RuleDescriptor::Metric(LENGTH_RULE),
    RuleDescriptor::Metric(NESTING_RULE),
    RuleDescriptor::Metric(PARAMETER_RULE),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodeScope {
    Production,
    Test,
}

pub(crate) fn parse(source: &str) -> Result<Tree, String> {
    analysis::parse_tree(tree_sitter_rust::LANGUAGE.into(), "Rust", source)
}

pub(crate) fn analyze(
    file: &str,
    source: &str,
    tree: &Tree,
    index: &LineIndex,
    role: FileRole,
) -> FileAnalysis {
    analysis::analyze::<Syntax>(file, source, tree, index, role, &RULES)
}

impl analysis::MetricSyntax for Syntax {
    type Scope = CodeScope;

    fn root_scope(role: FileRole) -> Self::Scope {
        match role {
            FileRole::TestOnly => CodeScope::Test,
            FileRole::Production | FileRole::Untracked => CodeScope::Production,
        }
    }

    fn child_scope(inherited: Self::Scope, node: Node<'_>, source: &str) -> Self::Scope {
        if inherited == CodeScope::Test || rust_attributes::is_test_only(node, source) {
            CodeScope::Test
        } else {
            CodeScope::Production
        }
    }

    fn node_role(node: Node<'_>, source: &str) -> analysis::NodeRole {
        if is_function_node(node) {
            return analysis::NodeRole::Function;
        }
        match node.kind() {
            "if_expression" => analysis::NodeRole::If,
            "else_clause" => analysis::NodeRole::ElseClause,
            "match_expression" => analysis::NodeRole::Switch,
            "loop_expression" | "while_expression" | "for_expression" => {
                analysis::NodeRole::NestedBody
            }
            "binary_expression" if analysis::logical_operator(node, source).is_some() => {
                analysis::NodeRole::Logical
            }
            "call_expression" => analysis::NodeRole::Call,
            _ => analysis::NodeRole::Other,
        }
    }

    fn is_arm(kind: &str) -> bool {
        kind == "match_arm"
    }

    fn function_kind(node: Node<'_>) -> FunctionKind {
        if node.kind() == "closure_expression" {
            FunctionKind::Closure
        } else {
            FunctionKind::Function
        }
    }

    fn function_name(node: Node<'_>, source: &str, kind: FunctionKind, range: &Range) -> String {
        if kind == FunctionKind::Closure {
            metrics::synthetic_name("closure", range)
        } else {
            node.child_by_field_name("name")
                .and_then(|name| name.utf8_text(source.as_bytes()).ok())
                .map(str::to_owned)
                .unwrap_or_else(|| metrics::synthetic_name("function", range))
        }
    }

    fn parameter_count(node: Node<'_>) -> usize {
        function_parameter_count(node)
    }

    fn record_node(
        node: Node<'_>,
        context: &mut analysis::RecordContext<'_>,
        scope: CodeScope,
    ) -> Vec<EscapeKind> {
        let mut events = Vec::new();
        match node.kind() {
            "call_expression" => {
                if let Some(function) = node.child_by_field_name("function")
                    && function.kind() == "field_expression"
                    && let Some(field) = function.child_by_field_name("field")
                    && let Ok(method) = field.utf8_text(context.source.as_bytes())
                {
                    let (rule, kind, message) = match method {
                        "unwrap" => (
                            &RUST_UNWRAP,
                            EscapeKind::Unwrap,
                            "`unwrap()` can panic; handle the value explicitly",
                        ),
                        "expect" => (
                            &RUST_EXPECT,
                            EscapeKind::Expect,
                            "`expect()` can panic; handle the value explicitly",
                        ),
                        _ => return events,
                    };
                    events.push(kind);
                    if !(scope == CodeScope::Test && rule.test_policy() == TestPolicy::SkipTests) {
                        context.diagnostics.push(Diagnostic::new(
                            rule,
                            context.file,
                            context.source,
                            context.index,
                            node.start_byte(),
                            node.end_byte(),
                            message,
                        ));
                    }
                }
            }
            "macro_invocation" => {
                if is_panic_macro(node, context.source) {
                    events.push(EscapeKind::Panic);
                }
            }
            "unsafe" => {
                if !node.is_named() {
                    events.push(EscapeKind::Unsafe);
                }
            }
            "attribute_item" | "inner_attribute_item" => {
                if let Some(suppression) = rust_attributes::lint_suppression(node, context.source) {
                    let kind = match suppression.kind {
                        LintSuppressionKind::Allow => EscapeKind::Allow,
                        LintSuppressionKind::Expect => EscapeKind::LintExpect,
                    };
                    events.push(kind);
                    if !suppression.has_reason {
                        let path = suppression.kind.name();
                        context.diagnostics.push(Diagnostic::new(
                            &RUST_LINT_WITHOUT_REASON,
                            context.file,
                            context.source,
                            context.index,
                            node.start_byte(),
                            node.end_byte(),
                            &format!("`#[{path}]` has no reason; add `reason = \"...\"`"),
                        ));
                    }
                }
            }
            _ => {}
        }
        events
    }
}

fn is_function_node(node: Node<'_>) -> bool {
    matches!(node.kind(), "function_item" | "closure_expression")
}

fn function_parameter_count(node: Node<'_>) -> usize {
    let Some(parameters) = node.child_by_field_name("parameters") else {
        return 0;
    };
    if node.kind() == "closure_expression" {
        let mut cursor = parameters.walk();
        return parameters.named_children(&mut cursor).count();
    }
    let mut count = 0usize;
    let mut cursor = parameters.walk();
    for child in parameters.named_children(&mut cursor) {
        if matches!(child.kind(), "parameter" | "variadic_parameter") {
            count += 1;
        }
    }
    count
}

fn panic_macro_name(node: Node<'_>, source: &str) -> Option<String> {
    let macro_node = node.child_by_field_name("macro")?;
    let text = macro_node.utf8_text(source.as_bytes()).ok()?;
    Some(text.chars().filter(|ch| !ch.is_whitespace()).collect())
}

fn is_panic_macro(node: Node<'_>, source: &str) -> bool {
    panic_macro_name(node, source).is_some_and(|name| name == "panic" || name.ends_with("::panic"))
}

pub(crate) struct Syntax;

impl crate::syntax::Syntax for Syntax {
    fn language_name() -> &'static str {
        "Rust"
    }

    fn is_skipped(kind: &str) -> bool {
        matches!(
            kind,
            "line_comment"
                | "block_comment"
                | "doc_comment"
                | "inner_doc_comment_marker"
                | "outer_doc_comment_marker"
                | "shebang"
        )
    }

    fn literal_kind(kind: &str) -> Option<LiteralKind> {
        match kind {
            "integer_literal" | "float_literal" => Some(LiteralKind::Number),
            "boolean_literal" => Some(LiteralKind::Bool),
            "char_literal" => Some(LiteralKind::Character),
            "string_literal" | "raw_string_literal" => Some(LiteralKind::String),
            _ => None,
        }
    }

    fn refine_literal(kind: LiteralKind, text: &str) -> LiteralKind {
        match kind {
            LiteralKind::Character | LiteralKind::String
                if text.starts_with("b\"") || text.starts_with("br") || text.starts_with("b'") =>
            {
                LiteralKind::Byte
            }
            other => other,
        }
    }

    fn leaf_kind(node: Node<'_>) -> Option<TokenKind> {
        let kind = node.kind();
        if !node.is_named() {
            return Some(TokenKind::Symbol);
        }
        if matches!(
            kind,
            "identifier"
                | "type_identifier"
                | "field_identifier"
                | "shorthand_field_identifier"
                | "metavariable"
                | "lifetime"
        ) {
            Some(TokenKind::Identifier)
        } else if matches!(
            kind,
            "empty_statement"
                | "fragment_specifier"
                | "never_type"
                | "remaining_field_pattern"
                | "unit_expression"
                | "unit_type"
                | "crate"
                | "mutable_specifier"
                | "primitive_type"
                | "self"
                | "super"
        ) {
            Some(TokenKind::Symbol)
        } else {
            None
        }
    }
}

pub(crate) fn clone_units(
    source: &str,
    tree: &Tree,
    role: FileRole,
    test_policy: TestPolicy,
    min_nodes: usize,
) -> Vec<CloneUnit> {
    let mut units = Vec::new();
    if test_policy == TestPolicy::SkipTests && role == FileRole::TestOnly {
        return units;
    }
    collect_clone_units(
        tree.root_node(),
        source,
        test_policy,
        false,
        min_nodes,
        &mut units,
    );
    units.sort();
    units.dedup();
    units
}

fn collect_clone_units(
    node: Node<'_>,
    source: &str,
    test_policy: TestPolicy,
    inherited_test: bool,
    min_nodes: usize,
    units: &mut Vec<CloneUnit>,
) {
    let in_test = inherited_test
        || (test_policy == TestPolicy::SkipTests && rust_attributes::is_test_only(node, source));
    if is_clone_unit_node(node)
        && !is_direct_function_body(node)
        && !in_test
        && crate::syntax::named_node_count::<Syntax>(node) >= min_nodes
    {
        units.push(CloneUnit {
            start_byte: node.start_byte(),
            end_byte: node.end_byte(),
        });
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_clone_units(child, source, test_policy, in_test, min_nodes, units);
    }
}

fn is_clone_unit_node(node: Node<'_>) -> bool {
    matches!(node.kind(), "function_item" | "impl_item" | "block")
}

fn is_direct_function_body(node: Node<'_>) -> bool {
    if node.kind() != "block" {
        return false;
    }
    let Some(parent) = node.parent() else {
        return false;
    };
    if !matches!(parent.kind(), "function_item" | "closure_expression") {
        return false;
    }
    parent
        .child_by_field_name("body")
        .is_some_and(|body| body.id() == node.id())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze_source(source: &str) -> FileAnalysis {
        let tree = parse(source).expect("parse Rust source");
        let index = LineIndex::new(source);
        analyze("test.rs", source, &tree, &index, FileRole::Untracked)
    }

    fn function_row<'a>(analysis: &'a FileAnalysis, name: &str) -> &'a FunctionMetricRow {
        analysis
            .metrics
            .iter()
            .find_map(|row| match row {
                MetricRow::Function(row) if row.name == name => Some(row),
                _ => None,
            })
            .expect("function metric row")
    }

    #[test]
    fn cognitive_complexity_counts_nesting_else_if_and_else() {
        let source = "fn choose(a: bool, b: bool, c: bool) -> u32 {\n\
if a {\n\
if b { 1 } else { 2 }\n\
} else if c {\n\
3\n\
} else {\n\
4\n\
}\n\
}\n";
        let analysis = analyze_source(source);
        let row = function_row(&analysis, "choose");
        assert_eq!(row.parameter_count, 3);
        assert_eq!(row.cognitive_complexity, 6);
        assert_eq!(row.branch_count, 5);
        assert_eq!(row.nesting_depth, 2);
    }

    #[test]
    fn logical_operator_runs_add_cognitive_complexity_without_nesting() {
        let source = "fn chained(a: bool, b: bool, c: bool) -> bool { a && b && c }\n\
fn mixed(a: bool, b: bool, c: bool) -> bool { a && b || c }\n";
        let analysis = analyze_source(source);
        assert_eq!(function_row(&analysis, "chained").cognitive_complexity, 1);
        assert_eq!(function_row(&analysis, "mixed").cognitive_complexity, 2);
        assert_eq!(function_row(&analysis, "mixed").nesting_depth, 0);
    }

    #[test]
    fn direct_recursion_adds_one_cognitive_increment() {
        let source = "fn countdown(n: u32) -> u32 {\n\
if n == 0 { 0 } else { countdown(n - 1) }\n\
}\n";
        let analysis = analyze_source(source);
        assert_eq!(function_row(&analysis, "countdown").cognitive_complexity, 3);
    }

    #[test]
    fn reasonless_lint_attributes_emit_a_finding_and_reasons_are_counted() {
        let source = "#[allow(dead_code)]\nfn first() {}\n\
#[allow(dead_code, reason = \"kept for tests\")]\nfn second() {}\n";
        let analysis = analyze_source(source);
        let findings: Vec<&Diagnostic> = analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.rule.id() == RUST_LINT_WITHOUT_REASON.id())
            .collect();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].range.start_line, 1);
        let file_row = analysis
            .metrics
            .iter()
            .find_map(|row| match row {
                MetricRow::File(row) => Some(row),
                _ => None,
            })
            .expect("file metric row");
        let allow = file_row
            .escape_hatches
            .iter()
            .find(|count| count.kind == EscapeKind::Allow)
            .expect("allow count");
        assert_eq!(allow.count, 2);
    }

    #[test]
    fn nested_closure_owns_its_escapes_and_parameters() {
        let source = "fn outer() {\n\
let bump = |value: i32| value.expect(\"value\");\n\
let _ = bump(1);\n\
}\n";
        let analysis = analyze_source(source);
        assert_eq!(function_row(&analysis, "outer").escape_hatches.len(), 0);
        let closure = analysis
            .metrics
            .iter()
            .find_map(|row| match row {
                MetricRow::Function(row) if row.kind == FunctionKind::Closure => Some(row),
                _ => None,
            })
            .expect("closure metric row");
        assert_eq!(closure.parameter_count, 1);
        assert_eq!(closure.escape_hatches.len(), 1);
        assert_eq!(closure.escape_hatches[0].kind, EscapeKind::Expect);
    }
}
