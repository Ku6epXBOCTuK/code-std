// NOTE: corpus begin bad-format pattern=copy-paste-format expect=finding
pub fn describe_host(host: &str, port: u16) -> String {
    format!("{host}: {port}")
}

pub fn describe_user(user: &str, role: &str) -> String {
    format!("{user}: {role}")
}
// NOTE: corpus end bad-format
