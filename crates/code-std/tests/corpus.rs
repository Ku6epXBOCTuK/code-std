use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn corpus_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("corpus")
}

fn run_calibrate(corpus: &Path, extra: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_code-std"));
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
    for rule_id in ["rust.expect", "rust.unwrap"] {
        let rule = rules
            .iter()
            .find(|rule| rule["rule_id"] == rule_id)
            .unwrap_or_else(|| panic!("missing calibration entry for `{rule_id}`"));
        assert!(
            rule["true_positives"]
                .as_u64()
                .is_some_and(|count| count > 0),
            "`{rule_id}` has no true positives in the corpus"
        );
        assert_eq!(rule["false_positives"].as_u64(), Some(0));
        assert_eq!(rule["false_negatives"].as_u64(), Some(0));
    }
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

    let output = run_calibrate(&temp, &["--gate"]);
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
    let _ = fs::remove_dir_all(&temp);
}
