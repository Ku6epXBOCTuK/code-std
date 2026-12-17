// NOTE: corpus begin bad-if-let pattern=if-let expect=finding
pub fn log_value(maybe: Option<&str>) -> String {
    let mut output = String::new();
    match maybe {
        Some(value) => output.push_str(value),
        None => {}
    }
    output
}
// NOTE: corpus end bad-if-let
