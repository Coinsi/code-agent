"""Join the frozen acceptance matrix to validated, platform-specific local evidence.

Run from the checkout with python -B scripts/report-features.py. No network, no execution
of model outputs and no automatic promotion when new files show up. Use --write to publish
reviewed evidence, --check to compare tracked files. --draft DIR accepts unfinished runs
but cannot publish them, and never changes the accepted records.
"""
import argparse
import collections
import hashlib
import json
from pathlib import Path
import re
import tempfile

import build_identity
import native_evidence

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs"
RUNS = ROOT / "evals/runs"
MAP = DOCS / "acceptance-map.json"
SOURCES = DOCS / "verification-sources.json"
MATRIX = DOCS / "feature-matrix.md"
BASELINE = DOCS / "history/feature-status-20261209.json"
STATES = {"通过", "部分通过", "受限", "延期", "计划中", "实现中"}
PLATFORMS = {"windows": "Windows", "linux": "Linux", "wsl2": "WSL2", "macos": "macOS"}


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def read(path):
    return json.loads(path.read_bytes())


def encode(data):
    return json.dumps(data, ensure_ascii=False, indent=2) + "\n"


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def file(base, name):
    p = (base / name).resolve()
    require(p.is_relative_to(base.resolve()) and p.is_file(), f"Missing or external file {name}")
    return p


def rel(path):
    return path.relative_to(ROOT).as_posix()


def matrix():
    entries = {}
    for line in MATRIX.read_text("utf8").splitlines():
        if re.match(r"^\| F\d{3} \|", line):
            code, name, priority, stage, method, criteria = [x.strip() for x in line.strip("|").split("|")]
            require(code not in entries, f"Duplicate {code}")
            entries[code] = dict(id=code, name=name, priority=priority, stage=stage,
                                 implementation_path=method, acceptance=criteria)
    require(list(entries) == [f"F{i:03}" for i in range(1, 121)], "Incomplete matrix")
    return entries


def asset(path, platform, label, kind, checks, **fields):
    return dict(path=rel(path), sha256=sha(path), platform=platform, label=label,
                kind=kind, checks=checks, **fields)


def validate_contract(base, platform, draft):
    doc = file(base, "acceptance.json")
    record = read(doc)
    selected = set(record["selected"])
    rows = record["suites"]
    require(record["platform"].lower().startswith(platform), rel(doc))
    require(len(selected) == len(record["selected"]) and set(rows) <= selected, rel(doc))
    require(re.fullmatch("[0-9a-f]{64}", record["binary_sha256"]), "Missing executable fingerprint")
    stamp = record.get("build")
    if not draft:
        require(record.get("schema")==2 and stamp is not None, "Missing build metadata "+platform)
        build_identity.verify(stamp,ROOT)
        require(stamp["target"]==stamp["host"] and platform in stamp["target"], "Wrong target "+platform)
        require(set(rows) == selected and record["status"] == "passed", f"Incomplete {doc}")
        require(record["summary"]["passed"] == len(selected), rel(doc))
    proofs = {}
    for name, entry in rows.items():
        if draft and entry["state"] != "passed":
            continue
        require(entry["state"] == "passed" and entry["exit"] == 0 and entry["checks"] > 0, name)
        report = file(base, entry["report"])
        require(sha(report) == entry["report_sha256"], f"Stale report {rel(report)}")
        detail = read(report)
        if name.startswith("loop-"):
            require(detail["status"] == "passed" and detail["scenario"] == name[5:]
                    and detail["response_count"] > 0 and entry["checks"] == 1, name)
        else:
            require(record["binary_sha256"] in [detail.get(key) for key in
                    ("binary_sha256", "binary", "product_sha256", "sha256")], f"Wrong binary for {name}")
            items = next((detail[key] for key in ("tests", "checks", "cases", "passed")
                          if isinstance(detail.get(key), list)), [])
            require(len(items) == entry["checks"] and not detail.get("failures"), name)
            for row in items:
                if isinstance(row, dict):
                    require(row.get("passed") is not False and row.get("ok") is not False, name)
                    if name in {"basic", "compat", "providers", "tools", "safety", "roadmap"}:
                        require(row["status"] == "passed", name)
        proofs[name] = asset(report, platform, name, "contract", entry["checks"],
                             binary_sha256=record["binary_sha256"])
    checks = sum(item["checks"] for item in proofs.values())
    require(checks == record["summary"]["checks"], rel(doc))
    idx = asset(doc, platform, f"{len(proofs)} 组", "contract-index", checks,
                groups=len(proofs), binary_sha256=record["binary_sha256"], build=stamp,
                tests_sha256=record["tests_sha256"], updated=record["updated"])
    return proofs, idx, selected


