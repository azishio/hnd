"""Fixture compiler for three Linux hosts and one Linux bridge. Python 3.10+."""
import hashlib
import ipaddress
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
HOSTS = ("h1", "h2", "h3")
NODES = ("leaf", *HOSTS)
PORTS = ("eth1", "eth2", "eth3")
CASES = ("before", "after")
IMAGE = "hnd-lab:0.5"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def exact(obj, *keys):
    require(type(obj) is dict and set(obj) == set(keys), f"Unsupported or missing fields. Expected {keys}")


def unique(pairs):
    result = {}
    for k, v in pairs:
        require(k not in result, f"Duplicate key: {k}")
        result[k] = v
    return result


def verify_cue(text, data):
    if shutil.which("cue"):
        # Check exactly the bytes we parsed, in isolation from sibling revisions.
        raw = subprocess.check_output(
            ["cue", "export", "-e", "topology", "-"],
            input=text.encode("utf-8"), cwd=ROOT, timeout=30,
        )
        require(json.loads(raw) == data, "CUE export mismatch")


def read(case, path=None):
    require(case in CASES, "Unknown fixture")
    path = ROOT / f"{case}.cue" if path is None else Path(path)
    text = path.read_text(encoding="utf-8")
    match = re.fullmatch(r"\s*package\s+lab\s+topology\s*:\s*(\{.*\})\s*", text, re.S)
    require(match, f"{path}: expected package lab and one JSON topology")
    data = json.loads(match[1], object_pairs_hook=unique)
    verify_cue(text, data)
    return data


def normalize(data):
    exact(data, "version", "networks", "profiles")
    require(data["version"] == "0.5", "Wrong HND version")
    exact(data["networks"], "lan")
    lan = data["networks"]["lan"]
    exact(lan, "layer", "technology", "vlans", "nodes", "links")
    require((lan["layer"], lan["technology"]) == ("l2", "ethernet"), "Unsupported network")
    exact(lan["vlans"], "staff", "guest")
    vlans = {}
    for k, v in lan["vlans"].items():
        exact(v, "vid")
        vid = v["vid"]
        require(type(vid) is int and 1 <= vid <= 4094 and vid not in vlans.values(), "Bad VID")
        vlans[k] = vid
    exact(lan["nodes"], *NODES)
    for node in NODES:
        exact(lan["nodes"][node], "ports")
    ports = lan["nodes"]["leaf"]["ports"]
    exact(ports, *PORTS)
    vids = {}
    for p in PORTS:
        exact(ports[p], "sw")
        exact(ports[p]["sw"], "access")
        key = ports[p]["sw"]["access"]
        require(isinstance(key, str) and key in vlans, "Unknown access VLAN")
        vids[p] = vlans[key]
    exact(data["profiles"], "lab")
    exact(data["profiles"]["lab"], "hosts")
    hosts = data["profiles"]["lab"]["hosts"]
    exact(hosts, *HOSTS)
    addrs = {}
    for h in HOSTS:
        require(lan["nodes"][h]["ports"] == {"eth1": {}}, "Unknown host port or unsupported feature")
        exact(hosts[h], "address")
        addr = ipaddress.IPv4Interface(hosts[h]["address"])
        require(addr.network == ipaddress.IPv4Network("192.0.2.0/24") and
                0 < int(addr.ip) % 256 < 255 and str(addr) not in addrs.values(), "Bad host address")
        addrs[h] = str(addr)
    exact(lan["links"], "l1", "l2", "l3")
    links = {}
    for key, v in sorted(lan["links"].items()):
        exact(v, "from", "to", "direction")
        require(v["direction"] == "both", "This backend requires bidirectional links")
        src, dst = v["from"], v["to"]
        require(isinstance(src, str) and isinstance(dst, str), "Expected two endpoints")
        if dst.startswith("leaf."):
            src, dst = dst, src
        require(src in {"leaf." + p for p in PORTS} and dst in {h + ".eth1" for h in HOSTS}, "Bad endpoint")
        links[key] = (src.split(".")[1], dst.split(".")[0])
    require({p for p, h in links.values()} == set(PORTS) and
            {h for p, h in links.values()} == set(HOSTS), "Missing or reused port")
    return vids, addrs, links


def dumps(obj):
    return json.dumps(obj, ensure_ascii=False, indent=2) + "\n"


def render(case, data):
    require(case in CASES, "Unknown fixture")
    vids, addrs, links = normalize(data)
    lab = "hnd05-" + case
    files = {}
    nodes = {}
    for n in NODES:
        cmds = ["#!/bin/sh", "set -eu", "rm -f /run/hnd-ready"]
        if n == "leaf":
            cmds += ["ip link add br0 type bridge vlan_filtering 1 vlan_default_pvid 0 stp_state 0",
                     "ip link set dev br0 up"]
            for p in PORTS:
                cmds += [f"ip link set dev {p} master br0",
                         f"bridge vlan add dev {p} vid {vids[p]} pvid untagged",
                         f"ip link set dev {p} up"]
        else:
            cmds += ["ip link set dev eth1 up", f"ip -4 addr add {addrs[n]} dev eth1"]
        cmds += ["touch /run/hnd-ready"]
        files[f"init/{n}.sh"] = "\n".join(cmds) + "\n"
        nodes[n] = {"kind": "linux", "image": IMAGE, "image-pull-policy": "Never",
                    "network-mode": "none", "binds": [f"./init/{n}.sh:/hnd-init.sh:ro"],
                    "exec": ["sh /hnd-init.sh"]}
    endpoints = {k: [f"leaf:{p}", f"{h}:eth1"] for k, (p, h) in links.items()}
    topo = {"name": lab, "mgmt": {"skip-when-unused": True},
            "topology": {"nodes": nodes, "links": [{"endpoints": v} for v in endpoints.values()]}}
    # JSON flow syntax is valid YAML. Use the standard library for repeatable I/O.
    files["lab.clab.yml"] = dumps(topo)
    files["mapping.json"] = dumps({
        "case": case, "network": "lan", "modelSha256": hashlib.sha256(dumps(data).encode()).hexdigest(),
        "containers": {n: f"clab-{lab}-{n}" for n in NODES}, "addresses": addrs,
        "links": endpoints, "accessVids": vids, "switchPort": {h: p for p, h in links.values()}})
    files["coverage.json"] = dumps({
        "backend": "linux-bridge-access-v2", "lab": lab,
        "realized": ["point-to-point veth", "Linux bridge VLAN filtering", "IPv4 host addresses"],
        "probes": ["interface readiness", "PVID/untagged status", "ICMPv4 echo request per direction, including unrequested pairs"],
        "notCovered": ["vendor ASIC", "IPSG", "PACL", "PVLAN", "BGP", "IPv6", "L3 forwarding"],
        "unsupportedInput": "reject", "runtime": "not_run_by_build"})
    return files


def main():
    # No files are written if either revision fails to compile.
    outputs = {c: render(c, read(c)) for c in CASES}
    for c, bundle in outputs.items():
        for path, content in bundle.items():
            dest = ROOT / "out" / c / path
            dest.parent.mkdir(exist_ok=True, parents=True)
            dest.write_text(content, encoding="utf-8")
        print(c, "→", ROOT / "out" / c / "lab.clab.yml")
    print("CUE export checked" if shutil.which("cue") else "CUE CLI unavailable. Only fixture literals checked.")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError) as exc:
        sys.exit(f"compile failed: {exc}")
