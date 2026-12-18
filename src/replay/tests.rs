use super::*;
use std::fs;

const PIN: &str = "8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269";

fn fixture(case: &str) -> AccessLab {
    let data = crate::source::Document::read(std::path::Path::new(&format!("lab/{case}.cue")))
        .unwrap()
        .topology()
        .unwrap();
    let ir = crate::compile::compile(data.clone()).unwrap();
    AccessLab::from_design(&data, &ir).unwrap()
}

fn report(mode: &str, case: &str) -> Value {
    serde_json::from_str(&fs::read_to_string(format!("measurement/{mode}/{case}.json")).unwrap())
        .unwrap()
}

#[test]
fn archived_observations_replay_in_both_modes() {
    for mode in ["static", "dynamic"] {
        let expected: Value =
            serde_json::from_str(&fs::read_to_string(format!("results/{mode}.json")).unwrap())
                .unwrap();
        let before = report(mode, "before");
        let after = report(mode, "after");
        assert_eq!(experiment(&before, &after).unwrap(), expected["experiment"]);
        for (case, run) in [("before", &before), ("after", &after)] {
            let observed = replay(case, run, &fixture(case), PIN).unwrap();
            assert_eq!(observed.len(), 6);
            for direction in expected["directions"].as_array().unwrap() {
                let pair = (
                    direction["from"].as_str().unwrap().to_owned(),
                    direction["to"].as_str().unwrap().to_owned(),
                );
                assert_eq!(observed[&pair], direction[case]);
            }
        }
    }
}

#[test]
fn reject_missing_or_mixed_provenance() {
    let before = report("static", "before");
    let lab = fixture("before");
    for key in [
        "modelSha256",
        "observedAt",
        "runId",
        "kernel",
        "captureComplete",
        "bridgeVlans",
        "bridgeVlansAfter",
        "healthBefore",
        "healthAfter",
        "checksSha256",
        "collectorVersion",
        "collectorSha256",
        "initSha256",
        "tools",
    ] {
        let mut invalid = before.clone();
        invalid.as_object_mut().unwrap().remove(key);
        assert!(replay("before", &invalid, &lab, PIN).is_err(), "{key}");
    }
    assert!(experiment(&before, &report("dynamic", "after")).is_err());
    assert!(replay("before", &report("static", "after"), &lab, PIN).is_err());
    let mut modified = before;
    modified["initSha256"]["leaf"] = json!("0".repeat(64));
    assert!(
        replay("before", &modified, &lab, PIN)
            .unwrap_err()
            .to_string()
            .contains("init hash mismatch")
    );
}

#[test]
fn reject_bad_evidence() {
    let run = report("static", "before");
    let lab = fixture("before");
    for (path, bad) in [
        ("/observedAt", json!("not-a-date")),
        ("/observedAt", json!("2026-12-17T14:20:52+01:00")),
        ("/finishedAt", json!("2020-01-01T00:00:00Z")),
        ("/healthAfter", json!(false)),
        ("/collectorSha256", json!("0".repeat(64))),
        ("/modelSha256", json!("0".repeat(64))),
        ("/checksSha256", json!("0".repeat(64))),
        ("/interfacesAfter/leaf/vlanFiltering", json!(0)),
        ("/neighboursBefore/h2", json!([])),
        ("/bridgeVlans/2/vlans/0/vlan", json!(10)),
        ("/bridgeVlansAfter/2/vlans/0/flags", json!(["PVID"])),
        ("/bridgeVlans/1", run["bridgeVlans"][0].clone()),
        ("/probes", json!([])),
        ("/probes/5", run["probes"][0].clone()),
        ("/probes/0/ingressDelta", json!(true)),
        ("/probes/0/ingressDelta", json!(0)),
        ("/probes/0/ingressAfter", json!(0)),
        ("/probes/0/direct", json!(false)),
        ("/probes/0/route/dev", json!("eth2")),
        ("/probes/0/pingExit", json!(1)),
        ("/probes/2/reply", json!(true)),
        ("/probes/2/echoOut", json!(1)),
        ("/probes/2/frames", json!([])),
        ("/probes/2/captureStatistics/eth1/drops", json!(1)),
        ("/probes/0/frames/0/ident", json!(6000)),
        ("/probes/0/frames/0/flow", json!("out")),
        ("/probes/0/frames/1/type", json!("corrupt")),
        ("/probes/0/frames/1/seq", Value::Null),
    ] {
        let mut invalid = run.clone();
        *invalid.pointer_mut(path).unwrap() = bad;
        assert!(replay("before", &invalid, &lab, PIN).is_err(), "{path}");
    }
}

fn summary(case: &str) -> Value {
    let mut run = report("static", case);
    run["backend"] = json!("containerlab");
    run["imageId"] = json!(format!("sha256:{}", "0".repeat(64)));
    run["containerlabVersion"] = json!("0.83.0");
    run
}

#[test]
fn return_loss_does_not_prove_isolation() {
    let mut run = summary("after");
    for probe in run["probes"].as_array_mut().unwrap() {
        if probe["from"] == "h3" || probe["to"] == "h3" {
            probe["reply"] = json!(false);
        }
    }
    let observations = replay("after", &run, &fixture("after"), PIN).unwrap();
    assert!(observations.values().all(|v| v["delivered"] == true));
}

#[test]
fn failed_controls_weaken_only_negative_evidence() {
    let mut run = summary("before");
    let probe = &mut run["probes"][0];
    probe["reply"] = json!(false);
    probe["echoOut"] = json!(0);
    let observations = replay("before", &run, &fixture("before"), PIN).unwrap();
    let at = |a: &str, b: &str| &observations[&(a.to_owned(), b.to_owned())];
    assert_eq!(at("h1", "h2")["reason"], "same-vlan-loss");
    assert_eq!(at("h2", "h1")["delivered"], true);
    assert!(at("h1", "h3")["delivered"].is_null());
    assert_eq!(at("h1", "h3")["reason"], "positive-control-failed");
}

#[test]
fn reject_untrusted_summary_shape_and_backend() {
    let run = summary("before");
    let lab = fixture("before");
    for (path, bad) in [
        ("/backend", json!({"containerlab": null})),
        ("/containerlabVersion", json!("0.84.0")),
        ("/imageId", json!(format!("sha256:{}", "F".repeat(64)))),
        ("/probes/0", json!(["h1", "h2", true, true, 1, 1, 1, 5001])),
        ("/probes/0/icmpId", json!(65536)),
        ("/probes/0/echoIn", json!(true)),
    ] {
        let mut invalid = run.clone();
        *invalid.pointer_mut(path).unwrap() = bad;
        assert!(replay("before", &invalid, &lab, PIN).is_err(), "{path}");
    }
}
