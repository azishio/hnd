//! Compare every ordered pair, then score independent policies on the same evidence.
mod policy;

use crate::forwarding::{Evidence, Reachability};
use crate::ir::{Decision, NodeId};
use anyhow::{Context, Result, ensure};
use policy::Policy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Flow {
    pub from: NodeId,
    pub to: NodeId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Expectation {
    Allow,
    Deny,
}

impl Expectation {
    fn evaluate(self, evidence: &Evidence) -> Decision {
        match evidence.delivered() {
            None => Decision::Unknown,
            Some(actual) if actual == (self == Self::Allow) => Decision::Pass,
            Some(_) => Decision::Fail,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Rule {
    pub id: String,
    pub expect: Expectation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DeliveryChange {
    Added,
    Removed,
    Unchanged,
    Unknown,
}

impl DeliveryChange {
    fn between(before: &Evidence, after: &Evidence) -> Self {
        match (before.delivered(), after.delivered()) {
            (None, _) | (_, None) => Self::Unknown,
            (Some(false), Some(true)) => Self::Added,
            (Some(true), Some(false)) => Self::Removed,
            _ => Self::Unchanged,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ComplianceChange {
    Maintained,
    Regression,
    Resolved,
    Existing,
    BaselineUnknown,
    NewlyConfirmedFailure,
    Indeterminate,
}

impl ComplianceChange {
    fn between(before: Decision, after: Decision) -> Self {
        use Decision::{Fail, Pass, Unknown};
        match (before, after) {
            (_, Unknown) => Self::Indeterminate,
            (Unknown, Fail) => Self::NewlyConfirmedFailure,
            (Unknown, Pass) => Self::BaselineUnknown,
            (Pass, Pass) => Self::Maintained,
            (Pass, Fail) => Self::Regression,
            (Fail, Pass) => Self::Resolved,
            (Fail, Fail) => Self::Existing,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Direction {
    #[serde(flatten)]
    pub flow: Flow,
    pub requirement: Option<String>,
    pub before: Evidence,
    pub after: Evidence,
    pub change: DeliveryChange,
}

#[derive(Debug, Serialize)]
pub struct Requirement {
    #[serde(flatten)]
    pub flow: Flow,
    #[serde(flatten)]
    pub rule: Rule,
    pub before: Decision,
    pub after: Decision,
    pub change: ComplianceChange,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Evaluation {
    pub requirements: Vec<Requirement>,
    pub before_status: Decision,
    pub after_status: Decision,
    pub new_violations: usize,
}

#[derive(Debug, Serialize)]
pub struct PolicyChange {
    #[serde(flatten)]
    pub flow: Flow,
    pub before: Option<Rule>,
    pub after: Option<Rule>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Candidate {
    Valid {
        decision: Decision,
        #[serde(flatten)]
        evaluation: Evaluation,
        changes: Vec<PolicyChange>,
    },
    Invalid {
        decision: Decision,
        error: String,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Impact {
    pub decision: Decision,
    #[serde(flatten)]
    pub baseline: Evaluation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidate: Option<Candidate>,
    pub directions: Vec<Direction>,
    pub added: usize,
    pub removed: usize,
    pub unknown_directions: usize,
    pub uncovered_changes: Vec<(NodeId, NodeId)>,
}

fn status(values: impl Iterator<Item = Decision>) -> Decision {
    values.fold(Decision::Pass, Decision::combine)
}

impl Evaluation {
    fn score(plan: &Policy, directions: &[Direction]) -> Self {
        let requirements: Vec<_> = directions
            .iter()
            .filter_map(|row| {
                let rule = plan.get(&row.flow)?;
                let before = rule.expect.evaluate(&row.before);
                let after = rule.expect.evaluate(&row.after);
                Some(Requirement {
                    flow: row.flow.clone(),
                    rule: rule.clone(),
                    before,
                    after,
                    change: ComplianceChange::between(before, after),
                })
            })
            .collect();
        Self {
            before_status: status(requirements.iter().map(|r| r.before)),
            after_status: status(requirements.iter().map(|r| r.after)),
            new_violations: requirements
                .iter()
                .filter(|r| r.change == ComplianceChange::Regression)
                .count(),
            requirements,
        }
    }

    // A confirmed current failure takes precedence. A resolved failure may pass,
    // but an incomplete comparison cannot certify the absence of regressions.
    fn decision(&self, incomplete: bool) -> Decision {
        if self.after_status == Decision::Fail {
            Decision::Fail
        } else if incomplete {
            Decision::Unknown
        } else {
            self.after_status
        }
    }
}

fn policy_changes(baseline: &Policy, candidate: &Policy) -> Vec<PolicyChange> {
    let flows: BTreeSet<_> = baseline.keys().chain(candidate.keys()).collect();
    flows
        .into_iter()
        .filter_map(|flow| {
            let before = baseline.get(flow);
            let after = candidate.get(flow);
            (before != after).then(|| PolicyChange {
                flow: flow.clone(),
                before: before.cloned(),
                after: after.cloned(),
            })
        })
        .collect()
}

fn observe(
    provider: &impl Reachability,
    from: &NodeId,
    to: &NodeId,
    row: &mut BTreeMap<NodeId, Evidence>,
) -> Evidence {
    if !provider.hosts().contains(from) || !provider.hosts().contains(to) {
        return Evidence::MissingHost;
    }
    row.remove(to).unwrap_or(Evidence::MissingEvidence)
}

/// Preserve all directions including unrequested changes. A candidate's errors
/// are reported separately and must never obscure a baseline violation.
pub fn compare(
    before: &impl Reachability,
    after: &impl Reachability,
    baseline: Value,
    candidate: Option<Result<Value>>,
) -> Result<Impact> {
    let hosts: BTreeSet<_> = before.hosts().union(after.hosts()).cloned().collect();
    ensure!(
        (2..=256).contains(&hosts.len()),
        "expected 2..=256 distinct hosts across revisions"
    );
    let policy = policy::parse(baseline, &hosts).context("invalid baseline")?;
    let mut directions = Vec::with_capacity(hosts.len() * (hosts.len() - 1));
    let mut uncovered_changes = Vec::new();
    let (mut added, mut removed, mut unknown_directions) = (0, 0, 0);

    for from in &hosts {
        let mut old = before.probe_from(from);
        let mut new = after.probe_from(from);
        for to in hosts.iter().filter(|to| *to != from) {
            let flow = Flow {
                from: from.clone(),
                to: to.clone(),
            };
            let a = observe(before, from, to, &mut old);
            let b = observe(after, from, to, &mut new);
            let change = DeliveryChange::between(&a, &b);
            let requirement = policy.get(&flow).map(|rule| rule.id.clone());
            match change {
                DeliveryChange::Added => added += 1,
                DeliveryChange::Removed => removed += 1,
                DeliveryChange::Unknown => unknown_directions += 1,
                DeliveryChange::Unchanged => {}
            }
            if requirement.is_none()
                && matches!(change, DeliveryChange::Added | DeliveryChange::Removed)
            {
                uncovered_changes.push((from.clone(), to.clone()));
            }
            directions.push(Direction {
                flow,
                change,
                requirement,
                before: a,
                after: b,
            });
        }
    }

    let incomplete = unknown_directions != 0;
    let baseline = Evaluation::score(&policy, &directions);
    let mut decision = baseline.decision(incomplete);
    let candidate = candidate.map(|doc| match doc.and_then(|v| policy::parse(v, &hosts)) {
        Ok(plan) => {
            let evaluation = Evaluation::score(&plan, &directions);
            Candidate::Valid {
                decision: evaluation.decision(incomplete),
                evaluation,
                changes: policy_changes(&policy, &plan),
            }
        }
        Err(error) => {
            decision = decision.combine(Decision::Unknown);
            Candidate::Invalid {
                decision: Decision::Unknown,
                error: format!("{error:#}"),
            }
        }
    });
    Ok(Impact {
        decision,
        baseline,
        candidate,
        directions,
        added,
        removed,
        unknown_directions,
        uncovered_changes,
    })
}

#[cfg(test)]
mod tests;
