//! Exercise the installed command interface, including argument parsing and
//! exit codes. Library tests additionally verify the complete report contents.
use std::{fs, process::Command};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::tempdir;

const PIN: &str = include_str!("../lab/checks.sha256");
const BEFORE: &str = "lab/before.cue";
const AFTER: &str = "lab/after.cue";
const STATIC: [&str; 3] = [
    "--reports",
    "measurement/static/before.json",
    "measurement/static/after.json",
];

fn invoke(args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_hnd"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn compare(a: &str, b: &str, mode: &[&str], code: i32) -> Value {
    let mut args = vec![
        "compare",
        a,
        b,
        "--baseline",
        "lab/checks.json",
        "--pin",
        PIN.trim(),
    ];
    args.extend_from_slice(mode);
    invoke(&args, code)
}

#[test]
fn validate_records_and_reject_ambiguous_input() {
    assert_eq!(
        invoke(&["validate", "model/examples.json"], 0),
        json!({"valid":true,"records":45})
    );
    let dir = tempdir().unwrap();
    let path = dir.path().join("record.json");
    let args = ["validate", path.to_str().unwrap()];
    let examples: Value = serde_json::from_str(include_str!("../model/examples.json")).unwrap();
    fs::write(&path, examples[0].to_string()).unwrap();
    assert_eq!(invoke(&args, 0)["records"], 1);
    for invalid in [r#"{"id":1,"id":2}"#, "[]", "null", "NaN"] {
        fs::write(&path, invalid).unwrap();
        assert_eq!(invoke(&args, 2)["decision"], "unknown");
    }
}

#[test]
fn expand_preserves_warnings_and_signals_contract_failure() {
    let expected: Value =
        serde_json::from_str(include_str!("../results/parent-after.json")).unwrap();
    assert_eq!(invoke(&["expand", "hierarchy/after.cue"], 0), expected);
    let dir = tempdir().unwrap();
    let path = dir.path().join("tag mismatch.cue");
    let mismatch = include_str!("../hierarchy/before.cue")
        .replace(r#""mgmt": {"vid": 120}"#, r#""mgmt": {"vid": 121}"#);
    fs::write(&path, mismatch).unwrap();
    let output = invoke(&["expand", path.to_str().unwrap()], 1);
    assert!(
        output["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["code"] == "service-tag")
    );
}

#[test]
fn compare_needs_exactly_one_source_of_evidence() {
    for mode in [
        vec![],
        vec!["--reports", STATIC[1]],
        vec!["--static", STATIC[0], STATIC[1], STATIC[2]],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_hnd"))
            .args([
                "compare",
                BEFORE,
                AFTER,
                "--baseline",
                "lab/checks.json",
                "--pin",
                PIN.trim(),
            ])
            .args(mode)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn candidate_cannot_override_pinned_baseline() {
    let output = compare(
        BEFORE,
        AFTER,
        &["--static", "--candidate", "lab/candidate.json"],
        1,
    );
    assert_eq!(output["decision"], "fail");
    assert_eq!(output["candidate"]["afterStatus"], "pass");
    assert_eq!(output["newViolations"], 2);
    let invalid = invoke(
        &[
            "compare",
            BEFORE,
            AFTER,
            "--static",
            "--baseline",
            "lab/candidate.json",
            "--pin",
            PIN.trim(),
        ],
        2,
    );
    assert!(
        invalid["error"]
            .as_str()
            .unwrap()
            .contains("digest mismatch")
    );
    assert_eq!(compare(AFTER, BEFORE, &["--static"], 0)["removed"], 4);
}

#[test]
fn build_and_replay_use_the_exact_design_and_initialization_scripts() {
    let dir = tempdir().unwrap();
    let design = dir.path().join("custom lab.cue");
    let bundle = dir.path().join("nested/bundle");
    let args = [
        "build",
        design.to_str().unwrap(),
        "--case",
        "before",
        "--out",
        bundle.to_str().unwrap(),
    ];
    fs::write(
        &design,
        include_str!("../lab/before.cue").replace("\"vid\": 20", "\"vid\": 30"),
    )
    .unwrap();
    assert_eq!(invoke(&args, 0)["files"].as_array().unwrap().len(), 7);
    let bytes = fs::read(bundle.join("mapping.json")).unwrap();
    let mapping: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(mapping["accessVids"]["eth3"], 30);
    invoke(&args, 2);
    assert_eq!(bytes, fs::read(bundle.join("mapping.json")).unwrap());

    assert_eq!(compare(BEFORE, AFTER, &STATIC, 1)["added"], 4);
    let mismatch = compare(args[1], AFTER, &STATIC, 2);
    assert!(
        mismatch["error"]
            .as_str()
            .unwrap()
            .contains("unexpected revision")
    );

    // Synthetic observation for VID 30. Even after updating the topology
    // digest, proof still needs the matching bridge initialization script.
    let path = dir.path().join("before.json");
    let mut data: Value = serde_json::from_slice(&fs::read(STATIC[1]).unwrap()).unwrap();
    data["modelSha256"] = mapping["modelSha256"].clone();
    for field in ["bridgeVlans", "bridgeVlansAfter"] {
        let port = data[field]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|p| p["ifname"] == "eth3")
            .unwrap();
        port["vlans"][0]["vlan"] = json!(30);
    }
    let reports = ["--reports", path.to_str().unwrap(), STATIC[2]];
    fs::write(&path, data.to_string()).unwrap();
    assert!(
        compare(args[1], AFTER, &reports, 2)["error"]
            .as_str()
            .unwrap()
            .contains("init hash mismatch")
    );
    let script = fs::read(bundle.join("init/leaf.sh")).unwrap();
    data["initSha256"]["leaf"] = json!(format!("{:x}", Sha256::digest(script)));
    fs::write(&path, data.to_string()).unwrap();
    assert_eq!(compare(args[1], AFTER, &reports, 1)["newViolations"], 2);
}