def validate_trials(path, data, expected, name):
    suite = read(file(path.parent, "suite.json"))
    require(suite["wire"] == {"responses": "responses", "messages": "anthropic_messages"}.get(
        name, "chat_completions"), path)
    if name in {"reasoning","planLocal","scopedLocal"}:
        require(suite["public"] and suite["gated"] and suite["repeats"]==3 and
                suite["extra"]==["--reasoning","on","--reasoning-format","deepseek","--reasoning-budget","768","--n-predict","2048"]
                and suite.get("llama_plan_direct",False)==(name in {"planLocal","scopedLocal"})
                and suite.get("limit_edits",False)==(name=="scopedLocal"),"Check inference options")
    expected_ids = {(key, repeat + 1) for key in suite["cases"] for repeat in range(suite["repeats"])}
    require(expected == len(expected_ids) == len(data["rows"]) == data["finished"] == data["expected"]
            and not data["pending"], "Incomplete task set")
    digest = hashlib.sha256()
    passed = 0
    for row in data["rows"]:
        key = row["key"], row["repeat"]
        require(key in expected_ids and row["valid"] is True, f"Unexpected or invalid {key}")
        expected_ids.remove(key)
        folder = path.parent / row["dir"]
        files = {n: file(path.parent, Path(row["dir"]) / n) for n in
                 ("manifest.json", "result.json", "events.jsonl", "workspace.diff", "provenance.json")}
        manifest, result = read(files["manifest.json"]), read(files["result.json"])
        require((manifest["key"], manifest["repeat"]) == key and manifest["suite"] == suite, str(folder))
        require(result["valid"] and result["pass"] == row["pass"]
                and row["failed"] == result["failed"] and row["pass"] == (not row["failed"]), str(folder))
        require(result["pass"] == all(result["assertions"].values()), f"Inconsistent checks {key}")
        passed += row["pass"]
        for filename, p in sorted(files.items()):
            digest.update((row["dir"] + "/" + filename + "\0" + sha(p)).encode())
    require(not expected_ids and data["per_repeat"]["passed"] == passed and
            data["per_repeat"]["valid"] == expected and passed > 0, path)
    return dict(binary_sha256=suite["binary"], passed=passed, attempts=expected,
                cases=len(suite["cases"]), repeats=suite["repeats"], wire=suite["wire"],
                model_sha256=suite["model"], server_sha256=suite["server"],
                task_evidence_sha256=digest.hexdigest(), suite_sha256=sha(path.parent / "suite.json"))


