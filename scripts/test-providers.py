"""Loopback acceptance for adapter streaming, tool framing, budgets and retry boundaries."""
import argparse
from http.server import ThreadingHTTPServer, BaseHTTPRequestHandler
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import threading
import time

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

def chat(msg,finish=None,ident="response-a"):
    return {"id":ident, "object":"chat.completion.chunk","choices":[{"index":0,"delta":msg,"finish_reason":finish}]}

def packets(wire,case,request):
    a=wire=="anthropic_messages"
    last=request["messages"][-1]
    replied="call-check" in str(last)
    marker="首段🧪"
    tail=" 已完成"
    if a:
        yield {"type":"ping"}
        yield {"type":"message_start","message":{"id":"msg-1","role":"assistant","content":[],"usage":{"input_tokens":34,"output_tokens":0,"cache_read_input_tokens":1}}}
        if replied or case in ("text","retry","schema","fallback"):
            yield {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}
            yield {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":marker}}
            yield {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":tail}}
            reason="end_turn"
        elif case in {"parallel","lost-stop","out-of-order","repeat-stop","late-delta","repeat-id","unclosed","mixed-type","gap"}:
            # Local llama.cpp can start both tool blocks before either stop.
            def delta(index,text):
                return {"type":"content_block_delta","index":index,"delta":{"type":"input_json_delta","partial_json":text}}
            for i in range(2):
                value={"type":"tool_use","id":"call-check" if not i or case=="repeat-id" else "call-other","name":"read_file"}
                if i and case=="mixed-type":value={"type":"text","text":""}
                yield {"type":"content_block_start","index":2 if i and case=="gap" else i,"content_block":value}
                yield delta(i,'{"pa')
            yield delta(1,'th":"calc.py"}')
            yield delta(0,'th":"calc.py"'+('' if case=="unclosed" else '}'))
            if case!="lost-stop":yield {"type":"content_block_stop","index":0 if case=="out-of-order" else 1}
            if case=="late-delta":yield delta(1,' ')
            if case=="repeat-stop":yield {"type":"content_block_stop","index":1}
            reason="tool_use"
        else:
            content={"type":"tool_use","id":"call-check","name":"read_file"}
            if case not in ("omitted","absent"):content["input"]=None if case=="null" else {}
            yield {"type":"content_block_start","index":0,"content_block":content}
            for value in [] if case=="absent" else ['{"pa','th":"calc.py"',"}" if case!="malformed" else ""]:
                yield {"type":"content_block_delta","index":1 if case=="mixed" else 0,"delta":{"type":"input_json_delta","partial_json":value}}
            reason="tool_use"
        yield {"type":"content_block_stop","index":1 if not replied and case=="out-of-order" else 0}
        yield {"type":"message_delta","delta":{"stop_reason":"max_tokens" if case=="truncated" else reason},"usage":{"output_tokens":8}}
        if case=="disconnect":return
        if case=="error":
            yield {"type":"error","error":{"type":"overloaded_error","message":"hidden diagnostic"}}
        yield {"type":"message_stop"}
    else:
        yield chat({"role":"assistant","content":""})
        if replied or case in ("text","retry","schema","fallback"):
            yield chat({"content":marker})
            yield chat({"content":tail})
            reason="stop"
        else:
            yield chat({"tool_calls":[{"id":"call-check","index":0,"type":"function","function":{"name":"read_file","arguments":'{"path":'}}]})
            yield chat({"tool_calls":[{"index":0,"function":{"arguments":'"calc.py"'+('}' if case!="malformed" else '')}}]},ident="different" if case=="mixed" else "response-a")
            reason="tool_calls"
        yield chat({},"length" if case=="truncated" else reason)
        yield {"id":"response-a","choices":[],"usage":{"prompt_tokens":35,"completion_tokens":8,"prompt_tokens_details":{"cached_tokens":1}}}
        if case=="disconnect":return
        if case=="error":
            yield {"error":{"type":"overloaded_error","message":"hidden diagnostic"}}
        yield "[DONE]"

class Protocol(BaseHTTPRequestHandler):
    def log_message(self,*args):
        pass
    def do_POST(self):
        s=self.server
        request=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        secret=self.headers.get("x-api-key") if s.wire=="anthropic_messages" else self.headers.get("Authorization")
        if s.wire=="chat_completions":
            assert [i for i,m in enumerate(request["messages"]) if m["role"]=="system"]==[0], "template requires exactly one leading system message"
        expected_direct=s.case=="direct-plan" and bool(s.calls)
        if expected_direct:
            assert request.get("chat_template_kwargs")=={"enable_thinking":False} and request.get("tools")
        else:assert "chat_template_kwargs" not in request
        s.calls.append({"path":self.path,"model":request["model"],"stream":request.get("stream"),
                        "auth":secret in ["offline-fixture","Bearer offline-fixture"],
                        "resumed":"marker_alpha" in str(request) and "call-check" in str(request)})
        if s.case in ("parallel","out-of-order") and len(s.calls)>1:
            uses=[part["id"] for m in request["messages"] for part in m["content"] if part["type"]=="tool_use"]
            replies=[part["tool_use_id"] for m in request["messages"] for part in m["content"] if part["type"]=="tool_result"]
            assert uses==replies==["call-check","call-other"],(uses,replies)
        if s.reject:
            status=s.reject.pop(0)
            self.send_response(status);self.send_header("Retry-After","0");self.end_headers()
            self.wfile.write(b"hidden diagnostic");return
        if s.wire=="responses":
            if s.case=="single":
                assert request["instructions"] and not any(item.get("role") in ("developer","system") for item in request["input"])
                assert any("read calculation" in str(item) and item.get("role")=="user" for item in request["input"])
            raw=base.protocol.sse([base.protocol.event("response.created",response={"id":"resp-native"}),
              base.protocol.event("response.output_item.done",item={"id":"msg-native","role":"assistant","type":"message","content":[{"type":"output_text","text":"native-ok"}]}),
              base.protocol.completed("resp-native")])
            self.send_response(200);self.send_header("Content-Type","text/event-stream");self.end_headers()
            self.wfile.write(raw);return
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream; charset=utf-8")
        self.end_headers()
        try:
            self.wfile.write(b": test\r\n\r\n")
            for packet in packets(s.wire,s.case,request):
                line=packet if isinstance(packet,str) else json.dumps(packet,ensure_ascii=False,separators=(",",":"))
                data=("data: "+line+"\r\n\r\n").encode()
                marker="首段🧪" in line
                if marker:
                    i=data.index("🧪".encode())+1
                    self.wfile.write(data[:i]);self.wfile.flush();time.sleep(.015);data=data[i:]
                self.wfile.write(data);self.wfile.flush()
                if marker and s.case=="text":
                    if s.release.wait(4):
                        s.early=True
        except (BrokenPipeError, ConnectionResetError,ConnectionAbortedError):
            pass

def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    suite=base.Suite(binary,evidence,"")
    http=ThreadingHTTPServer(("127.0.0.1",0),Protocol)
    threading.Thread(target=http.serve_forever,daemon=True).start()
    env={**os.environ,"CODEAGENT_OFFLINE_FIXTURE":"offline-fixture","NO_PROXY":"localhost,127.0.0.1","no_proxy":"localhost,127.0.0.1"}
    cmd=[str(binary),"--home",str(suite.home),"-C",str(suite.workspace)]
    results=[]
    report={"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"tests":results,"real_model_calls":0}
    def check(wire,case,rejections=(),extra=(),config=""):
        http.case=case;http.wire=wire;http.release=threading.Event();http.early=False;http.calls=[];http.reject=list(rejections)
        suite.config()
        cfg=suite.home/"config.toml"
        text=cfg.read_text(encoding="utf-8").replace(f":{suite.port}/v1",f":{http.server_port}/v1")
        cfg.write_text(text.replace("[provider]",f'[provider]\nprotocol="{wire}"\napi_key_env="CODEAGENT_OFFLINE_FIXTURE"\n'+config),encoding="utf8")
        if case=="fallback":
            subprocess.run(cmd+["model","fallback","spare"],capture_output=True,check=True,env=env,timeout=20)
        program=cmd+["plan" if case in ("direct-plan","default-plan") else "exec","read calculation","--format","ndjson","--timeout-secs","18",*extra]
        proc=subprocess.Popen(program,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        events=[]
        def consume():
            for line in proc.stdout:
                e=json.loads(line)
                events.append(e)
                if "delta" in e["kind"] and "首段" in str(e["data"]):http.release.set()
        reader=threading.Thread(target=consume,daemon=True);reader.start()
        try:
            proc.wait(32)
        finally:
            if proc.poll() is None:proc.kill();proc.wait()
            reader.join(3)
        stderr=proc.stderr.read().decode("utf8","replace")
        root=evidence/(wire+"-"+case+".json")
        base.write(root,{"exit":proc.returncode,"events":events,"stderr":stderr,"calls":http.calls,"early_delta":http.early})
        assert events and "offline-fixture" not in str(events) and "hidden diagnostic" not in str(events),(stderr[:520],events[-1:] if events else None)
        assert all(r["auth"] and r["stream"] for r in http.calls)
        terminal="run.failed" if case=="images" else "run.completed"
        assert events[-1]["kind"]==terminal and sum(e["kind"] in {"run.failed","run.completed"} for e in events)==1
        if case=="images":assert len(events)==1 and events[0]["thread_id"] is None
        end=events[-1]["data"]
        if case in ("text","loop","retry","fallback","omitted","single","parallel","out-of-order","direct-plan","default-plan","direct-work"):
            assert proc.returncode==0 and end["status"]=="completed",end
            assert end["message"]==("native-ok" if wire=="responses" else "首段🧪 已完成"),end
            if wire!="responses":
                assert end["usage"]["total_token_usage"]["total_tokens"]>=43,end
            if case in ("loop","omitted","direct-plan","default-plan","direct-work"):
                assert end["tool_calls"]==1 and len(http.calls)==2 and http.calls[-1]["resumed"],http.calls
            if case in ("parallel","out-of-order"):
                assert end["tool_calls"]==2 and len(http.calls)==2 and http.calls[-1]["resumed"],http.calls
            if case=="text":assert http.early,"first delta did not reach the client before the server released the suffix"
            if case=="retry":assert len(http.calls)==3 and sum(e["kind"]=="provider.retry" for e in events)==2
            if case=="fallback":
                assert [x["model"] for x in http.calls]==["gpt-5.1-codex","spare"]
                assert sum(e["kind"]=="provider.model_fallback" for e in events)==1
        else:
            assert proc.returncode and end["status"]=="failed" and end.get("tool_calls",0)==0,end
            expected={"auth":"provider_authentication","limit":"provider_limit","images":"image_capability"}.get(case,"provider_stream")
            assert end["error"]["code"]==expected,end
            assert len(http.calls)==(0 if case=="images" else 1),http.calls
        results.append({"protocol":wire,"case":case,"requests":len(http.calls),"status":"passed"})
        print("PASS",wire,case,flush=True)
        base.write(evidence/"providers.json",report)
    try:
        for wire in ("chat_completions","anthropic_messages","responses"):
            if wire!="responses":
                for case in ("text","loop","mixed","malformed","truncated","disconnect","error"):
                    check(wire,case,config="max_retries=1\n")
                check(wire,"limit",[429])
            check(wire,"auth",[401],config="max_retries=2\n")
            check(wire,"retry",[429,503],config="max_retries=2\n")
            check(wire,"images",extra=["--image","pixel.png"],config="images=false\n")
            check(wire,"fallback",[503])
        for case in ("omitted","absent","null","parallel","out-of-order","lost-stop","repeat-stop","late-delta","repeat-id","unclosed","mixed-type","gap"):check("anthropic_messages",case)
        check("responses","single",config="single_system_message=true\n")
        check("chat_completions","default-plan")
        check("chat_completions","direct-plan",config="llama_plan_direct=true\n")
        check("chat_completions","direct-work",config="llama_plan_direct=true\n")
        for wire,server in [("chat_completions","https://example.invalid/v1"),("responses","http://127.0.0.1:81/v1")]:
            suite.config()
            cfg=suite.home/"config.toml"
            cfg.write_text(cfg.read_text("utf8").replace(f"http://127.0.0.1:{suite.port}/v1",server).replace(
                "[provider]",f'[provider]\nprotocol="{wire}"\nllama_plan_direct=true'),encoding="utf8")
            bad=subprocess.run(cmd+["config","check"],env=env,capture_output=True,timeout=20)
            assert bad.returncode and b"provider.llama_plan_direct" in bad.stdout+bad.stderr,bad.stdout[:480]
        results.append({"protocol":"config","case":"local-template-guard","requests":0,"status":"passed"})
        report["status"]="passed"
        base.write(evidence/"providers.json",report)
    finally:
        http.shutdown();http.server_close()
        suite.server.shutdown();suite.server.server_close()

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    args=parser.parse_args()
    drive(args.binary.resolve(strict=True),args.evidence.resolve())
