"""Force global and per-parent backpressure in one real engine process.

This uses a local scripted provider that waits at explicit barriers. Monotonic order
is checked across teams, not among three simultaneous submissions by the same team.
No subprocess, file writes or external calls are available to the scripted model.
"""
import argparse
import collections
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import subprocess
import threading
import time
from urllib.parse import urlsplit
from urllib.request import build_opener, ProxyHandler, Request

spec = importlib.util.spec_from_file_location("test_agents",Path(__file__).with_name("test-agents.py"))
agents = importlib.util.module_from_spec(spec)
spec.loader.exec_module(agents)


def check(binary, evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    suite = agents.base.Suite(binary,evidence,"")
    suite.config("subagents=true","read_only")
    env = {k:v for k,v in os.environ.items() if k not in ("OPENAI_API_KEY","ANTHROPIC_API_KEY","CODEAGENT_API_KEY")}
    env["NO_PROXY"] = env["no_proxy"] = "localhost,127.0.0.1"
    mutex = threading.Condition()
    seen = []
    active = set()
    max_live = 0
    gates = {g:threading.Event() for g in "ABCDEFG"}
    parent_called = set()
    issues = []
    proof = {"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),
             "tests":[], "provider":"scripted", "observations":seen}
    def passed(title):
        print("PASS",title,flush=True)
        proof.update(max_live=max_live)
        proof["tests"].append(title)
        agents.base.write(evidence/"fairness.json",proof)
    def respond(req, rid):
        nonlocal max_live
        try:
            text = json.dumps(req["input"])
            tools = agents.proto.tool_names(req.get("tools",[]))
            if "delegate_tasks" in tools:
                tag = re.search(r"FAIR-PARENT-([A-G])",text).group(1)
                if any(i["type"]=="function_call_output" for i in req["input"]):
                    reports = json.loads(agents.output(req))["tasks"]
                    assert len(reports)==3 and all(t["status"]=="completed" for t in reports)
                    assert {w["message"] for w in reports}=={f"worker {tag}-{i}" for i in range(3)}
                    return agents.respond(rid,"finished "+tag)
                with mutex:
                    assert tag not in parent_called
                    parent_called.add(tag)
                    mutex.notify_all()
                return agents.respond(rid,("delegate_tasks",{"tasks":[f"FAIR-CHILD-{tag}-{i}" for i in range(3)]}))
            assert "FAIR-PARENT-" not in text and not {"spawn_worker","edit_file","run_command"} & set(tools)
            tag = re.search(r"FAIR-CHILD-([A-G]-[012])",text).group(1)
            with mutex:
                assert tag not in seen,tag
                active.add(tag)
                seen.append(tag)
                max_live=max(max_live,len(active))
                mutex.notify_all()
            assert gates[tag[0]].wait(120),tag
            with mutex:
                active.remove(tag)
                mutex.notify_all()
            return agents.respond(rid,"worker "+tag)
        except Exception as err:
            with mutex:
                issues.append(type(err).__name__+" "+str(err)[:250])
                mutex.notify_all()
            return agents.respond(rid,"provider assertion failed")
    def wait(condition):
        with mutex:
            assert mutex.wait_for(lambda:issues or condition(),timeout=45),(seen,sorted(active),parent_called)
            assert not issues,issues

    suite.model.steps = [respond]*50
    err = (evidence/"runtime.stderr").open("wb")
    proc = subprocess.Popen([binary,"--home",suite.home,"-C",suite.workspace,"ui","--no-open"],
                            stdout=subprocess.PIPE,stderr=err,env=env)
    try:
        access=urlsplit(json.loads(proc.stdout.readline())["url"])
        assert access.hostname=="127.0.0.1"
        def api(method,**params):
            body=json.dumps(dict(version=1,method=method,params=params)).encode()
            headers={"Authorization":"Bearer "+access.fragment,"Content-Type":"application/json"}
            with build_opener(ProxyHandler({})).open(Request(f"http://{access.netloc}/api",body,headers),timeout=30) as h:
                return json.load(h)["result"]
        runs={}
        def snapshot(g):
            return api("run.events",id=runs[g])
        def begin(g):
            r=api("run.start",prompt="FAIR-PARENT-"+g,timeout_secs=170,max_tool_calls=8,max_tokens=900)
            runs[g]=r["id"]
            wait(lambda:g in parent_called)
            stop=time.monotonic()+35
            while time.monotonic()<stop:
                s=snapshot(g)
                assert not s["result"],(g,s["result"])
                if any(e["kind"]=="tool.started" for e in s["events"]):
                    return
                time.sleep(.05)
            raise AssertionError(("no dispatch",g))
        def finish(g,cancel=False):
            end=time.monotonic()+55
            while time.monotonic()<end:
                s=snapshot(g)
                assert not s["gap"] and not s["pending"]
                if s["result"]:
                    result=s["result"]
                    assert result["status"]==("cancelled" if cancel else "completed"),(g,result)
                    assert sum(e["kind"]=="run.completed" for e in s["events"])==1
                    team=result["team"]
                    assert len(team["workers"])==3 and all(
                        r["status"]==("cancelled" if cancel else "completed") for r in team["workers"]),team
                    if not cancel:
                        assert team["tokens"]==150 and team["child_tokens"]==90 and team["tool_calls"]==1,team
                        assert len({w["thread_id"] for w in team["workers"]})==3
                        assert result["message"]=="finished "+g and all("message" not in w for w in team["workers"])
                    return
                time.sleep(.10)
            raise TimeoutError(g)
        def counts():
            return collections.Counter(x[0] for x in seen)
        for group,n in (("A",3),("B",6),("C",8)):
            begin(group)
            wait(lambda:len(seen)>=n)
        assert counts()=={"A":3,"B":3,"C":2} and max_live==8,seen
        # Trigger two more teams while all eight worker permits are held. Cancel
        # the middle waiter before any permit is freed.
        begin("D")
        begin("E")
        begin("F")
        assert len(seen)==8,seen
        api("run.cancel",id=runs["E"])
        finish("E",cancel=True)
        assert len(seen)==8,seen
        passed("eight global worker slots on six parent sessions, waiting team cancellation before any inference")
        gates["A"].set()
        wait(lambda:len(seen)>=11)
        assert counts()=={"A":3,"B":3,"C":3,"D":2},seen
        finish("A")
        begin("G")
        gates["B"].set()
        wait(lambda:len(seen)>=14)
        assert counts()=={"A":3,"B":3,"C":3,"D":3,"F":2},seen
        finish("B")
        gates["C"].set()
        wait(lambda:len(seen)>=17)
        assert counts()["F"]==3 and counts()["G"]==2,seen
        finish("C")
        gates["D"].set()
        wait(lambda:len(seen)==18)
        finish("D")
        for g in "FG":
            gates[g].set()
            finish(g)
        assert max_live==8 and not active and not issues and counts()=={g:3 for g in "ABCDFG"},(seen,issues)
        passed("older queued teams progress ahead of new arrivals, all 18 unique workers finish with bounded concurrency")
        assert len(runs)==len(set(runs.values()))==7
        assert all(r["status"] in ("completed","cancelled") for r in api("run.list"))
        passed("all six completed parents account for their own child tokens, messages, IDs and terminal event exactly once")
        api("shutdown")
        assert proc.wait(40)==0
    finally:
        for event in gates.values():
            event.set()
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        err.close()
        suite.server.shutdown()
        suite.server.server_close()


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",required=True,type=Path)
    parser.add_argument("--evidence",required=True,type=Path)
    args=parser.parse_args()
    check(args.binary.resolve(),args.evidence.resolve())
