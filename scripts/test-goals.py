"""Real scheduler, in-process repair engine and protected host checks on disposable files."""
import argparse, copy, hashlib, importlib.util, json, os, subprocess, sys, threading, time
from pathlib import Path
spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec);spec.loader.exec_module(base)

def run(binary,out,browser,gui):
    out.mkdir(exist_ok=False,parents=True)
    suite=base.Suite(binary,out,"")
    cmd=[str(binary),"--home",str(suite.home),"-C",str(suite.workspace)]
    files=suite.workspace
    target=files/"calc.py"
    src=b"marker_alpha = 41\n"
    good=b"marker_alpha = 42\n"
    queue=files/"queue.json"
    case={"goal":"Change marker_alpha to 42","steps":[{"name":"implement","prompt":"Implement the approved change","repair":{
        "files":["calc.py"],"rules":[{"path":"calc.py","kind":"line","text":"marker_alpha = 42"}],"repair_attempts":1}}],
        "max_runs":4,"max_tokens":5000,"max_tool_calls":12,"timeout_secs":120,"notify":"all"}
    criteria=case["steps"][-1]["repair"]
    read=("read_file",{"path":"calc.py"})
    def edit(n=42):return ("edit_file",{"path":"calc.py","operation":"splice","old_text":"41","text":str(n),"expected_sha256":"last_read"})
    sha=hashlib.sha256(binary.read_bytes()).hexdigest()
    passed=[]
    def done(title,**facts):
        print("PASS",title,flush=True)
        passed.append({"case":title,**facts})
        base.write(out/"goals.json",{"binary":sha,"real_model_calls":0,"tests":passed})
    def job(*args,error=None):
        p=subprocess.run(cmd+["job",*args],timeout=130,capture_output=True)
        raw=(p.stdout+p.stderr).decode("utf8",errors="replace")
        if error is not None:
            assert p.returncode and error in raw,(args,error,raw[:500])
            return
        assert p.returncode==0,(args,raw[-900:])
        return json.loads(p.stdout)
    def preview(plan=case):
        base.write(queue,plan)
        result=job("preview",queue.name)["repair"]
        assert result["scope"]["versions"]["calc.py"]==hashlib.sha256(target.read_bytes()).hexdigest()
        return result["approval_sha256"]
    def create(plan=case):
        return job("create",queue.name,"--approve",preview(plan))["id"]
    def execute(jid,steps,status):
        suite.model.steps=steps.copy()
        start=len(suite.model.requests)
        r=job("run",jid)
        assert r["status"]==status and not suite.model.steps,(status,str(r)[-1250:],suite.model.steps)
        return r["job"],suite.model.requests[start:]
    def approve(jid):
        nonce=job("scope",jid)["approval_sha256"]
        job("authorize",jid,"--approve",nonce)
    def configure(strict=False):
        suite.config("exec=true\npatch=true","workspace_write",strict=strict)
    try:
        configure()
        target.write_bytes(src)
        token=preview()
        job("create",queue.name,error="approval_required")
        target.write_bytes(src+b"# external\n")
        job("create",queue.name,"--approve",token,error="approval_expired")
        target.write_bytes(src)
        base.write(queue,{**case,"max_tool_calls":115})
        job("create",queue.name,"--approve",token,error="approval_expired")
        for bad in ({**case,"repeat_secs":15},{**case,"max_runs":0},{**case,"max_tool_calls":None}):
            base.write(queue,bad)
            job("preview",queue.name,error="invalid" if bad.get("max_runs")==0 else "repair")
        base.write(queue,case)
        jid=job("create",queue.name,"--approve",token)["id"]
        job("create",queue.name,"--approve",token,error="approval_expired")
        rules=files/"AGENTS.md";raw=rules.read_bytes()
        rules.write_bytes(raw+b"\nRule added\n")
        execute(jid,[],"authorization_required")
        rules.write_bytes(raw)
        job("message",jid,"Recheck both reports")
        execute(jid,[],"authorization_required")
        job("authorize",jid,error="approval_required")
        approve(jid)
        done("mandatory preview, one-time binding to files, rules, messages and budgets, repeat rejection")
        victim=files/"keep.txt";victim.write_bytes(b"KEEP")
        extra={"path":"keep.txt","expected_sha256":hashlib.sha256(b"KEEP").hexdigest(),"operation":"replace","text":"bad"}
        result,req=execute(jid,[read,("edit_files",{"edits":[edit()[1],extra]}),
          ("edit_file",{"path":"calc.py","operation":"delete","expected_sha256":"last_read"}),"claimed success",
          read,edit(),"ready"],"completed")
        row=result["history"][-1]
        assert row["verification"]["status"]=="passed" and row["verification"]["attempt"]==2 and len(row["checkpoints"])==1,row
        assert result["attempts"]==1 and result["usage"]["tools"]==5 and target.read_bytes()==good and victim.read_bytes()==b"KEEP",result
        names=set(base.protocol.tool_names(req[0]["tools"]))
        assert {"edit_file","read_file"}<=names<=set(["edit_file","edit_files","read_file","list_dir","search_files"])
        assert "job_scope_denied" in str(req[2]) and "job_scope_denied" in str(req[3])
        assert "Recheck both reports" in str(req[0]) and "missing_changes" in str(req[4])
        done("out-of-scope batch and deletion rejected before writing, no-op fails, bounded repair reaches verified file",tools=sorted(names),checkpoint=row["checkpoints"][0])
        target.write_bytes(src)
        graph=copy.deepcopy(case)
        graph["steps"]=[{"name":"read","prompt":"read the calculation"},{"name":"compare","prompt":"compare formulae"},graph["steps"][0]]
        graph["parallelism"]=2
        graph["steps"][-1]["needs"]=["read","compare"]
        r,req=execute(create(graph),["report-A","report-B",read,edit(),"fixed"],"completed")
        assert all(v=="done" for v in r["states"].values()) and r["attempts"]==3
        assert "report-A" in str(req[2]) and "report-B" in str(req[2])
        assert target.read_bytes()==good
        done("a single terminal writer receives both independent reports, shares scheduler budget and writes once")
        target.write_bytes(src)
        cfg=suite.home/"integrations.json"
        program="from pathlib import Path;import sys;print('repair-evidence'); sys.exit(int(Path('calc.py').read_bytes()!=b'marker_alpha = 42\\n'))"
        checks={"trusted":{"command":sys.executable,"args":["-I","-B","-c",program]}}
        base.write(cfg,checks)
        base.write(suite.home/"checks.json",{"unit":{"integration":"trusted","kind":"test","repeatable":True}})
        by_test=copy.deepcopy(case)
        by_test["steps"][0]["repair"]={"files":["calc.py"],"checks":["unit"],"repair_attempts":1}
        jid=create(by_test)
        base.write(cfg,{"trusted":{"command":sys.executable,"args":["--version"]}})
        execute(jid,[],"authorization_required")
        base.write(cfg,checks)
        r,req=execute(jid,[read,edit(43),"try",read,("edit_file",{"path":"calc.py","operation":"splice","old_text":"43","text":"42","expected_sha256":"last_read"}),"fixed"],"completed")
        row=r["history"][-1]
        assert target.read_bytes()==good and row["verification"]["checks"][0]["exit"]==0 and "repair-evidence" in str(req[3])
        assert len(row["checkpoints"])==2 and r["usage"]["tools"]==6
        done("verifier configuration drift stops before inference, real check fails then passes on the second edit")
        target.write_bytes(src)
        r,_=execute(create({**case,"max_tool_calls":1}),[read,edit()],"budget_exceeded")
        assert r["usage"]["tools"]==1 and target.read_bytes()==src
        jid=create()
        job("pause",jid)
        execute(jid,[],"paused")
        job("resume",jid)
        r,_=execute(jid,["claimed","still nothing"],"blocked")
        assert r["states"]=={"implement":"failed"} and r["history"][-1]["verification"]["status"]=="missing_changes"
        job("retry",jid,"implement")
        execute(jid,[],"authorization_required")
        approve(jid)
        r,_=execute(jid,[read,edit(),"actual fix"],"completed")
        assert target.read_bytes()==good and r["attempts"]==2
        done("tool budget stops before edit, pause and resume, failed literal checks block and explicit retry requires fresh approval")
        target.write_bytes(src)
        configure(True)
        jid=create()
        r,_=execute(jid,[],"approval_required")
        assert r["attempts"]==0 and target.read_bytes()==src
        done("unattended execution leaves a strict repair pending before any inference or claim")
        if gui:
            suite.model.steps=[read,edit(),"done",read,("edit_file",{"path":"calc.py","operation":"splice","old_text":"42","text":"44","expected_sha256":"last_read"})]
            p=subprocess.Popen(cmd+["ui","--no-open"],stdout=subprocess.PIPE)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(Path(__file__).with_name("goals.cjs")),out,browser],input=url,capture_output=True,text=True,
                    encoding="utf8",errors="replace",timeout=180)
                if q.returncode:raise RuntimeError(q.stderr[-2200:].replace(url,"[local]"))
                p.wait(30)
                assert not suite.model.steps and target.read_bytes()==good
                done("Chromium creates and previews a repair, accepts the exact diff, verifies receipt and declines another on mobile")
            finally:
                if p.poll() is None:p.terminate();p.wait(20)
    finally:
        suite.server.shutdown();suite.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",default="C:/Program Files/Google/Chrome/Application/chrome.exe")
    p.add_argument("--no-browser",action="store_true")
    a=p.parse_args()
    run(a.binary.resolve(),a.evidence.resolve(),a.browser,not a.no_browser)
