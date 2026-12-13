"""Exercise plugin formats, manifests, pinned dependencies, opt-in programs and version integrity."""
import argparse,hashlib,importlib.util,json,os,subprocess,sys,time
from pathlib import Path
spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

def check(binary,evidence,real):
    evidence.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,evidence,"")
    project=s.workspace
    report={"tests":[],"manifests":[],"model_calls":"scripted loopback only","sha256":hashlib.sha256(binary.read_bytes()).hexdigest()}
    def passed(title,**kw):
        report["tests"].append({"title":title,**kw})
        base.write(evidence/"plugins.json",report)
        print("PASS",title,flush=True)
    def cmd(*args,error=None,cwd=project,text=False):
        p=subprocess.run([str(binary),"--home",str(s.home),"-C",str(cwd),*args],capture_output=True,timeout=80)
        if error:
            assert p.returncode and error in (p.stdout+p.stderr).decode(errors="replace"),(p.stdout,p.stderr)
            return
        assert p.returncode==0,(p.stdout[:710],p.stderr[:280])
        return p.stdout.decode().strip() if text else json.loads(p.stdout)
    local=project/"pack"
    def write(rel,text):
        f=local/rel;f.parent.mkdir(exist_ok=True,parents=True);f.write_text(text,encoding="utf8")
        return f
    try:
        s.config("plugins=true\nexec=true\nsubagents=true\nmcp=true\nhooks=true","workspace_write")
        manifest=write("plugin.json",json.dumps({"name":"notes","version":"1.0.0","skills":"./skills/","agents":"./agents/","mcpServers":"./mcp.json",
            "commands":"./special/", "license":"MIT", "interface":{"displayName":"Notes"},
            "hooks":{"hooks":{"SessionStart":[],"SessionEnd":[],"Stop":[],"PostToolUse":[],"UserPromptSubmit":[],"before_tool":[]}},
            "lspServers":"./other.json","postinstall":"echo must-not-run > unsafe.txt"}))
        write("skills/guide/SKILL.md","---\nname: guide\ndescription: 'A guide'\n---\nPACK_GUIDE")
        write("agents/helper.md","---\nname: helper\ndescription: Verify logic\n---\nROLE_ID_PRIVATE")
        write("commands/summary.md","---\ndescription: Summarize changes\n---\nCOMMAND_CONTENT")
        write("hooks/hooks.json",json.dumps({"hooks":{"PreToolUse":[],"Unexpected":[]}}))
        write("mcp.json",json.dumps({"mcpServers":{"demo":{"type":"stdio","command":"never-execute"}}}))
        view=cmd("package","inspect","pack")
        assert view["format"]=="portable" and view["fields"]["postinstall"]=="unsupported" and not view["embedded_executables_enabled"]
        expected={"SessionStart":"session_start","SessionEnd":"session_end","PreToolUse":"before_tool","PostToolUse":"after_tool",
                  "UserPromptSubmit":"before_turn","Stop":"after_turn","before_tool":"before_tool"}
        assert view["hook_bindings"]==expected and view["hook_events"]=={**dict.fromkeys(expected,"requires_local_binding"),"Unexpected":"unsupported"}
        assert view["fields"]=={**dict.fromkeys(["name","version","skills","agents"],"supported"),
            "commands":"standard_directory_only","license":"metadata_only","interface":"metadata_only","hooks":"requires_local_binding",
            "mcpServers":"requires_local_binding","postinstall":"unsupported","lspServers":"unsupported"}
        report["compatibility"]={k:view[k] for k in ["format","fields","hook_events","hook_bindings","manifest_sha256","executes_install_scripts","embedded_executables_enabled"]}
        assert len(view["skills"])==len(view["commands"])==len(view["agents"])==1
        cmd("package","install","notes","pack")
        actual=cmd("plugins")["notes"]
        assert actual["sha256"]==view["sha256"]
        assert "COMMAND_CONTENT" in cmd("skills","show","notes:summary",text=True)
        assert "notes:helper" in cmd("package","diagnose")["roles"]
        assert not (project/"unsafe.txt").exists() and not cmd("doctor")["extensions"]["mcp"]
        passed("portable package report, namespaced skill/command/agent, no executable from a manifest")
        cmd("package","pin","notes")
        manifest.write_text(json.dumps({"name":"notes","version":"2"}))
        cmd("package","upgrade","notes","pack",error="package_pinned")
        cmd("package","unpin","notes")
        cmd("package","disable","notes")
        cmd("package","upgrade","notes","pack")
        assert not cmd("plugins") and cmd("package","list")[0]["package"]["version"]=="2"
        cmd("package","enable","notes")
        cmd("package","rollback","notes")
        assert cmd("plugins")["notes"]["version"]=="1.0.0"
        changed=Path(actual["root"])/"commands"/"summary.md"
        data=changed.read_bytes()
        try:
            changed.write_bytes(data+b" changed")
            cmd("plugins",error="plugin_integrity_error")
            assert "plugin_integrity_error" in str(cmd("package","diagnose"))
        finally:changed.write_bytes(data)
        passed("pin, disabled upgrade, rollback, tamper detection and recoverable diagnostics")
        (s.home/"integrations.json").write_text(json.dumps({
            "safe-hook":{"command":sys.executable,"args":["-c","import json,sys,os; d=json.load(sys.stdin); assert os.environ.get('CODEAGENT_HOOK_ACTIVE')=='1'; open('calls.log','a').write(d['tool']+'\\n')"]},
            "safe-server":{"command":sys.executable,"args":[str(Path(__file__).with_name("test-mcp.py").resolve()),"--stdio",str(evidence/"stdio.log")]}
        }))
        binding=s.home/"plugin-bindings.json"
        def bind(h):
            binding.write_text(json.dumps({"notes":{"sha256":h,"hooks":{"PreToolUse":["safe-hook"]},"mcp":{"echo":{"integration":"safe-server","enabled_tools":["echo"]}}}}))
        bind("0"*64)
        diag=cmd("package","diagnose")
        assert not diag["bindings"] and "plugin_binding_changed" in str(diag)
        bind(actual["sha256"])
        diag=cmd("doctor","--connections")
        assert diag["extensions"]["bindings"][0]["servers"]==["notes-echo"] and diag["extensions"]["programs"][0]["exists"]
        assert diag["connection_probes"]["mcp"]["notes-echo"]["tools"]==[{"name":"echo","schema_supported":True,"schema_error":None}]
        assert not diag["connection_probes"]["model_invoked"] and not s.model.requests
        passed("explicit local binding by package digest, stale binding inactive, live stdio schema diagnostics")
        spec2=importlib.util.spec_from_file_location("agents",Path(__file__).with_name("test-agents.py"))
        agents=importlib.util.module_from_spec(spec2);spec2.loader.exec_module(agents)
        def scenario(req,rid):
            names=base.protocol.tool_names(req["tools"])
            if "spawn_worker" not in names:
                assert "ROLE_ID_PRIVATE" in str(req) and "call_mcp_tool" not in names and "run_program" not in names
                return agents.respond(rid,"ROLE_READY")
            assert "ROLE_ID_PRIVATE" not in str(req) and "notes:helper" in str(req)
            n=sum(1 for i in req["input"] if i["type"]=="function_call_output")
            if not n:return agents.respond(rid,("call_mcp_tool",{"server":"notes-echo","name":"echo","arguments":{"text":"PACK_TOOL"}}))
            assert "MCP_ECHO PACK_TOOL" in str(req)
            if n==1:return agents.respond(rid,("spawn_worker",{"role":"notes:helper","task":"help"}))
            worker=json.loads(agents.output(req))
            if n==2:
                assert worker["role"]=="notes:helper"
                return agents.respond(rid,("wait_worker",{"id":worker["id"],"timeout_secs":60}))
            assert n==3 and worker["message"]=="ROLE_READY" and worker["status"]=="completed",worker
            return agents.respond(rid,"DONE")
        out,_=s.invoke("exec","plugin experiment","--format","json",steps=[scenario]*5)
        result=json.loads(out)
        assert result["message"]=="DONE" and result["team"]["workers"][0]["role"]=="notes:helper",result
        assert (project/"calls.log").read_text().splitlines()==["call_mcp_tool","spawn_worker","wait_worker"]
        passed("real program invocation, per-tool hook counts and isolated worker using packaged role")
        cmd("package","uninstall","notes")
        assert not cmd("plugins") and changed.exists()
        assert not cmd("package","diagnose")["bindings"]
        for root,name in [(".claude-plugin","claude"),(".codex-plugin","codex")]:
            d=project/name
            (d/root).mkdir(parents=True)
            base.write(d/root/"plugin.json",{"name":name,"version":"1","skills":"./skills/"})
            (d/"commands").mkdir(exist_ok=True)
            (d/"commands"/"m.md").write_text("test")
            assert cmd("package","inspect",name)["format"]==name
            cmd("package","install",name,name)
            assert cmd("plugins")[name]["format"]==name
        passed("uninstall preserves data and compatible Codex/Claude layout discovery")
        stash=changed.parents[2]
        assert cmd("package","retained")==[{"name":"notes","versions":2}]
        cmd("package","purge","claude",error="package_not_retained")
        cmd("package","enable","notes",error="unknown package")
        cmd("package","upgrade","notes","pack",error="unknown package")
        first=cmd("package","purge","notes")
        assert first["bytes"]==sum(f.stat().st_size for f in stash.rglob("*") if f.is_file())
        assert len(first["files"])==12 and changed.is_file()
        second=cmd("package","purge","notes")
        cmd("package","purge","notes","--approve",first["approval_sha256"],error="approval_required")
        changed.write_bytes(data+b" user")
        cmd("package","purge","notes","--approve",second["approval_sha256"],error="plugin_integrity_error")
        assert changed.read_bytes()==data+b" user"
        changed.write_bytes(data)
        extra=changed.parents[1]/"user"
        extra.mkdir()
        cmd("package","purge","notes",error="unmanaged_package_data")
        extra.rmdir()
        assert len(cmd("package","purge","notes")["files"])==12
        passed("retained versions, replay and drift prevention, active package and user directory protected")
        # Simulate a power loss directly after the durable inventory and one successful deletion.
        state=stash.parent/"registry.json"
        receipt=json.loads(state.read_bytes())
        receipt["notes"]["cleanup"]={k:first[k] for k in ("files","directories")}
        state.write_text(json.dumps(receipt),encoding="utf8")
        changed.unlink()
        cmd("package","install","notes","pack",error="cleanup_interrupted")
        partial=cmd("package","purge","notes")
        assert len(partial["files"])==11 and partial["interrupted"]
        result=cmd("package","purge","notes","--approve",partial["approval_sha256"])
        assert result["deleted"]==11 and result["removed_empty_parent"] and not stash.exists()
        assert cmd("package","retained")==[] and manifest.is_file() and binding.is_file()
        cmd("package","purge","notes","--approve",partial["approval_sha256"],error="unknown retained package")
        assert len(cmd("package","list"))==2
        passed("injected interrupted cleanup, remaining files confirmed again, other plugins, source and settings preserved")
        for path in real:
            info=cmd("package","inspect",".",cwd=path)
            assert info["fields"]["name"]=="supported" and not info["executes_install_scripts"] and not info["embedded_executables_enabled"]
            assert set(info["fields"].values())<={"supported","standard_directory_only","metadata_only","requires_local_binding","unsupported"}
            report["manifests"].append({k:info[k] for k in ["name","manifest_sha256","format","fields","hook_events","hook_bindings","version","files"]})
        if real:passed("read-only inspection of locally installed manifests, no code or plugin contents copied")
    finally:
        s.server.shutdown();s.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--example",type=Path,action="append",default=[])
    a=p.parse_args()
    check(a.binary.resolve(),a.evidence.resolve(),[x.resolve() for x in a.example])
