//! Cross-check linux-netns summaries with original frame and interface evidence.
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, FixedOffset};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Probe, text};
use crate::lab::{AccessLab, HOSTS, NODES, PORTS};

// SHA-256 of measurement/collect.py at 0060019, the collector used for the
// archived v0.5 reports. Replaying them does not require the retired runtime.
const COLLECTOR_SHA256: &str = "ed86ca2d9ce3d0e2bd696a28ea56291165b7cc65ad7cf428e7f7c7ee8d2329d6";

fn number(object: &Value, key: &str) -> Result<u64> {
    object[key]
        .as_u64()
        .with_context(|| format!("invalid {key}"))
}

fn contains(flags: &Value, flag: &str) -> bool {
    flags
        .as_array()
        .is_some_and(|items| items.iter().any(|s| s == flag))
}

pub(super) fn check_run(
    report: &Value,
    lab: &AccessLab,
    start: DateTime<FixedOffset>,
) -> Result<()> {
    let end = DateTime::parse_from_rfc3339(text(report, "finishedAt")?)?;
    ensure!(
        end >= start && end.offset() == start.offset(),
        "invalid time range"
    );
    ensure!(
        report["collectorSha256"] == COLLECTOR_SHA256,
        "collector mismatch"
    );
    for node in NODES {
        let script = lab.init(node)?;
        ensure!(
            report["initSha256"][node] == format!("{:x}", Sha256::digest(script)),
            "init hash mismatch: {node}"
        );
    }
    let interfaces = &report["interfacesBefore"];
    ensure!(
        *interfaces == report["interfacesAfter"],
        "interfaces changed"
    );
    let leaf = &interfaces["leaf"];
    ensure!(leaf["vlanFiltering"] == 1, "filtering off");
    for host in HOSTS {
        let sw = &leaf[lab.switch_port(host)?];
        let nic = &interfaces[host]["eth1"];
        ensure!(
            interfaces[host]["ipv4"] == json!([lab.cidr(host)]) && sw["master"] == "br0",
            "interface mismatch"
        );
        for device in [nic, &leaf["br0"], sw] {
            ensure!(
                contains(&device["flags"], "UP") && contains(&device["flags"], "LOWER_UP"),
                "interface down"
            );
        }
        ensure!(
            number(nic, "link_index")? == number(sw, "ifindex")?
                && number(nic, "ifindex")? == number(sw, "link_index")?,
            "wrong veth"
        );
        let neighbours = report["neighboursBefore"][host]
            .as_array()
            .context("missing neighbors")?;
        if report["mode"] == "dynamic" {
            ensure!(neighbours.is_empty(), "stale neighbor");
            continue;
        }
        for other in HOSTS.into_iter().filter(|h| *h != host) {
            let address = lab.addresses[other].to_string();
            let mut matches = neighbours
                .iter()
                .filter(|n| n["dst"] == address && n["dev"] == "eth1");
            let entry = matches.next().context("missing static neighbor")?;
            ensure!(
                matches.next().is_none()
                    && entry["lladdr"] == text(&interfaces[other]["eth1"], "address")?
                    && contains(&entry["state"], "PERMANENT"),
                "bad static neighbor"
            );
        }
    }
    for tool in ["ip", "bridge", "ping", "python"] {
        text(&report["tools"], tool).context("missing tool versions")?;
    }
    Ok(())
}

// The archived collector only recorded ARP and the two ICMP Echo message types.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum FrameKind {
    Arp,
    Echo,
    Reply,
}

#[derive(Deserialize)]
struct Frame<'a> {
    port: &'a str,
    flow: &'a str,
    #[serde(rename = "type")]
    kind: FrameKind,
    src: &'a str,
    dst: &'a str,
    ident: Option<u16>,
    seq: Option<u16>,
}

pub(super) fn check_probe(row: &Value, probe: &Probe<'_>, lab: &AccessLab) -> Result<()> {
    let [src, dst] = [probe.from, probe.to].map(|host| lab.addresses[host].to_string());
    let (ingress, egress) = (lab.switch_port(probe.from)?, lab.switch_port(probe.to)?);
    let route = &row["route"];
    ensure!(
        route["dev"] == "eth1"
            && route["gateway"].is_null()
            && route["prefsrc"] == src
            && route["dst"] == dst,
        "route evidence inconsistent"
    );
    ensure!(
        number(row, "ingressAfter")?.checked_sub(number(row, "ingressBefore")?)
            == Some(probe.ingress_delta),
        "ingress mismatch"
    );
    let summary = format!("1 packets transmitted, {} received", u8::from(probe.reply));
    ensure!(
        number(row, "pingExit")? == u64::from(!probe.reply)
            && text(row, "ping")?.contains(&summary),
        "ping mismatch"
    );
    ensure!(row["icmpSeq"] == 1, "invalid frame log");
    let frames = row["frames"]
        .as_array()
        .context("invalid frame log")?
        .iter()
        .map(|frame| {
            ensure!(frame.is_object(), "expected frame object");
            Frame::deserialize(frame).context("invalid frame")
        })
        .collect::<Result<Vec<_>>>()?;
    let stats = row["captureStatistics"]
        .as_object()
        .context("missing interface capture")?;
    ensure!(stats.len() == PORTS.len(), "missing interface capture");
    for port in PORTS {
        let counts = stats.get(port).context("missing interface capture")?;
        let recorded = frames.iter().filter(|f| f.port == port).count();
        ensure!(
            number(counts, "drops")? == 0 && number(counts, "packets")? >= recorded as u64,
            "capture loss"
        );
    }
    let mut entered = 0;
    let mut left = 0;
    for frame in frames {
        ensure!(
            PORTS.contains(&frame.port) && matches!(frame.flow, "in" | "out"),
            "invalid frame location"
        );
        if matches!(frame.kind, FrameKind::Arp) {
            continue;
        }
        let id = frame.ident.context("missing ICMP id")?;
        let seq = frame.seq.context("missing ICMP sequence")?;
        if matches!(frame.kind, FrameKind::Echo)
            && frame.src == src
            && frame.dst == dst
            && id == probe.icmp_id
            && seq == 1
        {
            if frame.port == ingress && frame.flow == "in" {
                entered += 1;
            }
            if frame.port == egress && frame.flow == "out" {
                left += 1;
            }
        }
    }
    ensure!(
        probe.echo_in == entered && probe.echo_out == left,
        "frame count mismatch"
    );
    Ok(())
}
