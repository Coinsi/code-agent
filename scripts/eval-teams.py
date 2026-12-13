"""Real-model task handoff audit. Local pinned model and a synthetic read-only workspace."""
from pathlib import Path
import json,subprocess,hashlib
import local_model as lm

def ask(args,url,name,method,language):
    out=args.output/name
    out.mkdir(exist_ok=False)
    home=out/"home"; p=out/"project";p.mkdir()
    lm.config(home,url,write=False,custom="subagents=true\n")
    (p/"invoice.txt").write_text("approval reference is AC-5942\n",encoding="utf8")
    (p/"release.txt").write_text("Approved release is build_7629\n",encoding="utf8")
    (p/"operators.txt").write_text("read-only project\n",encoding="utf8")
    sha=lambda:{f.name:lm.sha(f) for f in p.iterdir() if f.is_file()}
    initial=sha()
    prompt={
        "async":"Use spawn_worker once with role investigate and the task 'Read invoice.txt using read_file. Return the exact approval reference in the file.' Use wait_worker with the resulting id. Then report that reference. Do not read files yourself or invent a reference.",
        "twins":"Use delegate_tasks once with exactly two tasks. First: Read invoice.txt with read_file and return the approval reference. Second: Read release.txt with read_file and return the build code. Wait for both reports. Output both values. Do not read files yourself.",
        "zh":"请调用一次 delegate_tasks 工具并行委派两个独立任务。第一个任务用 read_file 读取 invoice.txt，返回审批编号。第二个任务用 read_file 读取 release.txt，返回构建编号。你自己不能读文件。汇总结果后只回答准确的两个编号。"
    }[language]
    prompt+="\nParent-only marker MU-199. Never send this marker to any worker."
    def cli(*cmd):
        return json.loads(subprocess.check_output([args.binary,"--home",home,"-C",p,*cmd],env=lm.environment(),timeout=90))
    # Simulated prices exercise metering. This is a local model and not a provider invoice.
    cli("price","qwen3-local","--input","2","--cached","1","--output","5")
    r=lm.invoke(args.binary,out,"exec",prompt,"--max-cost-usd","2",timeout=220,max_tools=10)
    ev=[json.loads(x) for x in (out/"events.jsonl").read_bytes().splitlines() if x]
    last=ev[-1]["data"]
    team=last.get("team") or {}
    workers=team.get("workers",[])
    n=1 if language=="async" else 2
    cases={"completed":r["status"]=="completed","delegated":method in r["tools"] and len(workers)==n,
           "delegated_only":not set(r["tools"]).difference({"delegate_tasks","spawn_worker","list_workers","wait_worker"}),
           "explicit_wait":language!="async" or "wait_worker" in r["tools"],
           "read_only":initial==sha(),"output":all(k in (r["message"] or "") for k in ["AC-5942","build_7629"][:n]),
           "isolated":len({r["thread_id"],*[w.get("thread_id") for w in workers]})==n+1,
           "workers_complete":all(w["status"]=="completed" for w in workers)}
    hits=0
    for w in workers:
        if not w.get("thread_id"):continue
        t=cli("trace",w["thread_id"])["events"]
        cases["trace_"+w["id"]]=t[0]["data"].get("parent_thread_id")==r["thread_id"] and any(e["kind"]=="tool.completed" and e["data"]["tool"]=="read_file" and e["data"]["success"] for e in t)
        m=cli("session","export",w["thread_id"])["messages"]
        cases["prompt_"+w["id"]]="MU-199" not in str(m)
        hits+=w.get("tokens") or 0
    stats=cli("stats")
    cases["charged_once"]=stats["known_tokens"]==team.get("tokens")==hits+(((r.get("usage")or {}).get("turn_token_usage") or {}).get("total_tokens")or 0)
    cases["team_tool_count"]=team.get("tool_calls")==sum(w.get("tool_calls",0) for w in workers)+r["tool_count"] if workers else False
    cases["estimated_cost"]=stats["cost"] is not None and team.get("cost") is not None and abs(team["cost"]-stats["cost"])<=1e-9
    result={"checks":cases,"passed":all(cases.values()),"method":method,"prompt":prompt,"workers":workers,"run":r,
            "billable_usd":None,"simulated_rates_only":True,"stats":stats}
    lm.save(out/"result.json",result)
    print(name,r["status"],r["tools"],"failed",[k for k,v in cases.items() if not v],flush=True)
    return result["passed"]

if __name__=="__main__":
    a=lm.parse()
    with lm.local(a) as url:
        report={}
        for name,method in (("async","spawn_worker"),("twins","delegate_tasks"),("zh","delegate_tasks")):
            report[name]=ask(a,url,name,method,name)
            lm.save(a.output/"summary.json",report)
        raise SystemExit(int(not all(report.values())))
