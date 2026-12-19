use std::collections::BTreeMap;

use serde::Serialize;

use crate::lang::RuleEntry;
use crate::rule::{CalibrationGate, Severity, TestPolicy};

use super::{Expectation, LoadedCase};

const REPORT_VERSION: u32 = 5;

#[derive(Debug, Serialize)]
pub(crate) struct CalibrationReport {
    version: u32,
    cases: usize,
    categories: BTreeMap<String, usize>,
    rules: Vec<RuleReport>,
}

#[derive(Debug, Serialize)]
struct RuleReport {
    rule_id: String,
    pattern: String,
    severity: Severity,
    labels: usize,
    clean_labels: usize,
    true_positives: usize,
    false_positives: usize,
    false_negatives: usize,
    precision: Option<f64>,
    recall: Option<f64>,
    test_policy: TestPolicy,
    #[serde(skip_serializing_if = "Option::is_none")]
    gate: Option<CalibrationGate>,
}

impl CalibrationReport {
    pub(crate) fn gate_failure(&self) -> Option<String> {
        for rule in &self.rules {
            let Some(gate) = rule.gate else {
                if rule.labels > 0
                    && rule.clean_labels > 0
                    && rule.true_positives > 0
                    && rule.false_negatives == 0
                    && CalibrationGate::ZERO.allows(rule.false_positives)
                {
                    return Some(format!(
                        "rule `{}` passes calibration but is not blocking",
                        rule.rule_id
                    ));
                }
                continue;
            };
            if rule.labels == 0 {
                return Some(format!(
                    "rule `{}` declares blocking gate without calibration labels",
                    rule.rule_id
                ));
            }
            if rule.clean_labels == 0 {
                return Some(format!(
                    "rule `{}` declares blocking gate without clean calibration labels",
                    rule.rule_id
                ));
            }
            if rule.true_positives == 0 {
                return Some(format!(
                    "rule `{}` declares blocking gate without labeled findings",
                    rule.rule_id
                ));
            }
            if rule.false_negatives > 0 {
                return Some(format!(
                    "rule `{}` failed blocking gate: {} false negatives",
                    rule.rule_id, rule.false_negatives
                ));
            }
            if !gate.allows(rule.false_positives) {
                return Some(format!(
                    "rule `{}` failed blocking gate: {} false positives, limit {}",
                    rule.rule_id, rule.false_positives, gate.max_false_positives
                ));
            }
        }
        None
    }
}

pub(super) fn build_report(cases: &[LoadedCase], catalog: &[RuleEntry]) -> CalibrationReport {
    let mut categories = BTreeMap::new();
    for case in cases {
        *categories
            .entry(case.category.as_str().to_owned())
            .or_insert(0) += 1;
    }
    let rules: Vec<RuleReport> = catalog
        .iter()
        .copied()
        .map(|entry| evaluate_rule(entry, cases))
        .collect();
    CalibrationReport {
        version: REPORT_VERSION,
        cases: cases.len(),
        categories,
        rules,
    }
}

fn evaluate_rule(entry: RuleEntry, cases: &[LoadedCase]) -> RuleReport {
    let mut labels = 0usize;
    let mut clean_labels = 0usize;
    let mut true_positives = 0usize;
    let mut false_positives = 0usize;
    let mut false_negatives = 0usize;

    for case in cases {
        if !entry.scope.applies_to(case.language) {
            continue;
        }
        for side in [&case.good, &case.bad] {
            for label in side.labels.iter().filter(|label| {
                label.pattern() == entry.rule.pattern() && label.shape() == entry.shape
            }) {
                labels += 1;
                let matched = side
                    .findings
                    .iter()
                    .filter(|finding| {
                        finding.rule.id() == entry.rule.id() && label.matches(finding)
                    })
                    .count();
                match label.expectation() {
                    Expectation::Clean => {
                        clean_labels += 1;
                        false_positives += matched;
                    }
                    Expectation::Finding => {
                        if matched == 0 {
                            false_negatives += 1;
                        } else {
                            true_positives += 1;
                            false_positives += matched - 1;
                        }
                    }
                }
            }
        }
    }

    RuleReport {
        rule_id: entry.rule.id().to_owned(),
        pattern: entry.rule.pattern().to_owned(),
        severity: entry.rule.policy().severity(),
        labels,
        clean_labels,
        true_positives,
        false_positives,
        false_negatives,
        precision: ratio(true_positives, true_positives + false_positives),
        recall: ratio(true_positives, true_positives + false_negatives),
        test_policy: entry.rule.test_policy(),
        gate: entry.rule.policy().calibration_gate(),
    }
}

fn ratio(hits: usize, total: usize) -> Option<f64> {
    if total == 0 {
        None
    } else {
        Some(hits as f64 / total as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calibration_report(rule_id: &str, gate: Option<CalibrationGate>) -> CalibrationReport {
        CalibrationReport {
            version: REPORT_VERSION,
            cases: 1,
            categories: BTreeMap::new(),
            rules: vec![RuleReport {
                rule_id: rule_id.to_owned(),
                pattern: "unwrap".to_owned(),
                severity: Severity::Advisory,
                labels: 2,
                clean_labels: 1,
                true_positives: 1,
                false_positives: 0,
                false_negatives: 0,
                precision: Some(1.0),
                recall: Some(1.0),
                test_policy: TestPolicy::SkipTests,
                gate,
            }],
        }
    }

    #[test]
    fn calibration_gate_rejects_false_positives_above_limit() {
        let gate = CalibrationGate {
            max_false_positives: 1,
        };
        assert!(gate.allows(0));
        assert!(gate.allows(1));
        assert!(!gate.allows(2));
    }

    #[test]
    fn advisory_rule_that_passes_calibration_fails_gate() {
        let report = calibration_report("rust.unwrap", None);
        assert_eq!(
            report.gate_failure().as_deref(),
            Some("rule `rust.unwrap` passes calibration but is not blocking")
        );
    }

    #[test]
    fn advisory_rule_with_false_positives_does_not_fail_gate() {
        let mut report = calibration_report("rust.unwrap", None);
        report.rules[0].false_positives = 1;
        assert_eq!(report.gate_failure(), None);
    }
}
