"""Run reproducible product contracts against one frozen executable.

Usage: python -X utf8 scripts/accept.py --binary PATH --out NEW --suite core
Use --resume on the same executable to rerun failures and interrupted tests.
No existing report or project directory is removed or reused. No test uses a
cloud model. Additional suites require explicit local tools and permissions.
"""
from __future__ import annotations
import argparse
import build_identity
import concurrent.futures
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time
import uuid

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
CORE = """providers verification comparison agents memory-lifecycle mcp process policy
           memory context artifacts recovery scheduler plugins server meter audit workflow
           paths worktrees leases workspace cli goals brief catalog skills portable pulls
           terminal faults patch web guide fairness scopes migration git-recovery""".split()
OPTIONAL = "sdk tui tools roadmap safety workbench shared editor appcontainer wsl schema".split()
BROWSER = "apps browser companion browsing follow-up workbench shared".split()
BOTH = "brief browsing catalog companion comparison follow-up goals patch portable pulls skills sync workbench workflow".split()
MAYBE = "audit cli faults web migration".split()
MINIMUM = {
    "web": 8, "guide": 8, "fairness": 3, "scopes": 7, "migration": 6, "agents": 8, "artifacts": 4, "comparison": 5, "context": 14, "leases": 3, "mcp": 9,
    "memory": 6, "memory-lifecycle": 11, "meter": 6, "process": 6, "providers": 45,
    "recovery": 7, "scheduler": 9, "server": 4, "verification": 13, "workspace": 10,
    "git-recovery": 6, "terminal": 9, "worktrees": 7, "goals": 5, "audit": 4, "policy": 4, "patch": 6,
    "cli": 6, "workbench": 8, "safety": 12, "sdk": 9, "tools": 15, "basic": 13, "compat": 10, "roadmap": 15,
    "tui": 8, "appcontainer": 6, "wsl": 7, "apps": 3, "shared": 6, "editor": 4,
    "plugins": 7, "skills": 6, "browser": 5, "paths": 5, "portable": 4, "brief": 6,
    "workflow": 4, "catalog": 3, "pulls": 4,
}
NONSTANDARD = dict(audit="events", patch="events", tools="result", mainstream="result", roadmap="result",
                   tui="result", browser="flows", schema="cli", fixtures="integration-result")
FIXTURES = ["loop-tool-loop","loop-truncated-tool","loop-strict-approval","loop-text-only"]
SUITES = {
    "core": CORE,
    "ci": CORE+["basic", "compat", "sync", "workbench", "sdk", *FIXTURES],
    "unix": CORE+["basic", "compat", "sync", "workbench", "tui", *FIXTURES],
    "desktop": BROWSER+list(dict.fromkeys(BOTH+MAYBE))+["appcontainer"]*int(sys.platform=="win32"),
    "windows": ["safety","tui","appcontainer","wsl","editor","tools","roadmap","sdk","schema",*FIXTURES],
    "browser": list(dict.fromkeys(BROWSER+BOTH+["audit", "cli", "faults"])),
}
ALL = sorted(set(sum(SUITES.values(),[])) | set(OPTIONAL))
BASIC = "tools sessions plan review attachments mcp providers delegation memory auto_memory compaction extensions web".split()
COMPAT = "files sessions_plus budget_model control_live jobs trees search_tools plugin mcp_transport service".split()
def now():
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")
def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream,"sha256").hexdigest()
def save(path,obj):
    temp=path.with_name("."+path.name+"."+uuid.uuid4().hex+".partial")
    with temp.open("x",encoding="utf8",newline="\n") as f:
        json.dump(obj,f,ensure_ascii=False,indent=2)
        f.write("\n")
        f.flush()
        os.fsync(f.fileno())
    temp.replace(path)

