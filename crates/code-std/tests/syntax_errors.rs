use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn write_case(name: &str, file_name: &str, source: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-tmp");
    let directory = root.join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).expect("create syntax error case directory");
    let path = directory.join(file_name);
    fs::write(&path, source).expect("write syntax error source");
    path
}

fn assert_parse_failure(path: &Path, label: &str) {
    let output = Command::new(env!("CARGO_BIN_EXE_code-std"))
        .args(["check"])
        .arg(path)
        .args(["--format", "json"])
        .output()
        .expect("run code-std on malformed file");
    assert!(
        !output.status.success(),
        "malformed {label} file was accepted"
    );
    assert!(
        output.stdout.is_empty(),
        "malformed {label} file produced a report"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot parse") && stderr.contains("syntax errors"),
        "unexpected error for malformed {label} file: {stderr}"
    );
}

#[test]
fn syntax_errors_fail_without_reporting_findings() {
    let rust_path = write_case(
        "syntax-errors-rust",
        "main.rs",
        "fn main() {\n    let value = unwrap().unwrap();\n    let broken = ;\n}\n",
    );
    assert_parse_failure(&rust_path, "Rust");

    let ts_path = write_case(
        "syntax-errors-typescript",
        "main.ts",
        "const value: unknown = 1 as number;\nconst broken = ;\n",
    );
    assert_parse_failure(&ts_path, "TypeScript");

    let _ = fs::remove_dir_all(rust_path.parent().expect("rust case directory"));
    let _ = fs::remove_dir_all(ts_path.parent().expect("typescript case directory"));
}
