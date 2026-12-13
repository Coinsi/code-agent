"""Observe SSE event ordering from our loopback-only llama.cpp model.
Deliberately never record generated text, arguments, request bodies, headers or reasoning."""
import contextlib,hmac,importlib.util,json,sys,threading
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit
import local_model as lm

def observer(start):
    @contextlib.contextmanager
    def run(args):
        with start(args) as base:
            u=urlsplit(base)
            assert u.hostname=="127.0.0.1" and u.scheme=="http"
            class Observe(BaseHTTPRequestHandler):
                def log_message(self,*args):pass
                def do_POST(self):
                    if self.path not in ("/v1/messages","/v1/chat/completions") or not any(hmac.compare_digest(self.headers.get(k,""),v) for k,v in
                        [("Authorization","Bearer "+lm.ACCESS),("x-api-key",lm.ACCESS)]):
                        return self.send_error(403)
                    n=int(self.headers.get("Content-Length","-1"))
                    if n<=0 or n>2**22:return self.send_error(413)
                    connection=HTTPConnection(u.hostname,u.port,timeout=180)
                    try:
                        raw=self.rfile.read(n)
                        chat=self.path=="/v1/chat/completions"
                        data=json.loads(raw)
                        stats={"roles":[v["role"] for v in data.get("messages",[])],"stream":bool(data.get("stream")),
                               "segments":0,"text_chunks":0,"tool_chunks":0,"other_chunks":0,"finish":None,"usage":{}}
                        # Experimental run only. Stop reasoning after an evidence round for a local planning task.
                        if chat and args.probe_finalize and "tool" in stats["roles"]:
                            data["chat_template_kwargs"]={"enable_thinking":False}
                            raw=json.dumps(data,ensure_ascii=False).encode()
                            stats["finalize"]=True
                        connection.request("POST",self.path,body=raw,headers={
                            "content-type":"application/json","x-api-key":lm.ACCESS,
                            "authorization":"Bearer "+lm.ACCESS,"anthropic-version":"2023-06-01"})
                        response=connection.getresponse()
                        self.send_response(response.status)
                        self.send_header("Content-Type",response.headers.get("Content-Type","text/event-stream"))
                        self.end_headers()
                        connected=True
                        with (args.output/"sequence.jsonl").open("a",encoding="utf8") as trace:
                            for line in response:
                                if line.startswith(b"data:"):
                                    try:obj=json.loads(line[5:])
                                    except ValueError:obj={}
                                    if chat:
                                        stats["segments"]+=1
                                        for choice in obj.get("choices",[]):
                                            delta=choice.get("delta") or {}
                                            if delta.get("content"):stats["text_chunks"]+=1
                                            elif delta.get("tool_calls"):stats["tool_chunks"]+=1
                                            else:stats["other_chunks"]+=1
                                            stop=choice.get("finish_reason")
                                            if stop in ["stop","tool_calls","length","content_filter"]:stats["finish"]=stop
                                        counts=obj.get("usage") or {}
                                        for field in ("completion_tokens","prompt_tokens"):
                                            if type(counts.get(field)) is int:stats["usage"][field]=counts[field]
                                    else:
                                        ty=obj.get("type")
                                        block=(obj.get("content_block") or {}).get("type")
                                        delta=obj.get("delta") or {}
                                        event={"event":ty,"index":obj.get("index"),"block":block,"delta":delta.get("type"),
                                               "stop":delta.get("stop_reason")}
                                        trace.write(json.dumps(event)+"\n")
                                        trace.flush()
                                if connected:
                                    try:self.wfile.write(line)
                                    except OSError:connected=False
                            if chat:
                                trace.write(json.dumps(stats)+"\n")
                                trace.flush()
                    finally:connection.close()
            server=ThreadingHTTPServer(("127.0.0.1",0),Observe)
            server.daemon_threads=False
            worker=threading.Thread(target=server.serve_forever,daemon=True)
            worker.start()
            try:yield "http://127.0.0.1:%d/v1"%server.server_port
            finally:server.shutdown();worker.join();server.server_close()
    return run

if __name__=="__main__":
    spec=importlib.util.spec_from_file_location("suite",Path(__file__).with_name("eval-local.py"))
    suite=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(suite)
    lm.local=observer(lm.local)
    def options(p):
        suite.options(p)
        p.add_argument("--probe-finalize",action="store_true")
    args=lm.parse(options)
    assert args.wire in ("chat_completions","anthropic_messages") and args.only
    sys.exit(suite.main(args))
