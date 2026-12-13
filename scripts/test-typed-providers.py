"""Exercise the same file edit over three protocols against typed SDK envelopes.

No provider client is initialized and no remote endpoint is contacted. Use the
real Python SDK's generated request/event types with Pydantic, then pass
validated events to the production binary over a loopback-only transport.
"""
import argparse
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import threading
import uuid

import openai
from openai.types.responses import ResponseStreamEvent
from openai.types.responses.response_create_params import ResponseCreateParamsStreaming
from openai.types.chat import ChatCompletionChunk
from openai.types.chat.completion_create_params import CompletionCreateParamsStreaming
import anthropic
from anthropic.types import RawMessageStreamEvent
from anthropic.types.message_create_params import MessageCreateParamsStreaming
import pydantic
from pydantic import TypeAdapter, ValidationError

SDK = {
    "responses": ("/v1/responses", ResponseCreateParamsStreaming, ResponseStreamEvent),
    "chat_completions": ("/v1/chat/completions", CompletionCreateParamsStreaming, ChatCompletionChunk),
    "anthropic_messages": ("/v1/messages", MessageCreateParamsStreaming, RawMessageStreamEvent),
}
MODEL="gpt-5.1-codex"
START="def add(a, b):\n    return a - b\n"
END="def add(a, b):\n    return a + b\n"
MESSAGE="已修复加法 ✓"
CALLS=[
    ("call_read","read_file",{"path":"calc.py"}),
    ("call_write","edit_file",{"operation":"replace","path":"calc.py","text":END,"expected_sha256":"last_read"}),
]
DUMMY="loopback-test-"+uuid.uuid4().hex


def encode(x):
    return json.dumps(x,ensure_ascii=False,separators=(",",":"))


def ask(ok,msg):
    if not ok:
        raise ValueError(msg)


def responses(i):
    seq=0
    def event(typ,**args):
        nonlocal seq
        row=dict(type="response."+typ,sequence_number=seq,**args)
        seq+=1
        return row
    base=dict(id=f"resp_000{i}",object="response",created_at=1759917240,model=MODEL,status="in_progress",
              output=[],parallel_tool_calls=False,tool_choice="auto",tools=[])
    yield event("created",response=base)
    yield event("in_progress",response=base)
    if i<len(CALLS):
        call,name,a=CALLS[i]
        item=dict(id=f"fc_000{i}",name=name,type="function_call",arguments="",call_id=call,status="in_progress")
        yield event("output_item.added",item=item,output_index=0)
        raw=encode(a)
        for v in [raw[:3],raw[3:-1],raw[-1:]]:
            yield event("function_call_arguments.delta",delta=v,item_id=item["id"],output_index=0)
        yield event("function_call_arguments.done",item_id=item["id"],arguments=raw,output_index=0,name=name)
        final=dict(item,arguments=raw,status="completed")
    else:
        item=dict(id="msg_0003",type="message",content=[],role="assistant",status="in_progress")
        loc=dict(item_id=item["id"],output_index=0,content_index=0)
        yield event("output_item.added",item=item,output_index=0)
        txt=dict(type="output_text",text="",annotations=[],logprobs=[])
        yield event("content_part.added",part=txt,**loc)
        for v in [MESSAGE[:2],MESSAGE[2:]]:
            yield event("output_text.delta",delta=v,logprobs=[],**loc)
        part=dict(txt,text=MESSAGE)
        yield event("output_text.done",text=MESSAGE,logprobs=[],**loc)
        yield event("content_part.done",part=part,**loc)
        final=dict(item,status="completed",content=[part])
    yield event("output_item.done",item=final,output_index=0)
    usage=dict(input_tokens=110,output_tokens=26,total_tokens=136,
               input_tokens_details={"cached_tokens":10,"cache_write_tokens":0},output_tokens_details={"reasoning_tokens":0})
    yield event("completed",response=dict(base,output=[final],usage=usage,status="completed"))


def claude(i):
    usage=dict(input_tokens=100,output_tokens=1,cache_creation_input_tokens=0,cache_read_input_tokens=10)
    yield dict(type="message_start",message=dict(id=f"msg_000{i}",type="message",model=MODEL,role="assistant",content=[],usage=usage))
    if i<len(CALLS):
        call,name,a=CALLS[i]
        yield dict(type="content_block_start",index=0,content_block=dict(type="tool_use",name=name,id=call,input={}))
        raw=encode(a)
        for delta in [raw[:1],raw[1:-2],raw[-2:]]:
            yield dict(type="content_block_delta",index=0,delta=dict(type="input_json_delta",partial_json=delta))
        why="tool_use"
    else:
        yield dict(type="content_block_start",index=0,content_block=dict(type="text",text=""))
        for v in [MESSAGE[:2],MESSAGE[2:]]:
            yield dict(type="content_block_delta",index=0,delta=dict(type="text_delta",text=v))
        why="end_turn"
    yield dict(type="content_block_stop",index=0)
    yield dict(type="message_delta",delta={"stop_reason":why,"stop_sequence":None},usage={"output_tokens":26})
    yield dict(type="message_stop")


