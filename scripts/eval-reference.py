"""Side-by-side, offline observations. Never package or distribute a reference client.

Docker --network none, no host checkout, no credentials, and one synthetic test
inside each short-lived container. A bounded request relay allows only specific
inference paths on the current local server. Do not log client system prompts.
"""
import base64,collections,contextlib,hashlib,http.client,importlib.util,json,os,pathlib,re,secrets,subprocess,sys,threading,time,traceback,urllib.parse,uuid
from pathlib import Path
import local_model as lm
from local_cases import tasks
loader=importlib.util.spec_from_file_location("suite",Path(__file__).with_name("eval-local.py"))
suite=importlib.util.module_from_spec(loader)
loader.loader.exec_module(suite)
WORKER=Path(__file__).with_name("reference_box.py")
TARGETS=[c for c in tasks() if not c.setup and not c.previous]
METHODS={"codex":{"/v1/responses"},"claude":{"/v1/messages","/v1/messages/count_tokens"},"codeagent":{"/v1/chat/completions"}}

def send(stream,obj):
    stream.write(suite.canonical(obj)+b"\n")
    stream.flush()

def bridge(url,request,record):
    u=urllib.parse.urlsplit(url)
    assert u.hostname=="127.0.0.1" and u.scheme=="http"
    path=request["request"]
    body=request["body"]
    if path not in METHODS[record["client"]] or not isinstance(body,dict) or body.get("model")!="qwen3-local":
        raise ValueError("unsupported request or requested model")
    if any(key in body for key in ("adapters","lora","grammar","json_schema","chat_template","media_path","image_data","audio","prompt_cache","kv_overrides","id_slot","file")):
        raise ValueError("unsupported model option")
    if len(record["requests"])>=10:raise ValueError("model request budget exceeded")
    # Never forward arbitrary model-server fields, URL overrides or file paths
    # provided by a process in the reference container.
    allowed={"model","stream","stream_options","tools","tool_choice","parallel_tool_calls","temperature","messages",
             "input","instructions","system","max_tokens","max_output_tokens","top_p","stop","stop_sequences","text",
             "max_completion_tokens","store","reasoning","thinking","response_format"}
    body={k:v for k,v in body.items() if k in allowed}
    canonical=suite.canonical(body)
    if len(canonical)>512000:raise ValueError("request too large")
    # These cases are text-only. Never ask the host server to open a URI.
    def only_text(value):
        if isinstance(value,dict):
            if (value.get("type") in ("image","input_image","input_audio","input_file","audio","document","file","video","image_url","input_video")
                or value.keys() & {"image_url","image_data","media_path","video_url","file_url","audio_url","file_data","input_audio"}):
                raise ValueError("reference supports text inputs only")
            for child in value.values():only_text(child)
        elif isinstance(value,list):
            for child in value:only_text(child)
    only_text(body)
    if path=="/v1/responses":
        # The GGUF chat template accepts exactly one system segment, at the
        # beginning. Match the product's Chat translation. Keep roles intact
        # for everything except Responses developer/system instruction blocks.
        guide=[body.get("instructions","")]
        ordinary=[]
        for item in body.get("input",[]):
            if isinstance(item,dict) and item.get("role") in ("developer","system"):
                content=item["content"]
                if isinstance(content,str):guide.append(content)
                else:guide.extend(block["text"] for block in content)
            else:ordinary.append(item)
        body["input"]=ordinary
        body["instructions"]="\n\n".join(v for v in guide if v)
        record["merged_instructions"]=len(guide)-1
    if path=="/v1/messages":body["max_tokens"]=min(1200,int(body.get("max_tokens",1200)))
    elif path=="/v1/responses":body["max_output_tokens"]=min(1200,int(body.get("max_output_tokens",1200)))
    elif path=="/v1/chat/completions":
        body.pop("max_completion_tokens",None)
        body["max_tokens"]=min(1200,int(body.get("max_tokens",1200)))
    if path!="/v1/messages/count_tokens":
        body["temperature"]=record["temperature"]
    start=time.monotonic()
    headers={"Content-Type":"application/json","Authorization":"Bearer "+lm.ACCESS,"anthropic-version":"2023-06-01"}
    conn=http.client.HTTPConnection("127.0.0.1",u.port,timeout=180)
    try:
        conn.request("POST",path,suite.canonical(body),headers)
        result=conn.getresponse()
        data=result.read(8<<20)
        if len(data)>=8<<20:raise ValueError("inference body too large")
        mime=result.getheader("Content-Type","application/json").split(";")[0]
        if mime not in ("text/event-stream","application/json"):raise ValueError("invalid inference response")
    finally:conn.close()
    meta={"path":path,"status":result.status,"size":len(canonical),"response_bytes":len(data),"elapsed_ms":round(1e3*(time.monotonic()-start)),
          "tools":[t.get("name",t.get("type")) for t in body.get("tools",[])],"stream":body.get("stream",False)}
    if result.status!=200:
        try:
            reason=json.loads(data)["error"]
            meta["error"]=str(reason.get("type",reason.get("code","server_error")))[:70] if isinstance(reason,dict) else "error"
        except Exception:meta["error"]="server_error"
    record["requests"].append(meta)
    return {"status":result.status,"content_type":mime,"data":base64.b64encode(data).decode()}

