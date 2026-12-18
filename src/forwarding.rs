//! Static Ethernet analysis on the expanded topology. An attachment is a host
//! or a single bridge's VLAN. Export names are aliases, never extra hops.
use std::collections::{BTreeMap, BTreeSet, VecDeque, btree_map::Entry};

use serde::Serialize;

use crate::ir::{NodeId, PortMode, Topology, Vid};

/// Evaluate one origin at a time so a single traversal serves every destination.
/// Only known, distinct hosts appear in the result. A missing row is not a denial.
pub trait Reachability {
    fn hosts(&self) -> &BTreeSet<NodeId>;
    fn probe_from(&self, src: &NodeId) -> BTreeMap<NodeId, Evidence>;
}

/// Directional evidence for one probe. Only a positive prediction carries a
/// path. Missing observations must never be interpreted as a negative result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evidence {
    Path(Vec<String>),
    NoPath,
    /// ICMP Echo Request observed at ingress, with or without egress.
    Observed(bool),
    HiddenEndpoint,
    MissingHost,
    MissingEvidence,
}

impl Evidence {
    pub fn delivered(&self) -> Option<bool> {
        match self {
            Self::Path(_) => Some(true),
            Self::Observed(delivered) => Some(*delivered),
            Self::NoPath => Some(false),
            Self::HiddenEndpoint | Self::MissingHost | Self::MissingEvidence => None,
        }
    }

    pub fn path(&self) -> &[String] {
        match self {
            Self::Path(ids) => ids,
            _ => &[],
        }
    }
}

// Keep the JSON shape stable without storing contradictory boolean/reason pairs.
impl Serialize for Evidence {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let reason = match self {
            Self::Path(_) => "l2-path",
            Self::NoPath => "no-l2-path",
            Self::Observed(_) => "echo-request",
            Self::HiddenEndpoint => "hidden-endpoint",
            Self::MissingHost => "missing-host",
            Self::MissingEvidence => "missing-evidence",
        };
        let mut row = serializer.serialize_struct("Evidence", 3)?;
        row.serialize_field("delivered", &self.delivered())?;
        row.serialize_field("reason", reason)?;
        row.serialize_field("path", self.path())?;
        row.end()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Vertex<'a> {
    Host(&'a NodeId),
    Bridge(&'a NodeId, Vid),
}

type Predecessors<'a> = BTreeMap<Vertex<'a>, Option<(Vertex<'a>, &'a str)>>;

/// Per-design forwarding graph. Only actual trunk tags participate in forwarding.
/// A service declaration can disagree with the wire without changing its behavior.
pub struct StaticL2<'a> {
    hosts: BTreeSet<NodeId>,
    edges: BTreeMap<Vertex<'a>, Vec<(Vertex<'a>, &'a str)>>,
    has_hidden_link: bool,
}

impl<'a> StaticL2<'a> {
    pub fn new(topology: &'a Topology) -> Self {
        let mut graph = Self {
            hosts: topology
                .ports
                .values()
                .filter(|port| matches!(port.mode, PortMode::Host))
                .map(|port| port.node.clone())
                .collect(),
            edges: BTreeMap::new(),
            has_hidden_link: false,
        };
        // Link IDs are sorted, giving equal-length paths a deterministic tie break.
        for (id, link) in &topology.links {
            let (Some(a), Some(b)) = (topology.ports.get(&link.from), topology.ports.get(&link.to))
            else {
                graph.has_hidden_link = true;
                continue;
            };
            use PortMode::{Access, Host, Trunk};
            use Vertex::Bridge;
            match (&a.mode, &b.mode) {
                (Host, Access(vid)) => {
                    graph.connect(Vertex::Host(&a.node), Bridge(&b.node, *vid), id)
                }
                (Access(vid), Host) => {
                    graph.connect(Bridge(&a.node, *vid), Vertex::Host(&b.node), id)
                }
                (Trunk(left), Trunk(right)) => {
                    for &vid in left.intersection(right) {
                        graph.connect(Bridge(&a.node, vid), Bridge(&b.node, vid), id);
                    }
                }
                // The compiler rejects incompatible endpoint pairs. Without the
                // hidden implementation we cannot rule out an alternate path.
                _ => graph.has_hidden_link = true,
            }
        }
        graph
    }

    fn connect(&mut self, a: Vertex<'a>, b: Vertex<'a>, link: &'a str) {
        self.edges.entry(a).or_default().push((b, link));
        self.edges.entry(b).or_default().push((a, link));
    }

    fn traverse<'s>(&'s self, src: &'s NodeId) -> Predecessors<'s> {
        let start = Vertex::Host(src);
        let mut previous = BTreeMap::from([(start, None)]);
        let mut queue = VecDeque::from([start]);
        while let Some(current) = queue.pop_front() {
            if let Some(neighbors) = self.edges.get(&current) {
                for &(next, link) in neighbors {
                    if let Entry::Vacant(slot) = previous.entry(next) {
                        slot.insert(Some((current, link)));
                        queue.push_back(next);
                    }
                }
            }
        }
        previous
    }

