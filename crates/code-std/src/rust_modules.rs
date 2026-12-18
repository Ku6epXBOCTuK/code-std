use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tree_sitter::Node;

use crate::check::CheckError;
use crate::lang::rust;
use crate::text::unquote_string;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ModuleTargetKind {
    Mod,
    Include,
}

#[derive(Debug, Clone)]
pub(crate) struct ModuleTarget {
    pub(crate) file: PathBuf,
    pub(crate) module_path: Vec<String>,
    pub(crate) test_only: bool,
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
    pub(crate) kind: ModuleTargetKind,
}

pub(crate) fn collect_module_targets(
    node: Node<'_>,
    source: &str,
    current_file: &Path,
    is_root: bool,
    base_module_path: &[String],
    inherited_test: bool,
) -> Result<Vec<ModuleTarget>, CheckError> {
    let base_dir = module_base_dir(current_file, is_root);
    let mut collector = TargetCollector {
        source,
        current_file,
        base_dir,
        base_module_path,
        inline_stack: Vec::new(),
        targets: Vec::new(),
    };
    collector.collect(node, inherited_test)?;
    Ok(collector.targets)
}

struct TargetCollector<'a> {
    source: &'a str,
    current_file: &'a Path,
    base_dir: PathBuf,
    base_module_path: &'a [String],
    inline_stack: Vec<String>,
    targets: Vec<ModuleTarget>,
}

impl TargetCollector<'_> {
    fn collect(&mut self, node: Node<'_>, inherited_test: bool) -> Result<(), CheckError> {
        let syntax_test = inherited_test || rust::node_has_test_only_attribute(node, self.source);
        match node.kind() {
            "mod_item" => {
                let Some(name_node) = node.child_by_field_name("name") else {
                    return Ok(());
                };
                let Ok(name) = name_node.utf8_text(self.source.as_bytes()) else {
                    return Ok(());
                };
                if let Some(body) = node.child_by_field_name("body") {
                    self.inline_stack.push(name.to_owned());
                    self.collect(body, syntax_test)?;
                    self.inline_stack.pop();
                } else {
                    let path_override = mod_path_override(node, self.source);
                    let mut module_path = self.base_module_path.to_vec();
                    module_path.extend(self.inline_stack.iter().cloned());
                    module_path.push(name.to_owned());
                    for target in resolve_module_file(
                        self.current_file,
                        &self.base_dir,
                        &self.inline_stack,
                        name,
                        path_override.as_deref(),
                    )? {
                        self.targets.push(ModuleTarget {
                            file: target,
                            module_path: module_path.clone(),
                            test_only: syntax_test,
                            start_byte: name_node.start_byte(),
                            end_byte: name_node.end_byte(),
                            kind: ModuleTargetKind::Mod,
                        });
                    }
                }
            }
            "macro_invocation" => {
                if let Some((target, start_byte, end_byte)) =
                    include_target(node, self.source, self.current_file)?
                {
                    let mut module_path = self.base_module_path.to_vec();
                    module_path.extend(self.inline_stack.iter().cloned());
                    self.targets.push(ModuleTarget {
                        file: target,
                        module_path,
                        test_only: syntax_test,
                        start_byte,
                        end_byte,
                        kind: ModuleTargetKind::Include,
                    });
                }
            }
            _ => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.collect(child, syntax_test)?;
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn module_base_dir(path: &Path, is_root: bool) -> PathBuf {
    let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
    if is_root || path.file_name() == Some(OsStr::new("mod.rs")) {
        parent
    } else {
        parent.join(path.file_stem().unwrap_or_default())
    }
}

fn mod_path_override(node: Node<'_>, source: &str) -> Option<String> {
    let mut result = None;
    let mut previous = node.prev_named_sibling();
    while let Some(sibling) = previous {
        match sibling.kind() {
            "attribute_item" => {
                if let Some(value) = path_attribute_value(sibling, source) {
                    result = Some(value);
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        previous = sibling.prev_named_sibling();
    }
    result
}

fn path_attribute_value(attribute_item: Node<'_>, source: &str) -> Option<String> {
    if rust::attribute_item_path(attribute_item, source).as_deref() != Some("path") {
        return None;
    }
    let attribute = attribute_item.named_child(0)?;
    let value = attribute.child_by_field_name("value")?;
    let text = value.utf8_text(source.as_bytes()).ok()?;
    unquote_string(text)
}

fn resolve_module_file(
    current_file: &Path,
    base_dir: &Path,
    inline_stack: &[String],
    name: &str,
    path_override: Option<&str>,
) -> Result<Vec<PathBuf>, CheckError> {
    let mut targets = Vec::new();
    if let Some(relative) = path_override {
        let directory = if inline_stack.is_empty() {
            current_file
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| base_dir.to_path_buf())
        } else {
            let mut directory = base_dir.to_path_buf();
            for part in inline_stack {
                directory.push(part);
            }
            directory
        };
        if let Some(target) = canonical_file(&directory.join(relative))? {
            targets.push(target);
        }
        return Ok(targets);
    }

    let mut directory = base_dir.to_path_buf();
    for part in inline_stack {
        directory.push(part);
    }
    if let Some(target) = canonical_file(&directory.join(format!("{name}.rs")))? {
        targets.push(target);
    }
    if let Some(target) = canonical_file(&directory.join(name).join("mod.rs"))? {
        targets.push(target);
    }
    Ok(targets)
}

pub(crate) fn canonical_file(path: &Path) -> Result<Option<PathBuf>, CheckError> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            fs::canonicalize(path)
                .map(Some)
                .map_err(|source| CheckError::Io {
                    path: path.to_path_buf(),
                    source,
                })
        }
        Ok(_) => Ok(None),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(CheckError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn include_target(
    node: Node<'_>,
    source: &str,
    current_file: &Path,
) -> Result<Option<(PathBuf, usize, usize)>, CheckError> {
    let Some(macro_node) = node.child_by_field_name("macro") else {
        return Ok(None);
    };
    let Ok(macro_text) = macro_node.utf8_text(source.as_bytes()) else {
        return Ok(None);
    };
    let compact: String = macro_text
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    if compact != "include" && !compact.ends_with("::include") {
        return Ok(None);
    }
    let mut cursor = node.walk();
    let Some(token_tree) = node
        .named_children(&mut cursor)
        .find(|child| child.kind() == "token_tree")
    else {
        return Ok(None);
    };
    let Some(literal) = first_string_literal(token_tree) else {
        return Ok(None);
    };
    let Ok(text) = literal.utf8_text(source.as_bytes()) else {
        return Ok(None);
    };
    let Some(relative) = unquote_string(text) else {
        return Ok(None);
    };
    let Some(directory) = current_file.parent() else {
        return Ok(None);
    };
    let Some(target) = canonical_file(&directory.join(relative))? else {
        return Ok(None);
    };
    Ok(Some((target, literal.start_byte(), literal.end_byte())))
}

fn first_string_literal(node: Node<'_>) -> Option<Node<'_>> {
    if node.kind() == "string_literal" {
        return Some(node);
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if let Some(found) = first_string_literal(child) {
            return Some(found);
        }
    }
    None
}
