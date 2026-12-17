// NOTE: corpus begin good-matches pattern=matches-macro expect=clean
pub fn is_blocked(flag: Option<u8>) -> bool {
    matches!(flag, Some(0) | Some(1))
}
// NOTE: corpus end good-matches
