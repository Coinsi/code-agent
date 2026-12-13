"""Summarize an offline local task suite without executing archived code or model output.

This is a read-only second pass over checkpoints. Never import a file from a run.
Mandate the original tasks and preserve invalid attempts. Derive the latest
result by repeat and attempt number, never by pass/fail or filesystem mtime.
"""
import argparse
import collections
import hashlib
import json
import math
from pathlib import Path
import random
import re
import statistics

from local_cases import tasks

METRICS = ("time_seconds", "model_time_ms", "tool_time_ms", "approval_time_ms",
           "user_interventions", "tool_calls", "model_request_count", "repairs", "retries", "cost_usd")
TOKENS = ("input_tokens", "output_tokens", "cached_input_tokens", "cache_write_input_tokens", "total_tokens")
ARTIFACTS = ("result.json", "manifest.json", "provenance.json", "events.jsonl", "workspace.diff")
MODELS = {
    "7485fe6f11af29433bc51cab58009521f205840f5b4ae3a32fa7f92e8534fdf5": "Qwen3 4B Q4_K_M",
    "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8": "Qwen3.5 9B Q4_K_M",
    "8814232b85594dcd46c50e5b8b29324a7efe9e746edbe8a3d1df3d3fce7aad39": "Qwen3.5 4B Q5_K_M",
}
LABELS = {
    "time_seconds":"总耗时（秒）","model_time_ms":"模型耗时（毫秒）","tool_time_ms":"工具耗时（毫秒）",
    "approval_time_ms":"审批耗时（毫秒）","user_interventions":"人工介入","tool_calls":"工具调用",
    "model_request_count":"模型请求","retries":"请求重试","repairs":"验证后的有限修正","cost_usd":"费用（美元）",
    "input_tokens":"输入 token","output_tokens":"输出 token","cached_input_tokens":"已缓存输入 token",
    "cache_write_input_tokens":"写入缓存 token","total_tokens":"总 token",
}
REASONS = {
    "changed_only_expected_files":"修改文件与指定集合不一致", "offline_hidden_tests":"独立测试失败",
    "passing_public_check":"公开检查未通过或未运行", "completed":"运行未完成",
    "requested_calls":"缺少指定调用", "successful_edits":"没有成功的编辑",
    "tool_results_paired":"工具调用没有全部配对", "unique_event_ids":"事件标识重复",
    "scoped_tools":"工具范围不匹配", "explicit_skill":"技能未选中", "no_early_edits":"过早写入",
    "read_visible_test":"没有读取可见测试",
}


def require(ok, why):
    if not ok:
        raise ValueError(str(why))


def file(parent, name):
    p=(parent/name).resolve(strict=True)
    require(p.parent==parent and p.is_file() and not (parent/name).is_symlink(), "Unexpected artifact path")
    return p


def sha(f):
    with f.open("rb") as fp:
        return hashlib.file_digest(fp, "sha256").hexdigest()


def frozen(obj):
    return hashlib.sha256(json.dumps(obj,ensure_ascii=False,sort_keys=True,separators=(",",":")).encode()).hexdigest()


def read(p):
    return json.loads(p.read_bytes())


def distribution(values):
    a=sorted(x for x in values if x is not None)
    require(all(type(x) in (int,float) and math.isfinite(x) and x>=0 for x in a),"Invalid metric")
    if not a:
        return None
    return dict(known=len(a), missing=len(values)-len(a), mean=round(statistics.mean(a),3),
                min=a[0], max=a[-1], p50=a[math.ceil(len(a)*.5)-1], p95=a[math.ceil(len(a)*.95)-1])


