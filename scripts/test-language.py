"""Real TypeScript and Python navigation, Unicode offsets, push/pull diagnostics and UI."""
import argparse,hashlib,importlib.util,json,os,subprocess,sys,time,shutil
from pathlib import Path

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

def fake():
    def receive():
        line=sys.stdin.buffer.readline()
        if not line:sys.exit()
        n=int(line.decode().split(":")[-1])
        assert not sys.stdin.buffer.readline().strip()
        return json.loads(sys.stdin.buffer.read(n))
    def send(**msg):
        raw=json.dumps(dict(jsonrpc="2.0",**msg)).encode()
        sys.stdout.buffer.write(("Content-Length: %s\r\n\r\n"%len(raw)).encode()+raw)
        sys.stdout.buffer.flush()
    msg=receive()
    send(method="workspace/configuration",params={"items":[{"section":"editor.tabSize"}]},id=1)
    assert receive()["result"]==[2]
    send(id=msg["id"],result={"capabilities":{"diagnosticProvider":{"identifier":"check"}}})
    while True:
        msg=receive()
        if msg.get("method")=="textDocument/didOpen":
            uri=msg["params"]["textDocument"]["uri"]
        if msg.get("method")=="shutdown":send(id=3,result=None)
        if msg.get("method")=="exit":return
        if msg.get("method")=="textDocument/diagnostic":
            assert msg["params"]["identifier"]=="check"
            send(method="workspace/applyEdit",params={"edit":{"changes":{}}},id=2)
            assert receive()["result"]["applied"] is False
            span={"start":{"line":0,"character":1},"end":{"line":0,"character":2}}
            send(method="textDocument/publishDiagnostics",params={"uri":uri,"version":0,"diagnostics":[{"message":"stale","range":span}]})
            send(id=2,result={"kind":"full","items":[{"message":"real_issue","severity":1,"range":span}]})
        if msg.get("method")=="textDocument/definition":
            span={"start":{"line":1,"character":2},"end":{"line":1,"character":5}}
            send(id=2,result=[{"uri":uri,"range":span},{"uri":"file:///outside","range":span}])

