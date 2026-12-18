use super::*;
use crate::ir::Decision;
use serde_json::json;

fn fixture(raw: &str) -> Value {
    serde_json::from_str(raw.split_once("topology:").unwrap().1).unwrap()
}

fn hierarchy() -> Value {
    fixture(include_str!("../../hierarchy/before.cue"))
}

fn flat() -> Value {
    fixture(include_str!("../../lab/before.cue"))
}

#[test]
fn expansion_keeps_scopes_and_service_intent() {
    let topo = compile(hierarchy()).unwrap();
    let subject = "/:fabric:link:interArea";
    assert!(topo.findings.is_empty());
    assert_eq!(topo.bindings.len(), 4);
    assert_eq!(topo.links.len(), 1);
    assert_eq!(
        topo.links[subject].via.as_ref().unwrap(),
        &["/areaA:export:uplink", "/areaB:export:uplink"]
    );
    assert_eq!(topo.links[subject].from.0, "/areaA/rack:lan:leaf.eth2");
    assert_eq!(topo.links[subject].to.0, "/areaB/rack:lan:leaf.eth2");
    let export = &topo.bindings["/areaA:export:uplink"];
    assert_eq!(
        export.trace,
        [
            "/areaA:export:uplink",
            "/areaA/rack:export:up",
            "/areaA/rack:lan:leaf.eth2"
        ]
    );
    assert_eq!(export.aliases["management"], "control");
    assert_eq!(
        export.actual.as_ref().unwrap()["management"],
        Some(Vid::try_from(120).unwrap())
    );

    let after = compile(fixture(include_str!("../../hierarchy/after.cue"))).unwrap();
    assert_eq!(after.ports, topo.ports);
    assert_eq!(after.bindings, topo.bindings);
    assert!(after.links[subject].services.is_empty());
    assert_eq!(after.findings.len(), 1);
    assert_eq!(
        json!(after.findings[0]),
        json!({
            "subject":subject, "level":"warning", "code":"unmapped-common-tag",
            "detail":{"vid":120,"endpoints":["/areaA/rack:lan:leaf.eth2","/areaB/rack:lan:leaf.eth2"]}
        })
    );
    assert_eq!(after.decision(), Decision::Pass);
}

#[test]
fn private_endpoints_preserve_uncertainty() {
    let mut doc = hierarchy();
    let area = &mut doc["root"]["modules"]["areaA"]["body"];
    area.as_object_mut().unwrap().remove("modules");
    let export = &mut area["exports"]["uplink"];
    export.as_object_mut().unwrap().remove("services");
    export["endpoint"] = Value::Null;
    let topo = compile(doc.clone()).unwrap();
    assert_eq!(topo.decision(), Decision::Unknown);
    assert_eq!(
        json!(topo.findings[0]),
        json!({
            "subject":"/areaA:export:uplink", "level":"unknown", "code":"private", "detail":{}
        })
    );
    assert!(topo.bindings["/areaA:export:uplink"].actual.is_none());
    let key = &topo.links["/:fabric:link:interArea"].from;
    assert_eq!(topo.ports[key].mode, PortMode::Opaque);
    doc["root"]["modules"]["areaA"]["body"]["exports"]["uplink"]
        .as_object_mut()
        .unwrap()
        .remove("endpoint");
    assert!(compile(doc).is_err());
}

#[test]
fn service_swap_is_detected_even_when_tag_set_is_identical() {
    let mut doc = hierarchy();
    let rack = &mut doc["templates"]["rack"];
    let net = &mut rack["networks"]["lan"];
    net["vlans"]["guest"] = json!({"vid":130});
    net["nodes"]["leaf"]["ports"]["eth2"]["sw"]["trunk"]["tagged"] = json!(["mgmt", "guest"]);
    let export = &mut rack["exports"]["up"];
    export["contract"]["services"]["visitor"] = json!({"vid":130});
    export["contract"]["trunk"]["tagged"] = json!([120, 130]);
    export["services"] = json!({"control":{"vlan":"guest"},"visitor":{"vlan":"mgmt"}});
    doc["root"] = doc["templates"]["rack"].clone();
    let topo = compile(doc).unwrap();
    assert_eq!(topo.decision(), Decision::Fail);
    assert_eq!(topo.findings.len(), 2);
    assert!(
        topo.findings
            .iter()
            .all(|f| matches!(f.diagnostic, Diagnostic::ServiceTag { .. }))
    );
}

#[test]
fn malformed_hierarchy_cannot_drop_edges_or_bypass_boundaries() {
    let mut cycle = hierarchy();
    cycle["templates"]["rack"]["modules"] = json!({"next":{"template":"rack"}});
    assert!(
        compile(cycle)
            .unwrap_err()
            .to_string()
            .contains("recursive template")
    );
    for reference in [
        "@areaA.uplink",
        "@areaB.rack.up",
        "leaf.eth2",
        "@areaB.missing",
    ] {
        let mut bad = hierarchy();
        bad["root"]["networks"]["fabric"]["links"]["interArea"]["to"] = json!(reference);
        assert!(compile(bad).is_err(), "{reference}");
    }
    let mut missing = hierarchy();
    missing["root"]["networks"]["fabric"]["links"]["interArea"]
        .as_object_mut()
        .unwrap()
        .remove("services");
    assert!(compile(missing).is_err());
    let mut untagged = hierarchy();
    untagged["templates"]["rack"]["exports"]["up"]["contract"]["trunk"]
        .as_object_mut()
        .unwrap()
        .remove("native");
    assert!(compile(untagged).is_err());
}

