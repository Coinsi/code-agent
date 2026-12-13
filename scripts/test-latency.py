"""Measure a fresh process, already-running local service and loopback turn.
The OS cache stays warm. A bootstrap turn uses the actual recorder. Synthetic
rollouts measure session browsing only and are never resumed.
"""
import argparse
import hashlib
import http.client
import importlib.util
import json
import math
import os
import platform
import queue
import statistics
import subprocess
import sys
import threading
import time
import uuid
from urllib.parse import urlsplit
from pathlib import Path

spec = importlib.util.spec_from_file_location("base", Path(__file__).with_name("test-mainstream.py"))
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
now = time.perf_counter


def stats(values):
    samples = sorted(round(v, 3) for v in values)
    return {"count": len(samples), "median_ms": round(statistics.median(samples), 3),
            "p95_ms": samples[math.ceil(.95 * len(samples)) - 1],
            "max_ms": max(samples), "first_ms": round(values[0],3)}


def seed(suite, count, turns):
    out, _ = suite.invoke("exec", "bootstrap", "--format", "json", steps=["OK"])
    tid = json.loads(out)["thread_id"]
    parent = suite.home / "engine" / "sessions"
    path, = list(parent.rglob("*"+tid+".jsonl"))
    meta = json.loads(path.read_bytes().split(b"\n",1)[0])
    assert meta["payload"]["id"] == tid
    def line(kind, obj):
        return json.dumps({"type":kind,"payload":obj,"timestamp":meta["timestamp"]},
                          ensure_ascii=False,separators=(",",":"))+"\n"
    def generate(i):
        new = str(uuid.uuid4())
        result = path.with_name(path.name.replace(tid,new))
        with result.open("x",encoding="utf8",newline="") as f:
            f.write(line("session_meta",dict(meta["payload"],id=new)))
            for t in range(turns if i==count else 1):
                f.write(line("event_msg",{"type":"turn_started"}))
                f.write(line("event_msg",{"type":"user_message","message":f"本地会话 {i:04d} 检查第 {t+1} 轮"}))
                if i==count:
                    f.write(line("response_item",{"type":"function_call_output","output":"z"*16384}))
                f.write(line("event_msg",{"type":"agent_message","message":f"answer {t+1} completed"}))
                f.write(line("event_msg",{"type":"turn_complete"}))
        return new,result.stat().st_size
    for i in range(1,count):
        generate(i)
    return generate(count)


