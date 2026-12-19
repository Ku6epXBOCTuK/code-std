mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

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
    common::command()
        .args(args)
        .current_dir(directory)
        .output()
        .expect("run code-std")
}

const CLONE_COPY: &str = "pub fn classify(value: u32) -> u32 {\n    let mut total = 0;\n    for item in 1..value {\n        if item % 2 == 0 {\n            total += item;\n        } else {\n            total += item * 2;\n        }\n    }\n    let doubled = total * 2;\n    let tripled = total * 3;\n    let adjusted = doubled + tripled;\n    let normalized = adjusted / 2;\n    if normalized > 0 {\n        normalized + total\n    } else {\n        adjusted + total\n    }\n}\n";

fn clone_source() -> String {
    format!("{CLONE_COPY}{CLONE_COPY}pub fn value() -> u32 {{\n    1\n}}\n")
}

#[test]
fn check_defaults_to_text_output() {
    let directory = temp_case("report-default-text");
    let output = run(&directory, &["check", "src"]);
    assert_eq!(output.status.code(), Some(1), "blocking check passed");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("blocking findings"),
        "gate failure was not reported: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("src/lib.rs:2:"));
    assert!(stdout.contains("rust.unwrap [error]"));
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn adjacent_token_clone_in_one_file_is_reported_as_one_class() {
    let directory = temp_case("report-adjacent-token-clone");
    let source = clone_source();
    fs::write(directory.join("src/lib.rs"), &source).expect("write clone test source");
    let output = run(&directory, &["check", "src", "--format", "json"]);
    assert_eq!(output.status.code(), Some(1), "blocking check passed");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("blocking findings"),
        "gate failure was not reported: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("parse check report");
    let findings = report["findings"].as_array().expect("findings array");
    let token_clone = findings
        .iter()
        .find(|finding| finding["rule_id"] == "rust.token-clone")
        .expect("adjacent token clone is missing");
    assert_eq!(token_clone["severity"], "error");
    assert_eq!(token_clone["clone_type"], "type_1");
    let locations = token_clone["locations"]
        .as_array()
        .expect("clone locations");
    assert_eq!(locations.len(), 2);
    assert_eq!(locations[0]["file"], "src/lib.rs");
    assert_eq!(locations[1]["file"], "src/lib.rs");
    let left_start = locations[0]["range"]["start_byte"]
        .as_u64()
        .expect("left start");
    let left_end = locations[0]["range"]["end_byte"]
        .as_u64()
        .expect("left end");
    let right_start = locations[1]["range"]["start_byte"]
        .as_u64()
        .expect("right start");
    assert_eq!(left_start, 0);
    assert_eq!(right_start, CLONE_COPY.len() as u64);
    assert!(left_end <= right_start);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn declaration_files_are_ignored_by_walks_and_named_paths() {
    let directory = temp_case("report-declaration-files");
    fs::write(
        directory.join("src/schema.d.ts"),
        "// @ts-ignore\ndeclare const value: any;\n",
    )
    .expect("write declaration file");
    let output = run(&directory, &["check", "src", "--format", "json"]);
    assert_eq!(output.status.code(), Some(1), "blocking check passed");
    let report: Value = serde_json::from_slice(&output.stdout).expect("parse check report");
    let findings = report["findings"].as_array().expect("findings array");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["rule_id"], "rust.unwrap");
    let metrics = report["metrics"].as_array().expect("metrics array");
    assert!(
        metrics
            .iter()
            .all(|row| row["file"].as_str() != Some("src/schema.d.ts")),
        "declaration file appeared in metrics"
    );

    let explicit = run(
        &directory,
        &["check", "src/schema.d.ts", "--format", "json"],
    );
    assert!(
        explicit.status.success(),
        "explicit check failed: {}",
        String::from_utf8_lossy(&explicit.stderr)
    );
    let report: Value = serde_json::from_slice(&explicit.stdout).expect("parse explicit report");
    assert_eq!(report["findings"].as_array().map(Vec::len), Some(0));
    assert_eq!(report["metrics"].as_array().map(Vec::len), Some(0));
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

#[test]
fn baseline_suppresses_blocking_findings_before_gate() {
    let directory = temp_case("report-baseline-blocking");
    fs::write(directory.join("src/lib.rs"), clone_source()).expect("write clone test source");
    let written = run(
        &directory,
        &["baseline", "src", "--output", "baseline.json"],
    );
    assert!(
        written.status.success(),
        "baseline failed: {}",
        String::from_utf8_lossy(&written.stderr)
    );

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
        "baseline did not clear the gate: {}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let report: Value = serde_json::from_slice(&checked.stdout).expect("parse report");
    assert_eq!(report["findings"].as_array().map(Vec::len), Some(0));
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn diff_suppresses_blocking_findings_before_gate() {
    let directory = temp_case("report-diff-blocking");
    fs::write(directory.join("src/lib.rs"), clone_source()).expect("write clone test source");
    fs::write(
        directory.join("changes.diff"),
        "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,0 +100,1 @@\n+// unrelated\n",
    )
    .expect("write diff");
    let output = run(
        &directory,
        &["check", "src", "--format", "json", "--diff", "changes.diff"],
    );
    assert!(
        output.status.success(),
        "diff did not clear the gate: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("parse report");
    assert_eq!(report["findings"].as_array().map(Vec::len), Some(0));
    let _ = fs::remove_dir_all(&directory);
}
