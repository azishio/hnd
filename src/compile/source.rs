//! Concrete v0.5 syntax. Alias and VLAN names exist only before lowering.
use crate::ir::{ServicePair, Vid};
use anyhow::{Result, ensure};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::BTreeMap;
use std::net::Ipv4Addr;

pub(super) type Names<T> = BTreeMap<String, T>;

// Optional fields may be absent, but explicit null would erase information.
fn present<'de, D, T>(decoder: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(decoder).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Design {
    pub version: String,
    pub templates: Names<Module>,
    pub root: Module,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lab {
    version: String,
    networks: Names<Network>,
    #[serde(default, deserialize_with = "present")]
    profiles: Option<Profiles>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profiles {
    lab: Profile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    hosts: Names<Host>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Host {
    address: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Module {
    #[serde(default)]
    pub modules: Names<Child>,
    pub networks: Names<Network>,
    #[serde(default)]
    pub exports: Names<Export>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Child {
    Body(Module),
    Template(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Network {
    pub layer: String,
    pub technology: String,
    #[serde(default)]
    pub vlans: Names<Vlan>,
    #[serde(default)]
    pub nodes: Names<Node>,
    #[serde(default)]
    pub links: Names<Connection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Vlan {
    pub vid: Vid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Node {
    pub ports: Names<Interface>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Interface {
    #[serde(default, deserialize_with = "present")]
    pub sw: Option<Switching>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Switching {
    Access(String),
    Trunk(Trunk<String>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Trunk<T> {
    pub tagged: Vec<T>,
    // Tagged-only profile. A native VID is unsupported; null is required.
    #[serde(rename = "native")]
    _native: (),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Export {
    pub network: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub endpoint: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub services: Option<Names<Binding>>,
    pub contract: Contract,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Binding {
    Vlan(String),
    Service(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Contract {
    pub trunk: Trunk<Vid>,
    pub services: Names<Vlan>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Connection {
    pub from: String,
    pub to: String,
    pub direction: String,
    #[serde(default, deserialize_with = "present")]
    pub services: Option<Names<ServicePair>>,
}

// Source IDs become components in /module:network:node.port paths. Reserving
// all delimiters before expansion makes those paths unambiguous.
fn check_keys(value: &Value) -> Result<()> {
    if let Value::Object(fields) = value {
        for (key, value) in fields {
            ensure!(
                key.starts_with(|c: char| c.is_ascii_alphabetic())
                    && key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
                "invalid identifier {key:?}"
            );
            // serde structs also accept positional arrays; v0.5 has only tag lists.
            if let Value::Array(items) = value {
                ensure!(
                    key == "tagged"
                        && fields.get("native").is_some_and(Value::is_null)
                        && items.iter().all(|i| i.is_string() || i.is_u64()),
                    "unexpected list at {key}"
                );
            }
            check_keys(value)?;
        }
    }
    Ok(())
}

impl Design {
    pub fn parse(value: Value) -> Result<Self> {
        ensure!(value.is_object(), "expected topology object");
        check_keys(&value)?;
        let design: Self = if value.get("root").is_some() {
            serde_json::from_value(value)?
        } else {
            let Lab {
                version,
                networks,
                profiles,
            } = serde_json::from_value(value)?;
            // Profiles are optional metadata. They never supply L2 connectivity.
            if let Some(profile) = profiles {
                for (id, host) in profile.lab.hosts {
                    let refs = networks
                        .values()
                        .filter_map(|n| n.nodes.get(&id))
                        .filter(|n| n.ports.values().any(|p| p.sw.is_none()))
                        .count();
                    ensure!(refs == 1, "unknown or ambiguous profile host {id}");
                    let valid = host
                        .address
                        .split_once('/')
                        .is_some_and(|(address, prefix)| {
                            address.parse::<Ipv4Addr>().is_ok()
                                && prefix.parse::<u8>().is_ok_and(|n| n <= 32)
                        });
                    ensure!(valid, "invalid IPv4 CIDR for {id}");
                }
            }
            Design {
                version,
                templates: Names::new(),
                root: Module {
                    networks,
                    ..Module::default()
                },
            }
        };
        ensure!(design.version == "0.5", "expected HND 0.5");
        Ok(design)
    }
}
