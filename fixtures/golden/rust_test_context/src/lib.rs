pub struct Example;

pub fn production(value: Option<u8>) -> u8 {
    value.expect("production")
}

#[cfg(not(test))]
pub fn production_only(value: Option<u8>) -> u8 {
    value.unwrap()
}

#[cfg(any(test, feature = "x"))]
pub fn mixed(value: Option<u8>) -> u8 {
    value.expect("mixed")
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod inline_tests {
    mod child_tests;
}

#[path = "alt_module.rs"]
mod alt_module;

#[cfg(test)]
#[path = "alt_test.rs"]
mod alt_test;

mod shared;

mod file_cfg_test;

mod file_cfg_not_test;

pub fn statement_scope(value: Option<u8>) -> Option<u8> {
    #[cfg(test)]
    let _ = value.expect("test only");
    value
}

#[cfg(test)]
impl Example {
    pub fn test_only(value: Option<u8>) -> u8 {
        value.expect("test only")
    }
}

#[cfg(all(test, unix))]
pub fn all_test_platform(value: Option<u8>) -> u8 {
    value.unwrap()
}
