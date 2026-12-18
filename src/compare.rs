//! v0.5 access-lab report format. The policy engine and forwarding graph are
//! shared with `impact`. Only the lab boundary uses unqualified host names.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, ensure};
use serde_json::{Value, json};

use crate::{
    compile::compile,
    forwarding::{Evidence, Reachability, StaticL2},
    impact::{self, Candidate, Direction, Evaluation, Flow, Rule},
    ir::{Decision, NodeId},
    lab::AccessLab,
    replay,
    source::Document,
};

impl AccessLab {
    fn write_diff(&self, after: &Self, result: &mut Value) {
        // Both profiles have already validated the fixed port and link sets.
        result["accessPortChanges"] = self.access_vids.iter()
            .filter(|(port, vid)| after.access_vids.get(*port) != Some(vid))
            .map(|(port, vid)| {
                json!({"port": format!("leaf.{port}"), "before": vid, "after": after.access_vids[port]})
            })
            .collect();
        result["linkChanges"] = self
            .links
            .iter()
            .filter(|(link, ends)| after.links.get(*link) != Some(ends))
            .map(|(link, cable)| json!({
                "link": link, "before": cable.endpoints(), "after": after.links[link].endpoints()
            }))
            .collect();
    }
}

fn short(node: &NodeId) -> &str {
    node.0.strip_prefix("/:lan:").unwrap_or(&node.0)
}

/// Keep the validated probe detail for the report, including counters and
/// reasons for inconclusive observations. Only delivery feeds policy scoring.
struct Measured<'a> {
    hosts: &'a BTreeSet<NodeId>,
    probes: BTreeMap<Flow, Value>,
}

impl<'a> Measured<'a> {
    fn new(hosts: &'a BTreeSet<NodeId>, rows: BTreeMap<(String, String), Value>) -> Result<Self> {
        let mut probes = BTreeMap::new();
        for ((from, to), row) in rows {
            let from = NodeId(format!("/:lan:{from}"));
            let to = NodeId(format!("/:lan:{to}"));
            ensure!(
                from != to && hosts.contains(&from) && hosts.contains(&to),
                "invalid measurement direction"
            );
            ensure!(
                matches!(row.get("delivered"), Some(Value::Bool(_) | Value::Null)),
                "invalid delivery evidence"
            );
            probes.insert(Flow { from, to }, row);
        }
        ensure!(
            hosts.len() == 3 && probes.len() == 6,
            "incomplete measurement"
        );
        Ok(Self { hosts, probes })
    }
}

impl Reachability for Measured<'_> {
    fn hosts(&self) -> &BTreeSet<NodeId> {
        self.hosts
    }

    fn probe_from(&self, src: &NodeId) -> BTreeMap<NodeId, Evidence> {
        self.probes
            .iter()
            .filter(|(flow, _)| &flow.from == src)
            .map(|(flow, row)| {
                let delivery = row["delivered"]
                    .as_bool()
                    .map_or(Evidence::MissingEvidence, Evidence::Observed);
                (flow.to.clone(), delivery)
            })
            .collect()
    }
}

fn write_evaluation(result: &mut Value, evaluation: &Evaluation, decision: Decision) {
    result["requirements"] = evaluation.requirements.iter().map(|row| json!({
        "id": row.rule.id, "from": short(&row.flow.from), "to": short(&row.flow.to),
        "expect": row.rule.expect, "before": row.before, "after": row.after, "change": row.change
    })).collect();
    result["newViolations"] = json!(evaluation.new_violations);
    result["beforeStatus"] = json!(evaluation.before_status);
    result["afterStatus"] = json!(evaluation.after_status);
    result["decision"] = json!(decision);
}

