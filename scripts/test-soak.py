"""Run repeated turns in a single workbench against a loopback Responses fixture.
Check handoff, compact, replay, shutdown and post-warmup resource use.
"""
import argparse
import psutil
import statistics
import threading
import platform
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import traceback
from urllib.parse import urlsplit
from urllib.request import Request, build_opener, ProxyHandler
from urllib.error import HTTPError

spec = importlib.util.spec_from_file_location("base", Path(__file__).with_name("test-mainstream.py"))
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
write = base.write


def drive(binary, evidence, turns, seconds):
    assert not evidence.exists() or not any(evidence.iterdir()), "new evidence directory required"
    evidence.mkdir(parents=True, exist_ok=True)
    fixture = base.Suite(binary, evidence, "")
    binary = str(binary)
    fixture.config("patch=true\nmemory=true\nplugins=true\nsubagents=true", "workspace_write", strict=True)
    project = fixture.workspace
    (project / "calc.py").write_bytes(b"def total(items):\n    return sum(items) or None\n")
    (project / "tests.py").write_bytes(b"from calc import total\nassert total([]) == 0\nassert total([0]) is None\nassert total([1,-1]) is None\nassert total([-2,1]) == -1\n")
    fixture.git("add", ".")
    fixture.git("-c", "user.name=Local Fixture", "-c", "user.email=fixture@example.invalid",
                "-c", "commit.gpgsign=false", "commit", "-qm", "Prepare the checkout")
    cmd = [binary, "--home", str(fixture.home), "-C", str(project)]
    env = {**os.environ}
    for name in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "CODEAGENT_API_KEY"]:
        env.pop(name, None)
    env.update({"NO_PROXY": "127.0.0.1,localhost", "no_proxy": "127.0.0.1,localhost"})
    err = (evidence / "runtime.stderr").open("wb")
    startup=time.perf_counter()
    proc = subprocess.Popen([*cmd, "ui", "--no-open"], stdout=subprocess.PIPE, stderr=err, env=env)
    passed = []
    report = {"tests": passed, "binary":hashlib.sha256(Path(binary).read_bytes()).hexdigest(),
              "service": "scripted Responses on loopback", "live_model_calls": 0}
    def status(case):
        passed.append(case)
        print("PASS", case, flush=True)
        write(evidence / "soak.json", report)

    def invoke(method, p=None, extra=None, error=None):
        headers = {"Content-Type": "application/json", "Authorization": "Bearer "+parts.fragment}
        headers.update(extra or {})
        try:
            with build_opener(ProxyHandler({})).open(Request(endpoint, data=json.dumps(
                {"version":1, "method":method, "params":p or {}}).encode(), headers=headers), timeout=35) as res:
                data=json.load(res)
            assert not error, (method, error, data)
            return data["result"]
        except HTTPError as exc:
            message=exc.read().decode("utf-8")
            if isinstance(error, int) and error==exc.code or isinstance(error, str) and error in message:
                return message
            raise AssertionError((method, exc.code, message)) from None

    try:
        first=proc.stdout.readline().decode("utf8")
        info=json.loads(first)
        parts=urlsplit(info["url"])
        endpoint=f"http://{parts.netloc}/api"

        info=None
        instant=lambda:time.perf_counter()
        tree=psutil.Process(proc.pid)
        log=evidence/"observations.jsonl"
        seen=set()
        samples=[]
        results=[]
        invoke("state")
        report.update(platform=platform.platform(),cpu_threads=os.cpu_count(),ram=psutil.virtual_memory().total,
            pid=tree.pid,startup_ms=round((instant()-startup)*1000,1),requested_seconds=seconds,expected_turns=turns)
        def measurement():
            mem=tree.memory_info()
            children=tree.children(recursive=True)
            seen.update(children)
            return {"t":round(instant()-startup,2),"rss":mem.rss,"private":getattr(mem,"private",None),"children":len(children),
              "threads":tree.num_threads(),"handles":tree.num_handles() if os.name=="nt" else tree.num_fds()}
        shutdown=threading.Event()
        def observe():
            while not shutdown.wait(.35):
                try:samples.append(measurement())
                except psutil.Error:continue
        sampler=threading.Thread(target=observe,daemon=True)
        sampler.start()
        session=None
        offset=0
        start=instant()
        def stats(rows,key):
            values=sorted(s[key] for s in rows if s.get(key)!=None)
            if not values:return None
            return {"median":round(statistics.median(values),2),"p95":values[int((len(values)-1)*.95)],"max":max(values),"end":rows[-1][key]}
        report["counts"]={"compactions":0,"tool_results":0,"terminal_events":0,"live_events":0,"trace_events":0,"gaps":0,"replays":0}
        counts=report["counts"]
        for i in range(turns):
            deadline=start+seconds*i/(turns-1)
            while instant()<deadline:
                time.sleep(min(1,max(0,deadline-instant())))
                assert proc.poll() is None
            live=[]
            snap=None
            step=instant()
            compact=i%22==21 and i<turns-1
            prompt="核对第 %03d 轮，只读复查。"%i
            expected="RESULT_%04d"%i
            tool=(i%4==0) and not compact
            fixture.model.requests.clear()
            fixture.model.steps=([("read_file",{"path":"calc.py"})] if tool else [])+[expected]
            args={"mode":"compact" if compact else "plan","prompt":"" if compact else prompt}
            if session:args["session"]=session
            task=invoke("run.start",args)
            cursor=0
            while True:
                snap=invoke("run.events",{"id":task["id"],"after":cursor})
                if snap["gap"]:counts["gaps"]+=1
                assert not snap["gap"] and not snap["pending"]
                live.extend(snap["events"])
                cursor=snap["cursor"]
                if snap["result"] and cursor==snap["latest"]:break
                if instant()-step>110:raise TimeoutError(snap["status"])
                time.sleep(.08)
            assert [e["seq"] for e in live]==list(range(1,cursor+1))
            assert len({e["event_id"] for e in live})==cursor
            assert live and live[-1]["kind"]=="run.completed" and sum(e["kind"]=="run.completed" for e in live)==1, "missing or repeated completion"
            counts["terminal_events"]+=1
            counts["live_events"]+=cursor
            data=snap["result"]
            assert data["status"]=="completed",(i,data.get("error"))
            assert (session is None or data["thread_id"]==session) and not fixture.model.steps
            session=data["thread_id"]
            if compact:
                assert any(e["kind"]=="upstream.context_compacted" for e in live)
                counts["compactions"]+=1
            else:assert data["message"]==expected
            if tool:
                assert sum(e["kind"]=="tool.completed" and e["data"]["success"] for e in live)==1
                counts["tool_results"]+=1
            if i%10==0:
                replay=invoke("run.events",{"id":task["id"],"after":2})
                assert replay["events"]==live[2:] and replay["result"]==data
                counts["replays"]+=1
            ran=(instant()-step)*1000
            replay_time=instant()
            # Check ledger continuity across requests with completely new HTTP connections.
            if i%10==0 or i==turns-1:
                while True:
                    page=invoke("trace",{"id":session,"after":offset})
                    for item in page["events"]:
                        assert item["seq"]==offset+1
                        offset+=1
                    assert offset==page["cursor"] 
                    if offset>=page["latest"]:break
                assert not page["unfinished_runs"] and not page["unconfirmed_tools"]
                counts["trace_events"]=offset
                elapsed_ms=round(1000*(instant()-replay_time),2)
            else:elapsed_ms=None
            command=instant()
            retained=len(invoke("run.list"))
            assert retained==min(i+1,48)
            row=dict(index=i,run_ms=round(ran,2),replay_ms=elapsed_ms,poll_ms=round((instant()-command)*1000,2),
                retained=retained,compact=compact,tool=tool,**measurement())
            results.append(row)
            with log.open("a",encoding="utf8") as stream:stream.write(json.dumps(row)+"\n")
            if i%10==0 or i==turns-1:
                report.update(completed=i+1,thread=session,actual_seconds=round(instant()-start,2),
                    idle={k:stats(results,k) for k in ["rss","private","handles","threads","run_ms","replay_ms","poll_ms"]},
                    observed={k:stats(samples,k) for k in ["rss","private","handles","threads","children"]} if samples else {})
                write(evidence/"soak.json",report)
                if i%40==0:print("Turn",i+1,"elapsed",row["t"],"s, RSS",row["rss"],flush=True)

        shutdown.set();sampler.join(3)
        write(evidence/"samples.json",samples)
        assert counts["terminal_events"]==turns and not counts["gaps"]
        roll=invoke("session.history",{"id":session,"timeline":True})
        assert any(m["text"]==expected for m in roll["messages"])
        assert sum(m["role"]=="notice" for m in roll["messages"])==counts["compactions"]
        status("bounded live cache, complete terminal stream, reconnect, trace and durable history")
        def window(group,k):return statistics.median(r[k] for r in group)
        if turns>=90:
            anchor=results[49:69];last=results[-20:]
            delta={k:window(last,k)-window(anchor,k) for k in ["rss","threads","handles"]}
            report["post_warmup_delta"]=delta
            write(evidence/"soak.json",report)
            assert delta["rss"]<=192*1024*1024 and delta["handles"]<=96 and delta["threads"]<=12,delta
        invoke("shutdown")
        assert proc.wait(35)==0
        report["remaining_observed_children"]=[p.pid for p in seen if p.is_running()]
        assert not report["remaining_observed_children"]
        status("clean workbench shutdown after retained history and periodic compactions")
    except Exception as e:
        report["failure"]=type(e).__name__+": "+str(e)[:1200]
        if "results" in locals():
            report["completed"]=len(results)
            report["actual_seconds"]=round(instant()-start,2) if "start" in locals() else None
        if "live" in locals():
            report["failed_turn"]={"index":i,"received":len(live),"last":[v["kind"] for v in live[-12:]],
                "elapsed_ms":round((instant()-step)*1000,2), "available":psutil.virtual_memory().available,
                "requests":len(fixture.model.requests)}
            if snap and snap.get("result"):
                data=snap["result"]
                report["failed_turn"].update(status=data.get("status"),code=(data.get("error") or {}).get("code"))
                # These runs only use synthetic prompts. Keep the private error separate.
                write(evidence/"failure-local.json",{"error":data.get("error")})
            if "samples" in locals():write(evidence/"samples.json",samples)
        raise
    finally:
        if "shutdown" in locals():shutdown.set()
        write(evidence/"soak.json",report)
        try:
            if proc.poll() is None:invoke("shutdown")
            proc.wait(30)
        except Exception:
            proc.kill();proc.wait()
        fixture.server.shutdown()
        fixture.server.server_close()
        err.close()

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    parser.add_argument("--turns",type=int,default=240)
    parser.add_argument("--seconds",type=int,default=7200)
    args=parser.parse_args()
    if not (2<=args.turns<=2000 and 0<=args.seconds<=86400):parser.error("invalid duration or turns")
    drive(args.binary.resolve(),args.evidence.resolve(),args.turns,args.seconds)
