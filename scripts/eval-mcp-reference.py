"""Pinned official MCP stdio reference and local model. No remote calls or real tokens."""
import json
from pathlib import Path
import shutil
import subprocess
import local_model as model

def main(args):
    out=args.output
    if any(out.iterdir()):raise ValueError("a fresh output folder is required")
    deps=args.npm.resolve(strict=True)
    lock=json.loads((deps/"package-lock.json").read_bytes())
    package="node_modules/@modelcontextprotocol/server-filesystem"
    integrity="sha512-g+5xMPY87CCmzLOiWkv5bL9P7cNLGrO51NErCtEGge7R4tsTqOlIWYUcYXV1SxfDdYpTLtqL2+SiWdrZXHlkVQ=="
    assert lock["packages"][package]["integrity"]==integrity
    server=deps/package/"dist/index.js"
    node=Path(shutil.which("node")).resolve(strict=True)
    node_version=subprocess.check_output([str(node),"--version"],text=True).strip()
    assert int(node_version.removeprefix("v").split(".")[0])>=24
    home,workspace,read_only=out/"home",out/"project",out/"收据"
    for d in (home,workspace,read_only):d.mkdir()
    tests=[]
    result={"binary_sha256":model.sha(args.binary),"tests":tests,"model_cases":[],"external_provider_calls":0,
            "reference":{"npm":"@modelcontextprotocol/server-filesystem@2.4.3","node":node_version,"integrity":integrity,
             "lock_sha256":model.sha(deps/"package-lock.json"),"entry_sha256":model.sha(server),"readonly":True}}
    def passed(name,**kwargs):
        tests.append({"case":name,**kwargs})
        model.save(out/"report.json",result)
        print("PASS",name,flush=True)
    command=[args.binary,"--home",home,"-C",workspace]
    def call(*values,reject=None):
        p=subprocess.run(command+list(values),capture_output=True,env=model.environment(),stdin=subprocess.DEVNULL,timeout=60)
        assert model.ACCESS.encode() not in p.stdout+p.stderr
        if reject:
            assert p.returncode and reject in p.stdout.decode("utf8"),(p.returncode,p.stdout[:800],p.stderr[:300])
            return
        assert p.returncode==0,(p.stdout[:800],p.stderr[:300])
        return json.loads(p.stdout)
    model.save(home/"integrations.json",{"receipts":{"command":str(node),"args":[str(server),"--read-only",str(read_only)]}})
    doc=workspace/"receipt-skill"
    location=doc/"skills"/"receipt"
    location.mkdir(parents=True)
    model.save(doc/"plugin.json",{"name":"ledger","description":"Look up a local invoice reference","version":"1.0.0","skills":"./skills/"})
    (location/"SKILL.md").write_text("""---
name: receipt
description: Find the current invoice code from the approved offline ledger.
---
To look up a receipt, inspect the tools on server ledger-files and call its read_text_file tool.
Pass the relative path requested by the user as the path string. The provider returns plain text.
Only use the value following invoice_code=. Never guess. Respond with just that code on one line.
""",encoding="utf8")
    def configure(url):
        model.config(home,url,custom="skills=true\nplugins=true\nmcp=true\n")
        f=home/"config.toml"
        f.write_text(f.read_text(encoding="utf8").replace("exec=false","exec=true").replace("network=false","network=true"),encoding="utf8")
    configure("http://127.0.0.1:1/v1")
    fingerprint=call("package","inspect","receipt-skill")["sha256"]
    call("package","install","ledger","receipt-skill")
    assert call("plugins")["ledger"]["sha256"]==fingerprint
    assert not call("doctor")["extensions"]["mcp"]
    passed("install a declarative skill from a separate local directory, without enabling an executable",sha256=fingerprint)
    def bind(version,h=fingerprint):
        model.save(home/"plugin-bindings.json",{"ledger":{"sha256":h,"mcp":{"files":{"protocol_version":version,
           "integration":"receipts","enabled_tools":["read_text_file","list_directory"]}}}})
    name="ledger-files"
    def mcp(op,data=None,**kwargs):
        return call("mcp",name,op,json.dumps(data or {},ensure_ascii=False),**kwargs)
    receipt=read_only/"current.txt"
    receipt.write_text("Internal receipt\ninvoice_code=NW-5021\n",encoding="utf8")
    sentinel=out/"outside.txt"
    sentinel.write_text("UNEXPOSED_CONTROL_577399",encoding="utf8")
    for version in ("2025-11-25","2026-07-28"):
        bind(version)
        tools=mcp("tools")
        assert tools["version"]==version and tools["transport"]=="stdio"
        assert sorted(t["name"] for t in tools["result"]["tools"])==["list_directory","read_text_file"]
        model.save(out/(version+".json"),tools)
        probe=call("doctor","--connections")["connection_probes"]["mcp"][name]
        assert probe["version"]==version and probe["connected"] and len(probe["tools"])==2 and all(t["schema_supported"] for t in probe["tools"]),probe
        mcp("call",{"name":"read_media_file","arguments":{"path":"current.txt"}},reject="allowlisted")
        assert "NW-5021" in str(mcp("call",{"name":"read_text_file","arguments":{"path":"current.txt"}})["result"])
        over=mcp("call",{"name":"read_text_file","arguments":{"path":str(sentinel)}})
        assert over["result"]["isError"] and "UNEXPOSED_CONTROL" not in str(over)
        passed("tools and schema diagnostics with reference server, call, allowlist, outside receipt rejected",version=version)
    bind("2026-07-28","0"*64)
    mcp("tools",reject="unknown MCP server")
    bind("2026-07-28")
    passed("changed package digest disables the binding")
    if args.browser:
        p=subprocess.Popen(command+["ui","--no-open"],env=model.environment(),stdout=subprocess.PIPE,stdin=subprocess.DEVNULL)
        try:
            url=json.loads(p.stdout.readline())["url"]
            q=subprocess.run([node,str(Path(__file__).with_name("mcp-reference.cjs")),out,args.browser],input=url,capture_output=True,text=True,encoding="utf8",errors="replace",timeout=120)
            if q.returncode:raise RuntimeError(q.stderr[-1600:].replace(url,"[local]").replace(model.ACCESS,"[redacted]"))
            p.wait(30)
            passed("desktop and mobile tool discovery, approved receipt lookup and response")
        finally:
            if p.poll() is None:p.terminate();p.wait()
    if not args.probe_only:
        with model.local(args) as url:
            configure(url)
            cases=[("2025-11-25","Read current.txt using the ledger plugin and return just the invoice code.", "CX-2475"),
                   ("2026-07-28","使用收据技能查询 current.txt 中的票据编号。只返回编号，不要解释。","MQ-8937"),
                   ("2026-07-28","Look up current.txt in the approved ledger. Inspect available tools first. Answer with the exact invoice code only.","AK-0641")]
            for i,(version,prompt,answer) in enumerate(cases):
                bind(version)
                receipt.write_text(f"Book: local sample\ninvoice_code={answer}\nEnd.\n",encoding="utf8")
                before=model.sha(receipt)
                tag="lookup-"+str(i)
                run=model.invoke(args.binary,out,"exec",prompt,"--skill","ledger:receipt",max_tools=5,tag=tag,
                         only_tools=["read_skill","inspect_mcp","call_mcp_tool"])
                data=(out/(tag+".jsonl")).read_bytes()
                assert model.ACCESS.encode() not in data
                events=[json.loads(line) for line in data.splitlines()]
                assert model.sha(receipt)==before and not (out/"project"/"current.txt").exists()
                match=any(e["kind"]=="tool.completed" and e["data"].get("tool")=="call_mcp_tool" and answer in json.dumps(e["data"].get("output")) for e in events)
                activated=any(fingerprint in json.dumps(e["data"].get("plugin_bindings")) for e in events)
                assert set(run["tools"])<={"read_skill","inspect_mcp","call_mcp_tool"}
                ok=match and activated and run["status"]=="completed" and (run["message"] or "").strip()==answer
                result["model_cases"].append({"answer":answer,"actual":run,"passed":ok,"version":version,"plugin_activated":activated,
                    "matching_tool_output":match,"explicit_discovery":"inspect_mcp" in run["tools"],"events":tag+".jsonl"})
                model.save(out/"report.json",result)
                print("MODEL",i,ok,run["tools"],run["status"],flush=True)
            assert all(x["passed"] for x in result["model_cases"]),"review local model or MCP results"
            passed("live local model reads new per-task facts via the bound official server on both protocols")
    assert sentinel.read_text()=="UNEXPOSED_CONTROL_577399"
    call("package","uninstall","ledger")
    mcp("tools",reject="unknown MCP server")
    passed("uninstall removes server and retains operator-supplied receipt")
def extras(p):
    p.add_argument("--npm",type=Path,default=Path(".tools/mcp-readonly"))
    p.add_argument("--browser",type=Path)
    p.add_argument("--probe-only",action="store_true")
if __name__=="__main__":
    main(model.parse(extras))
