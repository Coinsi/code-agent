"""A failing or interrupted Git write must be owned and never silently repeated.

Use a fixed, finite clean filter in a throw-away repository to reach the
critical section. No PID is read from the filesystem or trusted as a child.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import time


def tick(directory,mode):
    if mode=="filter":
        subprocess.Popen([sys.executable,"-I","-B",str(Path(__file__).resolve()),"--probe","leaf",str(directory)],
                         stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        sys.stdin.buffer.read()
    deadline=time.monotonic()+70
    while time.monotonic()<deadline and not (directory/"stop").exists():
        with (directory/mode).open("ab") as f:
            f.write(b".")
        time.sleep(.05)
    if mode=="filter":
        print("STORED")


def test(binary,out,timeout):
    out.mkdir(parents=True,exist_ok=False)
    tests=[]
    result={"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"tests":tests,
            "real_repositories":0,"model_calls":0,"hosted_services":0}
    def passed(label):
        tests.append(label)
        (out/"git-recovery.json").write_text(json.dumps(result,indent=2)+"\n",encoding="utf8")
        print("PASS",label,flush=True)

    def scenario(mode):
        folder=out/mode
        home=folder/"state"
        repo=folder/"repo"
        home.mkdir(parents=True)
        repo.mkdir()
        env={k:v for k,v in os.environ.items() if not k.startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1",GIT_TERMINAL_PROMPT="0",GIT_CONFIG_GLOBAL=os.devnull,
                   CODEAGENT_PRIVATE_TEST="GIT_STUB_ONLY")
        def git(*args,cwd=repo):
            p=subprocess.run(["git",*args],env=env,cwd=cwd,capture_output=True,check=True,timeout=30)
            return p.stdout.decode().strip()
        cmd=[binary,"--home",home,"-C",repo,"worktree"]
        def op(*args,reject=None):
            q=subprocess.run([*cmd,*args],env=env,capture_output=True,timeout=90)
            if reject:
                assert q.returncode and reject.encode() in q.stdout+q.stderr,(args,q.stdout,q.stderr)
                return
            assert q.returncode==0,(args,q.stdout,q.stderr)
            return json.loads(q.stdout)
        home.joinpath("config.toml").write_text("""[features]
