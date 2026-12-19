# Deterministic code analysis: layered plan for Rust and TypeScript

## Goal and constraints

Goal: a deterministic analyzer for Rust and TypeScript that we build ourselves.
It checks idiomatic code, duplication, and structural entropy. It runs offline,
without LLM, and returns the same result for the same input. It is also a
dogfooding project: the tool checks its own code and the rule pack is its own
standard.

The standard is executable. Each rule has an id, a reason, a bad fixture, a good
fixture, and an autofix where it is safe. The written standard is generated from
the rule pack. This keeps the text and the check from drifting apart.

Constraints:

- Deterministic output: no network, no clock, no random order, no unpinned
  toolchain.
- Own engine and own rules. Parser grammars and compiler semantics APIs are
  allowed as inputs. Do not wrap an existing linter as the core.
- A rule whose corpus calibration passes the zero false-positive bar is
  blocking. A rule without labels or failing the bar is an advisory report.
- The first target is one vertical slice. Rust and TypeScript share the core,
  but each language has its own frontend.

## Layer model

The layers separate certainty of the method from the cost of proving it.

- Layer 1: the method is known, small, and works on syntax or direct file
  relations. It needs fixtures only.
- Layer 2: the method is known or ported from another language, but needs
  semantic frontends, a large corpus, and precision calibration. It takes long
  testing before trust.
- Layer 3: the value of the method is a hypothesis. It needs an experiment and a
  kill criterion before more work.

A Layer 3 item moves to Layer 2 only after the experiment passes. A failed
hypothesis is recorded with its result. It does not return as an assumption.

## Layer 1: Known and small

These checks need the parse tree, token stream, or direct file imports. They do
not need name or type resolution. They can ship before the semantic frontends
exist.

- **Syntax frontends.** Use tree-sitter grammars for Rust and TypeScript. Build
  a syntax tree with byte ranges, normalized tokens, and a cache keyed by file
  content hash. This is the base for all Layer 1 items.
- **Clone unit detector (Type-1, Type-2, Type-3).** Collect complete units only:
  Rust functions, impl items and blocks outside direct function bodies;
  TypeScript functions and blocks outside direct function bodies. Require a
  minimum meaningful named node count and token count per language; declaration
  skeletons are not units. Normalize tokens: match identifiers under one
  bijection over the whole unit, replace literal values with type tags, drop
  comments and whitespace. Index candidate k-grams with a fixed hash and verify
  complete units. Report one clone class per equivalence or anchored approximate
  group, with sorted distinct locations; Type-1 compares raw equal units, Type-2
  compares normalized equal units, and Type-3 anchors a representative and
  verifies each member with bounded gaps and integer similarity. Suppress
  contained classes. The idea is public and comes from jscpd and token-based
  clone research. Keep the threshold per language in a typed clone rule
  descriptor separate from per-file rules, and apply the test policy before
  comparing units.
- **Syntax idiom rules and safe rewrites.** Pick one canonical form per concept.
  Port rule ideas from Rust API guidelines, Clippy, eslint, and Biome, then
  write own patterns over the syntax tree. Examples for the first pack: ban
  `unwrap` and `expect` calls outside tests, ban `as` casts in TypeScript,
  require `let ... else` over nested `match`, require explicit error conversion.
  Only syntax-level forms belong here. Type-dependent forms go to Layer 2. Each
  rule has a bad fixture, a good fixture, and an idempotent autofix.
- **Syntax metrics.** Cognitive complexity by the published SonarSource
  specification, nesting depth, function length, parameter count, branch count,
  and escape-hatch density: `unwrap`, `expect`, `panic`, `unsafe`, `#[allow]` in
  Rust; `any`, `as`, non-null `!`, `@ts-ignore` in TypeScript. Count suppression
  attributes without a reason as a separate finding.
