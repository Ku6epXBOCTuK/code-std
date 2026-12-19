use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Severity {
    Advisory,
    Error,
}

impl Severity {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Advisory => "advisory",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct CalibrationGate {
    pub(crate) max_false_positives: usize,
}

impl CalibrationGate {
    const fn new(max_false_positives: usize) -> Self {
        Self {
            max_false_positives,
        }
    }

    pub(crate) fn allows(&self, false_positives: usize) -> bool {
        false_positives <= self.max_false_positives
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RulePolicy {
    Advisory,
    Blocking(CalibrationGate),
}

impl RulePolicy {
    pub(crate) const fn severity(self) -> Severity {
        match self {
            Self::Advisory => Severity::Advisory,
            Self::Blocking(_) => Severity::Error,
        }
    }

    pub(crate) const fn blocks_check(self) -> bool {
        matches!(self, Self::Blocking(_))
    }

    pub(crate) const fn calibration_gate(self) -> Option<CalibrationGate> {
        match self {
            Self::Advisory => None,
            Self::Blocking(gate) => Some(gate),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TestPolicy {
    SkipTests,
    AllCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuleShape {
    Single,
    Pair,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RuleDefinition {
    id: &'static str,
    pattern: &'static str,
    test_policy: TestPolicy,
    policy: RulePolicy,
}

impl RuleDefinition {
    const fn advisory(id: &'static str, pattern: &'static str, test_policy: TestPolicy) -> Self {
        Self {
            id,
            pattern,
            test_policy,
            policy: RulePolicy::Advisory,
        }
    }

    const fn blocking(
        id: &'static str,
        pattern: &'static str,
        test_policy: TestPolicy,
        max_false_positives: usize,
    ) -> Self {
        Self {
            id,
            pattern,
            test_policy,
            policy: RulePolicy::Blocking(CalibrationGate::new(max_false_positives)),
        }
    }

    pub(crate) const fn id(&self) -> &'static str {
        self.id
    }

    pub(crate) const fn pattern(&self) -> &'static str {
        self.pattern
    }

    pub(crate) const fn test_policy(&self) -> TestPolicy {
        self.test_policy
    }

    pub(crate) const fn policy(&self) -> RulePolicy {
        self.policy
    }
}

macro_rules! rule_catalog {
    ($($name:ident: $definition:expr,)*) => {
        $(
            pub(crate) static $name: RuleDefinition = $definition;
        )*
        #[cfg(test)]
        pub(crate) static ALL_RULES: &[&RuleDefinition] = &[$( &$name ),*];
    };
}

rule_catalog! {
    RUST_UNWRAP: RuleDefinition::advisory("rust.unwrap", "unwrap", TestPolicy::SkipTests),
    RUST_EXPECT: RuleDefinition::advisory("rust.expect", "expect", TestPolicy::SkipTests),
    RUST_LINT_WITHOUT_REASON: RuleDefinition::advisory(
        "rust.lint-without-reason",
        "lint-without-reason",
        TestPolicy::AllCode,
    ),
    RUST_COGNITIVE_COMPLEXITY: RuleDefinition::advisory(
        "rust.cognitive-complexity",
        "cognitive-complexity",
        TestPolicy::AllCode,
    ),
    RUST_NESTING_DEPTH: RuleDefinition::advisory(
        "rust.nesting-depth",
        "nesting-depth",
        TestPolicy::AllCode,
    ),
    RUST_FUNCTION_LENGTH: RuleDefinition::advisory(
        "rust.function-length",
        "function-length",
        TestPolicy::AllCode,
    ),
    RUST_PARAMETER_COUNT: RuleDefinition::advisory(
        "rust.parameter-count",
        "parameter-count",
        TestPolicy::AllCode,
    ),
    RUST_BRANCH_COUNT: RuleDefinition::advisory(
        "rust.branch-count",
        "branch-count",
        TestPolicy::AllCode,
    ),
    RUST_TOKEN_CLONE: RuleDefinition::blocking(
        "rust.token-clone",
        "token-clone",
        TestPolicy::AllCode,
        0,
    ),
    RUST_AST_CLONE: RuleDefinition::blocking(
        "rust.ast-clone",
        "ast-clone",
        TestPolicy::AllCode,
        0,
    ),
    TYPESCRIPT_AS: RuleDefinition::advisory("typescript.as", "as", TestPolicy::AllCode),
    TYPESCRIPT_SUPPRESSION_WITHOUT_REASON: RuleDefinition::advisory(
        "typescript.suppression-without-reason",
        "suppression-without-reason",
        TestPolicy::AllCode,
    ),
    TYPESCRIPT_COGNITIVE_COMPLEXITY: RuleDefinition::advisory(
        "typescript.cognitive-complexity",
        "cognitive-complexity",
        TestPolicy::AllCode,
    ),
    TYPESCRIPT_NESTING_DEPTH: RuleDefinition::advisory(
        "typescript.nesting-depth",
        "nesting-depth",
        TestPolicy::AllCode,
    ),
    TYPESCRIPT_FUNCTION_LENGTH: RuleDefinition::advisory(
        "typescript.function-length",
        "function-length",
        TestPolicy::AllCode,
    ),
    TYPESCRIPT_PARAMETER_COUNT: RuleDefinition::advisory(
        "typescript.parameter-count",
        "parameter-count",
        TestPolicy::AllCode,
    ),
    TYPESCRIPT_BRANCH_COUNT: RuleDefinition::advisory(
        "typescript.branch-count",
        "branch-count",
        TestPolicy::AllCode,
    ),
    TYPESCRIPT_TOKEN_CLONE: RuleDefinition::blocking(
        "typescript.token-clone",
        "token-clone",
        TestPolicy::AllCode,
        0,
    ),
    TYPESCRIPT_AST_CLONE: RuleDefinition::blocking(
        "typescript.ast-clone",
        "ast-clone",
        TestPolicy::AllCode,
        0,
    ),
    GRAPH_CYCLE: RuleDefinition::advisory("graph.cycle", "module-cycle", TestPolicy::AllCode),
    GRAPH_AREA_BOUNDARY: RuleDefinition::advisory(
        "graph.area-boundary",
        "area-boundary",
        TestPolicy::AllCode,
    ),
    GRAPH_ORPHAN: RuleDefinition::advisory("graph.orphan", "orphan-file", TestPolicy::AllCode),
}
