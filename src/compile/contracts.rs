//! A promise is never used to infer forwarding. The physical port supplies tags,
//! the contract supplies expectations, and aliases only rename services.
use super::source::{Binding as SourceBinding, Export, Names, Network};
use super::{Compiler, Published, lookup};
use crate::ir::{Binding, Diagnostic, NodeId, Port, PortId, PortMode, ServicePair, Vid};
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeSet;

impl Compiler {
    pub(super) fn export(
        &mut self,
        scope: &str,
        subject: &str,
        input: &Export,
        network: &Network,
        children: &Names<Published>,
    ) -> Result<Published> {
        let contract = &input.contract;
        let wanted: BTreeSet<_> = contract.trunk.tagged.iter().copied().collect();
        let promised: Names<_> = contract
            .services
            .iter()
            .map(|(k, v)| (k.clone(), v.vid))
            .collect();
        ensure!(
            wanted.len() == contract.trunk.tagged.len()
                && wanted.len() == promised.len()
                && promised.values().copied().collect::<BTreeSet<_>>() == wanted,
            "expected one guaranteed service per tag"
        );
        let mut binding = Binding {
            network: input.network.clone(),
            endpoint: input.endpoint.clone(),
            vlans: Names::new(),
            trace: vec![subject.to_owned()],
            aliases: Names::new(),
            promised,
            actual: None,
        };

        let Some(endpoint) = &input.endpoint else {
            ensure!(
                input.services.is_none(),
                "opaque export cannot claim internal bindings"
            );
            let port = PortId(subject.to_owned());
            self.ir.ports.insert(
                port.clone(),
                Port {
                    node: NodeId(subject.to_owned()),
                    mode: PortMode::Opaque,
                },
            );
            self.note(subject, Diagnostic::Private {});
            return Ok(Published { port, binding });
        };

        let mappings = input
            .services
            .as_ref()
            .context("missing service bindings")?;
        ensure!(
            mappings.keys().eq(binding.promised.keys()),
            "service bindings differ from contract"
        );
        let port = if endpoint.starts_with('@') {
            let child = lookup(children, endpoint)?;
            self.reexport(subject, &mut binding, mappings, &child.binding)?;
            child.port.clone()
        } else {
            let id = PortId(format!("{scope}:{endpoint}"));
            let PortMode::Trunk(tags) = self.port(&id)? else {
                bail!("export {id} requires a trunk");
            };
            binding.trace.push(id.to_string());
            let mut actual = Names::new();
            for (name, mapping) in mappings {
                let SourceBinding::Vlan(vlan) = mapping else {
                    bail!("expected a local VLAN for {name}");
                };
                let vid = lookup(&network.vlans, vlan)?.vid;
                binding.vlans.insert(name.clone(), vlan.clone());
                actual.insert(name.clone(), tags.get(&vid).copied());
            }
            binding.actual = Some(actual);
            id
        };

        if let PortMode::Trunk(tags) = self.port(&port)?
            && tags != &wanted
        {
            self.note(
                subject,
                Diagnostic::Trunk {
                    expected: wanted,
                    actual: tags.clone(),
                },
            );
        }
        if let Some(actual) = &binding.actual {
            for (name, expected) in &binding.promised {
                if actual[name] != Some(*expected) {
                    self.note(
                        subject,
                        Diagnostic::ServiceTag {
                            service: name.clone(),
                            expected: *expected,
                            actual: actual[name],
                        },
                    );
                }
            }
        }
        Ok(Published { port, binding })
    }

    fn reexport(
        &mut self,
        subject: &str,
        binding: &mut Binding,
        mappings: &Names<SourceBinding>,
        child: &Binding,
    ) -> Result<()> {
        binding.trace.extend_from_slice(&child.trace);
        let mut seen = BTreeSet::new();
        for (name, mapping) in mappings {
            let SourceBinding::Service(alias) = mapping else {
                bail!("expected a child service for {name}");
            };
            let tag = lookup(&child.promised, alias)?;
            ensure!(seen.insert(alias), "duplicate child service {alias}");
            if binding.promised[name] != *tag {
                self.note(
                    subject,
                    Diagnostic::AliasTag {
                        service: name.clone(),
                        child: *tag,
                        expected: binding.promised[name],
                    },
                );
            }
            binding.aliases.insert(name.clone(), alias.clone());
        }
        ensure!(
            seen.len() == child.promised.len(),
            "re-export must cover all child services"
        );
        binding.actual = child.actual.as_ref().map(|actual| {
            binding
                .aliases
                .iter()
                .map(|(name, alias)| (name.clone(), actual[alias]))
                .collect()
        });
        Ok(())
    }

    pub(super) fn check_peers(
        &mut self,
        subject: &str,
        left: &Published,
        right: &Published,
        services: &Names<ServicePair>,
    ) -> Result<()> {
        let (a, b) = (&left.binding, &right.binding);
        let mut paired = BTreeSet::<Vid>::new();
        let mut used = (BTreeSet::new(), BTreeSet::new());
        for (name, pair) in services {
            let x = &pair.from;
            let y = &pair.to;
            ensure!(
                used.0.insert(x) && used.1.insert(y),
                "duplicate service pairing {name}"
            );
            let promised = [*lookup(&a.promised, x)?, *lookup(&b.promised, y)?];
            if promised[0] != promised[1] {
                self.note(
                    subject,
                    Diagnostic::PeerContract {
                        service: name.clone(),
                        tags: promised,
                    },
                );
            }
            if let (Some(lhs), Some(rhs)) = (&a.actual, &b.actual) {
                match (lhs[x], rhs[y]) {
                    (Some(v), Some(w)) if v == w => {
                        ensure!(paired.insert(v), "duplicate service pair for VID {v}");
                    }
                    _ => self.note(
                        subject,
                        Diagnostic::PeerTag {
                            service: name.clone(),
                            tags: [lhs[x], rhs[y]],
                        },
                    ),
                }
            }
        }

        let (PortMode::Trunk(lhs), PortMode::Trunk(rhs)) =
            (self.port(&left.port)?, self.port(&right.port)?)
        else {
            self.note(subject, Diagnostic::HiddenEndpoint {});
            return Ok(());
        };
        let unpaired: Vec<_> = lhs
            .intersection(rhs)
            .filter(|v| !paired.contains(v))
            .copied()
            .collect();
        for vid in unpaired {
            self.note(
                subject,
                Diagnostic::UnmappedCommonTag {
                    vid,
                    endpoints: [left.port.clone(), right.port.clone()],
                },
            );
        }
        Ok(())
    }
}
