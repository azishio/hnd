"""HND v0.5 の単体構造、固定要件例、複数要素にまたがる関係の検算。"""
import copy
import json
from collections import Counter
from pathlib import Path

from jsonschema import Draft202012Validator as Validator

ROOT = Path(__file__).resolve().parent


def read(name):
    return json.loads((ROOT / name).read_text(encoding="utf-8"))


schema = read("record.schema.json")
registry = read("registry.json")
examples = read("examples.json")
cases = read("cases.json")
validator = Validator(schema)
records = {x["kind"]: x for x in examples}


def expect(value, msg):
    if not value:
        raise ValueError(msg)


def typed(value):
    """ID 付きメンバーの ID は値の一部が異なる場合も一意にする。"""
    if isinstance(value, dict):
        for v in value.values():
            typed(v)
    if isinstance(value, list):
        ids = [r["id"] for r in value if isinstance(r, dict) and "id" in r]
        expect(len(set(ids)) == len(ids), "子要素の ID が重複")
        for v in value:
            typed(v)


def validate_record(record):
    validator.validate(record)
    spec = record["spec"]
    typed(spec)
    if record["kind"] == "responsibility":
        tags = [binding["vid"] for binding in spec["bindings"]]
        expect(len(set(tags)) == len(tags), "同じ保証タグを複数のサービスに割当")
        if "requiresTags" in spec:
            expect(set(tags) <= set(spec["requiresTags"]), "保証タグが requiresTags にない")
    return record


def authorization(rows):
    """既知の認可結果の索引。入力の競合は例外、判定材料の欠測は None。"""
    table = {}
    incomplete = False
    for row in rows:
        validate_record(row)
        expect(row["kind"] == "attachment", "認可の入力型")
        spec = row["spec"]
        if "network" not in spec:
            incomplete = True
            continue
        key = row["scope"], spec["network"], spec["port"], spec["subject"], spec["when"]
        expect(key not in table, "認可キーの競合 " + repr(key))
        table[key] = spec.get("result")
    return None if incomplete else table


def imported(vrf):
    """取込条件に合う宛先集合と、宛先ごとの候補経路 ID を分離する。"""
    if "candidates" not in vrf:
        return None
    typed(vrf["candidates"])
    allowed = set(vrf["importRT"])
    paths = {(r["rd"], r["prefix"], r["id"]) for r in vrf["candidates"]
             if allowed.intersection(r["rt"])}
    return {"destinations": {(rd, prefix) for rd, prefix, _ in paths}, "paths": paths}


def risks(plan):
    if not plan.get("complete") or "risks" not in plan:
        return None
    typed(plan["risks"])
    index = {row["id"]: set(row["domains"]) for row in plan["risks"]}
    if not set(plan["members"]) <= index.keys():
        return None
    return {name: index[name] for name in plan["members"]}


def survivors(plan):
    by_member = risks(plan)
    if by_member is None or "failed" not in plan:
        return None
    return sum(assets.isdisjoint(plan["failed"]) for assets in by_member.values())


def diversity(plan, category="duct"):
    """回線の生存本数から分散を推測しない。対象区分の情報がない回線は未調査。"""
    index = risks(plan)
    if index is None or len(index) < 2:
        return "unknown"
    groups = [{x for x in items if x.startswith(category + ":") and x.split(":", 1)[1]}
              for items in index.values()]
    if any(count > 1 for count in Counter(x for group in groups for x in group).values()):
        return "fail"
    return "pass" if all(groups) else "unknown"


def view(fw, nat, zones):
    """単一 DNAT の例。ゾーンは外部で確定した段階別の対応表を用いる。"""
    if nat["kind"] != "dnat" or fw["zoneStage"] not in zones:
        return None
    dest = nat["original" if fw["addressStage"] == "pre-nat" else "translated"]
    return dest["address"], dest["port"], zones[fw["zoneStage"]]


def normalized(value, rule):
    """登録済みの集合だけを並べ替える。未知の項目・順序列には順序を残す。"""
    if isinstance(value, list):
        data = [normalized(v, rule.get("items", {})) for v in value]
        if rule.get("x-order") == "set":
            data.sort(key=lambda x: json.dumps(x, sort_keys=True))
        return data
    if isinstance(value, dict):
        return {k: normalized(v, rule.get("properties", {}).get(k, {})) for k, v in value.items()}
    return value


def arrays(node):
    if not isinstance(node, dict):
        return
    if node.get("type") == "array":
        yield node
    for child in node.values():
        if isinstance(child, dict):
            yield from arrays(child)
        elif isinstance(child, list):
            for part in child:
                yield from arrays(part)


