//! Acceptance fixtures, not additional product-wide constraints.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    sync::LazyLock,
};

use hnd::{
    ir::Decision::{self, Fail, Pass, Unknown},
    model::validate,
    source::Document,
};
use serde::Deserialize;
use serde_json::{Value, json};

fn fixture(bytes: &[u8]) -> Value {
    Document::from(bytes.to_owned()).json().unwrap()
}

static SCHEMA: LazyLock<Value> =
    LazyLock::new(|| fixture(include_bytes!("../model/record.schema.json")));
static EXAMPLES: LazyLock<Value> =
    LazyLock::new(|| fixture(include_bytes!("../model/examples.json")));
static CASES: LazyLock<Vec<Case>> = LazyLock::new(|| {
    serde_json::from_value(fixture(include_bytes!("../model/cases.json"))).unwrap()
});

fn example(kind: &str) -> Value {
    EXAMPLES
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == kind)
        .unwrap()
        .clone()
}

fn trial(kind: &str, delta: Value) -> Value {
    let mut row = example(kind);
    row["spec"]
        .as_object_mut()
        .unwrap()
        .extend(delta.as_object().unwrap().clone());
    assert_eq!(validate(&row).unwrap(), 1);
    row
}

fn check_array_rules(rule: &Value) -> usize {
    match rule {
        Value::Object(properties) => {
            let is_array = rule["type"] == "array";
            if is_array {
                match rule["x-order"].as_str() {
                    Some("set") => assert_eq!(rule["uniqueItems"], true),
                    Some("sequence") => (),
                    _ => panic!("missing order for {rule}"),
                }
            }
            usize::from(is_array) + properties.values().map(check_array_rules).sum::<usize>()
        }
        Value::Array(items) => items.iter().map(check_array_rules).sum(),
        _ => 0,
    }
}

#[test]
fn registry_examples_and_cases_cover_every_branch() {
    jsonschema::draft202012::meta::validate(&SCHEMA).unwrap();
    let definitions = SCHEMA["$defs"].as_object().unwrap();
    let registry = fixture(include_bytes!("../model/registry.json"));
    let expected: BTreeSet<_> = definitions.keys().map(String::as_str).collect();
    assert_eq!(expected.len(), 45);
    assert_eq!(validate(&EXAMPLES).unwrap(), 45);
    assert_eq!(check_array_rules(&SCHEMA["$defs"]), 87);
    for rows in [&*EXAMPLES, &registry] {
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), 45);
        assert_eq!(
            expected,
            rows.iter()
                .map(|row| row["kind"].as_str().unwrap())
                .collect()
        );
    }
    assert_eq!(CASES.len(), 45);
    assert_eq!(
        expected,
        CASES.iter().map(|case| case.kind.as_str()).collect()
    );
    let branches = SCHEMA["oneOf"].as_array().unwrap();
    assert_eq!(branches.len(), 45);
    for item in registry.as_array().unwrap() {
        let kind = item["kind"].as_str().unwrap();
        let reference = format!("#/$defs/{kind}");
        assert!(branches.contains(&json!({"$ref": reference})));
        assert_eq!(item["schemaRef"], format!("record.schema.json{reference}"));
        let shape = &definitions[kind];
        assert_eq!(shape["properties"]["kind"]["const"], kind);
        assert_eq!(item["required"], shape["properties"]["spec"]["required"]);
        assert_eq!(item["title"], shape["title"]);
        assert_eq!(item["rule"], shape["description"]);
        let mut invalid = example(kind);
        for field in item["required"].as_array().unwrap() {
            let mut missing = invalid.clone();
            missing["spec"]
                .as_object_mut()
                .unwrap()
                .remove(field.as_str().unwrap());
            assert!(
                validate(&missing).is_err(),
                "{kind} accepted missing {field}"
            );
        }
        invalid["spec"]["notInProfile"] = json!(true);
        assert!(validate(&invalid).is_err(), "{kind} accepted unknown field");
    }
}

