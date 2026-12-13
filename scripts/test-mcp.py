"""Offline public OAuth client, stdio/HTTP handshake, paginated discovery, prompts and tasks."""
import argparse
import base64
import hashlib
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import threading
import time
from urllib.parse import parse_qs,urlsplit,urlencode
from urllib.request import Request,ProxyHandler,build_opener
from urllib.error import HTTPError

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
opener=build_opener(ProxyHandler({}))
V="2025-11-25"
CAPS={"tools":{"listChanged":True},"prompts":{},"resources":{},"tasks":{"list":{},"cancel":{},"requests":{"tools":{"call":{}}}}}
def envelope(i,result):return {"jsonrpc":"2.0","id":i,"result":result}
def tool(k):return {"name":k,"description":"echo argument","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}}
def publish(d):print(json.dumps(d),flush=True)
def stdio(path):
    print("diagnostic only",file=sys.stderr,flush=True)
    first=True
    def record(m):
        with open(path,"a",encoding="utf8") as f:f.write(m+"\n")
    for line in sys.stdin:
        d=json.loads(line)
        m=d.get("method","")
        p=d.get("params",{})
        record(m)
        if "id" not in d:continue
        i=d["id"]
        if m=="initialize":
            r={"protocolVersion":V,"serverInfo":{"name":"test","version":"1"},"capabilities":CAPS}
        elif m=="tools/list":
            if first:
                first=False
                publish({"jsonrpc":"2.0","method":"notifications/tools/list_changed"})
                r={"tools":[tool("old")]}
            elif p.get("cursor")=="next":r={"tools":[tool("second")]}
            else:r={"tools":[tool("private"),tool("echo")],"nextCursor":"next"}
        elif m=="tools/call":
            args=p.get("arguments",{})
            if "task" in p:r={"task":{"taskId":"t1","status":"working"}}
            elif args.get("fail"):sys.exit(11)
            elif args.get("wait"):
                token=p["_meta"]["progressToken"]
                for key,n in [(token,2),("wrong",35),(token,1)]:
                    publish({"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":key,"progress":n,"total":5}})
                for extra in sys.stdin:
                    record(json.loads(extra).get("method",""))
                    if "notifications/cancelled" in extra:break
                return
            elif "form" in args or "sample" in args:
                is_form="form" in args
                if is_form:
                    key="password" if args["form"]=="invalid" else "color"
                    ask={"method":"elicitation/create","params":{"message":"选择颜色","requestedSchema":{"type":"object","properties":{key:{"type":"string","enum":["blue","green"]}},"required":[key]}}}
                else:
                    ask={"method":"sampling/createMessage","params":{"messages":[{"role":"user","content":{"type":"text","text":"local summary"}}],"maxTokens":55}}
                publish({"jsonrpc":"2.0","id":"back",**ask})
                answer=json.loads(sys.stdin.readline())
                assert answer.get("id")=="back"
                r={"content":[{"type":"text","text":json.dumps(answer)}]}
            else:r={"content":[{"type":"text","text":"MCP_ECHO "+args.get("text","")}]}
        elif m=="tasks/get":r={"taskId":p["taskId"],"status":"completed"}
        elif m=="tasks/result":r={"content":[{"type":"text","text":"FINISHED_JOB"}]}
        elif m=="tasks/cancel":r={"taskId":p["taskId"],"status":"cancelled"}
        elif m=="tasks/list":r={"tasks":[{"taskId":"t1"}]}
        elif m=="ping":r={}
        elif m=="resources/list":r={"resources":[{"uri":"file://probe"}],"nextCursor":"cycle"}
        elif m=="prompts/list":
            r={"prompts":[{"name":"second"}]} if "cursor" in p else {"prompts":[{"name":"first"}],"nextCursor":"later"}
        else:r={}
        publish(envelope(i,r))

