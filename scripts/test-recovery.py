"""Offline, destructive only inside a new disposable home built for this test."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
sha=lambda b:hashlib.sha256(b).hexdigest()


def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    suite=base.Suite(binary,evidence,"")
    suite.config()
    tests=[]
    def passed(title):
        tests.append(title)
        base.write(evidence/"recovery.json",{"cases":tests,"real_model_calls":0,"sha256":sha(binary.read_bytes())})
        print("PASS",title,flush=True)
    def call(*args,error=None):
        p=subprocess.run([str(binary),"--home",str(suite.home),"-C",str(suite.workspace),*args],capture_output=True,timeout=60)
        if error:
            assert p.returncode!=0 and error in str(p.stdout+p.stderr),(args,p.stdout,p.stderr)
            return
        assert p.returncode==0,(args,p.stdout[-900:],p.stderr[:500])
        return json.loads(p.stdout)
    def ask(*args,response=None):
        out,req=suite.invoke(*args,"--format","json",steps=[response] if response else [],expect=0 if response else 1)
        return json.loads(out),json.dumps(req)
    try:
        r,_=ask("exec","PRIVATE_TEXT password=local-dummy","--file","calc.py",response="FIRST_RESULT")
        tid=r["thread_id"]
        earlier=call("session","snapshot",tid)
        ask("resume",tid,"second",response="SECRET_SECOND_RESULT")
        p=Path(next(t["path"] for t in call("sessions") if t["id"]==tid))
        assert suite.home.resolve() in p.resolve().parents or any(x.samefile(suite.home) for x in p.parents if x.name=="home")
        original=p.read_bytes()
        msgs=call("session","timeline",tid)["messages"]
        assert [m["fork_after"] for m in msgs if "fork_after" in m]==[1,2],msgs
        r,payload=ask("fork",tid,"--after","1","new thread",response="FORK_RESULT")
        assert "FIRST_RESULT" in payload and "SECRET_SECOND_RESULT" not in payload and p.read_bytes()==original,payload[:1000]
        f=call("trace",r["thread_id"])["events"][0]["data"]
        assert f["forked_from"]==tid and f["fork_after"]==1
        bad,req=ask("fork",tid,"--after","99","out of bounds")
        assert "invalid_fork_point" in str(bad) and req=="[]"
        passed("fork after a completed turn, intact source, no later context or fallback on out-of-bounds")
        bundle=call("session","export",tid)
        assert "local-dummy" not in str(bundle) and "[redacted]" in str(bundle)
        base.write(suite.workspace/"export.json",bundle)
        ref=call("session","import","export.json")["reference"]
        assert call("session","imported",ref)==bundle
        r,req=ask("exec","Compare prior notes","--transcript",ref,response="DONE")
        assert "SECRET_SECOND_RESULT" in req and "local-dummy" not in req and r["thread_id"]!=tid
        base.write(suite.workspace/"export.json",dict(bundle,settings={"allow":True}))
        call("session","import","export.json",error="unknown export field")
        ix=next(suite.home.rglob("imports/"+ref+".json"))
        ix.write_bytes(b"[]")
        bad,req=ask("exec","check","--transcript",ref)
        assert "import_corrupt" in str(bad) and req=="[]"
        passed("redacted import, explicit text-only reference, unknown fields and tamper detection")
        diag=call("session","diagnostics",tid)
        assert diag["metadata_only"] and diag["rollout"]["sha256"]==sha(original) and diag["operations"]
        assert all(t not in str(diag) for t in ("PRIVATE_TEXT","local-dummy","SECRET_SECOND_RESULT",str(suite.home),"calc.py"))
        base.write(evidence/"diagnostics.json",diag)
        passed("separate metadata-only diagnostics without prompts, answers or local paths")
        sid=call("session","snapshot",tid)["backup"]
        assert len(call("session","snapshots"))==2
        assert call("recover",sid)["status"]=="unchanged"
        assert call("recover",earlier["backup"])["status"]=="diverged"
        call("recover",earlier["backup"],"--apply","--expected-sha256",sha(original),error="history_conflict")
        assert p.read_bytes()==original
        passed("valid newer history cannot be replaced by older snapshots")
        damaged=original+b'{"torn":'
        p.write_bytes(damaged)
        plan=call("recover",sid)
        assert plan["current_sha256"]==sha(damaged) and plan["status"]=="corrupt",plan
        call("recover",sid,"--apply","--expected-sha256","stale",error="history_conflict")
        assert p.read_bytes()==damaged
        result=call("recover",sid,"--apply","--expected-sha256",sha(damaged))
        assert result["applied"] and p.read_bytes()==original
        assert next(suite.home.rglob(sha(damaged)+".quarantine")).read_bytes()==damaged
        passed("torn write, hash-bound repair and retained original bytes")
        p.unlink()
        assert call("recover",sid)["status"]=="missing" and not p.exists()
        assert call("recover",sid,"--apply")["applied"] and p.read_bytes()==original
        r,payload=ask("resume",tid,"use history",response="RECOVERED")
        assert r["message"]=="RECOVERED" and "SECRET_SECOND_RESULT" in payload
        passed("deleted history recovered and resumed through upstream engine in a fresh process")
        stored=next(suite.home.rglob(sha(original)+".bin"))
        stored.write_bytes(original[:-1])
        call("recover",sid,"--apply",error="backup_corrupt")
        passed("bad backup checksum fails before touching current data")
    finally:
        suite.server.shutdown()
        suite.server.server_close()


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    args=parser.parse_args()
    drive(args.binary.resolve(),args.evidence.resolve())
