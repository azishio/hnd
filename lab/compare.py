"""HND v0.5. Offline comparison of one fixed, untagged access bridge.

The requirement is directional delivery to the destination switch port.
A ping reply is an additional round-trip observation, not the delivery predicate.
"""
import argparse
import datetime as dt
import hashlib
import itertools
import json
import re
import subprocess
import sys
from pathlib import Path

if __package__:
    from .audit import check_run, check_probe
    from .build import ROOT, CASES, HOSTS, PORTS, exact, unique, read, render, require
else:
    from audit import check_run, check_probe
    from build import ROOT, CASES, HOSTS, PORTS, exact, unique, read, render, require

PAIRS = tuple(itertools.permutations(HOSTS, 2))
SCOPE = ("/", "lan", "steady", "icmp4", "echo-request")


def decode(raw):
    def invalid(value):
        raise ValueError("invalid JSON number: " + value)
    return json.loads(raw.decode("utf-8"), object_pairs_hook=unique, parse_constant=invalid)


def requirements(path, pin=None):
    raw = Path(path).read_bytes()
    digest = hashlib.sha256(raw).hexdigest()
    if pin is not None:
        require(digest == pin, "baseline digest mismatch")
    obj = decode(raw)
    exact(obj, "version", "scenario", "protocol", "condition", "requests")
    require(obj["version"] == "0.5" and
            (obj["scenario"], obj["protocol"], obj["condition"]) == SCOPE[2:],
            "only steady ICMPv4 echo-request is supported")
    require(type(obj["requests"]) is list and obj["requests"], "empty requirements")
    table, ids = {}, set()
    for row in obj["requests"]:
        exact(row, "id", "from", "to", "direction", "expect")
        a, b, name = row["from"], row["to"], row["id"]
        require(type(name) is str and name.strip() and name not in ids, "duplicate/empty requirement id")
        ids.add(name)
        require((a,b) in PAIRS and row["direction"] in ("both","forward"), "invalid direction or endpoint")
        require(row["expect"] in ("allow","deny"), "invalid expectation")
        for pair in ([(a,b),(b,a)] if row["direction"]=="both" else [(a,b)]):
            require(pair not in table, "duplicate or conflicting requirement for direction")
            table[pair] = (name, row["expect"])
    return digest, table


def model(case):
    return json.loads(render(case, read(case))["mapping.json"])


def access(m, pair):
    p, vids = m["switchPort"], m["accessVids"]
    return vids[p[pair[0]]] == vids[p[pair[1]]]


def static(m):
    return {pair: {"delivered": access(m,pair), "basis":"access-membership"} for pair in PAIRS}


def check_vlans(rows, m):
    require(type(rows) is list, "bridgeVlans must be a list")
    seen = set()
    for row in rows:
        dev = row["ifname"]
        require(dev in (*PORTS,"br0") and dev not in seen, "invalid or duplicate bridge port")
        seen.add(dev)
        entries = row["vlans"]
        if dev == "br0":
            require(entries == [], "unexpected bridge self membership")
            continue
        require(type(entries) is list and len(entries)==1, dev+" must have one VLAN")
        v = entries[0]
        require(type(v["vlan"]) is int and v["vlan"] == m["accessVids"][dev], dev+" PVID mismatch")
        require(type(v["flags"]) is list and sorted(v["flags"])==["Egress Untagged","PVID"],
                dev+" incorrect VLAN flags")
        require("vlanEnd" not in v and "vlan_end" not in v, "VID ranges unsupported")
    require(set(PORTS) <= seen, "missing bridge port")


