"""Expand the small HND 0.5 tagged-trunk example. No network operations."""
from __future__ import annotations

import argparse
import json
import re
from dataclasses import dataclass
from pathlib import Path

ID = r"[A-Za-z][A-Za-z0-9_-]*"


def require(condition, where, why):
    if not condition:
        raise ValueError(f"{where}: {why}")


def fields(obj, where, required=(), optional=()):
    require(isinstance(obj, dict), where, "expected object")
    missing = set(required) - obj.keys()
    extra = obj.keys() - set(required) - set(optional)
    require(not missing and not extra, where, f"missing={sorted(missing)} unsupported={sorted(extra)}")
    return obj


def items(obj, where):
    require(isinstance(obj, dict), where, "expected ID map")
    for name in sorted(obj):
        require(re.fullmatch(ID, name), where, f"invalid ID {name!r}")
        yield name, obj[name]


def ref(table, key, where):
    require(isinstance(key, str) and key in table, where, f"unknown reference {key!r}")
    return table[key]


def vid(obj, where):
    n = fields(obj, where, ["vid"])["vid"]
    require(type(n) is int and 1 <= n <= 4094, where, f"invalid VID {n!r}")
    return n


def trunk(obj, where, vlans=None):
    fields(obj, where, ["tagged", "native"])
    require(obj["native"] is None and isinstance(obj["tagged"], list), where, "tagged only")
    tags = [vid({"vid": n}, where) if vlans is None else ref(vlans, n, where)
            for n in obj["tagged"]]
    require(len(tags) == len(set(tags)), where, "duplicate trunk VID")
    return set(tags)


def load(path, *, verify=None):
    def unique(pairs):
        require(len(pairs) == len(dict(pairs)), path, "duplicate input key")
        return dict(pairs)
    raw = Path(path).read_text(encoding="utf-8")
    match = re.fullmatch(r"\s*package\s+hierarchy\s+topology\s*:\s*(\{.*\})\s*", raw, re.S)
    require(match, path, "expected package hierarchy and one JSON topology")
    data = json.loads(match[1], object_pairs_hook=unique)
    if verify is not None:
        verify(raw, data)
    return data


@dataclass
class Boundary:
    trace: list[str]
    promised: dict[str, int]
    # None for the whole table means hidden. A missing VLAN on a visible port is a violation.
    observed: dict[str, int | None] | None
    tags: set[int] | None


