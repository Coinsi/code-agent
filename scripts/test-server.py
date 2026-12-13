"""Drive MCP stdio, including unanswered reads, server-side requests, concurrent ids and client EOF."""
import argparse,hashlib,importlib.util,json,subprocess,threading,queue,time,contextlib
from pathlib import Path
spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

def check(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,evidence,"")
    s.config("patch=true\nexec=true\nsubagents=true","workspace_write")
    report={"tests":[],"messages":[],"model_calls":"scripted loopback only","sha256":hashlib.sha256(binary.read_bytes()).hexdigest()}
    def passed(title):
        report["tests"].append(title)
        base.write(evidence/"server.json",report)
        print("PASS",title,flush=True)
    @contextlib.contextmanager
    def serve(edit=False,form=False):
        p=subprocess.Popen([str(binary),"--home",str(s.home),"-C",str(s.workspace),"serve","mcp",*(["--allow-edits"] if edit else [])],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        events=queue.Queue()
        def reader():
            for line in p.stdout:events.put(json.loads(line))
            events.put(None)
        def emit(v):
            p.stdin.write((json.dumps({"jsonrpc":"2.0",**v})+"\n").encode());p.stdin.flush()
        def send(id,method,**params):
            emit({"method":method,"params":params,**({"id":id} if id is not None else {})})
        def get(id):
            while True:
                data=events.get(timeout=36)
                assert data is not None,(p.poll(),p.stderr.read()[:500])
                report["messages"].append(data)
                if data.get("method")=="notifications/progress":
                    if id=="progress":return data["params"]
                    continue
                if id=="form":
                    assert data.get("method")=="elicitation/create",data
                    return data
                assert data.get("id")==id,(id,data)
                return data
        try:
            threading.Thread(target=reader,daemon=True).start()
            send(0,"initialize",protocolVersion="2025-11-25",capabilities={"elicitation":{"form":{}}} if form else {})
            assert get(0)["result"]["protocolVersion"]=="2025-11-25"
            send(None,"notifications/initialized")
            send(1,"tools/list")
            rows=get(1)["result"]["tools"]
            assert ("code_edit" in [t["name"] for t in rows])==(edit and form)
            yield send,get,emit
            p.stdin.close()
            assert p.wait(timeout=32)==0,p.stderr.read()[:300]
        finally:
            if p.poll() is None:p.kill();p.wait()
            for stream in (p.stdin,p.stdout,p.stderr):stream.close()
    def start(send,id,edit=False):
        send(id,"tools/call",name="code_edit" if edit else "code_plan",arguments={"prompt":"create a new document" if edit else "Which file?"},_meta={"progressToken":"job-"+str(id)})
    def result(get,id):
        msg=get(id)["result"]
        assert not msg["isError"],msg
        return json.loads(msg["content"][0]["text"])
    blocked=s.workspace/"blocked.md"
    def create(name):
        return ("edit_file",{"operation":"create","path":name,"text":"new content"})
    try:
        for edit,form in [(False,True),(True,False)]:
            with serve(edit,form) as (send,get,emit):
                start(send,2,True)
                assert "policy_denied" in get(2)["error"]["message"] and not s.model.requests
        passed("no edit tool without explicit opt-in and negotiated form support")
        with serve() as (send,get,emit):
            gate=threading.Event()
            def delayed(req,rid):
                gate.wait(timeout=10)
                return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),base.protocol.completed(rid)])
            s.model.steps=[delayed]
            start(send,3)
            assert get("progress")["progressToken"]=="job-3"
            end=time.monotonic()+15
            while s.model.steps and time.monotonic()<end:time.sleep(.02)
            assert not s.model.steps
            send(4,"ping")
            assert get(4)["result"]=={}
            send(None,"notifications/cancelled",requestId=3,reason="test")
            send(5,"ping")
            assert get(5)["result"]=={}
            gate.set()
            time.sleep(.5)
            s.model.steps=["PLAN_OK"]
            start(send,"next")
            assert result(get,"next")["message"]=="PLAN_OK"
            values=[r["params"]["progress"] for r in report["messages"] if r.get("method")=="notifications/progress" and r["params"]["progressToken"]=="job-next"]
            assert values and sorted(set(values))==values
        passed("ping during active plan, isolated cancellation, no late result, monotone progress, new run")
        with serve(True,True) as (send,get,emit):
            s.model.steps=[create("blocked.md"),"DECLINED",create("new.md"),"APPLIED"]
            start(send,6,True)
            prompt=get("form")
            names=base.protocol.tool_names(s.model.requests[-1]["tools"])
            assert "edit_file" in names and not set(names).intersection({"apply_patch","run_program","run_command","exec_command","delegate_tasks","web_fetch","remember_memory"}),names
            assert "blocked.md" in prompt["params"]["message"] and "new content" in prompt["params"]["message"] and not blocked.exists()
            def accept(key):
                emit({"id":key,"result":{"action":"accept","content":{"approve":True}}})
            emit({"id":prompt["id"],"result":{"action":"decline"}})
            assert result(get,6)["message"]=="DECLINED" and not blocked.exists()
            start(send,7,True)
            second=get("form")
            assert second["id"]!=prompt["id"]
            accept(prompt["id"])
            send(8,"ping")
            assert get(8)["result"]=={} and not (s.workspace/"new.md").exists()
            accept(second["id"])
            assert result(get,7)["message"]=="APPLIED" and (s.workspace/"new.md").read_text()=="new content"
            assert not blocked.exists()
        passed("per-action versioned diff, declined edit, stale response ignored, approved exact file content")
        with serve(True,True) as (send,get,emit):
            s.model.steps=[create("blocked.md")]
            start(send,9,True)
            assert "blocked.md" in get("form")["params"]["message"]
        assert not blocked.exists()
        passed("EOF cancels pending approval without side effects")
    finally:
        s.server.shutdown();s.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    a=p.parse_args()
    check(a.binary.resolve(),a.evidence.resolve())
