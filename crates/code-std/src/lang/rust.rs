use std::collections::BTreeMap;

use tree_sitter::{Node, Parser, Tree};

use crate::ast_clone::{AstCloneRule, AstCloneThreshold};
use crate::clone::{CloneRule, CloneThreshold};
use crate::diagnostic::{Diagnostic, LineIndex, Range, Severity};
use crate::lang::{FileRole, RuleDescriptor};
use crate::metrics::{
    self, EscapeKind, FileAnalysis, FileMetricRow, FunctionKind, FunctionMetricRow, MetricKind,
    MetricRow, MetricRule,
};
use crate::rule::{GatePolicy, RuleMeta, TestPolicy};
use crate::token::{LiteralKind, TokenKind};

const UNWRAP_RULE: RuleMeta = RuleMeta {
    id: "rust.unwrap",
    pattern: "unwrap",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::SkipTests,
};

const EXPECT_RULE: RuleMeta = RuleMeta {
    id: "rust.expect",
    pattern: "expect",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::SkipTests,
};

const LINT_WITHOUT_REASON_RULE: RuleMeta = RuleMeta {
    id: "rust.lint-without-reason",
    pattern: "lint-without-reason",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::AllCode,
};

const COGNITIVE_RULE: MetricRule = MetricRule {
    meta: RuleMeta {
        id: "rust.cognitive-complexity",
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
        id: "rust.nesting-depth",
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
        id: "rust.function-length",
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
        id: "rust.parameter-count",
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
        id: "rust.branch-count",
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
        id: "rust.token-clone",
        pattern: "token-clone",
        severity: Severity::Advisory,
        gate: Some(GatePolicy {
            max_false_positives: 0,
        }),
        test_policy: TestPolicy::AllCode,
    },
    threshold: CloneThreshold::new(50, 80),
};

pub(crate) const AST_CLONE_RULE: AstCloneRule = AstCloneRule {
    meta: RuleMeta {
        id: "rust.ast-clone",
        pattern: "ast-clone",
        severity: Severity::Advisory,
        gate: Some(GatePolicy {
            max_false_positives: 0,
        }),
        test_policy: TestPolicy::AllCode,
    },
    threshold: AstCloneThreshold::new(40),
};

