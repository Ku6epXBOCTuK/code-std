use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde::Deserialize;

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/golden")
}

#[derive(Deserialize)]
struct Manifest {
    cases: Vec<ManifestCase>,
}

#[derive(Deserialize)]
struct ManifestCase {
    args: Vec<String>,
    expected: String,
    #[serde(default)]
    exit_code: u8,
}

fn run_check(case: &Path, args: &[String]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_code-std"))
        .args(args)
        .current_dir(case)
        .output()
        .expect("run code-std")
}

fn cases(case: &Path) -> Vec<ManifestCase> {
    let manifest = case.join("cases.json");
    if manifest.is_file() {
        let text = fs::read_to_string(&manifest).expect("read golden manifest");
        let manifest: Manifest = serde_json::from_str(&text).expect("parse golden manifest");
        return manifest.cases;
    }
    let mut cases = vec![ManifestCase {
        args: vec![
            "check".to_owned(),
            ".".to_owned(),
            "--format".to_owned(),
            "json".to_owned(),
        ],
        expected: "expected.json".to_owned(),
        exit_code: 0,
    }];
    if case.join("expected.sarif").is_file() {
        cases.push(ManifestCase {
            args: vec![
                "check".to_owned(),
                ".".to_owned(),
                "--format".to_owned(),
                "sarif".to_owned(),
            ],
            expected: "expected.sarif".to_owned(),
            exit_code: 0,
        });
    }
    if case.join("expected.txt").is_file() {
        cases.push(ManifestCase {
            args: vec![
                "check".to_owned(),
                ".".to_owned(),
                "--format".to_owned(),
                "text".to_owned(),
            ],
            expected: "expected.txt".to_owned(),
            exit_code: 0,
        });
    }
    cases
}

#[test]
fn golden_reports_match_expected_bytes() {
    let root = fixture_root();
    let mut directories: Vec<PathBuf> = fs::read_dir(&root)
        .expect("read golden fixture root")
        .map(|entry| entry.expect("read golden fixture entry").path())
        .filter(|path| path.is_dir())
        .collect();
    directories.sort();
    assert!(
        !directories.is_empty(),
        "no golden fixtures in {}",
        root.display()
    );

    for case in directories {
        for golden in cases(&case) {
            let first = run_check(&case, &golden.args);
            let second = run_check(&case, &golden.args);
            assert_eq!(
                first.status.code(),
                Some(i32::from(golden.exit_code)),
                "exit code mismatch for {} ({:?}): {}",
                case.display(),
                golden.args,
                String::from_utf8_lossy(&first.stderr)
            );
            assert_eq!(
                first.stdout,
                second.stdout,
                "output is unstable for {} ({:?})",
                case.display(),
                golden.args
            );

            let expected = fs::read(case.join(&golden.expected))
                .unwrap_or_else(|_| panic!("read {}", case.join(&golden.expected).display()));
            assert_eq!(
                String::from_utf8_lossy(&first.stdout),
                String::from_utf8_lossy(&expected),
                "output mismatch for {} ({:?})",
                case.display(),
                golden.args
            );
        }
    }
}