def chat(i):
    def item(delta,reason=None):
        return dict(id=f"chatcmpl_000{i}",object="chat.completion.chunk",model=MODEL,created=1759917240,
                    choices=[{"index":0,"delta":delta,"finish_reason":reason}])
    yield item({"role":"assistant"})
    if i<len(CALLS):
        call,name,a=CALLS[i]
        raw=encode(a)
        yield item({"tool_calls":[dict(index=0,id=call,type="function",function={"name":name,"arguments":raw[:2]})]})
        for v in [raw[2:-1],raw[-1:]]:
            yield item({"tool_calls":[dict(index=0,function={"arguments":v})]})
        why="tool_calls"
    else:
        for v in [MESSAGE[:2],MESSAGE[2:]]:
            yield item({"content":v})
        why="stop"
    yield item({},why)
    yield dict(item({}),choices=[],usage=dict(prompt_tokens=110,completion_tokens=26,total_tokens=136,
                                            prompt_tokens_details=dict(cached_tokens=10)))


def listing(kind,body):
    names=set()
    for entry in body["tools"]:
        if kind=="chat_completions":
            entry=entry["function"]
        if entry.get("name") in ("edit_file","read_file"):
            names.add(entry["name"])
            key="input_schema" if kind=="anthropic_messages" else "parameters"
            ask(entry[key]["type"]=="object" and "path" in entry[key]["properties"],"schema not translated")
    ask(names=={"edit_file","read_file"},"editor and reader not advertised")
    pairs={}
    if kind=="responses":
        for x in body["input"]:
            if x["type"]=="function_call_output":
                pairs[x["call_id"]]=x["output"]
    elif kind=="anthropic_messages":
        for msg in body["messages"]:
            for part in msg["content"] if isinstance(msg["content"],list) else []:
                if part["type"]=="tool_result":
                    ask(msg["role"]=="user","wrong result role")
                    pairs[part["tool_use_id"]]=part["content"]
    else:
        for x in body["messages"]:
            if x["role"]=="tool":pairs[x["tool_call_id"]]=x["content"]
    return pairs


class Service(ThreadingHTTPServer):
    daemon_threads=False
    def __init__(self,kind):
        super().__init__(("127.0.0.1",0),Handler)
        self.kind=kind
        self.path,request,event=SDK[kind]
        self.req=TypeAdapter(request)
        self.res=TypeAdapter(event)
        self.script={"responses":responses,"anthropic_messages":claude,"chat_completions":chat}[kind]
        self.receipts=[]
        self.failure=None

    def validate(self,body,headers,path):
        i=len(self.receipts)
        ask(i<=2 and path==self.path,"unexpected route or request count")
        if self.kind=="anthropic_messages":
            ask(headers.get("x-api-key")==DUMMY and not headers.get("Authorization")
                and headers.get("anthropic-version")=="2023-06-01","invalid Anthropic test headers")
        else:
            ask(headers.get("Authorization")=="Bearer "+DUMMY and not headers.get("x-api-key"),"invalid OpenAI test headers")
        ask(body.get("stream") is True and body.get("model")==MODEL,"wrong request")
        ask(DUMMY not in encode(body),"credential in body")
        parsed=self.req.validate_python(body)
        ask(not body.keys()-parsed.keys(),"unknown request fields: "+", ".join(sorted(body.keys()-parsed.keys())))
        pairs=listing(self.kind,body)
        ask(set(pairs)=={t[0] for t in CALLS[:i]},"broken tool continuation")
        if i:ask("return a - b" in str(pairs["call_read"]),"reply lost original source")
        if i==2:ask("calc.py" in str(pairs["call_write"]),"reply lost edited path")
        frames=[]
        for raw in self.script(i):
            item=self.res.validate_python(raw)
            data=item.model_dump(mode="json",exclude_unset=True)
            event=b"" if self.kind=="chat_completions" else b"event: "+data["type"].encode()+b"\n"
            frames.append(event+b"data: "+encode(data).encode()+b"\n\n")
        self.receipts.append({"number":i+1,"sdk_events":len(frames),"matched_outputs":len(pairs),
                              "request_keys":sorted(body),"extensions":sorted(body.keys()-parsed.keys())})
        if self.kind=="chat_completions":
            frames.append(b"data: [DONE]\n\n")
        return frames


