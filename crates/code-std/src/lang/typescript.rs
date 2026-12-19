use tree_sitter::{Node, Tree};

use crate::clone::{CloneRule, CloneThreshold, CloneUnit};
use crate::diagnostic::{Diagnostic, LineIndex, Range};
use crate::lang::analysis;
use crate::lang::{FileRole, RuleDescriptor};
use crate::metrics::{self, EscapeKind, FileAnalysis, FunctionKind, MetricKind, MetricRule};
#[cfg(test)]
use crate::metrics::{FunctionMetricRow, MetricRow};
use crate::rule::{
    TYPESCRIPT_AS, TYPESCRIPT_BRANCH_COUNT, TYPESCRIPT_COGNITIVE_COMPLEXITY,
    TYPESCRIPT_FUNCTION_LENGTH, TYPESCRIPT_NESTING_DEPTH, TYPESCRIPT_PARAMETER_COUNT,
    TYPESCRIPT_SUPPRESSION_WITHOUT_REASON, TYPESCRIPT_TOKEN_CLONE, TestPolicy,
};
use crate::token::{LiteralKind, TokenKind};

const COGNITIVE_RULE: MetricRule = MetricRule {
    rule: &TYPESCRIPT_COGNITIVE_COMPLEXITY,
    metric: MetricKind::CognitiveComplexity,
    max: metrics::threshold(15),
};

const NESTING_RULE: MetricRule = MetricRule {
    rule: &TYPESCRIPT_NESTING_DEPTH,
    metric: MetricKind::NestingDepth,
    max: None,
};

const LENGTH_RULE: MetricRule = MetricRule {
    rule: &TYPESCRIPT_FUNCTION_LENGTH,
    metric: MetricKind::FunctionLength,
    max: None,
};

const PARAMETER_RULE: MetricRule = MetricRule {
    rule: &TYPESCRIPT_PARAMETER_COUNT,
    metric: MetricKind::ParameterCount,
    max: None,
};

const BRANCH_RULE: MetricRule = MetricRule {
    rule: &TYPESCRIPT_BRANCH_COUNT,
    metric: MetricKind::BranchCount,
    max: None,
};

pub(crate) const CLONE_RULE: CloneRule = CloneRule {
    rule: &TYPESCRIPT_TOKEN_CLONE,
    threshold: CloneThreshold::new(64, 16, 85),
};

pub(crate) static RULES: [RuleDescriptor; 7] = [
    RuleDescriptor::Single(&TYPESCRIPT_AS),
    RuleDescriptor::Single(&TYPESCRIPT_SUPPRESSION_WITHOUT_REASON),
    RuleDescriptor::Metric(BRANCH_RULE),
    RuleDescriptor::Metric(COGNITIVE_RULE),
    RuleDescriptor::Metric(LENGTH_RULE),
    RuleDescriptor::Metric(NESTING_RULE),
    RuleDescriptor::Metric(PARAMETER_RULE),
];

pub(crate) fn parse(source: &str) -> Result<Tree, String> {
    analysis::parse_tree(
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        "TypeScript",
        source,
    )
}

pub(crate) fn analyze(file: &str, source: &str, tree: &Tree, index: &LineIndex) -> FileAnalysis {
    analysis::analyze::<Syntax>(file, source, tree, index, FileRole::Untracked, &RULES)
}

impl analysis::MetricSyntax for Syntax {
    type Scope = ();

    fn root_scope(_role: FileRole) -> Self::Scope {}

