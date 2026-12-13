"""Project memory upgrades. Only the optional --full case fills a private Docker tmpfs."""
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

def sha(data):
    return hashlib.sha256(data).hexdigest()

def interrupt(cmd,file,backup_dir,ticket):
    """Block replacement on just the fixture file, kill the owned process after the archive appears."""
    import ctypes
    import ctypes.wintypes as w
    k=ctypes.WinDLL("kernel32",use_last_error=True)
    k.CreateFileW.argtypes=[w.LPCWSTR,w.DWORD,w.DWORD,w.LPVOID,w.DWORD,w.DWORD,w.HANDLE]
    k.CreateFileW.restype=w.HANDLE
    k.CloseHandle.argtypes=[w.HANDLE]
    handle=k.CreateFileW(str(file),0x80000000,3,None,3,0,None)
    if handle in (None,ctypes.c_void_p(-1).value):raise ctypes.WinError(ctypes.get_last_error())
    before=set(backup_dir.glob("*.snapshot"))
    try:
        with subprocess.Popen([*cmd,"memory","migrate","--approve",ticket],stdout=subprocess.PIPE,stderr=subprocess.PIPE) as p:
            try:
                until=time.monotonic()+60
                while time.monotonic()<until and not (set(backup_dir.glob("*.snapshot"))-before):
                    if p.poll() is not None:break
                    time.sleep(0.002)
                assert p.poll() is None and len(set(backup_dir.glob("*.snapshot"))-before)==1,"archive was not observed before interruption"
            finally:
                if p.poll() is None:p.kill()
                p.wait(20)
    finally:
        assert k.CloseHandle(handle)

