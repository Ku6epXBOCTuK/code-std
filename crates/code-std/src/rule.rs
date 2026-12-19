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
pub(crate) struct GatePolicy {
    pub(crate) max_false_positives: usize,
}

impl GatePolicy {
    pub(crate) fn allows(&self, false_positives: usize) -> bool {
        false_positives <= self.max_false_positives
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RulePolicy {
    Advisory,
    Blocking(GatePolicy),
}

impl RulePolicy {
    pub(crate) const fn severity(self) -> Severity {
        match self {
            Self::Advisory => Severity::Advisory,
            Self::Blocking(_) => Severity::Error,
        }
    }

    pub(crate) const fn gate(self) -> Option<GatePolicy> {
        match self {
            Self::Advisory => None,
            Self::Blocking(gate) => Some(gate),
        }
    }

    pub(crate) const fn blocks(self) -> bool {
        matches!(self, Self::Blocking(_))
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
pub(crate) struct RuleMeta {
    pub(crate) id: &'static str,
    pub(crate) pattern: &'static str,
    pub(crate) policy: RulePolicy,
    pub(crate) test_policy: TestPolicy,
}
