"""Windows AppContainer verification, using a real child and a private TCP listener."""
import argparse,hashlib,importlib.util,json,os,shutil,socket,subprocess,sys,time
from pathlib import Path
import psutil
spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

def run(binary,out,browser):
    assert sys.platform=="win32"
    out.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,out,"")
    pr=out/"测试 副本"
    s.workspace.rename(pr)
    s.workspace=pr
    results={"binary":hashlib.sha256(binary.read_bytes()).hexdigest(),"platform":"win32","tests":[],"model":"local fixture"}
    def passed(name,**facts):
        results["tests"].append({"name":name,**facts})
        base.write(out/"appcontainer.json",results)
        print("PASS",name,flush=True)
    def settings(strict=False,write=True,on=True):
        s.config("exec=true\npatch="+("true" if write else "false"),"workspace_write" if write else "read_only",strict,docker=True)
        cfg=s.home/"config.toml"
        cfg.write_text(cfg.read_text().replace('docker_image=""','native='+str(on).lower()+'\nappcontainer='+str(on).lower()),encoding="utf8")
        return cfg
    env={k:v for k,v in os.environ.items() if not k.upper().endswith(("_KEY","SECRET","TOKEN"))}
    env["CODEAGENT_ISOLATION_TEST_TOKEN"]="test-only-do-not-copy"
    cmd=[str(binary),"--home",str(s.home),"-C",str(pr)]
    def call(*args,err=None):
        p=subprocess.run(cmd+list(args),env=env,capture_output=True,timeout=100)
        if err:
            assert p.returncode and err in str(p.stdout+p.stderr),(p.stdout[:630],p.stderr[:580])
            return
        assert not p.returncode,(p.stdout[:960],p.stderr[:630])
        return json.loads(p.stdout)
    def sandbox(script):
        r=call("runner","native",script)
        assert r["isolation"]=="appcontainer" and r["output"]["scope"]["network"] is False
        assert not r["output"]["scope"]["write_back"]
        return r["output"]
    def command(text):
        return ("run_command",{"command":text})
    def wait_done(proc):
        try:proc.wait(10)
        except psutil.NoSuchProcess:pass
        assert not proc.is_running(),proc.pid
    def profiles():
        return {x.name for x in (Path(os.environ["LOCALAPPDATA"])/"Packages").glob("codeagent.temp.*")}
    initial=profiles()
    try:
        cfg=settings()
        accepted=cfg.read_text()
        for wrong in [accepted.replace("network=false","network=true"), accepted.replace("native=true","native=false"),
                      accepted.replace("native=true",'native=true\nwsl_distribution="Ubuntu"')]:
            cfg.write_text(wrong)
            call("config","check",err="sandbox.appcontainer")
        cfg.write_text(accepted)
        report=call("doctor")["sandbox"]
        assert report["probe_passed"] and report["appcontainer"] and report["native_mode"]=="appcontainer",report
        assert not report["job_object_is_sandbox"]
        scope=report["policy"]
        assert scope["backend"]=="appcontainer" and scope["network"]=="no_capabilities" and not scope["writes_back"]
        assert scope["workspace"]=="filtered_readonly_snapshot" and scope["processes"]=="appcontainer_job" and scope["command_permitted_by_config"]
        assert report["probe_kind"]=="isolated_smoke" and set(report["observed"])=={"cmd_output","appcontainer_token","appcontainer_sid","zero_capabilities"}
        passed("probe validates restricted token and app identity, rejects mixed backends and network",probe=report)
        binary_probe=pr/"agent-check.exe"
        probe=Path(__file__).resolve().parent/"fixtures"/"appcontainer"/"probe.rs"
        rustc=shutil.which("rustc") or Path.home()/".cargo"/"bin"/"rustc.exe"
        subprocess.run([rustc,probe,"-o",binary_probe,"--edition=2024","-C","debuginfo=0"],cwd=pr,timeout=90,check=True)
        original=(pr/"calc.py").read_bytes()
        outside=s.home/"private.txt"
        outside.write_text("exterior")
        (pr/".env").write_text("fake environment")
        (pr/"skip.txt").write_text("ignored")
        (pr/".gitignore").write_text("skip.txt\n")
        (pr/"你好 x.txt").write_text("项目✅ ok",encoding="utf8")
        before_acl=subprocess.check_output(["icacls",pr])
        r=sandbox('if exist codeagent-page.txt (exit /b 9) else (echo 预检完成)')
        assert r["exit"]==0 and r["stdout"].strip()=="预检完成" and not r["stderr"],r
        r=sandbox('echo 正在验证🚀 & type "你好 x.txt"')
        assert r["exit"]==0 and r["stdout"].strip().endswith("项目✅ ok") and "正在验证🚀" in r["stdout"],r
        r=sandbox('echo "文 & 件" !literal! ^& & echo 失败信息🚧 1>&2 & exit /b 7')
        assert r["exit"]==7 and r["stdout"].strip()=='"文 & 件" !literal! &' and r["stderr"].strip()=="失败信息🚧",r
        r=sandbox('echo 这是内置命令 & .\\agent-check.exe utf8 & echo 结束')
        assert r["exit"]==0 and [v.strip() for v in r["stdout"].splitlines()]==["这是内置命令","子进程👌","结束"],r
        r=sandbox(f'.\\agent-check.exe inspect "{outside}" "{pr/"calc.py"}"')
        data=dict(l.split("=",1) for l in r["stdout"].splitlines())
        assert r["exit"]==0 and data=={"home_access":"false","live_access":"false","live_write":"false","visible":"true","modify":"false","hidden":"false","ignored":"false","credential":"false","scratch":"true","unicode":"true"},r
        assert (pr/"calc.py").read_bytes()==original and before_acl==subprocess.check_output(["icacls",pr])
        assert not (pr/"record").exists()
        passed("Unicode, quoting, snapshot, hidden/ignored files, live tree and credentials denied, scratch allowed, unchanged project ACL",observations=data)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1",0));sock.listen()
            port=sock.getsockname()[1]
            direct=subprocess.check_output([binary_probe,"net",str(port)],timeout=10,env=env)
            assert b"connected=true" in direct
            conn,_=sock.accept();conn.close()
            r=sandbox(f".\\agent-check.exe net {port}")
            assert r["exit"]==0 and "connected=false" in r["stdout"],r
            sock.settimeout(.25)
            try:sock.accept()
            except TimeoutError:pass
            else:raise AssertionError("unexpected sandbox connection")
        passed("identical probe reaches local listener on host, denied inside Windows AppContainer")
        r=sandbox(".\\agent-check.exe flood")
        assert r["exit"]==0 and r["truncated"] and all(25000<len(r[k])<=32768 for k in ["stdout","stderr"]),r["exit"]
        r=sandbox(".\\agent-check.exe finish")
        assert r["exit"]==0 and not psutil.pid_exists(int(r["stdout"].strip().split("=")[1])),r
        passed("bounded stdout and stderr drain concurrently, normal exit reaps the running grandchild")
        child=subprocess.Popen([*cmd,"runner","native",r".\agent-check.exe spawn"],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        try:
            until=time.monotonic()+30
            while time.monotonic()<until:
                assert child.poll() is None,child.communicate()
                procs=psutil.Process(child.pid).children(recursive=True)
                try:probes=[x for x in procs if x.name().lower()=="agent-check.exe"]
                except psutil.NoSuchProcess:continue
                if len(probes)>=2:break
                time.sleep(.04)
            else:raise AssertionError("test process tree not observed")
            child.kill();child.wait(10)
            for proc in procs:wait_done(proc)
        finally:
            if child.poll() is None:child.kill();child.wait(10)
        assert profiles()<=initial,profiles()-initial
        passed("hard owner crash stops shell, child and grandchild and reclaims disposable app profile")
        settings(write=False)
        r=sandbox("echo BAD > calc.py")
        assert r["exit"]!=0 and (pr/"calc.py").read_bytes()==original
        settings(strict=True)
        output,_=s.invoke("exec","inspect","--format","json",steps=[command("type calc.py")],expect=3)
        assert json.loads(output)["status"]=="approval_required"
        settings()
        new="marker_alpha = 42\n"
        output,req=s.invoke("exec","fix calc","--format","json","--require-change","calc.py","--max-tool-calls","5",steps=[
            ("read_file",{"path":"calc.py"}),
            ("edit_file",{"operation":"replace","path":"calc.py","text":new,"expected_sha256":"last_read"}),
            command("type calc.py"),"done"])
        tools=base.protocol.tool_names(req[0]["tools"])
        assert {"edit_file","run_command"}<=set(tools) and not {"run_program","exec_command","apply_patch"}.intersection(tools),tools
        assert json.loads(output)["tool_calls"]==3 and (pr/"calc.py").read_bytes()==new.encode()
        assert "marker_alpha = 42" in str(req[-1]["input"][-1]),req[-1]["input"][-1]
        passed("strict headless approval, versioned file edit and real cmd output from a fresh copy with no host shell")
        if browser:
            settings(strict=True,on=False)
            with open(out/"browser.log","wb") as log:
                service=subprocess.Popen([*cmd,"ui","--no-open"],stdout=subprocess.PIPE,stderr=log,env=env)
                try:
                    url=json.loads(service.stdout.readline())["url"]
                    s.model.steps=[command("echo REJECTED_SHOULD_NOT_RUN"),"已拒绝本次命令",
                                   command("echo STALE_MUST_NOT_RUN"),"已拦截过期的副本",
                                   command("type calc.py"),"完成本机验证"]
                    start=len(s.model.requests)
                    subprocess.run(["node",Path(__file__).with_name("appcontainer.cjs"),out,browser],input=url.encode(),env=env,check=True,timeout=230)
                    req=s.model.requests[start:]
                    assert not s.model.steps and len(req)==6,len(req)
                    last=[str(req[i]["input"][-1]) for i in (1,3,5)]
                    assert "approval_denied" in last[0] and "approval_expired" in last[1] and "marker_alpha = 105" in last[2],last
                finally:
                    if service.poll() is None:service.terminate();service.wait(20)
            records=[json.loads(line) for trace in s.home.rglob("traces/*.jsonl") for line in trace.read_bytes().splitlines()]
            answers=[e["data"] for e in records if e["kind"]=="approval.resolved" and e["data"].get("tool")=="run_command"]
            assert sorted((a["accepted"],a["expired"]) for a in answers)==[(False,False),(False,True),(True,False)],answers
            assert not any("STALE_MUST_NOT_RUN" in str(e["data"]) for e in records if e["kind"]=="tool.started")
            passed("Chrome settings, mobile scope approval, denial, modified snapshot invalidation and current data after approval")
        assert profiles()<=initial,profiles()-initial
    finally:
        s.server.shutdown();s.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path)
    a=p.parse_args()
    run(a.binary.resolve(),a.evidence.resolve(),a.browser)
