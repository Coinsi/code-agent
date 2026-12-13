"""Replay local browser steps in a fresh Chromium profile and verify exact rendered state."""
import argparse,json,os,hashlib,shutil,subprocess,threading,http.server
from pathlib import Path

def drive(binary,evidence,playwright,browser):
    evidence.mkdir(parents=True,exist_ok=False)
    home=evidence/"home";root=evidence/"project"
    home.mkdir();root.mkdir()
    summary={"sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"tests":[]}
    def mark(title,**kw):
        print("PASS",title,flush=True)
        summary["tests"].append({"case":title,**kw})
        (evidence/"flows.json").write_text(json.dumps(summary,indent=2,ensure_ascii=False),encoding="utf8")
    def write(path,data):
        path.write_text(data if isinstance(data,str) else json.dumps(data,ensure_ascii=False),encoding="utf8")
    def invoke(*args,status=0):
        p=subprocess.run([binary,"--home",home,"-C",root,*args],capture_output=True,timeout=120)
        assert p.returncode==status,(p.stdout[:700],p.stderr[:380])
        return json.loads(p.stdout)
    def run(flow,host="static",status=0):
        write(root/"flow.json",flow)
        preview=invoke("browser-flow",host,"flow.json")
        assert "sha256" in preview and preview["plan"]["steps"] is not None
        return invoke("browser-flow",host,"flow.json","--approve",preview["sha256"],status=status)
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            self.server.calls.append(self.path)
            self.send_response(200)
            self.send_header("content-type","text/html;charset=utf-8")
            self.end_headers()
            self.wfile.write(b'<h1>hello local</h1><p id="state">fresh</p><script>if(document.cookie)document.querySelector("p").textContent="saved";document.cookie="local=ok";</script>')
        def log_message(self,*args):pass
    server=http.server.ThreadingHTTPServer(("127.0.0.1",0),Handler)
    server.calls=[]
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        origin=f"http://127.0.0.1:{server.server_port}"
        config='[sandbox]\nrequired=false\nnetwork=true\n[tools]\nexecution="workspace_write"\n[features]\nexec=true\n'
        write(home/"config.toml",config)
        options={"node":str(Path(shutil.which("node")).resolve()),"playwright":str(playwright),"browser":str(browser)}
        write(home/"browsers.json",{"static":options,"local":dict(options,origin=origin)})
        write(root/"start.html",'<meta charset="utf-8"><link rel="stylesheet" href="./style.css"><input id="q"><button>打开</button><script src="app.js"></script>')
        write(root/"app.js","console.log('loaded');document.querySelector('button').onclick=()=>{sessionStorage.setItem('value',document.querySelector('#q').value);location.href='./next.html'}")
        write(root/"style.css","button{background-color:green}")
        write(root/"next.html",'<meta charset="utf-8"><h1></h1><script>document.querySelector("h1").textContent=sessionStorage.getItem("value"); console.warn("navigation complete");fetch("/undeclared.json");fetch("'+origin+'/private").catch(()=>{});</script>')
        write(root/"undeclared.json",{"test":"not for page"})
        flow={"version":1,"entry":"start.html","assets":["style.css","app.js","next.html"],"width":700,"height":480,
            "steps":[{"op":"fill","selector":"#q","value":"这是实际输入 ✓"},{"op":"click","selector":"button"},{"op":"path","value":"/next.html"},{"op":"text","selector":"h1","value":"实际输入"}]}
        out=run(flow)
        assert out["status"]=="completed" and out["path"]=="/next.html" and out["steps"][-1]["text"]=="这是实际输入 ✓",out
        assert "navigation complete" in str(out["console"]) and "/undeclared.json" in out["blocked"] and not server.calls,out
        shot=subprocess.check_output([binary,"--home",home,"-C",root,"artifact","get",out["screenshot"]["sha256"]])
        assert shot.startswith(b"\x89PNG") and len(shot)>600
        (evidence/"final.png").write_bytes(shot)
        mark("allowlisted local assets, CSS, form, navigation, text, console, blocked request, PNG artifact",result=out)
        write(root/"app.js","changed")
        err=invoke("browser-flow","static","flow.json","--approve",out["plan_sha256"],status=1)
        assert "browser_plan_changed" in str(err),err
        bad=[dict(flow,steps=[{"op":"eval","value":"1"}]),dict(flow,assets=["../private.js"]),dict(flow,steps=[{"op":"click"}])]
        for plan in bad:
            write(root/"flow.json",plan)
            assert invoke("browser-flow","static","flow.json",status=1)["status"]=="failed"
        mark("stale asset consent, traversal, invalid step and arbitrary script rejected")
        plan={"version":1,"entry":"/","steps":[{"op":"text","selector":"#state","value":"fresh"}]}
        for i in range(2):
            out=run(plan,"local")
            assert out["status"]=="completed" and "fresh" in out["text"],out
        assert server.calls.count("/")==2 and "/private" not in server.calls
        mark("trusted loopback app and fresh cookies on each run")
        out=run(dict(plan,timeout_ms=800,steps=[{"op":"click","selector":"#missing"}]),"local",status=1)
        assert out["status"]=="failed" and not out["steps"][0]["ok"] and "screenshot" in out,out
        mark("failed selector has nonzero exit, exact step and screenshot",result=out)
        write(home/"config.toml",config.replace("exec=true","exec=false"))
        assert "policy_denied" in str(invoke("browser-flow","local","flow.json",status=1))
        mark("untrusted project cannot invoke browser")
    finally:
        server.shutdown();server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    p.add_argument("--playwright",type=Path,default=Path.home()/".cache/codex-runtimes/codex-primary-runtime/dependencies/node/node_modules/playwright/index.js")
    a=p.parse_args()
    drive(a.binary.resolve(),a.evidence.resolve(),a.playwright.resolve(strict=True),a.browser.resolve(strict=True))
