"""End-to-end checks for the public CLI using files outside the repository."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

ROOT = Path(__file__).resolve().parents[1]
PIN = "8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269"
BASE = ("--baseline", "lab/checks.json", "--pin", PIN)
BEFORE, AFTER = "lab/before.cue", "lab/after.cue"
REPORTS = ("--reports", "measurement/static/before.json", "measurement/static/after.json")


class CLI(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.tmp = Path(directory.name)

    def invoke(self, *args, code=0):
        result = subprocess.run(
            [sys.executable, "-B", "-m", "hnd", *args], cwd=ROOT, timeout=60,
            capture_output=True, encoding="utf-8",
        )
        self.assertEqual(result.returncode, code, (args, result.stdout, result.stderr))
        self.assertNotIn("Traceback", result.stderr)
        return json.loads(result.stdout)

    def test_validate_single_and_list(self):
        self.assertEqual(self.invoke("validate", "model/examples.json"), {"valid": True, "records": 45})
        path = self.tmp / "single.json"
        record = json.loads((ROOT / "model/examples.json").read_bytes())[0]
        path.write_text(json.dumps(record), encoding="utf-8")
        self.assertEqual(self.invoke("validate", path)["records"], 1)
        path.write_text(json.dumps([record, record]), encoding="utf-8")
        self.assertIn("duplicate", self.invoke("validate", path, code=2)["error"])
        del record["spec"]["network"]
        path.write_text(json.dumps(record), encoding="utf-8")
        self.assertIn("network", self.invoke("validate", path, code=2)["error"])

    def test_validate_rejects_ambiguous_inputs(self):
        file = self.tmp / "bad.json"
        for invalid in ('{"id":1,"id":2}', '[]', 'null', 'NaN'):
            with self.subTest(invalid=invalid):
                file.write_text(invalid, encoding="utf-8")
                self.assertEqual(self.invoke("validate", file, code=2)["decision"], "unknown")

    def test_expand_contract_and_warning(self):
        self.assertEqual(self.invoke("expand", "hierarchy/after.cue"),
                         json.loads((ROOT / "results/parent-after.json").read_bytes()))
        path = self.tmp / "mismatch.cue"
        raw = (ROOT / "hierarchy/before.cue").read_text(encoding="utf-8")
        path.write_text(raw.replace('"mgmt": {"vid": 120}', '"mgmt": {"vid": 121}'), encoding="utf-8")
        self.assertIn("service-tag", {r["code"] for r in self.invoke("expand", path, code=1)["findings"]})

    def test_compare_uses_custom_paths(self):
        # Reverse the change and alter VID 20 to ensure both files are used.
        first = self.tmp / "original design.cue"
        second = self.tmp / "revised design.cue"
        first.write_bytes((ROOT / AFTER).read_bytes())
        second.write_bytes((ROOT / BEFORE).read_bytes().replace(b'"vid": 20', b'"vid": 30'))
        output = self.invoke("compare", first, second, *BASE, "--static")
        self.assertEqual((output["decision"], output["removed"]), ("pass", 4))
        self.assertEqual(output["accessPortChanges"], [{"port": "leaf.eth3", "before": 10, "after": 30}])

    def test_compare_candidate_does_not_relax_baseline(self):
        result = self.invoke("compare", BEFORE, AFTER, *BASE, "--candidate", "lab/candidate.json",
                             "--static", code=1)
        self.assertEqual((result["decision"], result["candidate"]["afterStatus"]), ("fail", "pass"))
        self.assertEqual(result["newViolations"], 2)

    def test_compare_replays_only_matching_evidence(self):
        result = self.invoke("compare", BEFORE, AFTER, *BASE, *REPORTS, code=1)
        self.assertEqual((result["added"], result["newViolations"]), (4, 2))
        mismatch = self.invoke("compare", BEFORE, BEFORE, *BASE, *REPORTS, code=2)
        self.assertIn("unexpected revision", mismatch["error"])

    def test_compare_checks_init_against_supplied_design(self):
        # Synthetic report for the same isolation experiment on VID 30.
        design = self.tmp / "guest30.cue"
        design.write_bytes((ROOT / BEFORE).read_bytes().replace(b'"vid": 20', b'"vid": 30'))
        out = self.tmp / "bundle"
        self.invoke("build", design, "--case", "before", "--out", out)
        data = json.loads((ROOT / REPORTS[1]).read_bytes())
        data["modelSha256"] = json.loads((out / "mapping.json").read_bytes())["modelSha256"]
        for field in ("bridgeVlans", "bridgeVlansAfter"):
            port = next(entry for entry in data[field] if entry["ifname"] == "eth3")
            port["vlans"][0]["vlan"] = 30
        report = self.tmp / "guest30.json"
        report.write_text(json.dumps(data), encoding="utf-8")
        args = ("compare", design, AFTER, *BASE, "--reports", report, REPORTS[2])
        self.assertIn("init hash mismatch", self.invoke(*args, code=2)["error"])
        data["initSha256"]["leaf"] = hashlib.sha256((out / "init/leaf.sh").read_bytes()).hexdigest()
        report.write_text(json.dumps(data), encoding="utf-8")
        self.assertEqual(self.invoke(*args, code=1)["newViolations"], 2)

    def test_compare_rejects_wrong_pin_or_missing_design(self):
        error = self.invoke("compare", BEFORE, AFTER, "--baseline", "lab/candidate.json",
                            "--pin", PIN, "--static", code=2)
        self.assertIn("digest mismatch", error["error"])
        missing = self.tmp / "missing.cue"
        self.assertIn("missing.cue", self.invoke("compare", BEFORE, missing, *BASE,
                                                "--static", code=2)["error"])

    def test_build_uses_custom_input_and_preserves_existing_output(self):
        path = self.tmp / "revision.cue"
        path.write_bytes((ROOT / BEFORE).read_bytes().replace(b'"vid": 20', b'"vid": 30'))
        out = self.tmp / "nested" / "lab"
        args = ("--case", "after", "--out", out)
        result = self.invoke("build", path, *args)
        self.assertEqual(len(result["files"]), 7)
        mapping = out / "mapping.json"
        self.assertEqual(json.loads(mapping.read_bytes())["accessVids"]["eth3"], 30)
        previous = mapping.read_bytes()
        self.invoke("build", AFTER, *args, code=2)
        self.assertEqual(mapping.read_bytes(), previous)

    def test_invalid_input_has_no_build_side_effects(self):
        out = self.tmp / "lab"
        self.invoke("build", "hierarchy/before.cue", "--case", "before", "--out", out, code=2)
        self.assertFalse(out.exists())
