// NOTE: corpus begin good-test-setup pattern=duplicated-test-setup expect=clean
struct Config {
    name: String,
    retries: u32,
}

fn sample() -> Config {
    Config {
        name: "default".to_owned(),
        retries: 3,
    }
}

#[test]
fn keeps_name() {
    assert_eq!(sample().name, "default");
}

#[test]
fn keeps_retries() {
    assert_eq!(sample().retries, 3);
}
// NOTE: corpus end good-test-setup