def validate_extra(name, row):
    platform, relative, title, kind, minimum = row
    path = file(ROOT if kind in {"definition", "native-build"} else RUNS, relative)
    require(platform in PLATFORMS, platform)
    fields = {}
    if kind == "definition":
        require(name == "ci" and minimum == 0, title)
        return asset(path, platform, title, kind, 0)
    if kind == "native-build":
        proof = read(path)
        arch = {"winBuild": "windows-x64", "linuxBuild": "linux-x64",
                "macArm": "macos-arm64", "macIntel": "macos-x64"}[name]
        require(arch == proof["architecture"] and arch.startswith(platform + "-"), title)
        checked = native_evidence.validate(proof)
        screen = file(ROOT, f"docs/images/setup-{arch}.png")
        require(sha(screen) == proof["desktop"]["sha256"], "Mismatched desktop screenshot " + arch)
        require(checked >= minimum > 0, title)
        return asset(path, platform, title, kind, checked, build=proof["build"], commit=proof["commit"],
                     binary_sha256=proof["binary_sha256"], run=proof["run_url"], assets=proof["assets"],
                     install_checks=proof["installation"], isolation_checks=sum(map(len, proof["native_cases"].values())),
                     appcontainer=proof["appcontainer"], update=proof.get("update"), desktop=proof["desktop"],
                     screenshot=rel(screen))
    if path.suffix == ".txt":
        count = sum(line.startswith("PASS ") for line in path.read_text("utf8").splitlines())
    else:
        d = read(path)
        if isinstance(d, dict):
            require(d.get("status", "passed") == "passed" and not d.get("failure"), title)
            for k in ("binary_sha256", "binary", "sha256"):
                if re.fullmatch("[a-fA-F0-9]{64}", str(d.get(k, ""))):
                    fields["binary_sha256"] = d[k].lower()
                    break
        if name in {"local", "responses", "messages", "reasoning", "planLocal", "scopedLocal"}:
            fields.update(validate_trials(path, d, minimum, name))
            count = d["finished"]
        elif name == "compact":
            count = len(d)
            require(all(x["valid"] and x["passed"] and x["original_retained"] for x in d), title)
        elif name == "teams":
            count = sum(d.get(k) is True for k in ("async", "twins", "zh"))
        elif name == "vision":
            require(len(d["rows"]) == d["passed"], title)
            count = d["passed"]
        elif name == "retrieval":
            require(d["complete"] and len(d["speech"]) >= 6 and not d["hosted_model_calls"], title)
            count = len(d["runs"]) + len(d["speech"])
        elif name == "releaseModel":
            study, = d["sources"]
            info = d["sources"][study]
            metrics = d["metrics"]["codeagent"]
            index = file(path.parent, "index.json")
            rows = [r for r in read(index) if r["selected"]]
            count = d["selected"]
            cases = set(info["cases"])
            require(info["clients"] == ["codeagent"] and info["repeats"] == 1 and
                    len(rows) == count == metrics["valid"] == metrics["attempts"] == len(cases) and
                    cases == {r["key"] for r in rows} and metrics["passed"] == sum(r["pass"] for r in rows)
                    and metrics["budget_unknown"] == sum(not r["budget_verified"] for r in rows), title)
            digest, binary = info["client_sha256"].split()
            require(binary == "/opt/ref/codeagent" and re.fullmatch("[a-f0-9]{64}", digest)
                    and read(file(RUNS, study + "/meta.json")) == info, title)
            for row in rows:
                require(row["valid"] and row["source"] == study and row["client"] == "codeagent"
                        and row["repeat"] == 1 and re.fullmatch(r"rep-01/" + re.escape(row["key"])
                        + r"/codeagent/attempt-\d+", row["dir"]), title)
                report = file(RUNS, study + "/" + row["dir"] + "/result.json")
                result = read(report)
                require(sha(report) == row["sha256"] and all(result[key] == row[key] for key in
                        ("key", "client", "repeat", "pass", "failed", "changed", "budget_verified"))
                        and result["assertions"] and row["pass"] == all(result["assertions"].values()), title)
            fields.update(binary_sha256=digest, index_sha256=sha(index), model_sha256=info["model"],
                          passed=metrics["passed"], budget_unknown=metrics["budget_unknown"])
        elif name == "reference":
            count = d["selected"]
            require(set(d["metrics"]) == {"codex", "claude", "codeagent"} and
                    all(x["valid"] == count // 3 for x in d["metrics"].values()), title)
            fields["outcomes"] = {k: x["passed"] for k, x in d["metrics"].items()}
            fields["index_sha256"] = sha(file(path.parent, "index.json"))
        elif name in ("latency", "linuxLatency"):
            count = min(map(len, d["samples_ms"].values()))
            require("loopback_first_delta" in d["measurements"] and d["synthetic_sessions"] >= 200, title)
        elif name == "soak":
            count = d["completed"]
            totals = d["counts"]
            require(count == d["expected_turns"] == totals["terminal_events"]
                    and totals["live_events"] == totals["trace_events"] and not totals["gaps"]
                    and not d["remaining_observed_children"] and len(d["tests"]) >= 2, title)
            fields["duration_seconds"] = d["actual_seconds"]
        elif name in {"inventory", "inventoryLinux", "macDependencies"}:
            count = d["packages"]
            require(d["schema"]==2 and d["lock_sha256"] == sha(ROOT / "Cargo.lock"), "Stale Cargo.lock")
            require(d["spdx_sha256"]==sha(file(path.parent,"dependencies.spdx.json"))
                    and d["notice_sha256"]==sha(file(path.parent,"THIRD-PARTY-NOTICES.txt"))
                    and (name=="macDependencies" or d["build"]["source_sha256"]==d["source_sha256"])
                    and d["upstream"]==read(ROOT/"upstream.lock.json")["commit"], title)
            if name=="macDependencies":
                require(d["target"].endswith("-apple-darwin") and d["host"]!=d["target"]
                        and d["build"] is None and d["binary_sha256"] is None and kind=="target-graph",title)
            else:
                require(d["target"]==d["host"]==d["build"]["target"] and platform in d["target"],title)
            fields.update(build=d["build"],source_sha256=d["source_sha256"],pending=len(d["requires_review"]),target=d["target"],
                          unspecified_msrv=d["rust_declarations"].get("unknown",0),edges=d["edges"],
                          spdx_sha256=d["spdx_sha256"],notice_sha256=d["notice_sha256"])
        elif name == "upstream":
            count = len(d["gates"])
            require(d["clean"] and d["eligible_for_review"] and d["source_unchanged"]
                    and all(entry["exit"] == 0 for entry in d["gates"].values()), title)
        elif name in {"channel", "upgrade"}:
            count = len(d["events"])
            require(len(d["packages"])==2 and d["packages"][0]["sha256"]!=d["packages"][1]["sha256"], title)
            if name=="upgrade":
                require(d["session_count"]>=1 and "rolled_back_and_read_same_history" in d["events"], title)
                fields["sessions"]=d["session_count"]
            else:
                require(d["feed"]=="loopback",title)
            fields["binary_sha256"]=d["packages"][1]["sha256"]
        else:
            items = d.get("tests", d.get("checks", []))
            count = len(items)
            require(all(not isinstance(item, dict) or item.get("passed") is not False for item in items), title)
            if name == "typed":
                require(d["endpoints"]=="loopback" and d["hosted_model_calls"]==0 and
                        all(d["sdk_versions"].get(k) for k in ("openai","anthropic","pydantic")),title)
                require(count==3 and {i["protocol"] for i in items}==
                        {"responses","chat_completions","anthropic_messages"},title)
                require(len({i["actual_sha256"] for i in items})==1,title)
                for test in items:
                    require(test["passed"] and test["tools"]==["read_file","edit_file"]
                            and test["expected_sha256"]==test["actual_sha256"]
                            and test["usage"]["total_tokens"]==408 and test["usage"]["cached_input_tokens"]==30
                            and [x["matched_outputs"] for x in test["steps"]]==[0,1,2]
                            and all(not x["extensions"] and x["sdk_events"]>0 for x in test["steps"]), title)
                fields["sdk_versions"]=d["sdk_versions"]
            if name == "gitea":
                require(sha(ROOT/"scripts/test-gitea.py")==d["test_sha256"]
                        and len(d["branch_index_checks"])==4 and min(d["branch_index_checks"])>0,title)
                require(d["read_only_status"]==403 and d["drafts"]==1 and d["ready"]==1
                        and d["disposable"] and d["network"]=="loopback only" and len(set(d["branches"]))==3,title)
                fields.update(service=d["gitea"],service_sha256=d["gitea_sha256"])
            if name in {"package","packageLinux"}:
                archive=d["package"]
                require(sha(file(path.parent,"codeagent.zip"))==archive["sha256"],title)
                fields.update(archive_sha256=archive["sha256"],binary_sha256=archive["manifest"]["sha256"],
                              build=archive["manifest"].get("build"))
            if name == "editor":
                require(read(file(path.parent, "editor-local.json"))["status"] == "completed", title)
                archive = "codeagent-local-" + d["version"] + ".vsix"
                require(sha(file(path.parent, archive)) == d["sha256"], title)
                fields.update(archive=archive, archive_sha256=d["sha256"])
            if name == "mcp":
                require(len(d["model_cases"]) >= 3 and all(t["passed"] and t["matching_tool_output"]
                        and t["plugin_activated"] for t in d["model_cases"]), title)
            if name == "offline":
                require(d["state"] == "passed", title)
            if name == "native":
                require(d["native_execution"] and all(t["passed"] for t in items), title)
    require(count >= minimum > 0, f"Incomplete {title} ({count}/{minimum})")
    return asset(path, platform, title, kind, count, **fields)


def collect(draft):
    plan = matrix()
    catalog = read(MAP)
    sources = read(SOURCES)
    baseline = read(BASELINE)
    require(sha(BASELINE) == "42f7e34dbb880dba6b94775b4cf1f225f66d9706d2efce4f075bd5634adf13c2", "Changed historical baseline")
    require(baseline["upstream_commit"]==read(ROOT/"upstream.lock.json")["commit"],"Upstream changed, review baseline")
    previous = {r["id"]: r for r in baseline["features"]}
    require(plan.keys() == catalog.keys() == previous.keys(), "Matrix, map and status disagree")
    require(len(previous) == len(baseline["features"]), "Previous record has duplicates")
    idx, contracts, missing, selected = {}, {}, set(), {}
    for system in ("windows", "linux"):
        base = (RUNS / sources[system]).resolve()
        require(base.is_relative_to(RUNS.resolve()), "Unexpected run path")
        contracts[system], idx[system], selected[system] = validate_contract(base, system, draft)
    extras = {}
    for key, entry in sources["supplementary"].items():
        extras["@" + key] = validate_extra(key, entry)
    for name, item in extras.items():
        if not draft and item["kind"] == "native-build":
            if item["platform"] in idx:
                contract = idx[item["platform"]]
                require(item["build"] == contract["build"] and item["binary_sha256"] == contract["binary_sha256"],
                        f"Runner tests and local tests used different executables {name}")
            require(item["build"]["source_sha256"] == idx["windows"]["build"]["source_sha256"], name)
        if not draft and name in {"@typed","@editor","@gitea","@upgrade","@channel","@latency","@linuxLatency","@reconnect","@releaseModel"}:
            require(item.get("binary_sha256")==idx[item["platform"]]["binary_sha256"],
                    "Test and release binaries differ "+name)
        if not draft and name in {"@inventory", "@inventoryLinux", "@macDependencies","@package", "@packageLinux"}:
            contract=idx[item["platform"]]
            if name=="@macDependencies":
                require(item["source_sha256"]==contract["build"]["source_sha256"], "Stale target graph")
                continue
            require(item.get("build")==contract["build"] and
                    item.get("binary_sha256")==contract["binary_sha256"], f"Package and tested binary differ {name}")
    rows = []
    index = {}
    for number, base in plan.items():
        entry, old = catalog[number], previous[number]
        require(entry["status"] in STATES and entry["progress"] and entry["scope"], number)
        require(all(old[k] == base[k] for k in base), f"Acceptance changed without review for {number}")
        tests = entry["evidence"]
        require(tests and len(set(tests)) == len(tests), number)
        matched, pending = [], []
        for name in tests:
            if name.startswith("@"):
                matched.append(extras[name])
            else:
                # A result on a second platform does not substitute for a missing Windows case.
                for system, table in contracts.items():
                    if name in table:
                        matched.append(table[name])
                    elif name not in selected[system] and system == "linux":
                        continue
                    else:
                        pending.append(system + "/" + name)
        require(draft or not pending, f"Missing test for {number} {pending}")
        missing.update(pending)
        active = [p for p in matched if p["kind"] != "definition"]
        status = entry["status"]
        if draft and (pending or (status == "通过" and len(active)==0)):
            status = "待复核"
        require(status != "通过" or active, f"Missing behavior proof {number}")
        candidates = [x for x in old["source_candidates"] if x["kind"] == "upstream"]
        for name in entry["source"]:
            file(ROOT, name)
            candidates.append({"kind": "product", "path": name, "exists": True, "verification": "path_exists_only"})
        for candidate in candidates:
            candidate["exists"] = (ROOT / candidate["path"]).exists()
        by_os = {}
        for os_name, label in PLATFORMS.items():
            evidence = [p["label"] for p in active if p["platform"] == os_name]
            if os_name == "wsl2":
                if "wsl" in tests and "wsl" in contracts["windows"]:
                    evidence.append("Windows 调用 WSL2")
                if "@native" in tests:
                    evidence.append("Linux 程序在 Ubuntu 中执行")
            by_os[os_name] = ("已实测，范围见记录 " + "、".join(evidence)) if evidence else "未单独验收"
        row = dict(base, status=status, owner=old["owner"], product_commit=sources["product_commit"],
                   upstream_commit=baseline["upstream_commit"], platform=by_os,
                   evidence_path=[p["path"] for p in matched], evidence_kind=sorted({p["kind"] for p in matched}),
                   current_progress=entry["progress"], known_gap=entry["scope"], source_candidates=candidates)
        rows.append(row)
        for item in matched:
            index[item["path"]] = item
    counts = collections.Counter(r["status"] for r in rows)
    groups = {}
    for label, priorities in [("P0", ["P0"]), ("P1", ["P1"]), ("P0+P1", ["P0", "P1"]),
                              ("P2+P3", ["P2", "P3"]), ("全部", ["P0", "P1", "P2", "P3"])]:
        chosen = [r for r in rows if r["priority"] in priorities]
        groups[label] = {"total": len(chosen), **dict(collections.Counter(r["status"] for r in chosen))}
    by_stage = collections.Counter(r["stage"] for r in rows)
    by_priority = collections.Counter(r["priority"] for r in rows)
    summary = dict(total=len(rows), by_status=dict(counts), by_priority=dict(by_priority), by_stage=dict(by_stage),
                   fully_accepted=counts["通过"], by_release_scope=groups)
    for system, item in idx.items():
        index[item["path"]] = item
    doc = {key: baseline[key] for key in ("timezone", "source_matrix", "upstream_repository", "upstream_commit",
                                          "product_commit", "product_commit_note", "status_vocabulary")}
    require(re.fullmatch("[0-9a-f]{40}",sources["product_commit"]),"Missing source revision")
    doc.update(product_commit=sources["product_commit"],
               product_commit_note="包含本次产品全部构建输入的首次 Git 提交。不同平台的打包工作流与专项验收版本另列。")
    stages = {}
    for stage in sorted(by_stage):
        group = [r for r in rows if r["stage"] == stage]
        unverified = [r["id"] for r in group if r["status"] != "通过"]
        msg = f'逐项通过 {len(group) - len(unverified)}/{len(group)}。'
        stages[stage] = msg + ("尚有 " + "、".join(unverified) + "。" if unverified else "平台和版本门槛另见报告。")
    doc.update(schema_version=2, as_of=sources["as_of"], summary=summary, milestone_status=stages,
               latest_product_provenance_path="docs/verification-index.json",
               latest_product_binary_sha256=idx["windows"]["binary_sha256"],
               interpretation={
                   "status":"按原矩阵验收条件在列出的范围内判定。部分通过、受限均不计入通过。按项统计不能替代产品质量与版本门槛。",
                   "owner":"工作包仅表示建议归属，未任命个人负责人。",
                   "source_candidates":"路径存在仅便于复核，不能替代行为验证。",
                   "platform":"已实测表示该平台运行了列出的场景。主要回归在 Windows 本机、Linux 隔离容器或 WSL2 中执行。安装包另有 GitHub 原生构建机的验收记录。",
                   "fixtures":"本地脚本提供可控响应，真实模型另列。OpenAI 和 Anthropic 托管模型未调用。",
                   "evidence_path":"工作区根目录的相对路径。原始证据保留在本地。每份证据的摘要与测试环境见 verification-index.json。",
                   "known_gap":"同时记录未验收部分与已支持能力的边界。不同时间的专项验收可使用不同二进制。"},
               features=rows)
    inputs=build_identity.inputs(ROOT)
    if not draft:
        import subprocess
        revision=sources["product_commit"]
        tree=subprocess.check_output(["git","ls-tree","-r","-z",revision],cwd=ROOT)
        hashes={name.decode("utf8"):header.split()[-1].decode("ascii") for header,name in
                (row.split(b"\t",1) for row in tree.split(b"\0") if row)}
        for name in inputs:
            data=file(ROOT,name).read_bytes()
            oid=hashlib.sha1(f"blob {len(data)}\x00".encode()+data).hexdigest()
            require(hashes.get(name)==oid,"Product source differs from revision: "+name)
    artifact = {"schema":2, "source_sha256":build_identity.source_sha256(inputs), "inputs":inputs,
                "baseline_sha256":sha(BASELINE), "as_of":sources["as_of"], "draft":draft, "missing":sorted(missing),
                "matrix_sha256":sha(MATRIX), "map_sha256":sha(MAP), "source_selection_sha256":sha(SOURCES),
                "contracts":idx, "extra":extras, "evidence":dict(sorted(index.items()))}
    return doc, artifact


def markdown(doc, index):
    rows, summary = doc["features"], doc["summary"]
    out = ["# 逐项验收报告" + ("（草稿）" if index["draft"] else ""), "",
           f'{doc["as_of"]} 更新 · [原始验收标准](feature-matrix.md) · [逐项证据](feature-status.json) · [校验摘要](verification-index.json)', "",
           "本地回归覆盖 Windows、Linux 隔离容器和 WSL2，另在 GitHub 的 Windows、Ubuntu 及两种架构的 macOS 上做原生验收。各平台安装包另见[版本记录](implementation-status.md)。脚本响应、真实本地模型和外部系统分别验收。未使用 OpenAI 或 Anthropic 托管模型。", "",
           "| 优先级 | 通过 | 部分通过 | 受限 | 总计 | 通过比例 |", "| --- | ---: | ---: | ---: | ---: | ---: |"]
    for name, entry in summary["by_release_scope"].items():
        n, total = entry.get("通过", 0), entry["total"]
        out.append(f'| {name} | {n} | {entry.get("部分通过", 0)} | {entry.get("受限", 0)} | {total} | {n / total:.1%} |')
    out.extend(["", "通过比例按原矩阵条目计算。一个条目可以复用多个场景，一份报告也能支撑多个条目。通过比例不代表模型完成任务的概率。", "",
                "## 两个平台的本地回归", "",
                f'本次核对的源码摘要 `{index["source_sha256"]}`，包含 {len(index["inputs"])} 个构建输入。', ""])
    for system, entry in index["contracts"].items():
        out.append(f'- {PLATFORMS[system]} {entry["groups"]} 组，{entry["checks"]} 个检查点，程序指纹 `{entry["binary_sha256"][:16]}`。')
    native = [v for v in index["extra"].values() if v["kind"] == "native-build"]
    if native:
        out += ["", "## GitHub 原生构建", "",
                "每行对应最终下载包的一个平台。功能列统计命令行回归的检查点。安装、隔离、更新和桌面启动单列。Windows 的默认隔离测试验证未选择后端时拒绝执行，AppContainer 另做实测。", "",
                "| 架构与运行日志 | 功能 | 安装 | 隔离 | 升级与回退 | 桌面截图 | 核对摘要 |",
                "| --- | ---: | ---: | --- | --- | --- | --- |"]
        for row in native:
            isolation = str(row["isolation_checks"])
            if row["appcontainer"]:
                isolation += f' + {row["appcontainer"]} AppContainer'
            update = "通过" if row.get("update") else "未测"
            size = f'{row["desktop"]["width"]} × {row["desktop"]["height"]}'
            out.append(f'| [{row["label"]}]({row["run"]}) | {row["checks"]} | {row["install_checks"]} | '
                       f'{isolation} | {update} | [{size}](../{row["screenshot"]}) | [JSON](../{row["path"]}) |')
    out.extend(["", "专项报告可能来自先前构建。各项下方列出测试名称，原始报告和模型输入输出保留在本地。可通过[校验摘要](verification-index.json)查找对应的本地文件名、指纹与检查数。", "",
                "## 待验收和受限项", ""])
    for row in rows:
        if row["status"] != "通过":
            out.append(f'- [{row["id"]} {row["name"]}](#{row["id"].lower()})　{row["known_gap"]}')
    out += ["", "## 全部 120 项", ""]
    for row in rows:
        code = row["id"]
        out.extend([f'### {code}', "", f'**{row["name"]}**　{row["priority"]} · {row["stage"]} · {row["status"]}', "",
                    row["current_progress"] + row["known_gap"], ""])
        links = []
        for path in row["evidence_path"]:
            x = index["evidence"][path]
            label=f'{PLATFORMS[x["platform"]]} · {x["label"]}'
            links.append(label if path.startswith("evals/") else f'[{label}](../{path})')
        out += ["　".join(links), ""]
    return "\n".join(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--write", action="store_true")
    action.add_argument("--check", action="store_true")
    action.add_argument("--draft", type=Path)
    args = parser.parse_args()
    parent = DOCS
    if args.draft:
        parent = args.draft.resolve()
        require(parent.is_relative_to(RUNS.resolve()) and parent != RUNS.resolve(), "Drafts belong in evals/runs")
        parent.mkdir(parents=True, exist_ok=False)
    doc, index = collect(bool(args.draft))
    files = {"verification-index.json": encode(index), "feature-status.json": encode(doc),
             "verification.md": markdown(doc, index)}
    for name, value in files.items():
        path = parent / name
        if args.check:
            require(path.read_text("utf8") == value, f"Regenerate {path}")
        elif args.draft or args.write:
            with tempfile.NamedTemporaryFile("w", encoding="utf8", newline="\n", dir=parent, delete=False) as f:
                f.write(value)
            Path(f.name).replace(path)
    print(encode({"draft": index["draft"], "groups": doc["summary"]["by_release_scope"],
                  "missing": len(index["missing"]), "reports": len(index["evidence"])}))


if __name__ == "__main__":
    main()
