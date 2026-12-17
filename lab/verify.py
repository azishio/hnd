"""Collect evidence from the selected, isolated 4-node Docker lab. Compare separately."""
import argparse
from contextlib import ExitStack
from datetime import datetime, timezone
import hashlib
import ipaddress
from itertools import permutations
import json
import re
import secrets
import select
import subprocess
import sys
from build import CASES, HOSTS, IMAGE, NODES, PORTS, ROOT, read, render, require, unique


DOCKER = ["docker", "--host=unix:///var/run/docker.sock"]
CLAB = "0.83.0"


def command(args, ping=False):
    result = subprocess.run(args, timeout=15, capture_output=True, text=True)
    if ping:
        for received, code in ((1, 0), (0, 1)):
            if result.returncode == code and f"1 packets transmitted, {received} received" in result.stdout:
                return bool(received)
        raise ValueError("Unexpected ping exit code or statistics")
    require(result.returncode == 0, f"{args[0]} failed ({result.returncode}): {result.stderr.strip()[:250]}")
    return result.stdout.strip()


def run(container, *args, ping=False):
    return command([*DOCKER, "exec", "-e", "LC_ALL=C", container, *args], ping=ping)


def load_targets(mapping):
    case = mapping["case"]
    version = command(["containerlab", "version"])
    require(re.search(r"(?m)^\s*version:\s*v?0\.83\.0\s*$", version), "Require containerlab v" + CLAB)
    image = command([*DOCKER, "image", "inspect", "--format", "{{.Id}}", IMAGE])
    require(re.fullmatch(r"sha256:[0-9a-f]{64}", image), "Unexpected image ID")
    ids = {}
    for node in NODES:
        name = mapping["containers"][node]
        doc, = json.loads(command([*DOCKER, "container", "inspect", name]))
        require(doc["Name"] == "/" + name and doc["State"]["Running"] is True
                and doc["HostConfig"]["NetworkMode"] == "none"
                and doc["Image"] == image and doc["Config"]["Image"] == IMAGE
                and doc["Config"]["Labels"]["containerlab"] == "hnd05-" + case,
                f"{node}: wrong owner, network, image or state")
        init = (ROOT / "out" / case / "init" / (node + ".sh")).resolve()
        mounts = [m for m in doc["Mounts"] if m["Destination"] == "/hnd-init.sh"]
        require(len(mounts) == 1 and mounts[0]["Type"] == "bind" and mounts[0]["RW"] is False
                and mounts[0]["Source"] == str(init), f"{node}: unexpected bind source")
        require(re.fullmatch("[0-9a-f]{64}", doc["Id"]), f"{node}: invalid container ID")
        ids[node] = doc["Id"]
    return ids, image


def health(mapping, ids):
    macs, links = {}, {}
    for node in NODES:
        cid = ids[node]
        run(cid, "test", "-f", "/run/hnd-ready")
        interfaces = {r["ifname"]: r for r in json.loads(run(cid, "ip", "-j", "-d", "link", "show"))}
        expected = {*PORTS, "br0", "lo"} if node == "leaf" else {"lo", "eth1"}
        require(set(interfaces) == expected, f"{node}: unexpected interfaces")
        for dev in expected - {"lo"}:
            require({"UP", "LOWER_UP"} <= set(interfaces[dev]["flags"]), f"{node}.{dev} down")
        links[node] = interfaces
        if node != "leaf":
            info, = json.loads(run(cid, "ip", "-j", "-4", "addr", "show", "dev", "eth1"))
            addresses = [f'{a["local"]}/{a["prefixlen"]}' for a in info["addr_info"]]
            require(addresses == [mapping["addresses"][node]], f"{node}: unexpected address")
            macs[node] = interfaces["eth1"]["address"]
    require(len(set(macs.values())) == len(HOSTS), "Duplicate MAC")
    leaf = links["leaf"]
    bridge = leaf["br0"]["linkinfo"]
    require(bridge["info_kind"] == "bridge" and int(bridge["info_data"]["vlan_filtering"]) == 1,
            "VLAN filtering is inactive")
    rows = json.loads(run(ids["leaf"], "bridge", "-j", "vlan", "show"))
    for h, port in mapping["switchPort"].items():
        uplink, downlink = links[h]["eth1"], leaf[port]
        require(uplink["link_index"] == downlink["ifindex"] and downlink["link_index"] == uplink["ifindex"],
                f"{h}: wrong veth peer")
        require(downlink.get("master") == "br0", f"{port} outside br0")
        record, = [r for r in rows if r["ifname"] == port]
        vlan, = record["vlans"]
        require(vlan["vlan"] == mapping["accessVids"][port]
                and set(vlan["flags"]) == {"PVID", "Egress Untagged"}, f"{port}: PVID mismatch")
    return rows, macs


