use std::collections::BTreeMap;
use std::path::Path;

use tree_sitter::{Node, Parser, Tree};

use crate::ast_clone::{AstCloneRule, AstCloneThreshold};
use crate::clone::{CloneRule, CloneThreshold};
use crate::diagnostic::{Diagnostic, LineIndex, Range, Severity};
use crate::lang::RuleDescriptor;
use crate::metrics::{
    self, EscapeKind, FileAnalysis, FileMetricRow, FunctionKind, FunctionMetricRow, MetricKind,
    MetricRow, MetricRule,
};
use crate::rule::{GatePolicy, RuleMeta, TestPolicy};
use crate::token::{LiteralKind, TokenKind};

const AS_RULE: RuleMeta = RuleMeta {
    id: "typescript.as",
    pattern: "as",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::AllCode,
};

const SUPPRESSION_RULE: RuleMeta = RuleMeta {
    id: "typescript.suppression-without-reason",
    pattern: "suppression-without-reason",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::AllCode,
};

const COGNITIVE_RULE: MetricRule = MetricRule {
    meta: RuleMeta {
        id: "typescript.cognitive-complexity",
        pattern: "cognitive-complexity",
        severity: Severity::Advisory,
        gate: None,
        test_policy: TestPolicy::AllCode,
    },
    metric: MetricKind::CognitiveComplexity,
    max: metrics::threshold(15),
};

const NESTING_RULE: MetricRule = MetricRule {
    meta: RuleMeta {
        id: "typescript.nesting-depth",
        pattern: "nesting-depth",
        severity: Severity::Advisory,
        gate: None,
        test_policy: TestPolicy::AllCode,
    },
    metric: MetricKind::NestingDepth,
    max: None,
};

const LENGTH_RULE: MetricRule = MetricRule {
    meta: RuleMeta {
        id: "typescript.function-length",
        pattern: "function-length",
        severity: Severity::Advisory,
        gate: None,
        test_policy: TestPolicy::AllCode,
    },
    metric: MetricKind::FunctionLength,
    max: None,
};

const PARAMETER_RULE: MetricRule = MetricRule {
    meta: RuleMeta {
        id: "typescript.parameter-count",
        pattern: "parameter-count",
        severity: Severity::Advisory,
        gate: None,
        test_policy: TestPolicy::AllCode,
    },
    metric: MetricKind::ParameterCount,
    max: None,
};

const BRANCH_RULE: MetricRule = MetricRule {
    meta: RuleMeta {
        id: "typescript.branch-count",
        pattern: "branch-count",
        severity: Severity::Advisory,
        gate: None,
        test_policy: TestPolicy::AllCode,
    },
    metric: MetricKind::BranchCount,
    max: None,
};

pub(crate) const CLONE_RULE: CloneRule = CloneRule {
    meta: RuleMeta {
        id: "typescript.token-clone",
        pattern: "token-clone",
        severity: Severity::Advisory,
        gate: Some(GatePolicy {
            max_false_positives: 0,
        }),
        test_policy: TestPolicy::AllCode,
    },
    threshold: CloneThreshold::new(40, 75),
};

pub(crate) const AST_CLONE_RULE: AstCloneRule = AstCloneRule {
    meta: RuleMeta {
        id: "typescript.ast-clone",
        pattern: "ast-clone",
        severity: Severity::Advisory,
        gate: Some(GatePolicy {
            max_false_positives: 0,
        }),
        test_policy: TestPolicy::AllCode,
    },
    threshold: AstCloneThreshold::new(32),
};

pub(crate) static RULES: [RuleDescriptor; 9] = [
    RuleDescriptor::Single(AS_RULE),
    RuleDescriptor::Single(SUPPRESSION_RULE),
    RuleDescriptor::Metric(BRANCH_RULE),
    RuleDescriptor::Metric(COGNITIVE_RULE),
    RuleDescriptor::Metric(LENGTH_RULE),
    RuleDescriptor::Metric(NESTING_RULE),
    RuleDescriptor::Metric(PARAMETER_RULE),
    RuleDescriptor::TokenClone(CLONE_RULE),
    RuleDescriptor::AstClone(AST_CLONE_RULE),
];

