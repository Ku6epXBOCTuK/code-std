# code-std

Deterministic code analyzer for Rust and TypeScript. The design is in
[deterministic-code-analysis.md](deterministic-code-analysis.md).

## Current slice

- `code-std check <path>... [--format json]` walks the paths in sorted order and
  writes one JSON report.
- `code-std calibrate <corpus> [--format json] [--gate]` validates the labeled
  corpus in `corpus/` and writes per-rule precision and recall metrics. The
  format and label rules are in [corpus/README.md](corpus/README.md).
- The Rust syntax frontend uses tree-sitter.
- Rules `rust.unwrap` and `rust.expect` report `unwrap()` and `expect()` calls
  outside test items. Both rules are advisory and declare no blocking gate. Each
  rule declares its calibration pattern next to its id and severity.
- The rule matches method names, not types. A method named `unwrap` on a custom
  type is reported. Type-aware matching is a Layer 2 item.
- Files with other extensions are ignored.

## Report format

The report has a `version` field and a sorted `diagnostics` array. Diagnostics
sort by `file`, `start_byte`, `end_byte`, `rule_id` and `message`. The optional
`fix` field is omitted when a rule has no fix.

`file` uses `/` separators and drops a leading `./`. Byte offsets are zero-based
and half-open. Lines are one-based. Columns are one-based counts of Unicode
scalar values from the line start.

## Checks

`just check` runs `cargo fmt --all`, Clippy with `-D warnings` and `cargo test`.
The test suite runs these checks:

- Golden fixtures in `fixtures/golden` compare full stdout bytes with
  `expected.json`.
- Each golden case runs twice and must produce the same bytes.
- Corpus tests validate `corpus/`, run calibration twice and require the same
  bytes, and require the declared blocking gates to pass.
- One test runs Clippy on `crates/code-std/tests/oracle-clippy` and compares its
  ranges for `clippy::unwrap_used` and `clippy::expect_used` with the
  `rust.unwrap` and `rust.expect` ranges.
