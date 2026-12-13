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
    passed = []
    report = {"tests": passed, "binary":hashlib.sha256(Path(binary).read_bytes()).hexdigest(),
              "service": "scripted Responses on loopback", "live_model_calls": 0}
    def status(case):
        passed.append(case)
        print("PASS", case, flush=True)
        write(evidence / "companion.json", report)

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

        def remote(key,method,p=None,expected=200,extra=None):
            headers={"Content-Type":"application/json","Authorization":"Bearer "+key,**(extra or {})}
            req=Request(f"http://{parts.netloc}/companion-api",data=json.dumps({"version":1,"method":method,"params":p or {}}).encode(),headers=headers)
            try:
                with build_opener(ProxyHandler({})).open(req,timeout=20) as res:
                    assert res.status==expected,(method,res.status,expected)
                    return json.load(res)["result"]
            except HTTPError as exc:
                assert exc.code==expected,(method,exc.code,expected)
        def create(tid,**kw):
            req=invoke("remote.create",dict({"id":tid,"name":"进度台","seconds":180},**kw))
            invite=urlsplit(req["url"])
            assert invite.path=="/companion" and invite.netloc==parts.netloc and not invite.query and len(invite.fragment)==64
            return req["id"],invite.fragment
        marker="private project content"
        fixture.model.steps=[("read_file",{"path":"calc.py"}),"完成计算逻辑的初步审查。"]
        task=invoke("run.start",{"prompt":"检查计算逻辑的边界条件"})
        end=poll(task)
        assert end["result"]["status"]=="completed"
        tid=end["thread_id"]
        fixture.model.steps=[marker]
        other=poll(invoke("run.start",{"prompt":"另一个会话"}))["thread_id"]
        assert tid!=other
        invoke("remote.create",{"id":tid,"name":"x","seconds":0},error=422)
        invoke("remote.create",{"id":str(uuid.uuid4()),"name":"x","seconds":180},error=422)
        gid,code=create(tid)
        remote(parts.fragment,"events",expected=403)
        remote(code,"events",expected=403)
        remote(code,"exchange",expected=403,extra={"Origin":"http://example.invalid"})
        remote(code,"exchange",expected=403,extra={"Host":"example.invalid"})
        remote(code,"exchange",expected=403,extra={"Sec-Fetch-Site":"cross-site"})
        token=remote(code,"exchange")["access"]
        assert token!=code and len(token)==64
        remote(code,"exchange",expected=403)
        remote(token,"exchange",expected=403)
        for method in ("state","run.start","run.answer","shutdown","session.history"):
            invoke(method,extra={"Authorization":"Bearer "+token},error=403)
        assert len(invoke("remote.list",{"id":tid}))==1 and invoke("remote.list",{"id":other})==[]
        assert code not in str(invoke("remote.list",{"id":tid})) and token not in str(invoke("remote.list",{"id":tid}))
        status("single exchange, role separation, host/origin and fetch-site restrictions")
        v=remote(token,"events")
        assert v["turn"]==None and v["events"][-1]["status"]=="completed" and any(e.get("tool")=="read_file" for e in v["events"])
        for value in (tid,marker,other,"calc.py","sum(items)","初步审查","检查计算","sha256","input_tokens","call_id","home",token,code):
            assert value not in str(v)
        for method in ("run.answer","cancel","steer","state","run.start","shutdown"):
            remote(token,method,{"turn":str(uuid.uuid4()),"request_id":str(uuid.uuid4())},409)
        remote(token,"events",{"id":other},409)
        remote(token,"events",{"after":v["latest"]+1},409)
        assert not remote(token,"events",{"after":v["cursor"]})["events"]
        status("read-only projection, no prompt, path, output, cross-thread or approval access")
        _,short=create(tid,seconds=5)
        limited=remote(short,"exchange")["access"]
        release=threading.Event()
        def held(req,rid):
            release.wait(25)
            item={"type":"message","role":"assistant","id":rid+"-message","content":[{"type":"output_text","text":"继续执行"}]}
            return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),base.protocol.event("response.output_item.done",item=item),base.protocol.completed(rid)])
        fixture.model.steps=[held,"已按补充要求处理"]
        _,pair=create(tid,cancel=True,steer=True)
        supervisor=remote(pair,"exchange")["access"]
        task=invoke("run.start",{"session":tid,"prompt":"继续核对"})
        attempt=poll(task,"turn_id")
        try:
            current=remote(supervisor,"events",{"after":v["cursor"]})
            assert current["turn"]==attempt["turn_id"] and current["can_steer"],current
            stale={"turn":"stale","request_id":str(uuid.uuid4())}
            remote(supervisor,"cancel",stale,409)
            cmd={"turn":current["turn"],"request_id":str(uuid.uuid4()),"prompt":"优先核对异常输入"}
            remote(token,"steer",cmd,409)
            remote(supervisor,"steer",dict(cmd,id=other),409)
            assert remote(supervisor,"steer",cmd)["status"]=="queued"
            deadline=time.monotonic()+8
            while time.monotonic()<deadline:
                feed=remote(token,"events",{"after":v["cursor"]})
                if any(e["kind"]=="control" and e.get("accepted") for e in feed["events"]):break
                time.sleep(.1)
            else:raise AssertionError("steer not received")
            remote(supervisor,"steer",cmd,409)
            assert cmd["prompt"] not in str(feed)
        finally:release.set()
        assert poll(task)["result"]["status"]=="completed"
        status("live turn identity, correct steering with no duplicates, incremental catch-up")
        source=(project/"calc.py").read_bytes()
        fixture.model.steps=[("edit_file",{"operation":"replace","path":"calc.py","text":"x=42","expected_sha256":hashlib.sha256(source).hexdigest()})]
        task=invoke("run.start",{"session":tid,"prompt":"尝试修改，等待本地确认"})
        pending=poll(task,"pending")
        try:
            remote(supervisor,"cancel",{"turn":current["turn"],"request_id":str(uuid.uuid4())},409)
            remote(supervisor,"run.answer",{"id":task["id"],"request_id":pending["pending"]["id"],"answer":"yes"},409)
            assert remote(supervisor,"cancel",{"turn":pending["turn_id"],"request_id":str(uuid.uuid4())})["status"]=="queued"
            assert poll(task)["result"]["status"]=="cancelled"
        finally: 
            if not invoke("run.events",{"id":task["id"]})["result"]:invoke("run.cancel",{"id":task["id"]})
        assert (project/"calc.py").read_bytes()==source
        assert invoke("remote.revoke",{"id":gid})
        remote(token,"events",expected=403)
        remote(supervisor,"disconnect")
        remote(supervisor,"events",expected=403)
        time.sleep(5.1)
        remote(limited,"events",expected=403)
        assert invoke("remote.list",{"id":tid})==[]
        status("pending edit cancelled without approval, paired expiration, disconnect and owner revocation")
        fixture.model.steps=[("read_file",{"path":"calc.py"}),"本轮完成"]
        done=poll(invoke("run.start",{"session":tid,"prompt":"复查边界条件"}))
        assert done["result"]["status"]=="completed"
        if gui:
            out=subprocess.run(["node",str(Path(__file__).with_name("companion.cjs")),str(evidence),str(browser)],input=info["url"],text=True,capture_output=True,encoding="utf-8",errors="replace",timeout=130,env=env)
            if out.returncode:
                import re
                raise RuntimeError(re.sub(r"[a-f0-9]{64}","[private]",out.stderr[-1000:]))
            status("two Chromium contexts, mobile replay, offline reconnect, reload without fragment and visible revocation")
    except Exception as exc:
        report["failure"]=str(exc)
        traceback.print_exc()
        raise
    finally:
        report["model_requests"]=len(fixture.model.requests)
        write(evidence/"companion.json",report)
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