def command(args, kind, path):
    module = {"tools":"mainstream","basic":"mainstream","compat":"roadmap","schema":"cli"}.get(kind,kind)
    opts=[]
    dst="--evidence"
    report=NONSTANDARD.get(kind,kind)+".json"
    if kind in FIXTURES:
        module="fixture"
        dst="--evidence-dir"
        report="integration-result.json"
        opts=["--scenario",kind[5:]]
    if kind=="safety":
        dst="--output-root"
        report="*/result.json"
    elif kind=="basic":
        opts=["--only",*BASIC]
        report="result.json"
    elif kind=="compat":
        opts=["--only",*COMPAT]
        report="result.json"
    elif kind=="roadmap":
        if not args.code_root or not args.browser:
            raise ValueError("roadmap needs --code-root and --browser")
        opts=["--code-root",args.code_root,"--browser",args.browser]
    elif kind=="schema":
        opts=["--validate-schema"]
        if args.browser:
            opts.extend(["--browser",args.browser])
    elif kind in BOTH:
        opts=["--browser",args.browser] if args.browser else ["--no-browser"]
    elif kind in MAYBE or kind in BROWSER or kind=="appcontainer":
        if args.browser:
            opts=["--browser",args.browser]
        elif kind in BROWSER:
            raise ValueError(kind+" requires --browser")
    if kind=="scopes":
        opts=["--guarded"]
    if kind=="memory-lifecycle" and args.previous:
        opts=["--previous",args.previous]
    if kind in ("skills","plugins"):
        for source in args.example:
            opts.extend(["--example",source])
    if kind=="browser" and args.playwright:
        opts.extend(["--playwright",args.playwright])
    return [sys.executable,"-X","utf8","-B",args.snapshot/"scripts"/f"test-{module}.py","--binary",args.binary,dst,path,*opts],report

def validate(kind, sha256, report, args):
    data=json.loads(report.read_bytes())
    if data.get("status","passed") not in ["passed","ok","completed"] or data.get("failures"):
        raise ValueError("unsuccessful suite in report")
    if kind in FIXTURES:
        if (data.get("scenario")!=kind[5:] or data.get("status")!="passed"
                or Path(data["binary"]).resolve()!=args.binary or not data["response_count"]):
            raise ValueError("missing fixture proof")
        return 1
    if kind=="editor":
        archive=list(report.parent.glob("*.vsix"))
        if len(archive)!=2 or any(sha(f)!=data["sha256"] for f in archive):
            raise ValueError("editor extension missing or mismatched")
    stamps={data.get(k) for k in ("sha256","binary_sha256","binary","product_sha256") if isinstance(data.get(k),str)}
    if sha256 not in stamps:
        raise ValueError("binary fingerprint missing or mismatched")
    rows=next((data.get(k) for k in ("tests","checks","cases","passed") if isinstance(data.get(k),list)),[])
    if len(rows)<MINIMUM.get(kind,1):
        raise ValueError(f"partial report ({len(rows)} entries)")
    if kind in ("compat","basic","tools","roadmap","safety","providers"):
        if not all(row["status"]=="passed" for row in rows):
            raise ValueError("a case was skipped or failed")
    if kind=="plugins":
        manifests=data.get("manifests",[])
        if (len(manifests)!=len(args.example)
                or any(not m.get("manifest_sha256") or len(m["manifest_sha256"])!=64 for m in manifests)
                or not data.get("compatibility",{}).get("hook_events")):
            raise ValueError("missing plugin compatibility or supplied manifest inspection")
    if kind=="tools" and "container" not in {row["case"] for row in rows}:
        raise ValueError("missing container runtime exercise")
    if kind=="scopes" and (not data["uses_synthetic_values_only"] or data["hosted_model_calls"]):
        raise ValueError("credential scope fixtures require synthetic values only")
    if kind=="fairness" and data["max_live"]!=8:
        raise ValueError("did not exercise full worker concurrency")
    if kind=="basic" and sorted(row["case"] for row in rows)!=sorted(BASIC):
        raise ValueError("missing core task")
    if kind=="compat" and sorted(row["name"] for row in rows)!=sorted(COMPAT):
        raise ValueError("missing integration task")
    if any(isinstance(row,dict) and (row.get("passed") is False or row.get("ok") is False) for row in rows):
        raise ValueError("failed assertion")
    return len(rows)


