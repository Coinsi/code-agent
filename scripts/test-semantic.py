"""Explicit local semantic project memory acceptance. Only disposable notes are embedded."""
import argparse,hashlib,json,os,site,subprocess,sys,time
from pathlib import Path

def run(a):
    p=a.evidence.resolve()
    p.mkdir(parents=True,exist_ok=False)
    home=p/"home";home.mkdir()
    pr=p/"project";pr.mkdir()
    env={k:v for k,v in os.environ.items() if not k.upper().endswith(("_KEY","TOKEN","SECRET"))}
    cmd=[a.binary.resolve(strict=True),"--home",home,"-C",pr]
    data={"binary":hashlib.sha256(cmd[0].read_bytes()).hexdigest(),"tests":[],"hosted_model_calls":0,"local":"MiniLM"}
    def passed(name):
        print("PASS",name,flush=True)
        data["tests"].append(name)
        (p/"semantic.json").write_text(json.dumps(data,ensure_ascii=False,indent=2),encoding="utf8")
    def invoke(parts):
        return subprocess.Popen([*cmd,"memory",*parts],stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env)
    def call(*args,err=None):
        child=invoke(args)
        out,errors=child.communicate(timeout=230)
        if err:
            assert child.returncode and err in str(errors+out),(child.returncode,errors[:200])
        else:
            assert not child.returncode,errors[:400]
            return json.loads(out or "null")
    model=dict(python=sys.executable,directory=str(a.embedding.resolve(strict=True)),kind="embedding",cache=True)
    if a.user_packages:model["packages"]=site.getusersitepackages()
    (home/"models.json").write_text(json.dumps({"local-notes":model}),encoding="utf8")
    cfg=home/"config.toml"
    enabled='[tools]\nexecution="workspace_write"\napproval="strict"\n[sandbox]\nrequired=false\nnetwork=true\n[features]\nexec=true\nmemory=true\n'
    cfg.write_text(enabled.replace("exec=true","exec=false"),encoding="utf8")
    key="refunds";source=pr/"policy.txt";source.write_bytes(b"v1")
    call("set",key,"Customers may return defective purchases within thirty days for a full refund.","--source","policy.txt")
    call("set","validation","When reviewing code, run unit tests before committing any changes.")
    call("set","freight","International parcels are shipped by express courier once a week.","--pin")
    call("set","billing","Invoices are payable by bank transfer at the end of the month.")
    q="收到坏掉的商品应该怎样退钱"
    args=["search",q,"--model","local-notes","--limit","3"]
    call(*args,err="policy_denied")
    cfg.write_text(enabled,encoding="utf8")
    assert call("search",q)==[]
    assert call("search","refunds")[0]["key"]==key
    call("search",q,"--model","not-installed",err="model_not_configured")
    call(*args,"--offset","66",err="invalid_input")
    passed("opt-in host policy, exact keyword fallback, local model registry and limits")
    found=call(*args)
    data["scores"]=[[r["key"],r["score"]] for r in found]
    assert len(found)==3 and found[0]["key"]==key and not found[0]["exact"],data["scores"]
    assert all(-1<=r["score"]<=1 and len(r["revision"])==64 for r in found)
    assert found[0]["sha256"]==hashlib.sha256(source.read_bytes()).hexdigest()
    assert not list(home.rglob("vectors/*.json"))
    passed("Chinese question ranks English refund convention over unrelated pinned note, no persisted vectors")
    import psutil
    child=invoke(args)
    try:
        start=time.monotonic()
        while time.monotonic()-start<45:
            if any("python" in proc.name().lower() for proc in psutil.Process(child.pid).children(recursive=True)):
                source.write_bytes(b"v2")
                break
            time.sleep(.01)
        else:raise AssertionError("runtime not observed")
        out,err=child.communicate(timeout=230)
        assert child.returncode and b"memory_conflict" in err+out and b"defective purchases" not in out,(child.returncode,err[:220])
    finally:
        if child.poll() is None:child.terminate();child.wait(20)
    assert key not in str(call(*args))
    source.write_bytes(b"v1")
    alias="billing"
    found=call("search",alias,"--model","local-notes","--limit","1")
    assert len(found)==1 and found[0]["key"]==alias and found[0]["exact"]
    passed("file changed during inference rejected, stale source excluded from next request, exact title first")
    policy=home/"policy.toml"
    policy.write_text('version=1\ndeny_tools=["recall_memory"]\n',encoding="utf8")
    call(*args,err="policy_denied")
    policy.unlink()
    cfg.write_text(enabled.replace("memory=true","memory=false"),encoding="utf8")
    call(*args,err="policy_denied")
    cfg.write_text(enabled,encoding="utf8")
    passed("managed recall policy and disabled memory block semantic access")
    if a.browser:
        with open(p/"web.log","wb") as log:
            service=subprocess.Popen([*cmd,"ui","--no-open"],stdout=subprocess.PIPE,stderr=log,env=env)
            try:
                url=json.loads(service.stdout.readline())["url"]
                subprocess.run(["node",Path(__file__).with_name("semantic.cjs"),p,a.browser],input=url.encode(),timeout=240,check=True,env=env)
            finally:
                if service.poll() is None:service.terminate();service.wait(20)
        passed("real Chromium desktop and phone with local semantic results, reset and no provider call")
    assert not list(home.rglob("vectors/*.json"))

if __name__=="__main__":
    ap=argparse.ArgumentParser()
    for option in ("binary","evidence","embedding"):
        ap.add_argument("--"+option,type=Path,required=True)
    ap.add_argument("--user-packages",action="store_true")
    ap.add_argument("--browser")
    run(ap.parse_args())
