use super::*;
use serde_json::json;

const A: &str = "/areaA/rack:lan:pc";
const B: &str = "/areaB/rack:lan:pc";
const C: &str = "/areaC:lan:db";

// Keep the policy tests independent of the physical forwarding model. In
// particular, evidence from two directions need not be symmetric or complete.
struct Snapshot {
    hosts: BTreeSet<NodeId>,
    delivery: Option<bool>,
}

impl Snapshot {
    fn new(hosts: &[&str], delivery: Option<bool>) -> Self {
        Self {
            hosts: hosts.iter().map(|id| NodeId((*id).into())).collect(),
            delivery,
        }
    }
}

impl Reachability for Snapshot {
    fn hosts(&self) -> &BTreeSet<NodeId> {
        &self.hosts
    }

    fn probe_from(&self, src: &NodeId) -> BTreeMap<NodeId, Evidence> {
        let Some(delivery) = self.delivery else {
            return BTreeMap::new();
        };
        self.hosts
            .iter()
            .filter(|id| *id != src)
            .map(|id| {
                (
                    id.clone(),
                    if delivery {
                        Evidence::Path(vec!["mock".into()])
                    } else {
                        Evidence::NoPath
                    },
                )
            })
            .collect()
    }
}

fn checks(from: &str, to: &str) -> Value {
    json!({
        "version":"0.5", "scenario":"steady", "protocol":"icmp4", "condition":"echo-request",
        "requests":[{"id":"guest", "from":from, "to":to, "direction":"both", "expect":"deny"}]
    })
}

#[test]
fn candidate_cannot_suppress_violations_or_cover_baseline_gaps() {
    let before = Snapshot::new(&[A, B, C], Some(false));
    let after = Snapshot::new(&[A, B, C], Some(true));
    let mut candidate = checks(A, B);
    candidate["requests"][0]["expect"] = json!("allow");
    candidate["requests"][0]["direction"] = json!("forward");
    let result = compare(&before, &after, checks(A, B), Some(Ok(candidate))).unwrap();
    assert_eq!(result.added, 6);
    assert_eq!(result.uncovered_changes.len(), 4);
    assert_eq!(result.baseline.new_violations, 2);
    assert_eq!(result.decision, Decision::Fail);
    let report = serde_json::to_value(&result).unwrap();
    assert_eq!(report["candidate"]["decision"], "pass");
    assert_eq!(report["candidate"]["changes"].as_array().unwrap().len(), 2);
    assert_eq!(report["directions"][0]["from"], A);
    assert_eq!(report["requirements"][0]["change"], "regression");
    assert_eq!(report["newViolations"], 2);
}

#[test]
fn bad_candidate_never_masks_failures_or_returns_success() {
    let a = Snapshot::new(&[A, B], Some(false));
    let b = Snapshot::new(&[A, B], Some(true));
    let result = compare(&a, &b, checks(A, B), Some(Ok(json!({})))).unwrap();
    assert_eq!(result.decision, Decision::Fail);
    assert!(matches!(result.candidate, Some(Candidate::Invalid { .. })));
    let result = compare(
        &b,
        &a,
        checks(A, B),
        Some(Err(anyhow::anyhow!("missing file"))),
    )
    .unwrap();
    assert_eq!(result.decision, Decision::Unknown);
    assert_eq!(result.removed, 2);
    assert_eq!(result.baseline.after_status, Decision::Pass);
}

#[test]
fn unknown_inputs_cannot_prove_isolation_or_regression() {
    let known = Snapshot::new(&[A, B], Some(true));
    let gap = Snapshot::new(&[A, B], None);
    let result = compare(&gap, &known, checks(A, B), None).unwrap();
    assert_eq!(result.decision, Decision::Fail);
    assert_eq!(result.baseline.new_violations, 0);
    assert_eq!(
        result.baseline.requirements[0].change,
        ComplianceChange::NewlyConfirmedFailure
    );
    assert_eq!(result.unknown_directions, 2);
    assert_eq!(result.added, 0);
    let reverse = compare(&known, &gap, checks(A, B), None).unwrap();
    assert_eq!(reverse.decision, Decision::Unknown);
    assert_eq!(reverse.removed, 0);
    assert_eq!(reverse.directions[0].after, Evidence::MissingEvidence);
}

