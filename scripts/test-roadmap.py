"""Offline integration contracts for the 50-item roadmap tranche. All endpoints bind loopback."""
import argparse
import base64
import contextlib
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import queue
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib import error, request

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent


def module(name, file):
    spec=importlib.util.spec_from_file_location(name,HERE/file)
    obj=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(obj)
    return obj


base=module("mainstream","test-mainstream.py")
protocol=base.protocol
sha=lambda b: hashlib.sha256(b).hexdigest()
write=base.write


class RpcHTTP(BaseHTTPRequestHandler):
    def log_message(self,*args):
        pass

    def reply(self,status=200,data=b"",mime="application/json",session=None):
        self.send_response(status)
        self.send_header("Content-Type",mime)
        if session:
            self.send_header("mcp-session-id",session)
        self.send_header("Content-Length",str(len(data)))
        self.end_headers()
        with contextlib.suppress(ConnectionError):
            self.wfile.write(data)

    def do_DELETE(self):
        self.server.log.append(("DELETE",self.headers.get("mcp-session-id")))
        self.reply(204)

    def do_GET(self):
        if self.headers.get("Authorization")!="Bearer fixture-mcp-only":
            self.reply(401)
            return
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream")
        self.end_headers()
        endpoint=self.server.legacy_target if self.path=="/other-legacy" else "/legacy-send"
        self.wfile.write(("event: endpoint\r\ndata: "+endpoint+"\r\n\r\n").encode())
        self.wfile.flush()
        if self.path=="/other-legacy":
            return
        while True:
            frame=self.server.events.get(timeout=15)
            if frame is None:
                break
            self.wfile.write(b"event: message\r\ndata: "+frame+b"\r\n\r\n")
            self.wfile.flush()

    def do_POST(self):
        doc=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path=="/chat/completions":
            self.server.models.append(doc["model"])
            status=self.server.status.pop(0) if self.server.status else 200
            msg={"id":"fallback-response","choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"fallback-ok"}}],
                 "usage":{"prompt_tokens":3,"completion_tokens":1,"total_tokens":4}}
            self.reply(status,json.dumps(msg if status==200 else {"error":{"message":"fixture error"}}).encode())
            return
        method=doc["method"]
        self.server.log.append((method,self.headers.get("mcp-session-id")))
        if self.headers.get("authorization")!="Bearer fixture-mcp-only":
            self.reply(401)
            return
        modern=self.path=="/modern"
        legacy=self.path=="/legacy-send"
        caps={"tools":{},"resources":{},"prompts":{}}
        if modern:
            caps["extensions"]={"io.modelcontextprotocol/tasks":{}}
            assert self.headers.get("mcp-method")==method
            assert self.headers.get("mcp-protocol-version")==doc["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"]=="2026-07-28"
            assert type(doc["params"]["_meta"]["io.modelcontextprotocol/clientCapabilities"]) is dict
            if method=="resources/read":
                uri=doc["params"]["uri"]
                encoded="=?base64?"+base64.b64encode(uri.encode()).decode()+"?="
                assert self.headers.get("mcp-name")==encoded
            if method in ("prompts/get","tools/call"):assert self.headers.get("mcp-name")==doc["params"]["name"]
            if method.startswith("tasks/"):
                assert doc["params"]["_meta"]["io.modelcontextprotocol/clientCapabilities"]["extensions"]["io.modelcontextprotocol/tasks"]=={}
        params=doc.get("params",{})
        if method.startswith("notifications/"):
            self.reply(202)
            return
        if self.path=="/legacy" or (self.path=="/http" and method!="initialize" and self.headers.get("mcp-session-id")!="session-fixture"):
            self.reply(409)
            return
        answers={"initialize":{"protocolVersion":params.get("protocolVersion"),"capabilities":caps,"serverInfo":{"name":"fixture","version":"1"}},
                 "server/discover":{"supportedVersions":["2026-07-28"],"capabilities":caps,"resultType":"complete"},
                 "tools/list":{"tools":[{"name":"echo"}]},"resources/list":{"resources":[{"name":"notes","uri":"fixture://notes"}]},
                 "resources/templates/list":{"resourceTemplates":[{"uriTemplate":"fixture://{id}"}]},
                 "resources/read":{"contents":[{"text":"fixture resource","uri":params.get("uri")}]},
                 "prompts/list":{"prompts":[{"name":"describe"}]},
                 "prompts/get":{"messages":[{"role":"user","content":{"type":"text","text":str(params.get("arguments"))}}]},
                 "tools/call":{"content":[{"type":"text","text":"进度完成"}]},"tasks/get":{"taskId":"sample","status":"completed"},"ping":{}}
        if modern:
            answers[method]["resultType"]="complete"
        result={"jsonrpc":"2.0","id":doc["id"],"result":answers[method]}
        payload=json.dumps(result,ensure_ascii=False).encode()
        if legacy:
            self.server.events.put(payload)
            self.reply(202)
        elif method=="tools/call":
            if params.get("arguments",{}).get("slow"):
                time.sleep(2)
            progress=json.dumps({"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":"codeagent-2","progress":1}}).encode()
            self.reply(data=b"data: "+progress+b"\r\n\r\ndata: "+payload+b"\r\n\r\n",mime="text/event-stream")
        else:
            self.reply(data=payload,session="session-fixture" if method=="initialize" else None)


