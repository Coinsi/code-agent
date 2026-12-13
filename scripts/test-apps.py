"""Inspect a real Chromium sandbox and exercise a real stdio server through workbench controls."""
import argparse,hashlib,json,sys,subprocess
from pathlib import Path
from urllib.parse import urlsplit
from urllib.request import Request,build_opener,ProxyHandler
from urllib.error import HTTPError
UI="""<!doctype html>
<html lang=en><meta charset=utf-8>
<style>body{font:18px system-ui;color:#19493b;padding:10px 16px}button{background:#15654d;color:white;border:0;border-radius:9px;padding:12px 22px;font:inherit}#msg{margin:12px 0}</style>
<h2>项目统计</h2>
<div id=msg>尚未连接</div>
<button id=update>刷新统计</button>
<p id=boundary></p>
<script>
const send=data=>parent.postMessage({jsonrpc:'2.0',...data},'*');
const msg=document.querySelector('#msg');
let count=0;
addEventListener('message',e=>{
 const p=e.data;
 if(p.id==='init'){
  if(p.result?.protocolVersion!=='2026-01-26')return;
  send({method:'ui/notifications/initialized'});
  send({method:'tools/call',id:'unexpected',params:{name:'unlisted',arguments:{}}});
  send({method:'ui/open-link',id:'link',params:{url:'https://example.invalid/'}});
 }
 if(p.id==='unexpected'&&p.error)document.body.dataset.denied='yes';
 if(p.id==='link'&&p.error)document.body.dataset.link='denied';
 if(p.method==='ui/notifications/tool-result')msg.textContent=p.params.content[0].text;
 if(Number.isInteger(p.id))msg.textContent=p.error?'已拒绝':p.result.content[0].text;
});
try{parent.sessionStorage.getItem('wrong');document.querySelector('#boundary').textContent='leak';}
catch{document.querySelector('#boundary').textContent='上层存储已隔离';}
document.querySelector('#update').onclick=()=>send({method:'tools/call',id:++count,params:{name:'counter',arguments:{value:10+count}}});
send({method:'ui/initialize',id:'init',params:{appInfo:{name:'test',version:'1'},appCapabilities:{},protocolVersion:'2026-01-26'}});
</script></html>"""

def stdio(directory):
    uri="ui://fixture/counter"
    for line in sys.stdin.buffer:
        req=json.loads(line)
        method=req["method"]
        if "id" not in req:continue
        p=req.get("params",{})
        if method=="initialize":
            assert p["capabilities"]["extensions"]["io.modelcontextprotocol/ui"]["mimeTypes"]==["text/html;profile=mcp-app"]
            result={"protocolVersion":"2025-11-25","serverInfo":{"name":"fixture","version":"1"},"capabilities":{"tools":{},"resources":{}}}
        elif method=="resources/read":
            assert p["uri"]==uri
            result={"contents":[{"uri":uri,"mimeType":"text/html;profile=mcp-app","text":(directory/"panel.html").read_text("utf8")}]}
        elif method=="tools/list":
            result={"tools":[{"name":"counter","inputSchema":{"type":"object","properties":{"value":{"type":"integer","minimum":0}},"additionalProperties":False},"_meta":{"ui":{"resourceUri":uri}}}]}
        elif method=="tools/call":
            assert p["name"]=="counter"
            n=p["arguments"].get("value",5)
            with (directory/"called.log").open("a",encoding="utf8") as f:f.write(str(n)+"\n")
            result={"content":[{"type":"text","text":"已检查 "+str(n)+" 项"}]}
        else:raise AssertionError(method)
        print(json.dumps({"jsonrpc":"2.0","id":req["id"],"result":result}),flush=True)

def drive(binary,evidence,browser):
    evidence.mkdir(parents=True,exist_ok=False)
    home=evidence/"home";root=evidence/"project"
    home.mkdir();root.mkdir()
    summary={"sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"tests":[]}
    def ok(label):
        print("PASS",label,flush=True)
        summary["tests"].append(label)
        (evidence/"apps.json").write_text(json.dumps(summary,indent=2,ensure_ascii=False),encoding="utf8")
    cfg='[sandbox]\nrequired=false\nnetwork=true\n[tools]\nexecution="workspace_write"\n[features]\nexec=true\nmcp=true\n'
    cfg+='\n[mcp_servers.counter]\napps=true\nenabled_tools=["counter"]\ncommand='+json.dumps(sys.executable)+'\nargs='+json.dumps([str(Path(__file__).resolve()),"--stdio",str(evidence)])+"\n"
    (home/"config.toml").write_text(cfg,encoding="utf8")
    panel=evidence/"panel.html"
    panel.write_text(UI,encoding="utf8")
    process=subprocess.Popen([binary,"--home",home,"-C",root,"ui","--no-open"],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    app=json.loads(process.stdout.readline())["url"]
    url=urlsplit(app)
    def api(method,args={},failure=None):
        endpoint="http://"+url.netloc+"/api"
        try:
            req=Request(endpoint,headers={"Content-Type":"application/json","Authorization":"Bearer "+url.fragment},data=json.dumps({"version":1,"method":method,"params":args}).encode())
            with build_opener(ProxyHandler({})).open(req,timeout=55) as r:data=json.load(r)
            assert not failure,method
            return data["result"]
        except HTTPError as err:
            data=err.read().decode("utf8")
            assert failure and failure in data,(err.code,data)
    try:
        opts={"server":"counter","tool":"counter"}
        info=api("app.open",opts)
        assert "html" not in info and info["src"].startswith("/embedded/")
        api("app.open",dict(opts,tool="other"),"policy_denied")
        panel.write_text(UI+" ",encoding="utf8")
        api("app.call",dict(opts,sha256=info["sha256"],arguments={}),"mcp_app_changed")
        assert not (evidence/"called.log").exists()
        ok("only allowlisted app, resource digest and current server revalidated")
        (home/"config.toml").write_text(cfg.replace("apps=true","apps=false"),encoding="utf8")
        api("app.open",opts,"policy_denied")
        (home/"config.toml").write_text(cfg,encoding="utf8")
        ok("disabled app refuses rendering")
        proc=subprocess.run(["node",str(Path(__file__).with_name("apps.cjs")),str(evidence),str(browser)],input=app,text=True,encoding="utf8",errors="replace",capture_output=True,timeout=180)
        log=(proc.stdout+proc.stderr).replace(app,"[app]")
        (evidence/"browser.log").write_text(log,encoding="utf8")
        assert proc.returncode==0,log[-1200:]
        assert (evidence/"called.log").read_text().splitlines()==["5","12"]
        ok("opaque sandbox, parent storage inaccessible, unsupported messages blocked, single-use view, deny then approve")
    finally:
        try:api("shutdown");process.wait(timeout=20)
        finally:
            if process.poll() is None:process.kill();process.wait()

if __name__=="__main__":
    if sys.argv[1]=="--stdio":stdio(Path(sys.argv[2]));sys.exit(0)
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    a=p.parse_args()
    drive(a.binary.resolve(),a.evidence.resolve(),a.browser.resolve(strict=True))
