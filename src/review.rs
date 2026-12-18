//! End-to-end review. Topology differences and directional predictions are
//! independent: a service can disappear while its VLAN still traverses a link.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use serde::Serialize;

use crate::{
    compile::compile,
    forwarding::StaticL2,
    impact::{self, Impact},
    ir::{Binding, Decision, Finding, Level, Link, Port, PortId, Topology},
    source::Document,
};

const IR_VERSION: &str = "hnd.l2/v1";

/// The same compiled snapshot drives JSON inspection, the structural diff
/// and the forwarding graph. It is never re-read from an untrusted report.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    ir_version: &'static str,
    source_sha256: String,
    decision: Decision,
    topology: Topology,
}

impl Snapshot {
    pub fn compile(document: &Document) -> Result<Self> {
        let topology = compile(document.topology()?)?;
        Ok(Self {
            ir_version: IR_VERSION,
            source_sha256: document.sha256(),
            decision: topology.decision(),
            topology,
        })
    }

    pub fn topology(&self) -> &Topology {
        &self.topology
    }
    pub fn decision(&self) -> Decision {
        self.decision
    }

    fn summary(&self) -> Summary<'_> {
        Summary {
            source_sha256: &self.source_sha256,
            decision: self.decision,
            findings: &self.topology.findings,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary<'a> {
    pub source_sha256: &'a str,
    pub decision: Decision,
    pub findings: &'a [Finding],
}

/// null on one side of a change means absence, never an unresolved reference.
#[derive(Debug, Serialize)]
pub struct Change<'a, T> {
    pub before: Option<&'a T>,
    pub after: Option<&'a T>,
}

fn changes<'a, K: Ord, T: Eq>(
    before: &'a BTreeMap<K, T>,
    after: &'a BTreeMap<K, T>,
) -> BTreeMap<&'a K, Change<'a, T>> {
    let keys: BTreeSet<_> = before.keys().chain(after.keys()).collect();
    keys.into_iter()
        .filter_map(|id| {
            let (before, after) = (before.get(id), after.get(id));
            (before != after).then_some((id, Change { before, after }))
        })
        .collect()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review<'a> {
    pub ir_version: &'static str,
    pub basis: &'static str,
    pub checks_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidate_sha256: Option<String>,
    pub before: Summary<'a>,
    pub after: Summary<'a>,
    pub port_changes: BTreeMap<&'a PortId, Change<'a, Port>>,
    pub link_changes: BTreeMap<&'a String, Change<'a, Link>>,
    pub binding_changes: BTreeMap<&'a String, Change<'a, Binding>>,
    pub decision: Decision,
    pub communication: Impact,
}

/// Compile first, then compare complete snapshots. Source errors must never
/// turn into apparent removals, and candidate approval cannot erase a failure.
pub fn review<'a>(
    before: &'a Snapshot,
    after: &'a Snapshot,
    baseline: &Document,
    pin: &str,
    candidate: Option<Result<Document>>,
) -> Result<Review<'a>> {
    let policy = baseline.approved(pin)?;
    let candidate_sha256 = candidate
        .as_ref()
        .and_then(|doc| doc.as_ref().ok())
        .map(Document::sha256);
    let a = before.topology();
    let b = after.topology();
    let communication = impact::compare(
        &StaticL2::new(a),
        &StaticL2::new(b),
        policy,
        candidate.map(|doc| doc?.json()),
    )?;
    // A repaired contract need not block the proposed design. Missing evidence
    // in the old design, however, makes a clean comparison impossible.
    let mut decision = communication.decision.combine(after.decision());
    if a.findings.iter().any(|f| f.level == Level::Unknown) {
        decision = decision.combine(Decision::Unknown);
    }
    Ok(Review {
        ir_version: IR_VERSION,
        basis: "static-l2",
        checks_sha256: pin.to_owned(),
        candidate_sha256,
        before: before.summary(),
        after: after.summary(),
        port_changes: changes(&a.ports, &b.ports),
        link_changes: changes(&a.links, &b.links),
        binding_changes: changes(&a.bindings, &b.bindings),
        decision,
        communication,
    })
}
