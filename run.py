"""Offline acceptance suite. No deployment, no container or host changes."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
PIN = "8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269"
PY = [sys.executable, "-B"]


def call(*args, expected=0, capture=False):
    r = subprocess.run(list(args), cwd=ROOT, text=True, encoding="utf-8",
                       stdout=subprocess.PIPE if capture else None)
    if r.returncode != expected:
        raise SystemExit(f"unexpected exit {r.returncode} (expected {expected}): {args}\n{r.stdout or ''}")
    return r.stdout


def compare(name, args):
    raw=call(*PY, "lab/compare.py", "--pin", PIN, *args, capture=True, expected=1)
    data=json.loads(raw)
    if data!=json.loads((ROOT/name).read_bytes()):
        raise SystemExit("Unexpected result for "+name)
    print(f'{name}  判定 {data["decision"]}  新規違反 {data["newViolations"]}  '
          f'転送追加 {data["added"]}  要件外の変化 {len(data["uncoveredChanges"])}  '
          f'比較不能 {data["unknownDirections"]}',flush=True)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--clab-schema", type=Path, help="path to upstream v0.83.0 JSON schema")
    parser.add_argument("--validate-clab",action="store_true",help="run containerlab validate without deployment")
    args=parser.parse_args()
    if hashlib.sha256((ROOT/"lab/checks.json").read_bytes()).hexdigest()!=PIN:
        raise SystemExit("配布例の基準要件と一致しません")
    call(*PY,"model/check.py")
    call(*PY,"hierarchy/check.py")
    for case in ("before", "after"):
        actual = call(*PY, "hierarchy/expand.py", f"hierarchy/{case}.cue", capture=True)
        path = ROOT / "results" / f"parent-{case}.json"
        if json.loads(actual) != json.loads(path.read_bytes()):
            raise SystemExit(f"Unexpected hierarchy result for {path.name}")
    call(*PY,"-m","unittest","discover","-s","lab")
    if shutil.which("cue"):
        for fixture in ("lab","hierarchy"):
            for case in ("before","after"):
                call("cue","vet","-c",f"{fixture}/{case}.cue")
        print("CUE 4 ファイルを個別に照合しました",flush=True)
    else:
        print("CUE CLI なし。JSON 具体値のみを検査しました",flush=True)
    compare("lab/expected-static.json",["--static"])
    for mode in ("static","dynamic"):
        compare(f"results/{mode}.json",["--reports",f"measurement/{mode}/before.json",
                f"measurement/{mode}/after.json","--candidate","lab/candidate.json"])
    if args.clab_schema:
        call(*PY,"lab/check_clab_schema.py",str(args.clab_schema.resolve()))
    if args.validate_clab:
        for case in ("before","after"):
            call("containerlab","validate","-t",f"lab/out/{case}/lab.clab.yml")
    print("検算完了。例に含めた違反・未判定も期待値に一致しました。")


if __name__ == "__main__":
    main()
