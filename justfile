check:
    cargo fmt --all
    cargo clippy --all-targets --all-features -- -D warnings
    cargo test

install:
    cargo install --path crates/code-std --locked --force
