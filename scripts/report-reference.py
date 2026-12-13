"""Join a frozen reference study with runner-only repairs without resampling valid outcomes."""
import argparse
import collections
import importlib.util
import json
import random
from pathlib import Path
import local_model as lm
from local_cases import tasks

SOURCE=Path(__file__).with_name("eval-local.py")
spec=importlib.util.spec_from_file_location("suite",SOURCE)
suite=importlib.util.module_from_spec(spec)
spec.loader.exec_module(suite)

def read(path):
    return json.loads(path.read_bytes())
def checked(path):
    meta=read(path/"meta.json")
    entries={k.key:k for k in tasks()}
    inputs=suite.digest(suite.canonical([entries[k].definition() for k in meta["cases"]]))
    if inputs!=meta["input_sha256"]:
        raise ValueError("case definitions differ")
    binary={}
    for item in meta["client_sha256"].splitlines():
        sha,name=item.split()
        binary[Path(name).name.removesuffix("-exec")]=sha
    if set(binary)!=set(meta["clients"]):raise ValueError("client hash mismatch")
    keys={(c,t,n) for c in meta["clients"] for t in meta["cases"] for n in range(1,meta["repeats"]+1)}
    history=[]
    for record in sorted(path.glob("rep-*/*/*/attempt-*/result.json")):
        r=read(record)
        ident=(r["client"],r["key"],r["repeat"])
        client,key,rep=ident
        if ident not in keys or record.parent.relative_to(path).as_posix()!=r["dir"] or record.relative_to(path).parts[:3]!=("rep-%02d"%rep,key,client):
            raise ValueError("inconsistent result identity")
        if r["valid"]:
            if r["pass"]!=all(r["assertions"].values()) or r["failed"]!=[k for k,v in r["assertions"].items() if not v]:
                raise ValueError("assertions disagree with verdict")
            before=read(record.with_name("before.json"))
            after=read(record.with_name("after.json"))
            if r["changed"]!=sorted(k for k in before.keys()|after.keys() if before.get(k)!=after.get(k)):
                raise ValueError("workspace state differs")
        r.update(source=path.name,sha256=lm.sha(record))
        history.append(r)
    return meta,binary,keys,history

def group(rows):
    metrics=suite.stats(rows)
    metrics["budget_unknown"]=sum(1 for r in rows if r["valid"] and not r["budget_verified"])
    metrics["passed_and_budget_reported"]=sum(1 for r in rows if r["valid"] and r["pass"] and r["budget_verified"])
    metrics["by_failure"]=dict(collections.Counter(label for r in rows for label in r["failed"]))
    metrics["by_group"]={}
    for name in sorted({r["group"] for r in rows}):
        sample=[r for r in rows if r["group"]==name and r["valid"]]
        metrics["by_group"][name]={"passed":sum(t["pass"] for t in sample),"valid":len(sample)}
    return metrics

def paired(keys,left,right,rep):
    # Entire tasks are sampled as clusters. The three generations are correlated.
    diffs=[sum(int(left[key,i]["pass"])-int(right[key,i]["pass"]) for i in range(1,rep+1))/rep for key in keys]
    def mean(a):return round(100*sum(a)/len(a),2)
    rng=random.Random(108)
    samples=sorted(mean(rng.choices(diffs,k=len(keys))) for _ in range(10000))
    return {"point_difference_pp":mean(diffs),"paired_task_bootstrap95_pp":[samples[249],samples[9749]],
            "wins_tasks":sum(v>0 for v in diffs),"ties_tasks":sum(v==0 for v in diffs),"loss_tasks":sum(v<0 for v in diffs)}