exec=true
patch=true
[tools]
execution="workspace_write"
approval="strict"
[sandbox]
required=false
network=true
""")
        git("init","-q","-b","main")
        git("config","user.name","Project fixture")
        git("config","user.email","test@local.invalid")
        git("config","commit.gpgsign","false")
        (repo/"kept").write_text("committed")
        git("add","kept")
        git("commit","-qm","fixture")
        (repo/"kept").write_text("local changes")
        before=git("rev-parse","HEAD")
        path=Path(op("create","staging")["worktree"])
        assert op("receipts")["entries"][0]["observed"]==before
        # Only apply the filter to this fixture, never modify global git settings.
        probe=" ".join(shlex.quote(str(p).replace("\\","/")) for p in
                       [sys.executable,"-B","-I",Path(__file__).resolve(),"--probe","filter",folder])
        if mode=="failed":
            op("commit","staging","no staging",reject="nothing_staged")
            git("branch","codeagent/already")
            op("create","already",reject="worktree_branch_exists")
            assert len(op("receipts")["entries"])==1
            passed("preflight rejects a retained branch or empty index without logging an unconfirmed write")
            git("config","filter.wait.clean","exit 7")
        else:
            git("config","filter.wait.clean",probe)
        git("config","filter.wait.required","true")
        (path/".gitattributes").write_bytes(b"fixture-only.txt filter=wait\n")
        (path/"fixture-only.txt").write_text("not a credential")
        if mode=="failed":
            op("stage","staging","fixture-only.txt",reject="outcome_unknown")
            pending=op("receipts")
            row=pending["entries"][0]
            assert pending["review_required"] and row["state"]=="outcome_unknown" and row["action"]=="stage"
            op("create","other",reject="outcome_unknown")
            assert git("diff","--cached","--name-only",cwd=path)==""
            assert op("acknowledge",row["id"],"not-applied")["entry"]["state"]=="reviewed_absent"
            git("config","--remove-section","filter.wait")
            assert op("stage","staging","fixture-only.txt")["staged"]=="fixture-only.txt"
            assert not op("receipts")["review_required"]
            passed("nonzero Git exit requires inspection and fresh dispatch, even after the process returns")
            return
        args=["stage","staging","fixture-only.txt"]
        if mode=="read":
            (path/".gitattributes").write_bytes(b"kept filter=wait\n")
            (path/"kept").write_text("modified local content")
            args=["compare","staging"]
        live=subprocess.Popen([*cmd,*args],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        def beats():
            return tuple((folder/s).stat().st_size if (folder/s).exists() else 0 for s in ("filter","leaf"))
        try:
            for _ in range(500):
                if min(beats())>2:
                    break
                assert live.poll() is None,"probe exited before reaching both markers"
                time.sleep(.03)
            assert min(beats())>2,"filter did not run"
            journal=next(home.rglob("worktree-receipts.json"))
            flags=json.loads(journal.read_bytes())
            if mode=="read":
                live.kill()
                live.wait(20)
                time.sleep(.7)
                sizes=beats()
                time.sleep(1.25)
                assert sizes==beats(),"a read left a filter or its child running"
                assert len(flags)==1 and flags[0]["state"]=="applied"
                assert not op("receipts")["review_required"]
                assert (path/"kept").read_text()=="modified local content"
                result[mode]={"filter_ticks":sizes[0],"child_ticks":sizes[1],"journal":len(flags)}
                passed("read-only comparison owns configured filter and child, no spurious write receipt")
                return
            assert flags[0]["state"]=="outcome_unknown" and flags[0]["action"]=="stage"
            if mode=="interrupted":
                live.kill()
                live.wait(20)
            else:
                stdout,stderr=live.communicate(timeout=55)
                assert live.returncode!=0 and b"outcome_unknown" in stdout+stderr,(stdout,stderr)
            time.sleep(.6)
            sizes=beats()
            time.sleep(1.4)
            assert sizes==beats(),f"still running after {mode}"
            assert (repo/"kept").read_text()=="local changes" and git("rev-parse","HEAD")==before
            assert git("diff","--cached","--name-only",cwd=path)==""
            assert op("receipts")["review_required"]
            result[mode]={"filter_ticks":sizes[0],"child_ticks":sizes[1],"journal":len(flags)}
            passed(mode+": confirmed real Git filter and child start, both stop, unchanged branch and dirty draft")
            key=flags[0]["id"]
            op("create","other",reject="outcome_unknown")
            op("commit","staging","do not store message",reject="outcome_unknown")
            op("stage","staging","fixture-only.txt",reject="outcome_unknown")
            assert sizes==beats()
            assert key==op("receipts")["entries"][0]["id"]
            assert "fixture-only.txt" not in journal.read_text() and "do not store" not in journal.read_text()
            op("acknowledge",key,"unknown",reject="invalid_outcome")
            assert op("receipts")["review_required"]
            assert op("acknowledge",key,"not-applied")["automatically_replayed"] is False
            op("acknowledge",key,"applied",reject="stale_decision")
            assert not op("receipts")["review_required"] and sizes==beats()
            passed(mode+": persistent prior dispatch blocks writes, stale decisions refused, no implicit retries")
            git("config","--remove-section","filter.wait")
            assert Path(op("create","other")["worktree"]).is_dir()
            rows=op("receipts")["entries"]
            assert [r["state"] for r in rows]==["applied","reviewed_absent","applied"]
            # Any interrupted index lock remains for the operator, never delete it.
            assert (path/"fixture-only.txt").read_text()=="not a credential"
            passed(mode+": unrelated approved write is possible after a recorded decision, earlier worktree preserved")
        finally:
            (folder/"stop").touch()
            if live.poll() is None:
                live.kill()
                live.wait(10)
    scenario("interrupted")
    scenario("failed")
    scenario("read")
    if timeout:
        scenario("timeout")


if __name__=="__main__":
    if len(sys.argv)==4 and sys.argv[1]=="--probe":
        tick(Path(sys.argv[3]),sys.argv[2])
    else:
        p=argparse.ArgumentParser()
        p.add_argument("--binary",type=Path,required=True)
        p.add_argument("--evidence",type=Path,required=True)
        p.add_argument("--timeout",action="store_true")
        a=p.parse_args()
        test(a.binary.resolve(strict=True),a.evidence.resolve(),a.timeout)
