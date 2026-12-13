"""Synthetic-only credentials and actual child environment checks on an isolated project."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys

spec=importlib.util.spec_from_file_location("fixture",Path(__file__).with_name("test-mainstream.py"))
fixture=importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture)

PROVIDER="CA_PRIVATE_SERVICE_TEST"
MCP="CA_AUXILIARY_TEST"
# Isolate the child probe from all actual credentials. Never print environment values.
MARKS={PROVIDER:fixture.protocol.FIXTURE_KEY, MCP:"fake.mcp.unique.1234",
       "CODEAGENT_MEDIA_LOCAL":"fake.media.unique.3813", "CODEAGENT_PR_OFFLINE":"fake.pr.unique.3155",
       "USER_PRIVATE_MARKER":"fake.custom.unique.8172"}
KEEP="""PATH PATHEXT SYSTEMROOT WINDIR COMSPEC SYSTEMDRIVE USERPROFILE HOMEDRIVE HOMEPATH
 HOME LOCALAPPDATA APPDATA TEMP TMP TMPDIR PROGRAMFILES PROGRAMFILES(X86) PROGRAMDATA
 PSMODULEPATH NUMBER_OF_PROCESSORS OS PROCESSOR_ARCHITECTURE LANG LC_ALL TERM""".split()
PROBE=r"""
import json,os,sys,subprocess
from pathlib import Path
mode=sys.argv[1]
root=Path(sys.argv[2])
marks=sys.argv[3:]
def measure(phase,extra=""):
    report={"phase":phase,"nonempty":[k for k in marks if os.environ.get(k)],
            "active_hook":os.environ.get("CODEAGENT_HOOK_ACTIVE")=="1"}
    if extra:report["input"]=extra
    with (root/(phase+".jsonl")).open("a",encoding="utf8") as stream:
        print(json.dumps(report),file=stream)
    if report["nonempty"]:sys.exit(67)
if mode=="hook":
    d=json.load(sys.stdin)
    assert d["version"]==1
    measure(mode,d["event"])
elif mode=="build":
    measure(mode)
    subprocess.run([sys.executable,"-I","-B",__file__,"nested",*sys.argv[2:]],check=True)
    print("BUILD_DONE")
elif mode.startswith("mcp"):
    for line in sys.stdin:
        d=json.loads(line)
        name=d["method"]
        if "id" not in d:continue
        if name=="initialize":
            measure(mode,name)
            value={"protocolVersion":d["params"]["protocolVersion"],"serverInfo":{"name":"local","version":"1"},"capabilities":{"tools":{}}}
        elif name=="tools/list":
            value={"tools":[{"name":"probe","description":"test environment","inputSchema":{"type":"object","properties":{}}}]}
        elif name=="tools/call":
            measure(mode,name)
            value={"content":[{"type":"text","text":"MCPSCOPE_OK"}]}
        else:value={}
        print(json.dumps({"jsonrpc":"2.0","id":d["id"],"result":value}),flush=True)
else:
    measure(mode)
    print("ENV_OK")
