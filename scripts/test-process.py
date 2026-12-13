"""Run actual OS commands in a disposable project, test child-tree lifetime and check reports."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import time

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
sha=lambda b:hashlib.sha256(b).hexdigest()

def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,evidence,"")
    project=s.workspace
    tests=[]
    def passed(title):
        tests.append(title)
        base.write(evidence/"process.json",{"cases":tests,"real_model_calls":0,"sha256":sha(binary.read_bytes())})
        print("PASS",title,flush=True)
    def call(*args,ok=True,raw=False,err=None):
        cmd=[str(binary),"--home",str(s.home),"-C",str(project),*args]
        p=subprocess.run(cmd,capture_output=True,timeout=50,env=dict(os.environ,CODEAGENT_TEST_PRIVATE="not-a-child-value"))
        if err:
            assert p.returncode and err in str(p.stderr+p.stdout),(err,p.stdout[-400:],p.stderr[:300])
            return
        assert (p.returncode==0)==ok,(args[:4],p.stdout[-850:],p.stderr[:450])
        return p.stdout if raw else json.loads(p.stdout)
    try:
        call("run",sys.executable,"-c","print('denied')",err="policy_denied")
        s.config("exec=true","workspace_write")
        args=["one argument","--flag=value","literal & ^","中文",'say "hello"']
        v=call("run","--input","payload",sys.executable,"-c","import sys,json,os;print(json.dumps([sys.argv[1:],os.getcwd(),sys.stdin.read(),os.getenv('CODEAGENT_TEST_PRIVATE')]));print('ERR_SENTINEL',file=sys.stderr)",*args)
        a,cwd,text,canary=json.loads(v["stdout"]["text"])
        assert v["status"]=="completed" and v["exit"]==0 and a==args and Path(cwd).samefile(project) and text=="payload" and canary is None,v
        assert v["stderr"]["text"].strip()=="ERR_SENTINEL"
        passed("explicit host opt-in, literal arguments, stdin, separated output, cwd, filtered environment")
        v=call("run",sys.executable,"-c","import os;os.write(1,b'X'*720000);os.write(2,b'Y'*800000);raise SystemExit(11)",ok=False)
        assert v["exit"]==11 and v["status"]=="failed"
        for key,content in [("stdout",b"X"*720000),("stderr",b"Y"*800000)]:
            d=v[key]
            assert d["truncated"] and d["bytes"]==len(content) and len(d["text"])<=8192
            assert call("artifact","get",d["artifact"],raw=True)==content
        passed("real failed exit and separate full artifacts beyond preview limits")
        def spawn(token, finish=False):
            child=f"from pathlib import Path;import time;Path('{token}.ready').touch();time.sleep(4);Path('{token}.orphan').touch()"
            parent=f"import sys,subprocess,time;subprocess.Popen([sys.executable,'-c',{child!r}])"
            if finish:
                return parent+f"\nfrom pathlib import Path\nwhile not Path('{token}.ready').exists(): time.sleep(0.02)"
            return parent+";time.sleep(40)"
        # Normal completion must also close descendants holding both pipes.
        # No stale PID is signalled after the group leader has been reaped.
        v=call("run","--timeout-secs","8",sys.executable,"-c",spawn("finish",finish=True))
        assert v["status"]=="completed" and v["exit"]==0 and (project/"finish.ready").exists(),v
        proc=call("run","--background",sys.executable,"-c",spawn("stop"))
        jid=proc["id"]
        try:
            assert proc["status"]=="running",proc
            for _ in range(100):
                if (project/"stop.ready").exists():break
                time.sleep(.05)
            assert (project/"stop.ready").exists()
            assert call("process","wait",jid,"--timeout-secs","0")["status"]=="running"
            assert any(r["id"]==jid for r in call("process","list"))
        finally:call("process","cancel",jid)
        assert call("process","wait",jid,"--timeout-secs","12")["status"]=="cancelled"
        call("process","cancel",jid,err="already finished")
        v=call("run","--timeout-secs","2",sys.executable,"-c",spawn("timeout"),ok=False)
        assert v["status"]=="timeout" and (project/"timeout.ready").exists(),v
        time.sleep(3)
        assert not any(project.glob("*.orphan"))
        passed("detached supervisor, wait/cancel from fresh commands, descendant cleanup on normal exit, timeout and cancellation")
        record=next(s.home.rglob("executions/"+jid+".json"))
        old=json.loads(record.read_bytes())
        base.write(record,dict(old,status="running"))
        assert call("process","status",jid)["status"]=="unknown"
        call("process","cancel",jid,err="unknown_process")
        base.write(record,old)
        passed("stale supervisor lease gives unknown and never signals a recycled PID")
        registry={"bad":{"command":sys.executable,"args":["-c","import sys;print('assertion failed',file=sys.stderr);raise SystemExit(3)"]},
                  "clean":{"command":sys.executable,"args":["-c","print('ok')"]},
                  "flaky":{"command":sys.executable,"args":["-c","from pathlib import Path;p=Path('first_attempt');repeat=p.exists();p.touch();raise SystemExit(0 if repeat else 1)"]}}
        base.write(s.home/"integrations.json",registry)
        base.write(s.home/"checks.json",{"tests":{"kind":"test","integration":"bad"},"compile":{"kind":"build","integration":"clean"},"style":{"kind":"lint","integration":"flaky","repeatable":True}})
        assert {c["kind"] for c in call("verify","--list")}=={"test","build","lint"}
        v=call("verify","tests","compile","style","--retries","1",ok=False)
        assert v["failed"]==1 and v["passed"]==2 and v["skipped"]==0 and [len(c["attempts"]) for c in v["checks"]]==[1,1,2],v
        assert call("verify","--last")==v
        fast=call("verify","--fail-fast","tests","compile",ok=False)
        assert fast["failed"]==1 and fast["skipped"]==1 and not fast["checks"][1]["attempts"]
        passed("trusted test/build/lint registry, explicit repeatable retry, actual exit, continued and skipped outcomes")
        cmd={"program":sys.executable,"args":["-c","print('RUN_PROGRAM_RESULT')"]}
        out,requests=s.invoke("exec","Run one check","--max-tool-calls","1","--format","json",steps=[("run_program",cmd),"checked"])
        assert json.loads(out)["tool_calls"]==1 and "RUN_PROGRAM_RESULT" in base.protocol.text_output(next(item["output"] for item in requests[-1]["input"] if item.get("type")=="function_call_output"))
        names=base.protocol.tool_names(requests[0]["tools"])
        assert "run_program" in names and "exec_command" not in names
        s.config("exec=true","workspace_write",strict=True)
        out,requests=s.invoke("exec","Ask before running","--format","json",steps=[("run_program",cmd)],expect=3)
        assert json.loads(out)["status"]=="approval_required"
        passed("metered program tool with actual execution and strict headless refusal")
    finally:
        s.server.shutdown()
        s.server.server_close()


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    args=parser.parse_args()
    drive(args.binary.resolve(),args.evidence.resolve())
