"""Local object retention, stale confirmation and reference safety."""
import argparse
import base64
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
    suite.config("patch=true","workspace_write")
    tests=[]
    def passed(title):
        tests.append(title)
        base.write(evidence/"artifacts.json",{"cases":tests,"real_model_calls":0,"sha256":sha(binary.read_bytes())})
        print("PASS",title,flush=True)
    def call(*args,error=None,raw=False):
        p=subprocess.run([str(binary),"--home",str(suite.home),"-C",str(suite.workspace),*args],capture_output=True,timeout=40)
        if error:
            assert p.returncode and error in str(p.stdout+p.stderr),(p.stdout[-350:],p.stderr[:300])
            return
        assert p.returncode==0,(args,p.stdout[-600:],p.stderr[:400])
        return p.stdout if raw else json.loads(p.stdout)
    def art(*args,**kw):return call("artifact",*args,**kw)
    def publish(name,data):
        (suite.workspace/name).write_bytes(data)
        v=art("put",name)
        assert v["sha256"]==sha(data) and v["bytes"]==len(data)
        return v
    try:
        data=("边界🔎"*90000).encode()
        a=publish("doc.txt",data)
        b=publish("doc2.txt",data)
        assert len(art("list"))==1 and a["mime"]=="text/plain" and set(b["sources"])=={"doc.txt","doc2.txt"}
        ident=a["sha256"]
        offset=0;combined=bytearray()
        while offset is not None:
            pg=art("page",ident,"--offset",str(offset),"--limit","262143")
            combined.extend(base64.b64decode(pg["base64"],validate=True))
            offset=pg["next"]
        assert combined==data and art("get",ident,raw=True)==data
        passed("deduplication, UTF-8 byte pages, source tracking and full byte hash")
        pinned=publish("note.json",b'{"title":"pin this"}')
        assert pinned["mime"]=="application/json"
        checkpoint=publish("before.txt",b"before")
        call("edit","replace","before.txt","--expected-sha256",checkpoint["sha256"],"--text","after")
        private=sha(b"after")
        art("get",private,error="artifact_not_found")
        used=publish("history.txt",b"this will be referenced")
        r=json.loads(suite.invoke("exec","Look at artifact "+used["sha256"],"--format","json",steps=["checked"])[0])
        call("session","snapshot",r["thread_id"])
        plan=art("cleanup","--days","0")
        assert set(plan["candidates"])=={ident,pinned["sha256"]},plan
        passed("private workspace edit content hidden, published checkpoint and conversation objects retained")
        art("pin",pinned["sha256"])
        art("cleanup","--days","0","--confirm",plan["revision"],error="artifact_plan_changed")
        assert art("get",ident,raw=True)==data
        current=art("cleanup","--days","0")
        assert current["candidates"]==[ident] and current["protected"]==3,current
        assert not art("cleanup")["candidates"]
        done=art("cleanup","--days","0","--confirm",current["revision"])
        assert done["applied"] and done["bytes"]==len(data) and len(art("list"))==3
        art("get",ident,error="artifact_not_found")
        assert art("get",checkpoint["sha256"],raw=True)==b"before"
        passed("pin invalidates confirmation, retention period and reviewed removal of unreferenced output only")
        (suite.home/"policy.toml").write_text('version=1\ndeny_paths=["history.txt"]\n',encoding="utf8")
        assert len(art("list"))==2
        art("get",used["sha256"],error="policy_denied")
        file=next(suite.home.rglob("objects/"+pinned["sha256"]))
        file.write_bytes(b"bad")
        art("get",pinned["sha256"],error="artifact_corrupt")
        passed("changed file policy and corruption stop byte delivery")
    finally:
        suite.server.shutdown()
        suite.server.server_close()


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    args=parser.parse_args()
    drive(args.binary.resolve(),args.evidence.resolve())
