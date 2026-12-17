"""HND の設計ファイルを検査・比較する。機器への接続や配備は行わない。"""
import argparse
import json
from pathlib import Path
import subprocess

from hierarchy.expand import Compiler, load
from lab import build, compare
from . import __version__


def validate_records(records):
    from jsonschema import ValidationError
    from model.check import schema, validate_record, validator

    seen = set()
    for i, record in enumerate(records):
        try:
            validate_record(record)
            key = record["scope"], record["kind"], record["id"]
            if key in seen:
                raise ValueError(f"duplicate (scope, kind, id): {key}")
            seen.add(key)
        except ValidationError as exc:
            # Show the failing constraint for the declared kind, not 45 oneOf branches.
            kind = record.get("kind") if isinstance(record, dict) else None
            if not isinstance(kind, str) or kind not in schema["$defs"]:
                raise ValueError(f"records[{i}]: unknown or missing kind {kind!r}") from exc
            branch = validator.evolve(schema=schema["$defs"][kind])
            detail = next(branch.iter_errors(record), exc)
            raise ValueError(f"records[{i}] {detail.json_path}: {detail.message}") from exc
        except ValueError as exc:
            raise ValueError(f"records[{i}]: {exc}") from exc


def validate(args):
    data = compare.decode(args.file.read_bytes())
    records = data if isinstance(data, list) else [data]
    if not records:
        raise ValueError("expected at least one record")
    validate_records(records)
    return {"valid": True, "records": len(records)}, 0


def expand(args):
    report = Compiler().run(load(args.file, verify=build.verify_cue))
    validate_records(report["records"])
    levels = {item["level"] for item in report["findings"]}
    return report, 1 if "fail" in levels else 2 if "unknown" in levels else 0


def compile_lab(args):
    files = build.render(args.case, build.read(args.case, args.file))
    # Never update a previous deployment in place.
    args.out.mkdir(parents=True, exist_ok=False)
    for relative, text in files.items():
        dest = args.out / relative
        dest.parent.mkdir(exist_ok=True)
        with dest.open("xb") as stream:
            stream.write(text.encode("utf-8"))
    return {"case": args.case, "out": str(args.out), "files": sorted(files)}, 0


def compare_designs(args):
    result = compare.diff(args.pin, args.reports, args.baseline, args.candidate,
                          designs=(args.before, args.after))
    return result, {"pass": 0, "fail": 1, "unknown": 2}[result["decision"]]


def parser():
    cli = argparse.ArgumentParser(
        prog="hnd", description=__doc__, allow_abbrev=False,
        epilog="終了値 0 正常・警告のみ、1 違反あり、2 入力エラーまたは未判定。",
    )
    cli.add_argument("--version", action="version", version=f"HND {__version__}")
    commands = cli.add_subparsers(required=True)

    def command(name, handler, summary):
        p = commands.add_parser(name, help=summary, description=summary, allow_abbrev=False)
        p.set_defaults(handler=handler)
        return p

    p = command("validate", validate, "正規化レコードまたはその配列を検査する")
    p.add_argument("file", type=Path, metavar="FILE.json")

    p = command("expand", expand, "階層と公開契約を展開し、サービスとタグの対応を検査する")
    p.add_argument("file", type=Path, metavar="FILE.cue")

    p = command("build", compile_lab, "3端末の access VLAN 設計から containerlab 用の構成を生成する")
    p.add_argument("file", type=Path, metavar="FILE.cue")
    p.add_argument("--case", required=True, choices=build.CASES, help="ラボを識別する版")
    p.add_argument("--out", required=True, type=Path, metavar="DIR", help="新規の出力先ディレクトリ")

    p = command("compare", compare_designs, "3端末の access VLAN 設計を同じ基準要件で比較する")
    p.add_argument("before", type=Path, metavar="BEFORE.cue")
    p.add_argument("after", type=Path, metavar="AFTER.cue")
    p.add_argument("--baseline", type=Path, required=True, metavar="FILE", help="基準要件の JSON")
    p.add_argument("--pin", required=True, metavar="HEX", help="独立して固定した基準要件の SHA-256")
    p.add_argument("--candidate", type=Path, metavar="FILE", help="候補要件の JSON を別枠で検査")
    mode = p.add_mutually_exclusive_group(required=True)
    mode.add_argument("--static", action="store_true", help="VLAN 所属から予測")
    mode.add_argument("--reports", type=Path, nargs=2, metavar=("BEFORE.json", "AFTER.json"),
                      help="両版の方向別観測を照合")
    return cli


def main():
    args = parser().parse_args()
    try:
        result, code = args.handler(args)
    except (ValueError, KeyError, TypeError, OSError, IndexError, AttributeError,
            OverflowError, RecursionError, subprocess.SubprocessError) as exc:
        result, code = {"decision": "unknown", "error": str(exc)}, 2
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return code


if __name__ == "__main__":
    raise SystemExit(main())
