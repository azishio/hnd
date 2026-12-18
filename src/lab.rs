//! Linux access-bridge backend. Constrain the expanded IR to the topology the
//! measurement collector understands, then emit a bundle without deploying it.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs::{self, File},
    io::Write as _,
    net::Ipv4Addr,
    path::Path,
};

use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::{
    compile::compile,
    ir::{PortId, PortMode, Topology, Vid},
};

pub(crate) const HOSTS: [&str; 3] = ["h1", "h2", "h3"];
pub(crate) const PORTS: [&str; 3] = ["eth1", "eth2", "eth3"];
pub(crate) const NODES: [&str; 4] = ["leaf", "h1", "h2", "h3"];
const LINKS: [&str; 3] = ["l1", "l2", "l3"];

/// Validated lab profile shared by build, comparison and evidence replay.
pub(crate) struct AccessLab {
    pub(crate) model_sha256: String,
    pub(crate) access_vids: BTreeMap<&'static str, Vid>,
    pub(crate) addresses: BTreeMap<&'static str, Ipv4Addr>,
    pub(crate) links: BTreeMap<&'static str, AccessLink>,
}

#[derive(PartialEq, Eq)]
pub(crate) struct AccessLink {
    host: &'static str,
    port: &'static str,
}

impl AccessLink {
    pub(crate) fn endpoints(&self) -> [String; 2] {
        [format!("leaf:{}", self.port), format!("{}:eth1", self.host)]
    }
}

fn exact(obj: &Value, names: &[&str]) -> Result<()> {
    ensure!(
        obj.as_object().is_some_and(
            |m| m.len() == names.len() && names.iter().all(|name| m.contains_key(*name))
        ),
        "expected lab fields {names:?}"
    );
    Ok(())
}

impl AccessLab {
    pub(crate) fn from_design(data: &Value, ir: &Topology) -> Result<Self> {
        // Never project a larger network onto the fixture by dropping fields.
        exact(&data["networks"], &["lan"])?;
        let lan = &data["networks"]["lan"];
        exact(&lan["vlans"], &["staff", "guest"])?;
        exact(&lan["nodes"], &NODES)?;
        exact(&lan["nodes"]["leaf"]["ports"], &PORTS)?;
        exact(&lan["links"], &LINKS)?;
        let hosts = &data["profiles"]["lab"]["hosts"];
        exact(hosts, &HOSTS)?;

        let mut addresses = BTreeMap::new();
        let mut unique = BTreeSet::new();
        let mut host_ports = BTreeMap::new();
        for host in HOSTS {
            let id = PortId(format!("/:lan:{host}.eth1"));
            ensure!(
                ir.ports()
                    .get(&id)
                    .is_some_and(|p| p.mode == PortMode::Host),
                "expected {host}.eth1 as the only host port"
            );
            let ip: Ipv4Addr = hosts[host]["address"]
                .as_str()
                .and_then(|cidr| cidr.strip_suffix("/24"))
                .context("expected IPv4 address with /24 prefix")?
                .parse()?;
            ensure!(
                matches!(ip.octets(), [192, 0, 2, 1..=254]) && unique.insert(ip),
                "invalid or duplicate lab address: {ip}"
            );
            addresses.insert(host, ip);
            host_ports.insert(id, host);
        }

        let mut access_vids = BTreeMap::new();
        let mut switch_ports = BTreeMap::new();
        for port in PORTS {
            let id = PortId(format!("/:lan:leaf.{port}"));
            let mode = &ir.ports().get(&id).context("missing switch port")?.mode;
            let PortMode::Access(vid) = mode else {
                anyhow::bail!("expected access VLAN on {id}");
            };
            access_vids.insert(port, *vid);
            switch_ports.insert(id, port);
        }

        // The compiler has enforced single-use ports, so three host/access
        // cables account for every port. Either endpoint order is valid.
        let mut links = BTreeMap::new();
        for name in LINKS {
            exact(&lan["links"][name], &["from", "to", "direction"])?;
            let link = ir
                .links()
                .get(&format!("/:lan:link:{name}"))
                .context("missing cable")?;
            let (port, host) = [(&link.from, &link.to), (&link.to, &link.from)]
                .into_iter()
                .find_map(|(leaf, pc)| Some((*switch_ports.get(leaf)?, *host_ports.get(pc)?)))
                .context("expected cable from switch to host")?;
            links.insert(name, AccessLink { host, port });
        }

        Ok(Self {
            model_sha256: format!("{:x}", Sha256::digest(pretty(data)?)),
            access_vids,
            addresses,
            links,
        })
    }