#[test]
fn missing_hosts_remain_in_scope_even_outside_a_policy() {
    let before = Snapshot::new(&[A, B, C], Some(false));
    let after = Snapshot::new(&[A, C], Some(false));
    let result = compare(&before, &after, checks(A, "db"), None).unwrap();
    assert_eq!(result.baseline.after_status, Decision::Pass);
    assert_eq!(result.decision, Decision::Unknown);
    assert_eq!(result.unknown_directions, 4);
    assert_eq!(result.directions.len(), 6);
    assert_eq!(result.directions[0].after, Evidence::MissingHost);
    let required = compare(&before, &after, checks(A, B), None).unwrap();
    assert_eq!(required.baseline.after_status, Decision::Unknown);
}

#[test]
fn short_names_must_be_unambiguous_across_the_union() {
    let before = Snapshot::new(&[A, C], Some(true));
    let after = Snapshot::new(&[B, C], Some(true));
    let error = compare(&before, &after, checks("pc", "db"), None).unwrap_err();
    assert!(format!("{error:#}").contains("ambiguous host"));
}

#[test]
fn malformed_requests_are_rejected_before_comparison() {
    let snapshot = Snapshot::new(&[A, C], Some(false));
    for invalid in [checks(A, "pc"), checks(A, "unknown")] {
        assert!(compare(&snapshot, &snapshot, invalid, None).is_err());
    }
    let mut policy = checks("pc", "db");
    policy["requests"].as_array_mut().unwrap().push(json!({
        "id":"exception","from":C,"to":A,"direction":"forward","expect":"allow"
    }));
    assert!(compare(&snapshot, &snapshot, policy, None).is_err());
}

#[test]
fn forward_only_policy_leaves_return_direction_unchecked() {
    let before = Snapshot::new(&[A, C], Some(true));
    let after = Snapshot::new(&[A, C], Some(false));
    let mut policy = checks("pc", "db");
    policy["requests"][0]["direction"] = json!("forward");
    let result = compare(&before, &after, policy, None).unwrap();
    assert_eq!(result.removed, 2);
    assert_eq!(
        result.uncovered_changes,
        vec![(NodeId(C.into()), NodeId(A.into()))]
    );
    assert_eq!(result.decision, Decision::Pass);
    assert_eq!(
        result.baseline.requirements[0].change,
        ComplianceChange::Resolved
    );
}

#[test]
fn reject_positional_structs_and_object_enum_encodings() {
    let hosts = Snapshot::new(&[A, B], Some(false)).hosts;
    let mut policy = checks(A, B);
    let array = json!(["0.5", "steady", "icmp4", "echo-request", policy["requests"]]);
    assert!(policy::parse(array, &hosts).is_err());
    policy["requests"][0] = json!(["guest", A, B, "both", "deny"]);
    assert!(policy::parse(policy, &hosts).is_err());
    for (field, object) in [
        ("expect", json!({"deny": null})),
        ("direction", json!({"both": null})),
    ] {
        let mut invalid = checks(A, B);
        invalid["requests"][0][field] = object;
        assert!(policy::parse(invalid, &hosts).is_err());
    }
}

#[test]
fn bounds_apply_to_the_union_before_collecting_all_pairs() {
    let before = Snapshot::new(&[A], None);
    let mut after = Snapshot::new(&[B], None);
    assert!(compare(&before, &before, checks(A, B), None).is_err());
    after
        .hosts
        .extend((0..255).map(|n| NodeId(format!("/:lan:h{n}"))));
    let error = compare(&before, &after, checks(A, B), None).unwrap_err();
    assert!(error.to_string().contains("2..=256"));
}

#[test]
fn a_current_violation_takes_priority_over_missing_directions() {
    let before = Snapshot::new(&[A, B, C], Some(false));
    let after = Snapshot::new(&[A, C], Some(true));
    let mut policy = checks(A, B);
    policy["requests"].as_array_mut().unwrap().push(json!({
        "id":"protect-db","from":A,"to":C,"direction":"forward","expect":"deny"
    }));
    let result = compare(&before, &after, policy, None).unwrap();
    assert_eq!(result.decision, Decision::Fail);
    assert_eq!(result.baseline.new_violations, 1);
    assert_eq!(result.unknown_directions, 4);
    assert_eq!(result.added, 2);
}