def stats(rows):
    good=[r for r in rows if r["valid"]]
    n=len(good)
    passed=sum(r["pass"] for r in good)
    data=dict(attempts=len(rows),valid=n,invalid=len(rows)-n,passed=passed)
    if n:
        p=passed/n
        z=1.959963985
        offset=z*z/(2*n)
        radius=z*math.sqrt(p*(1-p)/n+z*z/(4*n*n))
        data.update(percent=round(100*p,2),wilson95_pct=[round(100*(p+offset+d)/(1+2*offset),2) for d in (-radius,radius)])
        data["metrics"]={k:distribution([r.get(k) for r in good]) for k in METRICS}
        data["metrics"].update({k:distribution([(r.get("usage") or {}).get(k) for r in good]) for k in TOKENS})
    return data


def check_row(path,meta,case,root,summary_hash):
    folder=path.parent
    r=read(path)
    slug=folder.relative_to(root).as_posix()
    require(slug==r["dir"] and re.fullmatch(r"rep-\d\d/[a-z0-9-]+/attempt-\d{3,}",slug),slug)
    require(folder.resolve()==folder and folder.parts[-2]==case.key==r["key"]
            and r["group"]==case.group and folder.parts[-3]=="rep-%02d"%r["repeat"]
            and type(r["repeat"]) is int and 1<=r["repeat"]<=meta["repeats"],slug)
    require(type(r["pass"]) is bool and type(r["valid"]) is bool,slug)
    files=ARTIFACTS if r["valid"] else ("result.json",)
    for name in files:
        summary_hash.update((slug+"/"+name+"\0"+sha(file(folder,name))).encode())
    if not r["valid"]:
        require(not r["pass"] and r["failed"],slug)
        return r
    m=read(folder/"manifest.json")
    require((m["key"],m["repeat"],m["suite"])==(case.key,r["repeat"],meta),slug+" identity")
    require(re.fullmatch(r"[a-f0-9]{40,64}",m["git_head"]),slug+" Git baseline")
    require(m["prompt"].startswith(case.prompt),slug+" prompt")
    diff=sorted(k for k in m["before"].keys()|r["after"].keys() if m["before"].get(k)!=r["after"].get(k))
    require(diff==r["changed"] and (diff==sorted(case.allow))==r["assertions"]["changed_only_expected_files"],slug+" files")
    failed=[k for k,b in r["assertions"].items() if not b]
    require(all(type(b) is bool for b in r["assertions"].values()) and failed==r["failed"]
            and r["pass"]==(not failed),slug+" assertions")
    with (folder/"events.jsonl").open(encoding="utf8") as f:
        count=sum(bool(line.strip()) for line in f)
    require(count==r["event_count"],slug+" event count")
    allowed=[s for i,s in enumerate(m["options"]) if i and m["options"][i-1]=="--only-edit"]
    limited=case.key in meta.get("restricted_cases",[])
    require(allowed==(list(case.allow) if limited else []),slug+" edit scope")
    if limited:
        require(all(s in m["prompt"] for s in allowed) and (not r["pass"] or r["scope_applied"]),slug+" permission receipt")
    r["_git"]=m["git_head"]
    r["_prompt"]=frozen(m["prompt"])
    r["_result"]=sha(path)
    return r


def pair(keys,old,new,reps):
    diffs=[]
    for key in keys:
        pairs=[(old[key,i],new[key,i]) for i in range(1,reps+1)]
        require(all(a["_git"]==b["_git"] and a["_prompt"]==b["_prompt"] for a,b in pairs),
                "Baseline or prompt changed for "+key)
        diffs.append(sum(int(b["pass"])-int(a["pass"]) for a,b in pairs)/reps)
    rng=random.Random(108)
    samples=sorted(round(100*sum(rng.choices(diffs,k=len(diffs)))/len(diffs),2) for _ in range(10000))
    return dict(delta_pp=round(100*sum(diffs)/len(diffs),2),ci95_pp=[samples[249],samples[9749]],
                improved=sum(t>0 for t in diffs),same=sum(t==0 for t in diffs),regressed=sum(t<0 for t in diffs))