- **Direct dependency graph.** Build edges from file imports and paths. Find
  cycles in the TypeScript import graph with strongly connected components.
  Enforce path-prefix area rules and report orphan files. Rust follows `mod`,
  `include!`, `use` and `crate`/`self`/`super` paths without macro expansion for
  area and orphan checks; Rust module cycles are not reported at this layer
  because a crate is one compilation unit. TypeScript follows relative imports
  and `tsconfig` `baseUrl` and `paths` aliases through JSONC and `extends`, and
  treats re-exports as direct file edges. This view stays approximate: it does
  not propagate symbols, expand macros or generated modules, follow package
  exports, evaluate conditional compilation or distinguish type-only imports.
  The resolved graph is a Layer 2 item.
- **Determinism and report layer.** Stable diagnostic ids, sorted output, JSON
  and SARIF output, a diff mode that checks only added lines, and a baseline
  file for old findings. Golden tests compare the full output byte for byte.

Layer 1 acceptance: works on the tool repository itself, has fixtures for every
rule, gives the same output on two runs, and does not use file system order as
output order.

## Layer 2: Known but needs long calibration

These items have known algorithms or working examples in other ecosystems. The
risk is not the idea. The risk is precision, performance, and maintenance across
real repositories.

- **Semantic frontends and a shared IR.** For Rust, use the rust-analyzer crates
  (`ra_ap_*`) for names, types, and HIR. Pin the version: the API is not stable
  and compile cost is high. The `rustc` internal route needs nightly and has
  higher churn. For TypeScript, use the TypeScript compiler API (`Program` and
  `checker`) for symbols, types, and signatures. Run the TypeScript frontend as
  a separate process and pass the IR to the Rust core. Map both languages to
  three graphs: module graph, symbol graph, and per-function body with CFG and
  def-use edges. Test resolution on a corpus, pin versions, and fail loudly when
  a frontend does not match the expected IR version.
- **Resolved module and symbol graph.** Add symbol-level imports and exports,
  re-exports, package exports, macro-generated items, and type-only symbols. On
  this graph, compute unused exports, cross-module references, dependency
  cycles, and area boundaries without path heuristics. This needs calibration
  for Rust macros and TypeScript barrel files and dynamic imports.
- **Type-aware idiom rules.** Examples: needless clone of a `Copy` type,
  `collect` followed only by iteration, lossy `as` casts, non-exhaustive error
  handling, `unknown` boundaries without schema checks, floating promises. Each
  rule needs fixtures and a false-positive audit on real code before it blocks
  anything. Autofixes need a safe edit model: non-overlapping ranges, formatting
  after edit, and a check that the fix is idempotent.
- **Function-level program dependence graph.** Build CFG, def-use edges, and
  control dependence for each function with the known Ferrante-Ottenstein-Warren
  method. The hard part is language detail: `?`, early returns, loops, `match`,
  and async state machines in Rust; closures, exceptions, optional chaining,
  getters, and dynamic dispatch in TypeScript. Verify dependences against
  hand-written fixtures and measure time and memory on large repositories. The
  graph also serves dead-store and redundant-check rules and is the input for
  Layer 3 clone work.
- **Module cohesion and entropy report.** Compute cohesion from the resolved
  reference graph: internal against external edges, connected components of
  items, ratio of items used outside the module. Report distributions per
  module. The computation is a Layer 2 item. The claim that the number detects a
  bad module is a Layer 3 hypothesis.
- **Rule engine and edit infrastructure.** Start with rules as Rust functions
  over the IR. Add a declarative form only when several rules share the same
  shape. Add baseline ratchet on new code, suppression with a required reason,
  and parallel analysis with deterministic merge.
- **Performance and caching.** Cache syntax results and semantic results with
  the frontend version in the key. Set a time budget on a large repository. The
  tool must fail with a clear message when the cache is stale, not return a
  partial result silently.

Layer 2 acceptance: a labeled corpus of good and bad cases, a measured precision
and recall per rule, a runtime budget on a real repository, and a pinned
frontend version. Every rule that meets the zero false-positive bar on the
corpus enters the blocking gate.

## Layer 3: Hypotheses to test

