# code-std

Deterministic code analyzer for Rust and TypeScript. The design is in
[deterministic-code-analysis.md](deterministic-code-analysis.md).

## Install

`just install` or:

```sh
cargo install --path crates/code-std --locked --force
```

builds the release binary and installs `cstd` into `$CARGO_HOME/bin`.
`publish = false` blocks crates.io publication only; path and git installs still
work.

## Current slice

- `cstd check <path>... [--format json|sarif|text] [--config <path>] [--baseline <path>] [--diff <path|->]`
  walks the paths in sorted order and writes one report. The default format is
  `text`; `json` is the machine report and `sarif` is SARIF 2.1.0. It reads
  `.rs` and `.ts` files, including Svelte rune modules `.svelte.ts` and
  `.svelte.js`. Declaration files `.d.ts`, `.d.mts` and `.d.cts`, plain `.js`,
  `.tsx` and `.svelte` files, and files with other extensions are ignored in
  directory walks and named paths, so they produce no findings, metrics or graph
  nodes. Without `--config`, `check` finds the nearest `code-std.json` upward
  from each input path, falls back to `code-std.json` in the current directory,
  and fails when inputs resolve to different configs. Directory walks skip
  `.git` and apply `.gitignore` files from the project root down, then the
  config `exclude` patterns. A file named on the command line bypasses ignore
  rules. The project root is the nearest ancestor with `.git`, then the config
  directory, then the input directory. Global git excludes and `.ignore` files
  are not read. `node_modules` and `target` are not built-in ignores: a project
  without `.gitignore` must list them in `exclude`. An invalid config, diff or
  baseline fails the run and writes no report. `check` writes the report and
  exits with failure when a blocking finding remains after the diff and baseline
  filters. Advisory findings do not fail the run.
- `cstd baseline <path>... --output <path> [--config <path>]` writes the current
  findings to a baseline file.
- `cstd calibrate <corpus> [--format json] [--gate]` validates the labeled
  corpus in `corpus/` and writes per-rule precision and recall metrics. With
  `--gate` it also rejects a declared gate that fails the corpus and an advisory
  rule that passes the zero false-positive calibration bar. The format and label
  rules are in [corpus/README.md](corpus/README.md).
- The Rust and TypeScript syntax frontends use tree-sitter. Svelte rune modules
  (`.svelte.ts` and `.svelte.js`) are analyzed by the TypeScript frontend;
  `.svelte` components and rune diagnostics are not analyzed.
- Rules `rust.unwrap` and `rust.expect` report `unwrap()` and `expect()` calls
  outside test code. Both rules are blocking with gate `max_false_positives: 0`
  and use test policy `skip_tests`. Rule `typescript.as` reports `as` assertions
  in all TypeScript code, including tests. It is blocking with the same gate and
  uses test policy `all_code`. A rule that passes calibration must be blocking;
  a single rule catalog declares each rule's calibration pattern, policy and
  test policy, and detectors and reports read the catalog instead of repeating
  those fields.
- Rules `rust.lint-without-reason` and `typescript.suppression-without-reason`
  report lint suppressions without a reason. They are advisory and use test
  policy `all_code`.
- Syntax metrics are reported per function and per file. Metric rules
  `rust.cognitive-complexity` and `typescript.cognitive-complexity` report
  cognitive complexity above the published SonarSource limit 15. Other metric
  rules have no threshold in this slice: `*.nesting-depth`, `*.function-length`,
  `*.parameter-count` and `*.branch-count`. All metric rules are advisory and
  use test policy `all_code`.
- The clone detector runs after per-file checks over all files of one language.
  It compares complete clone units only: Rust `function_item`, `impl_item` and
  `block` nodes excluding a function's direct body; TypeScript function nodes
  and `statement_block` excluding a function's direct body. A unit must reach a
  minimum meaningful named node count and token count. Struct, enum, interface
  and type declarations are not units. The typed descriptors share the
  per-language rule inventory: `rust.token-clone` uses at least 80 tokens, 20
  named nodes and 85 percent similarity; `typescript.token-clone` uses at least
  64 tokens, 16 named nodes and 85 percent similarity. Both are blocking in the
  catalog with calibration gate `max_false_positives: 0`; calibration uses pair
  labels checked against any two locations of a clone class.