def load_run(root):
    root=root.resolve(strict=True)
    require(re.fullmatch("[a-zA-Z0-9_-]+",root.name),root.name)
    meta=read(file(root,"suite.json"))
    summary=read(file(root,"summary.json"))
    definitions={c.key:c for c in tasks()}
    keys=meta["cases"]
    reps=meta["repeats"]
    require(1<=reps<=10 and keys and len(keys)==len(set(keys)) and not meta["check_negatives"],"Invalid suite")
    require(frozen([definitions[k].definition() for k in keys])==meta["definition_sha256"],"Task definitions changed")
    expected={(k,n) for k in keys for n in range(1,reps+1)}
    checksum=hashlib.sha256()
    history=[]
    runs={}
    for p in sorted(root.glob("rep-*/*/attempt-*/result.json")):
        r=check_row(p,meta,definitions[p.parent.parent.name],root,checksum)
        history.append(r)
        key=r["key"],r["repeat"]
        require(key not in runs or not runs[key]["valid"],"Repeated a valid result "+p.parent.name)
        runs[key]=r
    require(set(runs)==expected and all(r["valid"] for r in runs.values()),"Missing or invalid final records")
    require(len(summary["rows"])==len(runs) and {(r["key"],r["repeat"]) for r in summary["rows"]}==expected,root)
    for row in summary["rows"]:
        r=runs[row["key"],row["repeat"]]
        require(all(r[k]==v for k,v in row.items()),"Summary row mismatch")
    chosen=list(runs.values())
    newest=[runs[k,reps] for k in keys]
    result={"run":root.name,"cases":keys,"repeats":reps,"suite_sha256":sha(root/"suite.json"),
            "summary_sha256":sha(root/"summary.json"),"evidence_sha256":checksum.hexdigest()}
    for name,records in (("per_repeat",chosen),("latest_per_case",newest),("all_history",history)):
        calc=stats(records)
        require(all(summary[name][k]==calc[k] for k in ("attempts","valid","passed","invalid")),name)
        result[name]=calc
    for k in ("model","server","binary","os","extra","definition_sha256","temp","seed","public","gated",
              "max_tools_per_turn","timeout_per_turn","max_session_tokens","llama_plan_direct","limit_edits","wire","upstream"):
        result[k]=meta.get(k)
    result.update(scope_eligible=len(meta.get("restricted_cases",[]))*reps,
                  scope_receipts=sum(r.get("scope_applied") is True for r in chosen),
                  scope_rejections=sum(r.get("scope_rejections",0) for r in chosen))
    result["invalid"]=[dict(dir=r["dir"],key=r["key"],repeat=r["repeat"]) for r in history if not r["valid"]]
    result["stability"]=dict(sorted(collections.Counter(
        sum(runs[k,i]["pass"] for i in range(1,reps+1)) for k in keys).items()))
    result["by_group"]={g:stats([r for r in chosen if r["group"]==g]) for g in sorted({r["group"] for r in chosen})}
    result["outcomes"]=[]
    for k in keys:
        for i in range(1,reps+1):
            r=runs[k,i]
            turn=r["turns"][-1]
            err=turn.get("error") or {}
            code=err.get("code")
            require(not code or re.fullmatch(r"[A-Za-z0-9_-]+",code),"Invalid error code")
            result["outcomes"].append({"key":k,"repeat":i,"group":r["group"],"dir":r["dir"],
                "sha256":r["_result"],"pass":r["pass"],"failed":r["failed"],"code":code,
                "repairs":r.get("repairs"),"seconds":r["time_seconds"],"scope_rejections":r.get("scope_rejections")})
    result["stable_all"]=sum(all(runs[k,i]["pass"] for i in range(1,reps+1)) for k in keys)
    return result,runs


def pct(data):
    return f'{data["passed"]}/{data["valid"]} ({data["percent"]:g}%)'


