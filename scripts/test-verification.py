"""Exercise verification as a required completion condition, via the public CLI."""
import sys,json,hashlib,importlib.util,argparse
from pathlib import Path
spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,evidence,"")
    p=s.workspace/"calc.py"
    results=[]
    def passed(case):
        results.append(case)
        base.write(evidence/"verification.json",{"tests":results,"binary":hashlib.sha256(binary.read_bytes()).hexdigest(),"real_model_calls":0})
        print("PASS",case,flush=True)
    read=("read_file",{"path":"calc.py"})
    def change(content):return ("edit_file",{"operation":"replace","path":"calc.py","text":content})
    def execute(steps,*args,exit=0):
        raw,req=s.invoke("exec","Set marker_alpha to 42 in calc.py, preserving everything else.","--format","ndjson","--require-change","calc.py",*args,steps=steps,expect=exit)
        events=[json.loads(x) for x in raw.splitlines() if x]
        assert events[-1]["kind"]=="run.completed"
        assert len([e for e in events if e["kind"]=="run.completed"])==1
        return events[-1]["data"],events,req
    try:
        s.config("patch=true","workspace_write")
        r,_,_=execute(["I applied the fix"],exit=1)
        assert r["error"]["code"]=="verification_failed" and r["verification"]["missing"]==["calc.py"]
        r,events,_=execute([read,change("marker_alpha = 41"),"ok"],exit=1)
        assert r["verification"]["status"]=="missing_changes" and any(e["kind"]=="tool.completed" and e["data"].get("line_endings_only") for e in events)
        r,events,req=execute([read,change("marker_alpha = 41"),"ok"],exit=1)
        assert "edit_unchanged" in str(req[-1]) and r["error"]["code"]=="verification_failed"
        passed("no edit, identical bytes and newline-only changes cannot satisfy a required file")
        goal=["--repair-attempts","1","--max-tool-calls","6"]
        r,events,req=execute(["done",read,change("marker_alpha = 42\n"),"Fixed"],*goal)
        assert r["status"]=="completed" and r["verification"]["attempt"]==2 and p.read_text().strip()=="marker_alpha = 42"
        assert len({e["turn_id"] for e in events if e.get("turn_id")})==2
        assert "missing_changes" in str(req[1]) and len([e for e in events if e["kind"]=="verification.result"])==2
        assert "exec_command" not in base.protocol.tool_names(req[0]["tools"])
        assert 'remaining_tool_calls' in str(req[1]) and events[-1]["data"]["verification"]["remaining_tool_calls"]==4
        passed("bounded continuation starts only on the intended idle thread and retains original budgets")
        r,events,_=execute(["done","still done"],*goal,exit=1)
        assert r["verification"]["attempt"]==2 and not r["verification"]["continuing"] and r["error"]["code"]=="verification_failed"
        raw,req=s.invoke("exec","edit","--format","json","--require-change","calc.py","--repair-attempts","1",expect=1)
        assert not req and "budget" in raw
        passed("retry cap, no implicit retry and mandatory tool budget")
        r,events,req=execute([read,change("marker_alpha = 42\n"),read,change("marker_alpha = 42\n"),"I am blocked"],exit=1)
        assert r["tool_calls"]==4 and r["status"]=="failed"
        assert any(e["data"].get("unchanged_attempts")==2 for e in events) and "Stop repeating this call" in str(req[-1])
        assert p.read_bytes()==b"marker_alpha = 42\n"
        passed("repeated exact no-ops yield actionable feedback without silently adding calls or edits")
        p.write_bytes(b"marker_alpha = 41\n")
        s.config("exec=true\npatch=true","workspace_write")
        # Fixed, trusted verifier reads bytes only. No workspace program is run.
        program="from pathlib import Path; import sys; print('START_366'); print('x'*12300); print('RETRY_412'); print('password=CONFIDENTIAL_412',file=sys.stderr); print('y'*12300+'FINAL_366',file=sys.stderr); sys.exit(int(Path('calc.py').read_text().strip()!='marker_alpha = 42'))"
        base.write(s.home/"integrations.json",{"unit":{"command":sys.executable,"args":["-I","-c",program]}})
        base.write(s.home/"checks.json",{"unit":{"integration":"unit","kind":"test","repeatable":True},"once":{"integration":"unit","kind":"other"}})
        only=["--only-tool","read_file,edit_file,verify","--require-check","unit"]
        r,events,req=execute([read,change("marker_alpha = 4\n"),"done",read,change("marker_alpha = 42\n"),"corrected"],*only,*goal)
        assert "RETRY_412" in str(req[3]) and r["tool_calls"]==6 and r["verification"]["status"]=="passed"
        v=[e["data"] for e in events if e["kind"]=="verification.result"]
        assert [d["checks"][0]["exit"] for d in v]==[1,0] and v[0]["checks"][0]["stdout"]
        assert "run_program" not in str(base.protocol.tool_names(req[0]["tools"]))
        assert all(token in str(req[3]) for token in ["START_366","RETRY_412","FINAL_366","[redacted]"])
        assert "CONFIDENTIAL_412" not in str(req) and "CONFIDENTIAL_412" not in str(events)
        passed("both long output channels keep actionable tails and redact credential labels before truncation")
        passed("actual failing command, evidence provided to the model, second edit and real passing check")
        r,events,req=execute([read,change("marker_alpha = 39\n"),"done"],*only,"--max-tool-calls","2",exit=4)
        assert r["error"]["code"]=="tool_budget_exceeded" and not any(e["data"].get("tool")=="verify" for e in events)
        raw,req=s.invoke("exec","edit","--format","json","--require-check","once",*goal,expect=1)
        assert not req and "repeatable" in raw
        passed("insufficient tool budget stops before checks and nonrepeatable commands reject automatic continuation")
        base.write(s.home/"integrations.json",{"unit":{"command":sys.executable,"args":["-I","-c","import time; time.sleep(5)"]}})
        base.write(s.home/"checks.json",{"unit":{"integration":"unit","kind":"test","timeout_secs":1,"repeatable":True}})
        r,events,req=execute([read,change("marker_alpha = 43\n"),"done"],*only,*goal,exit=1)
        assert r["error"]["code"]=="verification_failed" and not r["verification"]["continuing"]
        assert r["verification"]["checks"][0]["execution_status"]=="timeout" and len(req)==3
        passed("an uncertain timed-out check cannot trigger an automatic repair")
        s.config("exec=true\npatch=true","workspace_write",strict=True)
        raw,req=s.invoke("exec","check","--format","json","--require-check","unit",steps=["ready"],expect=3)
        assert json.loads(raw)["status"]=="approval_required"
        passed("strict headless checks require approval before launching any program")

        def create(name):
            return {"operation":"create","path":name,"text":"blocked\n"}
        restricted=["--only-edit","calc.py","--only-edit","report notes.txt"]
        # A rejected batch must not even present an approval. Reading a file does not grant permission.
        (s.workspace/"context.py").write_bytes(b"value = 9\n")
        forbidden=[
            ("edit_file",create("scope-leak")),
            ("edit_file",{"path":"context.py","operation":"delete","expected_sha256":"last_read"}),
            ("edit_file",{"path":"calc.py","operation":"rename","destination":"stolen.py","expected_sha256":"last_read"}),
            ("edit_files",{"edits":[create("report notes.txt"),create("extra")]})]
        raw,requests=s.invoke("exec","test bounds","--format","ndjson",*restricted,
            steps=[read,("read_file",{"path":"context.py"}),*forbidden,"limit respected"])
        events=[json.loads(line) for line in raw.splitlines()]
        started=next(e["data"] for e in events if e["kind"]=="thread.started")
        assert started["only_edit"]==["calc.py","report notes.txt"]
        names=set(base.protocol.tool_names(requests[0]["tools"]))
        assert {"read_file","edit_file","edit_files"}<=names
        assert names<={"list_dir","read_file","search_files","edit_file","edit_files","read_skill","read_skill_resource","recall_memory","update_plan"},names
        assert [e["data"]["code"] for e in events if e["kind"]=="tool.rejected"]==["edit_scope_denied"]*4
        assert all("edit_scope_denied" in str(r["input"]) for r in requests[-4:])
        assert events[-1]["data"]["tool_calls"]==6
        assert (s.workspace/"context.py").read_bytes()==b"value = 9\n" and p.read_bytes()==b"marker_alpha = 43\n"
        assert not any((s.workspace/f).exists() for f in ["report notes.txt","scope-leak","stolen.py","extra"])
        passed("read outside exact model edit scope, reject single, delete, rename destination and entire batch before approvals")
        for args in [["--only-edit","../no"],["--only-edit","./calc.py"],["--only-edit","one//two"],restricted+["--only-edit","calc.py"],
                     ["--require-change","calc.py","--only-edit","other.txt"],["--only-edit","calc.py","--no-tools"]]:
            raw,requests=s.invoke("exec","no contact","--format","json",*args,expect=1)
            assert not requests and any(word in raw for word in ("scope","denied")),(args,raw)
        passed("empty editor tools, contradictory goals, duplicate and noncanonical paths rejected before first request")
        s.config("exec=true\npatch=true","workspace_write")
        base.write(s.home/"integrations.json",{"unit":{"command":sys.executable,"args":["-I","-c",program]}})
        base.write(s.home/"checks.json",{"unit":{"integration":"unit","kind":"test","repeatable":True}})
        r,events,requests=execute([read,change("marker_alpha = 42\n"),"ok"],*restricted,*only,*goal)
        assert r["status"]=="completed" and r["verification"]["status"]=="passed"
        assert p.read_text()=="marker_alpha = 42\n"
        assert "run_program" not in base.protocol.tool_names(requests[0]["tools"])
        passed("user-selected command can verify a restricted change without exposing process or delegation tools")
        raw,requests=s.invoke("exec","both sides","--format","json",*restricted,
            steps=[read,("edit_file",{"path":"calc.py","operation":"rename","destination":"report notes.txt",
                                    "expected_sha256":"last_read"}),"ok"])
        assert json.loads(raw)["status"]=="completed" and not p.exists()
        assert (s.workspace/"report notes.txt").read_bytes()==b"marker_alpha = 42\n"
        passed("move between two explicitly listed paths succeeds with expected file contents")
        s.config("read=false","disabled")
        for hidden_target in ("report notes.txt","missing-parent/missing.txt","../unexpected"):
            raw,requests=s.invoke("exec","no read permission","--format","json","--only-edit",hidden_target,expect=1)
            assert "policy_denied" in raw and "workspace file edits require" in raw and not requests,raw
        passed("reject inaccessible edit scope before checking any parent or file metadata")
    finally:
        s.server.shutdown();s.server.server_close()
if __name__=="__main__":
    ap=argparse.ArgumentParser()
    ap.add_argument("--binary",type=Path,required=True)
    ap.add_argument("--evidence",type=Path,required=True)
    a=ap.parse_args()
    drive(a.binary.resolve(),a.evidence.resolve())