    // Keep one source of truth for link endpoints and the host-to-port map.
    pub(crate) fn switch_port(&self, host: &str) -> Result<&'static str> {
        self.links
            .values()
            .find(|link| link.host == host)
            .map(|link| link.port)
            .with_context(|| format!("unknown host {host}"))
    }

    pub(crate) fn same_vlan(&self, a: &str, b: &str) -> Result<bool> {
        Ok(self.access_vids[self.switch_port(a)?] == self.access_vids[self.switch_port(b)?])
    }

    pub(crate) fn cidr(&self, host: &str) -> String {
        format!("{}/24", self.addresses[host])
    }

    pub(crate) fn init(&self, node: &str) -> Result<String> {
        let mut script = String::from("#!/bin/sh\nset -eu\nrm -f /run/hnd-ready\n");
        if node == "leaf" {
            writeln!(
                script,
                "ip link add br0 type bridge vlan_filtering 1 vlan_default_pvid 0 stp_state 0"
            )?;
            writeln!(script, "ip link set dev br0 up")?;
            for (port, vid) in &self.access_vids {
                writeln!(script, "ip link set dev {port} master br0")?;
                writeln!(script, "bridge vlan add dev {port} vid {vid} pvid untagged")?;
                writeln!(script, "ip link set dev {port} up")?;
            }
        } else {
            let ip = self.cidr(node);
            writeln!(script, "ip link set dev eth1 up")?;
            writeln!(script, "ip -4 addr add {ip} dev eth1")?;
        }
        writeln!(script, "touch /run/hnd-ready")?;
        Ok(script)
    }
}

// v0.5 evidence hashes the pretty JSON topology in source key order, including
// a trailing LF. This is intentionally distinct from the CUE source digest.
fn pretty(value: &Value) -> Result<String> {
    Ok(serde_json::to_string_pretty(value)? + "\n")
}

/// Materialize the lab profile as a containerlab topology and support files.
pub fn render(case: &str, data: &Value) -> Result<BTreeMap<String, String>> {
    ensure!(matches!(case, "before" | "after"), "unknown lab case");
    let model = AccessLab::from_design(data, &compile(data.clone())?)?;
    let name = format!("hnd05-{case}");
    let mut files = BTreeMap::new();
    let mut nodes = Map::new();
    let mut containers = Map::new();
    for node in NODES {
        files.insert(format!("init/{node}.sh"), model.init(node)?);
        containers.insert(node.into(), json!(format!("clab-{name}-{node}")));
        nodes.insert(
            node.into(),
            json!({
                "kind":"linux", "image":"hnd-lab:0.5", "image-pull-policy":"Never",
                "network-mode":"none", "binds":[format!("./init/{node}.sh:/hnd-init.sh:ro")],
                "exec":["sh /hnd-init.sh"]
            }),
        );
    }
    let addresses: BTreeMap<_, _> = HOSTS
        .into_iter()
        .map(|host| (host, model.cidr(host)))
        .collect();
    let mut endpoints = BTreeMap::new();
    // In v0.5 switchPort follows link ID order even when hosts are permuted.
    let mut switch_port = Map::new();
    for (id, link) in &model.links {
        endpoints.insert(id, link.endpoints());
        switch_port.insert(link.host.into(), json!(link.port));
    }
    let links: Vec<_> = endpoints
        .values()
        .map(|ends| json!({"endpoints":ends}))
        .collect();
    // JSON flow syntax is valid YAML and keeps the output reproducible.
    let topology = json!({
        "name":name, "mgmt":{"skip-when-unused":true},
        "topology":{"nodes":nodes, "links":links}
    });
    let mapping = json!({
        "case":case, "network":"lan",
        "modelSha256":model.model_sha256,
        "containers":containers, "addresses":addresses,
        "links":endpoints, "accessVids":model.access_vids, "switchPort":switch_port
    });
    let coverage = json!({
        "backend":"linux-bridge-access-v2", "lab":name,
        "realized":["point-to-point veth","Linux bridge VLAN filtering","IPv4 host addresses"],
        "probes":["interface readiness","PVID/untagged status","ICMPv4 echo request per direction, including unrequested pairs"],
        "notCovered":["vendor ASIC","IPSG","PACL","PVLAN","BGP","IPv6","L3 forwarding"],
        "unsupportedInput":"reject","runtime":"not_run_by_build"
    });
    files.insert("lab.clab.yml".into(), pretty(&topology)?);
    files.insert("mapping.json".into(), pretty(&mapping)?);
    files.insert("coverage.json".into(), pretty(&coverage)?);
    Ok(files)
}

/// Validate and render the whole revision before creating a fresh destination.
pub fn build(case: &str, data: &Value, out: &Path) -> Result<Value> {
    let files = render(case, data)?;
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(out).with_context(|| format!("create new lab directory {}", out.display()))?;
    fs::create_dir(out.join("init"))?;
    for (name, contents) in &files {
        File::create_new(out.join(name))?.write_all(contents.as_bytes())?;
    }
    Ok(json!({"case":case, "out":out.to_string_lossy(), "files":files.keys().collect::<Vec<_>>() }))
}
