// NOTE: corpus begin bad-visibility pattern=overbroad-visibility expect=finding
mod ids {
    pub fn normalize(value: u32) -> u32 {
        value.max(1)
    }

    pub fn issue_id(value: u32) -> u32 {
        normalize(value)
    }
}

pub fn issue(value: u32) -> u32 {
    ids::issue_id(value)
}
// NOTE: corpus end bad-visibility