def main(args):
    meta,binaries,expected,history=checked(args.study)
    tables={args.study.name:meta}
    def identity(r):return r["client"],r["key"],r["repeat"]
    chosen={identity(r):r for r in history}
    baseline=list(chosen.values())
    count=len(history)
    replacements=[]
    for repair in args.repairs:
        m,clients,ids,extra=checked(repair)
        if repair.name in tables:raise ValueError("duplicate study id")
        if not ids.issubset(expected) or any(binaries[k]!=v for k,v in clients.items()):raise ValueError("different binaries or task set")
        for k,v in meta.items():
            if k not in ("worker","runner","cases","clients","input_sha256","client_sha256") and m[k]!=v:raise ValueError("different "+k)
        tables[repair.name]=m
        history.extend(extra)
        for r in extra:
            key=identity(r)
            prior=chosen.get(key)
            if prior and prior["valid"] or not r["valid"]:continue
            if prior and prior["prompt"]!=r["prompt"]:raise ValueError("changed prompt")
            replacements.append([*key,r["source"],r["dir"]])
            chosen[key]=r
    if set(chosen)!=expected or any(not t["valid"] for t in chosen.values()):raise ValueError("missing or invalid rows")
    clients=meta["clients"]
    by_client={n:{(key,rep):row for (c,key,rep),row in chosen.items() if c==n} for n in clients}
    for idx in by_client[clients[0]]:
        if len({table[idx]["git_head"] for table in by_client.values()})!=1 or len({table[idx]["prompt"] for table in by_client.values()})!=1:
            raise ValueError("base revision or user prompt drift")
    summary={"selected":len(chosen),"initial_attempts":count,"history":len(history),"repaired":replacements,
             "rule":"Use latest primary rows, replace invalid rows only with first valid runner repair. All attempts and runner identities retained.",
             "runner_changes":args.changes,"sources":tables,
             "metrics":{c:group(list(rows.values())) for c,rows in by_client.items()},
             "initial":{c:group([r for r in baseline if r["client"]==c]) for c in clients},
             "all_attempts":{c:group([r for r in history if r["client"]==c]) for c in clients},
             "comparison":{c:paired(meta["cases"],by_client["codeagent"],by_client[c],meta["repeats"]) for c in clients if c!="codeagent"}}
    args.output.mkdir(parents=True,exist_ok=False)
    lm.save(args.output/"summary.json",summary)
    lm.save(args.output/"index.json",[{k:r.get(k) for k in ("source","dir","key","client","repeat","valid","pass","failed","sha256","changed","budget_verified")} |
        {"selected":chosen[identity(r)] is r} for r in history])
    table=["# 本机离线编码对照","","同一组 "+str(len(meta["cases"]))+" 道题，每题各跑 "+str(meta["repeats"])+" 次。对照已检查相同 Git 基线和用户提示。判定包含产物、隐藏测试、编辑范围、进程结果和能观测到的预算。缺失 token 用量或工具数时保留任务结果并单列。","",
       "|客户端|通过|比例|Wilson 95%|耗时 P50 / P95|预算记录缺失|","|---|---:|---:|---:|---:|---:|"]
    if clients==["codeagent"]:
        table[0]="# CodeAgent 本地模型验收"
        table[2]=f'使用隔离容器中的 Linux 程序运行 {len(meta["cases"])} 道题，每题 {meta["repeats"]} 次。核对产物、隐藏测试、编辑范围、进程结果和可观测预算。程序 SHA-256 为 `{binaries["codeagent"]}`。'
    for client in clients:
        r=summary["metrics"][client]
        low,high=r["wilson95_pct"]
        time=r["time_seconds"]
        table.append(f'|{client}|{r["passed"]}/{r["valid"]}|{r["percent"]}%|{low}–{high}%|{time["p50"]} / {time["p95"]} s|{r["budget_unknown"]}|')
        print(client,r["passed"],r["valid"],r["budget_unknown"],r["passed_and_budget_reported"],flush=True)
    if clients==["codeagent"]:
        table+=["","CodeAgent 使用 Chat Completions 连接本机模型。测试容器禁用外部网络。结果只代表指定的模型、任务与程序组合。"]
    else:
        table+=["","这些任务共用本地模型、温度、同组种子、容器和用户输入。系统提示、工具面、协议和各端计量能力不同。Codex 使用 Responses，Claude Code 使用 Messages，CodeAgent 使用 Chat Completions。运行环境为断网的一次性非特权容器，未调用厂商托管模型。不能从这个小样本推断整体产品等价。","","同一任务内的重复结果有关联。以下区间以题目为单位进行 10,000 次配对重抽样。",""]
    for c,d in summary["comparison"].items():
        lo,hi=d["paired_task_bootstrap95_pp"]
        table.append(f'- CodeAgent 对 {c} 的通过率差为 {d["point_difference_pp"]} 个百分点，区间 {lo} 至 {hi}。')
        print(c,d)
    table+=["",f"保留 {len(history)} 条原始尝试，主表只替换 {len(replacements)} 条无效记录。"+args.changes,"","## 逐题通过次数","","|题目|"+"|".join(clients)+"|","|---|"+"---:|"*len(clients)]
    for case in meta["cases"]:
        table.append("|"+case+"|"+"|".join(str(sum(by_client[c][case,i]["pass"] for i in range(1,meta["repeats"]+1))) for c in clients)+"|")
    table+=["","## CodeAgent 未通过的任务","","|题目|轮次|未通过检查|运行证据|","|---|---:|---|---|"]
    for r in by_client["codeagent"].values():
        if not r["pass"]:table.append(f'|{r["key"]}|{r["repeat"]}|{", ".join(r["failed"])}|[结果](../{r["source"]}/{r["dir"]}/result.json)|')
    (args.output/"report.md").write_text("\n".join(table)+"\n",encoding="utf8")
if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("study",type=Path)
    p.add_argument("--repairs",nargs="*",type=Path,default=[])
    p.add_argument("--changes",default="")
    p.add_argument("--output",type=Path,required=True)
    main(p.parse_args())