def run_case(args, name, row, stamp):
    root=args.out/row["attempt"]
    dst=root/"proof"
    log=root/"console.txt"
    start=time.monotonic()
    state={"state":"failed"}
    try:
        argv,report=command(args,name,dst)
        env=os.environ.copy()
        # Do not inherit optimized Python or accidentally disable fixture assertions.
        for key in ["PYTHONOPTIMIZE","CODEAGENT_HOME","RUST_LOG","CODEAGENT_TEST_GGUF","CODEAGENT_TEST_LLAMA_SERVER"]:
            env.pop(key,None)
        env["PYTHONUTF8"]="1"
        env["PYTHONDONTWRITEBYTECODE"]="1"
        with log.open("xb") as output:
            proc=subprocess.run(argv,cwd=args.snapshot,stdin=subprocess.DEVNULL,stdout=output,stderr=subprocess.STDOUT,env=env)
        state["exit"]=proc.returncode
        if proc.returncode:
            raise ValueError(f"test process exited {proc.returncode}")
        reports=list(dst.glob(report))
        if len(reports)!=1:
            raise ValueError(f"expected one {report}")
        proof=reports[0]
        count=validate(name,stamp,proof,args)
        state.update(state="passed",checks=count,report=str(proof.relative_to(args.out).as_posix()),
                     report_sha256=sha(proof))
    except Exception as e:
        state["failure"]=str(e)[:512]
    state.update(elapsed_s=round(time.monotonic()-start,3),finished=now())
    return state


def harness():
    # Capture test code and the resources accessed via __file__ or __dirname.
    # Never run scripts supplied by an old report or by a test checkout.
    files={}
    for base in (HERE,ROOT/"editors"/"vscode",ROOT/"examples"):
        for p in base.rglob("*"):
            if not p.is_file() or "__pycache__" in p.parts or "node_modules" in p.parts:
                continue
            if p.suffix not in {".toml",".js",".cjs",".json",".py",".rs",".md",".ps1"} and p.name!="Dockerfile":
                continue
            if not p.resolve(strict=True).is_relative_to(base.resolve()):
                raise ValueError("external fixture path")
            files[p.relative_to(ROOT).as_posix()]=p.read_bytes()
    for name in ("config.example.toml","config.schema.json","Cargo.lock","upstream.lock.json","LICENSE","NOTICE","docs/quickstart.md","docs/operator-guide.md",
                 "crates/codeagent-cli/assets/OFL.txt",
                 "vendor/codex/codex-rs/prompts/templates/compact/summary_prefix.md"):
        files[name]=(ROOT/name).read_bytes()
    return files


def capture(directory, files):
    directory.mkdir()
    for name,data in files.items():
        target=directory/name
        target.parent.mkdir(parents=True,exist_ok=True)
        with target.open("xb") as stream:
            stream.write(data)


def journal(args, names, stamp, suite, files):
    fingerprint=hashlib.sha256()
    for name,content in sorted(files.items()):
        fingerprint.update(name.encode()+b"\x00"+hashlib.sha256(content).digest())
    options={k:str(getattr(args,k)) for k in ("browser","code_root","playwright","example","previous")}
    selection={"schema":2,"build":build_identity.read_build(args.binary,ROOT),"binary_sha256":stamp,"tests_sha256":fingerprint.hexdigest(),
               "selected":names,"suite":suite,"platform":platform.platform(),"python":platform.python_version(),
               "options_sha256":hashlib.sha256(json.dumps(options,sort_keys=True).encode()).hexdigest()}
    if not args.resume:
        args.out.mkdir(parents=True,exist_ok=False)
        return {**selection,"created":now(),"suites":{}}
    old=json.loads((args.out/"acceptance.json").read_bytes())
    if any(old.get(k)!=v for k,v in selection.items()):
        raise ValueError("this binary, harness, platform or selection changed. Choose a new directory")
    for k,entry in old["suites"].items():
        if k not in names:
            raise ValueError("unexpected suite")
        if entry["state"]=="running":
            entry["state"]="interrupted"
        if entry["state"]=="passed":
            file=(args.out/entry["report"]).resolve()
            if not (file.is_relative_to(args.out) and file.is_file() and sha(file)==entry["report_sha256"]):
                entry["state"]="proof_missing"
            else:
                validate(k,stamp,file,args)
    return old

