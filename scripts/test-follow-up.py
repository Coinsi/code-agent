"""Run CodeAgent and a loopback model, then drive an actual Chromium process.
No external model calls, no fixture switches in product binaries or renderers.
"""
import argparse
import threading
import uuid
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


def drive(binary, evidence, browser, gui=True):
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
    proc = subprocess.Popen([*cmd, "ui", "--no-open"], stdout=subprocess.PIPE, stderr=err, env=env)
    holds=[]
    passed = []
    report = {"tests": passed, "binary":hashlib.sha256(Path(binary).read_bytes()).hexdigest(),
              "service": "scripted Responses on loopback", "live_model_calls": 0}
    def status(case):
        passed.append(case)
        print("PASS", case, flush=True)
        write(evidence / "follow-up.json", report)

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

    def poll(task, until="result", limit=48):
        end = time.monotonic()+limit
        while time.monotonic()<end:
            page=invoke("run.events", {"id":task["id"]})
            if page[until] or page["result"]:
                assert page[until], (until,page["result"])
                return page
            time.sleep(.12)
        raise TimeoutError((until,page.get("status"),page.get("pending")))

    try:
        first=proc.stdout.readline().decode("utf8")
        info=json.loads(first)
        parts=urlsplit(info["url"])
        endpoint=f"http://{parts.netloc}/api"

        def hold(answer,tag=None):
            stop=threading.Event()
            holds.append(stop)
            def reply(request,rid):
                end=time.monotonic()+75
                while not stop.wait(.04):
                    if tag and (evidence/tag).is_file():break
                    if time.monotonic()>end:raise TimeoutError("model fixture stalled")
                item={"type":"message","role":"assistant","id":rid+"-message","content":[{"type":"output_text","text":answer}]}
                return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),base.protocol.event("response.output_item.done",item=item),base.protocol.completed(rid)])
            return reply,stop
        def queue(at,text):
            return dict(id=at["id"],turn_id=at["turn_id"],request_id=str(uuid.uuid4()),prompt=text)
        def begin(prompt,**extra):
            return poll(invoke("run.start",dict(prompt=prompt,**extra)),"turn_id")
        def result(at,status="completed"):
            msg=poll(at)
            assert msg["result"]["status"]==status,msg["result"]
            assert sum(e["kind"] in ("run.completed","run.failed") for e in msg["events"])==1
            return msg
        fn,release=hold("已阅读")
        second,release2=hold("已整理")
        fixture.model.steps=[fn,second,"已复核"]
        req_id=str(uuid.uuid4())
        original=dict(request_id=req_id,prompt="阅读代码",mode="plan",max_tokens=14000,only_tools=["read_file"])
        start=poll(invoke("run.start",original),"turn_id")
        assert start["id"]==req_id
        retry=invoke("run.start",original)
        assert retry["replayed"] and retry["turn_id"]==start["turn_id"]
        invoke("run.start",{**original,"prompt":"another request"}, error="request_conflict")
        invoke("run.start",{**original,"request_id":"00000000-0000-0000-0000-000000000000"}, error="invalid_input")
        assert start["can_queue"] and start["can_steer"]
        x,y,z=[queue(start,k) for k in ("编制清单","多余的任务","复核清单")]
        for j,item in enumerate((x,y,z)):
            answer=invoke("run.queue",item)
            assert answer["position"]==j+1
        invoke("run.queue",x,error="duplicate_request")
        invoke("run.queue",dict(queue(start,"unexpected"),mode="work"),error="invalid_input")
        invoke("run.queue",dict(queue(start,"wrong turn"),turn_id=str(uuid.uuid4())),error="turn_changed")
        invoke("run.steer",dict(id=start["id"],turn_id="wrong",prompt="wrong"),error="wait for")
        invoke("run.queue",queue(start,"文"*11000),error="invalid_input")
        items=invoke("run.events",{"id":start["id"]})["queue"]
        assert [item["id"] for item in items]==[q["request_id"] for q in (x,y,z)]
        drop={"id":start["id"],"request_id":y["request_id"]}
        assert invoke("run.dequeue",drop)["removed"]["prompt"]==y["prompt"]
        invoke("run.queue",y,error="duplicate_request")
        invoke("run.dequeue",drop,error="request_expired")
        assert y["prompt"] not in str(invoke("run.list"))
        status("queue identity, ordered positions, duplicate retries, stale turns, sizes and one-use withdrawal")
        release.set()
        one=result(start)
        mid=poll({"id":one["next_run"]},"turn_id")
        assert mid["parent"]==start["thread_id"]==mid["thread_id"] and mid["mode"]=="plan"
        assert mid["previous_run"]==start["id"] and mid["queued_input_id"]==x["request_id"] and mid["queue"][0]["prompt"]==z["prompt"]
        assert mid["turn_id"]!=start["turn_id"]
        release2.set()
        two=result(mid)
        three=result({"id":two["next_run"]})
        assert not three["queue"] and "next_run" not in three and three["thread_id"]==start["thread_id"]
        replay=invoke("run.start",original)
        assert replay["id"]==req_id and replay["status"]=="completed" and replay["replayed"]
        assert len(fixture.model.requests)==3 and not fixture.model.steps
        status("same user request ID returns a single original run during execution and after completion, rejects conflicting reuse")
        for req,phrase in zip(fixture.model.requests,("阅读代码","编制清单","复核清单")):
            assert phrase in str(req["input"][-1]) and "多余的任务" not in str(req["input"])
            assert set(base.protocol.tool_names(req.get("tools",[])))=={"read_file"}
        status("two fresh sequential follow-ups on the exact thread, same plan scope and allowlist, one terminal receipt per turn")
        fn,release=hold("should not be delivered")
        fixture.model.steps=[fn]
        at=begin("待取消")
        for i in range(8):invoke("run.queue",queue(at,"排队"+str(i)))
        invoke("run.queue",queue(at,"too many"),error="queue_full")
        invoke("run.cancel",{"id":at["id"]})
        ended=result(at,"cancelled")
        assert len(ended["queue"])==8 and ended["queue_held"]=="cancelled" and "next_run" not in ended
        release.set()
        invoke("run.dequeue",dict(id=at["id"],request_id=ended["queue"][0]["id"]))
        assert invoke("run.events",dict(id=at["id"]))["queue_length"]==7
        status("eight-input bound, cancel holds remaining inputs for retrieval, no automatic restart")
        cfg=fixture.home/"config.toml"
        previous=cfg.read_text("utf8")
        fn,release=hold("first run")
        fixture.model.steps=[fn]
        at=begin("不要采用更改后的模型")
        invoke("run.queue",queue(at,"不要发送此内容"))
        cfg.write_text(previous.replace("gpt-5.1-codex","other-route"),"utf8")
        invoke("run.queue",queue(at,"unexpected"),error="queue_changed")
        release.set()
        ended=poll(at)
        assert "next_run" not in ended and ended.get("queue_held") and len(ended["queue"])==1,ended.get("result")
        cfg.write_text(previous,"utf8")
        status("effective configuration change blocks new admission and automatic dispatch")
        raw=(project/"calc.py").read_bytes()
        edit=("edit_file",{"operation":"replace","path":"calc.py","text":"y=17\n","expected_sha256":hashlib.sha256(raw).hexdigest()})
        fixture.model.steps=[edit,"no changes"]
        at=poll(invoke("run.start",{"prompt":"change code"}),"pending")
        assert at["can_queue"] and not at["can_steer"]
        invoke("run.queue",queue(at,"check edits"))
        invoke("run.answer",dict(id=at["id"],request_id=at["pending"]["id"],answer="no"))
        denied=result(at)
        assert denied["queue_held"]=="approval_declined" and (project/"calc.py").read_bytes()==raw
        status("pending authorization is separate from queueing, a refusal holds all subsequent tasks")
        # Submit concurrently with a terminal edge while approval is held.
        # This targets the cross-process channel, where a steer cannot be
        # dispatched before we cancel the pending approval.
        fixture.model.steps=[edit]
        at=poll(invoke("run.start",{"prompt":"cancel near receipt"}),"pending")
        code="undelivered_guidance_8289"
        cmd1=subprocess.run([*cmd,"control","steer",at["thread_id"],code],capture_output=True,timeout=15,env=env,check=True)
        ack=json.loads(cmd1.stdout)
        invoke("run.cancel",dict(id=at["id"]))
        ended=result(at,"cancelled")
        replies=[e for e in ended["events"] if e["kind"]=="control.received" and e["data"]["id"]==ack["id"]]
        assert len(replies)==1 and replies[0]["data"]["accepted"]==False and replies[0]["data"]["expired"]
        assert replies[0]["turn_id"]==at["turn_id"]
        trace=next(fixture.home.rglob("traces/"+at["thread_id"]+".jsonl")).read_text("utf8")
        assert ack["id"] in trace and code not in trace
        resident=next(fixture.home.rglob("controls/"+at["thread_id"]))
        assert all(not x.is_file() or code.encode() not in x.read_bytes() for x in resident.iterdir())
        for held in invoke("run.list"):
            if held.get("queue_held"):
                for item in invoke("run.events",{"id":held["id"],"after":held["latest"]})["queue"]:
                    invoke("run.dequeue",{"id":held["id"],"request_id":item["id"]})
        status("terminal race drains stale commands, links ID to turn and trace without leaving the pending prompt")
        if gui:
            fn,release=hold("第一轮的回复","advance.one")
            fn2,release2=hold("清单已核对","advance.two")
            fn3,_=hold("已经收到，只有一次","advance.three")
            fixture.model.steps=[fn,fn2,"最后一轮已结束",edit,"保持原样",fn3]
            subprocess.run(["node",Path(__file__).with_name("follow-up.cjs"),evidence,browser],
                input=info["url"].encode(),env=env,check=True,timeout=205)
            assert not fixture.model.steps and (project/"calc.py").read_bytes()==raw
            status("real desktop and phone queue, refresh, withdrawal, approval refusal and text recovery")
            status("refresh after the server accepted a request but before its response, no duplicate turn or plaintext draft")
    except Exception as exc:
        report["failure"]=str(exc)
        traceback.print_exc()
        raise
    finally:
        for marker in holds:marker.set()
        report["model_requests"]=len(fixture.model.requests)
        write(evidence/"follow-up.json",report)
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
    parser.add_argument("--binary",type=Path,default=Path("target/debug/codeagent.exe" if os.name=="nt" else "target/debug/codeagent"))
    parser.add_argument("--evidence",type=Path,required=True)
    parser.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    parser.add_argument("--no-browser",action="store_true")
    args=parser.parse_args()
    drive(args.binary.resolve(),args.evidence.resolve(),args.browser,not args.no_browser)
