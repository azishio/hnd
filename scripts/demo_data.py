"""Build or check the static VLAN examples used by the public guide."""
import argparse
from copy import deepcopy
from itertools import product
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from lab import build, compare
from lab.build import require

LAB = ROOT / "lab"
OUTPUT = ROOT / "docs/cases.js"
VLANS = {"staff": 10, "guest": 20}
INITIAL = {"eth1": 10, "eth2": 10, "eth3": 20}


def check_fixture(template, pin):
    """Fail if the diagram, baseline or candidate no longer describes this fixture."""
    vids, hosts, links = build.normalize(template)
    require(vids == INITIAL and tuple(vids) == tuple(INITIAL), "Unexpected initial port order or VIDs")
    require(hosts == {f"h{i}": f"192.0.2.1{i}/24" for i in range(1, 4)}, "Unexpected host addresses")
    require(links == {f"l{i}": (f"eth{i}", f"h{i}") for i in range(1, 4)}, "Unexpected wiring")
    require(template["networks"]["lan"]["vlans"] == {k: {"vid": v} for k, v in VLANS.items()},
            "VLAN names or IDs changed")
    for name, expected in (("checks", "deny"), ("candidate", "allow")):
        _, plan = compare.requirements(LAB / f"{name}.json", pin if name == "checks" else None)
        require(plan == {
            ("h1", "h2"): ("staff", "allow"), ("h2", "h1"): ("staff", "allow"),
            ("h1", "h3"): ("isolation", expected), ("h3", "h1"): ("isolation", expected),
        }, f"Unexpected {name} requirements")


def public_case(report):
    """Keep only the fields read by the guide. It groups both directions of each pair."""
    require(report["basis"] == "static-access-membership" and not report["linkChanges"],
            "Expected a static comparison with fixed wiring")
    rows = report["directions"]
    pairs = {(r["from"], r["to"]): r for r in rows}
    require(len(rows) == len(pairs) == 6 and set(pairs) == set(compare.PAIRS), "Expected all six directions")
    directions = []
    for (src, dst), row in pairs.items():
        reverse = pairs[dst, src]
        require(all(row[k] == reverse[k] for k in ("requirement", "change", "before", "after")),
                f"Asymmetric result for {src} and {dst}")
        item = {k: row[k] for k in ("from", "to", "change", "requirement")}
        for when in ("before", "after"):
            value = row[when]["delivered"]
            require(type(value) is bool, "Incomplete prediction")
            item[when] = {"delivered": value}
        directions.append(item)
    candidate = report["candidate"]
    require(candidate["decision"] in ("pass", "fail"), "Candidate evaluation failed")
    case = {k: report[k] for k in ("decision", "added", "removed", "uncoveredChanges",
                                   "newViolations", "accessPortChanges", "requirements")}
    case["directions"] = directions
    case["candidate"] = {k: candidate[k] for k in ("afterStatus", "decision")}
    return case


def generate():
    template = build.read("before")
    pin = (LAB / "checks.sha256").read_text(encoding="ascii").strip()
    check_fixture(template, pin)
    cases = {}
    with TemporaryDirectory() as tmp:
        after = Path(tmp) / "after.cue"
        for selection in product(VLANS, repeat=3):
            design = deepcopy(template)
            ports = design["networks"]["lan"]["nodes"]["leaf"]["ports"]
            for port, vlan in zip(INITIAL, selection, strict=True):
                ports[port]["sw"]["access"] = vlan
            key = "-".join(str(VLANS[vlan]) for vlan in selection)
            if key == "10-10-10":
                require(design == build.read("after"), "The guide preset no longer matches lab/after.cue")
            after.write_text("package lab\n\ntopology: " + build.dumps(design), encoding="utf-8")
            report = compare.diff(pin, baseline=LAB / "checks.json", candidate=LAB / "candidate.json",
                                  designs=(LAB / "before.cue", after))
            cases[key] = public_case(report)
    require(len(cases) == 8 and not cases["10-10-20"]["accessPortChanges"], "Invalid VLAN case keys")
    return "".join(f"const {name} = " + json.dumps(obj, separators=(",", ":"), allow_nan=False) + ";\n"
                   for name, obj in (("HND_CASES", cases), ("HND_TEMPLATE", template)))


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--write", action="store_true", help="regenerate docs/cases.js")
    args = parser.parse_args()
    require(not OUTPUT.parent.is_symlink() and not OUTPUT.is_symlink(), "Unexpected symlink in docs/")
    expected = generate().encode("utf-8")
    if args.write:
        OUTPUT.write_bytes(expected)
    elif not OUTPUT.is_file() or OUTPUT.read_bytes() != expected:
        sys.exit("Stale or missing docs/cases.js. Run python scripts/demo_data.py --write")
    print("Demo data OK: 8 static comparisons, 6 directions each")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as exc:
        sys.exit(f"Demo data error: {exc}")
