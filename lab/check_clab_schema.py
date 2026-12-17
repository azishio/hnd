"""Optional check with the supplied upstream v0.83.0 schema. No network requests."""
import hashlib
import json
from pathlib import Path
import argparse
from jsonschema import Draft7Validator, FormatChecker

expected = "9e47d1ade0422dfb14671715a91805fbc88c282f81e4f719a7df139c5984d536"
p=argparse.ArgumentParser()
p.add_argument("schema", type=Path)
raw=p.parse_args().schema.read_bytes()
if hashlib.sha256(raw).hexdigest()!=expected:
    raise SystemExit("Expected the unmodified schema from containerlab v0.83.0")
validator=Draft7Validator(json.loads(raw),format_checker=FormatChecker())
for revision in ["before","after"]:
    path=Path(__file__).parent / "out" / revision / "lab.clab.yml"
    doc=json.loads(path.read_text(encoding="utf-8"))
    validator.validate(doc)
    del doc["name"]
    if validator.is_valid(doc):
        raise ValueError("Control missing name unexpectedly accepted")
    print(revision,"OK",hashlib.sha256(path.read_bytes()).hexdigest())
