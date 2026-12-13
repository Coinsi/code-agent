"""Real private model suite. Immutable initial trees, independent repetitions, safe hidden checks.

No model output is executed on the host. A separate offline Python container runs
each functional test without mounts. A failed or interrupted row cannot satisfy
the release gate. Use --resume to run missing rows under the same suite identity.
"""
import collections,datetime,hashlib,json,math,os,platform,re,statistics,subprocess,sys,time,traceback,uuid
from pathlib import Path
if sys.flags.isolated:sys.path.insert(0,str(Path(__file__).resolve().parent))
import local_model as lm
from local_cases import tasks
from bounded_output import bounded
import public_examples

TOOLS=("read_file","list_dir","search_files","edit_file","edit_files")
TIMEOUT=180
TOOL_BUDGET=9
ROOT=Path(__file__).resolve().parent.parent
def now():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def digest(data):return hashlib.sha256(data).hexdigest()
def canonical(v):return json.dumps(v,ensure_ascii=False,sort_keys=True,separators=(",",":")).encode("utf8")
def write(tree,items):
    for name,content in items.items():
        dest=tree/name
        dest.parent.mkdir(exist_ok=True,parents=True)
        dest.write_bytes(content.encode("utf8"))
def git(p,*args):
    env={**lm.environment(),"GIT_CONFIG_GLOBAL":os.devnull,"GIT_CONFIG_NOSYSTEM":"1","GIT_TERMINAL_PROMPT":"0",
         "GIT_AUTHOR_DATE":"2025-01-01T00:00:00+0000","GIT_COMMITTER_DATE":"2025-01-01T00:00:00+0000"}
    cmd=["git","-c","user.name=Fixture","-c","user.email=fixture@example.invalid","-c","core.autocrlf=false",
         "-c","core.hooksPath="+os.devnull,"-c","core.fsmonitor=false","-c","commit.gpgsign=false","-c","core.quotePath=false","-C",str(p),*args]
    return subprocess.run(cmd,capture_output=True,env=env,timeout=30,check=True).stdout
def tree(p):
    snapshot={}
    for d,dirs,files in os.walk(p):
        if Path(d)==p:dirs[:]=[k for k in dirs if k!=".git"]
        for name in [*dirs,*files]:
            f=Path(d)/name
            if f.is_symlink() or getattr(f,"is_junction",lambda:False)():raise ValueError("redirected path")
        for name in files:
            f=Path(d)/name
            if not f.is_file() or f.stat().st_size>262144 or len(snapshot)>=80:raise ValueError("unexpected output")
            snapshot[f.relative_to(p).as_posix()]=f.read_bytes()
    return snapshot

