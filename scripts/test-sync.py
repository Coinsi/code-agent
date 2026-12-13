"""Exercise conflict review on a pair of real branches with a private offline UI."""
import argparse
import os
import sys
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
sha=lambda b:hashlib.sha256(b).hexdigest()



def run(binary,out,browser,gui):
    out.mkdir(parents=True,exist_ok=False)
    suite=base.Suite(binary,out,"")
    suite.config("patch=true\nexec=true","workspace_write",strict=True)
    tests=[]
    command=[str(binary),"--home",str(suite.home),"-C",str(suite.workspace)]
    def git(*args):
        p=subprocess.run(["git","-c","user.name=Review Fixture","-c","user.email=fixture@example.invalid","-c","core.autocrlf=false","-c","commit.gpgsign=false","-c","core.hooksPath=nul" if os.name=="nt" else "core.hooksPath=/dev/null",*args],cwd=suite.workspace,check=True,capture_output=True)
        return p.stdout.decode("utf8").strip()
    def passed(title):
        tests.append(title)
        base.write(out/"sync.json",{"cases":tests,"real_model_calls":0,"binary_sha256":sha(binary.read_bytes())})
        print("PASS",title,flush=True)
    try:
        git("config","user.name","Merge Fixture")
        git("config","user.email","merge@example.invalid")
        git("config","core.autocrlf","false")
        git("add","-A")
        git("commit","-qm","fixture")
        path="结算 说明.txt"
        def change(folder,txt):
            (folder/path).write_bytes(("订单结算\n"+txt+"\n").encode())
            git("-C",folder,"add",path)
            git("-C",folder,"commit","-qm",txt)
        change(suite.workspace,"待确认")
        worker=Path(json.loads(subprocess.check_output(command+["worktree","create","summary"]))["worktree"])
        change(worker,"保留优惠")
        change(suite.workspace,"保留发票")
        base.write(out/"target.json",{"path":str(worker/path)})
        base.write(suite.home/"integrations.json",{"sanity":{"command":sys.executable,"args":["-c","from pathlib import Path; assert Path('结算 说明.txt').read_text(encoding='utf8')=='订单结算\\n保留发票和优惠\\n'"]}})
        before=git("rev-parse","HEAD")
        assert git("-C",worker,"rev-parse","HEAD")!=before
        passed("real UTF-8 text conflict in an independent checkout")
        if gui:
            # Simulate a previous crash after a real worktree creation just
            # before its final receipt reached disk.
            log=next(suite.home.rglob("worktree-receipts.json"))
            rows=json.loads(log.read_bytes())
            assert rows[0]["action"]=="create" and rows[0]["state"]=="applied"
            rows[0].update(finished_ms=None,state="outcome_unknown",observed=None)
            base.write(log,rows)
            p=subprocess.Popen(command+["ui","--no-open"],stdout=subprocess.PIPE)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(Path(__file__).with_name("sync.cjs")),out,browser],input=url,capture_output=True,text=True,
                    encoding="utf8",errors="replace",timeout=300)
                if q.returncode:raise RuntimeError(q.stderr[-1800:].replace(url,"[local]"))
                p.wait(30)
                updated=json.loads(log.read_bytes())
                assert updated[-1]["state"]=="reviewed_applied"
                assert updated[0]["action"]=="merge" and updated[0]["state"]=="applied"
                passed("review a stopped worktree operation through the browser, then continue without replay")
                assert not suite.model.requests and git("status","--porcelain")=="" and git("-C",worker,"status","--porcelain")==""
                assert git("rev-parse","HEAD")==git("-C",worker,"rev-parse","HEAD")!=before
                assert (suite.workspace/path).read_text(encoding="utf8")=="订单结算\n保留发票和优惠\n"
                passed("Chromium desktop and mobile, stale edit rejection and draft retention, manual resolution, stage and merge with verification")
            finally:
                if p.poll() is None:p.terminate();p.wait()
    finally:
        suite.server.shutdown()
        suite.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    p.add_argument("--no-browser",action="store_true")
    a=p.parse_args();run(a.binary.resolve(),a.evidence.resolve(),a.browser,not a.no_browser)