- Tokens drop comments and whitespace. Identifier names are matched under one
  bijection over the complete unit and literals compare by kind tag. A clone
  class has at least two sorted distinct locations. Type-1 classes contain only
  raw-equal units, Type-2 classes contain normalized-equal units, and Type-3
  classes are anchored to a deterministic representative: each member is
  verified against that representative with bounded gaps of at most 8 unmatched
  tokens and integer similarity, so the approximate relation does not chain
  transitively. Exact-equal units do not enter Type-3 classes. Classes sort by
  total token count descending, and a class is suppressed when every location is
  contained in a location of an accepted class.
- The clone rules use test policy `skip_tests`. Rust skips test-only target
  files and syntax-level test contexts (`#[test]`, `*::test`, test-only `cfg`,
  and test-only modules). TypeScript has no project test classification yet, so
  duplicate test functions are not filtered in TypeScript.
- The direct dependency graph adds rules `graph.cycle`, `graph.area-boundary`
  and `graph.orphan`. All three are blocking with gate `max_false_positives: 0`
  and use test policy `all_code`. `graph.cycle` applies to the TypeScript import
  graph: a cycle reports one diagnostic for each file in a strongly connected
  component, anchored at its first internal edge. Rust `mod`, `include!` and
  `use` edges are module structure and name resolution inside one compilation
  unit, not import-order dependencies, so they feed only area and orphan checks.
  An area finding is reported on the edge that leaves an area for a forbidden
  prefix. An orphan finding covers the whole file. The graph is approximate and
  stays internal.
- Rust edges come from `mod` and `include!` targets, `use` declarations and
  `crate`, `self` and `super` paths resolved through the same module tree as
  test classification. TypeScript edges come from imports, re-exports,
  `require`, `import()` and `import = require`, resolving relative specifiers
  and `tsconfig` `baseUrl` and `paths` aliases. `tsconfig` JSONC and `extends`
  are supported. Benefits of this approximation: aliases and re-exports
  contribute direct file edges. Limits: no symbol propagation, macro expansion,
  generated modules, package `exports`, conditional compilation or type-only
  distinction. Rust module cycles need the resolved symbol graph and are not
  reported at this layer.

## Project config

`code-std.json` has this shape:

```json
{
	"version": 1,
	"entries": ["src/main.ts"],
	"exclude": ["dist", "**/*.generated.ts"],
	"areas": [
		{
			"name": "ui",
			"from": "src/ui",
			"forbid": ["src/data"]
		}
	]
}
```

`entries` is optional and lists reachable root files. `exclude` is optional and
lists gitignore-style patterns relative to the config directory. Excludes apply
after `.gitignore` rules, and `!` negation re-includes a path. Paths in
`entries` are relative to the config directory; prefixes in `areas` match path
components relative to the config directory. Unknown fields, wrong versions,
missing entry files, empty entries, empty `exclude` lists, invalid patterns,
duplicate area names, empty `forbid` lists and invalid prefixes fail `check`. An
entry that points to an ignored file, including a declaration file, contributes
no graph root. Excluded files are not read by Rust module classification or
dependency resolution.

Orphan reachability starts from Cargo targets for Rust files inside Cargo
package directories and from configured `entries`. TypeScript orphan checking
starts from `entries`. Files outside those roots are not reported as orphans.

- The Rust rules match method names, not types. A method named `unwrap` on a
  custom type is reported. Type-aware matching is a Layer 2 item.
- A file with syntax errors fails `check` with an error that names the path, and
  the run writes no report. A token node that a frontend cannot classify fails
  the same way with the node kind and byte offset. `calibrate` rejects corpus
  files with syntax errors.
