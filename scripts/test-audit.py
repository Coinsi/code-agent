"""Local policy ceiling and minimized, signed audit export."""
import argparse
import base64
import copy
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys

HERE=Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location("base", HERE/"test-mainstream.py")
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)


def main(opts):
    binary=opts.binary.resolve()
    evidence=opts.evidence.resolve()
    evidence.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,evidence,"")
    cmd=[binary,"--home",s.home,"-C",s.workspace]
    reports=[]
    def passed(t):
        print("PASS",t,flush=True)
        reports.append(t)
        with binary.open("rb") as f:
            base.write(evidence/"events.json",{"schema":1,"tests":reports,"sha256":hashlib.file_digest(f,"sha256").hexdigest(),"os":sys.platform})
    def run(*args,data=None,error=None,home=None):
        argv=cmd.copy()
        if home:argv[2]=home
        p=subprocess.run(argv+list(args),input=None if data is None else json.dumps(data).encode(),
            capture_output=True,timeout=120,env=dict(os.environ,PROGRAMDATA=str(s.workspace)))
        if error:
            assert p.returncode and error.lower() in (p.stdout+p.stderr).decode(errors="replace").lower(), (args,p.stdout[-300:],p.stderr[-300:])
            return
        assert not p.returncode,(p.stdout[-300:],p.stderr[-300:])
        return json.loads(p.stdout)
    try:
        s.config("exec=true\npatch=true","workspace_write")
        policy=s.home/"policy.toml"
        policy.write_text('version=1\nrequire_approval=true\ndeny_paths=["confidential-canary/**"]\nask_tools=["read_file"]\n')
        blocked=s.workspace/"confidential-canary";blocked.mkdir()
        (blocked/"source.txt").write_text("HIDDEN_INPUT_SENTINEL")
        (s.workspace/".codeagent").mkdir(exist_ok=True)
        (s.workspace/".codeagent/policy.toml").write_text("version=1\nrequire_approval=false\nallow_network=true")
        (s.workspace/"CodeAgent").mkdir()
        (s.workspace/"CodeAgent/policy.toml").write_text("invalid programdata override")
        effective=run("policy")
        assert effective["require_approval"] and effective["deny_paths"] and not effective["system_policy"] and effective["user_policy"]
        assert "confidential-canary" not in json.dumps(effective)
        if os.name=="nt":
            # Minimal worker environment and a spoofed drive must resolve the
            # same machine policy. Keep the host environment untouched.
            minimal={k:v for k,v in os.environ.items() if k.upper() in ("SYSTEMROOT","WINDIR","PATH","TEMP","TMP","USERPROFILE","HOME","APPDATA","LOCALAPPDATA")}
            for env in (minimal,dict(minimal,SystemDrive="Z:",ProgramData=str(s.workspace),ALLUSERSPROFILE=str(s.workspace))):
                check=subprocess.run(cmd+["policy"],env=env,capture_output=True,timeout=25)
                assert check.returncode==0 and json.loads(check.stdout)==effective,(check.stdout,check.stderr)
            passed("machine policy independent of missing or spoofed SystemDrive, ProgramData and ALLUSERSPROFILE")
        run("edit","create","confidential-canary/write.txt","--text","denied",error="policy_denied")
        assert not (blocked/"write.txt").exists()
        assert run("audit-key")["initialized"] is False
        run("audit-export",error="audit_key")
        passed("project and environment cannot supply or relax policy, missing key does not silently create identity")
        s.model.steps=[("read_file",{"path":"calc.py"})]
        out,_=s.invoke("exec","USER_CANARY_PRIVATE","--format","json",steps=s.model.steps,expect=3)
        tid=json.loads(out)["thread_id"]
        assert json.loads(out)["status"]=="approval_required"
        policy.write_text('version=1\ndeny_paths=["confidential-canary/**"]\n')
        s.model.steps=[("read_file",{"path":"calc.py"}),"MODEL_PRIVATE_CANARY"]
        result=run("exec","NEW_PRIVATE_CANARY","--format","json")
        assert result["status"]=="completed",result
        tid2=result["thread_id"]
        if opts.browser:
            p=subprocess.Popen(cmd+["ui","--no-open"],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(HERE/"audit.cjs"),evidence,opts.browser],capture_output=True,
                    text=True,input=url,encoding="utf8",errors="replace",timeout=155)
                if q.returncode:raise AssertionError(q.stderr.replace(url,"[local]")[-900:])
                p.wait(25)
                exported=json.loads((evidence/"signed.json").read_bytes())
            finally:
                if p.poll() is None:p.terminate();p.wait()
            passed("Chromium policy summary, explicit local key creation and signed JSON download")
        else:
            run("audit-key","--create")
            exported=run("audit-export")
        pin=run("audit-key")["key_sha256"]
        assert pin==run("audit-key","--create")["key_sha256"]
        assert hashlib.sha256(base64.b64decode(exported["public_key"])).hexdigest()==pin
        def verify(data,expected=None):
            return run("audit-verify","--key-sha256",pin,data=data,error=expected)
        info=verify(exported)
        assert info["verified"]
        rows=info["report"]["records"]
        assert len({v["thread_id"] for v in rows})==2
        assert len({v["policy_sha256"] for v in rows if v["kind"]=="thread.started"})==2
        assert any(v.get("outcome")=="approval_required" for v in rows)
        assert any(v.get("category")=="inspect" and v.get("success") for v in rows)
        for token in ["CANARY","calc.py","confidential-canary","marker_alpha","gpt-5","127.0.0.1","offline-","project","/engine/",str(evidence)]:
            assert token not in json.dumps(info),token
        single=run("audit-export","--thread",tid2,"--after","1")
        records=verify(single)["report"]["records"]
        assert records and all(v["thread_id"]==tid2 and v["seq"]>1 for v in records)
        passed("pinned Ed25519 report with policy transitions, classification, thread filter and no message, path, tool or model strings")
        run("audit-verify","--key-sha256","0"*64,data=exported,error="signer not trusted")
        fake=copy.deepcopy(exported)
        decoded=json.loads(base64.b64decode(fake["payload_base64"]))
        decoded["records"]=decoded["records"][:-1]
        bad=json.dumps(decoded).encode()
        fake["payload_base64"]=base64.b64encode(bad).decode()
        fake["payload_sha256"]=hashlib.sha256(bad).hexdigest()
        verify(fake,"bad signature")
        verify(dict(exported,excess=True),"malformed envelope")
        passed("independent signer pin, tampered payload with recomputed checksum, and unrecognized envelope fields rejected")
        if os.name!="nt":
            secret=s.home/"audit/signing-key.v1"
            assert secret.stat().st_mode&0o077==0
            secret.chmod(0o644)
            run("audit-export",error="owner-only")
            secret.chmod(0o600)
            passed("private key file must be owner-only")
        p=next(s.home.rglob("traces/"+tid+".jsonl"))
        original=p.read_bytes()
        p.write_bytes(original+b'{"partial":')
        run("audit-export",error="audit_incomplete")
        p.write_bytes(original)
        passed("partially written trace cannot be signed as complete")
    finally:
        s.server.shutdown();s.server.server_close()


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path)
    main(p.parse_args())