    fn evidence(&self, previous: &Predecessors<'_>, destination: &NodeId) -> Evidence {
        let mut vertex = Vertex::Host(destination);
        if !previous.contains_key(&vertex) {
            return if self.has_hidden_link {
                Evidence::HiddenEndpoint
            } else {
                Evidence::NoPath
            };
        }
        let mut path = Vec::new();
        while let Some((parent, link)) = previous[&vertex] {
            path.push(link.to_owned());
            vertex = parent;
        }
        path.reverse();
        Evidence::Path(path)
    }
}

impl Reachability for StaticL2<'_> {
    fn hosts(&self) -> &BTreeSet<NodeId> {
        &self.hosts
    }

    fn probe_from(&self, src: &NodeId) -> BTreeMap<NodeId, Evidence> {
        if !self.hosts.contains(src) {
            return BTreeMap::new();
        }
        let previous = self.traverse(src);
        self.hosts
            .iter()
            .filter(|&dst| dst != src)
            .map(|dst| (dst.clone(), self.evidence(&previous, dst)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Link, Port, PortId};

    fn node(name: &str) -> NodeId {
        NodeId(name.to_owned())
    }

    fn vid(number: u16) -> Vid {
        Vid::try_from(number).unwrap()
    }

    fn trunk(tags: &[u16]) -> PortMode {
        PortMode::Trunk(tags.iter().copied().map(vid).collect())
    }

    fn wire(topology: &mut Topology, id: &str, from: (&str, PortMode), to: (&str, PortMode)) {
        let mut port = |(name, mode): (&str, PortMode)| {
            let key = PortId(format!("{name}.{id}"));
            let value = Port {
                node: node(name),
                mode,
            };
            assert!(topology.ports.insert(key.clone(), value).is_none());
            key
        };
        let link = Link {
            via: None,
            from: port(from),
            to: port(to),
            services: BTreeMap::new(),
        };
        assert!(topology.links.insert(id.to_owned(), link).is_none());
    }

    fn two_sites() -> Topology {
        let mut t = Topology::default();
        wire(
            &mut t,
            "left",
            ("a", PortMode::Host),
            ("s1", PortMode::Access(vid(10))),
        );
        wire(
            &mut t,
            "right",
            ("s2", PortMode::Access(vid(10))),
            ("b", PortMode::Host),
        );
        wire(
            &mut t,
            "guest",
            ("c", PortMode::Host),
            ("s1", PortMode::Access(vid(20))),
        );
        t
    }

    #[test]
    fn only_common_wire_tags_connect_bridges() {
        let mut t = two_sites();
        let initial = StaticL2::new(&t);
        assert_eq!(initial.hosts().len(), 3);
        assert_eq!(
            initial.probe_from(&node("a"))[&node("b")].delivered(),
            Some(false)
        );
        wire(
            &mut t,
            "inter",
            ("s1", trunk(&[10, 20])),
            ("s2", trunk(&[20])),
        );
        let result = StaticL2::new(&t).probe_from(&node("a"));
        assert_eq!(result.len(), 2);
        assert_eq!(result[&node("b")].delivered(), Some(false));
        assert_eq!(result[&node("c")].delivered(), Some(false));
    }

    #[test]
    fn a_cycle_has_a_deterministic_shortest_path_ignoring_service_names() {
        let mut t = two_sites();
        for (id, src, dst) in [
            ("ca", "s3", "s1"),
            ("bc", "s2", "s3"),
            ("ab2", "s1", "s2"),
            ("ab1", "s1", "s2"),
        ] {
            wire(&mut t, id, (src, trunk(&[10])), (dst, trunk(&[10])));
        }
        let graph = StaticL2::new(&t);
        assert_eq!(
            graph.probe_from(&node("a"))[&node("b")].path(),
            ["left", "ab1", "right"]
        );
        assert_eq!(
            graph.probe_from(&node("b"))[&node("a")].path(),
            ["right", "ab1", "left"]
        );
        assert_eq!(
            graph.probe_from(&node("c"))[&node("b")].delivered(),
            Some(false)
        );
        t.links.remove("ab1");
        t.links.remove("ab2");
        let graph = StaticL2::new(&t);
        assert_eq!(
            graph.probe_from(&node("b"))[&node("a")].path(),
            ["right", "bc", "ca", "left"]
        );
    }

    #[test]
    fn hidden_links_do_not_prove_isolation_or_mask_a_complete_path() {
        let mut t = two_sites();
        wire(
            &mut t,
            "opaque",
            ("s1", trunk(&[10])),
            ("private", PortMode::Opaque),
        );
        let result = StaticL2::new(&t).probe_from(&node("a"));
        assert_eq!(result[&node("b")].delivered(), None);
        assert!(result[&node("b")].path().is_empty());
        wire(&mut t, "inter", ("s1", trunk(&[10])), ("s2", trunk(&[10])));
        let graph = StaticL2::new(&t);
        assert_eq!(
            graph.probe_from(&node("a"))[&node("b")].delivered(),
            Some(true)
        );
        assert!(graph.probe_from(&node("missing")).is_empty());
    }
}