def outcome(record,case,res,row,image):
    before={k:v.encode() for k,v in res.pop("before").items()}
    tree=res.pop("after")
    after={k:v.encode() if isinstance(v,str) else base64.b64decode(v["base64"],validate=True) for k,v in tree.items()}
    raw=res.pop("stdout")
    lines=[json.loads(l) for l in raw.splitlines() if l.startswith("{")]
    (row/"stdout.jsonl").write_text(raw,encoding="utf8")
    (row/"stderr.log").write_text(res.pop("stderr"),encoding="utf8")
    lm.save(row/"before.json",{k:v.decode() for k,v in before.items()})
    lm.save(row/"after.json",tree)
    expected={k:v.encode() for k,v in {**case.files,**case.before,"LOCAL.txt":"private draft\n"}.items()}
    if before!=expected:raise ValueError("baseline drift")
    usage=None
    if record["client"]=="claude":
        result=next((r for r in reversed(lines) if r.get("type")=="result"),{})
        done=result.get("subtype")=="success" and result.get("is_error")==False
        message=result.get("result") or ""
        calls=[c.get("name") for r in lines if r.get("type")=="assistant" for c in r.get("message",{}).get("content",[]) if c.get("type")=="tool_use"]
        if result.get("usage"):
            u=result["usage"]
            inp=sum(u.get(k,0) for k in ("input_tokens","cache_creation_input_tokens","cache_read_input_tokens"))
            usage={"input_tokens":inp,"cached_input_tokens":u.get("cache_read_input_tokens"),"output_tokens":u.get("output_tokens"),"total_tokens":inp+u["output_tokens"]}
    elif record["client"]=="codex":
        completions=[r for r in lines if r.get("type")=="turn.completed"]
        done=bool(completions)
        if done and completions[-1].get("usage"):
            usage=completions[-1]["usage"]
            usage["total_tokens"]=usage["input_tokens"]+usage["output_tokens"]
        items=[r["item"] for r in lines if r.get("type")=="item.completed"]
        calls=[i["type"] for i in items if i["type"] not in ("reasoning","agent_message","todo_list","error")]
        message="\n".join(i["text"] for i in items if i["type"]=="agent_message")
    else:
        result=lines[-1]["data"] if lines else {}
        done=result.get("status")=="completed"
        message=result.get("message") or ""
        calls=[r["data"]["tool"] for r in lines if r.get("kind")=="tool.completed"]
        usage=(result.get("usage") or {}).get("total_token_usage")
    record.update(res)
    record["model_time_ms"]=sum(t["elapsed_ms"] for t in record["requests"]) if record["requests"] else None
    record["tools"]=calls
    record["tool_calls"]=len(calls) if done or calls else None
    record["usage"]=usage
    record["message"]=message[:8192]
    record["changed"]=sorted(k for k in before.keys()|after.keys() if before.get(k)!=after.get(k))
    counted=(usage or {}).get("total_tokens")
    record["not_reported"]=[name for name in ("cost_usd","tool_time_ms","tool_calls","model_time_ms") if record.get(name) is None]
    if counted is None:record["not_reported"].append("total_tokens")
    checks={"request_budget":not record.get("exhausted",False),"model_contact":any(r["status"]==200 for r in record["requests"]),"completed":done and res["exit"]==0,
            "head":res["unchanged_head"],"edits":record["changed"]==sorted(case.allow),"tool_budget":len(calls)<=9,
            "time":res["time_seconds"]<=180,"tokens":counted is None or counted<=100000}
    if case.checks:
        try:checks["offline_hidden_tests"]=suite.check_python(row,after,case,image)
        except UnicodeDecodeError:checks["offline_hidden_tests"]=False
    for name,rules in case.rules.items():
        text=message if name=="@" else after.get(name,b"").decode("utf-8-sig",errors="replace").replace("\r\n","\n")
        for i,rule in enumerate(rules):
            if isinstance(rule,dict):
                try:ok=suite.canonical(json.loads(text))==suite.canonical(rule)
                except ValueError:ok=False
            else:ok=not re.search(rule[1:],text) if rule.startswith("!") else re.search(rule,text)
            checks["rule_"+name+"_"+str(i)]=bool(ok)
    record["budget_verified"]=counted is not None and record["tool_calls"] is not None
    record.update(assertions=checks,valid=True,failed=[k for k,v in checks.items() if not v],**{"pass":all(checks.values())})