#[test]
fn malformed_lab_is_rejected() {
    let topo = compile(flat()).unwrap();
    assert_eq!(topo.links.len(), 3);
    assert_eq!(topo.ports.len(), 6);
    assert!(topo.links.values().all(|link| link.via.is_none()));
    for (path, invalid) in [
        ("/vlans/staff/vid", json!(0)),
        ("/vlans/staff/vid", json!(4095)),
        ("/vlans/staff/vid", json!(20)),
        ("/nodes/h1/ports/eth1", json!({"sw":null})),
        ("/nodes/h1/ports/eth1", json!({"extra":false})),
        ("/nodes/h1/ports", json!({"x":{}, "y":{}})),
        (
            "/nodes/leaf/ports/eth1/sw",
            json!({"access":"staff", "trunk":{"tagged":[],"native":null}}),
        ),
        ("/links/l1/to", json!("h2.eth1")),
        ("/links/l1/to", json!("leaf.eth3")),
        ("/links/l1/direction", json!("forward")),
    ] {
        let mut doc = flat();
        *doc["networks"]["lan"].pointer_mut(path).unwrap() = invalid;
        assert!(compile(doc).is_err(), "{path}");
    }
}

#[test]
fn drift_is_visible_through_reexports() {
    let mut doc = hierarchy();
    let mut rack = doc["templates"]["rack"].clone();
    rack["networks"]["lan"]["vlans"]["mgmt"]["vid"] = json!(121);
    doc["root"]["modules"]["areaA"]["body"]["modules"]["rack"] = json!({"body": rack});
    let topo = compile(doc).unwrap();
    let report = json!(topo.findings);
    let code_set: BTreeSet<_> = report
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["code"].as_str().unwrap())
        .collect();
    assert_eq!(
        code_set,
        BTreeSet::from(["peer-tag", "trunk", "service-tag"])
    );
    let boundary = &topo.bindings["/areaA:export:uplink"];
    assert_eq!(boundary.promised["management"], Vid::try_from(120).unwrap());
    assert_eq!(
        boundary.actual.as_ref().unwrap()["management"],
        Some(Vid::try_from(121).unwrap())
    );
}

#[test]
fn depth_and_instance_limits_apply_after_template_expansion() {
    let mut doc = json!({"version":"0.5","root":{"networks":{},"modules":{"x":{"template":"t0"}}},"templates":{}});
    for i in 0..32 {
        let next = format!("t{}", i + 1);
        doc["templates"][format!("t{i}")] =
            json!({"networks":{},"modules":{"next":{"template":next}}});
    }
    doc["templates"]["t32"] = json!({"networks":{}});
    assert!(
        compile(doc.clone())
            .unwrap_err()
            .to_string()
            .contains("expansion limit")
    );
    doc["templates"]["t31"] = json!({"networks":{}});
    assert!(compile(doc.clone()).is_ok());
    for i in 0..10 {
        doc["templates"][format!("t{i}")]["modules"]["branch"] =
            json!({"template":format!("t{}", i+1)});
    }
    assert!(
        compile(doc)
            .unwrap_err()
            .to_string()
            .contains("expansion limit")
    );
}

#[test]
fn host_metadata_does_not_create_ports() {
    let mut doc = flat();
    doc["profiles"]["lab"]["hosts"]["h1"]["address"] = json!("192.0.2.1/33");
    assert!(compile(doc.clone()).is_err());
    doc.as_object_mut().unwrap().remove("profiles");
    assert_eq!(compile(doc).unwrap(), compile(flat()).unwrap());
}

#[test]
fn a_local_trunk_can_link_two_bridges_within_a_network() {
    let mut doc = flat();
    let lan = &mut doc["networks"]["lan"];
    let trunk = json!({"sw":{"trunk":{"tagged":["staff","guest"],"native":null}}});
    lan["nodes"]["leaf"]["ports"]["up"] = trunk.clone();
    lan["nodes"]["other"] = json!({"ports":{"down":trunk}});
    lan["links"]["inter"] = json!({"from":"leaf.up","to":"other.down","direction":"both"});
    let topo = compile(doc.clone()).unwrap();
    assert_eq!(topo.links.len(), 4);
    let link = &topo.links["/:lan:link:inter"];
    assert_eq!(topo.ports[&link.from].mode, topo.ports[&link.to].mode);
    doc["networks"]["lan"]["nodes"]["other"]["ports"]["down"]["sw"]["trunk"]["native"] =
        json!("staff");
    assert!(compile(doc).is_err());
}

#[test]
fn switching_exports_on_the_same_wire_changes_only_the_via_reference() {
    let mut doc = hierarchy();
    let exports = &mut doc["root"]["modules"]["areaA"]["body"]["exports"];
    exports["backup"] = exports["uplink"].clone();
    let mut previous = compile(doc.clone()).unwrap();
    doc["root"]["networks"]["fabric"]["links"]["interArea"]["from"] = json!("@areaA.backup");
    let next = compile(doc).unwrap();
    let link = previous.links.get_mut("/:fabric:link:interArea").unwrap();
    link.via.as_mut().unwrap()[0] = "/areaA:export:backup".into();
    assert_eq!(next, previous);
}
