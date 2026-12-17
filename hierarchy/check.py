"""Regression tests for the HND tagged boundary profile."""
import copy
import json
import shutil
import subprocess
import sys
import unittest
from pathlib import Path

from expand import Compiler, load

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from model.check import validate_record

SUBJECT = "/:fabric:link:interArea"
ENDS = ["/areaA/rack:lan:leaf.eth2", "/areaB/rack:lan:leaf.eth2"]


def compile_example(doc):
    result = Compiler().run(doc)
    for record in result["records"]:
        validate_record(record)
    return result


class Cases(unittest.TestCase):
    def setUp(self):
        self.doc = load(HERE / "before.cue")
        root = self.doc["root"]
        self.link = root["networks"]["fabric"]["links"]["interArea"]
        self.rack = self.doc["templates"]["rack"]
        self.lan = self.rack["networks"]["lan"]
        self.area = root["modules"]["areaA"]["body"]
        self.up = self.area["exports"]["uplink"]

    def codes(self):
        return {x["code"] for x in compile_example(self.doc)["findings"]}

    def test_binding_and_reuse(self):
        result = compile_example(self.doc)
        self.assertEqual(result["findings"], [])
        self.assertEqual(result["links"], {SUBJECT: ENDS})
        self.assertEqual(len(result["records"]), 5)
        a = result["bindings"]["/areaA:export:uplink"]
        self.assertEqual(a["trace"], ["/areaA:export:uplink", "/areaA/rack:export:up", ENDS[0]])
        self.assertEqual(a["aliases"], {"management": "control"})
        self.assertEqual(a["actual"], {"management": 120})

    def test_deleted_pair(self):
        old = compile_example(self.doc)
        self.link["services"].clear()
        after = load(HERE / "after.cue")
        self.assertEqual(self.doc, after)
        new = compile_example(after)
        self.assertEqual(old["bindings"], new["bindings"])
        self.assertEqual(old["links"], new["links"])
        # The serialized, independently validated link record must retain the lost pairing.
        records = json.loads(json.dumps(old["records"]))
        services = next(r["spec"]["services"] for r in records if r["kind"] == "topology")
        self.assertEqual(services, [{"id": "mgmt", "from": "management", "to": "admin"}])
        services.clear()
        self.assertEqual(records, new["records"])
        self.assertEqual(new["findings"], [dict(level="warning", code="unmapped-common-tag",
                                                 subject=SUBJECT, vid=120, endpoints=ENDS)])

        # An absent field gives no evidence of an intentional removal.
        del self.link["services"]
        with self.assertRaises(ValueError):
            compile_example(self.doc)

    def test_private(self):
        self.area.pop("modules")
        self.up["endpoint"] = None
        del self.up["services"]
        result = compile_example(self.doc)
        self.assertEqual(self.codes(), {"private", "hidden-endpoint"})
        self.assertTrue(all(x["level"] == "unknown" for x in result["findings"]))
        self.assertIsNone(result["bindings"]["/areaA:export:uplink"]["actual"])
        contract = self.up["contract"]
        contract["trunk"]["tagged"] = [121]
        contract["services"]["management"]["vid"] = 121
        self.assertIn("peer-contract", self.codes())

    def test_internal_rename(self):
        ports = self.lan["nodes"]["leaf"]["ports"]
        ports["eth3"] = ports.pop("eth2")
        self.rack["exports"]["up"]["endpoint"] = "leaf.eth3"
        result = compile_example(self.doc)
        self.assertEqual(result["links"][SUBJECT], [s.replace("eth2", "eth3") for s in ENDS])
        self.assertEqual(result["findings"], [])

    def test_one_side_drift(self):
        local = copy.deepcopy(self.rack)
        local["networks"]["lan"]["vlans"]["mgmt"]["vid"] = 121
        self.area["modules"]["rack"] = {"body": local}
        self.assertEqual(self.codes(), {"trunk", "service-tag", "peer-tag"})
        bindings = compile_example(self.doc)["bindings"]
        self.assertEqual(bindings["/areaB:export:uplink"]["actual"], {"admin": 120})

    def test_service_swap_same_tag_set(self):
        # Isolate one export and swap the two guaranteed services' internal VLANs.
        self.doc["root"] = self.rack
        self.lan["vlans"]["guest"] = {"vid": 130}
        self.lan["nodes"]["leaf"]["ports"]["eth2"]["sw"]["trunk"]["tagged"].append("guest")
        export = self.rack["exports"]["up"]
        export["services"]["visitor"] = {"vlan": "guest"}
        export["contract"]["trunk"]["tagged"].append(130)
        export["contract"]["services"]["visitor"] = {"vid": 130}
        self.assertEqual(self.codes(), set())
        export["services"] = {"control": {"vlan": "guest"}, "visitor": {"vlan": "mgmt"}}
        self.assertEqual(self.codes(), {"service-tag"})
        self.assertEqual(len(compile_example(self.doc)["findings"]), 2)

    def test_missing_real_tag(self):
        self.lan["nodes"]["leaf"]["ports"]["eth2"]["sw"]["trunk"]["tagged"].clear()
        self.assertEqual(self.codes(), {"trunk", "service-tag", "peer-tag"})

    def test_broken_alias_contract(self):
        self.up["contract"]["services"]["management"]["vid"] = 121
        self.up["contract"]["trunk"]["tagged"] = [121]
        self.assertEqual(self.codes(), {"alias-tag", "trunk", "service-tag", "peer-contract"})

    def test_private_or_missing_reference(self):
        for endpoint in ["@areaA.rack.up", "@rack.up", "@areaA.missing", "leaf.eth2"]:
            with self.subTest(endpoint=endpoint), self.assertRaises(ValueError):
                self.link["from"] = endpoint
                compile_example(self.doc)

    def test_wrong_network(self):
        self.rack["networks"]["other"] = {"layer": "l2", "technology": "ethernet"}
        self.rack["exports"]["up"]["network"] = "other"
        with self.assertRaisesRegex(ValueError, "leaf.eth2"):
            compile_example(self.doc)

    def test_unknown_service(self):
        self.link["services"]["mgmt"]["from"] = "control"
        with self.assertRaisesRegex(ValueError, "control"):
            compile_example(self.doc)

    def test_cycle(self):
        self.rack["modules"] = {"next": {"template": "rack"}}
        with self.assertRaisesRegex(ValueError, "recursive template"):
            compile_example(self.doc)

    def test_repeated_endpoint(self):
        self.link["to"] = "@areaA.uplink"
        with self.assertRaisesRegex(ValueError, "already used"):
            compile_example(self.doc)

    def test_unsupported_link(self):
        self.link["direction"] = "forward"
        with self.assertRaisesRegex(ValueError, "symmetric"):
            compile_example(self.doc)

    def test_invalid_vid(self):
        for n in (0, 4095, True):
            with self.subTest(n=n), self.assertRaisesRegex(ValueError, "invalid VID"):
                self.lan["vlans"]["mgmt"]["vid"] = n
                compile_example(self.doc)


def main():
    cue = shutil.which("cue")
    if cue:
        for file in ("before.cue", "after.cue"):
            p = HERE / file
            raw = subprocess.check_output([cue, "export", str(p), "-e", "topology"], timeout=30)
            if json.loads(raw) != load(p):
                raise ValueError(f"{p}: cue export differs")
        print("CUE CLI で 2 版の具体値が一致")
    else:
        print("CUE CLI なし。JSON 形式の具体値だけを検査")
    test = unittest.TextTestRunner().run(unittest.defaultTestLoader.loadTestsFromTestCase(Cases))
    if not test.wasSuccessful():
        raise SystemExit(1)
    print("3 階層・2 インスタンス・1 リンク。変更前の指摘は 0 件。")
    print("親の mgmt 対応を削除。配線変更 0 件、共通タグ 120 の警告 1 件。")
    print(f"{ENDS[0]} ↔ {ENDS[1]}")


if __name__ == "__main__":
    main()