def structure_checks():
    Validator.check_schema(schema)
    definitions = schema["$defs"]
    expect(len(definitions) == len(examples) == len(registry) == len(cases) == 45, "型数")
    for data in examples, registry, cases:
        expect({x["kind"] for x in data} == definitions.keys(), "型の不足・重複")
    array_specs = list(arrays(definitions))
    for rule in array_specs:
        expect(rule.get("x-order") in ("set", "sequence"), "配列の順序指定なし")
        if rule["x-order"] == "set":
            expect(rule.get("uniqueItems") is True, "集合の重複制約なし")
    missing_count = 0
    for item in registry:
        kind = item["kind"]
        example = validate_record(records[kind])
        shape = definitions[kind]
        expect(item["required"] == shape["properties"]["spec"]["required"], kind)
        expect(item["schemaRef"] == "record.schema.json#/$defs/" + kind, kind)
        expect(shape["title"] == item["title"] and shape["description"] == item["rule"], kind)
        for key in item["required"]:
            invalid = copy.deepcopy(example)
            del invalid["spec"][key]
            expect(not validator.is_valid(invalid), kind + " 必須項目欠落を許容 " + key)
            missing_count += 1
        invalid = copy.deepcopy(example)
        invalid["spec"]["notInProfile"] = True
        expect(not validator.is_valid(invalid), kind + " 未定義の項目を許容")
    print("構造検査　45 型の正常例、必須項目欠落 %d 件、未知フィールド 45 件、配列 %d 件" % (missing_count,len(array_specs)))


OPS = {
    "oneOf": ("許可値", lambda x, t: x in t),
    "contains": ("必須要素", lambda x, t: t in x),
    "atLeast": ("最小値", lambda x, t: x >= t),
    "atMost": ("最大値", lambda x, t: x <= t),
    "minCount": ("最小件数", lambda x, t: len(x) >= t),
    "maxCount": ("最大件数", lambda x, t: len(x) <= t),
}


def evaluate(record, case):
    validate_record(record)
    expect(case["kind"] == record["kind"], "要件の対象型が不一致")
    spec, field = record["spec"], case["field"]
    if field not in spec or record.get("extensions"):
        return "unknown"
    return "pass" if OPS[case["op"]][1](spec[field], case["target"]) else "fail"


def example_checks():
    for case in cases:
        kind, field = case["kind"], case["field"]
        before = records[kind]
        rule = schema["$defs"][kind]
        expect(evaluate(before, case) == "pass", kind + " 正常例")
        for key, outcome in (("change", "pass"), ("violation", "fail"), ("missing", "unknown")):
            after = copy.deepcopy(before)
            if key == "missing":
                del after["spec"][field]
            else:
                after["spec"][field] = case[key]
            expect(normalized(after, rule) != normalized(before, rule), kind + " 差分なし")
            expect(evaluate(after, case) == outcome, kind + " " + key)
    print("固定要件　45 型 × 4 例（正常・変更・違反・情報不足）を照合")


def coverage_table():
    def show(value):
        return json.dumps(value, ensure_ascii=False)
    rows = [
        "# 45 型の検算表",
        "",
        "各行に同じ要件を適用する。正常例と変更例は合格、矛盾例は違反、対象欄の省略は未判定となる。"
        "全例でレコードの構造は有効。表は単一フィールドに対する要件例で、機能全体の対応状況は README.md を参照。",
        "",
        "|型・検算 ID|対象の spec 欄|固定要件|正常例|変更例|矛盾例|情報不足|",
        "|---|---|---|---|---|---|---|",
    ]
    for case in cases:
        k, f = case["kind"], case["field"]
        req = OPS[case["op"]][0] + " " + show(case["target"])
        cells = k, f, req, show(records[k]["spec"][f]), show(case["change"]), show(case["violation"]), "欄を省略"
        rows.append("|" + "|".join(cells) + "|")
    return "\n".join(rows) + "\n"