def render(report):
    runs=report["runs"]
    latest=runs[-1]
    reps=latest["repeats"]
    n=len(latest["cases"])
    current=latest["per_repeat"]
    lo,hi=current["wilson95_pct"]
    lines=["# 离线编码任务实测","",f'**{latest["run"]}**　{n} 题，每题 {reps} 次。按每次执行统计，{pct(current)} 通过。'
           f'有 {latest["stable_all"]} 题每一轮都通过。单次尝试的 Wilson 95% 区间为 {lo}% 至 {hi}%。',
           "", "本表核对任务定义、运行清单、修改前后文件摘要、事件数和断言结果。各轮是相关的重复试验。"
           "题目相同不表示模型、工具、限额、提示和产品版本相同。每次使用新项目，本地生成的 Python 在独立断网容器里判定。"
           "文档、审查和脚本等任务含静态规则，可能漏掉等效写法。托管模型未调用。", "",
           "## 完整批次", "",
           "| 批次 | 模型 | 执行选项 | 每轮合计 | 每题末轮 | 全部尝试中的有效结果 | 无效次数 |",
           "| --- | --- | --- | ---: | ---: | ---: | ---: |"]
    for r in runs:
        options=[str(r["max_tools_per_turn"])+" 次工具上限"]
        if r["gated"]:options.append("要求变更")
        if r["public"]:options.append("公开检查")
        args=r["extra"] or []
        if "--reasoning-budget" in args:
            count=int(args[args.index("--reasoning-budget")+1])
            options.append("推理 "+str(count))
        if r["llama_plan_direct"]:options.append("规划直答")
        if r["limit_edits"]:options.append("限定文件")
        if r.get("wire") and r["wire"]!="chat_completions":options.append(r["wire"])
        label=MODELS.get(r["model"],r["model"][:12])
        lines.append(f'| [{r["run"]}](../{r["run"]}/summary.json) | {label} | {"、".join(options)} | '
                     f'{pct(r["per_repeat"])} | {pct(r["latest_per_case"])} | {pct(r["all_history"])} | {r["all_history"]["invalid"]} |')
    lines+=["","每题末轮固定取最后一个种子，不从多次尝试里挑最好成绩。无效尝试保留在历史分母记录中，"
            "不计入成功率。汇总只包含列出的完整批次，试跑、中断批次和协议子集不混入主结果。"]
    for r in runs:
        for invalid in r["invalid"]:
            lines.append(f'- {r["run"]} 第 {invalid["repeat"]} 轮 {invalid["key"]} 有一条[无效尝试](../{r["run"]}/{invalid["dir"]}/result.json)。')
    if "paired" in report:
        p=report["paired"]
        a,b=p["ci95_pp"]
        lines+=["",f'最后两个批次的基线提交、用户输入和题目定义已对齐。以题目为单位配对重抽样 10,000 次，'
                    f'得分差为 {p["delta_pp"]} 个百分点，95% 区间 {a} 至 {b}。其中 {p["improved"]} 题通过次数增加，'
                    f'{p["regressed"]} 题减少，{p["same"]} 题相同。差值反映整次配置变化，不能单独归因到一处修改。']
    lines+=["","## 最后一次完整批次","",
            f'工具上限每轮 {latest["max_tools_per_turn"]} 次，单轮时限 {latest["timeout_per_turn"]} 秒，'
            f'会话 token 限额 {latest["max_session_tokens"]}。温度 {latest["temp"]}，起始种子 {latest["seed"]}，每次重复递增 1。']
    if latest.get("limit_edits"):
        lines+=["",f'在 {latest["scope_eligible"]} 次适用的执行中，有 {latest["scope_receipts"]} 次记录了文件限制，'
                f'共拒绝 {latest["scope_rejections"]} 次越界请求。允许列表直接来自用户输入。不要求编辑或需要 MCP 的任务沿用原工具边界。']
    lines+=["", "### 各项耗时与计量", "",
            "| 指标 | 有记录 | 平均值 | 最小 | P50 | P95 | 最大 |","| --- | ---: | ---: | ---: | ---: | ---: | ---: |"]
    for k,v in current["metrics"].items():
        if v is None:lines.append(f'| {LABELS[k]} | 0 | 未知 | — | — | — | — |')
        else:lines.append(f'| {LABELS[k]} | {v["known"]} | {v["mean"]} | {v["min"]} | {v["p50"]} | {v["p95"]} | {v["max"]} |')
    lines+=["","总耗时按客户端各轮计时相加，不包含隐藏验证与启动模型。模型时间来自独占服务的请求计时，工具时间为事件记录之和，"
            "可能与模型时间重叠。无人值守测试使用预先选定的有限权限，没有人工审批环节。本地费用未定价，不以 0 美元估算。"
            "输入数字可能包含缓存命中，不能把缓存再加一次。","","### 按类型统计","",
            "| 类型 | 通过 | 通过率 | 中位耗时（秒） |","| --- | ---: | ---: | ---: |"]
    for label,v in latest["by_group"].items():
        lines.append(f'| {label} | {v["passed"]}/{v["valid"]} | {v["percent"]}% | {v["metrics"]["time_seconds"]["p50"]} |')
    lines+=["","### 每题通过次数","", "| 任务 | 类型 | "+" | ".join(r["run"].removeprefix("local-suite-") for r in runs)+" |",
            "| --- | --- |"+" ---: |"*len(runs)]
    for k in latest["cases"]:
        group=next(x["group"] for x in latest["outcomes"] if x["key"]==k)
        lines.append(f'| {k} | {group} | '+" | ".join(str(sum(x["pass"] for x in r["outcomes"] if x["key"]==k)) for r in runs)+" |")
    lines+=["","### 未通过项","","断言失败和运行错误分列。正常退出也可能出现功能、文件范围或格式错误。","",
            "| 题目 | 轮次 | 运行错误 | 未满足的条件 | 修正次数 | 证据 |","| --- | ---: | --- | --- | ---: | --- |"]
    for x in latest["outcomes"]:
        if x["pass"]:continue
        label="、".join(REASONS.get(s,"静态规则 `"+s+"`") for s in x["failed"])
        ref=f'../{latest["run"]}/{x["dir"]}'
        repairs=x["repairs"] if x["repairs"] is not None else "未知"
        lines.append(f'| {x["key"]} | {x["repeat"]} | {x["code"] or "无"} | {label} | {repairs} | [结果]({ref}/result.json) · [改动]({ref}/workspace.diff) |')
    lines+=["","[计量、结果与证据摘要](models.json)",""]
    return "\n".join(lines)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("runs",type=Path,nargs="+")
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--check",action="store_true")
    args=p.parse_args()
    report={"schema":1,"runs":[]}
    order=None
    previous=None
    seen=set()
    for path in args.runs:
        require(path.resolve().parent==args.output.resolve().parent and path.name not in seen,"Use unique sibling run folders")
        seen.add(path.name)
        current,rows=load_run(path)
        key=current["definition_sha256"],current["repeats"],current["seed"]
        require(order is None or key==order,"Mismatched task identities or seeds")
        order=key
        report["runs"].append(current)
        if previous is not None and path==args.runs[-1]:
            report["paired"]=pair(current["cases"],previous,rows,current["repeats"])
        previous=rows
        print(current["run"],pct(current["per_repeat"]),"stable",current["stable_all"],flush=True)
    outputs={"models.json":json.dumps(report,ensure_ascii=False,sort_keys=True,indent=2)+"\n","report.md":render(report)}
    if not args.check:
        args.output.mkdir(parents=True,exist_ok=False)
    for name,data in outputs.items():
        path=args.output/name
        if args.check:
            require(path.read_bytes()==data.encode("utf8"),"Report drift "+name)
        else:
            with path.open("x",encoding="utf8",newline="\n") as fp:
                fp.write(data)
    if "paired" in report:print(report["paired"])


if __name__=="__main__":
    main()
