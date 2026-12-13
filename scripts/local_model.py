"""Private loopback inference for the product test set. No API token, telemetry or model download."""
import argparse,hashlib,json,os,secrets,socket,subprocess,time,sys,contextlib,ast
from pathlib import Path
from urllib.request import build_opener,ProxyHandler,Request

def sha(p):
    with open(p,"rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()
def save(p,v):
    tmp=p.with_suffix(".part")
    tmp.write_text(json.dumps(v,ensure_ascii=False,indent=2)+"\n",encoding="utf8")
    tmp.replace(p)
ACCESS=secrets.token_urlsafe(32)
def environment():
    allowed={"PATH","SYSTEMROOT","WINDIR","COMSPEC","TEMP","TMP","TMPDIR","USERPROFILE","HOME","LANG","PATHEXT","LOCALAPPDATA","APPDATA"}
    return {**{k:v for k,v in os.environ.items() if k.upper() in allowed},"CODEAGENT_LOCAL_ACCESS":ACCESS,"NO_PROXY":"127.0.0.1,localhost","no_proxy":"127.0.0.1,localhost"}
@contextlib.contextmanager
def local(args):
    endpoint=build_opener(ProxyHandler({}))
    with socket.socket() as sock:
        sock.bind(("127.0.0.1",0))
        port=sock.getsockname()[1]
    base=f"http://127.0.0.1:{port}"
    run=args.output
    settings=["--offline","--no-ui","--cors-origins",base,"-m",str(args.model),"--alias","qwen3-local","--host","127.0.0.1","--port",str(port),
              "--parallel","1","--ctx-size","16384","--batch-size","512","--ubatch-size","256",
              "-t","2","-tb","2","--jinja","--reasoning","off","--temp",str(getattr(args,"temp",0)),"--seed",str(getattr(args,"seed",17)),"-n","1200","--log-colors","off"]
    if args.device:
        settings+=["--device",args.device,"--split-mode","none","-ngl","80"]
    else:settings+=["-ngl","0"]
    if args.extra:settings+=args.extra
    with open(run/"inference.log","ab") as log:
        process=subprocess.Popen([args.server,*settings],env={**environment(),"LLAMA_API_KEY":ACCESS},cwd=args.server.parent,stdin=subprocess.DEVNULL,
           stdout=log,stderr=log,creationflags=getattr(subprocess,"CREATE_NO_WINDOW",0))
        try:
            end=time.monotonic()+220
            while process.poll() is None and time.monotonic()<end:
                try:
                    with endpoint.open(Request(base+"/health",headers={"Authorization":"Bearer "+ACCESS}),timeout=3) as r:
                        if json.load(r)["status"]=="ok":break
                except Exception:time.sleep(.5)
            else:raise RuntimeError("local model did not start, see inference.log")
            with endpoint.open(Request(base+"/v1/models",headers={"Authorization":"Bearer "+ACCESS}),timeout=5) as r:
                meta=json.load(r)
                assert any(row["id"]=="qwen3-local" for row in meta["data"]),meta
            save(run/"model.json",{"runner_sha256":sha(args.server),"model_sha256":sha(args.model),"binary_sha256":sha(args.binary),
                "options":settings,"catalog":meta,"network":"loopback","cost_usd":None})
            print("Local model ready",flush=True)
            yield base+"/v1"
        finally:
            if process.poll() is None:
                process.terminate()
                try:process.wait(timeout=12)
                except subprocess.TimeoutExpired:process.kill();process.wait()

def config(home,url,write=True,stream=True,custom=""):
    home.mkdir(exist_ok=True)
    text=f"""[provider]
model="qwen3-local"
api_key_env="CODEAGENT_LOCAL_ACCESS"
context_window=16384
concise_instructions=true
protocol="chat_completions"
base_url="{url}"
stream={str(stream).lower()}
[tools]
execution="{'workspace_write' if write else 'read_only'}"
approval="never"
[sandbox]
required=false
network=false
[features]
patch={str(write).lower()}
exec=false
{custom}"""
    (home/"config.toml").write_text(text,encoding="utf8")
def invoke(binary,where,*turn,timeout=210,tag="events",max_tools=6,only_tools=None):
    start=time.monotonic()
    cmd=[binary,"--home",where/"home","-C",where/"project",*turn,"--timeout-secs",str(timeout),"--max-tool-calls",str(max_tools),"--max-tokens","100000","--format","ndjson"]
    if only_tools is not None:cmd.extend(["--only-tool",",".join(only_tools)])
    p=subprocess.run(cmd,capture_output=True,stdin=subprocess.DEVNULL,timeout=timeout+90,env=environment())
    (where/(tag+".jsonl")).write_bytes(p.stdout)
    (where/(tag+".stderr")).write_bytes(p.stderr)
    events=[json.loads(line) for line in p.stdout.splitlines() if line]
    result=events[-1].get("data",events[-1]) if events else {}
    tools=[e["data"].get("tool") for e in events if e.get("kind")=="tool.started"]
    return {"exit":p.returncode,"verification":result.get("verification"),"status":result.get("status"),"thread_id":result.get("thread_id"),"elapsed":round(time.monotonic()-start,3),
      "tool_count":result.get("tool_calls"),"tools":tools,"message":result.get("message"),"error":result.get("error"),"usage":result.get("usage"),"cost":result.get("cost")}
def smoke(args,url):
    p=args.output/"project"
    p.mkdir(exist_ok=False)
    config(args.output/"home",url,stream=not args.no_stream)
    file=p/"calc.py"
    file.write_bytes(b"def add(left, right):\n    return left - right\n")
    output=invoke(args.binary,args.output,"exec","Fix the implementation of add in calc.py so it adds two numbers. Read calc.py via read_file, then use edit_file with operation replace, expected_sha256 set to last_read and the full corrected file as text. Do not create any other files. Do not run a shell. Finish with a short summary.")
    text=file.read_text("utf8")
    output["source"]=text
    try:
        output["changed"]=ast.dump(ast.parse(text))==ast.dump(ast.parse("def add(left, right): return left + right"))
    except SyntaxError:output["changed"]=False
    if output["changed"]:
        ns={}
        exec(compile(text,"calc.py","exec"),{"__builtins__":{}},ns)
        checks=[[2,7,9],[-5,2,-3],[0,0,0],[3.5,4.2,7.7]]
        assert all(ns["add"](a,b)==v for a,b,v in checks)
        output["assertions"]=len(checks)
    output["context_verified"]=output.get("usage",{}).get("model_context_window")==15564 if output.get("usage") else False
    save(args.output/"smoke.json",output)
    print(json.dumps(output,ensure_ascii=False)[:1200],flush=True)
    return 0 if output["exit"]==0 and output["changed"] and output["context_verified"] else 1

def parse(extra_args=None):
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",required=True,type=Path)
    parser.add_argument("--model",type=Path,default=Path(".tools/local-models/Qwen3-4B-Q4_K_M.gguf"))
    parser.add_argument("--server",type=Path,default=Path(".tools/local-models/llama-b13171/llama-server.exe"))
    parser.add_argument("--device",default="Vulkan1")
    parser.add_argument("--output",required=True,type=Path)
    parser.add_argument("--no-stream",action="store_true")
    if extra_args:extra_args(parser)
    parser.add_argument("--extra",nargs=argparse.REMAINDER)
    args=parser.parse_args()
    for key in ("binary","server","model"):setattr(args,key,getattr(args,key).resolve(strict=True))
    args.output=args.output.resolve()
    args.output.mkdir(parents=True,exist_ok=True)
    return args
if __name__=="__main__":
    options=parse()
    with local(options) as url:sys.exit(smoke(options,url))
