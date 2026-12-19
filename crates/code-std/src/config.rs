use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use serde::Deserialize;

const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub(crate) struct Config {
    root: PathBuf,
    pub(crate) entries: Option<BTreeSet<PathBuf>>,
    pub(crate) areas: Vec<AreaRule>,
    exclude: Gitignore,
}

#[derive(Debug, Clone)]
pub(crate) struct AreaRule {
    pub(crate) name: String,
    pub(crate) from: PathPrefix,
    pub(crate) forbid: Vec<PathPrefix>,
}

#[derive(Debug, Clone)]
pub(crate) struct PathPrefix {
    components: Vec<String>,
    pub(crate) text: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    version: u32,
    #[serde(default)]
    entries: Option<Vec<String>>,
    #[serde(default)]
    exclude: Option<Vec<String>>,
    #[serde(default)]
    areas: Vec<RawArea>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawArea {
    name: String,
    from: String,
    forbid: Vec<String>,
}

pub(crate) fn load(path: &Path) -> Result<Config, String> {
    let text =
        fs::read_to_string(path).map_err(|source| format!("cannot read config: {source}"))?;
    let raw: RawConfig =
        serde_json::from_str(&text).map_err(|error| format!("cannot parse config: {error}"))?;
    if raw.version != SCHEMA_VERSION {
        return Err(format!(
            "unsupported config version {}; expected {SCHEMA_VERSION}",
            raw.version
        ));
    }
    let root =
        fs::canonicalize(path).map_err(|source| format!("cannot resolve config path: {source}"))?;
    let root = root
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "config has no parent directory".to_owned())?;

    let entries = match raw.entries {
        Some(entries) => {
            if entries.is_empty() {
                return Err("entries must not be empty when present".to_owned());
            }
            let mut resolved = BTreeSet::new();
            for entry in entries {
                let relative = normalize_relative(&entry)
                    .ok_or_else(|| format!("invalid entry path `{entry}`"))?;
                let candidate = root.join(relative);
                let metadata = fs::metadata(&candidate)
                    .map_err(|source| format!("cannot read entry `{entry}`: {source}"))?;
                if !metadata.is_file() {
                    return Err(format!("entry `{entry}` is not a file"));
                }
                let canonical = fs::canonicalize(&candidate)
                    .map_err(|source| format!("cannot resolve entry `{entry}`: {source}"))?;
                resolved.insert(canonical);
            }
            Some(resolved)
        }
        None => None,
    };

    let mut names = BTreeSet::new();
    let mut areas = Vec::new();
    for area in raw.areas {
        if area.name.trim().is_empty() {
            return Err("area name must not be empty".to_owned());
        }
        if !names.insert(area.name.clone()) {
            return Err(format!("duplicate area name `{}`", area.name));
        }
        if area.forbid.is_empty() {
            return Err(format!(
                "area `{}` must forbid at least one prefix",
                area.name
            ));
        }
        let from = PathPrefix::parse(&area.from)
            .ok_or_else(|| format!("invalid area prefix `{}`", area.from))?;
        let mut forbid = Vec::new();
        for prefix in area.forbid {
            forbid.push(
                PathPrefix::parse(&prefix)
                    .ok_or_else(|| format!("invalid area prefix `{prefix}`"))?,
            );
        }
        areas.push(AreaRule {
            name: area.name,
            from,
            forbid,
        });
    }

    let mut exclude_builder = GitignoreBuilder::new(&root);
    if let Some(patterns) = raw.exclude {
        if patterns.is_empty() {
            return Err("exclude must not be empty when present".to_owned());
        }
        for pattern in &patterns {
            let trimmed = pattern.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return Err(format!("invalid exclude pattern `{pattern}`"));
            }
            exclude_builder
                .add_line(None, pattern)
                .map_err(|error| format!("invalid exclude pattern `{pattern}`: {error}"))?;
        }
    }
    let exclude = exclude_builder
        .build()
        .map_err(|error| format!("cannot build exclude matcher: {error}"))?;

    Ok(Config {
        root,
        entries,
        areas,
        exclude,
    })
}

impl Config {
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn excludes(&self, path: &Path, is_dir: bool) -> Option<bool> {
        if !path.starts_with(&self.root) {
            return None;
        }
        match self.exclude.matched(path, is_dir) {
            Match::Ignore(_) => Some(true),
            Match::Whitelist(_) => Some(false),
            Match::None => None,
        }
    }

    pub(crate) fn relative_components(&self, path: &Path) -> Option<Vec<String>> {
        let relative = path.strip_prefix(&self.root).ok()?;
        let mut components = Vec::new();
        for component in relative.components() {
            match component {
                Component::Normal(value) => components.push(value.to_str()?.to_owned()),
                _ => return None,
            }
        }
        Some(components)
    }
}

impl PathPrefix {
    fn parse(raw: &str) -> Option<Self> {
        let normalized = raw.replace('\\', "/");
        let normalized = normalized.trim_end_matches('/');
        if normalized.is_empty() {
            return None;
        }
        let mut components = Vec::new();
        for component in normalized.split('/') {
            if component.is_empty() || component == "." || component == ".." {
                return None;
            }
            components.push(component.to_owned());
        }
        Some(Self {
            components,
            text: normalized.to_owned(),
        })
    }

    pub(crate) fn matches(&self, components: &[String]) -> bool {
        components.len() >= self.components.len()
            && components
                .iter()
                .zip(&self.components)
                .all(|(left, right)| left == right)
    }
}

fn normalize_relative(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let normalized = normalized.strip_prefix("./").unwrap_or(&normalized);
    if normalized.is_empty() || normalized.starts_with('/') || normalized.contains(':') {
        return None;
    }
    let mut path = PathBuf::new();
    for component in normalized.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return None;
        }
        path.push(component);
    }
    Some(path)
}
