// NOTE: corpus begin good-if-let pattern=if-let expect=clean
pub fn log_value(maybe: Option<&str>) -> String {
    let mut output = String::new();
    if let Some(value) = maybe {
        output.push_str(value);
    }
    output
}
// NOTE: corpus end good-if-let