def check(a):
    binary=a.binary.resolve()
    p=a.evidence.resolve()
    if a.full:
        spec=importlib.util.spec_from_file_location("faults",Path(__file__).with_name("test-faults.py"))
        faults=importlib.util.module_from_spec(spec)
        spec.loader.exec_module(faults)
        mount=Path("/scratch")
        total=faults.small_tmpfs(mount)
        assert p.parent==mount
    p.mkdir(parents=True,exist_ok=False)
    home=p/"data"
    project=p/"项目"
    project.mkdir()
    home.mkdir()
    config=home/"config.toml"
    config.write_text('[features]\nmemory=true\n',encoding="utf8")
    cmd=[binary,"--home",home,"-C",project]
    tests=[]
    report={"schema":1,"binary_sha256":sha(binary.read_bytes()),"tests":tests,"model_calls":0}
    def passed(name):
        print("PASS",name,flush=True)
        tests.append(name)
        (p/"migration.json").write_text(json.dumps(report,indent=2)+"\n",encoding="utf8")
    def mem(*args,error=False):
        r=subprocess.run([*cmd,"memory",*args],capture_output=True,timeout=50)
        if error:
            assert r.returncode!=0,(args,r.stdout[:400])
            return r.stdout+r.stderr
        assert r.returncode==0,(args,r.stdout[:400],r.stderr[-300:])
        return json.loads(r.stdout) if r.stdout.strip() else None
    def apply(*args):
        return mem(*args,"--approve",mem(*args)["approval_sha256"])

    assert mem("backups")=={"current":{"status":"missing"},"backups":[],"limit":24}
    assert not list(home.rglob("memory-backups")) and not list(home.rglob("project-memory"))
    mem("set","seed","one")
    file,=home.rglob("project-memory/*.json")
    legacy='{\n "version" : "literal", "one": "ORIGINAL_PRIVATE_CANARY", "second": "中文样本" }\n'.encode()
    file.write_bytes(legacy)
    assert mem("list")==json.loads(legacy)
    preview=mem("migrate")
    assert preview["from"]==1 and preview["to"]==2 and not preview["applied"]
    assert preview["current"]=={"status":"legacy","version":1,"sha256":sha(legacy),"notes":3}
    assert file.read_bytes()==legacy and not list(home.rglob("memory-backups"))
    assert "PRIVATE_CANARY" not in str(preview)
    file.write_bytes(legacy+b"\n")
    mem("migrate","--approve",preview["approval_sha256"],error=True)
    assert file.read_bytes()==legacy+b"\n" and not list(home.rglob("*.snapshot"))
    passed("read-only discovery, legacy version key, metadata-only preview and stale approval refusal")

    file.write_bytes(legacy)
    migrated=mem("migrate","--approve",preview["approval_sha256"])
    assert migrated["applied"] and migrated["new_sha256"]==sha(file.read_bytes())
    assert mem("list")==json.loads(legacy) and all(n["origin"]=="legacy" for n in mem("inspect"))
    assert "PRIVATE_CANARY" not in str(migrated)+str(mem("backups"))
    first=migrated["backup"]["id"]
    vault,=home.rglob("memory-backups")
    old=vault/(first+".snapshot")
    assert sha(old.read_bytes())==first
    assert mem("restore",first)["status"]=="rollback"
    assert apply("restore",first)["applied"] and file.read_bytes()==legacy
    assert mem("backup")["id"]==first and len(mem("backups")["backups"])==1
    assert mem("restore",first)["status"]=="unchanged"
    passed("backup verified before replacement, rollback recovers exact original bytes, deduplication")

    assert apply("migrate")["applied"]
    rollback=mem("restore",first)
    mem("set","new","work retained","--pin")
    changed=file.read_bytes()
    assert json.loads(changed)["notes"]["new"]["pinned"]
    mem("restore",first,"--approve",rollback["approval_sha256"],error=True)
    blocked=mem("restore",first)
    assert blocked["status"]=="diverged" and "approval_sha256" not in blocked and file.read_bytes()==changed
    current=mem("backup")["id"]
    file.unlink()
    assert mem("restore",current)["status"]=="missing"
    assert apply("restore",current)["applied"] and file.read_bytes()==changed
    passed("later modifications and stale restore protected, missing store recovery preserves pinned metadata")

    for unknown in [b'{"version":3,"notes":{}}',b'{"abc":"x","abc":"y"}',changed.replace(b'"version":2',b'"version":1,"version":2')]:
        file.write_bytes(unknown)
        assert mem("backups")["current"]["status"]=="unsupported"
        assert mem("restore",current)["status"]=="diverged"
        mem("backup",error=True)
        mem("migrate",error=True)
        assert file.read_bytes()==unknown
    torn=b'{"version":2,"notes":{"one":'
    file.write_bytes(torn)
    assert mem("restore",current)["status"]=="corrupt"
    r=apply("restore",current)
    assert r["applied"] and r["quarantined_sha256"]==sha(torn) and file.read_bytes()==changed
    assert (vault/(sha(torn)+".quarantine")).read_bytes()==torn
    passed("unknown schemas and duplicate keys fail closed, only broken JSON is quarantined and repaired")

    # A backup from a different workspace in the same home must not be importable.
    original=project
    try:
        other=p/"other"
        other.mkdir()
        cmd[-1]=other
        mem("set","other","another")
        other_id=mem("backup")["id"]
        other_vault=next(home.rglob(other_id+".snapshot")).parent
        shutil.copyfile(old,other_vault/old.name)
        mem("restore",first,error=True)
        assert mem("list")=={"other":"another"}
    finally:cmd[-1]=original
    stale=mem("remove-backup",first)
    old.write_bytes(b"damaged snapshot")
    assert any(x["id"]==first and x["status"]=="corrupt" for x in mem("backups")["backups"])
    mem("restore",first,error=True)
    mem("restore","../invalid",error=True)
    mem("remove-backup",first,"--approve",stale["approval_sha256"],error=True)
    assert old.exists() and apply("remove-backup",first)["removed"]
    assert not old.exists() and file.read_bytes()==changed
    assert apply("remove-backup",current)["removed"] and not mem("backups")["backups"]
    passed("workspace binding, path validation, corrupt archive detection and digest-bound removal")

    if os.name=="nt" or a.full:
        file.write_bytes(legacy)
        ticket=mem("migrate")["approval_sha256"]
        if os.name=="nt":interrupt(cmd,file,vault,ticket)
        else:
            mem("backup")
            with tempfile.TemporaryFile(dir=mount,buffering=0) as filler:
                try:
                    for _ in range((total>>16)+2):filler.write(b"x"*65536)
                    raise AssertionError("expected ENOSPC")
                except OSError as problem:
                    assert problem.errno==errno.ENOSPC
                assert shutil.disk_usage(mount).free==0
                err=mem("migrate","--approve",ticket,error=True)
                assert b"No space left" in err or b"os error 28" in err,err[-400:]
            report["private_tmpfs"]=total
        assert file.read_bytes()==legacy
        snap,=mem("backups")["backups"]
        assert snap["status"]=="verified" and snap["sha256"]==sha(legacy)
        assert mem("migrate","--approve",ticket)["applied"]
        assert apply("restore",snap["id"])["applied"] and file.read_bytes()==legacy
        assert apply("remove-backup",snap["id"])["removed"]
        passed(("Windows process killed" if os.name=="nt" else "private Linux tmpfs ENOSPC")+" after archive, original intact, retry succeeds and is reversible")

    file.write_bytes(legacy)
    config.write_text("[features]\nmemory=false\n",encoding="utf8")
    for op in ("backups","backup","migrate"):
        assert b"feature_disabled" in mem(op,error=True)
    assert file.read_bytes()==legacy
    config.write_text("[features]\nmemory=true\n",encoding="utf8")
    passed("memory feature policy disables discovery and mutations")

    if a.browser:
        with open(p/"web.log","wb") as log:
            service=subprocess.Popen([*cmd,"ui","--no-open"],stdout=subprocess.PIPE,stderr=log)
            try:
                url=json.loads(service.stdout.readline())["url"]
                subprocess.run(["node",Path(__file__).with_name("migration.cjs"),p,a.browser],input=url.encode(),timeout=180,check=True)
            finally:
                if service.poll() is None:service.terminate();service.wait(20)
        assert file.read_bytes()==legacy and not mem("backups")["backups"]
        passed("desktop and phone preview, migrate, restore and explicit cleanup through Chromium")

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    parser.add_argument("--browser")
    parser.add_argument("--full",action="store_true")
    check(parser.parse_args())