- TypeScript files have no project test classification yet.

## Syntax metrics and escape hatches

A function is a Rust `function_item` or `closure_expression`, or a TypeScript
`function_declaration`, `function_expression`, `generator_function_declaration`,
`generator_function`, `arrow_function` or `method_definition`. Its name is the
AST name; anonymous functions use `<closure@line:column>` or
`<arrow@line:column>`. Function `length_lines` counts source lines from the
function start through the function end. `parameter_count` excludes Rust
receivers and TypeScript `this`, counts Rust variadic parameters and TypeScript
rest and destructured parameters as one each.

`branch_count` adds one for `if`, `else if`, `else`, each loop, `catch` and
ternary expression, and adds the number of arms for `match` and `switch` (at
least one). Logical operators and recursion do not add to `branch_count`.
`nesting_depth` is the maximum number of enclosing control structures
(`if`/`else if`, loops, `match`/`switch`, `catch`, ternary) inside a function.

`cognitive_complexity` follows the published SonarSource increments: `if`,
loops, `match`/`switch`, `catch` and ternary add one plus the current nesting
depth; `else if` and `else` add one without a nesting penalty; the first
sequence of a logical operator adds one and each change of operator in the same
flat logical expression adds one; a direct syntactic recursive call by the
function name adds one. A parenthesized logical expression starts a new
sequence. Nested functions own their metrics; the outer function excludes their
bodies from complexity, branches, nesting and escape counts.

Escape hatch kinds are `unwrap`, `expect`, `panic`, `unsafe`, `allow` and
`lint_expect` in Rust, and `any`, `as`, `non_null`, `ts_ignore` and
`ts_expect_error` in TypeScript. Rust `#[allow]` and `#[expect]` count as
`allow` and `lint_expect`; reason syntax is a non-empty `reason = "..."` in the
attribute arguments. TypeScript `@ts-ignore` and `@ts-expect-error` require
non-empty text after the directive on the same comment line. A missing reason
emits the suppression rule finding and does not change the escape count.
`escape_hatch_density` is `escape_count * 100 / length_lines`, truncated to an
integer, and is zero for an empty file. Function rows own escapes inside the
function range; the file row aggregates every escape in the file, including
top-level attributes, comments and expressions outside functions.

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
inside Cargo package directories that no Cargo target reaches are reported as
`graph.orphan`. `cstd` calls
`cargo metadata --no-deps --format-version 1 --offline` for Cargo packages under
the checked paths and fails if that call fails; `cargo` must be available in
`PATH`. Macro-generated modules are not resolved and stay outside the Layer 1
file graph.

## Report format

The JSON report has `version` `7`, a sorted `findings` array and a sorted
`metrics` array. Findings have common fields `rule_id`, `severity`,
`fingerprint`, `kind` and `message`. `severity` is `advisory` for advisory rules
and `error` for blocking rules. `kind` is `diagnostic` or `clone`. A diagnostic
has `location` and an optional `fix` with `range` and `replacement`. A clone has
a `locations` array with at least two sorted locations and the clone fields
`clone_type` with `tokens`, `matched_tokens`, `left_tokens` or `right_tokens`.
Findings sort by all locations in order, `rule_id`, `message` and `fingerprint`.

`fingerprint` is a SHA-256 hex digest. A span finding hashes the rule id, file
and tokens of the finding range; a file-level finding hashes the rule id and
file; a clone class hashes the rule id and every sorted location with its
tokens, so the fingerprint changes when class membership changes. Comments and
whitespace do not change a fingerprint, and a line shift does not change it.
Findings with the same fingerprint are matched to a baseline by the nearest
stored line.

