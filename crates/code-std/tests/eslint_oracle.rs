mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const ESLINT_RULE: &str = "@typescript-eslint/consistent-type-assertions";

fn manifest_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn workspace_root() -> PathBuf {
    manifest_dir().join("../..")
}

fn oracle_dir() -> PathBuf {
    manifest_dir().join("tests/oracle-eslint")
}

#[test]
fn as_assertions_match_eslint_ranges() {
    let oracle = oracle_dir();
    let source_path = oracle.join("src/main.ts");
    let source = fs::read_to_string(&source_path).expect("read oracle source");

    let our_output = common::command()
        .args(["check", "src/main.ts", "--format", "json"])
        .current_dir(&oracle)
        .output()
        .expect("run code-std on eslint oracle");
    assert_eq!(our_output.status.code(), Some(1), "blocking check passed");
    assert!(
        String::from_utf8_lossy(&our_output.stderr).contains("blocking findings"),
        "gate failure was not reported: {}",
        String::from_utf8_lossy(&our_output.stderr)
    );
    let our_report: Value =
        serde_json::from_slice(&our_output.stdout).expect("parse code-std report as JSON");
    let our_ranges = report_ranges(&our_report);

    let workspace = workspace_root();
    let tsc_output = Command::new("node")
        .arg(workspace.join("node_modules/typescript/bin/tsc"))
        .args(["--noEmit", "-p"])
        .arg(oracle.join("tsconfig.json"))
        .current_dir(&workspace)
        .output()
        .expect("run TypeScript compiler on oracle");
    assert!(
        tsc_output.status.success(),
        "tsc failed on oracle: {}{}",
        String::from_utf8_lossy(&tsc_output.stdout),
        String::from_utf8_lossy(&tsc_output.stderr)
    );

    let eslint_output = Command::new("node")
        .arg(workspace.join("node_modules/eslint/bin/eslint.js"))
        .arg("--config")
        .arg(oracle.join("eslint.config.js"))
        .args(["--format", "json"])
        .arg(&source_path)
        .current_dir(&workspace)
        .output()
        .expect("run eslint on oracle");
    assert!(
        eslint_output.status.success(),
        "eslint failed on oracle: {}{}",
        String::from_utf8_lossy(&eslint_output.stdout),
        String::from_utf8_lossy(&eslint_output.stderr)
    );
    let eslint_ranges = eslint_ranges(&eslint_output.stdout, &source);

    assert_eq!(our_ranges.len(), 2, "expected two findings in oracle");
    assert_eq!(
        our_ranges, eslint_ranges,
        "code-std ranges differ from ESLint on the oracle fixture"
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
            let eslint_rule = match rule_id {
                "typescript.as" => ESLINT_RULE,
                other => panic!("unexpected rule id `{other}`"),
            };
            (
                diagnostic["location"]["range"]["start_byte"]
                    .as_u64()
                    .expect("start_byte"),
                diagnostic["location"]["range"]["end_byte"]
                    .as_u64()
                    .expect("end_byte"),
                eslint_rule.to_owned(),
            )
        })
        .collect();
    ranges.sort();
    ranges
}

fn eslint_ranges(stdout: &[u8], source: &str) -> Vec<(u64, u64, String)> {
    let results: Value = serde_json::from_slice(stdout).expect("parse eslint JSON output");
    let mut ranges = Vec::new();
    for result in results.as_array().expect("eslint results array") {
        for message in result["messages"]
            .as_array()
            .expect("eslint messages array")
        {
            let Some(rule_id) = message["ruleId"].as_str() else {
                continue;
            };
            if rule_id != ESLINT_RULE {
                continue;
            }
            let start_line = message["line"].as_u64().expect("line") as usize;
            let start_column = message["column"].as_u64().expect("column") as usize;
            let end_line = message["endLine"].as_u64().expect("endLine") as usize;
            let end_column = message["endColumn"].as_u64().expect("endColumn") as usize;
            ranges.push((
                byte_offset(source, start_line, start_column) as u64,
                byte_offset(source, end_line, end_column) as u64,
                rule_id.to_owned(),
            ));
        }
    }
    ranges.sort();
    ranges
}

fn byte_offset(source: &str, line: usize, column: usize) -> usize {
    let mut offset = 0usize;
    for (index, raw_line) in source.split_inclusive('\n').enumerate() {
        if index + 1 == line {
            let text = raw_line.strip_suffix('\n').unwrap_or(raw_line);
            let text = text.strip_suffix('\r').unwrap_or(text);
            let mut units = 0usize;
            for (byte_index, character) in text.char_indices() {
                if units >= column - 1 {
                    return offset + byte_index;
                }
                units += character.len_utf16();
            }
            return offset + text.len();
        }
        offset += raw_line.len();
    }
    source.len()
}
