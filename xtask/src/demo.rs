//! Derive the browser's eight VLAN presets from the same lab as the CLI.
//! Only the fields used by the public guide cross the publication boundary.
use std::{fs, path::Path};

use anyhow::{Context, Result, ensure};
use hnd::{compare::compare, source::Document};
use serde_json::{Value, json};

fn check_fixture(template: &Value, checks: &Value, candidate: &Value) -> Result<()> {
    let lan = &template["networks"]["lan"];
    ensure!(
        lan["vlans"] == json!({"staff":{"vid":10},"guest":{"vid":20}}),
        "unexpected demo VLANs"
    );
    for (index, vlan) in ["staff", "staff", "guest"].iter().enumerate() {
        let i = index + 1;
        let port = format!("eth{i}");
        ensure!(
            lan["nodes"]["leaf"]["ports"][&port]["sw"]["access"] == *vlan
                && lan["links"][format!("l{i}")]
                    == json!({
                        "from":format!("leaf.{port}"), "to": format!("h{i}.eth1"), "direction":"both"
                    })
                && template["profiles"]["lab"]["hosts"][format!("h{i}")]["address"]
                    == format!("192.0.2.1{i}/24"),
            "demo diagram no longer matches {port}"
        );
    }
    for (doc, expected) in [(checks, "deny"), (candidate, "allow")] {
        ensure!(
            doc["requests"]
                == json!([
                    {"id":"staff","from":"h1","to":"h2","direction":"both","expect":"allow"},
                    {"id":"isolation","from":"h1","to":"h3","direction":"both","expect":expected}
                ]),
            "demo explanation and requirements disagree"
        );
    }
    Ok(())
}

fn public_case(report: Value) -> Result<Value> {
    ensure!(
        report["basis"] == "static-access-membership" && report["linkChanges"] == json!([]),
        "expected fixed wiring"
    );
    let rows = report["directions"]
        .as_array()
        .context("missing directions")?;
    ensure!(rows.len() == 6, "expected six directions");
    let mut directions = Vec::new();
    for row in rows {
        let reverse = rows
            .iter()
            .find(|r| r["from"] == row["to"] && r["to"] == row["from"])
            .context("missing reverse direction")?;
        ensure!(
            ["before", "after", "change", "requirement"]
                .iter()
                .all(|k| row[k] == reverse[k]),
            "browser pairs assume symmetric results"
        );
        let before = row["before"]["delivered"]
            .as_bool()
            .context("missing before prediction")?;
        let after = row["after"]["delivered"]
            .as_bool()
            .context("missing after prediction")?;
        directions.push(json!({
            "from":row["from"], "to":row["to"], "change":row["change"], "requirement":row["requirement"],
            "before":{"delivered":before}, "after":{"delivered":after}
        }));
    }
    let candidate = &report["candidate"];
    ensure!(
        matches!(candidate["decision"].as_str(), Some("pass" | "fail")),
        "incomplete candidate"
    );
    Ok(json!({
        "decision":report["decision"], "added":report["added"], "removed":report["removed"],
        "uncoveredChanges":report["uncoveredChanges"], "newViolations":report["newViolations"],
        "accessPortChanges":report["accessPortChanges"], "requirements":report["requirements"],
        "directions":directions,
        "candidate":{"afterStatus":candidate["afterStatus"], "decision":candidate["decision"]}
    }))
}

fn generate(lab: &Path) -> Result<String> {
    let before = Document::read(&lab.join("before.cue"))?.topology()?;
    let after = Document::read(&lab.join("after.cue"))?.topology()?;
    let checks = Document::read(&lab.join("checks.json"))?;
    let candidate = Document::read(&lab.join("candidate.json"))?;
    let pin = fs::read_to_string(lab.join("checks.sha256"))?;
    check_fixture(&before, &checks.approved(pin.trim())?, &candidate.json()?)?;
    let mut cases = json!({});
    for mask in 0..8 {
        let mut design = before.clone();
        let mut vids = vec![];
        for i in 1..=3 {
            let (vlan, vid) = if mask & (1 << (3 - i)) == 0 {
                ("staff", "10")
            } else {
                ("guest", "20")
            };
            design["networks"]["lan"]["nodes"]["leaf"]["ports"][format!("eth{i}")]["sw"]["access"] =
                json!(vlan);
            vids.push(vid);
        }
        ensure!(
            mask != 0 || design == after,
            "all-staff preset differs from after.cue"
        );
        let (report, _) = compare(
            &before,
            &design,
            &checks,
            pin.trim(),
            Some(Ok(candidate.clone())),
            None,
        )?;
        cases[vids.join("-")] = public_case(report)?;
    }
    Ok(format!(
        "const HND_CASES = {cases};\nconst HND_TEMPLATE = {before};\n"
    ))
}

pub(super) fn check(root: &Path, write: bool) -> Result<()> {
    let docs = root.join("docs");
    let output = docs.join("cases.js");
    ensure!(
        !docs.is_symlink() && !output.is_symlink(),
        "unexpected symlink in docs/"
    );
    let expected = generate(&root.join("lab"))?;
    if write {
        fs::write(output, expected)?;
    } else {
        ensure!(
            fs::read_to_string(output)? == expected,
            "stale demo data, run mise run docs-update"
        );
    }
    println!("Demo data OK: 8 static comparisons, 6 directions each");
    Ok(())
}
