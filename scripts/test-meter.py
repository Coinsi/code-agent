"""Response-accounting acceptance. New CLI process on each turn; no upstream services."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
proto=base.protocol


def response(text,tokens=45,cached=10,written=4,tool=None,missing=False):
    def reply(req,rid):
        if tool:
            item={"type":"function_call","name":tool[0],"call_id":rid,"arguments":json.dumps(tool[1])}
        else:
            item={"type":"message","role":"assistant","id":rid+"-message","content":[{"type":"output_text","text":text}]}
        end=proto.completed(rid)
        if missing:del end["response"]["usage"]
        else:end["response"]["usage"].update(input_tokens=tokens-5,output_tokens=5,total_tokens=tokens,
            input_tokens_details={"cached_tokens":cached,"cache_write_tokens":written})
        return proto.sse([proto.event("response.created",response={"id":rid}),proto.event("response.output_item.done",item=item),end])
    return reply


def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,evidence,"")
    cmd=[str(binary),"--home",str(s.home),"-C",str(s.workspace)]
    tests=[]
    def passed(title):
        tests.append(title)
        base.write(evidence/"meter.json",{"tests":tests,"real_model_calls":0,"sha256":hashlib.sha256(binary.read_bytes()).hexdigest()})
        print("PASS",title,flush=True)
    def call(*args):
        return json.loads(subprocess.check_output(cmd+list(args),timeout=90))
    def turn(*args,steps=None,expected=0):
        stdout,req=s.invoke(*args,"--format","json",steps=steps or [response("OK")],expect=expected)
        return json.loads(stdout)
    def money(value,expected):
        assert abs(value-expected)<1e-9,(value,expected)
    def price(model="gpt-5.1-codex",factor=1,write=True):
        args=["price",model,"--input",str(10*factor),"--output",str(20*factor),"--cached",str(2*factor)]
        if write:args+=["--cache-write",str(15*factor)]
        call(*args)
    try:
        price()
        cost=.00044
        read=response("",tool=("read_file",{"path":"calc.py"}))
        first=turn("exec","Inspect code",steps=[read,response("OK")])
        first_id=first["thread_id"]
        money(first["cost"],2*cost)
        assert first["usage"]["responses"]==2 and first["usage"]["turn_token_usage"]["cache_write_input_tokens"]==8
        assert first["usage"]["turn_token_usage"]["total_tokens"]==90
        trace=call("trace",first_id)["events"]
        details=[e["data"] for e in trace if e["kind"]=="upstream.raw_response_completed"]
        assert len(details)==2 and details[0]["token_usage"]["input_tokens"]==40
        assert len(set(e["response_id_sha256"] for e in details))==2 and "response_id" not in details[0]
        passed("each response priced exactly once, distinct cache read/write rates, hashed provider IDs")
        price(factor=2)
        resumed=turn("resume",first_id,"Next","--max-tokens","50","--max-cost-usd","0.001")
        assert resumed["usage"]["turn_token_usage"]["total_tokens"]==45 and resumed["usage"]["total_token_usage"]["total_tokens"]==135,resumed
        money(resumed["cost"],2*cost)
        fork=turn("fork",first_id,"Other way","--max-tokens","50")
        assert fork["usage"]["turn_token_usage"]["total_tokens"]==45 and fork["thread_id"]!=first_id
        s1=call("stats")
        assert s1["known_tokens"]==180 and s1["models"][0]["usage"]["total_tokens"]==180,s1
        money(s1["cost"],6*cost)
        money(next(t["cost"] for t in s1["threads"] if t["thread_id"]==first_id),4*cost)
        passed("resume and fork budgets ignore inherited usage, no retroactive repricing or repeated history charges")
        price("different-model",3)
        call("model","plan","different-model")
        plan=turn("plan","Check plan budget")
        money(plan["cost"],3*cost)
        stats=call("stats")
        assert len(stats["models"])==2 and stats["known_tokens"]==225,stats
        money(stats["cost"],9*cost)
        passed("model routing changes active rate, stats preserve direct per-model totals")
        price(write=False)
        v=turn("exec","Price not set for cache creation","--max-cost-usd","0.1",steps=[read],expected=4)
        assert v["error"]["code"]=="cost_unknown" and v["cost"] is None and v["tool_calls"]==0,v
        price()
        v=turn("exec","Hard token cutoff","--max-tokens","40",steps=[read],expected=4)
        assert v["error"]["code"]=="token_budget_exceeded" and v["tool_calls"]==0 and v["usage"]["turn_token_usage"]["total_tokens"]==45,v
        v=turn("exec","Hard USD cutoff","--max-cost-usd","0.0003",steps=[read],expected=4)
        assert v["error"]["code"]=="cost_budget_exceeded" and v["tool_calls"]==0,v
        passed("before tool dispatch, stop on token/cost threshold or missing cache-write rates")
        v=turn("exec","Missing report","--max-tokens","1000",steps=[response("USAGE_MISSING",missing=True)],expected=4)
        assert v["error"]["code"]=="usage_unknown" and v["cost"] is None and v["usage"]["turn_token_usage"] is None
        partial=turn("exec","Partial report",steps=[read,response("INCOMPLETE",missing=True)])
        assert partial["usage"]["known_turn_usage"]["total_tokens"]==45 and partial["usage"]["unreported_responses"]==1
        assert partial["usage"]["turn_token_usage"] is None and partial["cost"] is None
        stats=call("stats")
        assert stats["unreported_runs"]==2 and stats["cost"] is None and stats["known_tokens"]==405,stats
        money(stats["known_cost"],11*cost)
        passed("missing and partial usage never reported as zero or a complete invoice")
        trace_path=next(s.home.rglob("traces/"+first_id+".jsonl"))
        raw=trace_path.read_bytes()
        trace_path.write_bytes(raw+raw.splitlines(keepends=True)[-1])
        assert call("stats")==stats
        passed("duplicate terminal event in persisted trace changes neither cost nor counts")
    finally:
        s.server.shutdown();s.server.server_close()

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    args=parser.parse_args()
    drive(args.binary.resolve(),args.evidence.resolve())