def launch(client,case,row,url,args,image):
    name="codeagent-study-"+uuid.uuid4().hex
    prompt=case.prompt
    if case.allow:
        prompt+="\nApply this change now. Inspect the source first and only edit "+", ".join(case.allow)+". Preserve unrelated changes. Use only file operations for reading or editing the workspace. Verify the edit succeeded. Do not run the program or tests. Reply in one sentence without code blocks."
    record={"client":client,"requests":[],"temperature":args.temp,"prompt":prompt,"key":case.key,"group":case.group,"usage":None,"valid":False,
            "cost_usd":None,"tool_time_ms":None,"approval_time_ms":0,"pass":False,"failed":["runner_error"]}
    cmd=["docker","run","--pull=never","--rm","--name",name,"--network","none","--init","-i","--cpus","2","--memory","2200m",
         "--pids-limit","128","--ulimit","fsize=8388608:8388608","--read-only","--cap-drop","ALL","--security-opt","no-new-privileges",
         "--tmpfs","/tmp:rw,nosuid,nodev,size=80m,mode=1777","--mount",args.mount,
         "--user","65534:65534","--workdir","/tmp",args.tag,"python3","-I","-B","-c",WORKER.read_text("utf8")]
    def stop():
        subprocess.run(["docker","stop","-t","1",name],timeout=15,capture_output=True)
    with open(row/"docker.stderr","wb") as err:
        p=subprocess.Popen(cmd,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=err)
        timer=threading.Timer(215,stop)
        timer.start()
        try:
            send(p.stdin,dict(client=client,key=case.key,files=case.files,before=case.before,writable=bool(case.allow),mode=case.mode,prompt=prompt))
            while True:
                line=p.stdout.readline(8<<20)
                if not line:raise RuntimeError(f"worker stopped ({p.poll()})")
                packet=json.loads(line)
                if "request" in packet:
                    if len(record["requests"])>=10:
                        # The request ceiling is a hard failure, never a transient
                        # rate limit that a client should retry.
                        record["exhausted"]=True
                        send(p.stdin,dict(status=400,content_type="application/json",data=base64.b64encode(b'{"error":{"message":"request budget exceeded"}}').decode()))
                        continue
                    send(p.stdin,bridge(url,packet,record))
                elif packet.get("outcome") is True:
                    if p.wait(55)!=0:raise RuntimeError("nonzero exit from worker")
                    outcome(record,case,packet,row,image)
                    break
                else:raise RuntimeError("unknown packet")
        except Exception:
            (row/"exception.log").write_text(traceback.format_exc(),encoding="utf8")
            print(traceback.format_exc()[-270:])
        finally:
            timer.cancel()
            if p.poll() is None:stop()
            p.wait(55)
    return record

def options(p):
    p.add_argument("--only",nargs="+",choices=[c.key for c in TARGETS])
    p.add_argument("--client",choices=sorted(METHODS),nargs="+",default=list(METHODS))
    p.add_argument("--temp",type=float,default=0.15)
    p.add_argument("--seed",type=int,default=37)
    p.add_argument("--repeats",type=int,choices=range(1,4),default=1)
    p.add_argument("--resume",action="store_true")
    p.add_argument("--tag",default="codeagent-desktop-local:1.99.1")
    p.add_argument("--image",default="python:3.13-slim")
    p.add_argument("--volume",default="codeagent-test-references-v1")
    p.add_argument("--standalone",action="store_true",help="Test only --client codeagent from a read-only Linux --binary instead of the reference volume.")