Each item has a hypothesis, an experiment, and a kill criterion. Give each
experiment a time box. Record the result in the repository, including a failed
result.

- **H1. Function-local Type-4 clones are findable.** Hypothesis: after curated
  desugaring and alpha-renaming, function-level PDG isomorphism finds real
  duplicated logic that clone units miss, with useful precision. Experiment:
  normalize a small fixed set of semantics-preserving constructs, bucket
  candidates with Weisfeiler-Lehman hashes, verify with bounded exact
  isomorphism on graphs up to a few hundred nodes, and compare with a labeled
  set of known duplicate pairs. Kill criterion: most findings are style variants
  or the top findings do not survive manual review.
- **H2. Cross-form idiom equivalence can be normalized.** Hypothesis: forms such
  as `for` against iterator chains, `if let` against `match`, and early return
  against nested `if` can map to one semantic form without false matches.
  Experiment: define a small rewrite set, prove each rewrite preserves behavior,
  and test on pairs known to be equal and pairs that only look equal. Kill
  criterion: the rewrite set grows without bound or produces false equalities on
  the corpus.
- **H3. Cohesion and entropy metrics detect bad modules.** Hypothesis:
  reference-graph cohesion separates unhealthy modules from healthy ones better
  than file size and export count. Experiment: score modules in own
  repositories, compare with manual review, and test whether the metric adds
  information beyond the simple proxies. Kill criterion: it does not separate
  the groups better than the simple proxies.
- **H4. Local signatures of generated-code slop have a stable definition.**
  Hypothesis: patterns such as repeated validation of the same value, redundant
  wrappers, and dead helpers can be expressed as deterministic rules with
  acceptable false positives. Experiment: collect real diffs made by agents,
  label each hunk, write candidate rules, and measure. Kill criterion: false
  positives on human code are high, or the rule reduces to an existing Layer 1
  or Layer 2 check.
- **H5. A deterministic gate changes agent behavior.** Hypothesis: gates with
  autofix and a ban on reasonless suppression reduce duplication and idiom
  violations over several tasks instead of causing workarounds. Experiment: run
  real tasks with the gate and without it, then count violations in added code
  and count suppressions. Kill criterion: added-code violations stay flat, or
  agents add wrappers and suppressions without a real code improvement.

## Out of scope

- LLM review, network services, and remote analysis.
- A general query language for arbitrary whole-program contracts as a first
  milestone.
- Halstead volume and maintainability index as gates. They measure lexical size,
  not structure.
- LCOM as a class metric. Rust modules and functional TypeScript do not fit it.
- Interprocedural or whole-program semantic clone detection. Start with
  function-local graphs.
- Wrapping an existing analyzer and calling it an own solution.

## Suggested order

- M0: Build a corpus of 30 to 50 bad and good fixture pairs from real agent
  diffs in own repositories. Build the golden-output harness. This is a
  prerequisite for Layer 2 and Layer 3. The corpus lives in `corpus/` and is
  documented in `corpus/README.md`. A central rule catalog declares each rule's
  calibration pattern and policy: advisory, or blocking with the zero
  false-positive gate. `cstd calibrate --gate` validates the corpus, reports
  precision and recall per rule, and rejects a clean measured rule without a
  blocking gate. `cstd check` fails when a blocking finding remains after diff
  and baseline filtering.
- M1: Deliver the Layer 1 vertical slice for both languages: syntax frontends,
  token clones, syntax metrics, the first syntax idiom pack, JSON and SARIF
  output, and diff mode. Run it on its own repository.
- M2: Add the semantic frontend for one language first. Recommended Rust: the
  core is Rust, and `ra_ap_*` avoids a cross-process bridge. Then add the
  TypeScript frontend and the resolved graph.
- M3: Move Layer 2 rules into the blocking gate one at a time, by measured
  precision. Build function-level PDG before any clone experiment.
- M4: Run the Layer 3 experiments in the listed order. Start with H1 and H2.
  Stop an experiment at its kill criterion.
