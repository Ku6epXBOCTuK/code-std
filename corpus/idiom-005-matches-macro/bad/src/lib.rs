// NOTE: corpus begin bad-matches pattern=matches-macro expect=finding
pub fn is_blocked(flag: Option<u8>) -> bool {
    match flag {
        Some(0) | Some(1) => true,
        _ => false,
    }
}
// NOTE: corpus end bad-matches
