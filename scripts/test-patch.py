"""Freeform edit contract over the actual CLI, Codex thread and checkpoint store."""
import argparse
import hashlib
import importlib.util
import json
import os
import subprocess
from pathlib import Path
import sys

HERE=Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location("base",HERE/"test-mainstream.py")
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

def patch(source):
    return "*** Begin Patch\n"+source+"\n*** End Patch\n"

def apply(source,before=None):
    def reply(req,rid):
        if before:before()
        assert base.protocol.tool_names(req["tools"]).count("apply_patch")==1
        p=base.protocol
        return p.sse([p.event("response.created",response={"id":rid}),
            p.event("response.output_item.done",item={"type":"custom_tool_call","name":"apply_patch","call_id":rid,"input":patch(source)}),
            p.completed(rid)])
    return reply

def main(a):
    binary=a.binary.resolve()
    f=a.evidence.resolve()
    f.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,f,"")
    w=s.workspace
    reports=[]
    def passed(name):
        with binary.open("rb") as exe:sha=hashlib.file_digest(exe,"sha256").hexdigest()
        reports.append(name)
        print("PASS",name,flush=True)
        base.write(f/"events.json",{"sha256":sha,"platform":sys.platform,"tests":reports})
    def run(*cmd,**kw):return json.loads(s.invoke(*cmd,**kw)[0])
    def ask(*steps,expect=0,extra=()):
        return s.invoke("exec","Handle my patch",*extra,"--format","ndjson",steps=steps,expect=expect)
    def read(path):return ("read_file",{"path":path})
    def outputs(reqs):
        return [item["output"] for item in reqs[-1]["input"] if item.get("type")=="custom_tool_call_output"]
    try:
        s.config("patch=true","workspace_write")
        original=b"\xff\xfe"+"一\r\n二\r\n三".encode("utf-16-le")
        source=w/"测试.txt"
        source.write_bytes(original)
        untouched=w/"busy.txt"
        untouched.write_bytes(b"partial user change")
        (w/"a.txt").write_bytes(b"old\n")
        (w/"remove.txt").write_bytes(b"remove\n")
        multi="*** Update File: 测试.txt\n@@\n 一\n-二\n+另\n 三\n*** Add File: 新.txt\n+created\n*** Update File: a.txt\n*** Move to: moved.txt\n@@\n-old\n+rebased\n*** Delete File: remove.txt"
        log,reqs=ask(read("测试.txt"),read("a.txt"),read("remove.txt"),apply(multi),"Done")
        events=[json.loads(line) for line in log.splitlines()]
        assert events[-1]["data"]["tool_calls"]==4 and events[-1]["data"]["status"]=="completed",events[-1]
        result=next(e["data"] for e in events if e["kind"]=="tool.completed" and e["data"]["tool"]=="apply_patch")
        assert result["success"],result
        stored=json.loads(result["output"])
        assert stored["status"]=="applied" and stored["thread_id"]==events[-1]["data"]["thread_id"]
        assert stored["id"] in str(outputs(reqs))
        assert source.read_bytes()==b"\xff\xfe"+"一\r\n另\r\n三".encode("utf-16-le")
        assert not (w/"remove.txt").exists() and not (w/"a.txt").exists()
        assert (w/"新.txt").read_bytes()==b"created\n" and (w/"moved.txt").read_bytes()==b"rebased\n"
        assert run("checkpoint",stored["id"])["current"]==["after"]*5
        passed("model freeform turn, UTF16LE CRLF and missing newline, create, move with edits, delete, one checkpoint")
        (w/"新.txt").write_bytes(b"user progress")
        s.invoke("rewind",stored["id"],expect=1)
        assert not (w/"remove.txt").exists() and source.read_bytes()!=original and (w/"新.txt").read_bytes()==b"user progress"
        (w/"新.txt").write_bytes(b"created\n")
        run("rewind",stored["id"])
        assert source.read_bytes()==original and untouched.read_bytes()==b"partial user change"
        assert (w/"a.txt").read_bytes()==b"old\n" and (w/"remove.txt").read_bytes()==b"remove\n" and not (w/"moved.txt").exists()
        assert not (w/"新.txt").exists()
        passed("rewind conflicts before any write, exact restoration and unrelated dirty file preserved")
        changed="*** Update File: a.txt\n@@\n-old\n+patched"
        _,reqs=ask(read("a.txt"),apply(changed,lambda:(w/"a.txt").write_bytes(b"old\nuser\n")),"stop")
        assert "changed after read_file" in str(outputs(reqs)) and (w/"a.txt").read_bytes()==b"old\nuser\n",str(outputs(reqs))[:290]
        (w/"a.txt").write_bytes(b"old\nold\n")
        _,reqs=ask(apply("*** Add File: accidental.txt\n+pending\n"+changed),
            apply("*** Delete File: a.txt"),apply("*** Add File: ../outside\n+no"),"stopped")
        errors=str(outputs(reqs))
        assert "ambiguous" in errors and "complete read_file" in errors and "path_denied" in errors,errors
        assert (w/"a.txt").read_bytes()==b"old\nold\n" and not (w/"accidental.txt").exists() and not (f/"outside").exists()
        assert len(run("checkpoint"))==1
        passed("stale, ambiguous, traversal, unobserved deletion and invalid later hunk make no changes")
        (w/"a.txt").write_bytes(b"old\n")
        s.config("patch=true","workspace_write",strict=True)
        out,_=ask(apply(changed),expect=3)
        assert json.loads(out.splitlines()[-1])["data"]["status"]=="approval_required" and (w/"a.txt").read_bytes()==b"old\n"
        for mode in ["plan","review"]:
            _,reqs=s.invoke(mode,"do not write","--format","json",steps=["OK"])
            assert "apply_patch" not in base.protocol.tool_names(reqs[0]["tools"])
        passed("headless approval stops without writing, plan and review omit patch")
        def preview():return run("apply-patch",stdin=patch(changed))
        before=preview()
        assert before["status"]=="approval_required" and "+patched" in before["proposed"][0]["unified"]
        key=before["scope_sha256"]
        (w/"a.txt").write_bytes(b"old\nfriend\n")
        s.invoke("apply-patch","--approve",key,stdin=patch(changed),expect=1)
        assert (w/"a.txt").read_bytes()==b"old\nfriend\n"
        (w/"a.txt").write_bytes(b"old\n")
        key=preview()["scope_sha256"]
        (w/"AGENTS.md").write_text("Rule revision\n")
        s.invoke("apply-patch","--approve",key,stdin=patch(changed),expect=1)
        key=preview()["scope_sha256"]
        result=run("apply-patch","--approve",key,stdin=patch(changed))
        assert (w/"a.txt").read_bytes()==b"patched\n" and result["status"]=="applied"
        run("rewind",result["id"])
        s.invoke("apply-patch","--approve",key,stdin=patch(changed),expect=1)
        assert (w/"a.txt").read_bytes()==b"old\n"
        passed("manual patch diff bound to contents, rules and single-use approval even after rewind")
        s.config("patch=true","workspace_write")
        d=w/"zone"
        d.mkdir()
        (d/"AGENTS.md").write_text("NEED_CHILD_PATTERN\n")
        plan="*** Add File: zone/test.txt\n+hello"
        def intermediate():assert_no_file(d/"test.txt")
        _,reqs=ask(apply(plan),apply(plan,intermediate),"ok")
        assert "NEED_CHILD_PATTERN" in str(outputs(reqs)) and "rules_required" in str(outputs(reqs)),outputs(reqs)
        assert (d/"test.txt").read_bytes()==b"hello\n"
        (s.home/"policy.toml").write_text('version=1\ndeny_tools=["edit_files"]\n')
        s.invoke("apply-patch",stdin=patch(changed),expect=1)
        _,reqs=ask("ok")
        assert "apply_patch" not in base.protocol.tool_names(reqs[0]["tools"])
        passed("directory rule receipt before retry and batch deny policy")
        if not a.no_browser:
            (s.home/"policy.toml").write_text("version=1\nrequire_approval=true\n")
            s.config('patch=true','workspace_write',strict=True)
            evidence,browser=f,a.browser
            env={k:v for k,v in os.environ.items() if k not in ("OPENAI_API_KEY","ANTHROPIC_API_KEY","CODEAGENT_API_KEY")}
            env["NO_PROXY"]="localhost,127.0.0.1"

            p=subprocess.Popen([binary,"--home",s.home,"-C",s.workspace,"ui","--no-open"],stdout=subprocess.PIPE,env=env)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(Path(__file__).with_name("patch.cjs")),evidence,browser],input=url,capture_output=True,text=True,
                 encoding="utf8",errors="replace",timeout=130,env=env)
                if q.returncode:
                    import re
                    raise RuntimeError(re.sub(r"[a-f0-9]{64}","[private]",q.stderr[-1400:]))
                p.wait(30)
                assert (w/"a.txt").read_bytes()==b"old\n" and not (w/"draft.md").exists()
                passed("Chromium desktop and mobile patch preview invalidation, confirmation, diff and rewind")
            finally:
                if p.poll() is None:p.terminate();p.wait()
    finally:
        s.server.shutdown()
        s.server.server_close()

def assert_no_file(f):assert not f.exists(),f

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    p.add_argument("--no-browser",action="store_true")
    main(p.parse_args())