class HTTP(BaseHTTPRequestHandler):
    def log_message(self,*args):pass
    def reply(self,v,code=200,**headers):
        b=json.dumps(v).encode()
        self.send_response(code)
        self.send_header("Content-Type","application/json")
        self.send_header("Content-Length",str(len(b)))
        for k,x in headers.items():self.send_header(k,x)
        self.end_headers()
        self.wfile.write(b)
    def do_GET(self):
        s=self.server
        assert self.headers.get("Authorization") is None
        if self.path=="/.well-known/oauth-protected-resource/mcp":
            self.reply({"resource":s.url+"/mcp","authorization_servers":[s.url]})
        elif self.path=="/.well-known/oauth-authorization-server":
            self.reply({"issuer":s.url,"code_challenge_methods_supported":s.methods,"authorization_endpoint":s.url+"/auth","token_endpoint":s.url+"/token"})
        else:self.reply({},404)
    def do_DELETE(self):
        self.server.deleted+=1;self.reply({})
    def do_POST(self):
        s=self.server
        b=self.rfile.read(int(self.headers["Content-Length"]))
        auth=self.headers.get("Authorization")
        if self.path=="/token":
            assert auth is None
            data=parse_qs(b.decode())
            assert data["client_id"]==["public-test"] and data["resource"]==[s.url+"/mcp"]
            if data["grant_type"]==["authorization_code"]:
                v=data["code_verifier"][0]
                h=base64.urlsafe_b64encode(hashlib.sha256(v.encode()).digest()).rstrip(b"=").decode()
                assert h==s.challenge and data["code"]==["auth_code"] and data["redirect_uri"]==[s.redirect]
                s.grants+=1
                self.reply({"access_token":"FIRST_TEST_ONLY","refresh_token":"ROTATE_THIS_ONCE","token_type":"Bearer","scope":"tools","expires_in":1})
            else:
                assert data["grant_type"]==["refresh_token"] and data["refresh_token"]==["ROTATE_THIS_ONCE"]
                s.refreshes+=1
                self.reply({"access_token":"CURRENT_TEST_ONLY","refresh_token":"ROTATED_TEST_ONLY","token_type":"Bearer","scope":"tools","expires_in":300})
            return
        req=json.loads(b)
        if self.path=="/v1/responses":
            assert req["input"]==[{"role":"user","content":"local summary"}] and req["max_output_tokens"]==55 and req["store"] is False and not req["stream"]
            assert auth is None
            s.samples+=1
            self.reply({"output":[{"type":"message","content":[{"type":"output_text","text":"OFFLINE_SAMPLE"}]}]})
            return
        s.resources.append((self.path,auth))
        if auth!="Bearer CURRENT_TEST_ONLY":
            self.reply({},401);return
        method=req.get("method")
        if method=="initialize":
            self.reply(envelope(1,{"protocolVersion":V,"capabilities":CAPS}),**{"Mcp-Session-Id":"sessionA"})
            return
        assert self.headers.get("Mcp-Session-Id")=="sessionA"
        if "id" not in req:self.reply({},202);return
        i=req["id"]
        p=req.get("params",{})
        if method=="tools/list":
            result={"tools":[tool("second")]} if p.get("cursor") else {"tools":[tool("echo"),tool("other")],"nextCursor":"next"}
        elif method=="tools/call":result={"content":[{"type":"text","text":"HTTP_ECHO "+p["arguments"]["text"]}]}
        else:result={}
        self.reply(envelope(i,result))

