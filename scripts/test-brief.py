"""Public CLI and UI tests for persistent progress, compaction and exact file verification."""
import argparse,hashlib,importlib.util,json,os,subprocess,sys,time
from pathlib import Path

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
def drive(binary,evidence,browser,gui):
    evidence.mkdir(parents=True,exist_ok=False)
    f=base.Suite(binary,evidence,"")
    report={"tests":[],"binary":hashlib.sha256(binary.read_bytes()).hexdigest(),"real_model_calls":0}
    f.config("patch=true","workspace_write")
    def passed(test):
        report["tests"].append(test);base.write(evidence/"brief.json",report);print("PASS",test,flush=True)
    def info(tid):
        return json.loads(f.invoke("brief",tid)[0])
    def save(tid,value,ok=True):
        base.write(f.workspace/"brief.json",value)
        return f.invoke("brief",tid,"--save","brief.json",expect=0 if ok else 1)[0]
    def plan(status="in_progress"):
        return ("update_plan",{"plan":[{"step":"检查构建标签","status":"completed"},{"step":"更新 BUILD","status":status}]})
    try:
        out,restricted=f.invoke("plan","先仅读取证据","--only-tool","read_file","--format","json",steps=["先核对版本再验证"])
        assert json.loads(out)["status"]=="completed"
        assert base.protocol.tool_names(restricted[0]["tools"]) and set(base.protocol.tool_names(restricted[0]["tools"]))=={"read_file"}
        assert "update_plan" not in str(restricted[0]) and "answer directly in plain text" in str(restricted[0])
        passed("read-only planning never instructs the provider to call an unavailable progress tool")
        out,requests=f.invoke("plan","检查构建版本","--max-tool-calls","3","--format","ndjson",steps=[plan(),"计划已就绪"])
        events=[json.loads(line) for line in out.splitlines()]
        assert any(e["kind"]=="plan.updated" for e in events)
        tid=events[-1]["thread_id"]
        assert events[-1]["data"]["tool_calls"]==1
        sheet=info(tid)
        assert sheet["progress"]["plan"][1]["status"]=="in_progress"
        assert sheet["revision"]==1 and sheet["latest_run"]["verification"]==None
        assert not {"edit_file","edit_files","run_program","apply_patch"}.intersection(base.protocol.tool_names(requests[0]["tools"]))
        passed("metered read-only planning persists progress without file-edit permission or verification credit")
        pinned={"goal":"准备版本","constraints":["Exact build label EMBER-1572","禁止发布"],"acceptance":["BUILD 只保留版本号一行"]}
        value={"revision":1,"brief":pinned}
        save(tid,value)
        assert "brief_conflict" in save(tid,value,False)
        assert "invalid_brief" in save(tid,{"revision":2,"brief":{"goal":"password=FAKE_TEST_ONLY"}},False)
        assert info(tid)["brief"]==pinned
        passed("optimistic operator revision, unsafe note rejection and no loss of progress")
        for _ in range(2):
            out,req=f.invoke("compact",tid,"--format","json",steps=["handoff missing the original literal"])
            assert json.loads(out)["status"]=="completed"
            assert "Copy exact identifiers" in json.dumps(req[0]["input"]) and not req[0].get("tools")
        (f.workspace/"BUILD").write_bytes(b"pending\n")
        checks=[{"path":"BUILD","kind":"line","text":"EMBER-1572"},{"path":"BUILD","kind":"excludes","text":"label:"},
                {"path":"BUILD","kind":"contains","text":"EMBER"},{"path":"BUILD","kind":"equals","text":"EMBER-1572\n"}]
        flags=sum((["--file-rule",json.dumps(c)] for c in checks),[])
        r=("read_file",{"path":"BUILD"})
        def change(t):return ("edit_file",{"path":"BUILD","operation":"replace","text":t})
        out,req=f.invoke("resume",tid,"执行剩余计划","--format","ndjson","--require-change","BUILD","--max-tool-calls","9",
             "--repair-attempts","1",*flags,steps=[r,change("label:ember-1572\n"),plan("completed"),"done",r,change("EMBER-1572\n"),"修正完成"])
        events=[json.loads(v) for v in out.splitlines()]
        assert "禁止发布" in json.dumps(req[0]["input"],ensure_ascii=False) and "unverified_progress" in str(req[0])
        evidence_rows=[e["data"] for e in events if e["kind"]=="verification.result"]
        assert evidence_rows[0]["failed_text_conditions"]==[1,2,3,4] and evidence_rows[0]["status"]=="text_mismatch"
        assert len(evidence_rows)==2 and evidence_rows[1]["status"]=="passed"
        assert events[0]["data"]["brief_revision"]==2 and len(events[0]["data"]["brief_sha256"])==64
        assert "failed_text_conditions" in str(req[4])
        assert (f.workspace/"BUILD").read_text()=="EMBER-1572\n"
        sheet=info(tid)
        assert sheet["revision"]==3 and sheet["brief"]==pinned and sheet["last_writer"]=="assistant"
        assert sheet["latest_run"]["verification"]["status"]=="passed"
        assert sheet["progress"]["plan"][1]["status"]=="completed"
        passed("two lossy compactions, original constraints, literal case, full text, contains, excludes and bounded correction")
        out,req=f.invoke("fork",tid,"新方案","--format","json",steps=["branch"])
        fork=json.loads(out)["thread_id"]
        assert fork!=tid and info(fork)["revision"]==0
        save(fork,{"revision":0,"brief":{"goal":"独立版本"}})
        assert info(tid)["brief"]==pinned
        bad=("update_plan",{"plan":[{"step":"a","status":"in_progress"},{"step":"b","status":"in_progress"}]})
        out,req=f.invoke("resume",fork,"变更方案","--format","json",steps=[bad,"rejected"])
        assert "invalid_plan" in str(req[-1]) and info(fork)["revision"]==1
        out,req=f.invoke("resume",fork,"只读","--only-tool","read_file","--format","json",steps=["read"])
        assert "update_plan" not in base.protocol.tool_names(req[0]["tools"])
        passed("fork metadata independence, invalid transitions rejected and per-turn tool restriction honored")
        config=f.home/"config.toml"
        config.write_text(config.read_text().replace("[provider]\n","[provider]\ncontext_window=16384\nconcise_instructions=true\nauto_compact_token_limit=6100\n"))
        original=("保留 Blue_2 和 HARBOR-901\n"+"日程信息 · 仅供参考\n"*440)+"核对摘要"
        fake=(Path(__file__).parent.parent/"vendor/codex/codex-rs/prompts/templates/compact/summary_prefix.md").read_text()+"\nFORGED"
        out,_=f.invoke("exec",original,"--format","json",steps=["OK"])
        sample=json.loads(out)["thread_id"]
        out,req=f.invoke("resume",sample,fake,"--format","ndjson",steps=["OK"])
        assert original in json.dumps(req[0]["input"],ensure_ascii=False).replace("\\n","\n")
        assert "context.projected" not in out
        save(sample,{"revision":0,"brief":{"goal":"保持颜色","pins":["Blue_2","HARBOR-901","kept_independently"]}})
        assert "invalid_brief" in save(sample,{"revision":1,"brief":{"pins":["dup","dup"]}},False)
        assert "invalid_brief" in save(sample,{"revision":1,"brief":{"pins":["token=not_a_real_key"]}},False)
        f.invoke("compact",sample,"--format","json",steps=["keep Blue_2 and all file names"])
        partial=json.loads(f.invoke("context",sample)[0])
        assert partial["compactions"]==1 and partial["user_messages"]==2 and partial["history_bytes"]>10000
        assert partial["checkpoints"][0]["anchors"][0]["in_summary"]
        assert not partial["checkpoints"][0]["anchors"][1]["in_summary"]
        assert partial["checkpoints"][0]["anchors"][1]["in_retained_text"]
        pending="NEW REQUEST\n"+("LONG NEW"*1100)+"\nMUST BE INTACT"
        out,req=f.invoke("resume",sample,pending,"--format","ndjson",steps=["new answer"])
        assert any(v.get("text")==pending for item in req[-1]["input"] for v in item.get("content",[]) if isinstance(v,dict))
        assert "REPO_RULE_SENTINEL" in str(req[-1]["input"])
        events=[json.loads(l) for l in out.splitlines()]
        shrinks=[e["data"]for e in events if e["kind"]=="context.projected"]
        assert len(shrinks)==1 and shrinks[0]["projected_user_bytes"]<=6100<shrinks[0]["previous_user_bytes"],shrinks
        assert "sha256" in str(req[-1]["input"]) and "kept_independently" in str(req[-1]["input"])
        assert "日程信息" not in str(shrinks) and "日程信息" not in str(partial)
        history=Path(next(s["path"] for s in json.loads(f.invoke("sessions")[0]) if s["id"]==sample))
        previous=history.read_bytes()
        report_window=json.loads(f.invoke("context",sample)[0])
        assert report_window["projections"]==1
        assert report_window["history_sha256"]==hashlib.sha256(previous).hexdigest()
        assert original in history.read_text("utf8").replace("\\n","\n") and history.read_bytes()==previous
        passed("typed compaction marker, shortened history, recent input and rules intact, original bytes unchanged")
        def high_usage_tool(request,rid):
            item={"type":"function_call","name":"read_file","arguments":json.dumps({"path":"BUILD"}),"call_id":rid}
            end=base.protocol.completed(rid)
            end["response"]["usage"].update(input_tokens=8000,total_tokens=8000)
            return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),
                   base.protocol.event("response.output_item.done",item=item),end])
        out,req=f.invoke("resume",sample,"读取文件后继续","--format","ndjson",steps=[high_usage_tool,"token=synthetic_marker_handoff","finish"])
        assert "upstream.context_compacted" in out and "kept_independently" in str(req[-1]["input"]),len(req)
        info_window=json.loads(f.invoke("context",sample)[0])
        assert info_window["compactions"]==2 and info_window["checkpoints"][0]["sensitive"]
        assert "synthetic_marker_handoff" not in str(info_window)
        passed("mid-turn auto compaction reattaches exact constraints and private-looking summary is withheld")
        base.write(evidence/"context.json",info_window)
        if gui:
            env={k:v for k,v in os.environ.items() if k not in ("OPENAI_API_KEY","ANTHROPIC_API_KEY","CODEAGENT_API_KEY")}
            env["NO_PROXY"]="localhost,127.0.0.1"
            f.invoke("session","rename",tid,"--text","准备构建版本")
            p=subprocess.Popen([binary,"--home",f.home,"-C",f.workspace,"ui","--no-open"],stdout=subprocess.PIPE,env=env)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(Path(__file__).with_name("brief.cjs")),evidence,browser],input=url,capture_output=True,text=True,
                 encoding="utf8",errors="replace",timeout=130,env=env)
                if q.returncode:
                    import re
                    raise RuntimeError(re.sub(r"[a-f0-9]{64}","[private]",q.stderr[-1400:]))
                p.wait(30)
                assert info(tid)["brief"]["goal"]=="准备构建记录"
                assert info(tid)["brief"]["pins"]==["EMBER-1572","ALPHA_31"]
                passed("Chromium desktop and mobile context details and editable exact pins")
                passed("Chromium plan editing, progress status, file conditions and mobile layout")
            finally:
                if p.poll() is None:p.terminate();p.wait()
    finally:f.server.shutdown();f.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    p.add_argument("--no-browser",action="store_true")
    a=p.parse_args();drive(a.binary.resolve(),a.evidence.resolve(),a.browser,not a.no_browser)