class Handler(BaseHTTPRequestHandler):
    def log_message(self,*args):
        pass

    def do_POST(self):
        try:
            size=int(self.headers["Content-Length"])
            ask(0<size<=4*1024*1024,"invalid request size")
            frames=self.server.validate(json.loads(self.rfile.read(size)),self.headers,self.path)
            self.send_response(200)
            self.send_header("Content-Type","text/event-stream")
            self.end_headers()
            for frame in frames:
                self.wfile.write(frame)
                self.wfile.flush()
        except ValidationError as e:
            errors=e.errors()
            unmatched={x["loc"][0] for x in errors if x["type"]=="literal_error" and len(x["loc"])==2 and x["loc"][-1]=="type"}
            focus=[x for x in errors if not x["loc"] or x["loc"][0] not in unmatched]
            self.server.failure="Invalid SDK shape "+str([(x["type"],x["loc"][:6]) for x in (focus or errors)[:4]])
            self.send_error(400)
        except (ConnectionAbortedError,ConnectionResetError,BrokenPipeError):
            pass
        except Exception as e:
            self.server.failure=str(e).replace(DUMMY,"[omitted]")[:240]
            self.send_error(400)


def run(binary,path,kind):
    home,repo=path/"home",path/"project"
    home.mkdir(parents=True)
    repo.mkdir()
    source=repo/"calc.py"
    source.write_bytes(START.encode())
    with Service(kind) as service:
        t=threading.Thread(target=service.serve_forever,daemon=True)
        t.start()
        try:
            cfg=f"""[provider]
protocol="{kind}"
model="{MODEL}"
base_url="http://127.0.0.1:{service.server_port}/v1"
api_key_env="CODEAGENT_SDK_TEST"
stream=true
max_retries=0
[features]
patch=true
[tools]
execution="workspace_write"
approval="never"
[sandbox]
required=false
network=false
"""
            (home/"config.toml").write_text(cfg,"utf8")
            env={k:v for k,v in os.environ.items() if not k.startswith(("OPENAI_","ANTHROPIC_","CODEAGENT_","CODEX_"))}
            env.update(CODEAGENT_SDK_TEST=DUMMY,NO_PROXY="127.0.0.1",no_proxy="127.0.0.1")
            cmd=[binary,"-C",repo,"--home",home,"exec","修复 calc.py 中的加法。","--format","ndjson",
                 "--only-edit","calc.py","--require-change","calc.py","--only-tool","read_file,edit_file",
                 "--timeout-secs","40","--max-tool-calls","3"]
            p=subprocess.run(cmd,stdin=subprocess.DEVNULL,capture_output=True,timeout=60,env=env)
            ask(DUMMY.encode() not in p.stdout+p.stderr,"test credential echoed")
            ask(not service.failure,service.failure)
            events=[json.loads(line) for line in p.stdout.splitlines()]
            if p.returncode or not events:
                raise ValueError(kind+" unexpected exit "+str(p.returncode)+" "+str(events[-1]["data"].get("error"))[:200]
                                 if events else "No exit event")
            final=events[-1]["data"]
            ask(events[-1]["kind"]=="run.completed" and final["status"]=="completed" and final["message"]==MESSAGE,
                "incomplete or duplicated text")
            ask(final["verification"]["status"]=="passed" and source.read_bytes()==END.encode(),"file mismatch")
            ask(len(service.receipts)==3,"unexpected model request count")
            names=[row["data"]["tool"] for row in events if row["kind"]=="tool.completed" and row["data"]["success"]]
            ask(names==["read_file","edit_file"] and final["tool_calls"]==2,"missing tool result or retry")
            ask(len(events)==len({e["event_id"] for e in events}),"duplicate event IDs")
            usage=final["usage"]["total_token_usage"]
            ask(usage["total_tokens"]==408 and usage["cached_input_tokens"]==30 and
                usage["input_tokens"]==330 and usage["output_tokens"]==78,"bad usage "+str(usage))
            return dict(protocol=kind,passed=True,steps=service.receipts,events=len(events),tools=names,usage=usage,
                        expected_sha256=hashlib.sha256(END.encode()).hexdigest(),
                        actual_sha256=hashlib.sha256(source.read_bytes()).hexdigest())
        finally:
            service.shutdown()
            t.join(timeout=5)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    args=parser.parse_args()
    folder=args.evidence.resolve()
    folder.mkdir(parents=True,exist_ok=False)
    binary=args.binary.resolve(strict=True)
    with binary.open("rb") as f:
        record=dict(binary_sha256=hashlib.file_digest(f,"sha256").hexdigest(),status="running",
                    sdk_versions=dict(openai=openai.__version__,anthropic=anthropic.__version__,pydantic=pydantic.__version__),
                    endpoints="loopback",hosted_model_calls=0,tests=[])
    for kind in SDK:
        check=run(binary,folder/kind,kind)
        record["tests"].append(check)
        print("PASS",kind,"two completed tools, verified bytes and cumulative usage",flush=True)
    record["status"]="passed"
    (folder/"typed-providers.json").write_text(json.dumps(record,indent=2)+"\n","utf8")


if __name__=="__main__":
    main()
