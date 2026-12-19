# Calibration corpus

This directory holds labeled good/bad Rust and TypeScript pairs for rule calibration.
`fixtures/golden` stays the byte-for-byte output regression set. This corpus is
the ground truth for precision and recall.

## Layout

Each immediate subdirectory is one case. A case has `case.json`, a `good/`
tree and a `bad/` tree. Case ids must match directory names. A tree can hold one
file or several files, so a case covers module layout and duplication as well.

`case.json` fields:

- `schema_version`: must be `1`.
- `id`: lowercase tag with `-` or `_`, equal to the directory name.
- `title`: one line that names the pattern.
- `category`: `idiom`, `duplication`, `module_structure` or `local_slop`.
- `language`: `rust` or `typescript`.
- `source`: `repository`, `reference`, `path`, `relationship`. The pair is
  reduced from real code in an own repository at the given reference.
- `good.rationale` and `bad.rationale`: why the side is good or bad.

Unknown fields fail validation. Every source file must have an extension for
the declared language: `.rs` for `rust`, `.ts`, `.svelte.ts` or `.svelte.js`
for `typescript`. Every
source file must parse without syntax errors for that language. JSON files are
not source files: a side may hold `code-std.json` at its root for entries and
area rules, and `tsconfig.json` for TypeScript path aliases. Invalid project or
TypeScript config rejects the case.

## Labels

Labels live next to the code, so line moves do not break them. A single-location
label starts after a begin marker line and ends before an end marker line:

```rust
// NOTE: corpus begin <label-id> pattern=<tag> expect=<finding|clean>
...
// NOTE: corpus end <label-id>
```

A pair label marks two spans for a finding that relates locations, such as a
clone class. The left block declares the pattern and expectation; the right
block carries only the label id and side. Both blocks may be in one file or in
different files:

```rust
// NOTE: corpus begin <label-id> side=left pattern=<tag> expect=<finding|clean>
...
// NOTE: corpus end <label-id>
// NOTE: corpus begin <label-id> side=right
...
// NOTE: corpus end <label-id>
```

Label ids are unique in a case. Labels do not nest. A side can use the same id
at most once per side of a pair, and a pair label must have both sides. A `good`
tree has only `clean` labels. A `bad` tree has at least one `finding` label.
`pattern` names the concept under test, not a rule id. For example `unwrap`,
`let-else`, `token-clone` or `module-cycle`. Rules declare which pattern they
calibrate, and each rule applies only to cases of its language or to every
language for the dependency graph rules. A label whose pattern matches a known
rule for the case language must have the same location count as that rule.

## Calibration semantics

`cstd calibrate corpus` validates every case and prints a deterministic
JSON report with `version` `5`. Each rule entry includes its `test_policy`. A
rule is evaluated only on labels that use its declared pattern, its location
shape and its language scope. A single-location finding matches a single label
when both ranges intersect in the same file. A multi-location finding matches a
pair label when any two distinct locations overlap the two label spans in either
order.

- On a `clean` label every matching finding is a false positive.
- On a `finding` label the first matching finding is a true positive and extra
  findings in that label are false positives. No matching finding is a false
  negative.
- Findings outside labels of the rule pattern do not count.

The report lists `labels`, `clean_labels`, `true_positives`, `false_positives`,
`false_negatives`, `precision` and `recall` per rule. A pair label counts as one
label and a clean label counts in `clean_labels`. `precision` or `recall` is
`null` when its denominator is zero.

## Blocking gate

The central rule catalog sets each rule policy: either advisory or blocking
with a calibration gate that sets `max_false_positives`. A blocking rule reports
severity `error` and fails
`cstd check` when one of its findings remains after diff and baseline
filtering. `cstd calibrate corpus --gate` still prints the report and exits
with failure when a declared gate rejects the false-positive count. A gate also
fails when its rule has no labels, no clean labels, no true positives or any
false negatives, so a blocking rule cannot pass without measured precision and
recall on both duplicate and non-duplicate examples. Every blocking rule uses
`max_false_positives: 0`. The gate also fails when an advisory rule has labels,
clean labels, true positives, no false negatives and no false positives: a rule
that passes the zero false-positive calibration bar must be blocking. Advisory
rules that lack labels or fail the bar never fail `check` or the calibration
gate.

## Adding a case

1. Pick one pattern and add a minimal pair reduced from real repository code.
2. Record the real repository, reference, path and relationship in `source`.
3. Add begin and end markers for the pattern on both sides. Use a pair label
   with `side=left` and `side=right` for findings that relate locations.
4. Explain the good and bad side in `case.json`.
5. Add side config files when the pattern needs roots, area rules or path
   aliases, and place markers in the files where the finding is expected.
6. Run `cstd calibrate corpus` and `cargo test`.