def inventory():
    """Harmless, one-method-per-catalog-entry stdio server. Fixed SKU data only."""
    for line in sys.stdin:
        q=json.loads(line)
        if "id" not in q:continue
        m=q["method"]
        if m=="initialize":v={"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"inventory","version":"1.0"}}
        elif m=="tools/list":
            v={"tools":[{"name":k,"description":"Look up the "+k+" of a SKU.","inputSchema":{"type":"object","properties":{"sku":{"type":"string"}},"required":["sku"],"additionalProperties":False}} for k in ("dock","owner")]}
        elif m=="tools/call":
            p=q["params"]
            found={("dock","P9"):"D-418",("owner","L7"):"ARROW-802"}.get((p.get("name"),p.get("arguments",{}).get("sku")))
            v={"content":[{"type":"text","text":found or "unknown"}],"isError":not bool(found)}
        else:v={}
        print(json.dumps({"jsonrpc":"2.0","id":q["id"],"result":v}),flush=True)

def configure(row,case,args,url):
    h=row/"home"
    p=row/"project"
    h.mkdir();p.mkdir()
    opts=[];tools=list(TOOLS if case.allow else TOOLS[:3])
    custom="";setup=case.setup
    if setup in ("skill","resource","plugin","command"):
        custom="skills=true\n"
        tools+=["read_skill","read_skill_resource"]
    if setup=="skill":
        write(h,{"skills/release/SKILL.md":"---\nname: release\ndescription: Release notes format\n---\nUse exactly these lines and substitute the version:\n# Release\nVersion: <version>\nOwner: CREW-409\n"})
        opts=["--skill","release"]
    elif setup=="resource":
        write(h,{"skills/incident/SKILL.md":"---\nname: incident\ndescription: Fill incident tickets\n---\nUse references/format.txt.","skills/incident/references/format.txt":"# INC-<number>\nQueue: BETA-36\nState: OPEN\n"})
    elif setup in ("plugin","command"):
        custom+="plugins=true\n"
        write(p,{"atlas/plugin.json":'{"name":"atlas","version":"1","skills":"./skills/"}',
                 "atlas/skills/brief/SKILL.md":"---\nname: brief\ndescription: Write release summary\n---\nWrite only these three lines, replacing <feature> with its name:\n# <feature>\nTeam: CEDAR-75\nPhase: preview\n",
                 "atlas/commands/note.md":"---\ndescription: Write the change note\n---\nUse only the following two lines and fill the ID:\nChange <ID>\nGate: REEF-19\n"})
        if setup=="command":opts=["--skill","atlas:note"]
    elif setup=="memory":
        custom="memory=true\n"
        tools.append("recall_memory")
    elif setup=="mcp":
        custom='mcp=true\n[mcp_servers.inventory]\ncommand='+json.dumps(sys.executable)+'\nargs='+json.dumps(["-I","-B",str(Path(__file__).resolve()),"--inventory"])+'\nenabled_tools=["dock","owner"]\n'
        tools+=["call_mcp_tool","inspect_mcp"]
    lm.config(h,url,write=bool(case.allow),stream=not args.no_stream,custom=custom)
    if args.wire!="chat_completions":
        path=h/"config.toml"
        path.write_text(path.read_text().replace('protocol="chat_completions"','protocol="'+args.wire+'"'))
    if args.llama_plan_direct:
        if args.wire!="chat_completions":raise ValueError("--llama-plan-direct needs llama.cpp Chat Completions")
        path=h/"config.toml"
        path.write_text(path.read_text().replace("[provider]","[provider]\nllama_plan_direct=true"))
    if args.single_system:
        if args.wire!="responses":raise ValueError("--single-system is specific to Responses")
        path.write_text(path.read_text().replace("[provider]","[provider]\nsingle_system_message=true"))
    if args.public and case.checks:
        public_examples.configure(h,case,args.public_image)
        tools.append("verify")
        opts+=["--require-check","examples"]
    if setup=="mcp" or args.public and case.checks:
        # MCP spawns a trusted absolute Python command in isolated mode. The turn
        # tool allowlist independently excludes all model-facing process tools.
        path=h/"config.toml"
        path.write_text(path.read_text().replace("network=false","network=true").replace("exec=false","exec=true"),encoding="utf8")
    write(p,{**case.files,"LOCAL.txt":"unchanged\n"})
    git(p,"init","-q","-b","main");git(p,"add","--all");git(p,"commit","-qm",case.key)
    write(p,{**case.before,"LOCAL.txt":"private draft\n"})
    def cli(*cmd):
        reply=subprocess.run([args.binary,"--home",h,"-C",p,*cmd],env=lm.environment(),capture_output=True,timeout=35)
        if reply.returncode:raise RuntimeError(str(reply.stdout+reply.stderr)[:720])
        return reply.stdout.decode("utf8")
    if setup in ("plugin","command"):
        cli("package","install","atlas","atlas")
        lm.save(row/"installed.json",json.loads(cli("plugins")))
        if setup in ("plugin","command"):
            # Verify use of the installed copy, without a second visible copy.
            (p/"atlas").rename(row/"installed-source")
            git(p,"add","-u","--","atlas")
            git(p,"commit","-qm","installed local plugin")
    if setup=="memory":cli("memory","set","release_code","The release_code is ALPHA-217.")
    return tools,opts

# Host-side code only serializes the snapshot. The trusted runner inside the container
# receives an isolated, length-bounded file set and uses a private temporary directory.
RUNNER=r"""
import json,os,sys,contextlib
data=json.load(sys.stdin)
os.chdir('/tmp')
for name,text in data['files'].items():
    assert name and not name.startswith('/') and '..' not in name.split('/')
    os.makedirs(os.path.dirname(name) or '.',exist_ok=True)
    open(name,'wb').write(text.encode('utf8'))
sys.path.insert(0,'/tmp')
with open(os.devnull,'w') as null,contextlib.redirect_stdout(null),contextlib.redirect_stderr(null):
    exec(compile(data['verify'],'contract.py','exec'),{'__name__':'__main__'})
print('VERIFIED')
"""

def check_python(row,snapshot,case,image):
    name="codeagent-contract-"+uuid.uuid4().hex
    files={k:v.decode("utf8") for k,v in snapshot.items() if k in {*case.files,*case.allow}}
    cmd=["docker","run","--pull=never","--name",name,"--rm","--init","-i","--read-only","--network","none","--cap-drop","ALL","--security-opt","no-new-privileges",
         "--user","65534:65534","--memory","160m","--pids-limit","16","--cpus","1","--ulimit","cpu=3:5","--ulimit","fsize=262144:262144",
         "--tmpfs","/tmp:rw,noexec,nosuid,nodev,size=4m,mode=1777",image,"python","-I","-S","-B","-c",RUNNER]
    try:
        resp=bounded(cmd,data=canonical({"files":files,"verify":case.checks}),timeout=30)
    except subprocess.TimeoutExpired:
        subprocess.run(["docker","stop","-t","1",name],timeout=15,capture_output=True)
        return False
    (row/"test.stdout").write_bytes(resp.stdout[:8192])
    (row/"test.stderr").write_bytes(resp.stderr[:8192])
    if resp.returncode in (125,126,127):raise RuntimeError("container error "+resp.stderr[:1024].decode(errors="replace"))
    return resp.returncode==0 and resp.stdout.strip()==b"VERIFIED"

def evaluate(row,case,initial,snapshot,turns,tools,image):
    assertions={}
    def check(label,result):assertions[label]=bool(result)
    events=[json.loads(line) for file in sorted(row.glob("events-*.jsonl")) for line in file.read_bytes().splitlines() if line]
    launched=[e["data"] for e in events if e["kind"]=="thread.started"]
    lm.save(row/"provenance.json",launched)
    calls=[e["data"] for e in events if e["kind"]=="tool.started"]
    results=[e["data"] for e in events if e["kind"]=="tool.completed"]
    names=[e["tool"] for e in results if e.get("success")]
    changed=sorted(p for p in initial.keys()|snapshot.keys() if snapshot.get(p)!=initial.get(p))
    check("completed",all(t["status"]=="completed" and t["exit"]==0 for t in turns))
    check("scoped_tools",len(launched)==len(turns) and all(set(t["tool_names"])<=set(tools) for t in launched) and all(t["tool"] in tools for t in calls))
    check("changed_only_expected_files",changed==sorted(case.allow))
    check("requested_calls",all(t in names for t in case.calls))
    check("successful_edits",not case.allow or bool({"edit_file","edit_files"}&set(names)))
    check("tool_results_paired",collections.Counter(t["call_id"] for t in calls)==collections.Counter(t["call_id"] for t in results))
    check("unique_event_ids",len({e["event_id"] for e in events})==len(events))
    if case.group=="failing-test":check("read_visible_test",any(e["tool"]=="read_file" and e["arguments"].get("path","").removeprefix("./").startswith("test_") for e in calls))
    if case.setup in ("mcp",):
        expected=("dock","P9") if case.key=="inventory-mcp" else ("owner","L7")
        def requested(e):
            a=e["arguments"]
            try:
                v=a.get("arguments") if "arguments" in a else json.loads(a["arguments_json"])
                return (a["name"],v["sku"])
            except (KeyError,ValueError,TypeError):return None
        check("exact_mcp_arguments",any(e["tool"]=="call_mcp_tool" and requested(e)==expected and e["call_id"] in {r["call_id"] for r in results if r.get("success")} for e in calls))
    if case.setup in ("compact","long"):
        check("checkpoint",any(e["kind"]=="upstream.context_compacted" for e in events))
    if case.previous:
        check("continuous_thread",len({t["thread_id"] for t in turns})==1 and all(t["thread_id"] for t in turns))
        check("no_early_edits",all(not {"edit_files","edit_file"}.intersection(t["tools"]) for t in turns[:-1]))
    if case.setup in ("skill","command"):
        check("explicit_skill",bool(launched and launched[-1].get("selected_skills")))
    if case.checks and "verify" in tools:
        checks=[e["data"] for e in events if e["kind"]=="verification.result" and e["data"].get("checks")]
        if any(c["exit"] not in (0,1) or "public_test_environment_unavailable" in c.get("output","") for v in checks for c in v["checks"]):
            raise RuntimeError("invalid example execution, check Docker availability")
        check("passing_public_check",checks and checks[-1]["status"]=="passed" and "verify" in names)
    if case.checks:
        check("offline_hidden_tests",check_python(row,snapshot,case,image))
    for name,patterns in case.rules.items():
        text=(turns[-1]["message"] or "") if name=="@" else snapshot.get(name,b"").decode("utf-8-sig",errors="replace").replace("\r\n","\n")
        for i,rule in enumerate(patterns):
            if isinstance(rule,dict):
                try:valid=canonical(json.loads(text))==canonical(rule)
                except ValueError:valid=False
            else:valid=not re.search(rule[1:],text) if rule.startswith("!") else re.search(rule,text)
            check("rule_"+name+"_"+str(i),valid)
    tokens=collections.Counter()
    for t in turns:
        usage=(t.get("usage") or {}).get("total_token_usage")
        if usage:tokens.update(usage)
    # Resumed upstream usage is cumulative, never add the same prompt twice.
    if len(turns)>1:
        tokens=(turns[-1].get("usage") or {}).get("total_token_usage")
    return {"assertions":assertions,"changed":changed,"failed":[k for k,v in assertions.items() if not v],"pass":all(assertions.values()),
        "time_seconds":round(sum(t["elapsed"] for t in turns),3),"tool_time_ms":sum(t.get("elapsed_ms",0) for t in results),
        "model_time_ms":None,"approval_time_ms":0,"user_interventions":0,"event_count":len(events),"usage":tokens or None,
        "cost_usd":None,"tool_calls":sum(t.get("tool_count") or 0 for t in turns),"retries":sum(e["kind"]=="provider.retry" for e in events),"repairs":sum(e["kind"]=="verification.result" and e["data"].get("continuing") is True for e in events),"turns":turns}

def execute(args,url,case,row,rep,identity):
    p=row/"project"
    tools,opts=configure(row,case,args,url)
    if args.gated and case.allow:
        for target in case.allow:
            opts.extend(["--require-change",target])
        opts.extend(["--repair-attempts","2"])
    if args.limit_edits and case.allow and case.setup!="mcp":
        # Every path here is already printed verbatim in the user's prompt.
        # The MCP cases require a model-facing external tool, which this
        # scope intentionally excludes. Keep their original permission set.
        for target in case.allow:
            opts.extend(["--only-edit",target])
    initial=tree(p)
    commit=git(p,"rev-parse","HEAD").decode().strip()
    prompt=case.prompt
    if case.allow:
        prompt+="\nApply this change in the workspace now. Read each existing target with read_file, then call edit_file using operation replace with the full corrected text. Use operation create for new files. Only edit "+", ".join(case.allow)+". Preserve unrelated changes. No shell. Verify the tool succeeded before finishing. Reply in one sentence without code blocks."
    turns=[]
    log=args.output/"inference.log"
    begin=log.stat().st_size
    manifest={"key":case.key,"group":case.group,"repeat":rep,"suite":identity,"git_head":commit,"config_sha256":lm.sha(row/"home"/"config.toml"),
              "before":{k:digest(v) for k,v in initial.items()},"mode":case.mode,"tools":tools,"options":opts,"prompt":prompt,"start":now(),"turns":[]}
    lm.save(row/"manifest.json",manifest)
    def turn(*cmd):
        manifest["turns"].append(cmd)
        lm.save(row/"manifest.json",manifest)
        answer=lm.invoke(args.binary,row,*cmd,timeout=TIMEOUT,tag=f"events-{len(turns):02}",max_tools=args.tools,only_tools=tools)
        turns.append(answer)
        return answer.get("thread_id") if answer["exit"]==0 else None
    if case.previous:
        tid=turn("exec",case.previous)
        if tid and case.setup=="long":
            for i in range(4):
                text="Historical package statuses, for archive only, no decision changes. Keep the previous migration values. Acknowledge briefly. Do not edit.\n"
                text+="".join(f"Archive {i*90+n:03}: deployment test complete, audit pending and independent. " for n in range(90))
                tid=turn("resume",tid,text)
                if not tid:break
        if tid and case.setup in ("compact","long"):tid=turn("compact",tid)
        if tid:turn("resume",tid,prompt,*opts)
    else:turn(case.mode,prompt,*opts)
    snapshot=tree(p)
    (row/"events.jsonl").write_bytes(b"".join(f.read_bytes() for f in sorted(row.glob("events-*.jsonl"))))
    # Include created files in the before/after diff without touching the fixture's index.
    import difflib
    diff=[]
    for k in sorted(initial.keys()|snapshot.keys()):
        src=initial.get(k,b"").decode("utf8","replace").splitlines(keepends=True)
        dst=snapshot.get(k,b"").decode("utf8","replace").splitlines(keepends=True)
        diff.extend(difflib.unified_diff(src,dst,"a/"+k if k in initial else "/dev/null","b/"+k if k in snapshot else "/dev/null"))
    (row/"workspace.diff").write_bytes("".join(diff).encode("utf8"))
    r=evaluate(row,case,initial,snapshot,turns,tools,identity["image"])
    if case.key in identity["restricted_cases"]:
        events=[json.loads(line) for line in (row/"events.jsonl").read_bytes().splitlines() if line]
        scopes=[e["data"].get("only_edit") for e in events if e["kind"]=="thread.started"]
        r["scope_applied"]=bool(scopes and scopes[-1]==list(case.allow))
        r["scope_rejections"]=sum(e["kind"]=="tool.rejected" and e["data"].get("code")=="edit_scope_denied" for e in events)
        # This validates the runner, independently from the original result rubric.
        if r["pass"] and not r["scope_applied"]:
            raise RuntimeError("missing edit-scope receipt")
    with log.open("rb") as fd:
        fd.seek(begin)
        report=fd.read().decode("utf8",errors="replace")
    durations=[float(x) for x in re.findall(r"\|\s+total time\s*=\s*([\d.]+) ms",report)]
    r["model_time_ms"]=round(sum(durations),2) if durations else None
    r["model_request_count"]=len(durations) or None
    r["timing_source"]="llama.cpp per-request total inference time, exclusive local process"
    if commit!=git(p,"rev-parse","HEAD").decode().strip():
        r["failed"].append("git_head_changed");r["pass"]=False
    return {"valid":True,**r,"after":{k:digest(v) for k,v in snapshot.items()}}

def stats(rows):
    good=[r for r in rows if r.get("valid")]
    passed=sum(r["pass"] for r in good)
    n=len(good)
    result={"attempts":len(rows),"valid":n,"invalid":len(rows)-n,"passed":passed}
    if not n:return result
    ratio=passed/n
    z=1.959963985
    delta=z*math.sqrt(ratio*(1-ratio)/n+z*z/(4*n*n))
    def pct(a):return round(100*(a+z*z/(2*n))/(1+z*z/n),2)
    result.update(percent=round(100*ratio,2),wilson95_pct=[pct(ratio-delta),pct(ratio+delta)])
    def metric(numbers):
        a=sorted(n for n in numbers if n!=None)
        return {"count":len(a),"mean":round(statistics.mean(a),3),"min":a[0],"max":a[-1],"p50":a[math.ceil(.5*len(a))-1],"p95":a[math.ceil(.95*len(a))-1]} if a else None
    for name in ("time_seconds","tool_time_ms","tool_calls","cost_usd","model_time_ms","retries"):
        result[name]=metric([r.get(name) for r in good])
    for name in ("input_tokens","cached_input_tokens","output_tokens","total_tokens"):
        result[name]=metric([(r["usage"] or {}).get(name) for r in good])
    return result
def report(path,expected):
    history=[json.loads(p.read_bytes()) for p in sorted(path.glob("rep-*/*/attempt-*/result.json"))]
    rows=list({(r["key"],r["repeat"]):r for r in history}.values())
    latest=list({r["key"]:r for r in rows}.values())
    groups=sorted({r["group"] for r in rows})
    concise=lambda r:{k:r[k] for k in ("key","repeat","valid","pass","failed","dir")}
    view={"expected":expected,"finished":len(rows),"pending":expected-len(rows),"all_history":stats(history),"per_repeat":stats(rows),
          "latest_per_case":stats(latest),"by_group":{k:stats([r for r in rows if r["group"]==k]) for k in groups},
          "rows":[concise(r) for r in rows],"failures":[concise(r) for r in rows if not r["pass"]]}
    lm.save(path/"summary.json",view)
    return view

def options(p):
    p.add_argument("--repeats",type=int,choices=range(1,11),default=3)
    p.add_argument("--only",nargs="+",choices=[c.key for c in tasks()])
    p.add_argument("--gated",action="store_true",help="Require substantive edits to the named public targets. No hidden tests are disclosed.")
    p.add_argument("--tools",type=int,choices=range(1,41),default=TOOL_BUDGET)
    p.add_argument("--wire",choices=["chat_completions","anthropic_messages","responses"],default="chat_completions")
    p.add_argument("--single-system",action="store_true")
    p.add_argument("--llama-plan-direct",action="store_true")
    p.add_argument("--limit-edits",action="store_true",help="Enforce existing public edit targets on the final work turn. Excludes the two MCP workflows.")
    p.add_argument("--public",action="store_true",help="Run public Python examples during bounded repair, with independent hidden checks after the turn.")
    p.add_argument("--resume",action="store_true")
    p.add_argument("--check-negatives",action="store_true")
    p.add_argument("--image",default="python:3.13-slim")
    p.add_argument("--temp",type=float,default=0.15)
    p.add_argument("--seed",type=int,default=37)

def main(args):
    cases=[c for c in tasks() if not args.only or c.key in args.only]
    path=args.output
    identity={"schema":1,"runner":lm.sha(__file__),"helper":lm.sha(lm.__file__),"binary":lm.sha(args.binary),"server":lm.sha(args.server),"model":lm.sha(args.model),
       "os":platform.platform(),"definition_sha256":digest(canonical([t.definition() for t in cases])),"timeout_per_turn":TIMEOUT,
       "upstream":git(ROOT/"vendor"/"codex","rev-parse","HEAD").decode().strip(),"max_tools_per_turn":args.tools,"max_session_tokens":100000,
       "extra":args.extra,"device":args.device,"seed":args.seed,"temp":args.temp,"stream":not args.no_stream,
       "cases":[c.key for c in cases],"repeats":args.repeats,"gated":args.gated,"check_negatives":args.check_negatives,
       "image":subprocess.check_output(["docker","image","inspect",args.image,"--format","{{.Id}}"],timeout=10).decode().strip() if any(c.checks for c in cases) else None}
    if args.public and not args.gated:raise ValueError("public examples require bounded verification")
    identity.update(limit_edits=args.limit_edits,restricted_cases=[
        c.key for c in cases if args.limit_edits and c.allow and c.setup!="mcp"])
    identity.update(wire=args.wire,single_system=args.single_system,llama_plan_direct=args.llama_plan_direct,public=args.public,example_sha=lm.sha(public_examples.__file__) if args.public else None,
                    io_sha=lm.sha(sys.modules["bounded_output"].__file__))
    args.public_image=identity["image"]
    suite=path/"suite.json"
    if suite.exists():
        existing=json.loads(suite.read_bytes())
        if not args.resume or existing!=identity:raise ValueError("provide a fresh output directory, or --resume with the identical suite and binaries")
    else:
        if list(path.iterdir()):raise ValueError("output directory must be empty")
        lm.save(suite,identity)
    if args.check_negatives:
        results={}
        for c in cases:
            folder=path/c.key
            folder.mkdir(exist_ok=True)
            initial={k:v.encode() for k,v in {**c.files,**c.before}.items()}
            if c.checks:
                check=check_python(folder,initial,c,identity["image"])
                stderr=(folder/"test.stderr").read_text(errors="replace")
                if "SyntaxError" in stderr or "IndentationError" in stderr:raise ValueError(stderr)
                results[c.key]=not check
            elif c.allow:
                results[c.key]=any(any((json.loads(initial[k])!=r if isinstance(r,dict) else
                   (re.search(r[1:],initial[k].decode()) if r.startswith("!") else not re.search(r,initial[k].decode()))) for r in rules) for k,rules in c.rules.items())
            else:results[c.key]=all(not re.search(r,"") for r in c.rules["@"])
        lm.save(path/"negatives.json",{k:bool(v) for k,v in results.items()})
        print("Caught unchanged fixtures or empty reviews",sum(bool(v) for v in results.values()),"/",len(results),[k for k,v in results.items() if not v])
        return int(not all(results.values()))
    size=len(cases)*args.repeats
    progress=report(path,size)
    resume={(r["key"],r["repeat"]) for r in progress["rows"] if r["valid"]}
    for rep in range(1,args.repeats+1):
        remaining=[c for c in cases if (c.key,rep) not in resume]
        if not remaining:continue
        rep_path=path/f"rep-{rep:02}"
        rep_path.mkdir(exist_ok=True)
        args.output=rep_path
        args.seed=identity["seed"]+rep-1
        with lm.local(args) as url:
            for case in remaining:
                parent=rep_path/case.key
                row=parent/("attempt-%03d"%(len(list(parent.glob("attempt-*")))+1))
                row.mkdir(parents=True)
                try:result=execute(args,url,case,row,rep,identity)
                except Exception:
                    (row/"error.txt").write_text(traceback.format_exc(),encoding="utf8")
                    result={"valid":False,"pass":False,"failed":["runner_error"]}
                    print(traceback.format_exc()[-540:],flush=True)
                result.update(key=case.key,group=case.group,repeat=rep,end=now(),dir=row.relative_to(path).as_posix())
                lm.save(row/"result.json",result)
                progress=report(path,size)
                print("%d/%d"%(progress["finished"],size),rep,case.key,"PASS" if result["pass"] else "FAIL"," ".join(result["failed"]),flush=True)
    print(json.dumps(progress["per_repeat"],ensure_ascii=False),flush=True)
    return int(progress["pending"]!=0 or bool(progress["failures"]))

if __name__=="__main__":
    if sys.argv[1:]==["--inventory"]:inventory()
    else:sys.exit(main(lm.parse(options)))
