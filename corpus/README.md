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
the declared language: `.rs` for `rust`, `.ts` or `.tsx` for `typescript`. Every
source file must parse without syntax errors for that language. JSON files are
not source files: a side may hold `code-std.json` at its root for entries and
area rules, and `tsconfig.json` for TypeScript path aliases. Invalid project or
TypeScript config rejects the case.

## Regions

Labels live next to the code, so line moves do not break them. Each region
starts after a begin marker line and ends before an end marker line:

```rust
// NOTE: corpus begin <region-id> pattern=<tag> expect=<finding|clean>
...
// NOTE: corpus end <region-id>
```

Region ids are unique in a case. Regions do not nest. A `good` tree has only
`clean` regions. A `bad` tree has at least one `finding` region. `pattern` names
the concept under test, not a rule id. For example `unwrap`, `let-else` or
`module-cycle`. Rules declare which pattern they calibrate.

## Calibration semantics

`code-std calibrate corpus` validates every case and prints a deterministic
JSON report with `version` `2`. Each rule entry includes its `test_policy`. A
rule is evaluated only on regions that use its declared pattern. A diagnostic
matches a region when both ranges intersect in the same file.

- On a `clean` region every matching diagnostic is a false positive.
- On a `finding` region the first matching diagnostic is a true positive and
  extra diagnostics in that region are false positives. No matching diagnostic
  is a false negative.
- Diagnostics outside regions of the rule pattern do not count.

The report lists `true_positives`, `false_positives`, `false_negatives`,
`precision` and `recall` per rule. `precision` or `recall` is `null` when its
denominator is zero.

## Blocking gate

A rule may declare `gate` with `max_false_positives` in the rule descriptor.
`code-std calibrate corpus --gate` still prints the report and exits with
failure when a declared gate rejects the false-positive count. A rule without
a declared gate is advisory and never fails the gate.

## Adding a case

1. Pick one pattern and add a minimal pair reduced from real repository code.
2. Record the real repository, reference, path and relationship in `source`.
3. Add begin and end markers for the pattern on both sides.
4. Explain the good and bad side in `case.json`.
5. Add side config files when the pattern needs roots, area rules or path
   aliases, and place markers in the files where the diagnostic is expected.
6. Run `code-std calibrate corpus` and `cargo test`.