pub(crate) fn parse(path: &Path, source: &str) -> Result<Tree, String> {
    let grammar = if path.extension().and_then(|extension| extension.to_str()) == Some("tsx") {
        tree_sitter_typescript::LANGUAGE_TSX
    } else {
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT
    };
    let mut parser = Parser::new();
    parser
        .set_language(&grammar.into())
        .map_err(|error| format!("cannot load TypeScript grammar: {error}"))?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| "TypeScript parser returned no syntax tree".to_owned())?;
    if tree.root_node().has_error() {
        return Err("file has TypeScript syntax errors".to_owned());
    }
    Ok(tree)
}

struct FunctionState {
    name: String,
    kind: FunctionKind,
    range: Range,
    parameter_count: usize,
    escape_counts: BTreeMap<EscapeKind, usize>,
    branch_count: usize,
    cognitive_complexity: usize,
    nesting_depth: usize,
}

struct Analyzer<'a> {
    file: &'a str,
    source: &'a str,
    index: &'a LineIndex,
    diagnostics: Vec<Diagnostic>,
    function_rows: Vec<FunctionMetricRow>,
    file_escapes: BTreeMap<EscapeKind, usize>,
}

pub(crate) fn analyze(file: &str, source: &str, tree: &Tree, index: &LineIndex) -> FileAnalysis {
    let mut analyzer = Analyzer {
        file,
        source,
        index,
        diagnostics: Vec::new(),
        function_rows: Vec::new(),
        file_escapes: BTreeMap::new(),
    };
    analyzer.walk_top(tree.root_node());

    let length_lines = metrics::line_count(source);
    let escape_count: usize = analyzer.file_escapes.values().sum();
    let file_row = FileMetricRow {
        file: file.to_owned(),
        length_lines,
        escape_hatches: metrics::escape_counts(&analyzer.file_escapes),
        escape_hatch_density: metrics::density(escape_count, length_lines),
    };
    let mut rows: Vec<MetricRow> = analyzer
        .function_rows
        .into_iter()
        .map(MetricRow::Function)
        .collect();
    rows.push(MetricRow::File(file_row));
    FileAnalysis {
        diagnostics: analyzer.diagnostics,
        metrics: rows,
    }
}

