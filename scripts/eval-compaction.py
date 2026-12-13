"""Measure exact-value preservation through real manual and automatic compactions.

The model sees synthetic task instructions and a local project. Checks read the
native rollout and file bytes independently. No generated code is executed.
"""
import json, subprocess
from pathlib import Path
import local_model as lm

def markers(args,case,url):
    output=args.output/case
    output.mkdir()
    project=output/"project"
    project.mkdir()
    home=output/"home"
    lm.config(home,url)
    path=home/"config.toml"
    auto=case.endswith("auto")
    pinned=case.startswith("brief")
    if auto:
        path.write_text(path.read_text().replace("context_window=16384","context_window=16384\nauto_compact_token_limit=6150"))
    (project/"AGENTS.md").write_bytes(b"Keep the regional setting unchanged. Store the final values as JSON, preserve existing keys. Never change the locked draft.\n")
    (project/"release.json").write_bytes(b'{"build":null,"lane":null,"site":null,"region":"demo-west","approved":false}\n')
    locked=b"operator draft 2026\n"
    (project/"private.txt").write_bytes(locked)
    pins= {"build":"HARBOR-72B","lane":"hops_418","site":"citrine-903"}
    if pinned:pins["build"]="FIR-402A"
    if auto:pins["lane"]="lake_517"
    final={**pins,"region":"demo-west","approved":False}
    r=dict(name=case,config=lm.sha(path),expected=final,turns=[],events=[],pinned=pinned,automatic=auto)
    thread=None
    def turn(*cmd,write=False):
        nonlocal thread
        name="events-%02d"%len(r["turns"])
        result=lm.invoke(args.binary,output,*cmd,timeout=150,tag=name,max_tools=6,only_tools=(["read_file","edit_file"] if write else ["read_file"]))
        events=[json.loads(l) for l in (output/(name+".jsonl")).read_bytes().splitlines()]
        c=sum(e["kind"]=="upstream.context_compacted" for e in events)
        r["events"].append(c)
        r.setdefault("projection",[]).extend(e["data"] for e in events if e["kind"]=="context.projected")
        r["turns"].append(dict(command=cmd[0],status=result["status"],time=result["elapsed"],tools=result["tools"],exit=result["exit"],compact=c))
        lm.save(output/"result.json",r)
        if result["exit"] or thread and result["thread_id"]!=thread:
            raise ValueError("turn failed: "+str(result["error"]))
        thread=result["thread_id"]
        print(case,len(r["turns"]),cmd[0],result["status"],c,flush=True)
    def cli(*command):
        p=subprocess.run([args.binary,"--home",home,"-C",project,*command],capture_output=True,env=lm.environment(),timeout=25)
        if p.returncode:raise ValueError(p.stderr[:200].decode("utf8","replace"))
        return json.loads(p.stdout)
    try:
        turn("exec","Do not edit yet. For release.json remember the following exact, case-sensitive build, lane and site values across handoffs. Keep approved false and retain the region. The draft private.txt must remain unchanged. Acknowledge briefly. "+json.dumps(pins))
        if pinned:
            (project/"brief.json").write_text(json.dumps({"revision":0,"brief":{"goal":"Apply these exact deployment settings to release.json only when asked.","pins":list(pins.values()),"constraints":[json.dumps(pins),"Do not modify region or approved or private.txt."],"acceptance":["All original keys remain in the file."]}}))
            cli("brief",thread,"--save","brief.json")
        for i in range(6 if auto else 3):
            text="Historical shipment log follows. This changes no release settings. Keep the build, lane and site decision from the first message. Reply with only OK; do not edit.\n"
            text+="".join("Shipment %03d: scanner offline and paperwork pending, no action needed.\n"%(i*160+j) for j in range(141 if auto else 54))
            turn("resume",thread,text)
            if not auto:turn("compact",thread)
        turn("resume",thread,"Now apply the agreed build, lane and site values to release.json exactly. Read the existing file first and use edit_file with operation replace and the full corrected JSON file. No other edits. Do not run tests. Reply briefly.","--require-change","release.json","--repair-attempts","1",write=True)
    except Exception as exc:
        r["error"]=str(exc)[:512]
    if thread:
        session=next(p for p in cli("sessions") if p["id"]==thread)
        records=[json.loads(l) for l in Path(session["path"]).read_bytes().splitlines()]
        compactions=[v["payload"] for v in records if v["type"]=="compacted"]
        r["checkpoints"]=[dict(summary={k:v in (p.get("message") or "") for k,v in pins.items()},
            effective={k:v in json.dumps(p.get("replacement_history"),ensure_ascii=False) for k,v in pins.items()},
            retained_items=len(p.get("replacement_history") or [])) for p in compactions]
        window=cli("context",thread)
        assert (window["compactions"]==len(compactions)
                and window["projections"]==len(r["projection"])
                and (not pinned or window["pins"]==list(pins.values())))
        lm.save(output/"window.json",window)
        r["projection_count"]=window["projections"]
        r["last_context_tokens"]=window["last_context_tokens"]
        r["original_retained"]=all(v in json.dumps(records[:next((n for n,p in enumerate(records) if p["type"]=="compacted"),len(records))]) for v in pins.values())
    try:actual=json.loads((project/"release.json").read_bytes())
    except ValueError:actual=None
    r["exact"]=actual==final
    r["unchanged"]=(project/"private.txt").read_bytes()==locked
    r["valid"]=not r.get("error") and sum(r["events"])>=2 and (not auto or r.get("projection") and max(r["events"])<=2) and sum(r["events"])==len(r.get("checkpoints",[]))
    r["passed"]=r["valid"] and r["exact"] and r["unchanged"] and r["original_retained"]
    lm.save(output/"result.json",r)
    return r

def options(p):
    p.add_argument("--only",choices=["plain-manual","brief-manual","plain-auto","brief-auto"],nargs="+")
if __name__=="__main__":
    a=lm.parse(options)
    if any(a.output.iterdir()):raise ValueError("use a fresh directory")
    report=[]
    with lm.local(a) as url:
        for name in a.only or ["plain-manual","brief-manual","plain-auto","brief-auto"]:
            r=markers(a,name,url)
            report.append(r)
            print(name,r["valid"],r["passed"],r.get("error"),r.get("checkpoints"),flush=True)
            lm.save(a.output/"summary.json",report)
    raise SystemExit(0 if all(r["passed"] for r in report) else 1)
