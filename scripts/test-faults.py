"""Exercise hard process termination in a disposable workspace.

The --full option is intentionally separate. It runs only as an unprivileged
user on a tiny, fresh Docker tmpfs mount with no shared host contents.
"""
import argparse
import errno
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import uuid

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("base", HERE / "test-mainstream.py")
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
LIMIT = 180


def sha(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def wait_for(condition, proc=None, seconds=45):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if x := condition():
            return x
        if proc is not None and proc.poll() is not None:
            out, err = proc.communicate()
            raise AssertionError((proc.returncode, out[-780:], err[-450:]))
        time.sleep(.05)
    raise TimeoutError("fixture did not reach expected state")


def pause_command(name):
    # A real side effect with a descendant, then a long delay before result.
    marker = f"""from pathlib import Path
import os, time
Path('{name}.ready').write_text(str(os.getpid()))
time.sleep(12)
Path('{name}.orphan').touch()
"""
    return f"""from pathlib import Path
import os,subprocess,sys,time
with Path("{name}.effect").open("a") as f:
    f.write("once\\n")
    f.flush()
    os.fsync(f.fileno())
if os.name=="posix":
    import signal
    signal.signal(signal.SIGHUP,signal.SIG_IGN)
subprocess.Popen([sys.executable,"-I","-c",{marker!r}])
time.sleep(90)
"""


def alive(pid):
    if os.name == "nt":
        import psutil
        return psutil.pid_exists(pid)
    status = Path(f"/proc/{pid}/stat")
    if status.exists():
        try:
            return status.read_text().rsplit(")", 1)[-1].strip()[0] != "Z"
        except FileNotFoundError:
            return False
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False


def stop(p):
    if p.poll() is None:
        p.kill()
    p.communicate(timeout=20)


def main(a):
    evidence = a.evidence.resolve()
    evidence.mkdir(parents=True, exist_ok=False)
    binary = a.binary.resolve()
    s = base.Suite(binary, evidence, "")
    home = s.home
    cwd = s.workspace
    cmd = [str(binary), "--home", str(home), "-C", str(cwd)]
    tests = []
    report = {"schema": 1, "tests": tests, "binary": sha(binary), "os": sys.platform, "model": "fixture"}
    def passed(text):
        tests.append(text)
        print("PASS", text, flush=True)
        base.write(evidence / "faults.json", report)
    def call(*args, error=None, stdin=None):
        p = subprocess.run(cmd + list(args), input=stdin, timeout=LIMIT, capture_output=True)
        if error:
            assert p.returncode and error in (p.stderr + p.stdout).decode(errors="replace"), (p.stderr[-500:],p.stdout[-500:])
            return
        assert not p.returncode, (p.stderr[-500:],p.stdout[-500:])
        return json.loads(p.stdout)
    def raw(id):
        return next(home.rglob("traces/" + id + ".jsonl"))
    def run_tool(tid, name):
        task = {"program": sys.executable, "args": ["-I","-c", pause_command(name)]}
        s.model.steps = [("run_program", task)]
        return subprocess.Popen(cmd + ["resume",tid,"Run one isolated command","--max-tool-calls","1","--format","json"],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    def saved():
        s.model.steps = ["READY"]
        return call("exec","Prepare a safe test","--format","json")["thread_id"]
    try:
        s.config("exec=true\npatch=true", "workspace_write")
        tid = saved()
        if a.full:
            full_test(a, cmd, s, tid, report, run_tool, call, passed)
            return
        cfg = home / "config.toml"
        prior = cfg.read_bytes()
        # Pause a genuine program before the model-requested write dispatch.
        s.config("exec=true\npatch=true\nhooks=true", "workspace_write")
        with cfg.open("a",encoding="utf8") as f:
            f.write('[[hooks.before_tool]]\ncommand='+json.dumps(sys.executable)+
                '\nargs='+json.dumps(["-I","-c",pause_command("before")])+
                '\ntimeout_ms=30000\ntools=["edit_file"]\n')
        effect = cwd / "not-dispatched.txt"
        s.model.steps = [("edit_file",{"path":effect.name, "operation":"create","text":"forbidden repeat"})]
        p = subprocess.Popen(cmd + ["resume",tid,"Create a file","--format","json"],
                             stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        try:
            ready = cwd / "before.ready"
            wait_for(ready.exists, p)
        finally:
            stop(p)
            cfg.write_bytes(prior)
        assert not effect.exists()
        pre = call("trace",tid)
        assert not pre["automatically_replayed"] and pre["review_required"] and not pre["active"],pre["unconfirmed_tools"]
        pending = pre["unconfirmed_tools"]
        assert len(pending) == 1 and pending[0]["kind"] == "hook.started" and pending[0]["data"]["action"] == "before_tool"
        assert not any(r["kind"]=="tool.started" and r["data"]["tool"]=="edit_file" for r in pre["events"])
        wait_for(lambda:not alive(int(ready.read_text())),seconds=8)
        before = pending[0]["event_id"]
        call("acknowledge",tid,before,"--outcome","applied")
        assert not call("trace",tid)["review_required"] and not effect.exists()
        passed("hard stop during before_tool leaves hook outcome unknown, no file dispatch and no live grandchild")
        rootid = saved()
        p = run_tool(rootid, "after")
        try:
            final = cwd / "after.ready"
            wait_for(final.exists,p)
            event = call("trace",rootid)
            assert event["active"] and not event["review_required"],event["unconfirmed_tools"]
            start=next(e for e in event["unconfirmed_tools"] if e["data"]["tool"] == "run_program")
            target = start["event_id"]
            call("acknowledge",rootid,target,"--outcome","unknown",error="session_busy")
        finally:
            stop(p)
        wait_for(lambda:not alive(int(final.read_text())),seconds=8)
        assert (cwd / "after.effect").read_text() == "once\n"
        job = call("process","list")[0]
        assert job["status"]=="unknown" and "invocation" not in job,job
        call("process","cancel",job["id"],error="unknown_process")
        passed("hard stop after fsynced side effect terminates command tree, no signalling a stale process ID")
        # Even a trailing partial record must not hide the prior durable intent.
        with raw(rootid).open("ab") as f:
            f.write(b'{"version":1,"seq":')
        log = call("trace",rootid)
        assert not log["automatically_replayed"] and log["review_required"] and not log["active"]
        assert log["unconfirmed_tools"][0]["state"] == "outcome_unknown"
        assert log["unconfirmed_tools"][0]["event_id"] == target
        n = len(s.model.requests)
        for op in ["resume","fork"]:
            call(op,rootid,"Continue this","--format","json",error="outcome_unknown")
        assert len(s.model.requests) == n
        assert (cwd / "after.effect").read_text() == "once\n"
        call("acknowledge",tid,target,"--outcome","unknown",error="stale_decision")
        call("acknowledge",rootid,str(uuid.uuid4()),"--outcome","unknown",error="stale_decision")
        passed("partial tail, cross-session or stale receipts and implicit re-entry fail closed before provider dispatch")
        if a.browser:
            browser(a,cmd,rootid)
        else:
            call("acknowledge",rootid,target,"--outcome","applied")
        call("acknowledge",rootid,target,"--outcome","unknown",error="stale_decision")
        done = call("trace",rootid)
        assert not done["review_required"] and not done["unconfirmed_tools"] and done["decisions"] == [
            {"event_id":target,"tool":"run_program","outcome":"applied"}]
        assert done["events"][-1]["causation_id"] == target
        assert len(s.model.requests) == n
        for line in raw(rootid).read_bytes().splitlines():
            json.loads(line)
        s.model.steps = ["SAFE_CONTINUATION"]
        forked = call("fork",rootid,"--after","1","Inspect only","--format","json")
        assert forked["message"] == "SAFE_CONTINUATION" and forked["thread_id"] != rootid
        assert "operator-reported outcomes" in json.dumps(s.model.requests[-1]["input"])
        assert "after.effect" not in json.dumps(s.model.requests[-1]["input"])
        passed("operator receipt recorded once, repaired trace tail, fork from completed turn reports outcome without replay")
        if a.browser:
            passed("Chromium recovery panel, explicit status choice and confirmation")
        duplicate={"program":sys.executable,"args":["-I","-c","open('repeat','a').write('X')"]}
        def twice(request,rid):
            item = {"type":"function_call","name":"run_program","arguments":json.dumps(duplicate),"call_id":"repeated-event"}
            return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),
                base.protocol.event("response.output_item.done",item=item),
                base.protocol.event("response.output_item.done",item=item),base.protocol.completed(rid)])
        s.model.steps = [twice,"NO_REPEAT"]
        q = subprocess.run(cmd + ["exec","write once","--max-tool-calls","3","--format","json"],capture_output=True,timeout=140)
        r = json.loads(q.stdout)
        assert r["status"] in ("completed","failed"), r
        assert (cwd/"repeat").read_text()=="X"
        log = call("trace",r["thread_id"])
        assert sum(row["kind"]=="tool.started" for row in log["events"])==1
        assert sum(row["kind"]=="run.completed" for row in log["events"])==1
        assert not list(cwd.glob("*.orphan")) and not effect.exists()
        passed("duplicate streamed function call produces a single write and a single terminal event")
    finally:
        s.server.shutdown()
        s.server.server_close()