def drive(binary,evidence,packages,browser,gui):
    evidence.mkdir(parents=True,exist_ok=False)
    f=base.Suite(binary,evidence,"")
    report={"tests":[],"binary":hashlib.sha256(binary.read_bytes()).hexdigest(),"hosted_model_calls":0}
    f.config("exec=true\npatch=true","workspace_write")
    def passed(test):
        report["tests"].append(test)
        base.write(evidence/"language.json",report);print("PASS",test,flush=True)
    def lsp(server,op,path,*opts,ok=True):
        out=f.invoke("lsp",server,op,path,*opts,expect=0 if ok else 1)[0]
        return json.loads(out) if ok else out
    node=shutil.which("node")
    assert node
    scripts={"py":packages/"pyright/langserver.index.js","ts":packages/"typescript-language-server/lib/cli.mjs"}
    servers={}
    commands={}
    for key,file in scripts.items():
        assert file.is_file(),file
        commands[key]={"command":node,"args":[str(file),"--stdio"]}
        servers[key]={"integration":key,"extensions":[key],"model":key=="ts"}
    servers["ts"]["options"]={"tsserver":{"path":str(packages/"typescript/lib/tsserver.js")}}
    for dep in ["pyright","typescript","typescript-language-server"]:
        report[dep]=json.loads((packages/dep/"package.json").read_bytes())["version"]
    commands["pull"]={"command":sys.executable,"args":["-I","-B",str(Path(__file__).resolve()),"--fake"]}
    commands["broken"]={"command":sys.executable,"args":["-I","-B","-c","import sys;sys.exit(7)"]}
    servers["pull"]={"integration":"pull","extensions":["py"],"settings":{"editor":{"tabSize":2}}}
    base.write(f.home/"integrations.json",commands)
    base.write(f.home/"language-servers.json",servers)
    base.write(f.workspace/"tsconfig.json",{"compilerOptions":{"strict":True,"target":"es2020"},"include":["*.ts"]})
    base.write(f.workspace/"pyrightconfig.json",{"typeCheckingMode":"basic","include":["sample.py"]})
    try:
        for lang in ["py","ts"]:
            name="sample."+lang
            file=f.workspace/name
            head="def double(value: int) -> int:\n    return value * 2\n" if lang=="py" else "function double(value: number): number {\n    return value * 2; }\n"
            line='tag = "🚆"; item = double(3)' if lang=="py" else 'const tag = "🚆"; const item = double(3);'
            error='bad: int = "text"' if lang=="py" else 'const bad: number = "text";'
            raw=head+line+"\n"+error+"\n"
            file.write_bytes(raw.encode())
            version=hashlib.sha256(file.read_bytes()).hexdigest()
            pos=str(len(line[:line.index("double")+1].encode("utf-16-le"))//2)
            where=["--line","2","--column",pos,"--sha256",version]
            for op in ["symbols","definition","references","hover","diagnostics"]:
                ans=lsp(lang,op,name,*where)
                assert ans["content_sha256"]==version and ans["position_encoding"]=="utf-16"
                entries=ans["entries"]
                if op=="symbols":assert any(v["label"]=="double" for v in entries),ans
                elif op=="hover":assert "double" in ans.get("hover",""),ans
                elif op=="diagnostics":
                    assert any(v["severity"]==1 and v["line"]==3 for v in entries),ans
                    report[lang+"_diagnostic_mode"]=ans["transport"]
                else:
                    assert [e["path"] for e in entries if e["line"]==0]==[name],ans
                    if op=="references":assert any(e["line"]==2 for e in entries),ans
            file.write_bytes(raw.replace('"text"',"42").encode())
            assert "lsp_stale" in lsp(lang,"symbols",name,*where,ok=False)
            assert not [e for e in lsp(lang,"diagnostics",name)["entries"] if e["severity"]==1]
            passed(lang+" real symbols, definitions, references, hover, diagnostics, post-edit refresh, stale digest")
        pos=str(len(line[:line.index("🚆")].encode("utf-16-le"))//2+1)
        assert "UTF-16" in lsp("ts","definition","sample.ts","--line","2","--column",pos,ok=False)
        assert "integration_not_configured" in lsp("missing","hover","calc.py",ok=False)
        assert "lsp_disconnected" in lsp("broken","symbols","calc.py",ok=False)
        data=lsp("pull","diagnostics","calc.py")
        assert data["transport"]=="pull" and [v["label"] for v in data["entries"]]==["real_issue"]
        assert lsp("pull","definition","calc.py")["omitted_locations"]==1
        (f.home/"policy.toml").write_text('deny_paths=["sample.ts"]\n')
        assert "policy_denied" in lsp("ts","symbols","sample.ts",ok=False)
        (f.home/"policy.toml").unlink()
        passed("typed request routing, reject server edits, filter stale notifications and external locations, invalid position and startup failures")
        command=("language_query",{"path":"sample.ts","operation":"definition","server":"ts","line":2,"column":int(where[3])})
        out,req=f.invoke("exec","resolve","--max-tool-calls","2","--format","ndjson",steps=[command,"done"])
        event=next(e["data"] for e in map(json.loads,out.splitlines()) if e["kind"]=="tool.completed")
        assert event["success"] and json.loads(event["output"])["entries"][0]["line"]==0,event
        assert "language_query" in base.protocol.tool_names(req[0]["tools"])
        out,req=f.invoke("plan","look","--format","json",steps=["done"])
        assert "language_query" not in base.protocol.tool_names(req[0]["tools"])
        f.config("exec=true\npatch=true","workspace_write",strict=True)
        out,req=f.invoke("exec","resolve","--max-tool-calls","2","--format","json",steps=[command],expect=3)
        assert json.loads(out)["status"]=="approval_required"
        passed("model allowlist per server, metered work tool, no host launch in plan or strict headless mode")
        if gui:
            env={k:v for k,v in os.environ.items() if k not in ("OPENAI_API_KEY","ANTHROPIC_API_KEY","CODEAGENT_API_KEY")}
            env["NO_PROXY"]="localhost,127.0.0.1"

            p=subprocess.Popen([binary,"--home",f.home,"-C",f.workspace,"ui","--no-open"],stdout=subprocess.PIPE,env=env)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(Path(__file__).with_name("language.cjs")),evidence,browser],input=url,capture_output=True,text=True,
                 encoding="utf8",errors="replace",timeout=130,env=env)
                if q.returncode:
                    import re
                    raise RuntimeError(re.sub(r"[a-f0-9]{64}","[private]",q.stderr[-1400:]))
                p.wait(30)
                assert "42" in (f.workspace/"sample.ts").read_text(encoding="utf8")
                passed("Chromium language server symbols, location navigation, mobile and desktop")
            finally:
                if p.poll() is None:p.terminate();p.wait()
    finally:f.server.shutdown();f.server.server_close()

if __name__=="__main__":
    if sys.argv[1:]==["--fake"]:fake();sys.exit()
    p=argparse.ArgumentParser()
    p.add_argument("--packages",type=Path,default=Path(".tools/language-servers/node_modules"))
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    p.add_argument("--no-browser",action="store_true")
    a=p.parse_args();drive(a.binary.resolve(),a.evidence.resolve(),a.packages.resolve(),a.browser,not a.no_browser)