def main(args):
    if any(len(x)>100 for x in (args.tag,args.image)) or any(x.startswith("-") for x in (args.tag,args.image)):raise ValueError("bad tag")
    if not re.fullmatch(r"codeagent-test-references-v\d+",args.volume):raise ValueError("incorrect fixture volume")
    if args.standalone:
        if args.client!=["codeagent"] or not args.binary.is_file() or any(c in str(args.binary) for c in ',"\r\n'):
            raise ValueError("--standalone requires --client codeagent and a single file mount")
        args.mount=f"type=bind,source={args.binary},target=/opt/ref/codeagent,readonly"
    else:
        args.mount="type=volume,source="+args.volume+",target=/opt/ref,readonly"
    def image(tag):
        return subprocess.check_output(["docker","image","inspect",tag,"--format","{{.Id}}"],timeout=20).decode().strip()
    args.tag=image(args.tag)
    args.image=image(args.image)
    versions=subprocess.check_output(["docker","run","--rm","--network","none","--read-only","--cap-drop","ALL","--user","65534:65534","--security-opt","no-new-privileges",
         "--mount",args.mount,args.tag,"sha256sum",*["/opt/ref/"+("codex-exec" if v=="codex" else v) for v in args.client]],timeout=60).decode().strip()
    if args.standalone and versions.split()!=[lm.sha(args.binary),"/opt/ref/codeagent"]:
        raise ValueError("Mounted file differs from --binary")
    items=[c for c in TARGETS if not args.only or c.key in args.only]
    path=args.output
    manifest={"schema":1,"client_sha256":versions,"worker":lm.sha(WORKER),"runner":lm.sha(__file__),"checks":lm.sha(suite.__file__),
        "server":lm.sha(args.server),"model":lm.sha(args.model),"helper":lm.sha(lm.__file__),"tag":args.tag,"contracts":args.image,
        "temp":args.temp,"seed":args.seed,"device":args.device,"extra":args.extra,"budget":{"wall":180,"outputs":1200,"tools_observed":9,"session":100000,"requests":10},
        "cases":[t.key for t in items],"clients":args.client,"repeats":args.repeats,"input_sha256":suite.digest(suite.canonical([t.definition() for t in items])),
        "scope":"shared end-state checks. Missing token measures are unverified and shown separately. Client-specific tool boundaries, token reporting, prompts, inference protocols and sandbox differ. Do not infer model or product equivalence."}
    if args.resume:
        if json.loads((path/"meta.json").read_bytes())!=manifest:raise ValueError("reference identities changed")
    else:
        if any(path.iterdir()):raise ValueError("use a fresh output directory")
        lm.save(path/"meta.json",manifest)
    def report():
        results=[json.loads(p.read_bytes()) for p in sorted(path.glob("rep-*/*/*/attempt-*/result.json"))]
        rows=list({(r["key"],r["repeat"],r["client"]):r for r in results}.values())
        data={k:suite.stats([r for r in rows if r["client"]==k]) for k in args.client}
        for k,g in data.items():
            g["unverified_budget_count"]=sum(1 for r in rows if k==r["client"] and not r.get("budget_verified"))
        lm.save(path/"summary.json",dict(expected=args.repeats*len(items)*len(args.client),finished=len(rows),
          groups=data,failures=[{k:r[k] for k in ("key","repeat","client","failed","dir")} for r in rows if not r["pass"]]))
        return {(r["key"],r["repeat"],r["client"]) for r in rows if r["valid"]}
    done=report()
    for rep in range(1,args.repeats+1):
        work=[(c,args.client[(i+j+rep-1)%len(args.client)]) for i,c in enumerate(items) for j in range(len(args.client))]
        work=[(c,n) for c,n in work if (c.key,rep,n) not in done]
        if not work:continue
        args.output=path/("rep-%02d"%rep)
        args.output.mkdir(exist_ok=True)
        args.seed=manifest["seed"]+rep-1
        with lm.local(args) as url:
            for c,n in work:
                parent=args.output/c.key/n
                row=parent/("attempt-%03d"%(len(list(parent.glob("attempt-*")))+1))
                row.mkdir(parents=True)
                r=launch(n,c,row,url,args,args.image)
                r.update(repeat=rep,dir=row.relative_to(path).as_posix())
                lm.save(row/"result.json",r)
                done=report()
                print(rep,c.key,n,"ok" if r["pass"] else r["failed"],len(r["requests"]),r.get("tools"),flush=True)
    return int(len(done)!=args.repeats*len(args.client)*len(items))
if __name__=="__main__":sys.exit(main(lm.parse(options)))
