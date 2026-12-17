import copy
import hashlib
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

import compare
from build import CASES, ROOT

PIN="8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269"
MEASURE=ROOT.parent/"measurement"


def paths(mode):
    return [MEASURE/mode/(case+".json") for case in CASES]


class Compare(unittest.TestCase):
    def test_static(self):
        r=compare.diff(PIN)
        self.assertEqual(r["newViolations"],2)
        self.assertEqual((r["added"],r["removed"],r["linkChanges"]),(4,0,[]))
        self.assertEqual(r["uncoveredChanges"],[("h2","h3"),("h3","h2")])
        self.assertEqual(json.loads(json.dumps(r)),json.loads((ROOT/"expected-static.json").read_bytes()))

    def test_replay(self):
        r=compare.diff(PIN,paths("static"))
        self.assertEqual((r["beforeStatus"],r["afterStatus"],r["decision"]),("pass","fail","fail"))
        self.assertEqual((r["newViolations"],r["added"],r["unknownDirections"]),(2,4,0))

    def test_arp_is_not_echo(self):
        r=compare.diff(PIN,paths("dynamic"))
        self.assertEqual((r["beforeStatus"],r["decision"],r["unknownDirections"]),("unknown","fail",4))
        self.assertEqual(r["newViolations"],0)
        self.assertEqual(sum(p["change"]=="newly-confirmed-failure" for p in r["requirements"]),2)
        for p in r["directions"]:
            if "h3" in (p["from"],p["to"]):
                self.assertEqual(p["before"]["reason"],"no-echo-at-ingress")

    def test_return_loss_does_not_prove_isolation(self):
        m=compare.model("after")
        r=json.loads(paths("static")[1].read_bytes())
        # Synthetic summary with a lost return packet. Forward delivery is still a violation.
        r.update(backend="containerlab",imageId="sha256:"+"0"*64,containerlabVersion="0.83.0")
        for p in r["probes"]:
            if "h3" in (p["from"],p["to"]):
                p["reply"]=False
        obs=compare.observed(r,"after",m,PIN)
        self.assertTrue(obs["h1","h3"]["delivered"])
        self.assertTrue(obs["h3","h1"]["delivered"])

    def test_no_change_control_and_missing_proof(self):
        m=compare.model("before")
        r=json.loads(paths("static")[0].read_bytes())
        before=compare.observed(r,"before",m,PIN)
        q=compare.requirements(ROOT/"checks.json",PIN)[1]
        self.assertEqual(compare.evaluate(q,[before,before])["decision"],"pass")
        self.assertEqual(compare.evaluate(q,[compare.observed(
            json.loads(paths("dynamic")[0].read_bytes()),"before",m,PIN),before])["decision"],"unknown")

    def test_candidate_cannot_hide_regression(self):
        for reports in [None,paths("static")]:
            r=compare.diff(PIN,reports,candidate=ROOT/"candidate.json")
            self.assertEqual(r["decision"],"fail")
            self.assertEqual((r["newViolations"],r["candidate"]["afterStatus"]),(2,"pass"))
            self.assertEqual(len(r["candidate"]["changes"]),2)

    def test_approval_required(self):
        for pin in [None,"","0"*64]:
            with self.assertRaises(ValueError):
                compare.diff(pin)
        with self.assertRaisesRegex(ValueError,"baseline digest"):
            compare.diff(PIN,baseline=ROOT/"candidate.json")

    def test_swapped_experiments(self):
        for reports in [paths("static")[::-1],[paths("static")[0],paths("dynamic")[1]]]:
            with self.assertRaises(ValueError):
                compare.diff(PIN,reports)

    def test_bad_evidence(self):
        m=compare.model("before")
        r=json.loads(paths("static")[0].read_bytes())
        for field in ("modelSha256","observedAt","runId","kernel","captureComplete","bridgeVlans",
                      "bridgeVlansAfter","healthBefore","healthAfter","checksSha256","collectorVersion"):
            with self.subTest(field=field):
                invalid=copy.deepcopy(r)
                del invalid[field]
                with self.assertRaises((KeyError,ValueError)):
                    compare.observed(invalid,"before",m,PIN)
        mutations=[
            lambda x: x["bridgeVlans"][2]["vlans"][0].update(vlan=10),
            lambda x: x["bridgeVlansAfter"][2]["vlans"][0].update(flags=["PVID"]),
            lambda x: x["bridgeVlans"].append(x["bridgeVlans"][0]),
            lambda x: x["probes"].pop(),
            lambda x: x["probes"].__setitem__(5,x["probes"][0]),
            lambda x: x["probes"][0].update(ingressDelta=True),
            lambda x: x["probes"][0].update(ingressDelta=0),
            lambda x: x["probes"][0].update(direct=False),
            lambda x: x["probes"][2].update(reply=True),
            lambda x: x["probes"][2].update(echoOut=1),
            lambda x: x["probes"][2].update(frames=[]),
            lambda x: x["probes"][2]["captureStatistics"]["eth1"].update(drops=1),
            lambda x: x.update(healthAfter=False),
            lambda x: x.update(observedAt="not-a-date"),
            lambda x: x.update(modelSha256="0"*64),
            lambda x: x.update(checksSha256="0"*64)]
        for i,mutate in enumerate(mutations):
            with self.subTest(i=i):
                invalid=copy.deepcopy(r)
                mutate(invalid)
                with self.assertRaises((KeyError,ValueError)):
                    compare.observed(invalid,"before",m,PIN)

    def test_cli_rejects_missing_or_inconsistent_bridge(self):
        with TemporaryDirectory() as d:
            path=Path(d)/"incomplete.json"
            for change in ("missing","wrong"):
                bad=json.loads(paths("static")[0].read_bytes())
                if change=="missing":
                    del bad["bridgeVlans"]
                else:
                    bad["bridgeVlans"][2]["vlans"][0]["vlan"]=10
                path.write_text(json.dumps(bad))
                r=subprocess.run([sys.executable,"-B",str(ROOT/"compare.py"),"--pin",PIN,
                                  "--reports",str(path),str(paths("static")[1])],capture_output=True)
                self.assertEqual(r.returncode,2)
                self.assertEqual(json.loads(r.stdout)["decision"],"unknown")

    def test_conflicts_and_coverage(self):
        obj=json.loads((ROOT/"checks.json").read_bytes())
        with TemporaryDirectory() as d:
            p=Path(d)/"q.json"
            obj["requests"][0]["direction"]="forward"
            p.write_text(json.dumps(obj))
            self.assertEqual(len(compare.requirements(p)[1]),3)
            changes=compare.diff(PIN,candidate=p)["candidate"]["changes"]
            self.assertEqual(len(changes),1)
            self.assertEqual(changes[0]["after"],None)
            obj["requests"].append(dict(obj["requests"][0],id="conflict",expect="deny"))
            p.write_text(json.dumps(obj))
            with self.assertRaises(ValueError):
                compare.requirements(p)
            self.assertEqual(compare.diff(PIN,candidate=p)["decision"],"fail")