impl Analyzer<'_> {
    fn walk_top(&mut self, node: Node<'_>) {
        if is_function_node(node) {
            self.analyze_function(node);
            return;
        }
        let events = self.record_node(node);
        self.add_events(events, None);
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.walk_top(child);
        }
    }

    fn analyze_function(&mut self, node: Node<'_>) {
        let range = Range::from_index(self.index, self.source, node.start_byte(), node.end_byte());
        let kind = function_kind(node);
        let name = function_name(node, self.source, kind, &range);
        let mut state = FunctionState {
            name,
            kind,
            range,
            parameter_count: function_parameter_count(node),
            escape_counts: BTreeMap::new(),
            branch_count: 0,
            cognitive_complexity: 0,
            nesting_depth: 0,
        };
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.walk_inside(child, &mut state, 0);
        }
        let length_lines = metrics::function_lines(
            self.index,
            self.source,
            state.range.start_byte,
            state.range.end_byte,
        );
        let escape_count: usize = state.escape_counts.values().sum();
        let row = FunctionMetricRow {
            file: self.file.to_owned(),
            name: state.name,
            kind: state.kind,
            range: state.range,
            length_lines,
            parameter_count: state.parameter_count,
            branch_count: state.branch_count,
            cognitive_complexity: state.cognitive_complexity,
            nesting_depth: state.nesting_depth,
            escape_hatches: metrics::escape_counts(&state.escape_counts),
            escape_hatch_density: metrics::density(escape_count, length_lines),
        };
        for rule in RULES.iter().filter_map(RuleDescriptor::metric) {
            if let Some(diagnostic) =
                metrics::threshold_diagnostic(rule, &row, self.source, self.index)
            {
                self.diagnostics.push(diagnostic);
            }
        }
        self.function_rows.push(row);
    }

    fn walk_inside(&mut self, node: Node<'_>, state: &mut FunctionState, depth: usize) {
        if is_function_node(node) {
            self.analyze_function(node);
            return;
        }
        let events = self.record_node(node);
        self.add_events(events, Some(state));
        match node.kind() {
            "if_statement" => self.walk_if(node, state, depth),
            "switch_statement" => self.walk_switch(node, state, depth),
            "for_statement" | "for_in_statement" | "while_statement" | "do_statement" => {
                self.walk_loop(node, state, depth);
            }
            "catch_clause" => self.walk_catch(node, state, depth),
            "ternary_expression" => self.walk_ternary(node, state, depth),
            "binary_expression" => {
                if logical_operator(node, self.source).is_some()
                    && !parent_is_logical(node, self.source)
                {
                    state.cognitive_complexity += logical_runs(node, self.source);
                }
                self.walk_children(node, state, depth);
            }
            "call_expression" => {
                if self.is_direct_recursion(node, state) {
                    state.cognitive_complexity += 1;
                }
                self.walk_children(node, state, depth);
            }
            _ => self.walk_children(node, state, depth),
        }
    }

    fn walk_children(&mut self, node: Node<'_>, state: &mut FunctionState, depth: usize) {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.walk_inside(child, state, depth);
        }
    }

    fn walk_if(&mut self, node: Node<'_>, state: &mut FunctionState, depth: usize) {
        let is_else_if = node
            .parent()
            .is_some_and(|parent| parent.kind() == "else_clause");
        state.nesting_depth = state.nesting_depth.max(depth + 1);
        if is_else_if {
            state.cognitive_complexity += 1;
        } else {
            state.cognitive_complexity += 1 + depth;
        }
        state.branch_count += 1;
        if let Some(condition) = node.child_by_field_name("condition") {
            self.walk_inside(condition, state, depth);
        }
        if let Some(consequence) = node.child_by_field_name("consequence") {
            self.walk_inside(consequence, state, depth + 1);
        }
        if let Some(alternative) = node.child_by_field_name("alternative") {
            self.walk_else_clause(alternative, state, depth);
        }
    }

    fn walk_else_clause(&mut self, node: Node<'_>, state: &mut FunctionState, depth: usize) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        if let Some(first) = children.first().copied()
            && first.kind() == "if_statement"
        {
            self.walk_inside(first, state, depth);
            return;
        }
        state.cognitive_complexity += 1;
        state.branch_count += 1;
        for child in children {
            self.walk_inside(child, state, depth + 1);
        }
    }

    fn walk_switch(&mut self, node: Node<'_>, state: &mut FunctionState, depth: usize) {
        state.nesting_depth = state.nesting_depth.max(depth + 1);
        state.cognitive_complexity += 1 + depth;
        state.branch_count += switch_arm_count(node).max(1);
        if let Some(value) = node.child_by_field_name("value") {
            self.walk_inside(value, state, depth);
        }
        if let Some(body) = node.child_by_field_name("body") {
            self.walk_inside(body, state, depth + 1);
        }
    }

    fn walk_loop(&mut self, node: Node<'_>, state: &mut FunctionState, depth: usize) {
        state.nesting_depth = state.nesting_depth.max(depth + 1);
        state.cognitive_complexity += 1 + depth;
        state.branch_count += 1;
        let body_id = node.child_by_field_name("body").map(|body| body.id());
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            let child_depth = if Some(child.id()) == body_id {
                depth + 1
            } else {
                depth
            };
            self.walk_inside(child, state, child_depth);
        }
    }

    fn walk_catch(&mut self, node: Node<'_>, state: &mut FunctionState, depth: usize) {
        state.nesting_depth = state.nesting_depth.max(depth + 1);
        state.cognitive_complexity += 1 + depth;
        state.branch_count += 1;
        let body_id = node.child_by_field_name("body").map(|body| body.id());
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            let child_depth = if Some(child.id()) == body_id {
                depth + 1
            } else {
                depth
            };
            self.walk_inside(child, state, child_depth);
        }
    }

    fn walk_ternary(&mut self, node: Node<'_>, state: &mut FunctionState, depth: usize) {
        state.nesting_depth = state.nesting_depth.max(depth + 1);
        state.cognitive_complexity += 1 + depth;
        state.branch_count += 1;
        let condition_id = node
            .child_by_field_name("condition")
            .map(|value| value.id());
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            let child_depth = if Some(child.id()) == condition_id {
                depth
            } else {
                depth + 1
            };
            self.walk_inside(child, state, child_depth);
        }
    }

    fn is_direct_recursion(&self, node: Node<'_>, state: &FunctionState) -> bool {
        if state.name.starts_with('<') {
            return false;
        }
        let Some(function) = node.child_by_field_name("function") else {
            return false;
        };
        if function.kind() != "identifier" {
            return false;
        }
        function
            .utf8_text(self.source.as_bytes())
            .is_ok_and(|name| name == state.name)
    }

    fn record_node(&mut self, node: Node<'_>) -> Vec<EscapeKind> {
        let mut events = Vec::new();
        match node.kind() {
            "as_expression" => {
                events.push(EscapeKind::As);
                self.diagnostics.push(Diagnostic::new(
                    AS_RULE,
                    self.file,
                    self.source,
                    self.index,
                    node.start_byte(),
                    node.end_byte(),
                    "`as` assertion skips type checking; narrow the value explicitly",
                ));
            }
            "predefined_type" => {
                if node
                    .utf8_text(self.source.as_bytes())
                    .is_ok_and(|text| text == "any")
                {
                    events.push(EscapeKind::Any);
                }
            }
            "non_null_expression" => events.push(EscapeKind::NonNull),
            "comment" => {
                let Ok(text) = node.utf8_text(self.source.as_bytes()) else {
                    return events;
                };
                for (kind, label, has_reason) in comment_directives(text) {
                    events.push(kind);
                    if !has_reason {
                        self.diagnostics.push(Diagnostic::new(
                            SUPPRESSION_RULE,
                            self.file,
                            self.source,
                            self.index,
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

    fn add_events(&mut self, events: Vec<EscapeKind>, target: Option<&mut FunctionState>) {
        let mut target = target;
        for kind in events {
            *self.file_escapes.entry(kind).or_insert(0) += 1;
            if let Some(state) = target.as_deref_mut() {
                *state.escape_counts.entry(kind).or_insert(0) += 1;
            }
        }
    }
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

fn function_kind(node: Node<'_>) -> FunctionKind {
    match node.kind() {
        "arrow_function" => FunctionKind::Arrow,
        "method_definition" => FunctionKind::Method,
        _ => FunctionKind::Function,
    }
}

fn function_name(node: Node<'_>, source: &str, kind: FunctionKind, range: &Range) -> String {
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

fn function_parameter_count(node: Node<'_>) -> usize {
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

fn logical_operator(node: Node<'_>, source: &str) -> Option<&'static str> {
    let operator = node.child_by_field_name("operator")?;
    let text = operator.utf8_text(source.as_bytes()).ok()?;
    match text {
        "&&" => Some("&&"),
        "||" => Some("||"),
        "??" => Some("??"),
        _ => None,
    }
}

fn parent_is_logical(node: Node<'_>, source: &str) -> bool {
    node.parent().is_some_and(|parent| {
        parent.kind() == "binary_expression" && logical_operator(parent, source).is_some()
    })
}

fn collect_logical_ops(node: Node<'_>, source: &str, operators: &mut Vec<&'static str>) {
    if node.kind() != "binary_expression" {
        return;
    }
    let Some(operator) = logical_operator(node, source) else {
        return;
    };
    if let Some(left) = node.child_by_field_name("left") {
        collect_logical_ops(left, source, operators);
    }
    operators.push(operator);
    if let Some(right) = node.child_by_field_name("right") {
        collect_logical_ops(right, source, operators);
    }
}

fn logical_runs(node: Node<'_>, source: &str) -> usize {
    let mut operators = Vec::new();
    collect_logical_ops(node, source, &mut operators);
    let mut runs = 0usize;
    let mut previous = None;
    for operator in operators {
        if previous != Some(operator) {
            runs += 1;
            previous = Some(operator);
        }
    }
    runs
}

fn switch_arm_count(node: Node<'_>) -> usize {
    let Some(body) = node.child_by_field_name("body") else {
        return 0;
    };
    let mut cursor = body.walk();
    body.named_children(&mut cursor)
        .filter(|child| matches!(child.kind(), "switch_case" | "switch_default"))
        .count()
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
        let tree = parse(Path::new("test.ts"), source).expect("parse TypeScript source");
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
            .filter(|diagnostic| diagnostic.rule.id == SUPPRESSION_RULE.id)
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