def observed(r, case, m, digest, bundle=None):
    require(r["case"]==case and r["modelSha256"]==m["modelSha256"], "unexpected revision")
    require(r["checksSha256"]==digest, "different baseline for measurement")
    require(r["backend"] in ("linux-netns","containerlab") and r["mode"] in ("static","dynamic"),
            "unsupported backend/neighbor mode")
    require(r["version"]=="0.5" and r["collectorVersion"]=="0.5", "unsupported evidence version")
    for key in ("runId","observedAt","kernel"):
        require(type(r[key]) is str and r[key].strip(), "missing "+key)
    stamp = dt.datetime.fromisoformat(r["observedAt"].replace("Z","+00:00"))
    require(stamp.utcoffset()==dt.timedelta(0) and "T" in r["observedAt"], "UTC timestamp required")
    if r["backend"] == "containerlab":
        require(type(r["imageId"]) is str and re.fullmatch("sha256:[a-f0-9]{64}",r["imageId"])
                and r["containerlabVersion"] in ("0.83.0","v0.83.0"), "image/version mismatch")
    for key in ("healthBefore","healthAfter","captureComplete"):
        require(r[key] is True, "incomplete: "+key)
    for key in ("bridgeVlans","bridgeVlansAfter"):
        check_vlans(r[key],m)
    if r["backend"]=="linux-netns":
        check_run(r, m, bundle if bundle is not None else render(case, read(case)))
    require(type(r["probes"]) is list and len(r["probes"])==len(PAIRS), "need six directions")
    out = {}
    for row in r["probes"]:
        a,b = pair = row["from"],row["to"]
        require(pair in PAIRS and pair not in out, "duplicate or unexpected direction")
        require(row["direct"] is True and type(row["reply"]) is bool, "bad route or ping evidence")
        count, entered, left = (row[k] for k in ("ingressDelta","echoIn","echoOut"))
        require(all(type(n) is int for n in (count,entered,left)) and
                count >= entered and count > 0 and 0 <= left <= entered <= 1, "invalid counters")
        require(not row["reply"] or left==1, "reply without observed echo")
        require(type(row["icmpId"]) is int and 1 <= row["icmpId"] <= 65535, "bad ICMP id")
        if r["backend"]=="linux-netns":
            check_probe(row,m)
        item = {"delivered": None, "reply":row["reply"], "basis":"echo-request",
                "echoIn":entered, "echoOut":left, "ingressDelta":count}
        if entered == 0:
            item["reason"] = "no-echo-at-ingress"
        elif left == 1:
            item["delivered"] = True
        elif access(m,pair):
            item["reason"] = "same-vlan-loss"
        else:
            item["delivered"] = False
        out[pair]=item
    # Require working probes on both ends of the reference pair before
    # using absence as evidence of isolation. Positive observations stand.
    if not all(out[p]["reply"] for p in (("h1","h2"),("h2","h1"))):
        for row in out.values():
            if row["delivered"] is False:
                row.update(delivered=None,reason="positive-control-failed")
    return out


def classify(before,after):
    if after=="unknown":
        return "indeterminate"
    if before=="unknown":
        return "newly-confirmed-failure" if after=="fail" else "baseline-unknown"
    return {("pass","pass"):"maintained",("fail","pass"):"resolved",
            ("pass","fail"):"regression",("fail","fail"):"existing"}[before,after]


def evaluate(plan, observations):
    rows = []
    for pair,(name,expect) in sorted(plan.items()):
        scores = []
        for obs in observations:
            value = obs[pair]["delivered"]
            scores.append("unknown" if value is None else
                          "pass" if value==(expect=="allow") else "fail")
        rows.append({"id":name,"from":pair[0],"to":pair[1],"expect":expect,
                     "before":scores[0],"after":scores[1],"change":classify(*scores)})
    def status(values):
        return "fail" if "fail" in values else "unknown" if "unknown" in values else "pass"
    a,b = [status({row[k] for row in rows}) for k in CASES]
    gate = "fail" if b=="fail" else "unknown" if "unknown" in (a,b) or any(
        r["before"]=="unknown" for r in rows) else "pass"
    return {"requirements":rows, "newViolations":sum(r["change"]=="regression" for r in rows),
            "beforeStatus":a,"afterStatus":b,"decision":gate}


