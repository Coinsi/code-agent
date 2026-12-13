"""Local HTTP contracts for fetch, search, policy, cancellation and source receipts."""
import argparse
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import threading
import time
from urllib.parse import parse_qs, urlsplit
from urllib.request import ProxyHandler, Request, build_opener

HERE=Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location("base",HERE/"test-mainstream.py")
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)


def exercise(binary,out,browser=None):
    out.mkdir(parents=True,exist_ok=False)
    suite=base.Suite(binary,out,"")
    cases=[]
    report={"tests":cases,"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"hosted_calls":0}
    def passed(case):
        cases.append(case)
        base.write(out/"web.json",report)
        print("PASS",case,flush=True)
    seen=[]
    waiting=threading.Event()
    proceed=threading.Event()
    class Server(BaseHTTPRequestHandler):
        def log_message(self,*args):
            pass
        def do_GET(self):
            what=urlsplit(self.path)
            p=what.path
            seen.append((p,self.server.server_port,parse_qs(what.query)))
            assert not any(self.headers.get(k) for k in ("Authorization","Cookie","Referer"))
            def redirect(to,status=302):
                self.send_response(status)
                self.send_header("Location",to)
                self.send_header("Set-Cookie","session=test-only")
                self.end_headers()
            mime="text/plain"
            content="公开说明\nuntrusted-data\n\u001b\u202e".encode()
            if p=="/jump":return redirect("/two#intro")
            if p=="/two":return redirect("document",307)
            if p=="/cross":return redirect(secondary+"/must-not-follow")
            if p=="/loop":return redirect("/loop#x")
            if p=="/stale":
                waiting.set()
                assert proceed.wait(40)
                return redirect("/must-not-follow")
            if p=="/slow":
                waiting.set()
                proceed.wait(40)
            if p.startswith("/go/"):return redirect("/go/"+str(int(p.split("/")[-1])+1))
            if p.startswith("/delay/"):
                time.sleep(.32)
                return redirect("/delay/"+str(int(p.split("/")[-1])+1))
            if p=="/no":return self.send_error(502)
            if p=="/search":
                mime="application/json; charset=utf-8"
                assert set(parse_qs(what.query))=={"q","format"}
                content=json.dumps({"results":[
                    {"url":"file:///tmp/private","title":"refuse"},
                    {"url":primary+"/internal?access_token=untrusted-credential","title":"refuse"},
                    {"url":primary+"/jump#section","title":"参考资料 \u202e示例","content":"可信度由读者判断"},
                    {"url":primary+"/jump#section","title":"duplicate"},
                    {"url":primary+"/next","title":"<img src=x onerror=throw(1)>","content":"A"*2200}
                ]},ensure_ascii=False).encode()
            if p=="/wide":content=("a"+"你"*16384).encode()
            if p=="/huge":content=b"Z"*2049
            if p=="/opaque":mime="image/png"
            if p=="/encoding":content=b"\xff\xfe"
            if p=="/stream":content=b"S"*8192
            try:
                self.send_response(200)
                self.send_header("Content-Type",mime)
                if p!="/stream":self.send_header("Content-Length",str(len(content)))
                self.end_headers()
                self.wfile.write(content)
            except (ConnectionError,OSError):
                pass

    servers=[ThreadingHTTPServer(("127.0.0.1",0),Server) for _ in range(2)]
    primary,secondary=(f"http://127.0.0.1:{s.server_port}" for s in servers)
    for s in servers:
        threading.Thread(target=s.serve_forever,daemon=True).start()
    config=suite.home/"config.toml"
    def setup(extra=""):
        suite.config("web=true")
        with config.open("a",encoding="utf8") as stream:
            stream.write(f'[web]\nsearch_url="{primary}/search"\nallowed_origins=["{primary}","{secondary}"]\n'+extra)
    def calls(*entries):
        steps=[("web_fetch",{"url":primary+v}) if isinstance(v,str) else v for v in entries]
        raw,requests=suite.invoke("exec","Check public sources","--format","ndjson",steps=steps+["WEBCHECK"])
        events=[json.loads(row) for row in raw.splitlines()]
        assert events[-1]["data"]["status"]=="completed"
        data=[x["data"] for x in events if x["kind"]=="tool.completed"]
        assert len(data)==len(entries)
        return events[-1]["thread_id"],data,requests
    def check(*entries):
        _,data,_=calls(*(key for key,_ in entries))
        assert [r["web"]["error"] for r in data]==[v for k,v in entries],[(v.get("web"),v["output"][:120]) for v in data]
        assert all(not v["success"] for v in data)
        return data
    fetch=("web_search",{"query":"示例 桌面"})
    proc=None
    try:
        setup()
        tid,data,requests=calls(fetch,"/jump")
        search,page=data
        index=json.loads(search["output"])
        assert index["source"]==primary+"/search" and index["untrusted"] and len(index["results"])==2
        assert seen[0][2]=={"q":["示例 桌面"],"format":["json"]}
        assert index["results"][0]["url"]==primary+"/jump#section" and len(index["results"][1]["snippet"])==1000
        assert search["citations"][0]["title"]=="参考资料 示例"
        assert page["citations"]==[{"url":primary+"/document"}]
        assert [r["status"] for r in page["web"]["hops"]]==[302,307,200]
        assert page["web"]["timeout_ms"]==12000 and page["web"]["max_bytes"]==524288
        assert json.loads(page["output"])["content"]=="公开说明\nuntrusted-data\n"
        assert "untrusted-data" not in requests[-1].get("instructions","")
        assert "untrusted-data" not in json.dumps([i for i in requests[-1]["input"] if i.get("role") in ("system","developer")])
        passed("bounded UTF-8 results, query encoding, deduplication, exact sources, no cookies, auth or tool-to-system promotion")
        trace=suite.invoke("trace",tid)[0]
        assert all(v not in trace for v in ("untrusted-data","示例",primary,"<img","untrusted-credential"))
        receipt=[v["data"]["web"] for v in json.loads(trace)["events"] if v["kind"]=="tool.completed"]
        assert receipt==[search["web"],page["web"]]
        assert receipt[-1]["source_sha256"]==hashlib.sha256((primary+"/document").encode()).hexdigest()
        passed("per-hop status, limits and hashed citations are durable without URLs, query or content in trace")
        data=check(("/cross","web_origin_denied"),("/loop","web_redirect_loop"),("/go/1","web_redirect_limit"),
            ("/no","web_http_error"),("/opaque","web_content_type"),("/encoding","web_encoding"))
        assert len(data[2]["web"]["hops"])==5 and data[3]["web"]["hops"][0]["status"]==502
        assert all(p!="/must-not-follow" and port==servers[0].server_port for p,port,_ in seen)
        passed("cross-origin redirect blocked even when both allowed, fragment loop, hop limit, status and encoding")
        _,data,requests=calls("/wide")
        assert data[0]["web"]["truncated"]
        responses=[base.protocol.text_output(i["output"]) for i in requests[-1]["input"] if i.get("type")=="function_call_output"]
        assert json.loads(responses[-1])["truncated"] and len(json.loads(responses[-1])["content"].encode())<=32768
        setup("max_bytes=2048\n")
        data=check(("/huge","web_body_too_large"),("/stream","web_body_too_large"))
        assert data[0]["web"]["bytes_received"]==0 and data[1]["web"]["bytes_received"]>2048
        passed("declared and streamed body budgets, UTF-8 output limit with truncation notice")
        setup("timeout_ms=700\n")
        data=check(("/delay/1","web_timeout"))
        assert 1<=len(data[0]["web"]["hops"])<5 and data[0]["elapsed_ms"]<3500
        passed("one wall-clock budget across multiple redirects")
        setup()
        saved=config.read_bytes()
        for bad in ("timeout_ms=0","max_bytes=524289","max_bytes=1023","timeout_ms=60001"):
            setup(bad+"\n")
            code=suite.invoke("config","check",expect=1)[0]
            assert "web" in code.lower(),code[:120]
        for url in (primary+"/private",primary+"/../",primary+"?x=2","http://sensor:password@127.0.0.1","not-a-url"):
            config.write_bytes(saved.replace(("["+json.dumps(primary)).encode(),("["+json.dumps(url)).encode()))
            code=suite.invoke("config","check",expect=1)[0]
            assert "web" in code.lower()
        passed("configuration rejects out-of-range budgets and non-origin addresses")
        setup("timeout_ms=30000\n")
        proc=subprocess.Popen([binary,"--home",suite.home,"-C",suite.workspace,"ui","--no-open"],
            stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        address=json.loads(proc.stdout.readline())["url"]
        parts=urlsplit(address)
        def api(method,**p):
            headers={"Content-Type":"application/json","Authorization":"Bearer "+parts.fragment}
            req=Request("http://"+parts.netloc+"/api",data=json.dumps({"version":1,"method":method,"params":p}).encode(),headers=headers)
            with build_opener(ProxyHandler({})).open(req,timeout=30) as r:
                return json.load(r)["result"]
        def poll(tid):
            deadline=time.monotonic()+25
            while time.monotonic()<deadline:
                data=api("run.events",id=tid)
                if data["result"]:return data
                time.sleep(.08)
            raise AssertionError("no terminal response")
        suite.model.steps=[("web_fetch",{"url":primary+"/slow"})]
        task=api("run.start",prompt="Check slow source")
        assert waiting.wait(40)
        try:
            api("run.cancel",id=task["id"])
            end=poll(task["id"])
            assert end["result"]["status"]=="cancelled"
        finally:proceed.set()
        passed("owner cancels in-flight response without waiting for the remote deadline")
        proceed.clear()
        waiting.clear()
        suite.model.steps=[("web_fetch",{"url":primary+"/stale"}),"RECHECK"]
        task=api("run.start",prompt="Can I follow this redirect?")
        assert waiting.wait(40)
        setup("timeout_ms=12000\n")
        proceed.set()
        end=poll(task["id"])
        assert not any(p=="/must-not-follow" for p,_,_ in seen)
        assert any(e["kind"]=="tool.completed" and e["data"]["web"]["error"]=="approval_expired" for e in end["events"])
        passed("changed authority between two HTTP hops prevents a second transmission")
        if browser:
            suite.model.steps=[fetch,("web_fetch",{"url":primary+"/jump"}),"已核对两处来源。"]
            q=subprocess.run(["node",HERE/"web.cjs",out,browser],input=address,capture_output=True,text=True,
                    encoding="utf8",errors="replace",timeout=175)
            if q.returncode:
                raise RuntimeError(q.stderr[-1300:].replace(address,"[local]"))
            assert not suite.model.steps
            values=api("state")["web"]
            assert values["max_bytes"]==49152 and values["timeout_ms"]==9000 and values["allowed_origins"]==[primary]
            passed("desktop and mobile settings persist, source URLs stay inert, redirects visible in Chromium")
        api("shutdown")
        assert proc.wait(30)==0
    finally:
        proceed.set()
        if proc and proc.poll() is None:
            proc.kill();proc.wait()
        for s in servers+[suite.server]:
            s.shutdown();s.server_close()


if __name__=="__main__":
    cli=argparse.ArgumentParser()
    cli.add_argument("--binary",type=Path,required=True)
    cli.add_argument("--evidence",type=Path,required=True)
    cli.add_argument("--browser",type=Path)
    a=cli.parse_args()
    exercise(a.binary.resolve(),a.evidence.resolve(),a.browser)
