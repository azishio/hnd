use super::*;
use std::{fs, path::Path};

const PIN: &str = include_str!("../../lab/checks.sha256");

fn document(path: &str) -> Document {
    Document::read(Path::new(path)).unwrap()
}

fn designs() -> [Value; 2] {
    ["lab/before.cue", "lab/after.cue"].map(|p| document(p).topology().unwrap())
}

fn reports(mode: &str) -> [Value; 2] {
    ["before", "after"].map(|case| {
        document(&format!("measurement/{mode}/{case}.json"))
            .json()
            .unwrap()
    })
}

// A byte comparison protects field ordering, model hashes, and the legacy
// direction/requirement representation in addition to the decision itself.
fn assert_report(report: &(Value, Decision), path: &str) {
    assert_eq!(report.1, Decision::Fail);
    let serialized = serde_json::to_string_pretty(&report.0).unwrap() + "\n";
    assert_eq!(serialized, fs::read_to_string(path).unwrap());
}

#[test]
fn static_fixture_matches_the_published_result() {
    let [a, b] = designs();
    let result = compare(&a, &b, &document("lab/checks.json"), PIN.trim(), None, None).unwrap();
    assert_report(&result, "lab/expected-static.json");
}

#[test]
fn both_measurement_modes_match_their_published_results() {
    let [a, b] = designs();
    for mode in ["static", "dynamic"] {
        let result = compare(
            &a,
            &b,
            &document("lab/checks.json"),
            PIN.trim(),
            Some(Ok(document("lab/candidate.json"))),
            Some(reports(mode)),
        )
        .unwrap();
        assert_report(&result, &format!("results/{mode}.json"));
    }
}

#[test]
fn custom_vlan_and_cable_identity_are_independent() {
    let [before, after] = designs();
    let mut custom = before.clone();
    custom["networks"]["lan"]["vlans"]["guest"]["vid"] = json!(30);
    // Reassign two link IDs without changing switch-to-host adjacency.
    let links = &mut custom["networks"]["lan"]["links"];
    let first = links["l1"].take();
    links["l1"] = links["l2"].take();
    links["l2"] = first;
    let (result, decision) = compare(
        &after,
        &custom,
        &document("lab/checks.json"),
        PIN.trim(),
        None,
        None,
    )
    .unwrap();
    assert_eq!(decision, Decision::Pass);
    assert_eq!(result["removed"], 4);
    assert_eq!(
        result["accessPortChanges"],
        json!([{"port":"leaf.eth3","before":10,"after":30}])
    );
    assert_eq!(result["linkChanges"].as_array().unwrap().len(), 2);
    assert_eq!(
        result["linkChanges"][0],
        json!({
            "link":"l1", "before":["leaf:eth1","h1:eth1"],"after":["leaf:eth2","h2:eth1"]
        })
    );
}

#[test]
fn incompatible_reports_and_incorrect_baseline_are_input_errors() {
    let [a, b] = designs();
    let checks = document("lab/checks.json");
    assert!(compare(&a, &b, &checks, "wrong", None, None).is_err());
    assert!(compare(&a, &a, &checks, PIN.trim(), None, Some(reports("static"))).is_err());
    let [first, _] = reports("static");
    let [_, second] = reports("dynamic");
    assert!(compare(&a, &b, &checks, PIN.trim(), None, Some([first, second])).is_err());
}

#[test]
fn malformed_candidate_cannot_hide_a_baseline_failure() {
    let [a, b] = designs();
    let bad = Document::from(b"not JSON".to_vec());
    let (result, decision) = compare(
        &a,
        &b,
        &document("lab/checks.json"),
        PIN.trim(),
        Some(Ok(bad)),
        None,
    )
    .unwrap();
    assert_eq!(decision, Decision::Fail);
    assert_eq!(result["newViolations"], 2);
    assert_eq!(result["candidate"]["decision"], "unknown");
    assert!(result["candidate"]["error"].is_string());
}

#[test]
fn legacy_candidate_only_scores_requested_directions() {
    let [a, b] = designs();
    let mut staff_only = document("lab/candidate.json").json().unwrap();
    staff_only["requests"].as_array_mut().unwrap().truncate(1);
    let policy = Document::from(serde_json::to_vec(&staff_only).unwrap());
    let (result, decision) = compare(
        &a,
        &b,
        &document("lab/checks.json"),
        PIN.trim(),
        Some(Ok(policy)),
        Some(reports("dynamic")),
    )
    .unwrap();
    // ARP never entered ICMP for h3 before. h1 and h2 have complete evidence.
    assert_eq!(decision, Decision::Fail);
    assert_eq!(result["unknownDirections"], 4);
    assert_eq!(result["candidate"]["decision"], "pass");
    assert!(result["candidate"]["changes"][0]["after"].is_null());
}