class Suite(base.Suite):
    def __init__(self,binary,evidence,image,turns):
        super().__init__(binary,evidence,image)
        self.turns=turns
        self.http=ThreadingHTTPServer(("127.0.0.1",0),RpcHTTP)
        self.http.log=[]
        self.http.models=[]
        self.http.status=[]
        self.http.events=queue.Queue()
        threading.Thread(target=self.http.serve_forever,daemon=True).start()
        self.endpoint=f"http://127.0.0.1:{self.http.server_port}"
        self.scripts={}
        self.shared_env={**os.environ,"ROADMAP_MCP_TOKEN":"fixture-mcp-only","ROADMAP_CONTROL_TOKEN":"offline-control-fixture-32-bytes"}
        self.case_rows=[]

    def write_file(self,name,data):
        path=self.workspace/name
        path.parent.mkdir(exist_ok=True,parents=True)
        path.write_text(data,encoding="utf8")
        return path

    def cmd(self,*args,stdin=None,valid=True,steps=None,cwd=None,raw=False):
        if steps is not None:
            self.model.steps=list(steps)
        self.number+=1
        command=[self.binary,"--home",self.home,"-C",cwd or self.workspace,*args]
        t=time.perf_counter()
        p=subprocess.run(command,input=stdin.encode() if stdin else b"",capture_output=True,timeout=100,env=self.shared_env)
        out=p.stdout.decode("utf8","replace");err=p.stderr.decode("utf8","replace")
        write(self.evidence/f"command-{self.number:03}.json",{"args":list(args),"exit":p.returncode,"seconds":round(time.perf_counter()-t,3),
              "stdout":out[:24000] if not raw else {"bytes":len(p.stdout),"sha256":sha(p.stdout)},"stderr":err[-5000:]})
        if valid:
            assert p.returncode==0,(args,p.returncode,out[-1100:],err[-600:])
        else:
            assert p.returncode!=0,(args,"unexpected success",out[-1000:])
            return err+out
        if raw:
            return p.stdout
        return json.loads(out) if out.strip() else None

    def enabled(self,extra=""):
        self.config("exec=true\npatch=true\nplugins=true"+("\n"+extra if extra else ""),"workspace_write")

    def files(self):
        self.enabled()
        item=self.cmd("edit","create","notes.txt","--text","第一行\nsecond\n")
        old=item["files"][0]["after"]["sha256"]
        assert old==sha((self.workspace/"notes.txt").read_bytes())
        inspected=self.cmd("checkpoint",item["id"])
        assert inspected["current"]==["after"] and "+second" in inspected["diff"][0]["unified"]
        item=self.cmd("edit","rename","notes.txt","--expected-sha256",old,"--destination","renamed.txt")
        (self.workspace/"renamed.txt").write_text("later",encoding="utf8")
        assert "edit_conflict" in self.cmd("rewind",item["id"],valid=False)
        assert (self.workspace/"renamed.txt").read_text()=="later"
        (self.workspace/"renamed.txt").write_bytes("第一行\nsecond\n".encode())
        assert self.cmd("rewind",item["id"])["status"]=="undone"
        change=self.cmd("edit","delete","notes.txt","--expected-sha256",old)
        assert not (self.workspace/"notes.txt").exists()
        self.cmd("rewind",change["id"])
        assert self.cmd("artifact","put","notes.txt")["sha256"]==old
        assert sha(self.cmd("artifact","get",old,raw=True))==old
        # Recreate a process dying after the first side of a two-file rename.
        step=self.cmd("edit","rename","notes.txt","--expected-sha256",old,"--destination","half.txt")
        journal=next(self.home.rglob(step["id"]+".json"))
        step["status"]="pending"
        write(journal,step)
        shutil.copyfile(self.workspace/"half.txt",self.workspace/"notes.txt")
        assert self.cmd("checkpoint",step["id"])["current"]==["after","before"]
        self.cmd("rewind",step["id"])
        assert not (self.workspace/"half.txt").exists() and (self.workspace/"notes.txt").exists()
        self.config("patch=true","workspace_write")
        out=self.cmd("exec","edit task","--format","json",steps=[("edit_file",{"operation":"create","path":"model-edited.txt","text":"model edit"}),"edit done"])
        assert out["tool_calls"]==1 and (self.workspace/"model-edited.txt").read_text()=="model edit"
        self.config()
        assert "policy_denied" in self.cmd("edit","delete","notes.txt","--expected-sha256",old,valid=False)

    def sessions_plus(self):
        self.config()
        t=self.cmd("exec","user password=fixture-only","--format","json",steps=["state reply"])["thread_id"]
        self.cmd("session","rename",t,"--text","采购预算")
        assert self.cmd("session","search","--text","state reply")[0]["id"]==t
        assert self.cmd("session","search","--text","采购")[0]["id"]==t
        bundle=self.cmd("session","export",t)
        assert "fixture-only" not in json.dumps(bundle) and "[redacted]" in json.dumps(bundle)
        assert len(bundle["messages"])==2
        write(self.workspace/"exchange.json",bundle)
        assert self.cmd("session","import-preview","exchange.json")["messages"]==len(bundle["messages"])
        backup=self.cmd("backup")["backup"]
        self.cmd("session","archive",t)
        assert all(s["id"]!=t for s in self.cmd("sessions"))
        assert self.cmd("session","search","--archived","--text","采购")[0]["id"]==t
        another=self.cmd("exec","another topic","--format","json",steps=["second conversation"])["thread_id"]
        assert self.cmd("resume","last","check selected session","--format","json",steps=["still second"])["thread_id"]==another
        self.cmd("backup","--restore",backup)
        assert self.cmd("session","search","--text","采购")[0]["id"]==t
        self.cmd("session","archive",t);self.cmd("session","restore",t)
        pages=[self.cmd("session","search","--offset",str(i),"--limit","1")[0]["id"] for i in [0,1]]
        assert len(set(pages))==2
        bundle["schema_version"]=41
        write(self.workspace/"exchange.json",bundle)
        assert "unsupported" in self.cmd("session","import-preview","exchange.json",valid=False)
        assert self.cmd("usage")["samples"] and self.cmd("usage")["cost"] is None
        events=self.cmd("audit")
        assert events["schema_version"]==1 and all(set(v)=={"event","timestamp","thread_id"} for v in events["events"])

    def budget_model(self):
        self.config()
        state=self.cmd("exec","inspect","--max-tool-calls","0","--format","json",steps=[("read_file",{"path":"calc.py"})],valid=False)
        assert "tool_budget_exceeded" in state
        def counted(req,rid):
            done=protocol.completed(rid)
            done["response"]["usage"].update(input_tokens=14,output_tokens=3,total_tokens=17)
            return protocol.sse([protocol.event("response.created",response={"id":rid}),done])
        assert "token_budget_exceeded" in self.cmd("exec","count","--max-tokens","5","--format","json",steps=[counted],valid=False)
        self.cmd("model","plan","role-test")
        self.cmd("plan","choose role","--format","json",steps=["approved"])
        assert self.model.requests[-1]["model"]=="role-test"
        cfg=self.home/"config.toml"
        cfg.write_text(cfg.read_text().replace(f"http://127.0.0.1:{self.port}/v1",self.endpoint).replace("[provider]","[provider]\nprotocol=\"chat_completions\""),encoding="utf8")
        self.cmd("model","fallback","backup-model")
        self.http.status=[503,200]
        events=[json.loads(line) for line in self.cmd("exec","try fallback","--format","ndjson",raw=True).splitlines()]
        assert events[-1]["data"]["message"]=="fallback-ok" and any(r["kind"]=="provider.model_fallback" and r["data"]["to"]=="backup-model" for r in events)
        assert self.http.models[-2:]==["gpt-5.1-codex","backup-model"]
        before=len(self.http.models);self.http.status=[401]
        denied=self.cmd("exec","bad key","--format","json",valid=False)
        assert len(self.http.models)==before+1 and ("401" in denied or "provider_authentication" in denied)
        self.config()
        self.cmd("model","fallback","same-endpoint-spare")
        self.cmd("model","plan","gpt-5.1-codex")

    def control_live(self):
        self.enabled()
        waiting=threading.Event(); release=threading.Event()
        def delayed(req,rid):
            waiting.set();release.wait(10)
            return protocol.sse([protocol.event("response.created",response={"id":rid}),protocol.completed(rid)])
        self.model.steps=[delayed]
        p=subprocess.Popen([self.binary,"--home",self.home,"-C",self.workspace,"exec","wait","--format","ndjson"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=self.shared_env)
        rows=[];steered=threading.Event()
        def consume():
            for line in p.stdout:
                row=json.loads(line);rows.append(row)
                if row["kind"]=="control.received" and row["data"].get("action")=="steer":
                    steered.set()
        reader=threading.Thread(target=consume);reader.start()
        try:
            assert waiting.wait(12)
            active=next(r for r in self.cmd("control","list") if r["active"] and r["turn"])
            assert "workspace_busy" in self.cmd("edit","create","conflict.txt","--text","nothing",valid=False)
            assert self.cmd("control","steer",active["thread_id"],"please examine calc.py")["status"]=="queued"
            assert steered.wait(5),[r["kind"] for r in rows]
            assert self.cmd("control","cancel",active["thread_id"])["status"]=="queued"
            p.wait(timeout=14);reader.join(4)
            write(self.evidence/"control-events.json",rows)
            accepted={r["data"]["action"] for r in rows if r["kind"]=="control.received" and r["data"]["accepted"]}
            assert accepted=={"steer","cancel"} and rows[-1]["data"]["status"]=="cancelled"
            assert "offline" in self.cmd("control","cancel",active["thread_id"],valid=False)
        finally:
            release.set()
            if p.poll() is None:p.kill();p.wait()
            reader.join(4)
        assert not (self.workspace/"conflict.txt").exists()
        waiting.clear();release.clear();self.model.steps=[delayed]
        child=subprocess.Popen([self.binary,"--home",self.home,"-C",self.workspace,"exec","simulate crash","--format","json"],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,env=self.shared_env)
        try:
            assert waiting.wait(8)
            active=next(r for r in self.cmd("control","list") if r["active"])
            child.kill();child.wait(timeout=6)
            assert not next(r for r in self.cmd("control","list") if r["thread_id"]==active["thread_id"])["active"]
            assert "offline" in self.cmd("control","cancel",active["thread_id"],valid=False)
            self.cmd("edit","create","lease-recovered.txt","--text","new writer")
        finally:
            release.set()
            if child.poll() is None:child.kill();child.wait()

    def jobs(self):
        self.config()
        plan={"steps":[{"name":"first","prompt":"First question"},{"name":"second","prompt":"Second question","needs":["first"]}],"max_runs":3}
        def put(spec,*args):
            write(self.workspace/"job.json",spec)
            return self.cmd("job","create","job.json",*args)["id"]
        jid=put(plan)
        self.cmd("job","pause",jid)
        assert self.cmd("job","run",jid)["status"]=="paused"
        self.cmd("job","message",jid,"include the file")
        self.cmd("job","resume",jid)
        done=self.cmd("job","run",jid,steps=["first report","second report"])
        assert done["status"]=="completed" and done["job"]["attempts"]==2
        assert "first report" in json.dumps(self.model.requests[-1]["input"]) and "include the file" in json.dumps(self.model.requests[-1]["input"])
        cycle={**plan,"steps":[{"name":"loop","prompt":"A","needs":["loop"]}]}
        write(self.workspace/"job.json",cycle)
        assert "cyclic" in self.cmd("job","create","job.json",valid=False)
        job=put({**plan,"max_runs":1})
        assert self.cmd("job","run",job,steps=["once"])["status"]=="budget_exceeded"
        scheduled=put({"steps":[plan["steps"][0]],"max_runs":2,"repeat_secs":3600})
        tick=self.cmd("job","tick",steps=["scheduled"])
        assert any(x["id"]==scheduled and x["status"]=="rescheduled" for x in tick)
        assert self.cmd("job","run",scheduled)["status"]=="scheduled"
        job=put(plan)
        self.cmd("job","pause",job)
        record=next(self.home.rglob(job+".json"))
        content=json.loads(record.read_bytes());content["states"]["first"]="running"
        write(record,content);self.cmd("job","resume",job)
        begin=len(self.model.requests)
        assert self.cmd("job","run",job)["status"]=="unknown" and len(self.model.requests)==begin
        self.cmd("job","reconcile",job,"first");self.cmd("job","retry",job,"first")
        assert self.cmd("job","run",job,steps=["recovered","second"])["status"]=="completed"

    def trees(self):
        self.enabled()
        repo=self.workspace/"tree-repo";repo.mkdir()
        def git(*args):
            subprocess.run(["git","-C",repo,*args],check=True,capture_output=True)
        git("init","-q");git("config","user.name","Fixture");git("config","user.email","local@example.invalid")
        (repo/"test.txt").write_text("base");git("add","test.txt");git("commit","-qm","base")
        def tree(op,*args,valid=True):
            return self.cmd("worktree",op,"worker",*args,cwd=repo,valid=valid)
        work=Path(tree("create")["worktree"])
        assert not work.is_relative_to(self.home) and not work.is_relative_to(repo)
        self.cmd("edit","create","task.txt","--text","written in isolation",cwd=work)
        assert not (repo/"task.txt").exists() and "changes" in tree("remove",valid=False)
        tree("stage","task.txt");commit=tree("commit","isolated work")["commit"]
        assert "written in isolation" in tree("compare")["diff"] and not tree("pr-preview")["remote_write"]
        (repo/"test.txt").write_text("dirty")
        assert "uncommitted" in tree("merge",valid=False)
        (repo/"test.txt").write_text("base")
        assert "worktree_test_failed" in tree("verify","fail-test",valid=False)
        assert tree("verify","file-test")["commit"]==commit
        merged=tree("merge","file-test")
        assert merged["head"]==commit and (repo/"task.txt").read_text()=="written in isolation"
        assert merged["post_merge_test"]["exit"]==0 and merged["post_merge_test"]["commit"]==commit and str(repo.resolve()) in merged["post_merge_test"]["stdout"]
        tree("remove");assert not work.exists()

    def search_tools(self):
        self.enabled()
        p=self.write_file("lookup.txt","pomegranate delivery schedule")
        assert self.cmd("search","pomegranate")["results"][0]["path"]=="lookup.txt"
        p.write_text("blueberry delivery")
        assert not self.cmd("search","pomegranate")["results"]
        hit=self.cmd("search","delivery blueberry")["results"][0]
        assert hit["path"]=="lookup.txt" and hit["line"] is None and hit["score"]>0.9
        renamed=p.with_name("renamed-lookup.txt")
        p.rename(renamed)
        assert [r["path"] for r in self.cmd("search","blueberry")["results"]]==["renamed-lookup.txt"]
        renamed.unlink()
        assert not self.cmd("search","blueberry")["results"]
        write(self.workspace/"flow.json",{"version":1,"steps":[{"method":"workspace.read","params":{"path":"calc.py"}},{"method":"workspace.search","params":{"query":"marker_alpha"}}]})
        flow=self.cmd("workflow","flow.json")["results"]
        assert flow[0]["result"]["lines"][0]["text"]=="marker_alpha = 41" and flow[1]["result"]["results"]
        write(self.workspace/"flow.json",{"version":1,"steps":[{"method":"command.exec"}]})
        assert "policy_denied" in self.cmd("workflow","flow.json",valid=False)

    def plugin(self):
        self.enabled()
        manifest=self.write_file("pack/.claude-plugin/plugin.json",json.dumps({"name":"demo","version":"1"}))
        self.write_file("pack/skills/sample/SKILL.md","---\nname: sample\ndescription: sample\n---\nlocal plugin")
        self.cmd("package","install","demo","pack")
        assert self.cmd("plugins")["demo"]["version"]=="1"
        manifest.write_text(json.dumps({"name":"demo","version":"2"}))
        self.cmd("package","install","demo","pack")
        assert self.cmd("plugins")["demo"]["version"]=="2"
        self.cmd("package","rollback","demo")
        assert self.cmd("plugins")["demo"]["version"]=="1"
        self.cmd("package","disable","demo")
        assert "demo" not in self.cmd("plugins")
        self.cmd("package","enable","demo")
        assert "demo" in self.cmd("plugins")
        self.cmd("package","uninstall","demo")
        assert "demo" not in self.cmd("plugins")

    def mcp_transport(self):
        self.enabled("mcp=true")
        with (self.home/"config.toml").open("a",encoding="utf8") as out:
            for name,mode in [("http","2025-11-25"),("legacy","2025-11-25"),("other-legacy","2025-11-25"),("modern","2026-07-28")]:
                out.write(f'\n[mcp_servers.{name}]\nurl="{self.endpoint}/{name}"\nbearer_token_env="ROADMAP_MCP_TOKEN"\nenabled_tools=["echo"]\nprotocol_version="{mode}"\n')
        def m(server,op,params=None,*extra,valid=True):
            return self.cmd("mcp",server,op,json.dumps(params or {}),*extra,valid=valid)
        assert m("http","tools")["result"]["tools"][0]["name"]=="echo"
        assert m("http","resources")["result"]["resources"][0]["uri"]=="fixture://notes"
        assert m("http","templates")["result"]["resourceTemplates"]
        assert m("http","read",{"uri":"fixture://notes"})["result"]["contents"][0]["text"]=="fixture resource"
        assert m("http","prompts")["result"]["prompts"]
        assert "report" in str(m("http","prompt",{"name":"describe","arguments":{"name":"report"}})["result"])
        assert "allowlist" in m("http","call",{"name":"nope"},valid=False)
        call=m("http","call",{"name":"echo","arguments":{}})
        assert call["progress"][0]["progress"]==1 and call["result"]["content"][0]["text"]=="进度完成"
        assert "timeout" in m("http","call",{"name":"echo","arguments":{"slow":True}},"--timeout-secs","1",valid=False)
        assert ("notifications/cancelled","session-fixture") in self.http.log and ("DELETE","session-fixture") in self.http.log
        assert "unsupported" in m("http","tasks",valid=False)
        for uri in ["fixture://项目/文件.txt","=?base64?dGVzdA==?="]:
            assert m("modern","read",{"uri":uri})["result"]["contents"][0]["uri"]==uri
        assert "reserved keys" in m("modern","tools",{"_meta":{"io.modelcontextprotocol/clientCapabilities":{}}},valid=False)
        assert m("modern","task",{"taskId":"sample"})["result"]["status"]=="completed"
        assert "unsupported" in m("modern","tasks",valid=False)
        assert m("legacy","tools",{},"--legacy-sse")["result"]["tools"]
        self.http.events.put(None)
        received=[]
        class Boundary(BaseHTTPRequestHandler):
            def do_POST(self):
                received.append(self.headers.get("Authorization") is not None)
                self.send_response(403);self.end_headers()
        observer=ThreadingHTTPServer(("127.0.0.1",0),Boundary)
        threading.Thread(target=observer.serve_forever,daemon=True).start()
        try:
            self.http.legacy_target=f"http://127.0.0.1:{observer.server_port}/refused"
            assert "origin changed" in m("other-legacy","tools",{},"--legacy-sse",valid=False)
            assert not received
        finally:
            observer.shutdown();observer.server_close()
        self.shared_env["ROADMAP_MCP_TOKEN"]="wrong-fixture-value"
        try:
            assert "401" in m("http","health",valid=False)
        finally:
            self.shared_env["ROADMAP_MCP_TOKEN"]="fixture-mcp-only"
        write(self.evidence/"mcp-methods.json",self.http.log)

    def service(self):
        self.config()
        def talk(mode,requests):
            messages=[{"jsonrpc":"2.0","id":i+1,"method":m,"params":p} for i,(m,p) in enumerate(requests)]
            text=self.cmd("serve",mode,stdin="\n".join(json.dumps(v) for v in messages)+"\n",raw=True)
            return [json.loads(v) for v in text.splitlines()]
        r=talk("rpc",[("session.list",{}),("hello",{"version":1}),("workspace.read",{"path":"calc.py"}),("workspace.read",{"path":"../secret"}),("unknown",{})])
        assert r[0]["error"]["code"]==-32002 and r[1]["result"]["version"]==1 and r[2]["result"]["sha256"]
        assert "error" in r[3] and r[4]["error"]["code"]==-32601
        r=talk("mcp",[("initialize",{"protocolVersion":"2025-11-25"}),("tools/list",{}),
                      ("tools/call",{"name":"workspace_read","arguments":{"path":"calc.py"}}),("sampling/createMessage",{})])
        assert r[0]["result"]["serverInfo"]["name"]=="codeagent" and len(r[1]["result"]["tools"])==3
        assert "marker_alpha" in r[2]["result"]["content"][0]["text"] and r[3]["error"]["code"]==-32601
        meta={"io.modelcontextprotocol/protocolVersion":"2026-07-28"}
        r=talk("mcp",[("resources/read",{"_meta":meta,"uri":"codeagent://workspace/file/calc.py"}),("server/discover",{"_meta":meta}),
                      ("ping",{"_meta":{"io.modelcontextprotocol/protocolVersion":"1900-01-01"}})])
        assert r[0]["result"]["resultType"]=="complete" and r[1]["result"]["supportedVersions"] and r[2]["error"]["code"]==-32022
        proc=subprocess.Popen([self.binary,"--home",self.home,"-C",self.workspace,"serve","control","--token-env","ROADMAP_CONTROL_TOKEN"],stdout=subprocess.PIPE,env=self.shared_env)
        try:
            url=json.loads(proc.stdout.readline())["endpoint"]
            def post(token=None,origin=None):
                headers={"Content-Type":"application/json"}
                if token:headers["Authorization"]="Bearer "+token
                if origin:headers["Origin"]=origin
                q=request.Request(url,data=b'{"version":1,"method":"control.list"}',headers=headers)
                try:
                    with request.urlopen(q,timeout=4) as reply:return reply.status,json.load(reply)
                except error.HTTPError as e:return e.code,{}
            assert post()[0]==401 and post(self.shared_env["ROADMAP_CONTROL_TOKEN"],"https://invalid.example")[0]==401
            assert post(self.shared_env["ROADMAP_CONTROL_TOKEN"])[0]==200
            write(self.evidence/"control-service.json",{"unauthenticated":401,"cross_origin":401,"authenticated":200,"host":"loopback"})
        finally:
            proc.terminate();proc.wait(timeout=6)

    def visual(self):
        self.enabled()
        snapshot=self.cmd("desktop","--snapshot")
        assert set(snapshot)=={"sessions","changes","files","settings"}
        if os.name=="nt":
            self.cmd("desktop","--close-after-ms","250")
        self.write_file("panel.html","<h1>Actual browser</h1><script>document.body.dataset.ready='rendered';console.log('Rendered panel')</script>")
        v=self.cmd("app-view","Viewer","panel.html")
        protected=self.cmd("artifact","get",v["artifact"]["sha256"],raw=True)
        assert b"<iframe" in protected and b" sandbox " in protected and b"allow-scripts" not in protected
        browser=self.cmd("browser","chromium","panel.html","--width","800","--height","600")
        png=self.cmd("artifact","get",browser["screenshot"]["sha256"],raw=True)
        dom=self.cmd("artifact","get",browser["dom"]["sha256"],raw=True)
        assert png.startswith(b"\x89PNG\r\n\x1a\n") and b'data-ready="rendered"' in dom
        assert browser["console"] and any("Rendered panel" in s for s in browser["console"])
        (self.evidence/"browser.png").write_bytes(png)
        write(self.evidence/"browser.json",browser)

    def language(self):
        self.enabled()
        for lang,sample,marker in [("css",".sample { color: red; }","sample"),("html","<html><body><h1>Test</h1></body></html>","html")]:
            src=self.write_file("source."+lang,sample)
            symbols=self.cmd("lsp",lang,"symbols",src.name)
            assert marker in json.dumps(symbols["result"]) and symbols["content_sha256"]==sha(src.read_bytes())
        self.write_file("source.css","#updated {display:block}")
        assert "updated" in json.dumps(self.cmd("lsp","css","symbols","source.css")["result"])
        assert "integration_not_configured" in self.cmd("lsp","missing","symbols","source.css",valid=False)

    def terminal_doc(self):
        self.enabled()
        v=self.cmd("terminal","--rows","31","--cols","95","--input","terminal-data\r",sys.executable,"--","-c","print('seen='+input(),flush=True)")
        assert v["exit"]==0 and "seen=terminal-data" in v["output"] and v["rows"]==31
        self.write_file("doc.md","# Title\n\n## Inner heading\nbody\n")
        document=self.cmd("document","doc.md")
        assert [x["title"] for x in document["headings"]]==["Title","Inner heading"]
        out=self.cmd("transform","uppercase","doc.md")
        assert self.cmd("artifact","get",out["artifact"]["sha256"],raw=True)==(self.workspace/"doc.md").read_bytes().upper()
        self.config("exec=true","workspace_write",docker=True)
        v=self.cmd("runner","docker","printf runner-ok; pwd")
        assert v["backend"]=="docker" and "runner-ok/workspace" in v["output"]
        self.config()
        assert "policy_denied" in self.cmd("runner","ssh","echo unused","--integration","nonexistent",valid=False)

    def multiline(self):
        self.config()
        model=self.model.requests
        result=self.cmd("chat",stdin="/paste\n三行\nexample\n/send\n/history\n/complete /res\n/exit\n",steps=["lines-ok"],raw=True).decode("utf8")
        assert "三行\\nexample" in json.dumps(model[-1]["input"],ensure_ascii=False) and "lines-ok" in result and "/resume" in result

    def soak(self):
        self.config()
        try:
            import psutil
        except ImportError:
            psutil=None
        peaks=[];times=[]
        thread=None
        handles=[]
        for i in range(self.turns):
            self.model.steps=[f"soak-answer-{i}"]
            args=["resume",thread] if thread else ["exec"]
            start=time.perf_counter()
            proc=subprocess.Popen([self.binary,"--home",self.home,"-C",self.workspace,*args,f"step {i}","--format","ndjson"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=self.shared_env)
            tree=psutil.Process(proc.pid) if psutil else None
            stop=threading.Event();sample=[]
            def observe():
                while not stop.is_set():
                    try:
                        if tree:
                            members=[tree,*tree.children(recursive=True)]
                            sample.append(sum(p.memory_info().rss for p in members))
                            handles.extend(members[1:])
                    except (ProcessLookupError,PermissionError):
                        pass
                    except Exception:
                        break
                    stop.wait(.03)
            t=threading.Thread(target=observe);t.start()
            try:
                out,err=proc.communicate(timeout=30)
            finally:
                stop.set();t.join()
            assert proc.returncode==0,err[-400:]
            rows=[json.loads(line) for line in out.splitlines()]
            assert [r["seq"] for r in rows]==sorted({r["seq"] for r in rows})
            final=rows[-1]["data"]
            assert final["status"]=="completed" and final["message"]==f"soak-answer-{i}"
            if thread:assert final["thread_id"]==thread
            thread=final["thread_id"];times.append(round(time.perf_counter()-start,4));peaks.append(max(sample,default=None))
        assert f"soak-answer-{self.turns-2}" in json.dumps(self.model.requests[-1]["input"])
        remaining=[p.pid for p in handles if p.is_running()]
        write(self.evidence/"soak.json",{"turns":self.turns,"thread":thread,"seconds":times,"peak_process_tree_rss_bytes":peaks,"remaining_observed_children":remaining if psutil else None,
              "provider":"loopback","process_model":"new CLI process resuming one durable thread per turn","real_model_calls":0})
        assert not remaining

    def setup_integrations(self,code_root,browser,node):
        registry={"uppercase":{"command":sys.executable,"args":["-c","import sys; sys.stdout.buffer.write(sys.stdin.buffer.read().upper())"]}}
        registry["file-test"]={"command":sys.executable,"args":["-c","from pathlib import Path; assert Path('task.txt').read_text()=='written in isolation'; print(Path.cwd().resolve())"]}
        registry["fail-test"]={"command":sys.executable,"args":["-c","raise SystemExit(1)"]}
        if browser:registry["chromium"]={"command":str(browser)}
        if code_root and node:
            root=Path(code_root)
            for lang in ["css","html"]:
                servers=list(root.glob(f"*/resources/app/extensions/{lang}-language-features/server/dist/node/{lang}ServerMain.js"))
                servers+=list(root.glob(f"resources/app/extensions/{lang}-language-features/server/dist/node/{lang}ServerMain.js"))
                if servers:
                    registry[lang]={"command":node,"args":[str(sorted(servers)[-1]),"--stdio"]}
        write(self.home/"integrations.json",registry)


CASES={"files":"F017 F034 F035 F039","sessions_plus":"F030 F037 F038 F095 F118",
       "budget_model":"F004 F010 F011 F012","control_live":"F003 F040","jobs":"F085 F087 F088 F113",
       "trees":"F023 F083 F084","search_tools":"F063 F119 F120","plugin":"F076",
       "mcp_transport":"F066 F068 F069 F070 F071 F072","service":"F098 F111 F116","visual":"F100 F114 F117",
       "language":"F027","terminal_doc":"F019 F112 F115","multiline":"F092","soak":"F106"}


def main():
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--binary",type=Path,default=ROOT/"target/debug"/("codeagent.exe" if os.name=="nt" else "codeagent"))
    cli.add_argument("--evidence",type=Path,required=True)
    cli.add_argument("--code-root",type=Path)
    cli.add_argument("--browser",type=Path)
    cli.add_argument("--turns",type=int,default=30)
    cli.add_argument("--image",default="alpine:latest")
    cli.add_argument("--only",nargs="+",choices=CASES)
    a=cli.parse_args()
    if not 2<=a.turns<=1000:cli.error("turns must be in 2..1000")
    dest=a.evidence.resolve()
    dest.mkdir(parents=True,exist_ok=True)
    if any(dest.iterdir()):cli.error("choose a new evidence directory")
    s=Suite(a.binary.resolve(strict=True),dest,a.image,a.turns)
    s.setup_integrations(a.code_root,a.browser,shutil.which("node"))
    binary_hash=sha(s.binary.read_bytes())
    try:
        for name in a.only or CASES:
            begin=s.number+1
            try:
                getattr(s,name)()
                case={"status":"passed"}
            except Exception as e:
                traceback.print_exc();case={"status":"failed","error":str(e)}
            s.model.steps=[]
            s.case_rows.append({"name":name,"items":CASES[name].split(),**case,
                                "commands":[begin,s.number] if begin<=s.number else [],"samples":"soak.json" if name=="soak" else None})
            write(dest/"result.json",{"binary_sha256":binary_hash,"real_model_calls":0,"platform":sys.platform,"cases":s.case_rows})
            print(name,case["status"],flush=True)
    finally:
        s.server.shutdown();s.server.server_close();s.http.shutdown();s.http.server_close()
    return int(any(c["status"]!="passed" for c in s.case_rows))


if __name__=="__main__":
    raise SystemExit(main())
