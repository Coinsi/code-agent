"""Session browsing, stable history pages, and gated streaming in an isolated home."""
import argparse
from pathlib import Path
import subprocess
import json
import time
import importlib.util
import hashlib
import os
from urllib.parse import urlsplit
from urllib.request import build_opener,ProxyHandler,Request
from urllib.error import HTTPError

spec=importlib.util.spec_from_file_location("latency",Path(__file__).with_name("test-latency.py"))
latency=importlib.util.module_from_spec(spec)
spec.loader.exec_module(latency)
base=latency.base


def check(binary,out,browser):
    out.mkdir(parents=True,exist_ok=False)
    tests=[]
    suite=base.Suite(binary,out,"")
    suite.config()
    cmd=[str(binary),"--home",str(suite.home),"-C",str(suite.workspace)]
    def passed(title):
        tests.append(title)
        print("PASS",title,flush=True)
        with binary.open("rb") as f:sha=hashlib.file_digest(f,"sha256").hexdigest()
        base.write(out/"browsing.json",{"tests":tests,"binary":sha,"service":"loopback Responses only"})
    proc=None
    try:
        tid,size=latency.seed(suite,227,143)
        path,=suite.home.glob("engine/sessions/**/*"+tid+".jsonl")
        before=path.read_bytes()
        original=next(f for f in suite.home.glob("engine/sessions/**/*.jsonl") if b'"bootstrap"' in f.read_bytes())
        real=json.loads(original.read_bytes().splitlines()[0])["payload"]["id"]
        token,=suite.home.glob("engine/workspaces/*/providers/"+real+".json")
        stored=token.read_bytes()
        token.unlink()
        for action in ("resume","fork","compact"):
            args=[action,real]+(["private"] if action!="compact" else [])
            result,req=suite.invoke(*args,"--format","json",steps=[],expect=1)
            assert not req and "provider_unknown" in result,result[:400]
        token.write_text(json.dumps("0"*64),encoding="utf8")
        result,req=suite.invoke("resume",real,"private","--format","json",steps=[],expect=1)
        assert not req and "provider_changed" in result
        token.write_bytes(stored)
        passed("missing and changed endpoint identity blocks resume, branch and compression before any request")
        proc=subprocess.Popen(cmd+["ui","--no-open"],stdout=subprocess.PIPE,stdin=subprocess.DEVNULL)
        url=json.loads(proc.stdout.readline())["url"]
        parts=urlsplit(url)
        assert parts.hostname=="127.0.0.1"
        def api(method,expect=None,**params):
            headers={"Content-Type":"application/json","Authorization":"Bearer "+parts.fragment}
            req=Request(f"http://{parts.netloc}/api",data=json.dumps({"version":1,"method":method,"params":params}).encode(),headers=headers)
            try:
                with build_opener(ProxyHandler({})).open(req,timeout=30) as res:
                    result=json.load(res)
                assert not expect,expect
                return result["result"]
            except HTTPError as e:
                err=e.read().decode("utf8","replace")
                if not expect or expect not in err:raise AssertionError(err[:500]) from None
        def history(**params):
            return api("session.history",id=tid,timeline=True,**params)
        allrows=[row for offset in (0,100,200) for row in api("session.list",offset=offset,limit=100)]
        assert len(allrows)==len({row["id"] for row in allrows})==228
        assert all("path" not in row and row["title"] for row in allrows)
        assert len(api("session.list",query="本地会话",offset=200,limit=100))==27
        assert api("session.list",query="answer 138")[0]["id"]==tid
        api("session.rename",id=real,title="历史缓存检查")
        assert api("session.list",query="历史缓存检查")[0]["id"]==real
        api("session.archive",id=real)
        assert not api("session.list",query=real)
        assert api("session.list",archived=True)[0]["id"]==real
        api("session.restore",id=real)
        assert api("session.list",query=real)[0]["title"]=="历史缓存检查"
        passed("228 startup sessions, unique pages beyond 200, Chinese and full history search, live rename, archive and restore")
        entries=history()["messages"]
        assert len(entries)==286
        for limit in (1,3,64,127):
            page=history(limit=limit)
            tail=page["messages"]
            for _ in range(4 if limit<10 else 50):
                if not page["before"]:break
                page=history(limit=limit,revision=page["revision"],before=page["before"])
                tail=page["messages"]+tail
            assert tail==entries[-len(tail):] and len(tail)==len(entries)-page["before"]
            assert page["revision"]==hashlib.sha256(before).hexdigest()
        assert [m["fork_after"] for m in entries if m["role"]=="assistant"]==list(range(1,144))
        fork=history(limit=8,through_turn=16)
        assert fork["messages"]==entries[24:32] and fork["before"]==24 and fork["total"]==32
        assert fork["revision"]==history(limit=5)["revision"]
        history(expect="invalid_page",limit=10,through_turn=144)
        history(expect="invalid_page",limit=5,through_turn=0)
        history(expect="invalid_page",limit=6,through_turn=5,before=5,revision=fork["revision"])
        passed("reload a fork anchored well before the latest 64 messages, excluding all later turns")
        page=history(limit=64)
        args=cmd+["session","page",tid,"--limit","64"]
        assert json.loads(subprocess.check_output(args,timeout=40))==page
        page2=json.loads(subprocess.check_output(args+["--revision",page["revision"],"--before",str(page["before"])],timeout=40))
        assert page2["messages"]==entries[-128:-64]
        path.write_bytes(before.replace(b"answer 4 completed",b"answer 4 different"))
        history(expect="history_changed",limit=64,before=page["before"],revision=page["revision"])
        history(expect="invalid_page",limit=0)
        history(expect="invalid_page",limit=10,before=22)
        history(expect="invalid_page",limit=10,before=2800,revision=history(limit=10)["revision"])
        path.write_bytes(before)
        passed("chronological pages and absolute fork points, hash conflict detects same-length edit, invalid cursors rejected")
        if browser:
            flag=out/"rendered"
            def release():
                deadline=time.monotonic()+22
                while time.monotonic()<deadline:
                    if flag.is_file():return True
                    time.sleep(.05)
                return False
            suite.model.steps=[base.streamed("先显示这行文字","，然后再结束本轮。",release)]
            q=subprocess.run(["node",str(Path(__file__).with_name("browsing.cjs")),out,browser],input=url,capture_output=True,text=True,
                    encoding="utf8",errors="replace",timeout=150)
            if q.returncode:raise RuntimeError(q.stderr[-1300:].replace(url,"[local]"))
            assert flag.is_file() and not suite.model.steps and path.read_bytes()==before
            passed("phone and desktop pagination, viewport anchoring, reload, expanded search and visible partial stream before release")
        api("shutdown")
        assert proc.wait(timeout=20)==0
    finally:
        if proc and proc.poll() is None:
            proc.terminate()
            proc.wait(20)
        suite.server.shutdown()
        suite.server.server_close()


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    p.add_argument("--no-browser",action="store_true")
    a=p.parse_args()
    check(a.binary.resolve(),a.evidence.resolve(),None if a.no_browser else a.browser)