#[test]
fn validate_rejects_bad_documents_and_duplicate_scoped_keys() {
    for bad in [json!([]), json!(null), json!({}), json!({"kind":"unknown"})] {
        assert!(validate(&bad).is_err());
    }
    let row = trial("path-selection", json!({"maxLossPct":0.25}));
    let mut other = row.clone();
    other["scope"] = json!("/other");
    assert_eq!(validate(&json!([row, other])).unwrap(), 2);
    let err = validate(&json!([row, row])).unwrap_err().to_string();
    assert!(
        err.contains("records[1]") && err.contains("duplicate"),
        "{err}"
    );
    let mut bad = example("responsibility");
    bad["spec"].as_object_mut().unwrap().remove("network");
    let err = validate(&json!([row, bad])).unwrap_err().to_string();
    assert!(
        err.contains("records[1]") && err.contains("network"),
        "{err}"
    );
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Op {
    OneOf,
    Contains,
    AtLeast,
    AtMost,
    MinCount,
    MaxCount,
}

#[derive(Deserialize)]
struct Case {
    kind: String,
    field: String,
    op: Op,
    target: Value,
    change: Value,
    violation: Value,
}

impl Case {
    fn evaluate(&self, record: &Value) -> Decision {
        assert_eq!(validate(record).unwrap(), 1);
        assert_eq!(record["kind"], self.kind);
        let Some(value) = record["spec"].get(&self.field) else {
            return Unknown;
        };
        if record["extensions"]
            .as_object()
            .is_some_and(|ext| !ext.is_empty())
        {
            return Unknown;
        }
        let target = &self.target;
        let satisfied = match self.op {
            Op::OneOf => target.as_array().unwrap().contains(value),
            Op::Contains => value.as_array().unwrap().contains(target),
            Op::AtLeast => value.as_f64().unwrap() >= target.as_f64().unwrap(),
            Op::AtMost => value.as_f64().unwrap() <= target.as_f64().unwrap(),
            Op::MinCount => value.as_array().unwrap().len() as u64 >= target.as_u64().unwrap(),
            Op::MaxCount => value.as_array().unwrap().len() as u64 <= target.as_u64().unwrap(),
        };
        if satisfied { Pass } else { Fail }
    }

    fn requirement(&self) -> String {
        let label = match self.op {
            Op::OneOf => "許可値",
            Op::Contains => "必須要素",
            Op::AtLeast => "最小値",
            Op::AtMost => "最大値",
            Op::MinCount => "最小件数",
            Op::MaxCount => "最大件数",
        };
        format!("{label} {}", show(&self.target))
    }
}

#[test]
fn fixed_requirements_distinguish_missing_from_invalid_and_violated() {
    for case in CASES.iter() {
        let kind = &case.kind;
        let before = example(kind);
        assert_eq!(case.evaluate(&before), Pass, "{kind}");
        for (replacement, expected) in [
            (Some(&case.change), Pass),
            (Some(&case.violation), Fail),
            (None, Unknown),
        ] {
            let mut after = before.clone();
            let spec = after["spec"].as_object_mut().unwrap();
            if let Some(value) = replacement {
                spec.insert(case.field.clone(), value.clone());
            } else {
                spec.remove(&case.field);
            }
            assert_eq!(case.evaluate(&after), expected, "{kind}");
            assert_ne!(normalized(&before), normalized(&after), "{kind}");
        }
        let mut extended = before;
        extended["extensions"] = json!({"vendor:scope": "unknown"});
        assert_eq!(case.evaluate(&extended), Unknown, "{kind}");
    }
}

fn show(value: &Value) -> String {
    match value {
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(show).collect::<Vec<_>>().join(", ")
        ),
        _ => value.to_string(),
    }
}

