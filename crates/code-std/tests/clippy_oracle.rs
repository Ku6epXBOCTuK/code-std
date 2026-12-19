mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn workspace_manifest_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn oracle_dir() -> PathBuf {
    workspace_manifest_dir().join("tests/oracle-clippy")
}

fn target_dir() -> PathBuf {
    workspace_manifest_dir().join("../../target/clippy-oracle")
}

#[test]
fn unwrap_and_expect_match_clippy_ranges() {
    let oracle = oracle_dir();
    let our_output = common::command()
        .args(["check", "src/main.rs", "--format", "json"])
        .current_dir(&oracle)
        .output()
        .expect("run code-std on clippy oracle");
    assert_eq!(our_output.status.code(), Some(1), "blocking check passed");
    assert!(
        String::from_utf8_lossy(&our_output.stderr).contains("blocking findings"),
        "gate failure was not reported: {}",
        String::from_utf8_lossy(&our_output.stderr)
    );
    let our_report: Value =
        serde_json::from_slice(&our_output.stdout).expect("parse code-std report as JSON");
    let our_ranges = report_ranges(&our_report);

    let clippy_output = Command::new("cargo")
        .args([
            "clippy",
            "--offline",
            "--locked",
            "--quiet",
            "--message-format=json",
            "--",
            "-W",
            "clippy::unwrap_used",
            "-W",
            "clippy::expect_used",
        ])
        .current_dir(&oracle)
        .env("CARGO_TARGET_DIR", target_dir())
        .output()
        .expect("run cargo clippy on oracle");
    assert!(
        clippy_output.status.success(),
        "cargo clippy failed on oracle: {}",
        String::from_utf8_lossy(&clippy_output.stderr)
    );
    let clippy_ranges = clippy_ranges(&clippy_output.stdout);

    assert_eq!(our_ranges.len(), 2, "expected two findings in oracle");
    assert_eq!(
        our_ranges, clippy_ranges,
        "code-std ranges differ from Clippy on the oracle fixture"
    );
}

fn report_ranges(report: &Value) -> Vec<(u64, u64, String)> {
    let mut ranges: Vec<(u64, u64, String)> = report["findings"]
        .as_array()
        .expect("findings array")
        .iter()
        .filter(|finding| finding["kind"] == "diagnostic")
        .map(|diagnostic| {
            let rule_id = diagnostic["rule_id"].as_str().expect("rule_id string");
            let clippy_code = match rule_id {
                "rust.unwrap" => "clippy::unwrap_used",
                "rust.expect" => "clippy::expect_used",
                other => panic!("unexpected rule id `{other}`"),
            };
            (
                diagnostic["location"]["range"]["start_byte"]
                    .as_u64()
                    .expect("start_byte"),
                diagnostic["location"]["range"]["end_byte"]
                    .as_u64()
                    .expect("end_byte"),
                clippy_code.to_owned(),
            )
        })
        .collect();
    ranges.sort();
    ranges
}

fn clippy_ranges(stdout: &[u8]) -> Vec<(u64, u64, String)> {
    let mut ranges = Vec::new();
    for line in String::from_utf8_lossy(stdout).lines() {
        let message: Value = serde_json::from_str(line).expect("parse cargo JSON line");
        if message["reason"] != "compiler-message" {
            continue;
        }
        let Some(code) = message["message"]["code"]["code"].as_str() else {
            continue;
        };
        if !matches!(code, "clippy::unwrap_used" | "clippy::expect_used") {
            continue;
        }
        for span in message["message"]["spans"].as_array().expect("spans array") {
            if span["is_primary"].as_bool() != Some(true) {
                continue;
            }
            ranges.push((
                span["byte_start"].as_u64().expect("byte_start"),
                span["byte_end"].as_u64().expect("byte_end"),
                code.to_owned(),
            ));
        }
    }
    ranges.sort();
    ranges
}
