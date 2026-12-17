// NOTE: corpus begin good-format pattern=copy-paste-format expect=clean
fn format_pair(key: &str, value: &str) -> String {
    format!("{key}: {value}")
}

pub fn describe_host(host: &str, port: u16) -> String {
    format_pair(host, &port.to_string())
}

pub fn describe_user(user: &str, role: &str) -> String {
    format_pair(user, role)
}
// NOTE: corpus end good-format
