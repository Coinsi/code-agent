"""Host writer leases across independent homes, checkout roots and model-free commands."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import time

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)


def verify(binary,out):
    out.mkdir(exist_ok=False,parents=True)
    tests=[]
    def passed(case):
        tests.append(case)
        print("PASS",case,flush=True)
        with binary.open("rb") as f:sha=hashlib.file_digest(f,"sha256").hexdigest()
        base.write(out/"leases.json",dict(binary=sha,cases=tests,platform=sys.platform,live_model_calls=0))
    primary=base.Suite(binary,out,"")
    primary.config("patch=true\nexec=true","workspace_write")
    alt=out/"other-home"
    alt.mkdir()
    (alt/"config.toml").write_bytes((primary.home/"config.toml").read_bytes())
    root=primary.workspace
    sub=root/"模块 A"
    sub.mkdir()
    independent=out/"separate"
    independent.mkdir()
    subprocess.run(["git","init","-q"],cwd=independent,check=True)
    def command(cwd,*args,home=alt):
        return [str(binary),"--home",str(home),"-C",str(cwd),*args]
    def blocked(cwd,*args):
        p=subprocess.run(command(cwd,*args),capture_output=True,timeout=30)
        assert p.returncode!=0 and b"workspace_busy" in p.stdout+p.stderr,(p.returncode,p.stdout[:255],p.stderr[:255])
    def edit(cwd):
        subprocess.run(command(cwd,"edit","create","local.txt","--text","checked"),check=True,capture_output=True,timeout=40)
        assert (cwd/"local.txt").read_bytes()==b"checked"
    def active(cwd):
        script="import pathlib,time;pathlib.Path('started.txt').write_bytes(b'live');time.sleep(100)"
        proc=subprocess.Popen(command(cwd,"run",sys.executable,"-c",script,home=primary.home),
                              stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        for i in range(300):
            if (cwd/"started.txt").is_file():return proc
            if proc.poll()!=None:break
            time.sleep(.06)
        if proc.poll()==None:proc.kill()
        raise AssertionError(proc.communicate(timeout=12))
    def stop(proc):
        if proc.poll()==None:proc.kill()
        proc.wait(timeout=12)
    try:
        p=active(root)
        try:
            blocked(root,"edit","create","local.txt","--text","blocked")
            blocked(sub,"edit","create","local.txt","--text","blocked")
            blocked(sub,"run",sys.executable,"-c","from pathlib import Path;Path('oops').touch()")
            blocked(root,"exec","do not contact provider","--format","json")
            assert not primary.model.requests and not (sub/"oops").exists()
            assert not (root/"local.txt").exists() and not (sub/"local.txt").exists()
            passed("second home, checkout subdirectory, exec and process writes denied before effects or inference")
            primary.model.steps=["READ_OK"]
            view=subprocess.run(command(root,"plan","read only","--format","json"),capture_output=True,timeout=50)
            assert view.returncode==0 and json.loads(view.stdout)["message"]=="READ_OK",view.stdout[-420:]
            edit(independent)
            passed("read-only planning and an independent checkout stay available")
        finally:stop(p)
        edit(root)
        p=active(sub)
        try:
            blocked(root,"edit","create","clean.txt","--text","blocked")
        finally:stop(p)
        edit(sub)
        assert not (root/"clean.txt").exists()
        assert not any(item.name.endswith(".lock") for item in root.iterdir())
        assert not any(item.name.endswith(".lock") for item in sub.iterdir())
        passed("nested owner excludes root, abrupt owner termination releases both leases, no checkout lock files")
    finally:
        primary.server.shutdown()
        primary.server.server_close()


if __name__=="__main__":
    ap=argparse.ArgumentParser()
    ap.add_argument("--binary",type=Path,required=True)
    ap.add_argument("--evidence",type=Path,required=True)
    opts=ap.parse_args()
    verify(opts.binary.resolve(),opts.evidence.resolve())
