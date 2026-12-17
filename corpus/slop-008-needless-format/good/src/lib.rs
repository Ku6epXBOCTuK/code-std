// NOTE: corpus begin good-format-slop pattern=needless-format expect=clean
pub fn label(name: &str) -> String {
    name.to_owned()
}
// NOTE: corpus end good-format-slop
