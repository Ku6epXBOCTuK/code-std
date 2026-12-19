use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn temp_case(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-tmp")
        .join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(directory.join("src")).expect("create test directory");
    fs::write(
        directory.join("src/lib.rs"),
        "pub fn value(input: Option<u32>) -> u32 {\n    input.unwrap()\n}\n",
    )
    .expect("write test source");
    directory
}

fn run(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_code-std"))
        .args(args)
        .current_dir(directory)
        .output()
        .expect("run code-std")
}

fn report_finding_files(stdout: &[u8]) -> Vec<String> {
    let report: Value = serde_json::from_slice(stdout).expect("parse check report");
    report["findings"]
        .as_array()
        .expect("findings array")
        .iter()
        .filter_map(|finding| finding["location"]["file"].as_str().map(str::to_owned))
        .collect()
}

fn report_metric_files(stdout: &[u8]) -> Vec<String> {
    let report: Value = serde_json::from_slice(stdout).expect("parse check report");
    report["metrics"]
        .as_array()
        .expect("metrics array")
        .iter()
        .filter_map(|row| row["file"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn gitignore_excludes_generated_directories() {
    let directory = temp_case("scope-gitignore");
    fs::write(directory.join(".gitignore"), "dist/\n.generated/\n").expect("write root gitignore");
    fs::create_dir_all(directory.join("dist")).expect("create dist dir");
    fs::write(
        directory.join("dist/generated.rs"),
        "pub fn broken( { not valid rust",
    )
    .expect("write ignored dist source");
    fs::create_dir_all(directory.join(".generated")).expect("create generated dir");
    fs::write(
        directory.join(".generated/file.ts"),
        "export const value = (1 as any)!;\n",
    )
    .expect("write ignored generated source");
    fs::create_dir_all(directory.join("src/nested")).expect("create nested dir");
    fs::write(directory.join("src/.gitignore"), "nested/\n").expect("write nested gitignore");
    fs::write(
        directory.join("src/nested/hidden.rs"),
        "pub fn broken( { not valid rust",
    )
    .expect("write ignored nested source");

    let output = run(&directory, &["check", ".", "--format", "json"]);
    assert!(
        output.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let findings = report_finding_files(&output.stdout);
    assert_eq!(findings, vec!["src/lib.rs".to_owned()]);
    let metrics = report_metric_files(&output.stdout);
    assert!(
        metrics.iter().all(|file| !file.contains("dist")
            && !file.contains(".generated")
            && !file.contains("nested")),
        "ignored files appeared in metrics: {metrics:?}"
    );
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn config_exclude_filters_walk_and_supports_negation() {
    let directory = temp_case("scope-config-exclude");
    fs::write(
        directory.join("code-std.json"),
        "{\"version\":1,\"exclude\":[\"generated/*\",\"!generated/keep.rs\"]}\n",
    )
    .expect("write config");
    fs::create_dir_all(directory.join("generated")).expect("create generated dir");
    fs::write(
        directory.join("generated/bad.rs"),
        "pub fn broken( { not valid rust",
    )
    .expect("write excluded broken source");
    fs::write(
        directory.join("generated/keep.rs"),
        "pub fn kept(input: Option<u32>) -> u32 {\n    input.expect(\"value\")\n}\n",
    )
    .expect("write whitelisted source");

    let output = run(&directory, &["check", ".", "--format", "json"]);
    assert!(
        output.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let findings = report_finding_files(&output.stdout);
    assert!(
        findings.contains(&"src/lib.rs".to_owned()),
        "missing src finding: {findings:?}"
    );
    assert!(
        findings.contains(&"generated/keep.rs".to_owned()),
        "whitelisted file was skipped: {findings:?}"
    );
    assert!(
        findings
            .iter()
            .all(|file| file != "generated/bad.rs" && !file.contains("broken")),
        "excluded file entered the report: {findings:?}"
    );
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn invalid_exclude_pattern_fails_without_report() {
    let directory = temp_case("scope-invalid-exclude");
    fs::write(
        directory.join("code-std.json"),
        "{\"version\":1,\"exclude\":[\"[z-a]\"]}\n",
    )
    .expect("write invalid config");

    let output = run(&directory, &["check", ".", "--format", "json"]);
    assert!(!output.status.success(), "invalid pattern was accepted");
    assert!(
        output.stdout.is_empty(),
        "invalid pattern produced a report"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot load config") && stderr.contains("invalid exclude pattern"),
        "unexpected error for invalid pattern: {stderr}"
    );
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn config_is_discovered_from_input_path_not_current_directory() {
    let root = temp_case("scope-config-discovery");
    let project = root.join("project");
    let elsewhere = root.join("elsewhere");
    fs::create_dir_all(project.join("src")).expect("create project src");
    fs::create_dir_all(project.join("excluded")).expect("create excluded dir");
    fs::create_dir_all(&elsewhere).expect("create unrelated cwd");
    fs::write(
        project.join("code-std.json"),
        "{\"version\":1,\"exclude\":[\"excluded\"]}\n",
    )
    .expect("write project config");
    fs::write(
        project.join("src/lib.rs"),
        "pub fn value(input: Option<u32>) -> u32 {\n    input.unwrap()\n}\n",
    )
    .expect("write project source");
    fs::write(
        project.join("excluded/bad.rs"),
        "pub fn broken( { not valid rust",
    )
    .expect("write excluded source");

    let output = run(
        &elsewhere,
        &[
            "check",
            project.to_str().expect("utf8 path"),
            "--format",
            "json",
        ],
    );
    assert!(
        output.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let findings = report_finding_files(&output.stdout);
    assert_eq!(findings.len(), 1, "unexpected findings: {findings:?}");
    assert!(findings[0].ends_with("project/src/lib.rs"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn named_file_bypasses_gitignore_and_config_exclude() {
    let directory = temp_case("scope-named-file");
    fs::write(directory.join(".gitignore"), "generated/\n").expect("write gitignore");
    fs::write(
        directory.join("code-std.json"),
        "{\"version\":1,\"exclude\":[\"generated/\"]}\n",
    )
    .expect("write config");
    fs::create_dir_all(directory.join("generated")).expect("create generated dir");
    fs::write(
        directory.join("generated/named.rs"),
        "pub fn named(input: Option<u32>) -> u32 {\n    input.unwrap()\n}\n",
    )
    .expect("write named source");

    let walked = run(&directory, &["check", ".", "--format", "json"]);
    assert!(
        walked.status.success(),
        "walked check failed: {}",
        String::from_utf8_lossy(&walked.stderr)
    );
    let walked_findings = report_finding_files(&walked.stdout);
    assert!(
        walked_findings
            .iter()
            .all(|file| file != "generated/named.rs"),
        "ignored file appeared in walk: {walked_findings:?}"
    );

    let named = run(
        &directory,
        &["check", "generated/named.rs", "--format", "json"],
    );
    assert!(
        named.status.success(),
        "named check failed: {}",
        String::from_utf8_lossy(&named.stderr)
    );
    let named_findings = report_finding_files(&named.stdout);
    assert_eq!(named_findings, vec!["generated/named.rs".to_owned()]);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn excluded_rust_module_is_not_loaded_by_classification_or_graph() {
    let directory = temp_case("scope-excluded-module");
    fs::write(
        directory.join("Cargo.toml"),
        "[workspace]\n\n[package]\nname = \"scope-excluded-module\"\nversion = \"0.0.0\"\nedition = \"2021\"\n",
    )
    .expect("write manifest");
    fs::write(
        directory.join("code-std.json"),
        "{\"version\":1,\"exclude\":[\"src/generated.rs\"]}\n",
    )
    .expect("write config");
    fs::write(
        directory.join("src/lib.rs"),
        "mod generated;\n\npub fn value() -> u32 {\n    1\n}\n",
    )
    .expect("write lib source");
    fs::write(
        directory.join("src/generated.rs"),
        "pub fn broken( { not valid rust",
    )
    .expect("write excluded module");

    let output = run(&directory, &["check", ".", "--format", "json"]);
    assert!(
        output.status.success(),
        "excluded module was loaded: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("parse report");
    assert_eq!(report["findings"].as_array().map(Vec::len), Some(0));
    let metrics = report_metric_files(&output.stdout);
    assert!(
        metrics.iter().all(|file| file != "src/generated.rs"),
        "excluded module appeared in metrics: {metrics:?}"
    );
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn baseline_uses_the_same_scope() {
    let directory = temp_case("scope-baseline");
    fs::write(
        directory.join("code-std.json"),
        "{\"version\":1,\"exclude\":[\"excluded\"]}\n",
    )
    .expect("write config");
    fs::create_dir_all(directory.join("excluded")).expect("create excluded dir");
    fs::write(
        directory.join("excluded/bad.rs"),
        "pub fn broken( { not valid rust",
    )
    .expect("write excluded source");

    let output = run(&directory, &["baseline", ".", "--output", "baseline.json"]);
    assert!(
        output.status.success(),
        "baseline failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let baseline: Value = serde_json::from_str(
        &fs::read_to_string(directory.join("baseline.json")).expect("read baseline"),
    )
    .expect("parse baseline");
    let files: Vec<&str> = baseline["findings"]
        .as_array()
        .expect("baseline findings")
        .iter()
        .filter_map(|finding| finding["file"].as_str())
        .collect();
    assert_eq!(files, vec!["src/lib.rs"]);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn dependency_directories_follow_project_ignore_rules() {
    let directory = temp_case("scope-node-modules");
    fs::create_dir_all(directory.join(".git")).expect("create git marker");
    fs::create_dir_all(directory.join("node_modules/pkg")).expect("create node_modules dir");
    fs::write(
        directory.join("node_modules/pkg/index.ts"),
        "export const value = 1 as any;\n",
    )
    .expect("write dependency source");

    let output = run(&directory, &["check", ".", "--format", "json"]);
    assert!(
        output.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let findings = report_finding_files(&output.stdout);
    assert!(
        findings.contains(&"node_modules/pkg/index.ts".to_owned()),
        "node_modules is expected to follow project ignore rules: {findings:?}"
    );
    let _ = fs::remove_dir_all(&directory);
}