def browser(a, cmd, tid):
    title = "故障恢复 " + tid[:8]
    p=subprocess.run(cmd+["session","rename",tid,"--text",title],capture_output=True,timeout=35)
    assert p.returncode==0,(p.stdout,p.stderr)
    proc=subprocess.Popen(cmd+["ui","--no-open"],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    try:
        url=json.loads(proc.stdout.readline())["url"]
        r=subprocess.run(["node",str(HERE/"faults.cjs"),str(a.evidence),title,a.browser],input=url,
            capture_output=True,text=True,encoding="utf8",errors="replace",timeout=120)
        if r.returncode:
            raise AssertionError(r.stderr.replace(url,"[redacted]")[-1400:])
        proc.wait(25)
    finally:
        stop(proc)


def small_tmpfs(path):
    if sys.platform!="linux" or os.geteuid()==0 or not Path("/.dockerenv").exists():
        raise ValueError("use an unprivileged Docker --tmpfs /scratch and --network none")
    assert path==Path("/scratch") and not path.is_symlink()
    mounts=[row.split() for row in Path("/proc/mounts").read_text().splitlines()]
    assert any(row[1]=="/scratch" and row[2]=="tmpfs" for row in mounts)
    total=shutil.disk_usage(path).total
    assert 16<<20<=total<=64<<20
    return total


def full_test(a, cmd, s, tid, report, run_tool, call, passed):
    mount=Path("/scratch")
    total=small_tmpfs(mount)
    assert s.workspace.resolve().is_relative_to(mount) and s.home.resolve().is_relative_to(mount)
    current=s.workspace/"calc.py"
    original=current.read_bytes()
    expected=sha(current)
    with tempfile.TemporaryFile(dir=mount,buffering=0) as filler:
        try:
            for _ in range((total>>16)+2):
                filler.write(b"F"*65536)
                filler.flush()
            raise AssertionError("expected ENOSPC")
        except OSError as problem:
            assert problem.errno==errno.ENOSPC
        assert shutil.disk_usage(mount).free<65536
        for args in (["run",sys.executable,"-c","open('should-not-exist','w').close()"],
                     ["edit","replace","calc.py","--text","should not land","--expected-sha256",expected]):
            p=subprocess.run(cmd+args,capture_output=True,timeout=45)
            assert p.returncode and b"No space left" in p.stderr+p.stdout,(p.stdout[-400:],p.stderr[-400:])
        assert current.read_bytes()==original and not (s.workspace/"should-not-exist").exists()
    report["tmpfs_size"]=total
    assert call("trace",tid)["latest_result"]["status"]=="completed"
    assert call("run",sys.executable,"-c","print(123)")["exit"]==0
    passed("ENOSPC on bounded Docker tmpfs blocks dispatch and edit before mutation, previous trace survives")
    # After the first effect, exhaust only the private state tmpfs from the
    # fixture runner. No extra app instrumenting or simulated IO errors.
    cb=s.workspace/"waiting"
    answer=s.workspace/"done"
    script="""from pathlib import Path
import os,time
Path('waiting').write_text('sent')
while not Path('/tmp/release').exists():time.sleep(.05)
print("payload"*1400)
"""
    # Store an unguessable signal path in this ephemeral container only.
    with tempfile.TemporaryDirectory(dir="/tmp") as temp:
        release=Path(temp)/"go"
        script=script.replace("/tmp/release",str(release))
        proc=subprocess.Popen(cmd+["run",sys.executable,"-c",script],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        try:
            wait_for(cb.exists,proc)
            with tempfile.TemporaryFile(dir=mount, buffering=0) as space:
                try:
                    for _ in range((total>>16)+2):os.write(space.fileno(),b"F"*65536)
                    raise AssertionError("expected ENOSPC")
                except OSError as problem:
                    assert problem.errno==errno.ENOSPC
                release.touch()
                stdout,stderr=proc.communicate(timeout=45)
                assert proc.returncode and b"No space left" in stdout+stderr,(stdout,stderr)
        finally:
            stop(proc)
    job=call("process","list")[0]
    assert job["status"]=="unknown", job
    assert cb.read_text()=="sent" and not answer.exists()
    passed("disk full between command effect and receipt is reported as unknown after space returns")


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser")
    p.add_argument("--full",action="store_true")
    a=p.parse_args()
    if a.full:
        small_tmpfs(Path("/scratch"))
        assert a.evidence.resolve().parent==Path("/scratch")
    main(a)
