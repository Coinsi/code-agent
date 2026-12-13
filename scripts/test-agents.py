"""Exercise turn-owned workers against concurrent, scripted loopback responses."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import threading
import time

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
proto=base.protocol


def respond(rid, payload, tokens=30):
    if isinstance(payload,tuple):
        name,args=payload
        item={"type":"function_call","name":name,"call_id":rid,"arguments":json.dumps(args)}
    else:
        item={"type":"message","role":"assistant","id":rid+"-message","content":[{"type":"output_text","text":payload}]}
    end=proto.completed(rid)
    end["response"]["usage"].update(input_tokens=tokens-5,output_tokens=5,total_tokens=tokens)
    return proto.sse([proto.event("response.created",response={"id":rid}),proto.event("response.output_item.done",item=item),end])


def output(request):
    return proto.text_output([i["output"] for i in request["input"] if i["type"]=="function_call_output"][-1])


def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,evidence,"")
    s.config("subagents=true\npatch=true","workspace_write")
    cmd=[str(binary),"--home",str(s.home),"-C",str(s.workspace)]
    tests=[]
    def passed(title,**detail):
        tests.append({"case":title,**detail})
        base.write(evidence/"agents.json",{"tests":tests,"real_model_calls":0,"sha256":hashlib.sha256(binary.read_bytes()).hexdigest()})
        print("PASS",title,flush=True)
    def call(*args,expected=0):
        proc=subprocess.run(cmd+list(args),capture_output=True,timeout=80)
        value=json.loads(proc.stdout)
        if args[0]=="exec":base.write(evidence/f"reply-{len(tests)}.json",value)
        assert proc.returncode==expected,(args,proc.returncode,value,proc.stderr[:250])
        return value
    def run(scenario,*opts,expected=0):
        s.model.steps=[scenario]*15
        return call("exec","PARENT_PRIVATE_SENTINEL","--format","json",*opts,expected=expected)
    def is_parent(req):
        return "delegate_tasks" in proto.tool_names(req.get("tools",[]))
    def price(model):
        call("price",model,"--input","10","--cached","2","--output","20")
    release=threading.Event()
    try:
        price("gpt-5.1-codex")
        call("model","review","review-alias")
        price("review-alias")
        barrier=threading.Barrier(2,timeout=25)
        children=[]
        def joined(req,rid):
            if is_parent(req):
                assert "spawn_worker" in proto.tool_names(req["tools"])
                if any(i["type"]=="function_call_output" for i in req["input"]):
                    assert len(json.loads(output(req))["tasks"])==2
                    return respond(rid,"RESULT")
                return respond(rid,("delegate_tasks",{"tasks":["Review alpha","Review beta"]}))
            names=proto.tool_names(req.get("tools",[]))
            assert not {"spawn_worker","apply_patch","exec_command","remember_memory","edit_files","delegate_tasks"}.intersection(names)
            assert "PARENT_PRIVATE_SENTINEL" not in str(req)
            children.append(req)
            barrier.wait()
            return respond(rid,"CHILD")
        r=run(joined,"--max-tokens","230","--max-cost-usd","0.1","--max-tool-calls","4")
        assert len(children)==2 and r["team"]["tokens"]==120 and abs(r["team"]["cost"]-.0014)<1e-7,r
        assert r["team"]["tool_calls"]==1 and r["usage"]["total_token_usage"]["total_tokens"]==60
        stats=call("stats")
        assert stats["known_tokens"]==120 and abs(stats["cost"]-.0014)<1e-7,stats
        trace=call("trace",r["thread_id"])["events"]
        workers=[e["data"]["child_thread_id"] for e in trace if e["kind"]=="worker.finished"]
        assert len(set(workers))==2
        for tid in workers:
            data=call("trace",tid)["events"][0]["data"]
            assert data["role"]=="investigate" and data["parent_thread_id"]==r["thread_id"]
        passed("concurrent isolated investigations, links in both directions and no double billing",thread=r["thread_id"],workers=workers)

        barrier=threading.Barrier(2,timeout=25)
        r=run(joined,"--max-tokens","50",expected=4)
        assert r["status"]=="budget_exceeded" and r["error"]["code"]=="token_budget_exceeded" and r["team"]["child_tokens"]==60,r
        passed("child usage reaches the hard stop at the next usage report")
        tool_calls=[]
        def tools(req,rid):
            if not is_parent(req):
                tool_calls.append(1)
                if any(i["type"]=="function_call_output" for i in req["input"]):
                    return respond(rid,"read it")
                return respond(rid,("read_file",{"path":"calc.py"}))
            if any(i["type"]=="function_call_output" for i in req["input"]):
                return respond(rid,("read_file",{"path":"calc.py"}))
            return respond(rid,("delegate_tasks",{"tasks":["find A","find B"]}))
        r=run(tools,"--max-tool-calls","2",expected=4)
        assert r["team"]["tool_calls"]==2 and len(tool_calls)==3 and r["error"]["code"]=="tool_budget_exceeded",r
        passed("fair split for a single remaining tool and a hard parent stop")

        started=threading.Event()
        seen=[]
        worker={}
        def interactive(req,rid):
            if not is_parent(req):
                assert req["model"]=="review-alias" and "parent only" not in str(req)
                started.set()
                release.wait(40)
                return respond(rid,"I was cancelled")
            step=len(seen)
            seen.append(req)
            if step==0:
                return respond(rid,("spawn_worker",{"task":"check one module","role":"review"}))
            if step==1:
                worker.update(json.loads(output(req)))
                assert started.wait(20)
                return respond(rid,("list_workers",{}))
            if step==2:
                assert json.loads(output(req))["workers"][0]["id"]==worker["id"]
                return respond(rid,("send_worker",{"id":worker["id"],"prompt":"Focus on tests"}))
            if step==3:
                assert json.loads(output(req))["status"]=="queued",output(req)
                time.sleep(.55)
                return respond(rid,("wait_worker",{"id":worker["id"],"timeout_secs":1}))
            if step==4:
                assert json.loads(output(req))["status"]=="running"
                return respond(rid,("cancel_worker",{"id":worker["id"]}))
            if step==5:
                assert json.loads(output(req))["status"] in ("cancelled","stopping")
                return respond(rid,("wait_worker",{"id":worker["id"]}))
            if step==6:
                assert json.loads(output(req))["status"]=="cancelled"
                return respond(rid,("cancel_worker",{"id":"not-my-worker"}))
            assert "run_not_found" in output(req)
            return respond(rid,"parent only")
        try:r=run(interactive)
        finally:release.set()
        assert r["message"]=="parent only" and len(seen)==8,r
        w=r["team"]["workers"][0]
        assert w["role"]=="review" and w["status"]=="cancelled" and w["model"]=="review-alias",w
        events=call("trace",w["thread_id"])["events"]
        controls=[e["data"] for e in events if e["kind"]=="control.received"]
        assert any(c["action"]=="steer" for c in controls),controls
        passed("spawn, role route, list, turn-bound message, timed wait, cancel and cross-owner denial",worker=w["thread_id"])

        release.clear()
        seen=[]
        slices=[]
        barrier=threading.Barrier(2,timeout=35)
        def metered(req,rid):
            if not is_parent(req):
                if any(i["type"]=="function_call_output" for i in req["input"]):
                    return respond(rid,"DONE")
                barrier.wait()
                assert release.wait(35)
                return respond(rid,("read_file",{"path":"calc.py"}))
            step=len(seen)
            seen.append(rid)
            if step==0:
                return respond(rid,("spawn_worker",{"task":"budgeted A"}))
            if step in (1,2):
                item=json.loads(output(req))
                assert item["reservation_active"] and item["allocation"]["max_tokens"]>0,item
                slices.append(item)
                if step==1:return respond(rid,("spawn_worker",{"task":"budgeted B","role":"review"}))
                assert sum(w["allocation"]["max_tool_calls"] for w in slices)<=6
                assert sum(w["allocation"]["max_tokens"] for w in slices)<480
                release.set()
                return respond(rid,("wait_worker",{"id":slices[0]["id"],"timeout_secs":60}))
            if step in (3,4):
                item=json.loads(output(req))
                assert item["status"]=="completed" and not item["reservation_active"],item
                assert item["tokens"]==60 and item["tool_calls"]==1 and item["message"]=="DONE",item
                if step==3:return respond(rid,("wait_worker",{"id":slices[1]["id"],"timeout_secs":60}))
                return respond(rid,("read_file",{"path":"calc.py"}))
            return respond(rid,"PARENT FINISHED")
        try:r=run(metered,"--max-tool-calls","10","--max-tokens","500","--max-cost-usd","0.01")
        finally:release.set()
        assert r["team"]["tokens"]==300 and r["team"]["child_tokens"]==120 and r["team"]["tool_calls"]==7,r
        assert abs(r["team"]["cost"]-.0035)<1e-8 and r["team"]["workers"][1]["model"]=="review-alias"
        assert len(slices)==2 and r["status"]=="completed" and r["message"]=="PARENT FINISHED"
        passed("overlapping workers reserve tokens, dollars and tools, then return unused quota on join",allocations=[w["allocation"] for w in slices])
        invoked=[]
        def denied(req,rid):
            assert is_parent(req)
            invoked.append(1)
            if len(invoked)==1:return respond(rid,("spawn_worker",{"task":"not enough quota"}))
            assert "delegation_budget" in output(req),output(req)
            return respond(rid,"NO ROOM")
        r=run(denied,"--max-tool-calls","1")
        assert r["tool_calls"]==1 and r["message"]=="NO ROOM" and len(invoked)==2
        passed("insufficient control-call quota rejects a background launch without dispatch")
        work=[]
        def heavy(req,rid):
            if not is_parent(req):
                work.append(rid)
                return respond(rid,("read_file",{"path":"calc.py"}),tokens=300)
            if any(i["type"]=="function_call_output" for i in req["input"]):
                row=json.loads(output(req))
                return respond(rid,("wait_worker",{"id":row["id"]}))
            return respond(rid,("spawn_worker",{"task":"expensive"}))
        r=run(heavy,"--max-tokens","210",expected=4)
        assert len(work)==1 and r["team"]["child_tokens"]==300 and r["team"]["child_tools"]==0 and r["team"]["tokens"]>=330,r
        assert r["status"]=="budget_exceeded" and r["error"]["code"]=="token_budget_exceeded"
        passed("worker exceeds slice at provider reporting boundary, no file call or automatic replay; parent charged and stopped")

        release=threading.Event()
        started.clear()
        def long_child(req,rid):
            if is_parent(req):return respond(rid,("delegate_tasks",{"tasks":["hold"]}))
            started.set()
            release.wait(40)
            return respond(rid,"finished too late")
        s.model.steps=[long_child,long_child]
        proc=subprocess.Popen(cmd+["exec","Stop my team","--format","json"],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        try:
            assert started.wait(30)
            active=[a for a in call("control","list") if a["active"]]
            assert len(active)==2,active
            parent=next(a for a in active if not call("trace",a["thread_id"])["events"][0]["data"].get("parent_thread_id"))
            call("control","cancel",parent["thread_id"])
            stdout,stderr=proc.communicate(timeout=30)
            r=json.loads(stdout)
            assert r["status"]=="cancelled" and r["team"]["workers"][0]["status"]=="cancelled",r
            assert not any(a["active"] for a in call("control","list"))
        finally:
            release.set()
            if proc.poll() is None:proc.kill();proc.wait()
        passed("cancelling a parent during a blocking tool stops its in-flight child, no live leases")
    finally:
        release.set()
        s.server.shutdown()
        s.server.server_close()


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    args=parser.parse_args()
    drive(args.binary.resolve(),args.evidence.resolve())
