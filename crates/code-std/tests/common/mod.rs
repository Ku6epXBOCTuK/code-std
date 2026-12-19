use std::process::Command;

pub(crate) fn command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cstd"))
}
