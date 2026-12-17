"""Reconcile the linux-netns summaries with their original frame and interface evidence."""
from datetime import datetime
import hashlib
if __package__:
    from .build import ROOT, PORTS, HOSTS, require
else:
    from build import ROOT, PORTS, HOSTS, require


def stamp(value):
    return datetime.fromisoformat(value.replace("Z","+00:00"))


def check_run(r, m, bundle):
    start,end=stamp(r["observedAt"]),stamp(r["finishedAt"])
    require(end >= start and end.utcoffset()==start.utcoffset(), "invalid time range")
    collector=ROOT.parent/"measurement"/"collect.py"
    require(r["collectorSha256"] == hashlib.sha256(collector.read_bytes()).hexdigest(), "collector mismatch")
    for node in ("leaf", *HOSTS):
        script=bundle["init/"+node+".sh"]
        require(r["initSha256"][node]==hashlib.sha256(script.encode()).hexdigest(), "init hash mismatch")
    interfaces=r["interfacesBefore"]
    require(interfaces==r["interfacesAfter"], "interfaces changed")
    leaf=interfaces["leaf"]
    require(leaf["vlanFiltering"]==1 and type(leaf["vlanFiltering"]) is int, "filtering off")
    for h,p in m["switchPort"].items():
        host=interfaces[h]
        require(host["ipv4"]==[m["addresses"][h]] and leaf[p]["master"]=="br0", "interface mismatch")
        for dev in (host["eth1"],leaf["br0"],leaf[p]):
            require({"UP","LOWER_UP"} <= set(dev["flags"]), "interface down")
        require(host["eth1"]["link_index"]==leaf[p]["ifindex"] and
                host["eth1"]["ifindex"]==leaf[p]["link_index"], "wrong veth")
        if r["mode"]=="static":
            for other in HOSTS:
                if other==h:
                    continue
                addr=m["addresses"][other].split("/")[0]
                entries=[x for x in r["neighboursBefore"][h] if x["dst"]==addr and x["dev"]=="eth1"]
                require(len(entries)==1 and entries[0]["lladdr"]==interfaces[other]["eth1"]["address"]
                        and "PERMANENT" in entries[0]["state"], "bad static neighbor")
        else:
            require(r["neighboursBefore"][h]==[], "stale neighbor")
    require(all(r["tools"][name] for name in ("ip","bridge","ping","python")), "missing tool versions")


def check_probe(p,m):
    src,dst=[m["addresses"][p[k]].split("/")[0] for k in ("from","to")]
    route=p["route"]
    require(route["dev"]=="eth1" and not route.get("gateway") and
            route["prefsrc"]==src and route["dst"]==dst, "route evidence inconsistent")
    require(type(p["ingressBefore"]) is int and type(p["ingressAfter"]) is int and
            0 <= p["ingressBefore"] <= p["ingressAfter"] and
            p["ingressAfter"]-p["ingressBefore"] == p["ingressDelta"], "ingress mismatch")
    require(type(p["pingExit"]) is int and p["pingExit"] == int(not p["reply"])
            and f'1 packets transmitted, {int(p["reply"])} received' in p["ping"], "ping mismatch")
    require(type(p["frames"]) is list and type(p["icmpSeq"]) is int and p["icmpSeq"]==1,
            "invalid frame log")
    require(set(p["captureStatistics"])==set(PORTS), "missing interface capture")
    for port,counts in p["captureStatistics"].items():
        require(type(counts["drops"]) is int and counts["drops"]==0 and
                type(counts["packets"]) is int and counts["packets"]>=sum(f["port"]==port for f in p["frames"]),
                "capture loss")
    frames=[f for f in p["frames"] if f["type"]=="echo" and f["src"]==src and f["dst"]==dst and
            f["ident"]==p["icmpId"] and f["seq"]==p["icmpSeq"]]
    for key,role,flow in [("echoIn","from","in"),("echoOut","to","out")]:
        port=m["switchPort"][p[role]]
        require(sum(f["port"]==port and f["flow"]==flow for f in frames)==p[key],
                "frame count mismatch: "+key)