def diff(pin, reports=None, baseline=ROOT/"checks.json", candidate=None, *, designs=None):
    require(type(pin) is str and re.fullmatch("[a-f0-9]{64}",pin), "approved baseline SHA-256 required")
    digest, q = requirements(baseline, pin)
    paths = (None, None) if designs is None else designs
    require(len(paths) == 2, "two designs required")
    bundles = [render(c, read(c, path)) for c, path in zip(CASES, paths)]
    models = [json.loads(bundle["mapping.json"]) for bundle in bundles]
    result = {"version":"0.5","checksSha256":digest,"revisions":[m["modelSha256"] for m in models],
              "scope":dict(zip(("instance","network","scenario","protocol","condition"),SCOPE))}
    if reports is None:
        result["basis"]="static-access-membership"
        obs=[static(m) for m in models]
    else:
        require(len(reports)==2, "two reports required")
        data = [decode(Path(p).read_bytes()) for p in reports]
        obs = [observed(r, c, m, digest, bundle)
               for r, c, m, bundle in zip(data, CASES, models, bundles)]
        keys=["backend","mode","collectorVersion","runId","kernel"]
        if data[0]["backend"]=="linux-netns":
            keys.extend(["tools","collectorSha256"])
        if data[0]["backend"]=="containerlab":
            keys.extend(["imageId","containerlabVersion"])
        require(all(data[0][k]==data[1][k] for k in keys), "incompatible measurements")
        result.update(basis="directional-echo", experiment={k:data[0][k] for k in keys},
                      observedAt=[r["observedAt"] for r in data])
    result.update(evaluate(q,obs))
    changes=[]
    for pair in PAIRS:
        a,b=[o[pair]["delivered"] for o in obs]
        change = ("unknown" if None in (a,b) else "unchanged" if a==b else "added" if b else "removed")
        changes.append({"from":pair[0],"to":pair[1],"requirement":q.get(pair,(None,))[0],
                        "change":change,"before":obs[0][pair],"after":obs[1][pair]})
    result.update(directions=changes,
                  added=sum(r["change"]=="added" for r in changes),
                  removed=sum(r["change"]=="removed" for r in changes),
                  uncoveredChanges=[(r["from"],r["to"]) for r in changes if not r["requirement"]
                                    and r["change"] in ("added","removed")],
                  unknownDirections=sum(r["change"]=="unknown" for r in changes))
    if result["decision"]=="pass" and result["unknownDirections"]:
        result["decision"]="unknown"
    result["accessPortChanges"]=[{"port":"leaf."+p,"before":v,"after":models[1]["accessVids"][p]}
           for p,v in models[0]["accessVids"].items() if v!=models[1]["accessVids"][p]]
    result["linkChanges"]=[{"link":k,"before":v,"after":models[1]["links"][k]}
           for k,v in models[0]["links"].items() if v!=models[1]["links"][k]]
    if candidate is not None:
        try:
            h, other = requirements(candidate)
            result["candidate"]={"checksSha256":h, **evaluate(other,obs),
                                 "changes":[{"from":p[0],"to":p[1],"before":q.get(p),"after":other.get(p)}
                                            for p in PAIRS if q.get(p)!=other.get(p)]}
        except (OSError,ValueError,TypeError,KeyError) as err:
            result["candidate"]={"decision":"unknown","error":str(err)}
            if result["decision"]=="pass":
                result["decision"]="unknown"
    return result


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    group=parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--static",action="store_true")
    group.add_argument("--reports",nargs=2,metavar=("BEFORE","AFTER"))
    parser.add_argument("--pin",help="approved SHA-256 of baseline file (required)")
    parser.add_argument("--baseline",type=Path,default=ROOT/"checks.json")
    parser.add_argument("--candidate",type=Path)
    args=parser.parse_args()
    try:
        result=diff(args.pin,args.reports,args.baseline,args.candidate)
    except (ValueError,KeyError,TypeError,OSError,OverflowError,AttributeError,IndexError,subprocess.SubprocessError) as exc:
        result={"decision":"unknown","error":str(exc)}
    print(json.dumps(result,ensure_ascii=False,indent=2))
    return {"pass":0,"fail":1,"unknown":2}[result["decision"]]


if __name__=="__main__":
    sys.exit(main())