    fn child_scope(_inherited: Self::Scope, _node: Node<'_>, _source: &str) -> Self::Scope {}

    fn node_role(node: Node<'_>, source: &str) -> analysis::NodeRole {
        if is_function_node(node) {
            return analysis::NodeRole::Function;
        }
        match node.kind() {
            "if_statement" => analysis::NodeRole::If,
            "else_clause" => analysis::NodeRole::ElseClause,
            "switch_statement" => analysis::NodeRole::Switch,
            "for_statement" | "for_in_statement" | "while_statement" | "do_statement"
            | "catch_clause" => analysis::NodeRole::NestedBody,
            "ternary_expression" => analysis::NodeRole::Ternary,
            "binary_expression" if analysis::logical_operator(node, source).is_some() => {
                analysis::NodeRole::Logical
            }
            "call_expression" => analysis::NodeRole::Call,
            _ => analysis::NodeRole::Other,
        }
    }

    fn is_arm(kind: &str) -> bool {
        matches!(kind, "switch_case" | "switch_default")
    }

    fn function_kind(node: Node<'_>) -> FunctionKind {
        node_function_kind(node)
    }

    fn function_name(node: Node<'_>, source: &str, kind: FunctionKind, range: &Range) -> String {
        node_function_name(node, source, kind, range)
    }

    fn parameter_count(node: Node<'_>) -> usize {
        node_parameter_count(node)
    }

    fn record_node(
        node: Node<'_>,
        context: &mut analysis::RecordContext<'_>,
        _scope: (),
    ) -> Vec<EscapeKind> {
        let mut events = Vec::new();
        match node.kind() {
            "as_expression" => {
                events.push(EscapeKind::As);
                context.diagnostics.push(Diagnostic::new(
                    &TYPESCRIPT_AS,
                    context.file,
                    context.source,
                    context.index,
                    node.start_byte(),
                    node.end_byte(),
                    "`as` assertion skips type checking; narrow the value explicitly",
                ));
            }
            "predefined_type" => {
                if node
                    .utf8_text(context.source.as_bytes())
                    .is_ok_and(|text| text == "any")
                {
                    events.push(EscapeKind::Any);
                }
            }
            "non_null_expression" => events.push(EscapeKind::NonNull),
            "comment" => {
                let Ok(text) = node.utf8_text(context.source.as_bytes()) else {
                    return events;
                };
                for (kind, label, has_reason) in comment_directives(text) {
                    events.push(kind);
                    if !has_reason {
                        context.diagnostics.push(Diagnostic::new(
                            &TYPESCRIPT_SUPPRESSION_WITHOUT_REASON,
                            context.file,
                            context.source,
                            context.index,
                            node.start_byte(),
                            node.end_byte(),
                            &format!(
                                "`{label}` has no reason; add an explanation after the directive"
                            ),
                        ));
                    }
                }
            }
            _ => {}
        }
        events
    }
}
pub(crate) fn clone_units(
    _source: &str,
    tree: &Tree,
    _test_policy: TestPolicy,
    min_nodes: usize,
) -> Vec<CloneUnit> {
    let mut units = Vec::new();
    collect_clone_units(tree.root_node(), min_nodes, &mut units);
    units.sort();
    units.dedup();
    units
}

fn collect_clone_units(node: Node<'_>, min_nodes: usize, units: &mut Vec<CloneUnit>) {
    let is_unit = is_function_node(node) || node.kind() == "statement_block";
    if is_unit
        && !is_direct_function_body(node)
        && crate::syntax::named_node_count::<Syntax>(node) >= min_nodes
    {
        units.push(CloneUnit {
            start_byte: node.start_byte(),
            end_byte: node.end_byte(),
        });
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_clone_units(child, min_nodes, units);
    }
}

fn is_direct_function_body(node: Node<'_>) -> bool {
    if node.kind() != "statement_block" {
        return false;
    }
    let Some(parent) = node.parent() else {
        return false;
    };
    if !is_function_node(parent) {
        return false;
    }
    parent
        .child_by_field_name("body")
        .is_some_and(|body| body.id() == node.id())
}

fn is_function_node(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "function_declaration"
            | "function_expression"
            | "arrow_function"
            | "method_definition"
            | "generator_function_declaration"
            | "generator_function"
    )
}

fn node_function_kind(node: Node<'_>) -> FunctionKind {
    match node.kind() {
        "arrow_function" => FunctionKind::Arrow,
        "method_definition" => FunctionKind::Method,
        _ => FunctionKind::Function,
    }
}

