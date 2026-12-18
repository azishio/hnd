//! Project the resolved IR onto the v0.5 normalized-record interchange format.
//! No evaluation or source-file reads occur here.
use crate::ir::{Binding, Finding, Topology};
use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

// The original record stream is a postorder traversal. Order sibling modules
// by name, then emit this module's links (network, ID), then its exports.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Part<'a> {
    Module(&'a str),
    Link(&'a str, &'a str),
    Export(&'a str),
}

fn position<'a>(module: &'a str, item: Part<'a>) -> Vec<Part<'a>> {
    module
        .split('/')
        .filter(|s| !s.is_empty())
        .map(Part::Module)
        .chain([item])
        .collect()
}

fn endpoint(key: &str) -> Result<String> {
    let (module, id) = key.rsplit_once(":export:").context("malformed export ID")?;
    let (_, name) = module.rsplit_once('/').context("missing module path")?;
    Ok(format!("@{name}.{id}"))
}

fn responsibility(scope: &str, id: &str, key: &str, binding: &Binding) -> Value {
    let services: Vec<_> = binding
        .promised
        .iter()
        .map(|(name, vid)| {
            let mut item = json!({"id":name,"vid":vid});
            if let Some(vlan) = binding.vlans.get(name) {
                item["vlan"] = json!(vlan);
            }
            item
        })
        .collect();
    let tags: BTreeSet<_> = binding.promised.values().collect();
    json!({
        "kind":"responsibility", "scope":scope, "id":id,
        "spec":{
            "network":binding.network,
            "endpoint":binding.endpoint.as_deref().unwrap_or(key),
            "bindings":services, "requiresTags":tags
        }
    })
}

fn finding(input: &Finding) -> Result<Value> {
    let diagnostic = serde_json::to_value(&input.diagnostic)?;
    let mut fields = Map::from_iter([
        ("level".into(), json!(input.level)),
        ("code".into(), diagnostic["code"].clone()),
        ("subject".into(), json!(input.subject)),
    ]);
    let detail = diagnostic["detail"]
        .as_object()
        .context("missing diagnostic detail")?;
    fields.extend(detail.clone());
    Ok(Value::Object(fields))
}

pub fn expand(topology: &Topology) -> Result<Value> {
    let mut records = BTreeMap::new();
    let mut bindings = Map::new();
    let mut links = Map::new();

    for (key, binding) in topology.bindings() {
        let (scope, id) = key.rsplit_once(":export:").context("malformed export ID")?;
        records.insert(
            position(scope, Part::Export(id)),
            responsibility(scope, id, key, binding),
        );
        bindings.insert(
            key.clone(),
            json!({
                "trace":binding.trace, "aliases":binding.aliases,
                "promised":binding.promised, "actual":binding.actual,
            }),
        );
    }

    for (key, link) in topology.links() {
        let (scope, id) = key.rsplit_once(":link:").context("malformed link ID")?;
        let (module, network) = scope.rsplit_once(':').context("missing network scope")?;
        let (from, to) = match &link.via {
            Some([a, b]) => (endpoint(a)?, endpoint(b)?),
            None => {
                let prefix = format!("{scope}:");
                let local = |port: &str| {
                    port.strip_prefix(&prefix)
                        .map(str::to_owned)
                        .context("non-local endpoint")
                };
                (local(&link.from.0)?, local(&link.to.0)?)
            }
        };
        let services: Vec<_> = link
            .services
            .iter()
            .map(|(name, pair)| json!({"id":name, "from":pair.from, "to":pair.to}))
            .collect();
        records.insert(
            position(module, Part::Link(network, id)),
            json!({
                "kind":"topology","scope":scope,"id":id,
                "spec":{
                    "layer":"l2","kind":"ethernet","from":from,"to":to,
                    "direction":"both","services":services
                }
            }),
        );
        links.insert(key.clone(), json!([link.from, link.to]));
    }

    let findings = topology
        .findings()
        .iter()
        .map(finding)
        .collect::<Result<Vec<_>>>()?;
    let has_records = !records.is_empty();
    let records = Value::Array(records.into_values().collect());
    if has_records {
        crate::model::validate(&records)?;
    }
    Ok(Value::Object(Map::from_iter([
        ("records".into(), records),
        ("bindings".into(), Value::Object(bindings)),
        ("links".into(), Value::Object(links)),
        ("findings".into(), Value::Array(findings)),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::compile;

    fn topology(cue: &str) -> Value {
        serde_json::from_str(cue.split_once("topology:").unwrap().1).unwrap()
    }

    #[test]
    fn exact_v05_projection_on_both_revisions() {
        for (cue, expected) in [
            (
                include_str!("../hierarchy/before.cue"),
                include_str!("../results/parent-before.json"),
            ),
            (
                include_str!("../hierarchy/after.cue"),
                include_str!("../results/parent-after.json"),
            ),
        ] {
            let result = expand(&compile(topology(cue)).unwrap()).unwrap();
            assert_eq!(
                serde_json::to_string_pretty(&result).unwrap(),
                expected.trim_end()
            );
        }
    }

    #[test]
    fn hidden_implementation_retains_contract_without_inventing_vlan_names() {
        let mut doc = topology(include_str!("../hierarchy/before.cue"));
        let area = &mut doc["root"]["modules"]["areaA"]["body"];
        area.as_object_mut().unwrap().remove("modules");
        let export = &mut area["exports"]["uplink"];
        export.as_object_mut().unwrap().remove("services");
        export["endpoint"] = Value::Null;
        let result = expand(&compile(doc).unwrap()).unwrap();
        let spec = &result["records"][0]["spec"];
        assert_eq!(spec["endpoint"], "/areaA:export:uplink");
        assert_eq!(spec["network"], "lan");
        assert_eq!(spec["bindings"], json!([{"id":"management", "vid":120}]));
        assert_eq!(
            result["findings"][0],
            json!({
                "level":"unknown", "code":"private", "subject":"/areaA:export:uplink"
            })
        );
    }

    #[test]
    fn local_links_retain_relative_names() {
        let doc = topology(include_str!("../lab/before.cue"));
        let result = expand(&compile(doc).unwrap()).unwrap();
        let spec = &result["records"][0]["spec"];
        assert_eq!(spec["from"], "leaf.eth1");
        assert_eq!(spec["to"], "h1.eth1");
        assert_eq!(spec["services"], json!([]));
    }
}
