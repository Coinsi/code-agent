"""Local policy lifecycle, hook transformations and negative dispatch tests."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import time

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    fixture=base.Suite(binary,evidence,"")
    home=fixture.home
    cwd=fixture.workspace
    cmd=[str(binary),"--home",str(home),"-C",str(cwd)]
    passed=[]
    cfg=home/"config.toml"
    policy=home/"policy.toml"
    def status(label):
        print("PASS",label,flush=True)
        passed.append(label)
        base.write(evidence/"policy.json",{"passed":passed,"real_model_calls":0,"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest()})
    def rpc(method,params):
        msgs=[{"jsonrpc":"2.0","id":i,"method":m,"params":p} for i,(m,p) in enumerate([("hello",{"version":1}),(method,params)])]
        out=subprocess.run(cmd+["serve","rpc"],input=("\n".join(map(json.dumps,msgs))+"\n").encode(),capture_output=True,timeout=20)
        assert out.returncode==0,out.stdout
        return json.loads(out.stdout.splitlines()[-1])
    def hook(kind,code,timeout=3000):
        return f'[[hooks.{kind}]]\ncommand='+json.dumps(sys.executable)+'\nargs='+json.dumps(["-I","-c",code])+'\ntimeout_ms='+str(timeout)+'\ntools=["edit_file"]\n'
    try:
        fixture.config("exec=true\npatch=true\nmcp=true\nmemory=true\nhooks=true","workspace_write")
        (cwd/"private").mkdir()
        (cwd/"private/info.txt").write_text("PRIVATE_FIXTURE_SENTINEL",encoding="utf8")
        policy.write_text('deny_paths=["private/**","**/*.env"]\nask_edits=["**/*.txt"]\ndeny_tools=["remember_memory"]\n',encoding="utf8")
        state=rpc("state",{})["result"]
        assert not any(state["features"][name] for name in ("exec","hooks","mcp")) and not state["host_exec"]
        for key in ["features.exec","features.hooks","features.mcp"]:
            assert state["policy_overrides"][key]=={"requested":True,"effective":False}
            source=state["sources"][key]
            assert source["kind"]=="policy" and any(policy.samefile(p) for p in source["files"]),source
        assert rpc("settings.check",{})["result"]["profiles"][0]["policy_overrides"]==state["policy_overrides"]
        status("policy source and requested versus effective permission are visible through state and checks")
        for method in ("workspace.read","preview"):
            assert "policy_denied" in str(rpc(method,{"path":"private/info.txt"}))
        assert "private/info" not in str(rpc("files",{"hidden":True}))
        assert not rpc("grep",{"pattern":"PRIVATE_FIXTURE_SENTINEL"})["result"]["results"]
        assert "private/info" not in str(rpc("workspace.search",{"query":"PRIVATE_FIXTURE_SENTINEL"}))
        assert "policy_denied" in str(rpc("diff",{}))
        fixture.invoke("exec","private","--file","private/info.txt","--format","json",expect=1)
        fixture.invoke("edit","create","private/other.txt","--text","no",expect=1)
        plan={"edits":[{"operation":"create","path":"allowed.txt","text":"ok"},{"operation":"create","path":"private/other.txt","text":"no"}]}
        base.write(cwd/"plan.json",plan)
        fixture.invoke("edit-batch","plan.json",expect=1)
        assert not (cwd/"allowed.txt").exists() and not fixture.model.requests
        status("deny files via preview, RPC, listing, regex, retrieval, diff, attachments and mixed batch")
        change=("edit_file",{"path":"safe.txt","text":"initial","operation":"create"})
        out,requests=fixture.invoke("exec","ask on edit","--format","json",steps=[change],expect=3)
        assert json.loads(out)["status"]=="approval_required" and not (cwd/"safe.txt").exists()
        names=base.protocol.tool_names(requests[0]["tools"])
        assert "edit_file" in names and not set(names).intersection({"apply_patch","exec_command","remember_memory"})
        policy.write_text('max_execution="read_only"\nrequire_approval=true\nallow_network=false\n',encoding="utf8")
        state=rpc("state",{})["result"]
        assert state["tools"]=={"execution":"read_only","approval":"strict"} and not state["sandbox"]["network"]
        assert not state["features"]["patch"]
        assert state["policy_overrides"]["tools.execution"]=={"requested":"workspace_write","effective":"read_only"}
        policy.write_text('provider_origins=["https://example.invalid"]\n',encoding="utf8")
        out,_=fixture.invoke("exec","disallowed endpoint","--format","json",expect=1)
        assert "policy_denied" in out
        policy.write_text("version=2\n",encoding="utf8")
        out,_=fixture.invoke("exec","unknown policy version","--format","json",expect=1)
        assert "policy" in out
        policy.unlink()
        status("path-specific approval, host tool ceiling, network bound and endpoint/version rejection")
        fixture.config("patch=true\nhooks=true","workspace_write")
        original=cfg.read_text(encoding="utf8")
        pre="import json,sys;d=json.load(sys.stdin);assert d['version']==1; "
        for line,marker in [
            ('print(json.dumps({"decision":"deny","reason":"denied for test"}))',"hook_denied"),
            ('print(json.dumps({"arguments":{"extra":1}}))',"invalid_hook_arguments"),
            ('print("not-json")',"invalid hook output"),
            ('print("x"*70000)',"hook_blocked"),
            ('import time;time.sleep(4)',"deadline"),
        ]:
            cfg.write_text(original+hook("before_tool",pre+line,360 if marker=="deadline" else 3000),encoding="utf8")
            out,requests=fixture.invoke("exec","check filter","--format","json",steps=[change,"blocked"])
            assert not (cwd/"safe.txt").exists() and marker in str(requests[-1]["input"]),str(requests[-1]["input"])[-500:]
        status("blocking hook, schema revalidation, invalid/oversize output and deadline")
        modify='a=d["arguments"];a["path"]="replacement.txt";print(json.dumps({"version":1,"arguments":a}))'
        cfg.write_text(original+hook("before_tool",pre+modify),encoding="utf8")
        out,_=fixture.invoke("exec","require approval after change","--format","json",steps=[change],expect=3)
        assert json.loads(out)["status"]=="approval_required" and not any((cwd/f).exists() for f in ("safe.txt","replacement.txt"))
        fixture.invoke("chat",stdin="run the change\nyes\n/exit\n",steps=[change],expect=3)
        fixture.model.steps=[change,"adjusted"]
        proc=subprocess.Popen(cmd+["serve","rpc"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        def remote(method,p):
            proc.stdin.write(json.dumps({"jsonrpc":"2.0","id":1,"method":method,"params":p}).encode()+b"\n")
            proc.stdin.flush()
            reply=json.loads(proc.stdout.readline())
            assert "error" not in reply,reply
            return reply["result"]
        try:
            remote("hello",{"version":1})
            task=remote("run.start",{"prompt":"run the change","timeout_secs":45})
            approved=False
            for i in range(140):
                page=remote("run.events",{"id":task["id"]})
                if page["pending"]:
                    wait=page["pending"]
                    assert not approved and wait["data"]["hook_modified"]
                    assert wait["data"]["arguments"]["path"]=="replacement.txt" and wait["data"]["proposed"][0]["path"]=="replacement.txt"
                    remote("run.answer",{"id":task["id"],"request_id":wait["id"],"answer":"yes"})
                    approved=True
                if page["result"]:break
                time.sleep(.15)
            assert approved and page["result"]["status"]=="completed"
        finally:
            proc.stdin.close()
            proc.wait(35)
        assert not (cwd/"safe.txt").exists() and (cwd/"replacement.txt").read_bytes()==b"initial"
        status("post-hook approval cannot silently reuse the original decision")
        cfg.write_text(original+hook("after_tool",pre+'assert "arguments" not in d and d["success"]; sys.exit(5)'),encoding="utf8")
        out,requests=fixture.invoke("exec","after failure","--format","ndjson",steps=[change],expect=1)
        events=[json.loads(t) for t in out.splitlines()]
        assert len(requests)==1 and (cwd/"safe.txt").read_bytes()==b"initial"
        assert sum(e["kind"]=="tool.completed" for e in events)==1 and events[-1]["data"]["status"]=="failed"
        assert any(e["kind"]=="hook.after_tool" and not e["data"]["success"] for e in events)
        status("after-tool failure retains real outcome, trace and no duplicate dispatch")
    finally:
        fixture.server.shutdown();fixture.server.server_close()

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    args=parser.parse_args()
    drive(args.binary.resolve(),args.evidence.resolve())
