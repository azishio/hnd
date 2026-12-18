//! Resolved L2 topology. Each cable appears once; exports are aliases, never hops.
//! IDs include the full module instance path and network, even for reused templates.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// `/module/path:network:node`
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct NodeId(pub String);

/// `/module/path:network:node.port` or a private boundary's export ID.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct PortId(pub String);

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for PortId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// IEEE 802.1Q usable VLAN ID. A VID is local to a bridge.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16")]
pub struct Vid(u16);

impl TryFrom<u16> for Vid {
    type Error = anyhow::Error;

    fn try_from(value: u16) -> Result<Self> {
        ensure!((1..=4094).contains(&value), "invalid VID {value}");
        Ok(Self(value))
    }
}

impl fmt::Display for Vid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum PortMode {
    Host,
    Access(Vid),
    Trunk(BTreeSet<Vid>),
    /// The contract is visible but the terminating port is private.
    Opaque,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Port {
    pub node: NodeId,
    pub mode: PortMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServicePair {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Link {
    pub from: PortId,
    pub to: PortId,
    /// Each side’s public binding ID, if this cable crosses module boundaries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<[String; 2]>,
    /// Declared service intent does not restrict the wire's actual tag set.
    pub services: BTreeMap<String, ServicePair>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Binding {
    /// Declarations retained alongside resolved paths for the v0.5 record view.
    pub network: String,
    pub endpoint: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub vlans: BTreeMap<String, String>,
    pub trace: Vec<String>,
    pub aliases: BTreeMap<String, String>,
    pub promised: BTreeMap<String, Vid>,
    /// Outer None: private implementation. Inner None: known missing service tag.
    pub actual: Option<BTreeMap<String, Option<Vid>>>,
}

mod diagnostic;
pub use diagnostic::{Diagnostic, Finding, Level};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Pass,
    Unknown,
    Fail,
}

impl Decision {
    /// A confirmed violation always survives missing evidence elsewhere.
    pub fn combine(self, other: Self) -> Self {
        use Decision::*;
        match (self, other) {
            (Fail, _) | (_, Fail) => Fail,
            (Unknown, _) | (_, Unknown) => Unknown,
            _ => Pass,
        }
    }

    pub fn exit_code(self) -> u8 {
        match self {
            Self::Pass => 0,
            Self::Fail => 1,
            Self::Unknown => 2,
        }
    }
}

/// Sorted maps provide reproducible reports independent of the source's key order.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Topology {
    pub(crate) ports: BTreeMap<PortId, Port>,
    pub(crate) links: BTreeMap<String, Link>,
    pub(crate) bindings: BTreeMap<String, Binding>,
    pub(crate) findings: Vec<Finding>,
}

impl Topology {
    pub fn ports(&self) -> &BTreeMap<PortId, Port> {
        &self.ports
    }

    pub fn links(&self) -> &BTreeMap<String, Link> {
        &self.links
    }

    pub fn bindings(&self) -> &BTreeMap<String, Binding> {
        &self.bindings
    }

    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    pub fn decision(&self) -> Decision {
        self.findings.iter().fold(Decision::Pass, |d, f| {
            d.combine(match f.level {
                Level::Warning => Decision::Pass,
                Level::Unknown => Decision::Unknown,
                Level::Fail => Decision::Fail,
            })
        })
    }
}
