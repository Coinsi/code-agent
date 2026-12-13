"""CLI configuration and argument envelopes. No model, external traffic or real secrets."""
import argparse
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
import tomllib
import sys

ROOT=Path(__file__).resolve().parents[1]

def test(binary, out, browser, schema):
    out.mkdir(parents=True,exist_ok=False)
    cwd=out/"工程 空间"
    cwd.mkdir()
    home=out/"专用 配置"
    private="SYNTHETIC_EXAMPLE_NOT_A_KEY_702"
    env={**os.environ,"CODEAGENT_CLI_OFFLINE_SECRET":private}
    cmd=[binary,"--home",home,"-C",cwd]
    tests=[]
    build=None
    def passed(title):
        tests.append(title)
        report={"tests":tests,"build":build,"sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"provider_requests":0}
        (out/"cli.json").write_text(json.dumps(report,ensure_ascii=False,indent=2)+"\n",encoding="utf8")
        print("PASS",title,flush=True)
    def run(*args,code=0,plain=False):
        p=subprocess.run(cmd+list(args),env=env,capture_output=True,input=b"",timeout=30)
        assert private.encode() not in p.stdout+p.stderr,"synthetic secret leaked"
        assert p.returncode==code,(args[0],p.returncode,p.stdout[:450],p.stderr[:130])
        raw=p.stdout.decode("utf8")
        if plain:return raw
        assert not p.stderr,(args[0],p.stderr[:200])
        return json.loads(raw)
    build=run("build-info")
    assert "codeagent "+build["version"] in run("--version",plain=True)
    assert build["schema"]==build["protocol"]==1 and build["inputs"]>=100 and build["profile"] in ("release","debug")
    assert build["rustc"].startswith("rustc ") and build["rust_version"] and build["target"] and build["host"]
    assert build["upstream_commit"]==json.loads((ROOT/"upstream.lock.json").read_bytes())["commit"]
    assert build["lock_sha256"]==hashlib.sha256((ROOT/"Cargo.lock").read_bytes()).hexdigest()
    assert re.fullmatch(r"[a-f0-9]{64}",build["source_sha256"]) and not home.exists()
    passed("build identity includes locked sources, target and upstream commit before configuration")
    assert "config" in run("--help",plain=True)
    assert "exit" not in run("config","profiles")
    assert run("config","check")["profiles"][0]["profile"] is None
    assert not home.exists()
    document=run("config","schema")
    example=run("config","example",plain=True)
    assert document==json.loads((ROOT/"config.schema.json").read_bytes())
    assert example.replace("\r\n","\n")== (ROOT/"config.example.toml").read_text(encoding="utf8")
    if schema:
        import fastjsonschema
        validate=fastjsonschema.compile(document)
        validate(tomllib.loads(example))
        for bad in ({"features":{"future":True}}, {"provider":{"api_key":"forbidden"}},
                    {"mcp_servers":{"bad":{"enabled_tools":["all"]}}},
                    {"hooks":{"before_turn":[{"command":"program","tools":["write"]}]}},
                    {"profiles":{"!bad":{}}},{"provider":{"max_retries":5}}):
            try:validate(bad)
            except fastjsonschema.JsonSchemaException:pass
            else:raise AssertionError(bad)
    passed("model-free help, version, defaults, embedded template and schema"+(" validated with Draft 7" if schema else ""))
    for f in (["--format=json"],["--format","ndjson"],["--json"]):
        for bad in (["--unknown-"+private],["--max-tokens","-1"],["--repair-attempts","3"],["--only-tool","read_file","--no-tools"]):
            result=run("exec",private,*bad,*f,code=2)
            if f[0]!="--format=json":
                assert result["seq"]==1 and result["kind"]=="run.failed" and result["event_id"]
                result=result["data"]
            assert result["status"]=="failed" and result["error"]["code"]=="invalid_arguments"
    assert not home.exists()
    passed("12 invalid command lines return exit 2 and one machine record without echoing argv")
    home.mkdir()
    config=home/"config.toml"
    config.write_text("[provider]\napi_key="+json.dumps(private)+"\n",encoding="utf8")
    assert run("config","check",code=1)["error"]["code"]=="invalid_configuration"
    assert run("config","schema")==document and run("build-info")==build
    assert run("config","example",plain=True)==example
    config.write_bytes(b"#"* (1024*1024+1))
    assert run("config","check",code=1)["error"]["code"]=="invalid_configuration"
    passed("invalid TOML fails closed and secrets stay out of errors, recovery commands work with a broken config")
    global_cfg="""
[provider]
model="base"
base_url="http://127.0.0.1:1/v1"
api_key_env="CODEAGENT_CLI_OFFLINE_SECRET"
[sandbox]
required=false
[tools]
execution="workspace_write"
[features]
patch=true
[profiles.inspect.features]
exec=true
[profiles.inspect.provider]
model="inspect-only"
[profiles.inspect.tools]
execution="read_only"
"""
    config.write_text(global_cfg,encoding="utf8")
    project=cwd/".codeagent"/"config.toml"
    project.parent.mkdir()
    project.write_text("[profiles.inspect.features]\npatch=false\n[profiles.unsafe.features]\nexec=true\n",encoding="utf8")
    assert run("config","check")["status"]=="valid"
    failed=run("config","check","--all",code=1)
    assert "unsafe" in failed["error"]["message"] and failed["error"]["code"]=="invalid_configuration"
    project.write_text("[profiles.inspect.features]\npatch=false\n[profiles.quiet.tools]\nexecution='disabled'\n",encoding="utf8")
    assert run("doctor")["build"]==build
    profiles=run("--profile","inspect","config","profiles")
    assert profiles=={"inspect":{"global":True,"project":True,"active":True},"quiet":{"global":False,"project":True,"active":False}}
    checked=run("config","check","--all")
    assert not checked["runtime_checked"] and not checked["connectivity_checked"] and len(checked["profiles"])==3
    assert run("--profile","missing","config","check",code=1)["error"]["code"]=="profile_not_found"
    effective=run("config","explain","--profile","inspect")
    assert effective["config"]["provider"]["model"]=="inspect-only"
    assert effective["config"]["tools"]["execution"]=="read_only" and not effective["config"]["features"]["patch"]
    assert len(list(home.iterdir()))==1 and config.read_text(encoding="utf8")==global_cfg
    if schema:
        validate(tomllib.loads(global_cfg))
        validate(tomllib.loads(project.read_text(encoding="utf8")))
    passed("both profile layers, dormant unsafe override rejected, effective settings inspected without creating state")
    messages=[{"jsonrpc":"2.0","id":i+1,"method":name,"params":arg} for i,(name,arg) in enumerate(
     [("hello",{"version":1}),("settings.profiles",{}),("settings.check",{"all":True})])]
    q=subprocess.run(cmd+["serve","rpc"],env=env,input=b"\n".join(json.dumps(m).encode() for m in messages)+b"\n",capture_output=True,timeout=30)
    assert q.returncode==0 and private.encode() not in q.stdout+q.stderr
    hello,info,check=[json.loads(line)["result"] for line in q.stdout.splitlines()]
    assert "settings.check" in hello["capabilities"] and not info["inspect"]["active"] and check==checked
    passed("versioned RPC exposes read-only profile inventory and matching checks")
    if browser:
        (home/"policy.toml").write_text('deny_paths=["private/**"]\n',encoding="utf8")
        p=subprocess.Popen(cmd+["--profile","inspect","ui","--no-open"],stdout=subprocess.PIPE,env=env)
        try:
            url=json.loads(p.stdout.readline())["url"]
            q=subprocess.run(["node",str(Path(__file__).with_name("cli.cjs")),out,browser],input=url,capture_output=True,text=True,encoding="utf8",errors="replace",timeout=145)
            if q.returncode:raise RuntimeError(q.stderr[-1700:].replace(url,"[local]").replace(private,"[redacted]"))
            p.wait(30)
            assert config.read_text(encoding="utf8")==global_cfg
            passed("browser profile mode shows the actual effective values, prevents editing and checks all profiles")
        finally:
            if p.poll() is None:p.terminate();p.wait()


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path)
    p.add_argument("--validate-schema",action="store_true")
    a=p.parse_args();test(a.binary.resolve(),a.evidence.resolve(),a.browser,a.validate_schema)
