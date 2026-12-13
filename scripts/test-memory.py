"""Check actual saved notes, read boundaries, and initial and subsequent provider inputs."""
import argparse
import hashlib
import importlib.util
from pathlib import Path
import time
import json
import subprocess

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)


def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    suite=base.Suite(binary,evidence,"")
    suite.config("memory=true\nauto_memory=true","workspace_write")
    tests=[]
    def passed(title):
        tests.append({"case":title})
        base.write(evidence/"memory.json",{"cases":tests,"real_model_calls":0,"sha256":hashlib.sha256(binary.read_bytes()).hexdigest()})
        print("PASS",title,flush=True)
    def mem(*args,err=None):
        cmd=[str(binary),"--home",str(suite.home),"-C",str(suite.workspace),"memory",*args]
        proc=subprocess.run(cmd,capture_output=True,timeout=40)
        if err:
            assert proc.returncode!=0 and err in str(proc.stdout+proc.stderr),(proc.stdout,proc.stderr)
            return
        assert proc.returncode==0,(args,proc.stdout,proc.stderr)
        return json.loads(proc.stdout) if proc.stdout.strip() else None
    def chat(prompt,steps=("ok",)):
        reply,req=suite.invoke("exec",prompt,"--format","json",steps=steps)
        return json.loads(reply),[str(item["input"]) for item in req]
    try:
        p=suite.workspace/"calc.py"
        original=p.read_bytes()
        sha=hashlib.sha256(original).hexdigest()
        mem("set","billing","first")
        file=next(suite.home.rglob("project-memory/*.json"))
        base.write(file,{"security":"LEGACY_VALUE"})
        assert mem("inspect")[0]["origin"]=="legacy"
        mem("set","billing","CHECK_CURRENCY_01","--source","calc.py","--source-sha256",sha,"--pin")
        assert mem("list")=={"security":"LEGACY_VALUE","billing":"CHECK_CURRENCY_01"}
        m=mem("inspect")[0]
        assert m["sha256"]==sha and m["pinned"] and m["status"]=="active" and m["origin"]=="user",m
        _,req=chat("currency")
        assert all(v in req[0] for v in ("LEGACY_VALUE","CHECK_CURRENCY_01",sha))
        passed("legacy migration, pin and file provenance in provider payload")
        p.write_bytes(original+b"# corrected\n")
        assert mem("inspect")[0]["status"]=="stale" and mem("search","billing")==[]
        mem("set","billing","test","--source","calc.py","--source-sha256",sha,err="stale_reference")
        _,req=chat("currency",steps=[("recall_memory",{"query":"billing"}),"done"])
        assert all("CHECK_CURRENCY_01" not in s for s in req)
        p.unlink()
        assert mem("inspect")[0]["status"]=="unavailable"
        p.write_bytes(original)
        assert mem("inspect")[0]["status"]=="active"
        passed("changed and missing evidence removed from both recall and automatic injection")
        authority=suite.home/"policy.toml"
        authority.write_text('version=1\ndeny_paths=["calc.py"]\n',encoding="utf8")
        try:
            assert mem("inspect")[0]["status"]=="unavailable"
            _,req=chat("billing")
            assert "CHECK_CURRENCY_01" not in req[0]
        finally:authority.unlink()
        mem("set","password","synthetic-value",err="sensitive_memory")
        mem("set","notes","Bearer example_fixture_1234",err="sensitive_memory")
        mem("set","a","test","--source","../home/config.toml",err="path_denied")
        assert len(mem("inspect"))==2
        passed("current policy rechecked before reading evidence, credential guard and traversal denial")
        n={"key":"billing","value":"not mine","previous_value":"CHECK_CURRENCY_01"}
        add={"key":"style","value":"Keep round trips deterministic","source":"calc.py","source_sha256":sha}
        r,req=chat("Remember coding style",steps=[("remember_memory",n),("remember_memory",add),"saved"])
        assert "memory_conflict" in req[1] and mem("list")["billing"]=="CHECK_CURRENCY_01"
        note=next(m for m in mem("inspect") if m["key"]=="style")
        assert note["thread_id"]==r["thread_id"] and note["origin"]=="session" and note["sha256"]==sha
        passed("model cannot overwrite a pinned note, model-created notes link back to their session")
        mem("set","期限","EXPIRES_SOON","--expires-utc",str(int(time.time())+4))
        mem("set","预算","变更费用前先核对模型价格")
        assert mem("search","调整模型的费用上限")[0]["key"]=="预算"
        mem("set","bad","expires","--expires-utc","12345",err="future")
        while time.time()<next(m["expires_utc"] for m in mem("inspect") if m["key"]=="期限"):time.sleep(.15)
        assert not mem("search","期限")
        _,req=chat("show notes")
        assert "EXPIRES_SOON" not in req[0] and "LEGACY_VALUE" in req[0]
        passed("Chinese phrase ranking, expiration, and explicit review of inactive notes")
        suite.config("memory=false\nauto_memory=true","workspace_write")
        mem("list",err="feature_disabled")
        _,req=chat("show notes")
        assert "LEGACY_VALUE" not in req[0]
        passed("feature turned off with existing data on disk")
    finally:
        suite.server.shutdown()
        suite.server.server_close()


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    args=parser.parse_args()
    drive(args.binary.resolve(),args.evidence.resolve())