fn candidate_report(candidate: &Candidate, digest: Option<String>) -> Value {
    match candidate {
        Candidate::Invalid { decision, error } => json!({"decision": decision, "error": error}),
        Candidate::Valid {
            evaluation,
            changes,
            ..
        } => {
            // The legacy candidate gate only covers the proposed rules. The
            // top-level gate still accounts for unknown directions globally.
            let incomplete = evaluation
                .requirements
                .iter()
                .any(|r| r.before == Decision::Unknown);
            let decision = if incomplete {
                evaluation.after_status.combine(Decision::Unknown)
            } else {
                evaluation.after_status
            };
            let mut result = json!({"checksSha256": digest});
            write_evaluation(&mut result, evaluation, decision);
            let tuple = |rule: &Rule| json!([rule.id, rule.expect]);
            result["changes"] = changes
                .iter()
                .map(|change| {
                    json!({
                        "from": short(&change.flow.from), "to": short(&change.flow.to),
                        "before": change.before.as_ref().map(tuple),
                        "after": change.after.as_ref().map(tuple)
                    })
                })
                .collect();
            result
        }
    }
}

fn direction_report(row: &Direction, measured: Option<&[Measured<'_>; 2]>) -> Value {
    let prediction = |evidence: &Evidence| json!({"delivered": evidence.delivered(), "basis": "access-membership"});
    let (before, after) = match measured {
        Some([first, second]) => (
            first.probes[&row.flow].clone(),
            second.probes[&row.flow].clone(),
        ),
        None => (prediction(&row.before), prediction(&row.after)),
    };
    json!({
        "from": short(&row.flow.from), "to": short(&row.flow.to), "requirement": row.requirement,
        "change": row.change, "before": before, "after": after
    })
}

/// Compile both validated CUE inputs once. Each IR is shared by the forwarding
/// graph and the lab profile that ties the measurement to that exact design.
pub fn compare(
    before: &Value,
    after: &Value,
    checks: &Document,
    pin: &str,
    candidate: Option<Result<Document>>,
    reports: Option<[Value; 2]>,
) -> Result<(Value, Decision)> {
    let baseline = checks.approved(pin)?;
    let digest = candidate
        .as_ref()
        .and_then(|doc| doc.as_ref().ok())
        .map(Document::sha256);
    let candidate = candidate.map(|doc| doc?.json());

    let a = compile(before.clone())?;
    let b = compile(after.clone())?;
    let old = AccessLab::from_design(before, &a)?;
    let new = AccessLab::from_design(after, &b)?;
    let mut result = json!({
        "version": "0.5", "checksSha256": pin, "revisions": [old.model_sha256, new.model_sha256],
        "scope": {
            "instance": "/", "network": "lan", "scenario": "steady",
            "protocol": "icmp4", "condition": "echo-request"
        }
    });

    let (before, after) = (StaticL2::new(&a), StaticL2::new(&b));
    let measured = if let Some([first, second]) = reports {
        let x = replay::replay("before", &first, &old, pin)?;
        let y = replay::replay("after", &second, &new, pin)?;
        result["basis"] = json!("directional-echo");
        result["experiment"] = replay::experiment(&first, &second)?;
        result["observedAt"] = json!([first["observedAt"], second["observedAt"]]);
        Some([
            Measured::new(before.hosts(), x)?,
            Measured::new(after.hosts(), y)?,
        ])
    } else {
        result["basis"] = json!("static-access-membership");
        None
    };
    let impact = match &measured {
        Some([x, y]) => impact::compare(x, y, baseline, candidate)?,
        None => impact::compare(&before, &after, baseline, candidate)?,
    };
    write_evaluation(&mut result, &impact.baseline, impact.decision);
    result["directions"] = impact
        .directions
        .iter()
        .map(|row| direction_report(row, measured.as_ref()))
        .collect();
    result["added"] = json!(impact.added);
    result["removed"] = json!(impact.removed);
    result["uncoveredChanges"] = impact
        .uncovered_changes
        .iter()
        .map(|(from, to)| json!([short(from), short(to)]))
        .collect();
    result["unknownDirections"] = json!(impact.unknown_directions);
    old.write_diff(&new, &mut result);
    if let Some(candidate) = &impact.candidate {
        result["candidate"] = candidate_report(candidate, digest);
    }
    Ok((result, impact.decision))
}

#[cfg(test)]
mod tests;
