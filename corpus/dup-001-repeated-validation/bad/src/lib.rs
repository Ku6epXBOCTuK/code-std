// NOTE: corpus begin bad-validation pattern=repeated-validation expect=finding
pub fn rename(old: &str, new: &str) -> Result<(), &'static str> {
    if old.is_empty() {
        return Err("empty name");
    }
    if new.is_empty() {
        return Err("empty name");
    }
    Ok(())
}
// NOTE: corpus end bad-validation
