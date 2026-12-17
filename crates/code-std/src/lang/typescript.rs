use std::path::Path;

use tree_sitter::{Node, Parser, Tree};

use crate::diagnostic::{Diagnostic, Severity};
use crate::lang::FileRole;
use crate::rule::{Rule, TestPolicy};

const AS_RULE: Rule = Rule {
    id: "typescript.as",
    pattern: "as",
    severity: Severity::Advisory,
    gate: None,
    test_policy: TestPolicy::AllCode,
};

pub(crate) const RULES: [Rule; 1] = [AS_RULE];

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

pub(crate) fn analyze(
    file: &str,
    path: &Path,
    source: &str,
    _role: FileRole,
) -> Result<Vec<Diagnostic>, String> {
    let tree = parse(path, source)?;
    let mut diagnostics = Vec::new();
    visit(tree.root_node(), file, source, &mut diagnostics);
    Ok(diagnostics)
}

fn visit(node: Node<'_>, file: &str, source: &str, diagnostics: &mut Vec<Diagnostic>) {
    if node.kind() == "as_expression" {
        diagnostics.push(Diagnostic::new(
            AS_RULE.id,
            AS_RULE.severity,
            file,
            source,
            node.start_byte(),
            node.end_byte(),
            "`as` assertion skips type checking; narrow the value explicitly",
        ));
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        visit(child, file, source, diagnostics);
    }
}
