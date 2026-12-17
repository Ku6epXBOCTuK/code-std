// NOTE: corpus begin bad-test-setup pattern=duplicated-test-setup expect=finding
struct Config {
    name: String,
    retries: u32,
}

#[test]
fn keeps_name() {
    let config = Config {
        name: "default".to_owned(),
        retries: 3,
    };
    assert_eq!(config.name, "default");
}

#[test]
fn keeps_retries() {
    let config = Config {
        name: "default".to_owned(),
        retries: 3,
    };
    assert_eq!(config.retries, 3);
}
// NOTE: corpus end bad-test-setup