def ingress(cid, port):
    info, = json.loads(run(cid, "ip", "-j", "-s", "link", "show", "dev", port))
    return info["stats64"]["rx"]["packets"]


def probe(ids, ports, ips, a, b):
    route, = json.loads(run(ids[a], "ip", "-j", "-4", "route", "get", ips[b]))
    require(route["dev"] == "eth1" and not route.get("gateway") and route["prefsrc"] == ips[a],
            f"{a} to {b}: wrong route")
    token = str(1 + secrets.randbelow(65535))
    code = (ROOT / "capture_echo.py").read_text(encoding="utf-8")
    args = [*DOCKER, "exec", "-i", ids["leaf"], "python3", "-u", "-c", code,
            ports[a], ports[b], ips[a], ips[b], token]
    with subprocess.Popen(args, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE) as capture:
        try:
            require(select.select([capture.stdout], [], [], 10)[0]
                    and capture.stdout.readline().strip() == "READY", "Capture initialization failed")
            before = ingress(ids["leaf"], ports[a])
            success = run(ids[a], "ping", "-4", "-n", "-I", "eth1", "-e", token,
                          "-c", "1", "-W", "4", ips[b], ping=True)
            delta = ingress(ids["leaf"], ports[a]) - before
            stdout, _ = capture.communicate("DONE\n", timeout=8)
            require(capture.returncode == 0, "Incomplete packet capture")
        finally:
            if capture.poll() is None:
                capture.kill()
                capture.wait()
    incoming, outgoing = json.loads(stdout)
    require(type(delta) is int and delta > 0, "No ingress observed")
    require(all(type(c) is int and c in (0, 1) for c in (incoming, outgoing))
            and outgoing <= incoming and (not success or outgoing == 1), "Contradictory packet evidence")
    return {"from": a, "to": b, "direct": True, "ingressDelta": delta, "echoIn": incoming,
            "echoOut": outgoing, "reply": success, "icmpId": int(token)}


def collect(case, run_id, mode):
    require(re.fullmatch(r"[A-Za-z0-9_.-]{1,100}", run_id), "Invalid run ID")
    require(mode in ("dynamic", "static"), "Invalid neighbor mode")
    bundle = render(case, read(case))
    for rel, content in bundle.items():
        require((ROOT / "out" / case / rel).read_bytes() == content.encode(), f"Build mismatch: {rel}")
    m = json.loads(bundle["mapping.json"], object_pairs_hook=unique)
    digest = hashlib.sha256((ROOT / "checks.json").read_bytes()).hexdigest()
    ids, image = load_targets(m)
    when = datetime.now(timezone.utc).isoformat(timespec="seconds")
    first, macs = health(m, ids)
    kernel = run(ids["leaf"], "uname", "-r")
    ips = {h: str(ipaddress.IPv4Interface(addr).ip) for h, addr in m["addresses"].items()}
    for h in HOSTS:
        require(not json.loads(run(ids[h], "ip", "-j", "-4", "neigh", "show", "dev", "eth1")),
                "Use a fresh deployment with empty IPv4 neighbor tables")
    with ExitStack() as cleanup:
        if mode == "static":
            for a, b in permutations(HOSTS, 2):
                run(ids[a], "ip", "neigh", "add", ips[b], "lladdr", macs[b], "nud", "permanent", "dev", "eth1")
                cleanup.callback(run, ids[a], "ip", "neigh", "del", ips[b], "dev", "eth1")
        results = [probe(ids, m["switchPort"], ips, a, b) for a, b in permutations(HOSTS, 2)]
        last, final_macs = health(m, ids)
        require(final_macs == macs and load_targets(m) == (ids, image), "Deployment changed")
    return {"version": "0.5", "case": case, "runId": run_id, "observedAt": when, "backend": "containerlab",
            "mode": mode, "kernel": kernel, "collectorVersion": "0.5", "containerlabVersion": CLAB,
            "imageId": image, "modelSha256": m["modelSha256"], "checksSha256": digest,
            "healthBefore": True, "healthAfter": True, "captureComplete": True, "bridgeVlans": first,
            "bridgeVlansAfter": last, "probes": results}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("case", choices=CASES)
    parser.add_argument("--run-id", required=True)
    parser.add_argument("--mode", choices=["static", "dynamic"], required=True)
    opts = parser.parse_args()
    try:
        print(json.dumps(collect(opts.case, opts.run_id, opts.mode), indent=2))
    except (OSError, ValueError, KeyError, AttributeError, TypeError, IndexError, subprocess.SubprocessError) as exc:
        print(json.dumps({"case": opts.case, "status": "unknown", "error": str(exc)}, ensure_ascii=False))
        sys.exit(2)
