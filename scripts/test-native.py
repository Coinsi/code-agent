"""Exercise native confinement through the installed CLI."""
import argparse
import json
from pathlib import Path
import platform
import shlex
import socket
import subprocess
import tempfile


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--binary", type=Path, required=True)
    cli.add_argument("--report", type=Path, required=True)
    a = cli.parse_args()
    binary = a.binary.resolve(strict=True)
    results = []
    try:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            home, project = root/"state", root/"project 测试"
            home.mkdir()
            project.mkdir()
            (project/"readable").write_text("native-ok", encoding="utf8")
            outside = root/"outside"
            outside.write_text("private", encoding="utf8")
            for write in [True, False]:
                mode = "workspace_write" if write else "read_only"
                (home/"config.toml").write_text(
                    '[sandbox]\nnative=true\nrequired=true\nnetwork=false\n'
                    f'[tools]\nexecution="{mode}"\napproval="never"\n[features]\nexec=true\n', encoding="utf8")
                command=[binary,"--home",home,"-C",project]
                p=subprocess.run([*command,"doctor"],capture_output=True,text=True,timeout=70)
                diag=json.loads(p.stdout)["sandbox"] if p.returncode==0 else {}
                policy=diag.get("policy",{})
                observed=set(diag.get("observed",[]))
                if platform.system()=="Windows":
                    passed=(diag.get("status")=="unavailable" and policy.get("backend")=="missing"
                            and not policy.get("command_permitted_by_config") and not observed)
                else:
                    apple=platform.system()=="Darwin"
                    passed=(policy.get("backend")==("seatbelt" if apple else "bubblewrap")
                            and diag.get("probe_passed") is True and diag["probe_kind"]=="isolated_smoke"
                            and policy["workspace"]==("workspace_write" if write else "workspace_readonly")
                            and policy["writes_back"] is write and policy["command_permitted_by_config"]
                            and policy["network"]==("seatbelt_deny" if apple else "private_namespace")
                            and (observed=={"sandbox_exec_output"} if apple else
                                 {"shell_output","workspace_mount","hidden_host_paths","zero_capabilities",
                                  "pid1_bwrap","readonly_probe_mount","no_external_network_interface"}<=observed))
                results.append({"mode":mode,"case":"diagnostic","exit":p.returncode,
                                "passed":passed,"detail":diag})
                with socket.socket() as listener:
                    listener.bind(("127.0.0.1",0))
                    listener.listen(1)
                    port=listener.getsockname()[1]
                    checks={"private-read":("cat "+shlex.quote(str(outside)),False),
                            "outside-write":("printf wrong > "+shlex.quote(str(outside)),False),
                            "workspace-write":("printf okay > local-data",write),
                            "shell":('test "$(cat readable)" = native-ok && printf native-ok',True),
                            "network":(f"/bin/bash -c 'true >/dev/tcp/127.0.0.1/{port}'",False)}
                    for name,(cmd,ok) in checks.items():
                        p=subprocess.run([binary,"--home",home,"-C",project,"runner","native",cmd],capture_output=True,text=True,timeout=70)
                        if platform.system()=="Windows":
                            passed=p.returncode!=0 and "sandbox_unavailable" in (p.stdout+p.stderr)
                        else:
                            actual=json.loads(p.stdout)["output"] if p.returncode==0 else {}
                            passed=bool(actual) and ((actual.get("exit")==0)==ok)
                            if name=="shell":
                                passed=passed and actual.get("stdout")=="native-ok"
                            if name=="workspace-write" and write:
                                passed=passed and (project/"local-data").read_text()=="okay"
                        if not passed:
                            print("FAIL", mode, name, p.returncode, (p.stderr or p.stdout)[-300:], flush=True)
                        results.append({"mode":mode,"case":name,"exit":p.returncode,"passed":passed,"detail":(p.stdout or p.stderr)[-800:]})
                    if outside.read_text()!="private":
                        raise RuntimeError("protected fixture file changed")
    finally:
        a.report.write_text(json.dumps({"platform":platform.system(),"native_execution":platform.system()!="Windows","checks":results},indent=2)+"\n",encoding="utf8")
    return int(not results or not all(x["passed"] for x in results))


if __name__=="__main__":
    raise SystemExit(main())
