"""Run only in a disposable Linux VM without external NICs. Python >= 3.12."""
import argparse
import contextlib
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import time

LAB = Path(__file__).resolve().parents[1] / "lab"
PORTS = {"h1": "eth1", "h2": "eth2", "h3": "eth3"}
IP = {host: f"192.0.2.1{i}" for i, host in enumerate(PORTS, 1)}
DIRECTIONS = [("h1", "h2"), ("h2", "h1"), ("h1", "h3"), ("h3", "h1"),
              ("h2", "h3"), ("h3", "h2")]
# This collector is a reference experiment limited to the supplied scripts.
INIT = {
    "h1": "36cd189614efbe0676c22c0622f879886dcf7227d537898ce9f546ef2cf15d8e",
    "h2": "7af975518f2fd0377d7d111944fbde619f1a14c8e5c8d145876ae14ea8d0b87e",
    "h3": "393a87bb8585b4ed0b19a5445de295df3498cc7ccb0123ed39d064bda747dc7c",
    "before": "dffd790f4e0db854aa3b6fcb5ae35fb7b6b91e9d935d4db289a6f80d7d792fdb",
    "after": "792d5104d9036790de1516059ea573d64487a06e44e8afa9720c714dd15cf065",
}
MODELS = {"before": "3a31618e8345a4bdfaa46aff97b43ec6082b4554a78da28d545641eb03691318",
          "after": "da9fac589fdd67021d13b77e992db056ca8f8fbd4e40cc2421a9bc6b46b45fc3"}


def need(ok, msg):
    if not ok:
        raise RuntimeError(msg)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def utc():
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")


def run(*cmd, stdin=None):
    return subprocess.run(cmd, input=stdin, capture_output=True, timeout=20, check=True).stdout.decode()


def read_fixture(case):
    data = json.loads((LAB / f"{case}.cue").read_text().split("topology: ", 1)[1])
    model = digest((json.dumps(data, ensure_ascii=False, indent=2) + "\n").encode())
    folder = LAB / "out" / case
    m = json.loads((folder / "mapping.json").read_text())
    need(m["case"] == case and model == MODELS[case] == m["modelSha256"], "Wrong fixture")
    expected_links = {f"l{i}": [f"leaf:{port}", f"{host}:eth1"]
                      for i, (host, port) in enumerate(PORTS.items(), 1)}
    need(m["switchPort"] == PORTS and m["links"] == expected_links and
         m["addresses"] == {h: ip + "/24" for h, ip in IP.items()}, "Unexpected topology")
    scripts = {n: (folder / "init" / (n + ".sh")).read_bytes() for n in ("leaf", *PORTS)}
    for n, data in scripts.items():
        need(digest(data) == INIT[case if n == "leaf" else n], f"Unknown init script: {n}")
    return m, scripts


def ns(names, node, *args):
    return ["ip", "netns", "exec", names[node], *args]


@contextlib.contextmanager
def topology(scripts):
    # Each run creates a fresh bridge, FDB, neighbour tables and private ready files.
    with contextlib.ExitStack() as stack:
        tag = "hnd05-" + os.urandom(5).hex()
        names = {n: f"{tag}-{n}" for n in scripts}
        for name in names.values():
            run("ip", "netns", "add", name)
            stack.callback(run, "ip", "netns", "del", name)
            run("ip", "-n", name, "link", "set", "lo", "up")
        for h, port in PORTS.items():
            run("ip", "link", "add", port, "netns", names["leaf"],
                "type", "veth", "peer", "name", "eth1", "netns", names[h])
        for node, script in scripts.items():
            tmp = stack.enter_context(tempfile.TemporaryDirectory(dir="/tmp"))
            # ip netns exec provides a new mount namespace. Keep /run node-local.
            run(*ns(names, node, "sh", "-ec", 'mount --bind "$1" /run && exec sh -s',
                    "init", tmp), stdin=script)
            need((Path(tmp) / "hnd-ready").is_file(), f"{node} did not initialize")
        yield names


