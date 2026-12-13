"""Declarative source and session lifecycle regression, isolated disposable homes."""
import argparse,base64,hashlib,importlib.util,json,os,subprocess,sys,threading
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
sha=lambda data:hashlib.sha256(data).hexdigest()

class Registry(BaseHTTPRequestHandler):
    def log_message(self,*args):pass
    def do_GET(self):
        self.server.requests.append(self.path)
        assert not self.headers.get("Authorization") and not self.headers.get("Cookie")
        if self.path=="/redirect":
            self.send_response(302);self.send_header("Location","/moved");self.end_headers();return
        b=self.server.body
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(b)))
        self.end_headers();self.wfile.write(b)

def run(binary,out,browser,gui):
    out.mkdir(parents=True,exist_ok=False)
    suite=base.Suite(binary,out,"")
    reg=ThreadingHTTPServer(("127.0.0.1",0),Registry)
    reg.requests=[]
    threading.Thread(target=reg.serve_forever,daemon=True).start()
    origin=f"http://127.0.0.1:{reg.server_port}"
    command=[str(binary),"--home",str(suite.home),"-C",str(suite.workspace)]
    tests=[]
    def passed(title):
        print("PASS",title,flush=True)
        tests.append(title)
        base.write(out/"catalog.json",{"cases":tests,"real_model_calls":0,"sha256":sha(binary.read_bytes())})
    def git(*args):
        return subprocess.check_output(["git","-c","user.name=Catalog","-c","user.email=local@example.invalid","-c","commit.gpgsign=false","-c","core.autocrlf=false","-c","core.hooksPath=nul" if os.name=="nt" else "core.hooksPath=/dev/null",*args],cwd=suite.workspace).decode().strip()
    def cmd(*args,error=None,raw=False):
        p=subprocess.run(command+list(args),timeout=75,capture_output=True)
        if error:
            assert p.returncode and error in (p.stdout+p.stderr).decode("utf8","replace"),(args,p.stdout[-710:],p.stderr[-240:]);return
        assert p.returncode==0,(args,p.stdout[-700:],p.stderr[-250:])
        return p.stdout if raw else json.loads(p.stdout)
    catalog=suite.home/"plugin-catalog.json"
    try:
        suite.config('plugins=true\nweb=true\n[web]\nallowed_origins=['+json.dumps(origin)+']')
        folder=suite.workspace/"包"
        (folder/"skills/guide").mkdir(parents=True)
        (folder/"hooks").mkdir()
        base.write(folder/"hooks/hooks.json",{"hooks":{"SessionStart":[],"SessionEnd":[],"Unknown":[]}})
        base.write(folder/"plugin.json",{"name":"notes","version":"1","postinstall":"echo FAIL > dangerous"})
        file=folder/"skills/guide/SKILL.md"
        file.write_bytes(b"---\nname: guide\ndescription: A guide\n---\nORIGINAL_CONTENT")
        git("add","包");git("commit","-qm","local test pack")
        rev=git("rev-parse","HEAD")
        file.write_bytes(file.read_bytes().replace(b"ORIGINAL_CONTENT",b"LIVE_CONTENT"))
        view=cmd("plugin","inspect","包","--commit",rev)
        assert view["sha256"]!=cmd("package","inspect","包")["sha256"]
        assert view["hook_events"]["SessionStart"]=="requires_local_binding" and view["hook_events"]["SessionEnd"]=="requires_local_binding"
        cmd("plugin","inspect","包","--commit","HEAD",error="invalid_revision")
        cmd("plugin","inspect","../data","--commit",rev,error="invalid_package_path")
        cmd("plugin","install","notes","包","--commit",rev,error="plugin_changed")
        cmd("plugin","install","notes","包","--commit",rev,"--approve",view["approval_sha256"])
        assert b"ORIGINAL_CONTENT" in cmd("skills","show","notes:guide",raw=True)
        assert b"LIVE_CONTENT" in file.read_bytes() and not (suite.workspace/"dangerous").exists()
        assert cmd("plugin","list")[0]["provenance"]["source"]["commit"]==rev
        passed("full Git object ID, working tree untouched, preview approval, directory traversal and ambiguous refs rejected")
        src=cmd("plugin","archive","包",raw=True)
        reg.body=src
        current=cmd("package","inspect","包")
        entry=dict(kind="archive",url=origin+"/notes",archive_sha256=sha(src),name="notes",sha256=current["sha256"])
        entries={"stable":entry,"pinned":dict(kind="git",path="包",commit=rev,name="notes",sha256=view["sha256"]),
            "working":dict(kind="directory",path="包",name="notes",sha256=current["sha256"])}
        def save():base.write(catalog,{"version":1,"entries":entries})
        save()
        assert len(cmd("plugin","catalog"))==3 and not reg.requests
        assert cmd("plugin","inspect","--catalog","pinned")["sha256"]==view["sha256"]
        opts=cmd("plugin","inspect","--catalog","stable")
        assert reg.requests==["/notes"] and opts["sha256"]==entry["sha256"]
        a=opts["approval_sha256"]
        cmd("plugin","upgrade","notes","--catalog","working","--approve",a,error="plugin_changed")
        reg.body=b"untrusted replacement"
        cmd("plugin","upgrade","notes","--catalog","stable","--approve",a,error="plugin_changed")
        reg.body=src
        cmd("plugin","upgrade","notes","--catalog","stable","--approve",a)
        assert b"LIVE_CONTENT" in cmd("skills","show","notes:guide",raw=True)
        cmd("plugin","rollback","notes")
        assert cmd("plugin","list")[0]["provenance"]["source"]["commit"]==rev
        assert b"ORIGINAL_CONTENT" in cmd("skills","show","notes:guide",raw=True)
        passed("trusted user catalog, dual hashes, substitution and stale archive rejection, rollback restores source and files")
        entry["url"]=origin+"/redirect";save()
        cmd("plugin","inspect","--catalog","stable",error="plugin_download_failed")
        assert "/moved" not in reg.requests
        entry["url"]=origin+"/notes"
        for bad in ("../escaped",".git/config","skills/x/../../bad","skills/guide/skill.MD"):
            obj=json.loads(src)
            obj["files"].append(dict(path=bad,base64=base64.b64encode(b"unused").decode()))
            reg.body=json.dumps(obj).encode()
            entry["archive_sha256"]=sha(reg.body);save()
            cmd("plugin","inspect","--catalog","stable",error="invalid_package_path")
        entry["archive_sha256"]=sha(src);reg.body=src;save()
        policy=suite.home/"policy.toml"
        policy.write_text("deny_origins=["+json.dumps(origin)+"]",encoding="utf8")
        previous=len(reg.requests)
        cmd("plugin","inspect","--catalog","stable",error="policy_denied")
        assert len(reg.requests)==previous
        policy.write_text("",encoding="utf8")
        assert not (suite.home/"engine/packages/escaped").exists()
        passed("archive paths and case collisions, no redirect or credential forwarding, origin denial before connection")
        if gui:
            p=subprocess.Popen(command+["ui","--no-open"],stdout=subprocess.PIPE)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(Path(__file__).with_name("catalog.cjs")),out,browser],input=url,capture_output=True,text=True,
                    encoding="utf8",errors="replace",timeout=160)
                if q.returncode:raise RuntimeError(q.stderr[-1800:].replace(url,"[local]"))
                p.wait(30)
                assert cmd("plugin","list")==[] and cmd("plugin","retained")==[]
                assert not (suite.home/"engine/packages/notes").exists()
                passed("Chromium desktop and phone, catalog install, uninstall and two-step cleanup")
            finally:
                if p.poll() is None:p.terminate();p.wait()
        suite.config("plugins=true\nhooks=true","workspace_write")
        cfg=suite.home/"config.toml"
        base_cfg=cfg.read_text(encoding="utf8")
        logfile=out/"hooks.jsonl"
        program="import json,sys;d=json.load(sys.stdin);f=open(sys.argv[1],'a',encoding='utf8');print(json.dumps(d),file=f);f.close()"
        events=["session_start","before_turn","before_tool","after_tool","after_turn","session_end"]
        def hook(event,prog=program):
            return f"[[hooks.{event}]]\ncommand="+json.dumps(sys.executable)+"\nargs="+json.dumps(["-I","-c",prog,str(logfile)])+"\n"
        def logs():return [json.loads(x) for x in logfile.read_text(encoding="utf8").splitlines()]
        cfg.write_text(base_cfg+"".join(map(hook,events)),encoding="utf8")
        t,_=suite.invoke("exec","PRIVATE_PROMPT","--format","json",steps=[("read_file",{"path":"calc.py"}),"FIRST"])
        tid=json.loads(t)["thread_id"]
        suite.invoke("resume",tid,"SECOND","--format","json",steps=["done"])
        suite.invoke("fork",tid,"THIRD","--format","json",steps=["done"])
        observed=logs()
        assert [r["event"] for r in observed]==events+[events[0],events[1],events[4],events[5]]*2,observed
        assert [r["source"] for r in observed if r["event"]=="session_start"]==["new","resume","fork"]
        assert len({r["run_id"] for r in observed if r["event"]=="session_end"})==3
        assert all(r["version"]==1 for r in observed) and "PRIVATE_PROMPT" not in str(observed)
        passed("six lifecycle events in order, thread versus run IDs, explicit new/resume/fork source and no raw user prompt")
        cfg.write_text(base_cfg+hook("session_start",program+";print(json.dumps({'decision':'deny'}))")+hook("session_end"),encoding="utf8")
        r,requests=suite.invoke("exec","must not dispatch","--format","json",expect=1)
        assert not requests and json.loads(r)["error"]["code"]=="hook_failed" and logs()[-1]["status"]=="failed"
        cfg.write_text(base_cfg+hook("session_start")+'tools=["read_file"]\n',encoding="utf8")
        cmd("doctor",error="invalid hook")
        passed("denied session_start prevents inference, session_end sees failure, invalid tool filters rejected")
    finally:
        reg.shutdown();reg.server_close();suite.server.shutdown();suite.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    p.add_argument("--no-browser",action="store_true")
    a=p.parse_args();run(a.binary.resolve(),a.evidence.resolve(),a.browser,not a.no_browser)
