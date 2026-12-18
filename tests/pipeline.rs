//! Public CLI smoke tests plus independent mutations of the same two-site design.
use hnd::{
    ir::Decision,
    review::{Snapshot, review},
    source::Document,
};
use serde_json::{Value, json};
use std::{path::Path, process::Command};

const BEFORE: &str = "examples/branches/before.cue";
const AFTER: &str = "examples/branches/after.cue";
const CHECKS: &str = "examples/branches/checks.json";
const PIN: &str = include_str!("../examples/branches/checks.sha256");

fn run(args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_hnd"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn impact(a: &str, b: &str, code: i32) -> Value {
    run(
        &["impact", a, b, "--baseline", CHECKS, "--pin", PIN.trim()],
        code,
    )
}

#[test]
fn compile_resolves_names_and_impact_returns_a_physical_witness() {
    let ir = run(&["compile", BEFORE], 0);
    assert_eq!(ir["irVersion"], "hnd.l2/v1");
    let links = &ir["topology"]["links"];
    assert_eq!(links.as_object().unwrap().len(), 5);
    assert_eq!(
        links["/:fabric:link:wan"]["via"],
        json!(["/tokyo:export:uplink", "/osaka:export:uplink"])
    );
    assert_eq!(
        links["/:fabric:link:wan"]["from"],
        "/tokyo/rack:lan:leaf.eth3"
    );

    let report = impact(BEFORE, AFTER, 1);
    assert_eq!(report["before"]["sourceSha256"], ir["sourceSha256"]);
    assert_eq!(report["after"]["decision"], "pass");
    assert_eq!(report["decision"], "fail");
    assert_eq!(report["portChanges"].as_object().unwrap().len(), 2);
    assert_eq!(report["linkChanges"], json!({}));
    assert_eq!(report["bindingChanges"], json!({}));
    let comm = &report["communication"];
    assert_eq!(comm["added"], 10);
    assert_eq!(comm["removed"], 0);
    assert_eq!(comm["unknownDirections"], 0);
    assert_eq!(comm["newViolations"], 4);
    assert_eq!(comm["uncoveredChanges"].as_array().unwrap().len(), 6);
    let rows = comm["directions"].as_array().unwrap();
    assert_eq!(rows.len(), 12);
    let flow = rows
        .iter()
        .find(|row| row["from"] == "/tokyo/rack:lan:visitor" && row["to"] == "/osaka/rack:lan:pc")
        .unwrap();
    assert_eq!(flow["before"]["delivered"], false);
    assert_eq!(
        flow["after"]["path"],
        json!([
            "/tokyo/rack:lan:link:room",
            "/:fabric:link:wan",
            "/osaka/rack:lan:link:desk"
        ])
    );
    assert_eq!(flow["change"], "added");
}

#[test]
fn repair_and_noop_are_clean_and_deterministic() {
    let fixed = impact(AFTER, BEFORE, 0);
    assert_eq!(fixed["communication"]["removed"], 10);
    assert_eq!(fixed["communication"]["newViolations"], 0);
    let same = impact(BEFORE, BEFORE, 0);
    assert_eq!(same, impact(BEFORE, BEFORE, 0));
    assert_eq!(same["portChanges"], json!({}));
    assert_eq!(same["communication"]["added"], 0);
}

#[test]
fn baseline_pin_is_mandatory_and_candidate_errors_cannot_mask_a_failure() {
    let invalid = run(
        &[
            "impact",
            BEFORE,
            AFTER,
            "--baseline",
            CHECKS,
            "--pin",
            &"0".repeat(64),
        ],
        2,
    );
    assert!(invalid["error"].as_str().unwrap().contains("SHA-256"));
    assert!(invalid.get("communication").is_none());
    let result = run(
        &[
            "impact",
            BEFORE,
            AFTER,
            "--baseline",
            CHECKS,
            "--pin",
            PIN.trim(),
            "--candidate",
            "examples/branches/missing.json",
        ],
        1,
    );
    assert_eq!(result["decision"], "fail");
    assert_eq!(result["communication"]["candidate"]["decision"], "unknown");
}

fn read(path: &str) -> Document {
    Document::read(Path::new(path)).unwrap()
}

fn mutate(change: impl FnOnce(&mut Value)) -> Value {
    let original = read(BEFORE);
    let mut topology = original.topology().unwrap();
    change(&mut topology);
    let changed =
        Document::from(format!("package hierarchy\n\ntopology: {topology}\n").into_bytes());
    let old = Snapshot::compile(&original).unwrap();
    let new = Snapshot::compile(&changed).unwrap();
    let report = review(&old, &new, &read(CHECKS), PIN.trim(), None).unwrap();
    serde_json::to_value(report).unwrap()
}