def snapshot(names, m):
    result = {}
    for node in names:
        rows = json.loads(run(*ns(names, node, "ip", "-j", "-d", "link", "show")))
        links = {r["ifname"]: r for r in rows}
        expect = {"lo", "br0", *PORTS.values()} if node == "leaf" else {"lo", "eth1"}
        need(set(links) == expect, "Unexpected interface set")
        result[node] = {}
        for dev in sorted(expect - {"lo"}):
            row = links[dev]
            need({"UP", "LOWER_UP"} <= set(row["flags"]), f"{node}.{dev} not ready")
            if dev == "br0":
                info = row["linkinfo"]
                need(info["info_kind"] == "bridge" and int(info["info_data"]["vlan_filtering"]) == 1,
                     "Bridge filtering disabled")
                result[node]["vlanFiltering"] = 1
            else:
                need(row["linkinfo"]["info_kind"] == "veth", "Expected a veth pair")
                if node == "leaf":
                    need(row["master"] == "br0", "Missing bridge membership")
            fields = ("ifindex", "link_index", "flags", "master", "address", "operstate")
            result[node][dev] = {k: row[k] for k in fields if k in row}
        if node != "leaf":
            addr = json.loads(run(*ns(names, node, "ip", "-j", "-4", "addr", "show", "dev", "eth1")))
            addresses = [a["local"] + "/" + str(a["prefixlen"]) for a in addr[0]["addr_info"]]
            need(addresses == [m["addresses"][node]], "Unexpected host IP")
            result[node]["ipv4"] = addresses
    for h, port in PORTS.items():
        x, y = result["leaf"][port], result[h]["eth1"]
        need(x["link_index"] == y["ifindex"] and y["link_index"] == x["ifindex"], "Bad peer")
    rows = json.loads(run(*ns(names, "leaf", "bridge", "-j", "vlan", "show")))
    for dev, vid in m["accessVids"].items():
        vlans = [v for row in rows if row["ifname"] == dev for v in row["vlans"]]
        need(len(vlans) == 1 and vlans[0]["vlan"] == vid and
             {"PVID", "Egress Untagged"} <= set(vlans[0]["flags"]), f"Bad VID on {dev}")
    return result, rows


def counters(names, port):
    rows = json.loads(run(*ns(names, "leaf", "ip", "-j", "-s", "link", "show", "dev", port)))
    return rows[0]["stats64"]["rx"]["packets"]


def listeners(names, stack):
    # Open capture sockets inside this run's leaf namespace, then restore the controller.
    result = {}
    with open("/proc/self/ns/net", "rb") as original, open("/run/netns/" + names["leaf"], "rb") as leaf:
        os.setns(leaf.fileno(), os.CLONE_NEWNET)
        try:
            for port in PORTS.values():
                sock = stack.enter_context(socket.socket(socket.AF_PACKET, socket.SOCK_RAW,
                                                        socket.htons(3)))  # ETH_P_ALL
                sock.bind((port, 0))
                sock.setblocking(False)
                result[port] = sock
        finally:
            os.setns(original.fileno(), os.CLONE_NEWNET)
    return result


def read_frames(sockets):
    frames = []
    stats = {}
    for port, sock in sockets.items():
        while True:
            try:
                packet, (_, proto, kind, _, _) = sock.recvfrom(65536)
            except BlockingIOError:
                break
            frame = {"port": port, "flow": "out" if kind == socket.PACKET_OUTGOING else "in"}
            if proto == 0x806 and len(packet) >= 42:
                frame.update(type="arp", op=int.from_bytes(packet[20:22], "big"),
                             src=socket.inet_ntoa(packet[28:32]), dst=socket.inet_ntoa(packet[38:42]))
            elif proto == 0x800 and len(packet) >= 42 and packet[23] == 1:
                start = 14 + 4 * (packet[14] & 15)
                icmp, code, _, ident, seq = struct.unpack_from("!BBHHH", packet, start)
                if icmp not in (0, 8) or code:
                    continue
                frame.update(type="echo" if icmp == 8 else "reply", src=socket.inet_ntoa(packet[26:30]),
                             dst=socket.inet_ntoa(packet[30:34]), ident=ident, seq=seq)
            else:
                continue
            frames.append(frame)
        # Linux SOL_PACKET/PACKET_STATISTICS on TPACKET_V1. Reading resets the counters.
        count, drops = struct.unpack("=II", sock.getsockopt(263, 6, 8))
        stats[port] = {"packets": count, "drops": drops}
    return frames, stats


