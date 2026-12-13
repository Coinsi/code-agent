"""Launch a real Node client, exercise the Rust RPC and verify the persisted projection in a fresh process."""
import argparse,hashlib,importlib.util,json,subprocess
from pathlib import Path

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,evidence,"")
    s.config("patch=true","workspace_write",strict=True)
    cmd=[str(binary),"--home",str(s.home),"-C",str(s.workspace)]
    def call(*args,error=None):
        p=subprocess.run(cmd+list(args),capture_output=True,timeout=60)
        if error:
            assert p.returncode and error in str(p.stdout+p.stderr),(p.stdout,p.stderr)
            return
        assert p.returncode==0,(p.stdout,p.stderr)
        return json.loads(p.stdout)
    try:
        def create(name):
            return ("edit_file",{"operation":"create","path":name,"text":"reversible\n"})
        s.model.steps=[create("from-sdk.txt"),"SDK_FINISHED",create("cancelled.txt"),"SDK_RESUMED"]
        node=subprocess.run(["node",str(Path(__file__).with_name("sdk.cjs")),str(binary),str(s.workspace),str(s.home)],capture_output=True,text=True,encoding="utf8",errors="replace",timeout=190)
        print(node.stdout,flush=True)
        (evidence/"node.log").write_text(node.stdout+node.stderr,encoding="utf8")
        assert node.returncode==0,node.stderr
        assert not s.model.steps
        data=json.loads(node.stdout.strip().splitlines()[-1])
        req=str(s.model.requests[0])
        assert "二行🔎" in req and "开头" not in req and "结尾" not in req and "DIAG_LOCAL_ONLY" in req,req[-1500:]
        assert data["sha256"]==hashlib.sha256((s.workspace/"from-sdk.txt").read_bytes()).hexdigest()
        tid=data["thread"]
        trace=next(s.home.rglob("traces/"+tid+".jsonl"))
        original=trace.read_bytes()
        baseline=call("trace",tid)
        stats=call("stats")
        assert stats["turns"]["completed"]==2 and stats["elapsed_ms"]["p95"] is not None
        rows=original.splitlines(keepends=True)
        try:
            trace.write_bytes(rows[0]+original+rows[-1]+b'{"version":1,')
            assert call("trace",tid)==baseline
            assert call("stats")==stats
            print("PASS duplicate delivery and interrupted tail, stable causal replay and accounting")
            different=json.loads(rows[-1])
            different["data"]["status"]="unknown"
            trace.write_bytes(original+json.dumps(different).encode()+b"\n")
            call("trace",tid,error="conflicting duplicate")
            trace.write_bytes(rows[1]+rows[0]+b"".join(rows[2:]))
            call("stats",error="out of sequence")
            print("PASS conflicting duplicate and reordered record rejected")
        finally:trace.write_bytes(original)
        base.write(evidence/"sdk.json",{"binary":hashlib.sha256(binary.read_bytes()).hexdigest(),"live_model_calls":0,
            "checks":["hello/version/permission","Unicode selection and diagnostics","approved edit/preview","live cursor","cancel edit","server restart/resume","deduplication","conflicting duplicate","out of sequence"],"trace":baseline,"stats":stats})
    finally:s.server.shutdown();s.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    a=p.parse_args()
    drive(a.binary.resolve(),a.evidence.resolve())