#[test]
fn deleting_service_intent_does_not_cut_a_live_trunk() {
    let report =
        mutate(|v| v["root"]["networks"]["fabric"]["links"]["wan"]["services"] = json!({}));
    assert_eq!(report["decision"], "pass");
    assert_eq!(
        report["after"]["findings"][0]["code"],
        "unmapped-common-tag"
    );
    assert_eq!(report["communication"]["removed"], 0);
    assert_eq!(
        report["linkChanges"]["/:fabric:link:wan"]["after"]["services"],
        json!({})
    );
}

#[test]
fn cutting_the_cable_breaks_employee_connectivity() {
    let report = mutate(|v| v["root"]["networks"]["fabric"]["links"] = json!({}));
    assert_eq!(report["decision"], "fail");
    assert_eq!(report["communication"]["removed"], 2);
    assert_eq!(report["communication"]["newViolations"], 2);
}

#[test]
fn contract_failure_blocks_even_when_reachability_is_unchanged() {
    let report = mutate(|v| {
        let contract = &mut v["templates"]["site"]["exports"]["uplink"]["contract"];
        contract["services"]["office"]["vid"] = json!(11);
        contract["trunk"]["tagged"] = json!([11]);
    });
    assert_eq!(report["communication"]["decision"], "pass");
    assert_eq!(report["decision"], "fail");
    assert_eq!(report["bindingChanges"].as_object().unwrap().len(), 2);
}

#[test]
fn private_boundaries_are_not_proof_of_isolation() {
    let report = mutate(|v| {
        let export = &mut v["templates"]["site"]["exports"]["uplink"];
        export["endpoint"] = Value::Null;
        export.as_object_mut().unwrap().remove("services");
    });
    assert_eq!(report["decision"], "unknown");
    assert_eq!(report["communication"]["unknownDirections"], 12);
    assert_eq!(report["communication"]["removed"], 0);
}

#[test]
fn all_browser_examples_agree_with_the_rust_backend() {
    // Independent oracle: eight static examples generated by the v0.5 Python lab.
    let js = include_str!("../docs/cases.js").lines().next().unwrap();
    let cases: Value = serde_json::from_str(
        js.strip_prefix("const HND_CASES = ")
            .unwrap()
            .trim_end_matches(';'),
    )
    .unwrap();
    let lab = read("lab/before.cue");
    let template = lab.topology().unwrap();
    let before = Snapshot::compile(&lab).unwrap();
    let checks = read("lab/checks.json");
    let pin = include_str!("../lab/checks.sha256").trim();
    assert_eq!(cases.as_object().unwrap().len(), 8);
    for (case, expected) in cases.as_object().unwrap() {
        let mut design = template.clone();
        for (n, vid) in case.split('-').enumerate() {
            let ports = &mut design["networks"]["lan"]["nodes"]["leaf"]["ports"];
            ports[format!("eth{}", n + 1)]["sw"]["access"] = match vid {
                "10" => json!("staff"),
                "20" => json!("guest"),
                _ => panic!("invalid preset"),
            };
        }
        let proposed = Document::from(format!("package lab\n\ntopology: {design}\n").into_bytes());
        let after = Snapshot::compile(&proposed).unwrap();
        let result = review(
            &before,
            &after,
            &checks,
            pin,
            Some(Ok(read("lab/candidate.json"))),
        )
        .unwrap();
        assert_ne!(result.decision, Decision::Unknown);
        let actual = serde_json::to_value(result.communication).unwrap();
        for k in ["decision", "added", "removed", "newViolations"] {
            assert_eq!(actual[k], expected[k], "{case} {k}");
        }
        assert_eq!(
            actual["candidate"]["decision"],
            expected["candidate"]["decision"]
        );
        let directions = actual["directions"].as_array().unwrap();
        assert_eq!(directions.len(), 6);
        for (row, want) in directions
            .iter()
            .zip(expected["directions"].as_array().unwrap())
        {
            for field in ["from", "to"] {
                assert_eq!(
                    row[field],
                    format!("/:lan:{}", want[field].as_str().unwrap())
                );
            }
            for side in ["before", "after"] {
                assert_eq!(row[side]["delivered"], want[side]["delivered"], "{case}");
            }
            assert_eq!(row["change"], want["change"]);
        }
    }
}
