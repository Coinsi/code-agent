"""Offline scheduler acceptance using a real binary and an observable rendezvous."""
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

def message(request,rid,text,tokens=30):
    end=base.protocol.completed(rid)
    end["response"]["usage"].update(input_tokens=tokens-5,output_tokens=5,total_tokens=tokens)
    return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),
        base.protocol.event("response.output_item.done",item={"type":"message","role":"assistant","id":rid+"-msg","content":[{"type":"output_text","text":text}]}),end])

def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    suite=base.Suite(binary,evidence,"")
    cmd=[str(binary),"--home",str(suite.home),"-C",str(suite.workspace)]
    passed=[]
    def status(title,**detail):
        print("PASS",title,flush=True)
        passed.append({"case":title,**detail})
        base.write(evidence/"scheduler.json",{"tests":passed,"real_model_calls":0,"sha256":hashlib.sha256(binary.read_bytes()).hexdigest()})
    def call(*args,ok=True):
        p=subprocess.run(cmd+list(args),capture_output=True,timeout=90)
        assert (p.returncode==0)==ok,(args,p.stdout[-1100:],p.stderr[:320])
        return json.loads(p.stdout)
    def job(*args,ok=True):
        return call("job",*args,ok=ok)
    def create(steps,**opts):
        spec={"max_runs":6,"steps":steps,**opts}
        base.write(suite.workspace/"queue.json",spec)
        return job("create","queue.json")["id"]
    def do(jid,steps):
        suite.model.steps=list(steps)
        data=job("run",jid)
        assert not suite.model.steps,(data,suite.model.steps)
        return data
    try:
        items=[{"name":name,"prompt":"Review "+name} for name in ["alpha","beta"]]
        items.append({"name":"report","prompt":"Merge the two reviews","needs":["alpha","beta"],"expect":"SUMMARY"})
        barrier=threading.Barrier(2,timeout=30)
        met=[]
        def rendezvous(req,rid):
            who="alpha" if "Review alpha" in str(req) else "beta"
            assert "Goal signal" in str(req) and "check the sum" in str(req)
            met.append((who,time.monotonic()))
            barrier.wait()
            return message(req,rid,"Findings for "+who)
        def summary(req,rid):
            assert "Findings for alpha" in str(req) and "Findings for beta" in str(req)
            return message(req,rid,"SUMMARY complete")
        jid=create(items,goal="Goal signal",parallelism=2,max_tokens=130,max_tool_calls=2,timezone="Asia/Shanghai")
        job("message",jid,"check the sum")
        r=do(jid,[rendezvous,rendezvous,summary])
        assert r["status"]=="completed" and r["job"]["cycles"]==1,r
        assert r["job"]["usage"]["tokens"]==90 and r["job"]["usage"]["unknown_cost"]==3,r
        assert len({s for s,_ in met})==2 and len({row["thread_id"] for row in r["job"]["history"] if row["action"]=="result"})==3
        assert job("run",jid)["job"]["cycles"]==1
        status("parallel rendezvous, dependency handoff, shared metrics, durable terminal state",job=jid,arrivals=met)
        single=[{"name":"verify","prompt":"Give a verdict","expect":"ACCEPT","retries":1}]
        jid=create(single)
        r=do(jid,["missing","ACCEPT"])
        assert r["status"]=="completed" and r["job"]["attempts"]==2
        assert r["job"]["history"][1]["error"]=="acceptance_mismatch"
        status("bounded retry and acceptance check with actual worker replies",job=jid)
        jid=create(items,max_tokens=24,parallelism=2)
        r=do(jid,[lambda req,rid:message(req,rid,"overrun")]*2)
        assert r["status"]=="budget_exceeded" and r["job"]["attempts"]==2 and r["job"]["states"]["report"]=="pending",r
        status("two workers exhaust their shares and downstream step stays pending",job=jid)
        jid=create(items[:1])
        config=suite.home/"config.toml"
        original=config.read_bytes()
        config.write_bytes(original.replace(b"skills=true",b"skills=false"))
        try:
            n=len(suite.model.requests)
            assert job("run",jid)["status"]=="authorization_required" and n==len(suite.model.requests)
            job("authorize",jid)
            assert do(jid,["OK"])["status"]=="completed"
        finally:
            config.write_bytes(original)
        status("changed settings block execution until explicit approval",job=jid)
        jid=create(items[:1],repeat_secs=600)
        r=do(jid,["OK"])
        assert r["status"]=="rescheduled" and r["job"]["cycles"]==1 and r["job"]["due_utc"]>time.time()
        assert job("run",jid)["status"]=="scheduled"
        job("pause",jid)
        assert job("run",jid)["status"]=="paused"
        status("restart-safe fixed interval, pause and missed-tick coalescing",job=jid)
        plan={"max_runs":6,"steps":items[:1],"calendar":{"at":"09:45","weekdays":[1,3,5]},"timezone":"Asia/Shanghai","notify":"all"}
        base.write(suite.workspace/"calendar.json",plan)
        sample=job("preview","calendar.json")
        assert len(sample["slots"])==6
        import datetime as dt
        for row in sample["slots"]:
            d=dt.datetime.fromtimestamp(row["due_utc"],dt.timezone.utc)
            assert d.hour==1 and d.minute==45 and d.isoweekday() in (1,3,5)
        made=job("create","calendar.json")
        assert made["due_utc"]==sample["slots"][0]["due_utc"]
        assert job("run",made["id"])["status"]=="scheduled"
        for key,value in [("timezone","Unknown/Place"),("repeat_secs",12),("calendar",{"at":"24:00"})]:
            base.write(suite.workspace/"calendar.json",{**plan,key:value})
            job("create","calendar.json",ok=False)
        status("time-zone calendar, preview, ISO weekdays, invalid clocks and mutually exclusive intervals",preview=sample)
        jid=create(items[:1],notify="all")
        assert do(jid,["OK"])["status"]=="completed"
        note,=job("inbox")
        assert note["status"]=="completed" and note["job_id"]==jid
        assert job("run",jid)["status"]=="completed" and len(job("inbox"))==1
        job("ack",jid,note["id"])
        assert not job("inbox")
        jid=create(items[:1],notify="failures")
        job("cancel",jid)
        assert job("inbox")[0]["status"]=="cancelled"
        status("durable local notifications, duplicate suppression, failure preference and acknowledgment")
        jid=create(items[:2])
        within=threading.Event();release=threading.Event()
        def hold(req,rid):
            within.set();release.wait(60)
            return message(req,rid,"released")
        suite.model.steps=[hold]
        p=subprocess.Popen(cmd+["job","run",jid],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        try:
            assert within.wait(40),"worker did not start"
            reason=job("run",jid,ok=False)
            assert "workspace_busy" in str(reason)
            job("cancel",jid)
            stdout,stderr=p.communicate(timeout=22)
            r=json.loads(stdout)
            assert r["status"]=="cancelled" and r["job"]["states"]=={"alpha":"cancelled","beta":"cancelled"},r
            assert job("run",jid)["status"]=="cancelled"
        finally:
            release.set()
            if p.poll() is None:p.kill();p.wait()
        status("single scheduler owner, cancellation of active and pending work, no overlap",job=jid)
        jid=create(items[:1])
        record=next(suite.home.rglob(jid+".json"))
        data=json.loads(record.read_text(encoding="utf8"))
        data["states"]["alpha"]="running"
        base.write(record,data)
        start=len(suite.model.requests)
        assert job("run",jid)["status"]=="unknown" and len(suite.model.requests)==start
        job("retry",jid,"alpha",ok=False)
        job("reconcile",jid,"alpha");job("retry",jid,"alpha")
        assert do(jid,["recovered"])["status"]=="completed"
        status("uncertain result needs reconciliation and explicit retry",job=jid)
    finally:
        suite.server.shutdown()
        suite.server.server_close()

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    args=parser.parse_args()
    drive(args.binary.resolve(),args.evidence.resolve())
