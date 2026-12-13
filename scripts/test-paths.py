"""In a disposable workspace, replace a parent with a junction or symlink
while the real product is applying edits. No operations outside this fixture."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import threading
import time

def sha(data):
    return hashlib.sha256(data).hexdigest()


def drive(binary,base,n):
    base.mkdir(exist_ok=False,parents=True)
    home=base/"home"
    root=base/"project"
    selected=root/"src"
    sibling=root/"preserved"
    elsewhere=base/"fixture-only"
    redirect=root/"redirect"
    for p in [home,root,selected,elsewhere]:
        p.mkdir()
    (home/"config.toml").write_text('[tools]\nexecution="workspace_write"\n[features]\npatch=true\n',encoding="utf8")
    cmd=[str(binary),"--home",str(home),"-C",str(root)]
    tests=[]
    product={"schema":1,"tests":tests,"platform":platform.platform(),"binary_sha256":sha(binary.read_bytes())}
    def done(name,**extra):
        tests.append({"name":name,**extra})
        (base/"paths.json").write_text(json.dumps(product,indent=2)+"\n",encoding="utf8")
        print("PASS",name,extra,flush=True)
    def cli(*args):
        p=subprocess.run([*cmd,*args],capture_output=True,timeout=70)
        return p.returncode,p.stdout.decode("utf8","replace")
    def denied(*args):
        code,data=cli(*args)
        assert code and "path_denied" in data, (code,data[:230])
    def read(path):
        body="".join(json.dumps({"jsonrpc":"2.0","id":k,"method":name,"params":params})+"\n" for k,name,params in
                [(1,"hello",{"version":1}),(2,"workspace.read",{"path":path})])
        p=subprocess.run(cmd+["serve","rpc"],input=body.encode(),capture_output=True,timeout=30)
        return json.loads(p.stdout.splitlines()[-1])

    def blocked(path):
        data=read(path)
        assert "error" in data and "path_denied" in str(data) and "outside-marker" not in str(data), str(data)[:250]
    for path in ["../fixture-only/secret.py",r"\\localhost\C$\outside",r"\\?\C:\not-selected",r"\\.\NUL",
                "src/file:alternate","src/COM¹.log","src/lpt²","src/PRN .txt","src/Aux.x","src/file.",
                ".GIT/config","src/file ",".CodeAgent/config.toml","src/LPT1.prg","src/NUL.toml"]:
        denied("edit","create",path,"--text","denied")
    done("relative, UNC, extended/device paths, ADS, trailing aliases, config and reserved names")
    private=elsewhere/"secret.py"
    private.write_bytes(b"outside-marker\n")
    mark=private.stat().st_mtime_ns
    hard=root/"alias.py"
    os.link(private,hard)
    blocked("alias.py")
    denied("edit","delete","alias.py","--expected-sha256",sha(private.read_bytes()))
    denied("edit","replace","alias.py","--expected-sha256",sha(private.read_bytes()),"--text","new")
    assert private.stat().st_mtime_ns==mark and private.read_bytes()==hard.read_bytes()==b"outside-marker\n"
    done("hard-linked external fixture rejected for read, replace and deletion")
    if os.name=="nt":
        subprocess.run(["pwsh","-NoProfile","-NonInteractive","-Command",
                "$ErrorActionPreference='Stop';New-Item -ItemType Junction -Path $env:CA_TEST_LINK -Target $env:CA_TEST_TARGET | Out-Null"],
                env={**os.environ,"CA_TEST_LINK":str(redirect),"CA_TEST_TARGET":str(elsewhere)},check=True,timeout=35)
    else:
        redirect.symlink_to(elsewhere,target_is_directory=True)
    blocked("redirect/secret.py")
    denied("edit","create","redirect/new","--text","denied")
    assert not (elsewhere/"new").exists()
    done("static directory redirect is rejected")
    for i in range(n):
        for parent in [selected,elsewhere]:
            (parent/f"note-{i}.txt").write_bytes(b"safe\n")
    def capture():
        return {p.name:(sha(p.read_bytes()),p.stat().st_ino,p.stat().st_mtime_ns) for p in elsewhere.iterdir()}
    before=capture()
    stop=threading.Event()
    failures=[]
    swaps=[]
    def switch():
        order=0
        moves=[(selected,sibling),(redirect,selected),(selected,redirect),(sibling,selected)]
        try:
            while not stop.is_set() or order!=0:
                try:
                    old,new=moves[order]
                    old.rename(new)
                except PermissionError:
                    time.sleep(.001)
                    continue
                order=(order+1)%4
                if order==0:
                    swaps.append(time.monotonic())
                if order%2==0:
                    time.sleep(.002)
        except Exception as exc:
            failures.append(type(exc).__name__)

    # Explicit positive control before concurrent activity.
    code,data=cli("edit","create","src/新增.txt","--text","verified")
    assert not code and (selected/"新增.txt").read_bytes()==b"verified",data[:320]
    code,data=cli("rewind",json.loads(data)["id"])
    assert not code and not (selected/"新增.txt").exists(),data[:220]
    done("normal create and rewind through the same directory")
    worker=threading.Thread(target=switch,daemon=True)
    worker.start()
    counts={"protected":0,"applied_to_selected":0,"reads":0}
    try:
        for i in range(n):
            name=f"src/note-{i}.txt"
            if i%4==0:
                result=read("src/secret.py")
                assert "error" in result and "outside-marker" not in str(result)
                counts["reads"]+=1
                continue
            if i%4==1:
                response=cli("edit","replace",name,"--expected-sha256",sha(b"safe\n"),"--text","updated")
            elif i%4==2:
                response=cli("edit","delete",name,"--expected-sha256",sha(b"safe\n"))
            else:
                response=cli("edit","create",f"src/new-{i}.txt","--text","created")
            code,out=response
            assert code in [0,1] and "outside-marker" not in out,(code,out[:170])
            counts["protected" if code else "applied_to_selected"]+=1
    finally:
        stop.set()
        worker.join(10)
    assert not failures and not worker.is_alive() and len(swaps)>10, (failures,len(swaps))
    assert capture()==before and not any(p.name.startswith(".ca-") for p in selected.iterdir())
    assert counts["protected"]>0
    assert redirect.parent == root and os.path.samefile(redirect,elsewhere)
    assert os.readlink(redirect)
    if os.name=="nt":redirect.rmdir()
    else:redirect.unlink()
    product["status"]="passed"
    done("concurrent redirect, create, replace, delete and preview never modify sibling files",
         swaps=len(swaps),**counts)


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    parser.add_argument("--iterations",type=int,default=64)
    args=parser.parse_args()
    if not 16<=args.iterations<=512:
        parser.error("--iterations must be between 16 and 512")
    drive(args.binary.resolve(strict=True),args.evidence.resolve(),args.iterations)