def related_checks():
    def trial(kind, **changes):
        row = copy.deepcopy(records[kind])
        row["spec"].update(changes)
        return validate_record(row)

    def rejected(fn, *args):
        try:
            fn(*args)
        except ValueError:
            return
        raise AssertionError("矛盾する入力を受理 " + repr(args))

    # 非公開では内部 VLAN の ID はなくても保証タグは必要。
    opaque = trial("responsibility", endpoint="@opaque.uplink",
                   bindings=[{"id": "management", "vid": 120}])
    rejected(validate_record, dict(opaque, spec=dict(opaque["spec"], requiresTags=[])))
    rejected(validate_record, dict(opaque, spec=dict(opaque["spec"], bindings=[
        {"id": "a", "vid": 120}, {"id": "b", "vid": 120}])))
    link = copy.deepcopy(records["topology"])
    services = link["spec"]["services"]
    services.append(dict(services[0], to="other"))
    expect(validator.is_valid(link), "重複検査の例の構造が不正")
    rejected(validate_record, link)

    # 集合は並べ替えを無視する。順序列は隣接項の交換も検出する。
    for kind, field, same in [("vlan", "accessPorts", True), ("service-chain", "hops", False)]:
        rev = trial(kind, **{field: records[kind]["spec"][field][::-1]})
        rule = schema["$defs"][kind]
        expect((normalized(rev, rule) == normalized(records[kind], rule)) == same, kind)
    print("公開契約の保証タグ・サービス ID と集合／順序列を確認")

    voice = records["attachment"]
    pc = dict(trial("attachment", subject="pc", role="data", when="all-down",
                    result="quarantine", identityRef="cert:pc"), id="pc")
    phone_down = dict(trial("attachment", when="all-down"), id="emergency")
    other = dict(trial("attachment", network="lan2", result="quarantine"), id="other")
    remote = dict(voice, scope="/other")
    rows = [voice, pc, phone_down, other, remote]
    table = authorization(rows)
    expect(len(table) == 5 and table == authorization(reversed(rows)), "条件別認可の上書き")
    expect(table["/branch", "lan", "leaf.eth1", "pc", "all-down"] == "quarantine"
           and table["/branch", "lan", "leaf.eth1", "phone", "all-down"] == "voice-access",
           "AAA 全断時の音声と PC")
    conflict = dict(trial("attachment", result="deny"), id="duplicate")
    rejected(authorization, [voice, conflict])
    rejected(authorization, [conflict, voice])
    missing = copy.deepcopy(voice)
    del missing["spec"]["network"]
    expect(authorization([missing]) is None, "ネットワーク不明")
    print("条件付き所属　同名ポート、拠点、AAA 全断、競合の拒否を確認")

    nat = records["nat"]["spec"]
    zones = {"pre-nat": "wan", "post-nat": "dmz"}
    old = view(records["firewall"]["spec"], nat, zones)
    new = view(trial("firewall", addressStage="post-nat")["spec"], nat, zones)
    expect(old == ("192.0.2.80", 443, "dmz") and new == ("198.51.100.80", 8443, "dmz"), "DNAT")
    expect(view(records["firewall"]["spec"], nat, {}) is None, "ゾーン不明")
    print("処理順と変換　", old, "→", new)

    vrf = records["vpn-route"]["spec"]
    before = imported(vrf)
    allowed = trial("vpn-route", importRT=["64512:100", "64512:200"])["spec"]
    after = imported(allowed)
    dest = ("64512:12", "198.51.100.0/24")
    expect(after["destinations"] - before["destinations"] == {dest}, "RT 追加")
    different = dict(vrf["candidates"][0], id="east")
    multi = trial("vpn-route", importRT=allowed["importRT"], candidates=vrf["candidates"] + [different])
    both = imported(multi["spec"])
    expect(both["destinations"] == after["destinations"]
           and both["paths"] - after["paths"] == {(*dest, "east")}, "経路 ID の欠落")
    missing = copy.deepcopy(vrf)
    del missing["candidates"]
    expect(imported(missing) is None and imported(dict(vrf, candidates=[]))["paths"] == set(), "候補不明")
    print("経路配布　取込宛先が 1 件増加。同じ宛先の経路 ID の減少を別に検出")

    good = records["failure-domain"]["spec"]
    shared = trial("failure-domain", risks=[dict(r, domains=["duct:west"]) for r in good["risks"]])["spec"]
    expect(survivors(good) >= good["minSurvivors"] and survivors(shared) < shared["minSurvivors"],
           "共通障害の検出")
    steady = trial("failure-domain", risks=shared["risks"], failed=[])["spec"]
    expect(survivors(steady) == 2 and diversity(steady) == "fail" and diversity(good) == "pass",
           "無故障時にも分散違反を検出")
    expect(diversity(good, "power") == "unknown", "電源台帳の欠落")
    for field in ("complete", "risks", "failed"):
        row = copy.deepcopy(records["failure-domain"])
        del row["spec"][field]
        expect(survivors(validate_record(row)["spec"]) is None, "欠測 " + field)
        if field == "failed":
            expect(diversity(row["spec"]) == "pass", "分散要件と障害の独立性")
    for delta in ({"risks": []}, {"complete": False}, {"risks": good["risks"][:1]}):
        partial = trial("failure-domain", **delta)["spec"]
        expect(survivors(partial) is None and diversity(partial) == "unknown", "台帳未確認")
    print("共通障害　管路断で残存 1 → 0、無故障でも共用を検出、台帳欠落は未判定")


def checks():
    structure_checks()
    example_checks()
    related_checks()
    expect((ROOT / "coverage.md").read_text(encoding="utf-8") == coverage_table(), "検算表の更新が必要")


if __name__ == "__main__":
    checks()