def drive(binary,evidence,only_api=False):
    evidence.mkdir(parents=True,exist_ok=False)
    fixture=base.Suite(binary,evidence,"")
    server=ThreadingHTTPServer(("127.0.0.1",0),HTTP)
    server.url=f"http://127.0.0.1:{server.server_port}"
    server.resources=[]
    server.samples=server.grants=server.refreshes=server.deleted=0
    server.methods=["S256"]
    threading.Thread(target=server.serve_forever,daemon=True).start()
    home,project=fixture.home,fixture.workspace
    log=evidence/"mcp.log"
    cmd=[str(binary),"--home",str(home),"-C",str(project)]
    results=[]
    def passed(title,**data):
        results.append({"case":title,**data})
        base.write(evidence/"mcp.json",{"tests":results,"sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"real_model_calls":0,"live_services":0})
        print("PASS",title,flush=True)
    def config(url):
        fixture.config("mcp=true\nexec=true","workspace_write")
        f=home/"config.toml"
        text=f.read_text().replace(f"http://127.0.0.1:{fixture.port}",url)
        text+=f'\n[mcp_servers.local]\ncommand={json.dumps(sys.executable)}\nargs={json.dumps([str(Path(__file__).resolve()),"--stdio",str(log)])}\nenabled_tools=["echo","second"]\ntasks=true\nelicitation=true\nsampling=true\n'
        for name in ("remote","other"):
            text+=f'\n[mcp_servers.{name}]\nurl="{server.url}/mcp"\nenabled_tools=["echo","second"]\n[mcp_servers.{name}.oauth]\nissuer="{server.url}"\nclient_id="public-test"\nscopes=["tools"]\n'
        f.write_text(text,encoding="utf8")
    def call(op,args=None,server="local",error=None,suffix=()):
        p=subprocess.run(cmd+["mcp",server,op,json.dumps(args or {}),*suffix],capture_output=True,timeout=85)
        assert not any(v in p.stdout+p.stderr for v in [b"diagnostic only",b"CURRENT_TEST_ONLY",b"ROTATE_THIS_ONCE",b"FIRST_TEST_ONLY"])
        if error:
            assert p.returncode and error in (p.stdout+p.stderr).decode(errors="replace"),(p.returncode,p.stdout[:800],p.stderr[:400])
            return
        assert p.returncode==0,(op,p.stdout[:1000],p.stderr[:300])
        return json.loads(p.stdout)
    def auth_begin():
        info=rpc("mcp.login",{"server":"remote"})
        q=parse_qs(urlsplit(info["url"]).query)
        assert q["resource"]==[server.url+"/mcp"] and q["scope"]==["tools"] and q["code_challenge_method"]==["S256"]
        server.challenge=q["code_challenge"][0]
        server.redirect=q["redirect_uri"][0]
        return info["id"],q["state"][0]
    def wait_auth(i):
        end=time.monotonic()+34
        while time.monotonic()<end:
            info=rpc("mcp.pending",{"id":i})
            if info["status"]!="pending":return info
            time.sleep(.1)
        raise TimeoutError(i)
    def rpc(method,params,error=None):
        req=Request(endpoint,data=json.dumps({"version":1,"method":method,"params":params}).encode(),headers={"Authorization":"Bearer "+token,"Content-Type":"application/json"})
        try:
            with opener.open(req,timeout=45) as res:r=json.load(res)
        except HTTPError as ex:
            message=ex.read().decode(errors="replace")
            if error and error in message:return
            raise AssertionError(message) from None
        assert not error,(method,error)
        assert not any(v in str(r) for v in ["CURRENT_TEST_ONLY","ROTATE_THIS_ONCE","FIRST_TEST_ONLY"])
        return r["result"]
    def start(args):
        return rpc("mcp.start",{"server":"local","operation":"call","arguments":{"name":"echo","arguments":args}})["id"]
    def poll(i,key="done"):
        end=time.monotonic()+35
        while time.monotonic()<end:
            d=rpc("mcp.poll",{"id":i})
            if d.get(key):return d
            assert not d["done"],d
            time.sleep(.1)
        raise TimeoutError(key)
    def reply(i,kind,action,**extra):
        p=poll(i,"pending")["pending"]
        assert p["kind"]==kind,p
        answer={"id":i,"request_id":p["id"],"answer":{"action":action,**extra}}
        rpc("mcp.answer",answer)
        rpc("mcp.answer",answer,error="expired")
        return p["data"]
    proc=None
    try:
        config(server.url)
        if not only_api:
            call("model-call",{"name":"echo","arguments":{"text":"blocked"}},error="unknown MCP operation")
            assert call("health")["transport"]=="stdio"
            t=call("tools")
            assert t["pages"]==3 and [i["name"] for i in t["result"]["tools"]]==["echo","second"] and t["changed"]
            assert len(call("prompts")["result"]["prompts"])==2
            call("resources",error="mcp_cursor_loop")
            call("call",{"name":"private"},error="allowlisted")
            call("call",{"name":"echo","arguments":{"fail":True}},error="mcp_stdio_closed")
            assert "MCP_ECHO" in str(call("call",{"name":"echo","arguments":{"text":"new session"}}))
            passed("owned stdio, stderr segregation, reconnect, allowlist, change notification, pagination and repeated cursor")
            call("call",{"name":"echo","arguments":{"wait":True}},error="mcp_timeout",suffix=("--timeout-secs","2"))
            assert "notifications/cancelled" in log.read_text()
            assert call("start-task",{"name":"echo","arguments":{}})["result"]["task"]["status"]=="working"
            assert call("tasks")["result"]["tasks"]
            assert call("task",{"taskId":"t1"})["result"]["status"]=="completed"
            assert "FINISHED_JOB" in str(call("task-result",{"taskId":"t1"}))
            assert call("cancel-task",{"taskId":"t1"})["result"]["status"]=="cancelled"
            passed("timeout notification and opt-in task start, list, status, result and cancel")
        proc=subprocess.Popen(cmd+["ui","--no-open"],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        line=proc.stdout.readline()
        if not line:raise AssertionError(proc.stderr.read()[:640])
        parts=urlsplit(json.loads(line)["url"])
        endpoint,token=f"{parts.scheme}://{parts.netloc}/api",parts.fragment
        server.methods=["plain"]
        rpc("mcp.start",{"operation":"model-call","server":"local","arguments":{"name":"echo","arguments":{"text":"blocked"}}},error="unknown MCP operation")
        rpc("mcp.login",{"server":"remote"},error="oauth_pkce_required")
        server.methods=["S256"]
        pending,state=auth_begin()
        rpc("mcp.cancel_login",{"id":pending})
        assert wait_auth(pending)["error"]=="oauth_cancelled"
        pending,state=auth_begin()
        try:opener.open(server.redirect+"?code=wrong&state=wrong",timeout=8)
        except HTTPError as ex:assert ex.code==400
        else:raise AssertionError("wrong state accepted")
        assert not server.grants
        with opener.open(server.redirect+"?"+urlencode({"code":"auth_code","state":state,"iss":server.url}),timeout=8) as r:assert r.status==200
        assert wait_auth(pending)["status"]=="authorized" and server.grants==1
        status=rpc("mcp.auth",{"server":"remote"})
        assert status["authorized"] and status["refreshable"]
        assert not rpc("mcp.auth",{"server":"other"})["authorized"]
        vault=next((home/"mcp-authorizations").glob("*.grant"))
        if os.name=="nt":assert b"FIRST_TEST_ONLY" not in vault.read_bytes()
        else:assert vault.stat().st_mode&0o077==0
        passed("PKCE S256 and resource binding, cancellation, state rejection, per-server user grant",storage=status["storage"])
        while time.time()<=status["expires_at"]:time.sleep(.08)
        remote=call("tools",server="remote")
        assert server.refreshes==1 and server.deleted and remote["pages"]==2 and len(remote["result"]["tools"])==2
        n=len(server.resources)
        call("health",server="other",error="oauth_login_required")
        assert n==len(server.resources) and all(r[1]=="Bearer CURRENT_TEST_ONLY" for r in server.resources)
        passed("automatic refresh rotation, authenticated pagination and cleanup, no credentials for a second server")
        i=start({"wait":True})
        assert poll(i,"progress")["progress"]==[{"progress":2,"total":5.0,"message":""}]
        rpc("mcp.cancel",{"id":i})
        assert poll(i)["error"]=="mcp_cancelled"
        passed("live progress without stale tokens or regressions and explicit cancellation")
        i=start({"form":True})
        reply(i,"form","accept",content={"color":"blue"})
        assert "blue" in str(poll(i)["result"])
        i=start({"form":"invalid"})
        assert "-32602" in str(poll(i)["result"])
        i=start({"form":True})
        reply(i,"form","decline")
        assert "decline" in str(poll(i)["result"])
        passed("allowlisted form schema, rejected credential field, accept, decline, one-shot answers")
        i=start({"sample":True})
        reply(i,"sample","decline")
        assert "-32602" in str(poll(i)["result"]) and server.samples==0
        for action in ("decline","accept"):
            i=start({"sample":True})
            reply(i,"sample","accept")
            data=reply(i,"share",action)
            assert data["text"]=="OFFLINE_SAMPLE"
            assert ("OFFLINE_SAMPLE" in str(poll(i)["result"]))==(action=="accept")
        assert server.samples==2
        passed("separate request and result confirmation for text-only sampling, no project data or extra calls")
        if not only_api:
            config(f"http://127.0.0.1:{fixture.port}")
            requests=[("inspect_mcp",{"server":"remote","operation":"tools"}),("call_mcp_tool",{"server":"remote","name":"echo","arguments":{"text":"one"}}),("call_mcp_tool",{"server":"local","name":"echo","arguments":{"text":"two"}}),"DONE"]
            out,req=fixture.invoke("exec","MCP metering","--max-tool-calls","3","--format","json",steps=requests)
            assert json.loads(out)["tool_calls"]==3 and "HTTP_ECHO one" in str(req[-1]) and "MCP_ECHO two" in str(req[-1])
            assert "CURRENT_TEST_ONLY" not in str(req)
            passed("metered model loop with OAuth HTTP and local stdio tools")
        assert rpc("mcp.logout",{"server":"remote"})["authorized"] is False and not vault.exists()
        assert not rpc("mcp.auth",{"server":"remote"})["authorized"]
        passed("remove local grant, disconnected after logout")
    finally:
        if proc and proc.poll() is None:proc.terminate();proc.wait(timeout=12)
        server.shutdown();server.server_close()
        fixture.server.shutdown();fixture.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path)
    p.add_argument("--evidence",type=Path)
    p.add_argument("--api",action="store_true")
    p.add_argument("--stdio",type=Path)
    a=p.parse_args()
    if a.stdio:stdio(a.stdio)
    else:drive(a.binary.resolve(),a.evidence.resolve(),a.api)