pub(crate) static RULES: [RuleDescriptor; 10] = [
    RuleDescriptor::Single(EXPECT_RULE),
    RuleDescriptor::Single(UNWRAP_RULE),
    RuleDescriptor::Single(LINT_WITHOUT_REASON_RULE),
    RuleDescriptor::Metric(BRANCH_RULE),
    RuleDescriptor::Metric(COGNITIVE_RULE),
    RuleDescriptor::Metric(LENGTH_RULE),
    RuleDescriptor::Metric(NESTING_RULE),
    RuleDescriptor::Metric(PARAMETER_RULE),
    RuleDescriptor::TokenClone(CLONE_RULE),
    RuleDescriptor::AstClone(AST_CLONE_RULE),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodeScope {
    Production,
    Test,
}

pub(crate) fn parse(source: &str) -> Result<Tree, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .map_err(|error| format!("cannot load Rust grammar: {error}"))?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| "Rust parser returned no syntax tree".to_owned())?;
    if tree.root_node().has_error() {
        return Err("file has Rust syntax errors".to_owned());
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

pub(crate) fn analyze(
    file: &str,
    source: &str,
    tree: &Tree,
    index: &LineIndex,
    role: FileRole,
) -> FileAnalysis {
    let base_scope = match role {
        FileRole::TestOnly => CodeScope::Test,
        FileRole::Production | FileRole::Untracked => CodeScope::Production,
    };
    let mut analyzer = Analyzer {
        file,
        source,
        index,
        diagnostics: Vec::new(),
        function_rows: Vec::new(),
        file_escapes: BTreeMap::new(),
    };
    analyzer.walk_top(tree.root_node(), base_scope);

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
    fn effective_scope(&self, inherited: CodeScope, node: Node<'_>) -> CodeScope {
        if inherited == CodeScope::Test || node_has_test_only_attribute(node, self.source) {
            CodeScope::Test
        } else {
            CodeScope::Production
        }
    }

    fn walk_top(&mut self, node: Node<'_>, inherited: CodeScope) {
        let scope = self.effective_scope(inherited, node);
        if is_function_node(node) {
            self.analyze_function(node, scope);
            return;
        }
        let events = self.record_node(node, scope);
        self.add_events(events, None);
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.walk_top(child, scope);
        }
    }

    fn analyze_function(&mut self, node: Node<'_>, inherited: CodeScope) {
        let scope = self.effective_scope(inherited, node);
        let range = Range::from_index(self.index, self.source, node.start_byte(), node.end_byte());
        let kind = if node.kind() == "closure_expression" {
            FunctionKind::Closure
        } else {
            FunctionKind::Function
        };
        let name = if kind == FunctionKind::Closure {
            metrics::synthetic_name("closure", &range)
        } else {
            node.child_by_field_name("name")
                .and_then(|name| name.utf8_text(self.source.as_bytes()).ok())
                .map(str::to_owned)
                .unwrap_or_else(|| metrics::synthetic_name("function", &range))
        };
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
            self.walk_inside(child, scope, &mut state, 0);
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

    fn walk_inside(
        &mut self,
        node: Node<'_>,
        inherited: CodeScope,
        state: &mut FunctionState,
        depth: usize,
    ) {
        let scope = self.effective_scope(inherited, node);
        if is_function_node(node) {
            self.analyze_function(node, scope);
            return;
        }
        let events = self.record_node(node, scope);
        self.add_events(events, Some(state));
        match node.kind() {
            "if_expression" => self.walk_if(node, scope, state, depth),
            "match_expression" => self.walk_match(node, scope, state, depth),
            "loop_expression" | "while_expression" | "for_expression" => {
                self.walk_loop(node, scope, state, depth);
            }
            "binary_expression" => {
                if logical_operator(node, self.source).is_some()
                    && !parent_is_logical(node, self.source)
                {
                    state.cognitive_complexity += logical_runs(node, self.source);
                }
                self.walk_children(node, scope, state, depth);
            }
            "call_expression" => {
                if self.is_direct_recursion(node, state) {
                    state.cognitive_complexity += 1;
                }
                self.walk_children(node, scope, state, depth);
            }
            _ => self.walk_children(node, scope, state, depth),
        }
    }

    fn walk_children(
        &mut self,
        node: Node<'_>,
        scope: CodeScope,
        state: &mut FunctionState,
        depth: usize,
    ) {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.walk_inside(child, scope, state, depth);
        }
    }

    fn walk_if(
        &mut self,
        node: Node<'_>,
        scope: CodeScope,
        state: &mut FunctionState,
        depth: usize,
    ) {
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
            self.walk_inside(condition, scope, state, depth);
        }
        if let Some(consequence) = node.child_by_field_name("consequence") {
            self.walk_inside(consequence, scope, state, depth + 1);
        }
        if let Some(alternative) = node.child_by_field_name("alternative") {
            self.walk_else_clause(alternative, scope, state, depth);
        }
    }

    fn walk_else_clause(
        &mut self,
        node: Node<'_>,
        scope: CodeScope,
        state: &mut FunctionState,
        depth: usize,
    ) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        if let Some(first) = children.first().copied()
            && first.kind() == "if_expression"
        {
            self.walk_inside(first, scope, state, depth);
            return;
        }
        state.cognitive_complexity += 1;
        state.branch_count += 1;
        for child in children {
            self.walk_inside(child, scope, state, depth + 1);
        }
    }

    fn walk_match(
        &mut self,
        node: Node<'_>,
        scope: CodeScope,
        state: &mut FunctionState,
        depth: usize,
    ) {
        state.nesting_depth = state.nesting_depth.max(depth + 1);
        state.cognitive_complexity += 1 + depth;
        state.branch_count += match_arm_count(node).max(1);
        if let Some(value) = node.child_by_field_name("value") {
            self.walk_inside(value, scope, state, depth);
        }
        if let Some(body) = node.child_by_field_name("body") {
            self.walk_inside(body, scope, state, depth + 1);
        }
    }

    fn walk_loop(
        &mut self,
        node: Node<'_>,
        scope: CodeScope,
        state: &mut FunctionState,
        depth: usize,
    ) {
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
            self.walk_inside(child, scope, state, child_depth);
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

    fn record_node(&mut self, node: Node<'_>, scope: CodeScope) -> Vec<EscapeKind> {
        let mut events = Vec::new();
        match node.kind() {
            "call_expression" => {
                if let Some(function) = node.child_by_field_name("function")
                    && function.kind() == "field_expression"
                    && let Some(field) = function.child_by_field_name("field")
                    && let Ok(method) = field.utf8_text(self.source.as_bytes())
                {
                    let (rule, kind, message) = match method {
                        "unwrap" => (
                            UNWRAP_RULE,
                            EscapeKind::Unwrap,
                            "`unwrap()` can panic; handle the value explicitly",
                        ),
                        "expect" => (
                            EXPECT_RULE,
                            EscapeKind::Expect,
                            "`expect()` can panic; handle the value explicitly",
                        ),
                        _ => return events,
                    };
                    events.push(kind);
                    if !(scope == CodeScope::Test && rule.test_policy == TestPolicy::SkipTests) {
                        self.diagnostics.push(Diagnostic::new(
                            rule,
                            self.file,
                            self.source,
                            self.index,
                            node.start_byte(),
                            node.end_byte(),
                            message,
                        ));
                    }
                }
            }
            "macro_invocation" => {
                if is_panic_macro(node, self.source) {
                    events.push(EscapeKind::Panic);
                }
            }
            "unsafe" => {
                if !node.is_named() {
                    events.push(EscapeKind::Unsafe);
                }
            }
            "attribute_item" | "inner_attribute_item" => {
                if let Some(path) = suppression_path(node, self.source) {
                    let kind = if path == "allow" {
                        EscapeKind::Allow
                    } else {
                        EscapeKind::LintExpect
                    };
                    events.push(kind);
                    if !attribute_item_has_reason(node, self.source) {
                        self.diagnostics.push(Diagnostic::new(
                            LINT_WITHOUT_REASON_RULE,
                            self.file,
                            self.source,
                            self.index,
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

fn suppression_path(item: Node<'_>, source: &str) -> Option<String> {
    let path = attribute_item_path(item, source)?;
    if path == "allow" || path == "expect" {
        Some(path)
    } else {
        None
    }
}

fn attribute_item_has_reason(item: Node<'_>, source: &str) -> bool {
    let Some(attribute) = item.named_child(0) else {
        return false;
    };
    if attribute.kind() != "attribute" {
        return false;
    }
    let Some(arguments) = attribute.child_by_field_name("arguments") else {
        return false;
    };
    let Ok(text) = arguments.utf8_text(source.as_bytes()) else {
        return false;
    };
    reason_argument_present(text)
}

fn reason_argument_present(text: &str) -> bool {
    let trimmed = text.trim();
    let Some(inner) = trimmed
        .strip_prefix('(')
        .and_then(|value| value.strip_suffix(')'))
    else {
        return false;
    };
    for part in split_top_level(inner) {
        let part = part.trim();
        let Some(rest) = part.strip_prefix("reason") else {
            continue;
        };
        if rest.starts_with(|ch: char| ch.is_alphanumeric() || ch == '_') {
            continue;
        }
        let Some(rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let Some(value) = rest
            .trim()
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
        else {
            continue;
        };
        if !value.trim().is_empty() {
            return true;
        }
    }
    false
}

fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut start = 0usize;
    for (index, ch) in text.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&text[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

fn logical_operator(node: Node<'_>, source: &str) -> Option<&'static str> {
    let operator = node.child_by_field_name("operator")?;
    let text = operator.utf8_text(source.as_bytes()).ok()?;
    match text {
        "&&" => Some("&&"),
        "||" => Some("||"),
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

fn match_arm_count(node: Node<'_>) -> usize {
    let Some(body) = node.child_by_field_name("body") else {
        return 0;
    };
    let mut cursor = body.walk();
    body.named_children(&mut cursor)
        .filter(|child| child.kind() == "match_arm")
        .count()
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

pub(crate) fn node_has_test_only_attribute(node: Node<'_>, source: &str) -> bool {
    let mut previous = node.prev_named_sibling();
    while let Some(sibling) = previous {
        match sibling.kind() {
            "attribute_item" => {
                if attribute_item_is_test_only(sibling, source) {
                    return true;
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        previous = sibling.prev_named_sibling();
    }

    if matches!(
        node.kind(),
        "match_arm" | "field_initializer" | "shorthand_field_initializer"
    ) && has_test_attribute_child(node, source)
    {
        return true;
    }

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "inner_attribute_item" => {
                if attribute_item_is_test_only(child, source) {
                    return true;
                }
            }
            "shebang" | "line_comment" | "block_comment" => {}
            _ => break,
        }
    }
    false
}

fn has_test_attribute_child(node: Node<'_>, source: &str) -> bool {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "attribute_item" | "inner_attribute_item" => {
                if attribute_item_is_test_only(child, source) {
                    return true;
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
    }
    false
}

pub(crate) fn attribute_item_path(item: Node<'_>, source: &str) -> Option<String> {
    let attribute = item.named_child(0)?;
    if attribute.kind() != "attribute" {
        return None;
    }
    let path = attribute.named_child(0)?;
    let text = path.utf8_text(source.as_bytes()).ok()?;
    Some(text.chars().filter(|ch| !ch.is_whitespace()).collect())
}

fn attribute_item_is_test_only(item: Node<'_>, source: &str) -> bool {
    let Some(path) = attribute_item_path(item, source) else {
        return false;
    };
    if path == "test" || path.ends_with("::test") {
        return true;
    }
    if path != "cfg" {
        return false;
    }
    let Some(attribute) = item.named_child(0) else {
        return false;
    };
    let Some(arguments) = attribute.child_by_field_name("arguments") else {
        return false;
    };
    let Ok(text) = arguments.utf8_text(source.as_bytes()) else {
        return false;
    };
    cfg_arguments_require_test(text)
}

#[derive(Clone, Copy)]
struct CfgPredicate {
    requires_test: bool,
    requires_not_test: bool,
}

impl CfgPredicate {
    const UNKNOWN: Self = Self {
        requires_test: false,
        requires_not_test: false,
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CfgToken {
    Identifier(String),
    String,
    Open,
    Close,
    Comma,
    Equals,
}

fn cfg_arguments_require_test(text: &str) -> bool {
    let Some(tokens) = tokenize_cfg(text) else {
        return false;
    };
    let mut parser = CfgParser {
        tokens: &tokens,
        index: 0,
    };
    parser.require_test_only().unwrap_or(false)
}

struct CfgParser<'a> {
    tokens: &'a [CfgToken],
    index: usize,
}

impl CfgParser<'_> {
    fn require_test_only(&mut self) -> Option<bool> {
        if !self.consume(&CfgToken::Open) {
            return None;
        }
        let predicate = self.predicate()?;
        if !self.consume(&CfgToken::Close) || self.index != self.tokens.len() {
            return None;
        }
        Some(predicate.requires_test)
    }

    fn predicate(&mut self) -> Option<CfgPredicate> {
        let name = match self.tokens.get(self.index)? {
            CfgToken::Identifier(name) => name.clone(),
            _ => return None,
        };
        self.index += 1;

        if self.peek_is(&CfgToken::Open) {
            if !matches!(name.as_str(), "all" | "any" | "not") {
                return None;
            }
            self.index += 1;
            if self.consume(&CfgToken::Close) {
                return Some(CfgPredicate::UNKNOWN);
            }
            let mut arguments = Vec::new();
            loop {
                arguments.push(self.predicate()?);
                if self.consume(&CfgToken::Comma) {
                    if self.consume(&CfgToken::Close) {
                        break;
                    }
                    continue;
                }
                if self.consume(&CfgToken::Close) {
                    break;
                }
                return None;
            }
            return match name.as_str() {
                "all" => Some(CfgPredicate {
                    requires_test: arguments.iter().any(|argument| argument.requires_test),
                    requires_not_test: arguments.iter().any(|argument| argument.requires_not_test),
                }),
                "any" => Some(CfgPredicate {
                    requires_test: arguments.iter().all(|argument| argument.requires_test),
                    requires_not_test: arguments.iter().all(|argument| argument.requires_not_test),
                }),
                "not" => {
                    let argument = arguments.first().copied()?;
                    if arguments.len() != 1 {
                        return None;
                    }
                    Some(CfgPredicate {
                        requires_test: argument.requires_not_test,
                        requires_not_test: argument.requires_test,
                    })
                }
                _ => None,
            };
        }

        if self.consume(&CfgToken::Equals) {
            match self.tokens.get(self.index)? {
                CfgToken::Identifier(_) | CfgToken::String => self.index += 1,
                _ => return None,
            }
            return Some(CfgPredicate::UNKNOWN);
        }

        Some(CfgPredicate {
            requires_test: name == "test",
            requires_not_test: false,
        })
    }

    fn consume(&mut self, token: &CfgToken) -> bool {
        if self.tokens.get(self.index) == Some(token) {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn peek_is(&self, token: &CfgToken) -> bool {
        self.tokens.get(self.index) == Some(token)
    }
}

fn tokenize_cfg(text: &str) -> Option<Vec<CfgToken>> {
    let mut tokens = Vec::new();
    let mut characters = text.chars().peekable();
    while let Some(&character) = characters.peek() {
        if character.is_whitespace() {
            characters.next();
            continue;
        }
        match character {
            '(' => {
                characters.next();
                tokens.push(CfgToken::Open);
            }
            ')' => {
                characters.next();
                tokens.push(CfgToken::Close);
            }
            ',' => {
                characters.next();
                tokens.push(CfgToken::Comma);
            }
            '=' => {
                characters.next();
                tokens.push(CfgToken::Equals);
            }
            '"' => {
                characters.next();
                consume_quoted(&mut characters)?;
                tokens.push(CfgToken::String);
            }
            character if character.is_alphanumeric() || matches!(character, '_' | ':' | '-') => {
                let mut identifier = String::new();
                while let Some(&next) = characters.peek() {
                    if next.is_alphanumeric() || matches!(next, '_' | ':' | '-') {
                        identifier.push(next);
                        characters.next();
                    } else {
                        break;
                    }
                }
                tokens.push(CfgToken::Identifier(identifier));
            }
            _ => return None,
        }
    }
    Some(tokens)
}

fn consume_quoted(characters: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<()> {
    let mut escaped = false;
    for character in characters.by_ref() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            continue;
        }
        if character == '"' {
            return Some(());
        }
    }
    None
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
            .filter(|diagnostic| diagnostic.rule.id == LINT_WITHOUT_REASON_RULE.id)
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
