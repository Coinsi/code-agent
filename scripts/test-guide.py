"""Exercise the checked-in Chinese guides without executing prose or commands from Markdown."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT=Path(__file__).resolve().parent.parent

def blocks(source,language):
    return re.findall("^```"+language+r"\n(.*?)^```$",source,re.S|re.M)

def test(binary,out):
    out.mkdir(parents=True,exist_ok=False)
    cwd=out/"入门测试"
    home=out/"数据目录"
    cwd.mkdir()
    home.mkdir()
    quick=(ROOT/"docs/quickstart.md").read_text("utf8")
    guide=(ROOT/"docs/operator-guide.md").read_text("utf8")
    checks=[]
    report={"schema":1,"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"tests":checks,
        "documents":{n:hashlib.sha256(v.encode()).hexdigest() for n,v in [("quickstart",quick),("operator-guide",guide)]}}
    def passed(name):
        print("PASS",name,flush=True)
        checks.append(name)
        (out/"guide.json").write_text(json.dumps(report,indent=2)+"\n",encoding="utf8")
    def invoke(*args,plain=False):
        p=subprocess.run([binary,"-C",cwd,"--home",home,*args],timeout=75,capture_output=True)
        assert p.returncode==0,(args,p.stdout[-550:],p.stderr[-200:])
        return p.stdout.decode("utf8") if plain else json.loads(p.stdout)
    assert len(blocks(quick,"python"))==1
    fixture=blocks(quick,"python")[0]
    assert fixture=="def add(a, b):\n    return a - b\n"
    first=(ROOT/"scripts/test-first-run.py").read_text("utf8")
    cjs=(ROOT/"scripts/first-run.cjs").read_text("utf8")
    assert json.dumps(fixture) in first and re.search(r"^> (.+)$",quick,re.M).group(1) in cjs
    assert "只回复上一轮工单号，保持原样" in first and "CA-7814" in quick
    # Execute only a fixed constant, after comparison to the documented check.
    cmd="import runpy; assert runpy.run_path('calc.py')['add'](7, 3) == 10; print('OK')"
    assert 'python -I -c "'+cmd+'"' in quick
    for before in (True,False):
        (cwd/"calc.py").write_text(fixture if before else fixture.replace("a - b","a + b"),encoding="utf8")
        p=subprocess.run([sys.executable,"-I","-c",cmd],cwd=cwd,capture_output=True,timeout=30)
        assert (p.returncode!=0)==before
        assert b"AssertionError" in p.stderr if before else p.stdout.strip()==b"OK"
    passed("quickstart matches the real-model smoke task and distinguishes original and repaired files")
    config,policy,web,mcp=blocks(guide,"toml")
    for value in [config,policy,web,mcp]:tomllib.loads(value)
    assert tomllib.loads(config)["tools"]["execution"]=="read_only"
    (home/"policy.toml").write_text(policy,encoding="utf8")
    path=home/"config.toml"
    # Keep the documented native paths strict. Normalize only the Windows example on POSIX.
    win_server=tomllib.loads(mcp)["mcp_servers"]["docs"]["command"]
    assert win_server==r"D:\Tools\docs-server.exe"
    if sys.platform!="win32":
        native_server="/opt/tools/docs-server"
        assert native_server in guide and json.dumps(win_server) in mcp
        mcp=mcp.replace(json.dumps(win_server),json.dumps(native_server))
    path.write_text(config+"\n"+web+"\n"+mcp,encoding="utf8")
    assert not invoke("config","check","--all")["connectivity_checked"]
    effective=invoke("config","explain")["config"]
    assert effective["web"]["timeout_ms"]==12000 and effective["provider"]["protocol"]=="chat_completions"
    assert not effective["features"]["exec"]
    passed("provider, private policy, search and MCP snippets load together without contacting any service")
    registry,check_list,editor,schedule,targets,request=[json.loads(v) for v in blocks(guide,"json")]
    settings=json.loads((ROOT/"editors/vscode/package.json").read_bytes())["contributes"]["configuration"]["properties"]
    for name,value in editor.items():
        field=settings[name]
        assert field["scope"]=="machine"
        assert type(value) is {"string":str,"integer":int,"boolean":bool}[field["type"]]
        if "enum" in field:assert value in field["enum"]
        if "minimum" in field:assert field["minimum"]<=value<=field["maximum"]
    assert editor["codeagent.local.mode"]=="gguf" and not editor["codeagent.local.edit"]
    assert "--reasoning-budget" in invoke("local","--help",plain=True)
    passed("read-only VS Code example agrees with the installed extension settings and local CLI")
    path.write_text(config+"\nskills=true\nauto_skills=true\n",encoding="utf8")
    skill=cwd/".agents"/"skills"/"check-readme"/"SKILL.md"
    skill.parent.mkdir(parents=True)
    skill.write_text(blocks(guide,"markdown")[0],encoding="utf8")
    preview=invoke("skills","preview","检查项目 README 中的安装步骤和命令")
    assert preview["model_calls"]==0
    assert [v["name"] for v in preview["selected"]]==["check-readme"],preview
    passed("documented skill can be discovered and previewed without inference")
    (cwd/"calendar.json").write_text(json.dumps(schedule),encoding="utf8")
    proposal=invoke("job","preview","calendar.json")
    assert len(proposal["slots"])==schedule["max_runs"]==6
    assert not invoke("job","list")
    passed("calendar example previews six runs without creating a job")
    # Only allow this fixture's fixed command, not an executable embedded in a document.
    assert registry=={"unit":{"command":r"D:\Python\python.exe","args":["-I","-m","unittest","discover"]}}
    assert check_list=={"unit":{"integration":"unit","kind":"test","repeatable":True}}
    registry["unit"]["command"]=str(Path(sys.executable).resolve())
    check_config=config.replace('execution = "read_only"','execution = "workspace_write"').replace(
        "exec = false","exec = true").replace("network = false","network = true")
    path.write_text(check_config,encoding="utf8")
    effective=invoke("config","explain")
    assert effective["policy_overrides"]["features.exec"]=={"requested":True,"effective":False}
    assert not effective["config"]["features"]["exec"]
    assert "policy_restricted" in invoke("config","check")["profiles"][0]["warnings"]
    passed("path policy in the manual keeps host commands off even with exec enabled")
    # Separate, explicitly trusted example. Do not remove a policy to make the command succeed.
    home=out/"check-example"
    home.mkdir()
    path=home/"config.toml"
    (home/"integrations.json").write_text(json.dumps(registry),encoding="utf8")
    (home/"checks.json").write_text(json.dumps(check_list),encoding="utf8")
    (cwd/"test_smoke.py").write_text("import unittest\nclass Check(unittest.TestCase):\n def test_sum(self):self.assertEqual(7+3,10)\n",encoding="utf8")
    path.write_text(check_config,encoding="utf8")
    assert len(invoke("verify","--list"))==1
    result=invoke("verify","unit")
    assert result["passed"]==1 and result["failed"]==result["skipped"]==0, result
    assert invoke("verify","--last")==result
    passed("named check runs one real Python test in the isolated sample and results survive restart")
    assert targets["review"]["workspace"]==targets["team"]["workspace"]==r"C:\work\sample"
    for entry in targets.values():
        entry["workspace"]=str(cwd)
    (home/"pulls.json").write_text(json.dumps(targets))
    options={v["target"]:v for v in invoke("pr","list")}
    assert options["review"]["endpoint"]=="https://api.github.com/repos/example/sample"
    assert options["team"]["endpoint"]=="https://git.example.org/api/v1/repos/team/sample"
    assert request["target"]=="team" and request["draft"] and options["team"]["draft_prefix"]=="WIP:"
    passed("documented GitHub and Gitea project targets resolve exactly without a network request")

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    a=p.parse_args()
    test(a.binary.resolve(),a.evidence.resolve())