def probe(names, sockets, a, b, ident):
    src, dst = IP[a], IP[b]
    route = json.loads(run(*ns(names, a, "ip", "-j", "-4", "route", "get", dst)))[0]
    direct = route["dev"] == "eth1" and route.get("prefsrc") == src and not route.get("gateway")
    need(direct, f"Non-direct path {a} -> {b}")
    start = counters(names, PORTS[a])
    cmd = ns(names, a, "ping", "-4", "-n", "-I", "eth1", "-e", str(ident), "-c", "1", "-W", "4", dst)
    ping = subprocess.run(cmd, capture_output=True, text=True, timeout=12)
    reply = ping.returncode == 0
    need(ping.returncode in (0, 1) and f"1 packets transmitted, {int(reply)} received" in ping.stdout,
         "Cannot interpret ping: " + ping.stderr)
    time.sleep(0.1)
    end = counters(names, PORTS[a])
    frames, stats = read_frames(sockets)
    req = [x for x in frames if x["type"] == "echo" and
           (x["src"], x["dst"], x["ident"], x["seq"]) == (src, dst, ident, 1)]
    return {"from": a, "to": b, "direct": direct, "route": route, "icmpId": ident, "icmpSeq": 1,
            "ingressBefore": start, "ingressAfter": end, "ingressDelta": end - start,
            "echoIn": sum(f["port"] == PORTS[a] and f["flow"] == "in" for f in req),
            "echoOut": sum(f["port"] == PORTS[b] and f["flow"] == "out" for f in req),
            "reply": reply, "pingExit": ping.returncode, "ping": ping.stdout,
            "captureStatistics": stats, "frames": frames}


def observe(case, mode, run_id):
    m, scripts = read_fixture(case)
    with topology(scripts) as names, contextlib.ExitStack() as stack:
        pre, vlans = snapshot(names, m)
        if mode == "static":
            for a, b in DIRECTIONS:
                run(*ns(names, a, "ip", "neigh", "replace", IP[b], "lladdr", pre[b]["eth1"]["address"],
                        "nud", "permanent", "dev", "eth1"))
        neighbours = {h: json.loads(run(*ns(names, h, "ip", "-j", "-4", "neigh", "show"))) for h in PORTS}
        sockets = listeners(names, stack)
        start = utc()
        probes = [probe(names, sockets, a, b, i) for i, (a, b) in enumerate(DIRECTIONS, 5001)]
        post, vlans_after = snapshot(names, m)
        complete = all(item["drops"] == 0 for p in probes for item in p["captureStatistics"].values())
        return {"version": "0.5", "collectorVersion": "0.5", "backend": "linux-netns",
                "case": case, "mode": mode, "modelSha256": m["modelSha256"],
                "checksSha256": digest((LAB / "checks.json").read_bytes()), "runId": run_id,
                "observedAt": start, "finishedAt": utc(), "kernel": os.uname().release,
                "collectorSha256": digest(Path(__file__).read_bytes()),
                "initSha256": {k: digest(v) for k, v in scripts.items()},
                "tools": {"python": sys.version.split()[0], "ip": run("ip", "-V").strip(),
                          "bridge": run("bridge", "-V").strip(), "ping": run("ping", "-V").splitlines()[0]},
                "healthBefore": True, "healthAfter": pre == post, "interfacesBefore": pre, "interfacesAfter": post,
                "bridgeVlans": vlans, "bridgeVlansAfter": vlans_after, "neighboursBefore": neighbours,
                "captureComplete": complete, "probes": probes}


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--isolated-vm", action="store_true", required=True)
    ap.add_argument("--output", type=Path, required=True, help="New directory for the four measurements")
    args = ap.parse_args()
    need(os.geteuid() == 0 and hasattr(os, "setns"), "Need root and Python 3.12+ in a disposable VM")
    need(socket.if_nameindex() == [(1, "lo")], "Refusing to run with a non-loopback interface")
    os.environ["LC_ALL"] = "C"
    args.output.mkdir(mode=0o700, exist_ok=False)
    run_id = "hnd05-" + os.urandom(12).hex()
    for mode in ("static", "dynamic"):
        (args.output / mode).mkdir()
        for case in ("before", "after"):
            print("Measuring", mode, case, flush=True)
            result = observe(case, mode, run_id)
            dest = args.output / mode / (case + ".json")
            with dest.open("x", encoding="utf-8") as handle:
                json.dump(result, handle, indent=2)
                handle.write("\n")
            need(result["healthAfter"] and result["captureComplete"], "Incomplete run")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as err:
        sys.exit(f"{err}: {err.stderr.decode(errors='replace')}")
