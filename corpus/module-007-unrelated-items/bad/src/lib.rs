// NOTE: corpus begin bad-unrelated pattern=unrelated-items expect=finding
mod helpers {
    pub fn parse(text: &str) -> Option<u32> {
        text.parse().ok()
    }

    pub fn render(value: u32) -> String {
        format!("value={value}")
    }

    pub fn square(value: u32) -> u32 {
        value * value
    }
}
// NOTE: corpus end bad-unrelated