def measure(args):
    out = args.evidence.resolve()
    out.mkdir(parents=True,exist_ok=False)
    binary = args.binary.resolve()
    suite = base.Suite(binary, out, "")
    suite.config("memory=true\nplugins=true")
    command = [str(binary),"--home",str(suite.home),"-C",str(suite.workspace)]
    env = dict(os.environ)
    for k in ("OPENAI_API_KEY","CODEAGENT_API_KEY","ANTHROPIC_API_KEY"):
        env.pop(k,None)
    env.update({"NO_PROXY":"127.0.0.1,localhost","no_proxy":"127.0.0.1,localhost"})
    report={"host":platform.platform(),"cpu_threads":os.cpu_count(),
            "sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),
            "process_cache":"fresh subprocess per CLI sample. OS cache not evicted",
            "service":"loopback fixture; latency excludes real model generation",
            "synthetic_sessions":args.sessions,"turns_in_largest_session":args.turns}
    timings={}
    def timed(key,fn):
        start=now()
        value=fn()
        timings.setdefault(key,[]).append(1000*(now()-start))
        return value
    def launch(*argv):
        result=subprocess.run(command+list(argv),stdin=subprocess.DEVNULL,capture_output=True,env=env,timeout=60)
        assert result.returncode==0,(result.returncode,result.stderr[:450])
    try:
        large,size=seed(suite,args.sessions,args.turns)
        report["largest_bytes"]=size
        with (out/"runtime.stderr").open("wb") as err:
            for i in range(args.samples):
                timed("cli_version",lambda:launch("--version"))
                timed("cli_sessions",lambda:launch("sessions"))
                ready=queue.Queue()
                start=now()
                proc=subprocess.Popen(command+["ui","--no-open"],env=env,stdout=subprocess.PIPE,stderr=err,stdin=subprocess.DEVNULL)
                try:
                    threading.Thread(target=lambda:ready.put(proc.stdout.readline()),daemon=True).start()
                    addr=urlsplit(json.loads(ready.get(timeout=45))["url"])
                    assert addr.hostname=="127.0.0.1"
                    api=http.client.HTTPConnection(addr.hostname,addr.port,timeout=60)
                    def invoke(method,**params):
                        api.request("POST","/api",json.dumps({"version":1,"method":method,"params":params}),{
                            "Content-Type":"application/json","Authorization":"Bearer "+addr.fragment})
                        res=api.getresponse()
                        raw=res.read()
                        assert res.status==200,(method,res.status,raw[:400])
                        return json.loads(raw)["result"]
                    invoke("state")
                    timings.setdefault("service_launch_and_state",[]).append(1000*(now()-start))
                    timed("first_session_list",lambda:invoke("session.list"))
                    if i==args.samples-1:
                        for j in range(args.samples):
                            timed("warm_state",lambda:invoke("state"))
                            rows=timed("warm_session_list",lambda:invoke("session.list",limit=100))
                            assert len(rows)==min(100,args.sessions+1)
                            found=timed("content_search",lambda:invoke("session.list",query="answer 2 completed"))
                            assert [r["id"] for r in found]==[large]
                            history=timed("open_long_timeline",lambda:invoke("session.history",id=large,timeline=True))
                            assert len(history["messages"])==2*args.turns and history["messages"][-1]["fork_after"]==args.turns
                            if args.pages:
                                page=timed("open_recent_page",lambda:invoke("session.history",id=large,timeline=True,limit=32))
                                assert len(page["messages"])==32 and page["before"]==2*args.turns-32
                        suite.model.requests.clear()
                        for j in range(args.samples):
                            expected=f"response_{j}"
                            suite.model.steps=[base.streamed(expected[:4],expected[4:],None)]
                            start_turn=now()
                            task=invoke("run.start",mode="plan",prompt=f"Read only {j}")
                            cursor=0
                            first=None
                            while now()-start_turn<80:
                                snap=invoke("run.events",id=task["id"],after=cursor)
                                assert not snap["gap"] and not snap["pending"]
                                if first is None and any(e["kind"] in ("upstream.agent_message_content_delta","upstream.agent_message_delta") and e["data"]["delta"] for e in snap["events"]):
                                    first=now()
                                cursor=snap["cursor"]
                                if snap["result"] and cursor==snap["latest"]:break
                                time.sleep(.012)
                            assert snap["result"]["status"]=="completed" and snap["result"]["message"]==expected
                            timings.setdefault("loopback_turn",[]).append(1000*(now()-start_turn))
                            assert first is not None,snap["events"]
                            timings.setdefault("loopback_first_delta",[]).append(1000*(first-start_turn))
                        assert not suite.model.steps
                    invoke("shutdown")
                    assert proc.wait(timeout=30)==0
                    api.close()
                finally:
                    if proc.poll() is None:
                        proc.terminate()
                        proc.wait(timeout=15)
                    proc.stdout.close()
                report["measurements"]={key:stats(values) for key,values in timings.items()}
                report["samples_ms"]={key:[round(v,3) for v in values] for key,values in timings.items()}
                base.write(out/"latency.json",report)
        print(json.dumps(report["measurements"],indent=2))
    finally:
        suite.server.shutdown()
        suite.server.server_close()


if __name__=="__main__":
    ap=argparse.ArgumentParser()
    ap.add_argument("--binary",type=Path,required=True)
    ap.add_argument("--evidence",type=Path,required=True)
    ap.add_argument("--samples",type=int,default=12)
    ap.add_argument("--sessions",type=int,default=250)
    ap.add_argument("--turns",type=int,default=512)
    ap.add_argument("--pages",action="store_true")
    options=ap.parse_args()
    assert 2<=options.samples<=100 and 3<=options.sessions<=5000 and 20<=options.turns<=10000
    measure(options)