def save_report(out, obj, finished=False):
    results=obj["suites"]
    counts={k:sum(row["state"]==k for row in results.values()) for k in ("passed","failed","running")}
    counts["pending"]=len(obj["selected"])-sum(counts.values())
    counts["checks"]=sum(r.get("checks",0) for r in results.values() if r["state"]=="passed")
    obj["summary"]=counts
    obj["updated"]=now()
    obj["status"]=("passed" if counts["passed"]==len(obj["selected"]) else "failed") if finished else "running"
    save(out/"acceptance.json",obj)
    # CI can retain this short index without uploading logs, user paths or raw workspaces.
    clean={k:v for k,v in obj.items() if k!="suites"}
    clean["suites"]={k:{p:v for p,v in r.items() if p in ("state","checks","exit","elapsed_s","report_sha256")}
                      for k,r in results.items()}
    save(out/"acceptance-public.json",clean)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary",required=True,type=Path)
    p.add_argument("--out",required=True,type=Path)
    group=p.add_mutually_exclusive_group()
    group.add_argument("--suite",choices=sorted(SUITES),action="append")
    group.add_argument("--only",nargs="+",choices=ALL)
    p.add_argument("--jobs",type=int,choices=[1,2,3,4],default=1)
    p.add_argument("--resume",action="store_true")
    p.add_argument("--browser",type=Path)
    p.add_argument("--playwright",type=Path)
    p.add_argument("--code-root",type=Path)
    p.add_argument("--example",type=Path,action="append",default=[])
    p.add_argument("--previous",type=Path)
    args=p.parse_args()
    if not __debug__ or sys.version_info<(3,11):
        p.error("use Python >= 3.11 without optimization")
    args.binary=args.binary.resolve(strict=True)
    args.out=args.out.resolve()
    for key in ["browser","playwright","code_root","previous"]:
        if getattr(args,key):
            setattr(args,key,getattr(args,key).resolve(strict=True))
    args.example=[f.resolve(strict=True) for f in args.example]
    selection=args.suite or ["core"]
    names=list(dict.fromkeys(args.only or sum((SUITES[k] for k in selection),[])))
    if ("desktop" in selection or "browser" in selection) and not args.browser:
        p.error("provide the path of an installed --browser")
    if "windows" in selection and sys.platform!="win32":
        p.error("the windows suite must run on Windows")
    stamp=sha(args.binary)
    files=harness()
    report=journal(args,names,stamp,["selected"] if args.only else selection,files)
    results=report["suites"]
    queue=[k for k in names if results.get(k,{}).get("state")!="passed"]
    if queue:
        args.snapshot=args.out/("fixture-"+uuid.uuid4().hex[:10])
        capture(args.snapshot, files)
    save_report(args.out, report)
    pending={}
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
        while pending or queue:
            while queue and len(pending)<args.jobs:
                kind=queue.pop(0)
                prior=results.get(kind)
                attempt=kind+"-"+uuid.uuid4().hex[:10]
                (args.out/attempt).mkdir()
                entry={"state":"running","started":now(),"attempt":attempt}
                if prior:
                    entry["history"]=[*prior.get("history",[]),{k:v for k,v in prior.items() if k!="history"}]
                results[kind]=entry
                save_report(args.out, report)
                pending[pool.submit(run_case,args,kind,entry,stamp)]=kind
            finished,_=concurrent.futures.wait(pending,return_when=concurrent.futures.FIRST_COMPLETED)
            for task in finished:
                kind=pending.pop(task)
                row=results[kind]
                row.update(task.result())
                print(row["state"].upper(),kind,row.get("checks",0),row["elapsed_s"],row.get("failure",""),flush=True)
                save_report(args.out, report)
    if sha(args.binary)!=stamp:
        raise RuntimeError("executable changed during acceptance")
    save_report(args.out,report,True)
    print(json.dumps(report["summary"]),flush=True)
    return int(report["status"]!="passed")

if __name__=="__main__":
    raise SystemExit(main())