class Compiler:
    def __init__(self):
        self.records = []
        self.bindings = {}
        self.links = {}
        self.findings = []
        self.used = set()
        self.instances = 0

    def note(self, level, code, where, **detail):
        self.findings.append(dict(level=level, code=code, subject=where, **detail))

    def run(self, doc):
        fields(doc, "/", ["version", "templates", "root"])
        require(doc["version"] == "0.5", "/", "version")
        self.templates = dict(items(doc["templates"], "templates"))
        self.module(doc["root"], "/", ())
        return dict(records=self.records, bindings=self.bindings, links=self.links,
                    findings=self.findings)

    def module(self, obj, path, ancestors):
        self.instances += 1
        require(path.count("/") <= 32 and self.instances <= 1024, path, "expansion limit")
        fields(obj, path, ["networks"], ["modules", "exports"])
        children = {}
        for name, child in items(obj.get("modules", {}), path):
            target = path.rstrip("/") + "/" + name
            if isinstance(child, dict) and "template" in child:
                key = fields(child, target, ["template"])["template"]
                body = ref(self.templates, key, target)
                require(key not in ancestors, target, f"recursive template {key}")
                children[name] = self.module(body, target, ancestors + (key,))
            else:
                body = fields(child, target, ["body"])["body"]
                children[name] = self.module(body, target, ancestors)

        nets = {}
        for name, net in items(obj["networks"], path):
            scope = f"{path}:{name}"
            fields(net, scope, ["layer", "technology"], ["vlans", "nodes", "links"])
            require((net["layer"], net["technology"]) == ("l2", "ethernet"), scope, "L2 Ethernet only")
            vlans = {k: vid(v, scope) for k, v in items(net.get("vlans", {}), scope)}
            require(len(set(vlans.values())) == len(vlans), scope, "duplicate VID in one bridge")
            ports = {}
            for node, body in items(net.get("nodes", {}), scope):
                for port, data in items(fields(body, scope, ["ports"])["ports"], scope):
                    key = f"{node}.{port}"
                    sw = fields(data, scope, ["sw"])["sw"]
                    ports[key] = trunk(fields(sw, scope, ["trunk"])["trunk"], scope, vlans)
            nets[name] = (vlans, ports)
            for link, data in items(net.get("links", {}), scope):
                self.link(scope, link, data, children)

        return {name: self.export(path, name, data, nets, children)
                for name, data in items(obj.get("exports", {}), path)}

    @staticmethod
    def child(children, endpoint, where):
        match = isinstance(endpoint, str) and re.fullmatch(fr"@({ID})\.({ID})", endpoint)
        require(match, where, f"expected @child.export, got {endpoint!r}")
        return ref(ref(children, match[1], where), match[2], where)

    def export(self, path, name, obj, nets, children):
        where = f"{path}:export:{name}"
        fields(obj, where, ["network", "endpoint", "contract"], ["services"])
        vlans, ports = ref(nets, obj["network"], where)
        contract = fields(obj["contract"], where, ["trunk", "services"])
        wanted = trunk(contract["trunk"], where)
        promised = {k: vid(v, where) for k, v in items(contract["services"], where)}
        require(len(promised) == len(wanted) and set(promised.values()) == wanted,
                where, "one guaranteed service per tag required")
        bindings = {k: dict(id=k, vid=v) for k, v in promised.items()}
        endpoint = obj["endpoint"]
        trace, aliases = [where], {}
        if endpoint is None:
            require("services" not in obj, where, "opaque export cannot claim internal bindings")
            tags = actual = None
            self.note("unknown", "private", where)
        else:
            mapping = dict(items(obj.get("services"), where))
            require(mapping.keys() == promised.keys(), where, "service bindings differ from contract")
            require(isinstance(endpoint, str), where, "expected endpoint")
            if endpoint.startswith("@"):
                lower = self.child(children, endpoint, where)
                trace.extend(lower.trace)
                tags = lower.tags
                actual = None if lower.observed is None else {}
                for k, binding in mapping.items():
                    alias = fields(binding, where, ["service"])["service"]
                    aliases[k] = alias
                    child_vid = ref(lower.promised, alias, where)
                    if promised[k] != child_vid:
                        self.note("fail", "alias-tag", where, service=k, child=child_vid, expected=promised[k])
                    if actual is not None:
                        actual[k] = lower.observed[alias]
                require(set(aliases.values()) == lower.promised.keys() and
                        len(aliases) == len(lower.promised), where, "expected bijective re-export")
            else:
                tags = ref(ports, endpoint, where)
                trace.append(f"{path}:{obj['network']}:{endpoint}")
                actual = {}
                for k, binding in mapping.items():
                    vlan = fields(binding, where, ["vlan"])["vlan"]
                    n = ref(vlans, vlan, where)
                    actual[k] = n if n in tags else None
                    bindings[k]["vlan"] = vlan
            if tags is not None and tags != wanted:
                self.note("fail", "trunk", where, expected=sorted(wanted), actual=sorted(tags))
            if actual is not None:
                for k, expected in promised.items():
                    if actual[k] != expected:
                        self.note("fail", "service-tag", where, service=k, expected=expected, actual=actual[k])
        self.bindings[where] = dict(trace=trace, aliases=aliases, promised=promised, actual=actual)
        spec = dict(network=obj["network"], endpoint=endpoint if endpoint is not None else where,
                    bindings=list(bindings.values()), requiresTags=sorted(wanted))
        self.records.append(dict(kind="responsibility", scope=path, id=name, spec=spec))
        return Boundary(trace, promised, actual, tags)

    def link(self, scope, name, obj, children):
        where = f"{scope}:link:{name}"
        fields(obj, where, ["from", "to", "direction", "services"])
        require(obj["direction"] == "both", where, "only symmetric links")
        a, b = [self.child(children, obj[x], where) for x in ("from", "to")]
        ends = [a.trace[-1], b.trace[-1]]
        for end in ends:
            require(end not in self.used, where, f"endpoint already used {end}")
            self.used.add(end)
        services, paired = [], set()
        for key, pair in items(obj["services"], where):
            fields(pair, where, ["from", "to"])
            x, y = pair["from"], pair["to"]
            left, right = ref(a.promised, x, where), ref(b.promised, y, where)
            services.append(dict(id=key, **pair))
            if left != right:
                self.note("fail", "peer-contract", where, service=key, tags=[left, right])
            if a.observed is not None and b.observed is not None:
                tags = [a.observed[x], b.observed[y]]
                if None in tags or tags[0] != tags[1]:
                    self.note("fail", "peer-tag", where, service=key, tags=tags)
                else:
                    require(tags[0] not in paired, where, "duplicate service pair")
                    paired.add(tags[0])
        if a.tags is None or b.tags is None:
            self.note("unknown", "hidden-endpoint", where)
        else:
            for n in sorted((a.tags & b.tags) - paired):
                self.note("warning", "unmapped-common-tag", where, vid=n, endpoints=ends)
        self.links[where] = ends
        spec = dict(layer="l2", kind="ethernet", **{**obj, "services": services})
        self.records.append(dict(kind="topology", scope=scope, id=name, spec=spec))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    args = parser.parse_args()
    try:
        report = Compiler().run(load(args.input))
    except (ValueError, OSError) as err:
        parser.error(str(err))
    print(json.dumps(report, ensure_ascii=False, indent=2))
    levels = {item["level"] for item in report["findings"]}
    raise SystemExit(1 if "fail" in levels else 2 if "unknown" in levels else 0)
