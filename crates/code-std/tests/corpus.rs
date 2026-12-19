mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

use serde_json::Value;

fn corpus_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("corpus")
}

fn run_calibrate(corpus: &Path, extra: &[&str]) -> Output {
    let mut command = common::command();
    command.args([
        "calibrate",
        corpus.to_str().expect("corpus path"),
        "--format",
        "json",
    ]);
    command.args(extra);
    command.output().expect("run code-std calibrate")
}

#[test]
fn corpus_calibrates_without_false_positives() {
    let output = run_calibrate(&corpus_root(), &["--gate"]);
    assert!(
        output.status.success(),
        "calibration failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value =
        serde_json::from_slice(&output.stdout).expect("parse calibration report as JSON");
    let cases = report["cases"].as_u64().expect("cases count");
    assert!(
        (30..=50).contains(&cases),
        "expected 30 to 50 corpus cases, got {cases}"
    );
    for category in ["idiom", "duplication", "module_structure", "local_slop"] {
        let count = report["categories"][category].as_u64().unwrap_or(0);
        assert!(count > 0, "corpus has no `{category}` cases");
    }
    let rules = report["rules"].as_array().expect("rules array");
    for rule_id in [
        "graph.area-boundary",
        "graph.cycle",
        "graph.orphan",
        "rust.expect",
        "rust.unwrap",
        "rust.token-clone",
        "typescript.as",
        "typescript.token-clone",
    ] {
        let rule = rules
            .iter()
            .find(|rule| rule["rule_id"] == rule_id)
            .unwrap_or_else(|| panic!("missing calibration entry for `{rule_id}`"));
        assert!(
            rule["labels"].as_u64().is_some_and(|count| count > 0),
            "`{rule_id}` has no labeled regions in the corpus"
        );
        assert!(
            rule["clean_labels"].as_u64().is_some_and(|count| count > 0),
            "`{rule_id}` has no clean labeled regions in the corpus"
        );
        assert!(
            rule["true_positives"]
                .as_u64()
                .is_some_and(|count| count > 0),
            "`{rule_id}` has no true positives in the corpus"
        );
        assert_eq!(rule["false_positives"].as_u64(), Some(0));
        assert_eq!(rule["false_negatives"].as_u64(), Some(0));
        assert_eq!(rule["severity"], "error");
        assert_eq!(rule["gate"]["max_false_positives"].as_u64(), Some(0));
    }
    for rule_id in ["rust.token-clone", "typescript.token-clone"] {
        let rule = rules
            .iter()
            .find(|rule| rule["rule_id"] == rule_id)
            .expect("clone calibration rule");
        assert!(
            rule["labels"].as_u64().is_some_and(|count| count >= 2),
            "`{rule_id}` has too few calibration labels"
        );
    }
}

fn write_rust_case(name: &str, bad: &str, good: &str) -> PathBuf {
    let temp = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-tmp")
        .join(name);
    let _ = fs::remove_dir_all(&temp);
    let case_dir = temp.join("dup-001-pair");
    fs::create_dir_all(case_dir.join("good/src")).expect("create good dir");
    fs::create_dir_all(case_dir.join("bad/src")).expect("create bad dir");
    fs::write(
        case_dir.join("case.json"),
        r#"{
  "schema_version": 1,
  "id": "dup-001-pair",
  "title": "Pair labels",
  "category": "duplication",
  "language": "rust",
  "source": {
    "repository": "test",
    "reference": "test",
    "path": "src/lib.rs",
    "relationship": "test"
  },
  "good": { "rationale": "clean" },
  "bad": { "rationale": "finding" }
}
"#,
    )
    .expect("write case metadata");
    fs::write(case_dir.join("bad/src/lib.rs"), bad).expect("write bad file");
    fs::write(case_dir.join("good/src/lib.rs"), good).expect("write good file");
    temp
}

const CLEAN_GOOD: &str = "// NOTE: corpus begin good pattern=unwrap expect=clean\npub fn value(input: u32) -> u32 {\n    input\n}\n// NOTE: corpus end good\n";

