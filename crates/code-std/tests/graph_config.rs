use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_case(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-tmp")
        .join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(directory.join("src")).expect("create test case directory");
    fs::write(directory.join("src/main.ts"), "export const value = 1;\n")
        .expect("write test source");
    directory
}

fn run_check(directory: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_code-std"))
        .args(["check", ".", "--format", "json"])
        .current_dir(directory)
        .output()
        .expect("run code-std")
}

#[test]
fn invalid_project_config_fails_without_report() {
    let directory = temp_case("graph-invalid-config");
    fs::write(
        directory.join("code-std.json"),
        "{\"version\":1,\"entries\":[\"missing.ts\"]}\n",
    )
    .expect("write invalid config");

    let output = run_check(&directory);
    assert!(!output.status.success(), "invalid config was accepted");
    assert!(output.stdout.is_empty(), "invalid config produced a report");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot load config") && stderr.contains("missing.ts"),
        "unexpected error for invalid config: {stderr}"
    );

    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn invalid_tsconfig_fails_without_report() {
    let directory = temp_case("graph-invalid-tsconfig");
    fs::write(directory.join("tsconfig.json"), "{ invalid\n").expect("write invalid tsconfig");

    let output = run_check(&directory);
    assert!(!output.status.success(), "invalid tsconfig was accepted");
    assert!(
        output.stdout.is_empty(),
        "invalid tsconfig produced a report"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot load config") && stderr.contains("tsconfig"),
        "unexpected error for invalid tsconfig: {stderr}"
    );

    let _ = fs::remove_dir_all(&directory);
}
