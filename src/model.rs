//! HND v0.5 normalized records. Each record has its own scope. Validation does
//! not imply that references resolve or the records describe one topology.
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use anyhow::{Context, Result, anyhow, ensure};
use jsonschema::{Validator, draft202012};
use serde_json::Value;

// The schema's oneOf selects a distinct constant kind per branch. Compile
// those branches once so an error points at the actual field that failed.
static VALIDATORS: LazyLock<Result<HashMap<String, Validator>>> = LazyLock::new(|| {
    let schema: Value = serde_json::from_str(include_str!("../model/record.schema.json"))?;
    schema["$defs"]
        .as_object()
        .context("missing record definitions")?
        .iter()
        .map(|(kind, shape)| {
            let validator = draft202012::new(shape).map_err(|err| anyhow!("{kind}: {err}"))?;
            Ok((kind.clone(), validator))
        })
        .collect()
});

/// Validate one record or a non-empty list and return the record count.
pub fn validate(value: &Value) -> Result<usize> {
    let records = match value {
        Value::Array(records) => records.as_slice(),
        record => std::slice::from_ref(record),
    };
    ensure!(!records.is_empty(), "expected at least one record");
    let validators = VALIDATORS
        .as_ref()
        .map_err(|err| anyhow!("record schema: {err}"))?;
    let mut seen = HashSet::new();
    for (index, record) in records.iter().enumerate() {
        let kind = &record["kind"];
        let validator = kind
            .as_str()
            .and_then(|k| validators.get(k))
            .with_context(|| format!("records[{index}]: unknown or missing kind {kind}"))?;
        validator
            .validate(record)
            .map_err(|err| anyhow!("records[{index}] {kind} at ${}: {err}", err.instance_path()))?;
        let key = (&record["scope"], kind, &record["id"]);
        ensure!(
            seen.insert(key),
            "records[{index}]: duplicate (scope, kind, id) {key:?}"
        );
        let spec = &record["spec"];
        unique_ids(spec).map_err(|err| anyhow!("records[{index}] {kind}: {err}"))?;
        if kind == "responsibility" {
            validate_tags(spec).map_err(|err| anyhow!("records[{index}] {kind}: {err}"))?;
        }
    }
    Ok(records.len())
}

// uniqueItems compares entire objects. An ID must also be unique when the
// other fields differ, independently for each nested list in the spec.
fn unique_ids(value: &Value) -> Result<()> {
    match value {
        Value::Array(items) => {
            let mut ids = HashSet::new();
            for item in items {
                if let Some(id) = item.get("id") {
                    ensure!(ids.insert(id), "duplicate member id {id}");
                }
                unique_ids(item)?;
            }
        }
        Value::Object(fields) => {
            for child in fields.values() {
                unique_ids(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn validate_tags(spec: &Value) -> Result<()> {
    // The schema restricts VIDs to integers 1..4094. Normalize JSON numeric
    // representations so 120 and 120.0 cannot name different tags.
    let vid = |value: &Value| value.as_f64().map(|n| n as u16).context("expected VLAN ID");
    let mut tags = HashSet::new();
    for binding in spec["bindings"].as_array().context("missing bindings")? {
        let tag = vid(&binding["vid"])?;
        ensure!(tags.insert(tag), "duplicate binding for VID {tag}");
    }
    if let Some(required) = spec["requiresTags"].as_array() {
        for value in required {
            tags.remove(&vid(value)?);
        }
        ensure!(tags.is_empty(), "bound VID missing from requiresTags");
    }
    Ok(())
}
