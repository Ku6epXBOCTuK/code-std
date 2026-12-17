// NOTE: corpus begin bad-pipeline pattern=duplicate-pipeline expect=finding
pub fn usernames(names: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|name| !name.is_empty())
        .map(|name| name.to_lowercase())
        .collect()
}

pub fn labels(names: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|name| !name.is_empty())
        .map(|name| name.to_lowercase())
        .collect()
}
// NOTE: corpus end bad-pipeline
