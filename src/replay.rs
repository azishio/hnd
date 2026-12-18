//! Validate a measurement against the generated lab and replay one-way delivery.
//! A ping reply is a control signal. Only forward echo requests prove delivery.
mod audit;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use chrono::DateTime;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::lab::{AccessLab, HOSTS, PORTS};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
    LinuxNetns,
    Containerlab,
}

impl Backend {
    fn parse(report: &Value) -> Result<Self> {
        match text(report, "backend")? {
            "linux-netns" => Ok(Self::LinuxNetns),
            "containerlab" => Ok(Self::Containerlab),
            _ => anyhow::bail!("unsupported backend"),
        }
    }
}

/// Metadata common to both runs. Do not combine different experiments.
pub fn experiment(before: &Value, after: &Value) -> Result<Value> {
    let extra = match Backend::parse(before)? {
        Backend::LinuxNetns => ["tools", "collectorSha256"],
        Backend::Containerlab => ["imageId", "containerlabVersion"],
    };
    let mut result = json!({});
    for key in ["backend", "mode", "collectorVersion", "runId", "kernel"]
        .into_iter()
        .chain(extra)
    {
        ensure!(
            !before[key].is_null() && before[key] == after[key],
            "incompatible measurements: {key}"
        );
        result[key] = before[key].clone();
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Probe<'a> {
    from: &'a str,
    to: &'a str,
    direct: bool,
    reply: bool,
    ingress_delta: u64,
    echo_in: u64,
    echo_out: u64,
    icmp_id: u16,
}

impl Probe<'_> {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.from != self.to && HOSTS.contains(&self.from) && HOSTS.contains(&self.to),
            "unexpected direction"
        );
        ensure!(self.direct, "bad route or ping evidence");
        ensure!(
            self.ingress_delta > 0
                && self.ingress_delta >= self.echo_in
                && self.echo_in <= 1
                && self.echo_out <= self.echo_in,
            "invalid counters"
        );
        ensure!(
            !self.reply || self.echo_out == 1,
            "reply without observed echo"
        );
        ensure!(self.icmp_id > 0, "bad ICMP id");
        Ok(())
    }

    fn observation(&self, lab: &AccessLab, controls_ok: bool) -> Result<Value> {
        let mut result = json!({
            "delivered": null, "reply": self.reply, "basis": "echo-request",
            "echoIn": self.echo_in, "echoOut": self.echo_out, "ingressDelta": self.ingress_delta
        });
        if self.echo_in == 0 {
            result["reason"] = json!("no-echo-at-ingress");
        } else if self.echo_out == 1 {
            result["delivered"] = json!(true);
        } else if lab.same_vlan(self.from, self.to)? {
            result["reason"] = json!("same-vlan-loss");
        } else if !controls_ok {
            result["reason"] = json!("positive-control-failed");
        } else {
            result["delivered"] = json!(false);
        }
        Ok(result)
    }
}

/// Replay each ordered host pair once. A negative result requires two healthy
/// reference probes, while observed delivery survives a failed return path.
pub(crate) fn replay(
    case: &str,
    report: &Value,
    lab: &AccessLab,
    pin: &str,
) -> Result<BTreeMap<(String, String), Value>> {
    let backend = validate_run(case, report, lab, pin)?;
    let rows = report["probes"].as_array().context("missing probes")?;
    ensure!(rows.len() == 6, "need six directions");
    let mut probes = BTreeMap::new();
    for row in rows {
        ensure!(row.is_object(), "expected probe object");
        let probe = Probe::deserialize(row).context("invalid probe")?;
        probe.validate()?;
        if backend == Backend::LinuxNetns {
            audit::check_probe(row, &probe, lab)?;
        }
        ensure!(
            probes.insert((probe.from, probe.to), probe).is_none(),
            "duplicate direction"
        );
    }
    let controls_ok = probes[&("h1", "h2")].reply && probes[&("h2", "h1")].reply;
    probes
        .into_iter()
        .map(|((a, b), probe)| {
            Ok((
                (a.to_owned(), b.to_owned()),
                probe.observation(lab, controls_ok)?,
            ))
        })
        .collect()
}

fn text<'a>(object: &'a Value, key: &str) -> Result<&'a str> {
    object[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("missing {key}"))
}

fn validate_run(case: &str, report: &Value, lab: &AccessLab, pin: &str) -> Result<Backend> {
    ensure!(
        report["case"] == case && report["modelSha256"] == lab.model_sha256,
        "unexpected revision"
    );
    ensure!(
        report["checksSha256"] == pin,
        "different baseline for measurement"
    );
    ensure!(
        matches!(report["mode"].as_str(), Some("static" | "dynamic")),
        "unsupported neighbor mode"
    );
    ensure!(
        report["version"] == "0.5" && report["collectorVersion"] == "0.5",
        "unsupported evidence version"
    );
    text(report, "runId")?;
    text(report, "kernel")?;
    let stamp = text(report, "observedAt")?;
    let observed = DateTime::parse_from_rfc3339(stamp)?;
    ensure!(
        stamp.contains('T') && observed.offset().local_minus_utc() == 0,
        "UTC timestamp required"
    );
    for key in ["healthBefore", "healthAfter", "captureComplete"] {
        ensure!(report[key] == true, "incomplete: {key}");
    }
    for key in ["bridgeVlans", "bridgeVlansAfter"] {
        check_vlans(&report[key], lab)?;
    }
    let backend = Backend::parse(report)?;
    match backend {
        Backend::LinuxNetns => audit::check_run(report, lab, observed)?,
        Backend::Containerlab => {
            let digest = text(report, "imageId")?
                .strip_prefix("sha256:")
                .context("image digest required")?;
            ensure!(
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
                    && matches!(
                        report["containerlabVersion"].as_str(),
                        Some("0.83.0" | "v0.83.0")
                    ),
                "image/version mismatch"
            );
        }
    }
    Ok(backend)
}

fn check_vlans(rows: &Value, lab: &AccessLab) -> Result<()> {
    let mut seen = BTreeSet::new();
    for row in rows.as_array().context("bridgeVlans must be a list")? {
        let port = text(row, "ifname")?;
        ensure!(
            (port == "br0" || PORTS.contains(&port)) && seen.insert(port),
            "invalid or duplicate bridge port"
        );
        let entries = row["vlans"].as_array().context("expected VLAN list")?;
        if port == "br0" {
            ensure!(entries.is_empty(), "unexpected bridge self membership");
            continue;
        }
        let [entry] = entries.as_slice() else {
            anyhow::bail!("{port} must have one VLAN")
        };
        ensure!(
            entry["vlan"] == json!(lab.access_vids[port]),
            "{port} PVID mismatch"
        );
        ensure!(
            entry["flags"] == json!(["PVID", "Egress Untagged"])
                || entry["flags"] == json!(["Egress Untagged", "PVID"]),
            "{port} incorrect VLAN flags"
        );
        ensure!(
            entry.get("vlanEnd").is_none() && entry.get("vlan_end").is_none(),
            "VID ranges unsupported"
        );
    }
    ensure!(
        PORTS.iter().all(|p| seen.contains(p)),
        "missing bridge port"
    );
    Ok(())
}
