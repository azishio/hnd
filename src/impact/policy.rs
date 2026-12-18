//! Resolve requests against the combined namespace before scoring either design.
use super::{Flow, NodeId, Rule};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Policy = BTreeMap<Flow, Rule>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: String,
    scenario: String,
    protocol: String,
    condition: String,
    requests: Vec<Request>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: String,
    from: String,
    to: String,
    direction: Direction,
    expect: super::Expectation,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Forward,
    Both,
}

// A short name must denote the *same* instance across both designs. In particular,
// moving a host to another site must not silently redirect an approved rule.
fn resolve(name: &str, hosts: &BTreeSet<NodeId>) -> Result<NodeId> {
    let mut matches = hosts
        .iter()
        .filter(|host| host.0 == name || host.0.rsplit(':').next() == Some(name));
    let Some(host) = matches.next() else {
        anyhow::bail!("unknown host {name:?}");
    };
    ensure!(
        matches.next().is_none(),
        "ambiguous host {name:?}, use a scoped node ID"
    );
    Ok(host.clone())
}

pub(super) fn parse(value: Value, hosts: &BTreeSet<NodeId>) -> Result<Policy> {
    // Serde can otherwise deserialize a struct from a positional array, or
    // a unit enum from a one-element map. Neither is part of the wire format.
    let requests = value
        .get("requests")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("expected policy object with requests array"))?;
    for (index, request) in requests.iter().enumerate() {
        ensure!(
            request.is_object()
                && request["direction"].is_string()
                && request["expect"].is_string(),
            "requests[{index}] must be an object with string direction and expect"
        );
    }
    let doc: Document = serde_json::from_value(value)?;
    ensure!(
        doc.version == "0.5"
            && doc.scenario == "steady"
            && doc.protocol == "icmp4"
            && doc.condition == "echo-request",
        "expected version 0.5, steady ICMPv4 echo-request"
    );
    ensure!(!doc.requests.is_empty(), "empty requirements");

    let mut ids = BTreeSet::new();
    let mut policy = Policy::new();
    for req in doc.requests {
        ensure!(
            !req.id.trim().is_empty() && ids.insert(req.id.clone()),
            "empty or duplicate requirement id {:?}",
            req.id
        );
        let from = resolve(&req.from, hosts)?;
        let to = resolve(&req.to, hosts)?;
        ensure!(from != to, "self-directed requirement {}", req.id);

        let mut insert = |from: &NodeId, to: &NodeId| -> Result<()> {
            let flow = Flow {
                from: from.clone(),
                to: to.clone(),
            };
            let rule = Rule {
                id: req.id.clone(),
                expect: req.expect,
            };
            ensure!(
                policy.insert(flow, rule).is_none(),
                "duplicate or conflicting requirement for {from} -> {to}"
            );
            Ok(())
        };
        insert(&from, &to)?;
        if matches!(req.direction, Direction::Both) {
            insert(&to, &from)?;
        }
    }
    Ok(policy)
}