#[test]
fn coverage_table() {
    let mut table = String::from("# 45 型の検算表

各行に同じ要件を適用する。正常例と変更例は合格、矛盾例は違反、対象欄の省略は未判定となる。全例でレコードの構造は有効。表は単一フィールドに対する要件例で、機能全体の対応状況は README.md を参照。

|型・検算 ID|対象の spec 欄|固定要件|正常例|変更例|矛盾例|情報不足|
|---|---|---|---|---|---|---|
");
    for case in CASES.iter() {
        let kind = &case.kind;
        let field = &case.field;
        writeln!(
            table,
            "|{kind}|{field}|{}|{}|{}|{}|欄を省略|",
            case.requirement(),
            show(&example(kind)["spec"][field]),
            show(&case.change),
            show(&case.violation)
        )
        .unwrap();
    }
    let path = "model/coverage.md";
    if std::env::var("HND_UPDATE_COVERAGE").as_deref() == Ok("1") {
        std::fs::write(path, &table).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), table);
}

fn normalized(row: &Value) -> Value {
    fn order(value: &mut Value, rule: &Value) {
        match value {
            Value::Array(items) => {
                for item in items.iter_mut() {
                    order(item, &rule["items"]);
                }
                if rule["x-order"] == "set" {
                    items.sort_by_cached_key(Value::to_string);
                }
            }
            Value::Object(fields) => {
                for (key, child) in fields {
                    order(child, &rule["properties"][key]);
                }
            }
            _ => (),
        }
    }
    let mut result = row.clone();
    result.sort_all_objects();
    order(&mut result, &SCHEMA["$defs"][row["kind"].as_str().unwrap()]);
    result
}

#[test]
fn set_order_is_ignored_and_sequence_order_is_preserved() {
    for (kind, field, same) in [
        ("vlan", "accessPorts", true),
        ("service-chain", "hops", false),
    ] {
        let row = example(kind);
        let mut reversed = row.clone();
        reversed["spec"][field].as_array_mut().unwrap().reverse();
        validate(&reversed).unwrap();
        assert_ne!(row, reversed);
        assert_eq!(normalized(&row) == normalized(&reversed), same);
    }
    let mut row = example("vlan");
    row["extensions"] = json!({"vendor:items": [2,1]});
    assert_eq!(normalized(&row)["extensions"], row["extensions"]);
}

#[test]
fn public_contracts_allow_opaque_vlans_but_require_unique_ids_and_guaranteed_tags() {
    let mut opaque = trial(
        "responsibility",
        json!({
            "endpoint": "@opaque.uplink",
            "bindings": [{"id": "management", "vid": 120}],
        }),
    );
    opaque["spec"]["requiresTags"] = json!([]);
    assert!(
        validate(&opaque)
            .unwrap_err()
            .to_string()
            .contains("requiresTags")
    );
    opaque["spec"]
        .as_object_mut()
        .unwrap()
        .remove("requiresTags");
    validate(&opaque).unwrap();
    opaque["spec"]["bindings"] = json!([{"id":"a","vid":120},{"id":"b","vid":120}]);
    assert!(
        validate(&opaque)
            .unwrap_err()
            .to_string()
            .contains("duplicate binding")
    );
    let mut link = example("topology");
    let services = link["spec"]["services"].as_array_mut().unwrap();
    let mut second = services[0].clone();
    second["to"] = json!("other");
    services.push(second);
    assert!(
        validate(&link)
            .unwrap_err()
            .to_string()
            .contains("duplicate member id")
    );
}

type Authorization<'a> = BTreeMap<[&'a str; 5], Option<&'a str>>;

fn authorization(rows: &[Value]) -> anyhow::Result<Option<Authorization<'_>>> {
    let mut table = Authorization::new();
    let mut complete = true;
    for row in rows {
        validate(row)?;
        anyhow::ensure!(row["kind"] == "attachment");
        let spec = &row["spec"];
        let Some(network) = spec["network"].as_str() else {
            complete = false;
            continue;
        };
        let key = [
            row["scope"].as_str().unwrap(),
            network,
            spec["port"].as_str().unwrap(),
            spec["subject"].as_str().unwrap(),
            spec["when"].as_str().unwrap(),
        ];
        anyhow::ensure!(
            table.insert(key, spec["result"].as_str()).is_none(),
            "conflicting authorization"
        );
    }
    Ok(complete.then_some(table))
}

