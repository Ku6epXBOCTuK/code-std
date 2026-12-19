use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tree_sitter::Tree;

use crate::check::CheckError;
use crate::diagnostic::LineIndex;
use crate::lang::{FileRole, Language, rust};

pub(crate) struct CachedSource {
    pub(crate) source: String,
    pub(crate) line_index: LineIndex,
    pub(crate) tree: Tree,
}

#[derive(Debug, Clone)]
pub(crate) struct ProjectFile {
    pub(crate) display: String,
    pub(crate) path: PathBuf,
    pub(crate) canonical: PathBuf,
    pub(crate) language: Language,
    pub(crate) role: FileRole,
}

pub(crate) fn rust_source<'a>(
    cache: &'a mut BTreeMap<PathBuf, CachedSource>,
    path: &Path,
) -> Result<&'a CachedSource, CheckError> {
    if !cache.contains_key(path) {
        let source = fs::read_to_string(path).map_err(|source| {
            if source.kind() == io::ErrorKind::InvalidData {
                CheckError::InvalidUtf8 {
                    path: path.to_path_buf(),
                }
            } else {
                CheckError::Io {
                    path: path.to_path_buf(),
                    source,
                }
            }
        })?;
        let tree = rust::parse(&source).map_err(|message| CheckError::Parse {
            path: path.to_path_buf(),
            message,
        })?;
        let line_index = LineIndex::new(&source);
        cache.insert(
            path.to_path_buf(),
            CachedSource {
                source,
                line_index,
                tree,
            },
        );
    }
    Ok(&cache[path])
}
