use std::collections::BTreeMap;
use std::marker::PhantomData;

use tree_sitter::{Node, Parser, Tree};

use crate::diagnostic::{Diagnostic, LineIndex, Range};
use crate::lang::{FileRole, RuleDescriptor};
use crate::metrics::{
    self, EscapeKind, FileAnalysis, FileMetricRow, FunctionKind, FunctionMetricRow, MetricRow,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NodeRole {
    Function,
    If,
    ElseClause,
    Switch,
    NestedBody,
    Ternary,
    Logical,
    Call,
    Other,
}

pub(crate) struct RecordContext<'a> {
    pub(crate) file: &'a str,
    pub(crate) source: &'a str,
    pub(crate) index: &'a LineIndex,
    pub(crate) diagnostics: &'a mut Vec<Diagnostic>,
}

pub(crate) trait MetricSyntax {
    type Scope: Copy;

    fn root_scope(role: FileRole) -> Self::Scope;

    fn child_scope(inherited: Self::Scope, node: Node<'_>, source: &str) -> Self::Scope;

    fn node_role(node: Node<'_>, source: &str) -> NodeRole;

    fn is_arm(kind: &str) -> bool;

    fn function_kind(node: Node<'_>) -> FunctionKind;

    fn function_name(node: Node<'_>, source: &str, kind: FunctionKind, range: &Range) -> String;

    fn parameter_count(node: Node<'_>) -> usize;

    fn record_node(
        node: Node<'_>,
        context: &mut RecordContext<'_>,
        scope: Self::Scope,
    ) -> Vec<EscapeKind>;
}

pub(crate) fn parse_tree(
    language: tree_sitter::Language,
    name: &str,
    source: &str,
) -> Result<Tree, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&language)
        .map_err(|error| format!("cannot load {name} grammar: {error}"))?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| format!("{name} parser returned no syntax tree"))?;
    if tree.root_node().has_error() {
        return Err(format!("file has {name} syntax errors"));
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

struct MetricAnalyzer<'a, S: MetricSyntax> {
    file: &'a str,
    source: &'a str,
    index: &'a LineIndex,
    rules: &'static [RuleDescriptor],
    diagnostics: Vec<Diagnostic>,
    function_rows: Vec<FunctionMetricRow>,
    file_escapes: BTreeMap<EscapeKind, usize>,
    marker: PhantomData<S>,
}

pub(crate) fn analyze<S: MetricSyntax>(
    file: &str,
    source: &str,
    tree: &Tree,
    index: &LineIndex,
    role: FileRole,
    rules: &'static [RuleDescriptor],
) -> FileAnalysis {
    let mut analyzer = MetricAnalyzer::<S> {
        file,
        source,
        index,
        rules,
        diagnostics: Vec::new(),
        function_rows: Vec::new(),
        file_escapes: BTreeMap::new(),
        marker: PhantomData,
    };
    analyzer.walk_top(tree.root_node(), S::root_scope(role));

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

impl<S: MetricSyntax> MetricAnalyzer<'_, S> {
    fn walk_top(&mut self, node: Node<'_>, inherited: S::Scope) {
        let scope = S::child_scope(inherited, node, self.source);
        if S::node_role(node, self.source) == NodeRole::Function {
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

    fn analyze_function(&mut self, node: Node<'_>, inherited: S::Scope) {
        let scope = S::child_scope(inherited, node, self.source);
        let range = Range::from_index(self.index, self.source, node.start_byte(), node.end_byte());
        let kind = S::function_kind(node);
        let name = S::function_name(node, self.source, kind, &range);
        let mut state = FunctionState {
            name,
            kind,
            range,
            parameter_count: S::parameter_count(node),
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
        for rule in self.rules.iter().filter_map(RuleDescriptor::metric) {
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
        inherited: S::Scope,
        state: &mut FunctionState,
        depth: usize,
    ) {
        let scope = S::child_scope(inherited, node, self.source);
        let role = S::node_role(node, self.source);
        if role == NodeRole::Function {
            self.analyze_function(node, scope);
            return;
        }
        let events = self.record_node(node, scope);
        self.add_events(events, Some(state));
        match role {
            NodeRole::If => self.walk_if(node, scope, state, depth),
            NodeRole::Switch => self.walk_switch(node, scope, state, depth),
            NodeRole::NestedBody => self.walk_nested_body(node, scope, state, depth),
            NodeRole::Ternary => self.walk_ternary(node, scope, state, depth),
            NodeRole::Logical => {
                if !parent_is_logical::<S>(node, self.source) {
                    state.cognitive_complexity += logical_runs(node, self.source);
                }
                self.walk_children(node, scope, state, depth);
            }
            NodeRole::Call => {
                if is_direct_recursion(node, self.source, state) {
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
        scope: S::Scope,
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
        scope: S::Scope,
        state: &mut FunctionState,
        depth: usize,
    ) {
        let is_else_if = node
            .parent()
            .is_some_and(|parent| S::node_role(parent, self.source) == NodeRole::ElseClause);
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
        scope: S::Scope,
        state: &mut FunctionState,
        depth: usize,
    ) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        if let Some(first) = children.first().copied()
            && S::node_role(first, self.source) == NodeRole::If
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

    fn walk_switch(
        &mut self,
        node: Node<'_>,
        scope: S::Scope,
        state: &mut FunctionState,
        depth: usize,
    ) {
        state.nesting_depth = state.nesting_depth.max(depth + 1);
        state.cognitive_complexity += 1 + depth;
        state.branch_count += switch_arm_count::<S>(node).max(1);
        if let Some(value) = node.child_by_field_name("value") {
            self.walk_inside(value, scope, state, depth);
        }
        if let Some(body) = node.child_by_field_name("body") {
            self.walk_inside(body, scope, state, depth + 1);
        }
    }

    fn walk_nested_body(
        &mut self,
        node: Node<'_>,
        scope: S::Scope,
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

    fn walk_ternary(
        &mut self,
        node: Node<'_>,
        scope: S::Scope,
        state: &mut FunctionState,
        depth: usize,
    ) {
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
            self.walk_inside(child, scope, state, child_depth);
        }
    }

    fn record_node(&mut self, node: Node<'_>, scope: S::Scope) -> Vec<EscapeKind> {
        let mut context = RecordContext {
            file: self.file,
            source: self.source,
            index: self.index,
            diagnostics: &mut self.diagnostics,
        };
        S::record_node(node, &mut context, scope)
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

fn is_direct_recursion(node: Node<'_>, source: &str, state: &FunctionState) -> bool {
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
        .utf8_text(source.as_bytes())
        .is_ok_and(|name| name == state.name)
}

pub(crate) fn logical_operator(node: Node<'_>, source: &str) -> Option<&'static str> {
    let operator = node.child_by_field_name("operator")?;
    let text = operator.utf8_text(source.as_bytes()).ok()?;
    match text {
        "&&" => Some("&&"),
        "||" => Some("||"),
        "??" => Some("??"),
        _ => None,
    }
}

fn parent_is_logical<S: MetricSyntax>(node: Node<'_>, source: &str) -> bool {
    node.parent()
        .is_some_and(|parent| S::node_role(parent, source) == NodeRole::Logical)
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

fn switch_arm_count<S: MetricSyntax>(node: Node<'_>) -> usize {
    let Some(body) = node.child_by_field_name("body") else {
        return 0;
    };
    let mut cursor = body.walk();
    body.named_children(&mut cursor)
        .filter(|child| S::is_arm(child.kind()))
        .count()
}
