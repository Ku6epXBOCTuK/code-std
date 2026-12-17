// NOTE: corpus begin good-pipeline pattern=duplicate-pipeline expect=clean
fn positive_names(names: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|name| !name.is_empty())
        .map(|name| name.to_lowercase())
        .collect()
}

pub fn usernames(names: &[String]) -> Vec<String> {
    positive_names(names)
}

pub fn labels(names: &[String]) -> Vec<String> {
    positive_names(names)
}
// NOTE: corpus end good-pipeline
