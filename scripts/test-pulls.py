"""Offline pull requests with disposable Git histories, real HTTP and a loopback-only token."""
import argparse,hashlib,importlib.util,json,os,subprocess,threading,socket
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from urllib.parse import urlsplit,parse_qs
from pathlib import Path

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
env_key="CODEAGENT_PR_FIXTURE_SESSION"
credential="local-fixture-placeholder"
class Handler(BaseHTTPRequestHandler):
    def log_message(self,*args):pass
    def output(self,v,code=200):
        data=json.dumps(v).encode()
        self.send_response(code)
        self.send_header("Content-Type","application/json")
        self.send_header("Content-Length",str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def auth(self):
        assert self.headers.get("Authorization")=="Bearer "+credential
        assert self.headers.get("X-GitHub-Api-Version")=="2026-03-10"
        assert self.headers.get("Accept")=="application/vnd.github+json"
        p=urlsplit(self.path)
        assert p.path.startswith("/repos/local/test/")
        route=p.path[18:]
        self.server.log.append((self.command,route))
        return route
    def pull(self):
        s=self.server
        def end(ref):return {"ref":ref,"repo":{"full_name":"local/test"},"sha":s.branches[ref]}
        return dict(number=323,state="open",draft=True,head=end("fix/format"),base=end("trunk"),
                    html_url="https://invalid.example/never-open")
    def do_GET(self):
        route=self.auth()
        s=self.server
        if route=="pulls":
            q=parse_qs(urlsplit(self.path).query)
            assert q["head"]==["local:fix/format"] and q["base"]==["trunk"] and q["state"][0] in ("all","open")
            if s.mode=="redirect":
                self.send_response(307)
                self.send_header("Location","/repos/local/test/DO-NOT-FOLLOW")
                self.end_headers()
                return
            return self.output([self.pull()] if s.existing else [])
        assert route.startswith("git/ref/heads/"),route
        name=route[len("git/ref/heads/"):]
        self.output({"ref":"refs/heads/"+name,"object":{"type":"commit","sha":s.branches[name]}})
    def do_POST(self):
        assert self.auth()=="pulls"
        v=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert set(v)=={"title","body","head","base","draft","maintainer_can_modify"}
        assert v["head"]=="fix/format" and v["base"]=="trunk" and v["draft"] and not v["maintainer_can_modify"]
        s=self.server;s.writes.append(v)
        if s.mode=="lost":
            s.existing=True
            self.connection.shutdown(socket.SHUT_RDWR)
            self.connection.close()
            return
        if s.mode=="reject":return self.output({"message":"private details"},422)
        if s.mode=="unavailable":return self.output({},503)
        r=self.pull()
        if s.mode=="moved":r["head"]["sha"]="f"*40
        self.output(r,201)

def run(binary,out,browser,gui):
    out.mkdir(parents=True,exist_ok=False)
    f=base.Suite(binary,out,"")
    f.config("patch=true\nexec=true","workspace_write",strict=True)
    env={k:v for k,v in os.environ.items() if k not in ("OPENAI_API_KEY","ANTHROPIC_API_KEY","CODEAGENT_API_KEY")}
    env.update({env_key:credential,"NO_PROXY":"127.0.0.1,localhost"})
    r={"binary":hashlib.sha256(binary.read_bytes()).hexdigest(),"tests":[],"remote_calls":0}
    s=ThreadingHTTPServer(("127.0.0.1",0),Handler)
    s.log=[];s.writes=[];s.mode="ready";s.existing=False
    threading.Thread(target=s.serve_forever,daemon=True).start()
    def passed(msg):
        print("PASS",msg,flush=True)
        r["tests"].append(msg)
        r.update(log=s.log,sends=len(s.writes))
        base.write(out/"pulls.json",r)
    def git(*args):return subprocess.check_output(["git","-C",str(f.workspace),*args],stderr=subprocess.PIPE).decode().strip()
    command=[binary,"--home",f.home,"-C",f.workspace]
    def pr(*args,code=0,failure=None,environment=None):
        a=subprocess.run(command+["pr",*args],env=environment or env,capture_output=True,timeout=30)
        txt=(a.stdout+a.stderr).decode("utf8","replace")
        assert credential not in txt and "private details" not in txt
        assert a.returncode==code and (not failure or failure in txt), (args,a.returncode,txt[-850:])
        if not failure:return json.loads(a.stdout)
    def preview():return pr("preview","proposal.json")["scope_sha256"]
    def send(key,**extra):return pr("create","proposal.json","--approve",key,**extra)
    try:
        git("config","user.name","Local Fixture");git("config","user.email","local@example.invalid")
        git("config","commit.gpgsign","false")
        git("branch","-M","trunk");git("switch","-q","-c","fix/format")
        (f.workspace/"format.txt").write_bytes(b"new content\n")
        git("add","format.txt");git("commit","-qm","preserve line ending")
        (f.workspace/"notes.txt").write_bytes(b"draft by operator\n")
        s.branches={b:git("rev-parse","refs/heads/"+b)for b in ("trunk","fix/format")}
        target={"workspace":str(f.workspace),"owner":"local","repo":"test","base":"trunk","token_env":env_key,"fixture_port":s.server_port}
        config=f.home/"pulls.json"
        base.write(config,{"editor":target})
        proposal={"target":"editor","head":"fix/format","title":"保留行尾","body":"检查 Markdown 格式。\n保留末尾换行。"}
        path=f.workspace/"proposal.json";base.write(path,proposal)
        dirty=git("status","--porcelain")
        assert pr("list")[0]["repository"]=="local/test"
        p=pr("preview","proposal.json")
        assert "format.txt" in p["preview"]["stat"] and not s.log and p["preview"]["request"]["draft"]
        key=p["scope_sha256"]
        base.write(path,{**proposal,"body":"changed"})
        send(key,code=1,failure="approval_expired")
        base.write(path,{**proposal,"title":"password=fake"})
        pr("preview","proposal.json",code=1,failure="invalid proposal")
        base.write(path,{**proposal,"head":"../trunk"})
        pr("preview","proposal.json",code=1,failure="invalid source")
        base.write(path,proposal)
        send(key,code=1,failure="approval_expired",environment={**env,env_key:credential+"-changed"})
        base.write(config,{"editor":{**target,"owner":"elsewhere"}})
        send(key,code=1,failure="approval_expired")
        base.write(config,{"editor":target})
        assert not s.log
        passed("local-only preview, exact title/body and credential binding, no inherited token or path input")
        before=s.branches["fix/format"]
        s.branches["fix/format"]="9"*40
        send(key,code=1,failure="remote_changed")
        assert not s.writes
        s.branches["fix/format"]=before
        s.mode="redirect"
        send(key,code=1,failure="307")
        assert not any(x.endswith("DO-NOT-FOLLOW") for _,x in s.log)
        s.mode="ready"
        s.existing=True
        assert send(key,code=1)["status"]=="already_open"
        assert not s.writes
        s.existing=False
        passed("remote head mismatch, redirect refusal and existing PR suppress all writes")
        key=preview()
        a=send(key)
        assert a["status"]=="created" and a["remote"]["matches"] and a["remote"]["number"]==323 and not a["remote"]["url"]
        assert s.writes[0]["body"]==proposal["body"] and len(s.writes)==1
        send(key,code=1,failure="approval_expired")
        assert len(s.writes)==1 and pr("status",key)==a
        passed("one-use remote write with independent commit verification, no implicit push")
        for i,(mode,status) in enumerate([("reject","rejected"),("unavailable","outcome_unknown"),("moved","review_required"),("lost","outcome_unknown")]):
            s.mode=mode
            key=preview()
            result=send(key,code=1)
            assert result["status"]==status,result
            send(key,code=1,failure="approval_expired")
            assert len(s.writes)==2+i
        assert pr("reconcile",key)["candidates"][0]["matches"]
        assert pr("status",key)["status"]=="outcome_unknown"
        assert len(pr("receipts"))==6
        assert len(s.writes)==5
        s.existing=False;s.mode="ready"
        passed("HTTP 422, 503, branch movement, dropped response and read-only reconciliation with no write replay")

        if gui:
            local={k:v for k,v in target.items() if k!="fixture_port"}
            local.update(gitea_origin=f"http://127.0.0.1:{s.server_port}",token_env="CODEAGENT_GITEA_LOCAL_PREVIEW")
            env[local["token_env"]]="gitea-temporary-test"
            base.write(config,{"editor":target,"onsite":{**local,"gitea_draft_prefix":"WIP:"},"official":local})
            p=subprocess.Popen(command+["ui","--no-open"],stdout=subprocess.PIPE,env=env)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(Path(__file__).with_name("pulls.cjs")),out,browser],input=url,capture_output=True,text=True,
                 encoding="utf8",errors="replace",timeout=130,env=env)
                if q.returncode:
                    import re
                    raise RuntimeError(re.sub(r"[a-f0-9]{64}","[private]",q.stderr[-1600:]))
                p.wait(30)
                assert len(s.writes)==6 and s.writes[-1]["title"]=="正文展示"
                passed("Gitea form shows full title and origin, switching target requires rechecking formal submission")
                passed("Chromium PR form, desktop and mobile review, Edit/Cancel, explicit draft approval and receipt")
            finally:
                if p.poll() is None:p.terminate();p.wait()
        assert git("rev-parse","HEAD")==before and git("status","--porcelain")==dirty
        assert not git("remote") and (f.workspace/"notes.txt").read_bytes()==b"draft by operator\n"
        key=preview()
        git("commit","--allow-empty","-qm","head moved")
        send(key,code=1,failure="approval_expired")
        f.config("patch=true\nexec=true","read_only",strict=True)
        pr("preview","proposal.json",code=1,failure="policy_denied")
        f.config("patch=true\nexec=true","workspace_write",strict=True)
        (f.home/"policy.toml").write_text("version=1\nallow_network=false\n")
        pr("preview","proposal.json",code=1,failure="policy_denied")
        for file in (f.home).rglob("pull-requests/*.json"):
            assert credential.encode() not in file.read_bytes() and "保留行尾".encode() not in file.read_bytes()
        passed("local head and network policy checks, operator drafts intact and receipts omit PR text and secrets")
    finally:
        for server in (s,f.server):server.shutdown();server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    p.add_argument("--no-browser",action="store_true")
    a=p.parse_args();run(a.binary.resolve(),a.evidence.resolve(),a.browser,not a.no_browser)