fn node_function_name(node: Node<'_>, source: &str, kind: FunctionKind, range: &Range) -> String {
    if kind == FunctionKind::Arrow {
        return metrics::synthetic_name("arrow", range);
    }
    node.child_by_field_name("name")
        .and_then(|name| name.utf8_text(source.as_bytes()).ok())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let prefix = match kind {
                FunctionKind::Method => "method",
                FunctionKind::Closure => "closure",
                FunctionKind::Arrow => "arrow",
                FunctionKind::Function => "function",
            };
            metrics::synthetic_name(prefix, range)
        })
}

fn node_parameter_count(node: Node<'_>) -> usize {
    let Some(parameters) = node.child_by_field_name("parameters") else {
        return usize::from(node.child_by_field_name("parameter").is_some());
    };
    let mut count = 0usize;
    let mut cursor = parameters.walk();
    for child in parameters.named_children(&mut cursor) {
        if !matches!(child.kind(), "required_parameter" | "optional_parameter") {
            continue;
        }
        let is_this = child
            .child_by_field_name("pattern")
            .is_some_and(|pattern| pattern.kind() == "this");
        if !is_this {
            count += 1;
        }
    }
    count
}

fn comment_directives(text: &str) -> Vec<(EscapeKind, &'static str, bool)> {
    let mut directives = Vec::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        let line = trimmed
            .strip_prefix("//")
            .or_else(|| trimmed.strip_prefix("/*"))
            .unwrap_or(trimmed);
        let line = line.strip_suffix("*/").unwrap_or(line);
        let line = line.trim_start_matches('*').trim_start();
        let (label, kind, rest) = if let Some(rest) = line.strip_prefix("@ts-ignore") {
            ("@ts-ignore", EscapeKind::TsIgnore, rest)
        } else if let Some(rest) = line.strip_prefix("@ts-expect-error") {
            ("@ts-expect-error", EscapeKind::TsExpectError, rest)
        } else {
            continue;
        };
        if rest.starts_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-') {
            continue;
        }
        let reason = rest.trim();
        directives.push((kind, label, !reason.is_empty()));
    }
    directives
}

pub(crate) struct Syntax;