Each `metrics` entry is tagged by `scope`: `function` or `file`. A file row is
sorted before function rows of the same file; function rows sort by `file`,
`start_byte`, `end_byte` and `name`. A function row has `file`, `name`, `kind`,
`range`, `length_lines`, `parameter_count`, `branch_count`,
`cognitive_complexity`, `nesting_depth`, `escape_hatches` and
`escape_hatch_density`. A file row has `file`, `length_lines`, `escape_hatches`
and `escape_hatch_density`. `escape_hatches` is a list of `kind` and `count`
pairs in kind order, omitting zero counts.

`file` uses `/` separators and drops a leading `./`. Byte offsets are zero-based
and half-open. Lines are one-based. Columns are one-based counts of Unicode
scalar values from the line start.

The SARIF report has version `2.1.0`, one run with tool `code-std`, rules sorted
by id including token clone rules, and one result per finding. Result level is
`error` for blocking rules and `note` for advisory rules. A clone puts its first
location in `locations` and every other location in `relatedLocations`, fixes
use `artifactChanges`, and every result has the fingerprint under `fingerprints`
key `code-std/v1`.

The text report writes one line per finding:
`file:line:column: rule_id [severity] message`. A clone appends
` (related: file:line:column, ...)`. Ordering is the finding order. `severity`
is `advisory` or `error`.

## Diff mode and baseline

`--diff <path>` reads a unified diff from a file; `--diff -` reads standard
input. Only added lines on the new side are collected. A finding survives when
its primary location or a clone related location intersects an added line.
Analysis still runs over every input file so clones and graph findings keep
their context. Metrics are measurements and are not filtered. Binary diffs,
rename or copy diffs and quoted paths fail with an error.

`--baseline <path>` suppresses findings whose fingerprint is in the baseline
file. When a fingerprint occurs several times, each baseline entry suppresses
the current occurrence on the nearest line. A missing baseline or an unknown
baseline version fails the run. The baseline file has `version` `2` and sorted
`findings` entries with `fingerprint`, `rule_id`, `file` and `line`; version `1`
files are rejected as unsupported.

The blocking gate runs after diff and baseline filtering. A blocking finding
suppressed by either filter does not fail `check`; an advisory finding never
fails `check`.

## Checks

`just check` runs `cargo fmt --all`, Clippy with `-D warnings` and `cargo test`.
The test suite runs these checks:

- Golden fixtures in `fixtures/golden` compare full stdout bytes with expected
  files. Each fixture has a `cases.json` manifest or the default JSON case;
  optional `expected.sarif` and `expected.txt` files add SARIF and text cases.
  Clone cases cover Type-1, Type-2 and Type-3 complete units for Rust and
  TypeScript, per-language thresholds and non-clone examples below the unit
  boundary. Syntax metric cases cover per-function and per-file metrics, escape
  hatch kinds, nested functions, reasonless suppressions and the cognitive
  complexity limit for both languages. Graph cases cover TypeScript cycles and
  `tsconfig` alias cycles, a Rust mutual-reference layout with no cycle
  findings, area boundaries and orphan files. Format fixtures cover SARIF and
  text for diagnostics and clones. Diff and baseline fixtures cover added lines,
  old findings and duplicate fingerprints. Invalid project configs and invalid
  `tsconfig` files fail without a report.
- Each golden case runs twice and must produce the same bytes.
- Corpus tests validate `corpus/`, run calibration twice and require the same
  bytes, require the declared blocking gates to pass, and require every rule
  that passes the zero false-positive bar to be blocking.
- One test runs Clippy on `crates/code-std/tests/oracle-clippy` and compares its
  ranges for `clippy::unwrap_used` and `clippy::expect_used` with the
  `rust.unwrap` and `rust.expect` ranges.
- One test compiles `crates/code-std/tests/oracle-eslint` with `tsc --noEmit`
  and runs ESLint `@typescript-eslint/consistent-type-assertions` with
  `assertionStyle: "never"`. It compares the ESLint `as` ranges with the
  `typescript.as` ranges. ESLint also reports angle-bracket assertions; they are
  outside the rule scope and absent from the fixture. The test uses `node` with
  `typescript` and `eslint` from the pnpm dependencies.
