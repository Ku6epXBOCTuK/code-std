// NOTE: corpus begin good-unrelated pattern=unrelated-items expect=clean
mod parsing {
    pub fn parse(text: &str) -> Option<u32> {
        text.parse().ok()
    }
}

mod formatting {
    pub fn render(value: u32) -> String {
        format!("value={value}")
    }
}
// NOTE: corpus end good-unrelated
