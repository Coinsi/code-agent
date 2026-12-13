"""Exercise a named WSL distribution through Windows product entrypoints, including real writes and denial."""
import argparse,hashlib,importlib.util,json,subprocess,time
from pathlib import Path
from urllib.parse import urlsplit
from urllib.request import ProxyHandler,Request,build_opener
spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

def check(binary,evidence,distro):
    evidence.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,evidence,"")
    project=evidence/"项目 with space"
    s.workspace.rename(project)
    s.workspace=project
    report={"tests":[],"distro":distro,"model_calls":"scripted loopback only","sha256":hashlib.sha256(binary.read_bytes()).hexdigest()}
    def passed(title,**kw):
        report["tests"].append({"title":title,**kw})
        base.write(evidence/"wsl.json",report)
        print("PASS",title,flush=True)
    def cmd(*args,error=None):
        p=subprocess.run([str(binary),"--home",str(s.home),"-C",str(project),*args],capture_output=True,timeout=80)
        if error:
            assert p.returncode and error in (p.stdout+p.stderr).decode(errors="replace"),(p.stdout,p.stderr)
            return
        assert p.returncode==0,(p.stdout[:710],p.stderr[:480])
        return json.loads(p.stdout)
    def config(mode="workspace_write",strict=False,name=distro):
        s.config("exec=true",mode,strict,docker=True)
        f=s.home/"config.toml"
        f.write_text(f.read_text().replace('docker_image=""','native=true\nwsl_distribution='+json.dumps(name)))
    def native(script):
        result=cmd("runner","native",script)
        assert result["isolation"]=="wsl"
        return result["output"]
    try:
        config(name="--injected")
        cmd("config","explain",error="invalid sandbox.wsl_distribution")
        config(name="NoSuchDistribution-CodeAgent")
        assert cmd("doctor")["sandbox"]["status"]=="unavailable"
        cmd("exec","cannot run",error="sandbox_unavailable")
        assert not s.model.requests
        config()
        diag=cmd("doctor")["sandbox"]
        assert diag["probe_passed"] and diag["wsl_distribution"]==distro,diag
        assert diag["policy"]["backend"]=="wsl" and diag["policy"]["network"]=="private_namespace"
        assert diag["policy"]["processes"]=="private_pid" and diag["policy"]["writes_back"]
        assert set(diag["observed"])>={"pid1_bwrap","zero_capabilities","readonly_probe_mount","no_external_network_interface"}
        passed("invalid distro and missing backend fail closed before provider, successful probe",probe=diag)
        value=native('set -e; test "$PWD" = /workspace; grep marker_alpha calc.py; printf "%s" "中文  ✓" > "a file.txt"; cat "a file.txt"')
        assert value["exit"]==0 and value["stdout"].endswith("中文  ✓"),value
        assert (project/"a file.txt").read_text(encoding="utf8")=="中文  ✓"
        passed("workspace write with Unicode path, spaces, quotes and exact bytes",output=value)
        value=native('test ! -d /mnt/c && test ! -e /init && test ! -e /root && test ! -e /proc/sys/fs/binfmt_misc/WSLInterop && grep CapEff /proc/self/status && cat /proc/net/dev && env')
        assert value["exit"]==0 and "0000000000000000" in value["stdout"] and "lo:" in value["stdout"] and "eth0:" not in value["stdout"] and "WSL_INTEROP" not in value["stdout"],value
        passed("no host mount or WSL interop socket, dropped capabilities and isolated network",output=value)
        config("read_only")
        value=native('cat "a file.txt" && touch bad')
        assert value["exit"]!=0 and "中文" in value["stdout"] and not (project/"bad").exists(),value
        passed("read-only workspace blocks modification",output=value)
        config()
        out,req=s.invoke("exec","exercise WSL","--format","json",steps=[("run_command",{"command":"printf done > result && printf result-ok"}),"WSL_OK"])
        names=base.protocol.tool_names(req[0]["tools"])
        assert "run_command" in names and "exec_command" not in names and "apply_patch" not in names
        assert json.loads(out)["tool_calls"]==1 and "result-ok" in str(req[1]["input"]) and (project/"result").read_text()=="done"
        config(strict=True)
        s.invoke("exec","ask first","--format","json",steps=[("run_command",{"command":"touch unapproved"})],expect=3)
        assert not (project/"unapproved").exists()
        passed("controlled product tool completes, strict headless does not run without consent")
        config()
        out,_=s.invoke("exec","cancel the command","--timeout-secs","3","--format","json",steps=[("run_command",{"command":"touch started; sleep 6; touch too-late"})],expect=4)
        assert json.loads(out)["status"]=="budget_exceeded",out
        started=(project/"started").exists()
        time.sleep(6.5)
        assert not (project/"too-late").exists(),"lingering command after timeout"
        assert started==(project/"started").exists(),"command started after the deadline"
        passed("three second deadline enforced before a delayed write",started=started)
        # Separately prove mid-command interruption. Do not infer it from a
        # short wall-clock budget that can expire during distro startup.
        s.model.steps=[("run_command",{"command":"touch ready; sleep 8; touch after-cancel"})]
        proc=subprocess.Popen([binary,"--home",s.home,"-C",project,"ui","--no-open"],stdout=subprocess.PIPE)
        try:
            u=urlsplit(json.loads(proc.stdout.readline())["url"])
            def call(method,**params):
                raw=json.dumps({"version":1,"method":method,"params":params}).encode()
                req=Request("http://"+u.netloc+"/api",data=raw,headers={
                    "Content-Type":"application/json","Authorization":"Bearer "+u.fragment})
                with build_opener(ProxyHandler({})).open(req,timeout=60) as r:
                    return json.load(r)["result"]
            rid=call("run.start",prompt="Run the selected WSL check")["id"]
            until=time.monotonic()+80
            while not (project/"ready").is_file():
                assert proc.poll() is None and time.monotonic()<until,"command did not start"
                time.sleep(.06)
            call("run.cancel",id=rid)
            until=time.monotonic()+30
            while True:
                result=call("run.events",id=rid)["result"]
                if result:
                    assert result["status"]=="cancelled",result["status"]
                    break
                assert time.monotonic()<until
                time.sleep(.08)
            time.sleep(8.5)
            assert not (project/"after-cancel").exists(),"Linux child survived explicit cancellation"
            call("shutdown")
            assert proc.wait(30)==0
            passed("explicit cancellation after observed command start prevents a subsequent Linux write")
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
    finally:
        s.server.shutdown();s.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--distribution",default="Ubuntu")
    a=p.parse_args()
    check(a.binary.resolve(),a.evidence.resolve(),a.distribution)