#[test]
fn gated_rule_without_labels_fails_gate() {
    let bad = "// NOTE: corpus begin bad pattern=unwrap expect=finding\nfn value(input: Option<u32>) -> u32 {\n    input.unwrap()\n}\n// NOTE: corpus end bad\n";
    let temp = write_rust_case("gate-without-labels", bad, CLEAN_GOOD);
    let output = run_calibrate(&temp, &["--gate"]);
    assert!(!output.status.success(), "uncalibrated gate was accepted");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("declares blocking gate without calibration labels"),
        "unexpected error: {stderr}"
    );
    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn pair_label_requires_both_sides() {
    let bad = "// NOTE: corpus begin pair side=left pattern=token-clone expect=finding\npub fn value() -> u32 {\n    1\n}\n// NOTE: corpus end pair\n";
    let temp = write_rust_case("pair-missing-side", bad, CLEAN_GOOD);
    let output = run_calibrate(&temp, &[]);
    assert!(
        !output.status.success(),
        "incomplete pair label was accepted"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("has no right side"),
        "unexpected error: {stderr}"
    );
    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn pair_label_rejects_duplicate_side() {
    let bad = "// NOTE: corpus begin pair side=left pattern=token-clone expect=finding\npub fn first() -> u32 {\n    1\n}\n// NOTE: corpus end pair\n// NOTE: corpus begin pair side=left pattern=token-clone expect=finding\npub fn second() -> u32 {\n    2\n}\n// NOTE: corpus end pair\n";
    let temp = write_rust_case("pair-duplicate-side", bad, CLEAN_GOOD);
    let output = run_calibrate(&temp, &[]);
    assert!(!output.status.success(), "duplicate pair side was accepted");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("duplicate left side"),
        "unexpected error: {stderr}"
    );
    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn pair_label_rejects_attributes_on_right_side() {
    let bad = "// NOTE: corpus begin pair side=right pattern=token-clone expect=finding\npub fn value() -> u32 {\n    1\n}\n// NOTE: corpus end pair\n";
    let temp = write_rust_case("pair-right-attributes", bad, CLEAN_GOOD);
    let output = run_calibrate(&temp, &[]);
    assert!(
        !output.status.success(),
        "right side attributes were accepted"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("right side must not declare"),
        "unexpected error: {stderr}"
    );
    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn pair_label_rejects_mixing_with_single_marker() {
    let bad = "// NOTE: corpus begin pair pattern=token-clone expect=finding\npub fn first() -> u32 {\n    1\n}\n// NOTE: corpus end pair\n// NOTE: corpus begin pair side=right\npub fn second() -> u32 {\n    2\n}\n// NOTE: corpus end pair\n";
    let temp = write_rust_case("pair-mixed-single", bad, CLEAN_GOOD);
    let output = run_calibrate(&temp, &[]);
    assert!(!output.status.success(), "mixed label was accepted");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("mixes single and pair"),
        "unexpected error: {stderr}"
    );
    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn pair_label_counts_clone_findings_on_clean_regions_as_false_positives() {
    let bad = "// NOTE: corpus begin pair side=left pattern=token-clone expect=clean\npub fn classify(value: u32) -> u32 {\n    let mut total = 0;\n    for item in 1..value {\n        if item % 2 == 0 {\n            total += item;\n        } else {\n            total += item * 2;\n        }\n    }\n    let doubled = total * 2;\n    let tripled = total * 3;\n    let adjusted = doubled + tripled;\n    let normalized = adjusted / 2;\n    if normalized > 0 {\n        normalized + total\n    } else {\n        adjusted + total\n    }\n}\n// NOTE: corpus end pair\n// NOTE: corpus begin pair side=right\npub fn classify(value: u32) -> u32 {\n    let mut total = 0;\n    for item in 1..value {\n        if item % 2 == 0 {\n            total += item;\n        } else {\n            total += item * 2;\n        }\n    }\n    let doubled = total * 2;\n    let tripled = total * 3;\n    let adjusted = doubled + tripled;\n    let normalized = adjusted / 2;\n    if normalized > 0 {\n        normalized + total\n    } else {\n        adjusted + total\n    }\n}\n// NOTE: corpus end pair\n// NOTE: corpus begin bad pattern=unwrap expect=finding\nfn value(input: Option<u32>) -> u32 {\n    input.unwrap()\n}\n// NOTE: corpus end bad\n";
    let temp = write_rust_case("pair-false-positive", bad, CLEAN_GOOD);
    let output = run_calibrate(&temp, &[]);
    assert!(
        output.status.success(),
        "calibration failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("parse calibration report");
    let rule = report["rules"]
        .as_array()
        .expect("rules array")
        .iter()
        .find(|rule| rule["rule_id"] == "rust.token-clone")
        .expect("rust.token-clone report");
    assert!(
        rule["false_positives"]
            .as_u64()
            .is_some_and(|count| count > 0),
        "clean pair did not count a false positive"
    );
    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn calibration_output_is_deterministic() {
    let root = corpus_root();
    let first = run_calibrate(&root, &[]);
    let second = run_calibrate(&root, &[]);
    assert!(first.status.success(), "first calibration failed");
    assert!(second.status.success(), "second calibration failed");
    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn corpus_validation_rejects_unclosed_region() {
    let temp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-tmp/unclosed-corpus");
    let _ = fs::remove_dir_all(&temp);
    let case_dir = temp.join("idiom-001-unclosed");
    fs::create_dir_all(case_dir.join("good/src")).expect("create good dir");
    fs::create_dir_all(case_dir.join("bad/src")).expect("create bad dir");
    fs::write(
        case_dir.join("case.json"),
        r#"{
  "schema_version": 1,
  "id": "idiom-001-unclosed",
  "title": "Unclosed region",
  "category": "idiom",
  "language": "rust",
  "source": {
    "repository": "test",
    "reference": "test",
    "path": "src/lib.rs",
    "relationship": "test"
  },
  "good": { "rationale": "test" },
  "bad": { "rationale": "test" }
}
"#,
    )
    .expect("write case metadata");
    fs::write(
        case_dir.join("good/src/lib.rs"),
        "// NOTE: corpus begin good pattern=unwrap expect=clean\npub fn value() -> u32 { 1 }\n// NOTE: corpus end good\n",
    )
    .expect("write good file");
    fs::write(
        case_dir.join("bad/src/lib.rs"),
        "// NOTE: corpus begin bad pattern=unwrap expect=finding\npub fn value() -> u32 { 1 }\n",
    )
    .expect("write bad file");

    let output = run_calibrate(&temp, &[]);
    assert!(!output.status.success(), "unclosed region was accepted");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("has no end marker"),
        "unexpected error for unclosed region: {stderr}"
    );
    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn type_script_corpus_calibrates_as_assertions() {
    let temp =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-tmp/typescript-corpus");
    let _ = fs::remove_dir_all(&temp);
    let case_dir = temp.join("idiom-001-as-assertion");
    fs::create_dir_all(case_dir.join("good/src")).expect("create good dir");
    fs::create_dir_all(case_dir.join("bad/src")).expect("create bad dir");
    fs::write(
        case_dir.join("case.json"),
        r#"{
  "schema_version": 1,
  "id": "idiom-001-as-assertion",
  "title": "Type assertion on an unknown value",
  "category": "idiom",
  "language": "typescript",
  "source": {
    "repository": "test",
    "reference": "test",
    "path": "src/main.ts",
    "relationship": "test"
  },
  "good": { "rationale": "narrowing without an assertion" },
  "bad": { "rationale": "unknown value asserted to string" }
}
"#,
    )
    .expect("write case metadata");
    fs::write(
        case_dir.join("good/src/main.ts"),
        "// NOTE: corpus begin good pattern=as expect=clean\nexport function label(value: number): string {\n  return `${value}`;\n}\n// NOTE: corpus end good\n",
    )
    .expect("write good file");
    fs::write(
        case_dir.join("bad/src/main.ts"),
        "// NOTE: corpus begin bad pattern=as expect=finding\nexport function label(value: unknown): string {\n  return `${value as string}`;\n}\n// NOTE: corpus end bad\n",
    )
    .expect("write bad file");

    let output = run_calibrate(&temp, &[]);
    assert!(
        output.status.success(),
        "TypeScript calibration failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value =
        serde_json::from_slice(&output.stdout).expect("parse TypeScript calibration report");
    let rule = report["rules"]
        .as_array()
        .expect("rules array")
        .iter()
        .find(|rule| rule["rule_id"] == "typescript.as")
        .expect("missing calibration entry for `typescript.as`");
    assert_eq!(rule["true_positives"].as_u64(), Some(1));
    assert_eq!(rule["false_positives"].as_u64(), Some(0));
    assert_eq!(rule["false_negatives"].as_u64(), Some(0));
    assert_eq!(rule["test_policy"], "all_code");
    assert_eq!(rule["severity"], "error");
    let _ = fs::remove_dir_all(&temp);
}
