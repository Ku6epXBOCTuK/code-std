use serde::Serialize;

use crate::diagnostic::Severity;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct GatePolicy {
    pub(crate) max_false_positives: usize,
}

impl GatePolicy {
    pub(crate) fn allows(&self, false_positives: usize) -> bool {
        false_positives <= self.max_false_positives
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
    pub(crate) severity: Severity,
    pub(crate) gate: Option<GatePolicy>,
    pub(crate) test_policy: TestPolicy,
}