#[test]
fn authorization_accounts_for_scope_network_port_subject_and_aaa_state() {
    let voice = example("attachment");
    let mut pc = trial(
        "attachment",
        json!({
            "subject":"pc", "role":"data", "when":"all-down", "result":"quarantine", "identityRef":"cert:pc"
        }),
    );
    pc["id"] = json!("pc");
    let mut phone = trial("attachment", json!({"when":"all-down"}));
    phone["id"] = json!("emergency");
    let mut other = trial(
        "attachment",
        json!({"network":"lan2", "result":"quarantine"}),
    );
    other["id"] = json!("other");
    let mut remote = voice.clone();
    remote["scope"] = json!("/other");
    let rows = [voice.clone(), pc, phone, other, remote];
    let table = authorization(&rows).unwrap().unwrap();
    assert_eq!(table.len(), 5);
    let mut reversed = rows.clone();
    reversed.reverse();
    assert_eq!(table, authorization(&reversed).unwrap().unwrap());
    let key = |subject| ["/branch", "lan", "leaf.eth1", subject, "all-down"];
    assert_eq!(table[&key("pc")], Some("quarantine"));
    assert_eq!(table[&key("phone")], Some("voice-access"));
    let mut conflict = trial("attachment", json!({"result":"deny"}));
    conflict["id"] = json!("duplicate");
    let mut bad = [voice.clone(), conflict];
    assert!(authorization(&bad).is_err());
    bad.reverse();
    assert!(authorization(&bad).is_err());
    let mut missing = voice;
    missing["spec"].as_object_mut().unwrap().remove("result");
    assert_eq!(
        authorization(&[missing.clone()])
            .unwrap()
            .unwrap()
            .values()
            .next(),
        Some(&None)
    );
    missing["spec"].as_object_mut().unwrap().remove("network");
    assert!(authorization(&[missing]).unwrap().is_none());
}

#[test]
fn firewall_selects_dnat_address_and_zone_independently() {
    let firewall = example("firewall");
    let translated = trial("firewall", json!({"addressStage":"post-nat"}));
    let nat = example("nat");
    let nat = &nat["spec"];
    let view = |fw: &Value, zones: &Value| {
        let destination = match (nat["kind"].as_str()?, fw["addressStage"].as_str()?) {
            ("dnat", "pre-nat") => &nat["original"],
            ("dnat", "post-nat") => &nat["translated"],
            _ => return None,
        };
        let zone = zones.get(fw["zoneStage"].as_str()?)?;
        Some(json!([destination["address"], destination["port"], zone]))
    };
    let zones = json!({"pre-nat":"wan","post-nat":"dmz"});
    assert_eq!(
        view(&firewall["spec"], &zones),
        Some(json!(["192.0.2.80", 443, "dmz"]))
    );
    assert_eq!(
        view(&translated["spec"], &zones),
        Some(json!(["198.51.100.80", 8443, "dmz"]))
    );
    assert_eq!(view(&firewall["spec"], &json!({})), None);
}

#[derive(Default)]
struct Imports<'a> {
    destinations: BTreeSet<(&'a str, &'a str)>,
    paths: BTreeSet<(&'a str, &'a str, &'a str)>,
}

fn imported(vrf: &Value) -> Option<Imports<'_>> {
    validate(vrf).unwrap();
    let spec = &vrf["spec"];
    let allowed = spec["importRT"].as_array()?;
    let mut result = Imports::default();
    for route in spec["candidates"].as_array()? {
        if route["rt"]
            .as_array()?
            .iter()
            .any(|rt| allowed.contains(rt))
        {
            let rd = route["rd"].as_str()?;
            let prefix = route["prefix"].as_str()?;
            result.destinations.insert((rd, prefix));
            result.paths.insert((rd, prefix, route["id"].as_str()?));
        }
    }
    Some(result)
}

