// NOTE: corpus begin good-validation pattern=repeated-validation expect=clean
fn validate_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("empty name");
    }
    Ok(())
}

pub fn rename(old: &str, new: &str) -> Result<(), &'static str> {
    validate_name(old)?;
    validate_name(new)
}
// NOTE: corpus end good-validation
