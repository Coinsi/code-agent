"""Actual CLI and browser acceptance for restricted, audited workflow execution."""
import argparse,hashlib,importlib.util,json,os,subprocess,time
from pathlib import Path

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

def drive(binary,evidence,browser,gui):
    evidence.mkdir(parents=True,exist_ok=False)
    f=base.Suite(binary,evidence,"")
    report={"tests":[],"binary":hashlib.sha256(binary.read_bytes()).hexdigest(),"real_model_calls":0}
    f.config("patch=true\ncode_mode=true","workspace_write",strict=True)
    def passed(test):
        report["tests"].append(test)
        base.write(evidence/"workflow.json",report)
        print("PASS",test,flush=True)
    def star(source,expect=0,*args):
        (f.workspace/"check.star").write_bytes(source.encode("utf-8"))
        return json.loads(f.invoke("workflow","check.star",*args,expect=expect)[0])
    def status(id):
        return json.loads(f.invoke("flows","status",id)[0])
    def code(script,limit,allowed=("read_file","list_dir","search_files","code_mode")):
        only=sum((["--only-tool",t] for t in allowed),[])
        out,req=f.invoke("plan","检查模块","--max-tool-calls",str(limit),"--format","ndjson",*only,
                         steps=[("code_mode",{"script":script}),"done"])
        rows=[json.loads(line) for line in out.splitlines()]
        assert "code_mode" in base.protocol.tool_names(req[0]["tools"])
        return next(e["data"] for e in rows if e["kind"]=="tool.completed"),rows[-1]["data"]
    try:
        source='''rows = read_many(["calc.py","unicode.txt","calc.py","AGENTS.md","unicode.txt"])
require(len(rows) == 5)
if "🔎" in rows[1].lines[1].text and rows[3].complete:
    for row in rows:
        emit(row.lines[0].text)
else:
    require(False)
emit(len(files("*.py").results))
emit(grep("marker_alpha", "*.py").results[0].line)
emit(tool("read_file", {"path":"unicode.txt","start_line":3}).lines[0].text)
emit("yes" if rows[0] == rows[2] else "no")
'''
        flow=star(source)
        assert flow["status"]=="completed" and flow["tool_calls"]==8
        assert flow["results"]==["marker_alpha = 41","开头","marker_alpha = 41","REPO_RULE_SENTINEL","开头",1,1,"结尾","yes"],flow
        log=status(flow["id"])
        assert len(log["audit"])==16 and "REPO_RULE_SENTINEL" not in str(log)
        assert [r["phase"] for r in log["audit"][:8]]==["started"]*4+["finished"]*4
        assert all(len(r["output_sha256"])==64 for r in log["audit"] if r["phase"]=="finished")
        legacy={"version":1,"steps":[{"method":"workspace.read","params":{"path":"calc.py"}},
                                     {"method":"workspace.search","params":{"query":"marker_alpha"}},
                                     {"method":"session.list","params":{}}]}
        base.write(f.workspace/"flow.json",legacy)
        assert len(json.loads(f.invoke("workflow","flow.json")[0])["results"])==3
        passed("ordered parallel reads, branching, data, nested calls, private audit and legacy JSON")
        target=f.workspace/"calc.py"
        sample=target.read_bytes()
        marker=f.workspace/"release.txt"
        edits=r'''rows=read_many(["calc.py","unicode.txt"])
propose({"path":"calc.py","operation":"splice","old_text":"41","text":"42"})
propose({"path":"release.txt","operation":"create","text":"ready\n"})
emit("准备发布")
'''
        def unchanged():
            assert target.read_bytes()==sample and not marker.exists()
        preview=star(edits,3)
        unchanged()
        assert len(preview["proposed"])==2 and "+marker_alpha = 42" in preview["proposed"][0]["unified"]
        scope=preview["scope_sha256"]
        def blocked(src,scope=scope):
            result=star(src,1,"--approve",scope)
            assert "approval_expired" in result["error"],result
            unchanged()
        blocked(edits+"# changed\n")
        reference=f.workspace/"unicode.txt"
        saved=reference.read_bytes()
        reference.write_bytes(b"new evidence")
        blocked(edits)
        reference.write_bytes(saved)
        policy=f.home/"policy.toml"
        policy.write_text('deny_paths=["forbidden.txt"]\n',encoding="utf8")
        blocked(edits)
        policy.unlink()
        applied=star(edits,0,"--approve",scope)
        cid=applied["checkpoint"]
        assert b"42" in target.read_bytes() and marker.read_bytes()==b"ready\n"
        assert status(applied["id"])["audit"][-1]["checkpoint"]==cid
        f.invoke("rewind",cid)
        unchanged()
        blocked(edits)
        passed("real diff, changed source, dependent read, permission change, approved batch, rewind and replay rejection")
        policy.write_text('deny_paths=["unicode.txt"]\ndeny_tools=["edit_files"]\n',encoding="utf8")
        for bad in ('emit(read("unicode.txt"))','propose({"path":"other","operation":"create","text":"!"})'):
            assert "policy_denied" in star(bad,1)["error"]
        policy.unlink()
        for bad in ('load("x","y")','import os','x=open("calc.py")','tool("run_program",{})',
                    'emit(read("../home/config.toml"))','tool("session.list", {"query":"x"})\nrequire(False)',
                    'propose({"operation":"replace","path":"calc.py","text":"x"})',
                    'emit(read("/etc/hosts"))','while True:\n    pass','assert(False)'):
            assert star(bad,1)["status"]=="failed"
        unchanged()
        x='['+','.join('1' for _ in range(75))+']'
        assert "data budget" in star('x=[]\nfor i in '+x+':\n    x=[x]',1)["error"]
        assert "instruction budget" in star('for i in '+x+':\n    for j in '+x+':\n        pass',1)["error"]
        assert "tool budget" in star('for i in '+x+':\n    read("calc.py")',1)["error"]
        assert "output limit" in star('for i in '+x+':\n    emit("a")\n    emit("b")',1)["error"]
        passed("imports, processes, invalid paths, policy, write conflicts and data, instruction, call and output bounds")
        event,total=code('emit(read_many(["calc.py","unicode.txt"])[1].lines[1].text)',3)
        assert event["success"] and "第二行" in event["output"] and total["tool_calls"]==3,event
        event,total=code('emit(read_many(["calc.py","unicode.txt"]))',2)
        assert not event["success"] and "budget" in event["output"] and total["tool_calls"]==1,event
        event,total=code('emit(read("calc.py"))',2,["code_mode"])
        assert not event["success"] and "excluded tool" in event["output"]
        event,total=code('propose({"path":"release.txt","operation":"create","text":"model"})',3)
        assert not event["success"]
        event,total=code('tool("workspace.search",{"query":"marker"})',3)
        assert not event["success"]
        unchanged()
        passed("tool allowlist and budget include inner operations, model cannot propose or call private legacy tools")
        folder=f.workspace/"volume"
        folder.mkdir()
        for i in range(192):
            (folder/str(i)).write_bytes(b"fixture\n"*16384)
        long='for i in '+x+':\n    grep("never seen")\n'+edits
        assert star(long,124,"--timeout-secs","1")["status"]=="timeout"
        for action in ("cancel","crash"):
            proc=subprocess.Popen([binary,"--home",f.home,"-C",f.workspace,"workflow","check.star","--timeout-secs","60"],stdout=subprocess.PIPE)
            try:
                for i in range(60):
                    live=[r for r in json.loads(f.invoke("flows")[0]) if r["status"]=="running"]
                    if live:break
                    time.sleep(.08)
                assert len(live)==1,proc.poll()
                job=live[0]["id"]
                if action=="cancel":
                    f.invoke("flows","cancel",job)
                    assert proc.wait(15)==130 and json.loads(proc.stdout.read())["status"]=="cancelled"
                else:
                    proc.kill();proc.wait(10)
                assert status(job)["status"]==("cancelled" if action=="cancel" else "unknown")
                unchanged()
            finally:
                if proc.poll() is None:proc.kill();proc.wait()
        passed("wall clock deadline, cross-process cancellation, abrupt exit, unknown status, no writes")
        (f.workspace/"check.star").write_text(edits,encoding="utf8")
        if gui:
            env={k:v for k,v in os.environ.items() if k not in ("OPENAI_API_KEY","ANTHROPIC_API_KEY","CODEAGENT_API_KEY")}
            env["NO_PROXY"]="localhost,127.0.0.1"

            p=subprocess.Popen([binary,"--home",f.home,"-C",f.workspace,"ui","--no-open"],stdout=subprocess.PIPE,env=env)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(Path(__file__).with_name("workflow.cjs")),evidence,browser],input=url,capture_output=True,text=True,
                 encoding="utf8",errors="replace",timeout=130,env=env)
                if q.returncode:
                    import re
                    raise RuntimeError(re.sub(r"[a-f0-9]{64}","[private]",q.stderr[-1400:]))
                p.wait(30)
                assert marker.read_bytes()==b"ready\n" and b"42" in target.read_bytes()
                passed("Chromium desktop and mobile project workflow, preview, approval and checkpoint")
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
