//! Lower one design at a time. A child publishes only its export table;
//! parent links cannot look up implementation ports by absolute path.
mod contracts;
mod source;
#[cfg(test)]
mod tests;

use crate::ir::{
    Binding, Diagnostic, Finding, Link, NodeId, Port, PortId, PortMode, Topology, Vid,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use source::{Child, Connection, Design, Module, Names, Network, Switching};
use std::collections::BTreeSet;

pub fn compile(value: Value) -> Result<Topology> {
    let design = Design::parse(value)?;
    let mut compiler = Compiler::default();
    compiler.module(&design.root, "/", &design.templates, &mut Vec::new(), 0)?;
    Ok(compiler.ir)
}

#[derive(Default)]
struct Compiler {
    ir: Topology,
    used: BTreeSet<PortId>,
    instances: usize,
}

struct Published {
    port: PortId,
    binding: Binding,
}

fn lookup<'a, T>(table: &'a Names<T>, key: &str) -> Result<&'a T> {
    table
        .get(key)
        .with_context(|| format!("unknown reference {key:?}"))
}

impl Compiler {
    fn module<'a>(
        &mut self,
        module: &'a Module,
        path: &str,
        templates: &'a Names<Module>,
        ancestors: &mut Vec<&'a str>,
        depth: usize,
    ) -> Result<Names<Published>> {
        self.instances += 1;
        ensure!(
            depth <= 32 && self.instances <= 1024,
            "{path}: expansion limit exceeded"
        );

        let mut children = Names::new();
        for (id, child) in &module.modules {
            let target = format!("{}/{id}", path.trim_end_matches('/'));
            let body = match child {
                Child::Body(body) => body,
                Child::Template(name) => {
                    ensure!(
                        !ancestors.contains(&name.as_str()),
                        "{target}: recursive template {name}"
                    );
                    ancestors.push(name);
                    lookup(templates, name).context(target.clone())?
                }
            };
            let exports = self.module(body, &target, templates, ancestors, depth + 1)?;
            if matches!(child, Child::Template(_)) {
                ancestors.pop();
            }
            for (export, boundary) in exports {
                children.insert(format!("@{id}.{export}"), boundary);
            }
        }

        for (id, network) in &module.networks {
            let scope = format!("{path}:{id}");
            self.ports(&scope, network).context(scope.clone())?;
            for (name, connection) in &network.links {
                let subject = format!("{scope}:link:{name}");
                self.link(&scope, &subject, connection, &children)
                    .context(subject)?;
            }
        }

        let mut exports = Names::new();
        for (id, export) in &module.exports {
            let subject = format!("{path}:export:{id}");
            let network = lookup(&module.networks, &export.network).context(subject.clone())?;
            let scope = format!("{path}:{}", export.network);
            let boundary = self
                .export(&scope, &subject, export, network, &children)
                .context(subject.clone())?;
            self.ir.bindings.insert(subject, boundary.binding.clone());
            exports.insert(id.clone(), boundary);
        }
        Ok(exports)
    }

    fn ports(&mut self, scope: &str, network: &Network) -> Result<()> {
        ensure!(
            network.layer == "l2" && network.technology == "ethernet",
            "expected L2 Ethernet"
        );
        let vids: BTreeSet<_> = network.vlans.values().map(|v| v.vid).collect();
        ensure!(vids.len() == network.vlans.len(), "duplicate VID");
        let resolve = |vlan: &String| -> Result<Vid> { Ok(lookup(&network.vlans, vlan)?.vid) };
        for (id, node) in &network.nodes {
            ensure!(!node.ports.is_empty(), "node {id} has no ports");
            for (port, spec) in &node.ports {
                let key = PortId(format!("{scope}:{id}.{port}"));
                let mode = match &spec.sw {
                    None => {
                        ensure!(
                            node.ports.len() == 1,
                            "{key}: hosts must have a single port"
                        );
                        PortMode::Host
                    }
                    Some(Switching::Access(vlan)) => PortMode::Access(resolve(vlan)?),
                    Some(Switching::Trunk(trunk)) => {
                        let tags = trunk
                            .tagged
                            .iter()
                            .map(resolve)
                            .collect::<Result<BTreeSet<_>>>()?;
                        ensure!(
                            tags.len() == trunk.tagged.len(),
                            "{key}: duplicate trunk tag"
                        );
                        PortMode::Trunk(tags)
                    }
                };
                self.ir.ports.insert(
                    key,
                    Port {
                        node: NodeId(format!("{scope}:{id}")),
                        mode,
                    },
                );
            }
        }
        Ok(())
    }

    fn port(&self, id: &PortId) -> Result<&PortMode> {
        self.ir
            .ports
            .get(id)
            .map(|p| &p.mode)
            .with_context(|| format!("unknown port {id}"))
    }

    fn link(
        &mut self,
        scope: &str,
        subject: &str,
        input: &Connection,
        children: &Names<Published>,
    ) -> Result<()> {
        use PortMode::{Access, Host, Trunk};
        ensure!(
            input.direction == "both",
            "only symmetric links are supported"
        );
        let (from, to, via) = if input.from.starts_with('@') || input.to.starts_with('@') {
            let left = lookup(children, &input.from)?;
            let right = lookup(children, &input.to)?;
            let services = input
                .services
                .as_ref()
                .context("missing services on public link")?;
            self.check_peers(subject, left, right, services)?;
            let via = [left, right].map(|end| end.binding.trace[0].clone());
            (left.port.clone(), right.port.clone(), Some(via))
        } else {
            ensure!(
                input.services.as_ref().is_none_or(Names::is_empty),
                "services require public endpoints"
            );
            let from = PortId(format!("{scope}:{}", input.from));
            let to = PortId(format!("{scope}:{}", input.to));
            ensure!(
                matches!(
                    (self.port(&from)?, self.port(&to)?),
                    (Host, Access(_)) | (Access(_), Host) | (Trunk(_), Trunk(_))
                ),
                "expected host/access or trunk/trunk cable: {from} and {to}"
            );
            (from, to, None)
        };
        for endpoint in [&from, &to] {
            ensure!(
                self.used.insert(endpoint.clone()),
                "{endpoint} already used"
            );
        }
        self.ir.links.insert(
            subject.to_owned(),
            Link {
                from,
                to,
                via,
                services: input.services.clone().unwrap_or_default(),
            },
        );
        Ok(())
    }

    fn note(&mut self, subject: &str, diagnostic: Diagnostic) {
        self.ir.findings.push(Finding::new(subject, diagnostic));
    }
}
