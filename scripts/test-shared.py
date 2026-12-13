"""One desktop, two loopback clients, one approval, no hosted traffic."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import socket
import subprocess
import time
from urllib.parse import urlsplit
from urllib.request import Request, build_opener, ProxyHandler
from urllib.error import HTTPError

HERE=Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location("fixture",HERE/"test-mainstream.py")
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)


def exercise(args):
    binary=args.binary.resolve()
    evidence=args.evidence.resolve()
    evidence.mkdir(exist_ok=False,parents=True)
    s=base.Suite(binary,evidence,"")
    s.config("patch=true","workspace_write",strict=True)
    cmd=[str(binary),"--home",str(s.home),"-C",str(s.workspace),"desktop","--web-link",
         "--close-after-ms","42000" if args.browser else "18500"]
    checks=[]
    with binary.open("rb") as f:
        report={"schema":1,"binary":hashlib.file_digest(f,"sha256").hexdigest(),"platform":os.name,
                "service":"fixture on loopback","status":"running","tests":checks}
    def passed(title):
        checks.append(title)
        print("PASS",title,flush=True)
        base.write(evidence/"shared.json",report)
    def call(method,params=None,error=0,authorization=None):
        payload=json.dumps({"version":1,"method":method,"params":params or {}}).encode()
        headers={"Content-Type":"application/json","Authorization":"Bearer "+(authorization or parts.fragment)}
        try:
            with build_opener(ProxyHandler({})).open(Request(endpoint,data=payload,headers=headers),timeout=35) as r:
                result=json.load(r)
                assert error==0,method
                return result["result"]
        except HTTPError as e:
            if e.code!=error:raise RuntimeError(method,e.code,e.read()[-360:]) from None
    def poll(key):
        deadline=time.monotonic()+80
        while time.monotonic()<deadline:
            page=call("run.events",{"id":run["id"]})
            if page.get(key):
                return page
            assert not page.get("result"),page["result"].get("status")
            time.sleep(.1)
        raise AssertionError("timed out waiting for "+key)
    def snapshot(name):
        if args.virtual:
            # Restricted to the private Xvfb display supplied to this test.
            assert os.environ.get("CODEAGENT_ISOLATED_XVFB")=="1"
            time.sleep(1.1)
            subprocess.run(["import","-window","root",evidence/(name+".png")],check=True,timeout=10)
    def check_disconnected():
        for _ in range(70):
            try:
                with socket.create_connection(("127.0.0.1",parts.port),timeout=.4):pass
            except OSError:
                return
            time.sleep(.08)
        raise AssertionError("web bridge remained reachable")

    proc=None
    try:
        with (evidence/"runtime.stderr").open("wb") as log:
            proc=subprocess.Popen(cmd,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=log)
        info=json.loads(proc.stdout.readline())
        assert info["owner"]=="desktop" and info["scope"]=="loopback"
        parts=urlsplit(info["url"])
        assert parts.hostname=="127.0.0.1" and len(parts.fragment)==64
        endpoint=f"http://{parts.netloc}/api"
        assert call("state")["desktop_owner"] is True
        call("state",authorization="expired",error=403)
        call("desktop.show",{"run":"incorrect"},error=400)
        passed("desktop listener on loopback with a fresh owner token, invalid focus and bearer refused")

        original=(s.workspace/"calc.py").read_bytes()
        proposal=("edit_file",{"operation":"replace","path":"calc.py","expected_sha256":hashlib.sha256(original).hexdigest(),"text":"marker_alpha = 42\n"})
        s.model.steps=[proposal,"修改已确认 · SHARED_42"]
        run=call("run.start",{"prompt":"调整 calc.py 的标记数值，保留其他内容。"})
        page=poll("pending")
        tid=page["thread_id"]
        answer={"id":run["id"],"request_id":page["pending"]["id"],"answer":"yes"}
        assert page["pending"]["kind"]=="approval" and len(s.model.requests)==1
        assert original==(s.workspace/"calc.py").read_bytes()
        assert call("desktop.show",{"thread":tid,"run":run["id"]})
        passed("initial run and one outstanding approval shared by the owner")
        snapshot("proposal")
        if args.browser:
            browser=subprocess.run(["node",HERE/"shared.cjs",evidence,args.browser],capture_output=True,text=True,
                encoding="utf8",input=json.dumps({"link":info["url"],"thread":tid,"run":run["id"]}),timeout=55)
            if browser.returncode:
                raise AssertionError((browser.stderr+browser.stdout).replace(parts.fragment,"[private]")[-900:])
            assert "PASS" in browser.stdout
            passed("two separate browser contexts show the same approval and observe one decision")
        else:
            call("run.answer",answer)
        final=poll("result")
        assert final["result"]["status"]=="completed" and "SHARED_42" in final["result"]["message"]
        call("run.answer",answer,error=422)
        assert len(s.model.requests)==2 and not s.model.steps
        assert (s.workspace/"calc.py").read_text()=="marker_alpha = 42\n"
        assert sum(e["kind"]=="approval.resolved" for e in final["events"])==1
        snapshot("complete")
        passed("exactly one resolution and one file mutation, replay rejected")
        assert call("shutdown") is True
        check_disconnected()
        assert proc.poll() is None, "listener shutdown killed the desktop"
        snapshot("disconnected")
        passed("listener shutdown leaves desktop alive")
        assert proc.wait(timeout=95)==0
        check_disconnected()
        assert "SHARED_42" in s.invoke("session","timeline",tid)[0]
        assert parts.fragment not in (evidence/"runtime.stderr").read_text("utf8")
        report["status"]="passed"
        passed("native window exits, resumed transcript includes the result, access token absent from logs")
    finally:
        if proc is not None:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=25)
            proc.stdout.close()
        s.server.shutdown()
        s.server.server_close()


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path)
    p.add_argument("--virtual",action="store_true")
    exercise(p.parse_args())
