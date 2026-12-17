# code-std

Deterministic code analyzer for Rust and TypeScript. The design is in
[deterministic-code-analysis.md](deterministic-code-analysis.md).

## Current slice

- `code-std check <path>... [--format json]` walks the paths in sorted order and
  writes one JSON report. It reads `.rs`, `.ts` and `.tsx` files; files with
  other extensions are ignored.
- `code-std calibrate <corpus> [--format json] [--gate]` validates the labeled
  corpus in `corpus/` and writes per-rule precision and recall metrics. The
  format and label rules are in [corpus/README.md](corpus/README.md).
- The Rust and TypeScript syntax frontends use tree-sitter.
- Rules `rust.unwrap` and `rust.expect` report `unwrap()` and `expect()` calls
  outside test code. Both rules are advisory, declare no blocking gate and use
  test policy `skip_tests`. Rule `typescript.as` reports `as` assertions in all
  TypeScript code, including tests. It is advisory, declares no blocking gate
  and uses test policy `all_code`. Each rule declares its calibration pattern,
  severity and test policy next to its id.
- The Rust rules match method names, not types. A method named `unwrap` on a
  custom type is reported. Type-aware matching is a Layer 2 item.
- A file with syntax errors fails `check` with an error that names the path, and
  the run writes no report. `calibrate` rejects corpus files with syntax errors.
- TypeScript files have no project test classification yet.

## Test code policy

Panic rules use test policy `skip_tests` and do not report code in test
contexts:

- files and module trees of Cargo targets with kind `test`;
- code under `#[test]` or `*::test` attributes;
- code under test-only `cfg` predicates, such as `cfg(test)` or
  `cfg(all(test, unix))`;
- module files reached only through `#[cfg(test)] mod` declarations, `#[path]`
  attributes, `include!` invocations or files with `#![cfg(test)]`.

Targets of other kinds, including `lib`, `bin`, `example` and `bench`, are not
test code. Files outside Cargo targets get only syntax-level test context. Files
that no Cargo target reaches are reported. `code-std` calls
`cargo metadata --no-deps --format-version 1 --offline` for Cargo packages under
the checked paths and fails if that call fails; `cargo` must be available in
`PATH`. Macro-generated modules are not resolved and stay outside the Layer 1
file graph.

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
- One test compiles `crates/code-std/tests/oracle-eslint` with `tsc --noEmit`
  and runs ESLint `@typescript-eslint/consistent-type-assertions` with
  `assertionStyle: "never"`. It compares the ESLint `as` ranges with the
  `typescript.as` ranges. ESLint also reports angle-bracket assertions; they are
  outside the rule scope and absent from the fixture. The test uses `node` with
  `typescript` and `eslint` from the pnpm dependencies.
