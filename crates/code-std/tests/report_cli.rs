use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn temp_case(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-tmp")
        .join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(directory.join("src")).expect("create report test directory");
    fs::write(
        directory.join("src/lib.rs"),
        "pub fn value(input: Option<u32>) -> u32 {\n    input.unwrap()\n}\n",
    )
    .expect("write report test source");
    directory
}

fn run(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_code-std"))
        .args(args)
        .current_dir(directory)
        .output()
        .expect("run code-std")
}

#[test]
fn check_defaults_to_text_output() {
    let directory = temp_case("report-default-text");
    let output = run(&directory, &["check", "src"]);
    assert!(
        output.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("src/lib.rs:2:"));
    assert!(stdout.contains("rust.unwrap [advisory]"));
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn unsupported_diff_fails_without_report() {
    let directory = temp_case("report-bad-diff");
    fs::write(
        directory.join("changes.diff"),
        "diff --git a/src/lib.rs b/src/lib.rs\nBinary files a/src/lib.rs and b/src/lib.rs differ\n",
    )
    .expect("write binary diff");
    let output = run(
        &directory,
        &["check", "src", "--format", "json", "--diff", "changes.diff"],
    );
    assert!(!output.status.success(), "binary diff was accepted");
    assert!(output.stdout.is_empty(), "invalid diff produced a report");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("binary diffs are not supported"),
        "unexpected error: {stderr}"
    );
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn missing_baseline_fails_without_report() {
    let directory = temp_case("report-missing-baseline");
    let output = run(
        &directory,
        &[
            "check",
            "src",
            "--format",
            "json",
            "--baseline",
            "missing.json",
        ],
    );
    assert!(!output.status.success(), "missing baseline was accepted");
    assert!(
        output.stdout.is_empty(),
        "missing baseline produced a report"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot access baseline"),
        "unexpected error: {stderr}"
    );
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn baseline_command_suppresses_written_findings() {
    let directory = temp_case("report-baseline-command");
    let written = run(
        &directory,
        &["baseline", "src", "--output", "baseline.json"],
    );
    assert!(
        written.status.success(),
        "baseline failed: {}",
        String::from_utf8_lossy(&written.stderr)
    );
    let baseline_text = fs::read_to_string(directory.join("baseline.json")).expect("read baseline");
    let baseline: Value = serde_json::from_str(&baseline_text).expect("parse baseline");
    assert_eq!(baseline["findings"].as_array().map(Vec::len), Some(1));

    let checked = run(
        &directory,
        &[
            "check",
            "src",
            "--format",
            "json",
            "--baseline",
            "baseline.json",
        ],
    );
    assert!(
        checked.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let report: Value = serde_json::from_slice(&checked.stdout).expect("parse report");
    assert_eq!(report["findings"].as_array().map(Vec::len), Some(0));
    let _ = fs::remove_dir_all(&directory);
}