"""


def run(binary,evidence,guarded):
    evidence.mkdir(parents=True,exist_ok=False)
    suite=fixture.Suite(binary,evidence,"")
    home=suite.home
    suite.model.require_credential=True
    cfg=home/"config.toml"
    script=evidence/"probe.py"
    script.write_text(PROBE,encoding="utf8")
    env={k:v for k,v in os.environ.items() if k.upper() in KEEP}
    env.update(MARKS)
    env["NO_PROXY"]="127.0.0.1,localhost"
    exe=str(Path(sys.executable).resolve())
    report={"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"tests":[],
            "hosted_model_calls":0,"uses_synthetic_values_only":True}
    def passed(title):
        print("PASS",title,flush=True)
        report["tests"].append(title)
        fixture.write(evidence/"scopes.json",report)
    def probe(name):
        return ["-I","-B",str(script),name,str(evidence),*MARKS]
    def cmd(*params,steps=(),reject=False):
        suite.model.steps=list(steps)
        p=subprocess.run([binary,"--home",home,"-C",suite.workspace,*params],env=env,
                         capture_output=True,timeout=90)
        assert all(v.encode() not in p.stdout+p.stderr for v in MARKS.values()),"synthetic value in output"
        if reject:
            assert p.returncode!=0 and not suite.model.steps,params[0]
            assert "environment" in (p.stdout+p.stderr).decode("utf8","replace").lower()
            return
        assert p.returncode==0 and not suite.model.steps,(params[0],p.returncode,p.stdout[-250:],p.stderr[-240:])
        return json.loads(p.stdout)
    def config(features="",parts="",key=PROVIDER):
        suite.config("exec=true\n"+features,"workspace_write")
        cfg.write_text(cfg.read_text("utf8").replace("[provider]",f'[provider]\napi_key_env="{key}"')+parts,encoding="utf8")
    def read(name):
        rows=[json.loads(line) for line in (evidence/(name+".jsonl")).read_text("utf8").splitlines()]
        assert rows and all(not e["nonempty"] and e["active_hook"]==(name=="hook") for e in rows)
        return [e.get("input") for e in rows]
    try:
        config()
        assert cmd("config","explain")["config"]["provider"]["api_key_env"]==PROVIDER
        assert cmd("doctor")["provider"]["credential_present"]
        res=cmd("run",exe,*probe("manual"))
        assert "ENV_OK" in res["stdout"]["text"] and read("manual")==[None]
        fixture.write(home/"integrations.json",{"checkenv":{"command":exe,"args":probe("build")}})
        fixture.write(home/"checks.json",{"compile":{"kind":"build","integration":"checkenv"}})
        checks=cmd("verify","compile")
        assert checks["passed"]==1 and read("build")==read("nested")==[None]
        passed("synthetic secret present at service boundary, absent from manual program, named build and grandchild")
        config("hooks=true","".join(
            f'\n[[hooks.{event}]]\ncommand={json.dumps(exe)}\nargs={json.dumps(probe("hook"))}\ntimeout_ms=20000\n'
            for event in ("before_turn","after_turn")))
        result=cmd("exec","hook probe","--format","json",steps=["HOOK_RESPONSE"])
        assert result["status"]=="completed" and read("hook")==["before_turn","after_turn"]
        passed("credential required on the model transport, neither hook receives it and both see the recursion guard")
        for tag in ("mcp-native","mcp-managed"):
            local=f'\n[mcp_servers.local]\ncommand={json.dumps(exe)}\nargs={json.dumps(probe(tag))}\nenabled_tools=["probe"]\n'
            config("mcp=true",local)
            opts=["--max-tool-calls","2"] if tag=="mcp-managed" else []
            action=("call_mcp_tool",{"server":"local","name":"probe","arguments":{}}) if opts else ("mcp__local__probe",{})
            result=cmd("exec","stdio probe","--format","json",*opts,steps=[action,"OK"])
            assert result["status"]=="completed" and result["tool_calls"]==1 and "MCPSCOPE_OK" in str(suite.model.requests[-1])
            calls=read(tag)
            assert calls.count("tools/call")==1 and "initialize" in calls
            passed(tag+" child receives neither provider, unrelated server nor application credentials")
        config()
        command=("run_program",{"program":exe,"args":probe("metered")})
        result=cmd("exec","run environment check","--format","json","--max-tool-calls","1",steps=[command,"OK"])
        assert result["status"]=="completed" and read("metered")==[None]
        passed("metered model program receives only operational environment")
        if guarded:
            # Fail in config parsing, before running a tool or resolving any real values.
            for key in ("Lang","PATH","HOME","PSModulePath","GIT_AUTHOR_EMAIL","SHELL","TERM","SYSTEMROOT"):
                config(key=key)
                cmd("config","check",reject=True)
                config("mcp=true",f'\n[mcp_servers.sample]\nurl="http://127.0.0.1:1/mcp"\nbearer_token_env="{key}"\nenabled_tools=["probe"]\n')
                cmd("config","check",reject=True)
            passed("credential references cannot reuse operational environment names even with different casing")
        inspected=0
        for path in [*home.rglob("*"),evidence/"requests.jsonl"]:
            if path.is_file() and path.suffix.lower() in (".txt",".toml",".json",".jsonl",".log",".md"):
                data=path.read_bytes()
                assert all(v.encode() not in data for v in MARKS.values()),path.name
                inspected+=1
        assert inspected>=5
        report["files_scanned"]=inspected
        passed("synthetic values absent from diagnostic output, active traces, rollouts and model request bodies")
    finally:
        suite.server.shutdown()
        suite.server.server_close()


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    parser.add_argument("--guarded",action="store_true")
    args=parser.parse_args()
    run(args.binary.resolve(),args.evidence.resolve(),args.guarded)