#[test]
fn vpn_route_imports_compare_destinations_and_candidate_paths_separately() {
    let mut vrf = example("vpn-route");
    let allowed = trial("vpn-route", json!({"importRT":["64512:100", "64512:200"]}));
    let before = imported(&vrf).unwrap();
    let after = imported(&allowed).unwrap();
    let dest = ("64512:12", "198.51.100.0/24");
    assert_eq!(
        &after.destinations - &before.destinations,
        BTreeSet::from([dest])
    );
    let mut multi = allowed.clone();
    let paths = multi["spec"]["candidates"].as_array_mut().unwrap();
    let mut east = paths[0].clone();
    east["id"] = json!("east");
    paths.push(east);
    let both = imported(&multi).unwrap();
    assert_eq!(both.destinations, after.destinations);
    assert_eq!(
        &both.paths - &after.paths,
        BTreeSet::from([(dest.0, dest.1, "east")])
    );
    vrf["spec"].as_object_mut().unwrap().remove("candidates");
    assert!(imported(&vrf).is_none());
    vrf["spec"]["candidates"] = json!([]);
    assert!(imported(&vrf).unwrap().paths.is_empty());
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    members: BTreeSet<String>,
    min_survivors: usize,
    complete: Option<bool>,
    risks: Option<Vec<Risk>>,
    failed: Option<BTreeSet<String>>,
}

#[derive(Deserialize)]
struct Risk {
    id: String,
    domains: BTreeSet<String>,
}

impl Plan {
    fn from_record(record: Value) -> Self {
        validate(&record).unwrap();
        serde_json::from_value(record["spec"].clone()).unwrap()
    }

    fn inventory(&self) -> Option<Vec<&BTreeSet<String>>> {
        if !self.complete? {
            return None;
        }
        let risks = self.risks.as_ref()?;
        self.members
            .iter()
            .map(|id| risks.iter().find(|r| &r.id == id).map(|r| &r.domains))
            .collect()
    }

    fn survivors(&self) -> Option<usize> {
        let failed = self.failed.as_ref()?;
        Some(
            self.inventory()?
                .into_iter()
                .filter(|domains| domains.is_disjoint(failed))
                .count(),
        )
    }

    fn diversity(&self, category: &str) -> Decision {
        let Some(risks) = self.inventory().filter(|items| items.len() >= 2) else {
            return Unknown;
        };
        let mut result = Pass;
        let mut seen = BTreeSet::new();
        for domains in risks {
            let mut known = false;
            for domain in domains {
                if let Some((kind, name)) = domain.split_once(':')
                    && kind == category
                    && !name.is_empty()
                {
                    if !seen.insert(name) {
                        return Fail;
                    }
                    known = true;
                }
            }
            if !known {
                result = Unknown;
            }
        }
        result
    }
}

#[test]
fn diversity_and_survivors_require_independent_evidence() {
    let good = Plan::from_record(example("failure-domain"));
    let mut shared = example("failure-domain");
    for risk in shared["spec"]["risks"].as_array_mut().unwrap() {
        risk["domains"] = json!(["duct:west"]);
    }
    let outage = Plan::from_record(shared.clone());
    assert!(good.survivors().unwrap() >= good.min_survivors);
    assert!(outage.survivors().unwrap() < outage.min_survivors);
    shared["spec"]["failed"] = json!([]);
    let steady = Plan::from_record(shared);
    assert_eq!(steady.survivors(), Some(2));
    assert_eq!(steady.diversity("duct"), Fail);
    assert_eq!(good.diversity("duct"), Pass);
    assert_eq!(good.diversity("power"), Unknown);

    for field in ["complete", "risks", "failed"] {
        let mut row = example("failure-domain");
        row["spec"].as_object_mut().unwrap().remove(field);
        let plan = Plan::from_record(row);
        assert_eq!(plan.survivors(), None, "{field}");
        assert_eq!(
            plan.diversity("duct"),
            if field == "failed" { Pass } else { Unknown }
        );
    }
    let single = example("failure-domain")["spec"]["risks"][0].clone();
    for delta in [
        json!({"complete":false}),
        json!({"risks":[]}),
        json!({"risks":[single]}),
    ] {
        let plan = Plan::from_record(trial("failure-domain", delta));
        assert_eq!(plan.survivors(), None);
        assert_eq!(plan.diversity("duct"), Unknown);
    }
}
