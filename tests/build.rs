use std::{fs, path::Path, process::Command};

use hnd::{
    compile::compile,
    forwarding::{Reachability, StaticL2},
    ir::NodeId,
    lab::{build, render},
    source::Document,
};
use serde_json::{Value, json};

fn fixture(case: &str) -> Value {
    Document::read(Path::new(&format!("lab/{case}.cue")))
        .unwrap()
        .topology()
        .unwrap()
}

#[test]
fn matches_both_committed_lab_bundles_byte_for_byte() {
    for case in ["before", "after"] {
        let files = render(case, &fixture(case)).unwrap();
        assert_eq!(files.len(), 7);
        for (name, contents) in files {
            let path = format!("lab/out/{case}/{name}");
            assert_eq!(contents, fs::read_to_string(&path).unwrap(), "{path}");
            if name.ends_with(".sh") {
                assert!(
                    Command::new("sh")
                        .args(["-n", &path])
                        .status()
                        .unwrap()
                        .success()
                );
            }
        }
    }
}

#[test]
fn rejects_unsupported_or_incomplete_lab_without_writing_any_files() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("new/bundle");
    let base = fixture("before");
    assert!(build("../before", &base, &out).is_err());
    for (key, value) in [
        ("/networks/lan/links/l2/from", json!("leaf.eth1")),
        ("/networks/lan/links/l3/direction", json!("forward")),
        ("/networks/lan/links/l1/to", json!("h4.eth1")),
        ("/networks/lan/vlans/staff/vid", json!(20)),
        ("/networks/lan/vlans/staff/vid", json!(4095)),
        ("/networks/lan/vlans/staff/vid", json!(true)),
        (
            "/networks/lan/nodes/leaf/ports/eth1/sw/access",
            json!("bad"),
        ),
        (
            "/networks/lan/nodes/leaf/ports/eth1",
            json!({"sw":{"access":"staff"},"sourceGuard":{}}),
        ),
        (
            "/networks/lan/links/l1",
            json!({"from":"leaf.eth1","to":"h1.eth1","direction":"both","services":{}}),
        ),
        ("/profiles/lab/hosts", json!({})),
        ("/profiles/lab/hosts/h1/address", json!("192.0.2.12/24")),
        ("/profiles/lab/hosts/h1/address", json!("192.0.2.0/24")),
        ("/profiles/lab/hosts/h1/address", json!("192.0.2.255/24")),
        ("/profiles/lab/hosts/h1/address", json!("192.0.3.11/24")),
        ("/profiles/lab/hosts/h1/address", json!("192.0.2.11/16")),
    ] {
        let mut data = base.clone();
        *data.pointer_mut(key).unwrap() = value;
        assert!(build("before", &data, &out).is_err(), "{key}");
    }
    assert!(!out.parent().unwrap().exists());
}

#[test]
fn uses_input_vids_and_refuses_existing_destinations() {
    let mut data = fixture("after");
    data["networks"]["lan"]["vlans"]["staff"]["vid"] = json!(30);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("nested/lab");
    let report = build("after", &data, &out).unwrap();
    assert_eq!(report["files"].as_array().unwrap().len(), 7);
    let path = out.join("mapping.json");
    let mapping: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(mapping["accessVids"]["eth1"], 30);
    assert!(
        fs::read_to_string(out.join("init/leaf.sh"))
            .unwrap()
            .contains("dev eth1 vid 30 pvid untagged")
    );
    assert!(build("before", &fixture("before"), &out).is_err());
    assert_eq!(
        mapping,
        serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap()
    );
    assert!(build("after", &data, dir.path()).is_err());
}

#[test]
fn all_host_orders_vlan_assignments_and_cable_directions_match_ir() {
    let base = fixture("before");
    let mut pairs = 0;
    for order in [
        [1, 2, 3],
        [1, 3, 2],
        [2, 1, 3],
        [2, 3, 1],
        [3, 1, 2],
        [3, 2, 1],
    ] {
        let hosts = order.map(|h| format!("h{h}"));
        // Each port can pick either VLAN and either cable orientation.
        for bits in 0..64 {
            let mut data = base.clone();
            let lan = &mut data["networks"]["lan"];
            for (i, host) in hosts.iter().enumerate() {
                let port = format!("eth{}", i + 1);
                let vlan = if bits & (1 << i) == 0 {
                    "staff"
                } else {
                    "guest"
                };
                lan["nodes"]["leaf"]["ports"][&port]["sw"]["access"] = json!(vlan);
                let mut ends = [format!("leaf.{port}"), format!("{host}.eth1")];
                if bits & (8 << i) != 0 {
                    ends.swap(0, 1);
                }
                lan["links"][format!("l{}", i + 1)] =
                    json!({"from":ends[0],"to":ends[1],"direction":"both"});
            }
            let files = render("before", &data).unwrap();
            let mapping: Value = serde_json::from_str(&files["mapping.json"]).unwrap();
            let switch_port = mapping["switchPort"].as_object().unwrap();
            assert!(switch_port.keys().eq(hosts.iter()));
            let topology = compile(data).unwrap();
            let graph = StaticL2::new(&topology);
            let vid =
                |host: &str| &mapping["accessVids"][mapping["switchPort"][host].as_str().unwrap()];
            let id = |host: &str| NodeId(format!("/:lan:{host}"));
            for (i, src) in hosts.iter().enumerate() {
                assert_eq!(mapping["switchPort"][src], format!("eth{}", i + 1));
                let results = graph.probe_from(&id(src));
                for (j, dst) in hosts.iter().enumerate().filter(|(j, _)| *j != i) {
                    let expected = (bits >> i) & 1 == (bits >> j) & 1;
                    assert_eq!(vid(src) == vid(dst), expected);
                    assert_eq!(results[&id(dst)].delivered(), Some(expected));
                    pairs += 1;
                }
            }
        }
    }
    assert_eq!(pairs, 2304);
}