impl crate::syntax::Syntax for Syntax {
    fn language_name() -> &'static str {
        "TypeScript"
    }

    fn is_skipped(kind: &str) -> bool {
        matches!(kind, "comment" | "html_comment" | "hash_bang_line")
    }

    fn literal_kind(kind: &str) -> Option<LiteralKind> {
        if kind == "template_string" {
            return None;
        }
        match kind {
            "string"
            | "string_fragment"
            | "escape_sequence"
            | "jsx_text"
            | "html_character_reference" => Some(LiteralKind::String),
            "number" => Some(LiteralKind::Number),
            "regex" => Some(LiteralKind::Regex),
            "true" | "false" => Some(LiteralKind::Bool),
            "null" => Some(LiteralKind::Null),
            "undefined" => Some(LiteralKind::Undefined),
            _ => None,
        }
    }

    fn leaf_kind(node: Node<'_>) -> Option<TokenKind> {
        let kind = node.kind();
        if !node.is_named() {
            return Some(match kind {
                "true" | "false" => TokenKind::Literal(LiteralKind::Bool),
                "null" => TokenKind::Literal(LiteralKind::Null),
                "undefined" => TokenKind::Literal(LiteralKind::Undefined),
                _ => TokenKind::Symbol,
            });
        }
        if matches!(
            kind,
            "identifier"
                | "property_identifier"
                | "private_property_identifier"
                | "shorthand_property_identifier"
                | "shorthand_property_identifier_pattern"
                | "type_identifier"
                | "statement_identifier"
        ) {
            Some(TokenKind::Identifier)
        } else if matches!(
            kind,
            "accessibility_modifier"
                | "debugger_statement"
                | "empty_statement"
                | "existential_type"
                | "import"
                | "meta_property"
                | "optional_chain"
                | "override_modifier"
                | "predefined_type"
                | "super"
                | "this"
                | "this_type"
        ) {
            Some(TokenKind::Symbol)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze_source(source: &str) -> FileAnalysis {
        let tree = parse(source).expect("parse TypeScript source");
        let index = LineIndex::new(source);
        analyze("test.ts", source, &tree, &index)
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
    fn cognitive_complexity_counts_else_if_and_logical_sequences() {
        let source = "function sample(a: boolean, b: boolean): number {\n\
if (a && b) { return 1; } else if (a || b) { return 2; } else { return 3; }\n\
}\n";
        let analysis = analyze_source(source);
        let row = function_row(&analysis, "sample");
        assert_eq!(row.parameter_count, 2);
        assert_eq!(row.cognitive_complexity, 5);
        assert_eq!(row.branch_count, 3);
        assert_eq!(row.nesting_depth, 1);
    }

    #[test]
    fn recursion_sequences_and_ternary_add_cognitive_increments() {
        let source = "function countdown(n: number): number {\n\
return n === 0 || n < 0 ? 0 : countdown(n - 1);\n\
}\n";
        let analysis = analyze_source(source);
        let row = function_row(&analysis, "countdown");
        assert_eq!(row.cognitive_complexity, 3);
        assert_eq!(row.nesting_depth, 1);
    }

    #[test]
    fn non_null_assertion_is_not_logical_not() {
        let source = "function pick(value: string | null): string {\n\
if (!value) { return \"none\"; }\n\
return value!;\n\
}\n";
        let analysis = analyze_source(source);
        let row = function_row(&analysis, "pick");
        assert_eq!(row.escape_hatches.len(), 1);
        assert_eq!(row.escape_hatches[0].kind, EscapeKind::NonNull);
        assert_eq!(row.escape_hatches[0].count, 1);
    }

    #[test]
    fn suppression_comments_require_a_reason() {
        let source = "// @ts-ignore\nconst a = (value as any)!;\n\
// @ts-ignore because checked\nfunction f(v: string) { return v!; }\n\
// @ts-expect-error\nconst b: number = \"x\";\n";
        let analysis = analyze_source(source);
        let findings: Vec<&Diagnostic> = analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.rule.id() == TYPESCRIPT_SUPPRESSION_WITHOUT_REASON.id())
            .collect();
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].range.start_line, 1);
        assert_eq!(findings[1].range.start_line, 5);
        assert_eq!(
            function_row(&analysis, "f").escape_hatches[0].kind,
            EscapeKind::NonNull
        );
        let file_row = analysis
            .metrics
            .iter()
            .find_map(|row| match row {
                MetricRow::File(row) => Some(row),
                _ => None,
            })
            .expect("file metric row");
        assert_eq!(
            file_row
                .escape_hatches
                .iter()
                .map(|count| (count.kind, count.count))
                .collect::<Vec<_>>(),
            [
                (EscapeKind::Any, 1),
                (EscapeKind::As, 1),
                (EscapeKind::NonNull, 2),
                (EscapeKind::TsIgnore, 2),
                (EscapeKind::TsExpectError, 1),
            ]
        );
    }

    #[test]
    fn nested_arrow_owns_its_parameters_and_escapes() {
        let source = "function outer() {\n\
const convert = (value: unknown) => value as string;\n\
return convert(\"x\");\n\
}\n";
        let analysis = analyze_source(source);
        assert_eq!(function_row(&analysis, "outer").escape_hatches.len(), 0);
        let arrow = analysis
            .metrics
            .iter()
            .find_map(|row| match row {
                MetricRow::Function(row) if row.kind == FunctionKind::Arrow => Some(row),
                _ => None,
            })
            .expect("arrow metric row");
        assert_eq!(arrow.parameter_count, 1);
        assert_eq!(arrow.escape_hatches[0].kind, EscapeKind::As);
    }
}
