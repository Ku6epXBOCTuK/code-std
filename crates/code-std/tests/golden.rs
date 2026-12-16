use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/golden")
}

fn run_check(case: &Path) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_code-std"))
        .args(["check", ".", "--format", "json"])
        .current_dir(case)
        .output()
        .expect("run code-std");
    assert!(
        output.status.success(),
        "code-std failed for {}: {}",
        case.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn golden_reports_match_expected_bytes() {
    let root = fixture_root();
    let mut cases: Vec<PathBuf> = fs::read_dir(&root)
        .expect("read golden fixture root")
        .map(|entry| entry.expect("read golden fixture entry").path())
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    assert!(
        !cases.is_empty(),
        "no golden fixtures in {}",
        root.display()
    );

    for case in cases {
        let first = run_check(&case);
        let second = run_check(&case);
        assert_eq!(
            first.stdout,
            second.stdout,
            "output is unstable for {}",
            case.display()
        );

        let expected = fs::read(case.join("expected.json")).expect("read expected golden report");
        assert_eq!(
            String::from_utf8_lossy(&first.stdout),
            String::from_utf8_lossy(&expected),
            "output mismatch for {}",
            case.display()
        );
    }
}
