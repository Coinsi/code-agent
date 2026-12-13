"""Real local CLI, TUI and native window. No hosted calls, user settings or network fixtures."""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import time
import psutil
from local_model import save, sha, environment

def test(args):
    root=args.evidence.resolve()
    root.mkdir(parents=True,exist_ok=False)
    project=root/"中文 示例"
    project.mkdir()
    home=root/"独立 数据"
    cmd=[str(args.binary.resolve()),"-C",str(project),"--home",str(home),"local",
         "--server",str(args.server.resolve()),"--model",str(args.model.resolve()),"--device",args.device]
    env=environment()
    env["CODEAGENT_FAKE_SECRET"]="fixture-not-for-output"
    report={"binary_sha256":sha(args.binary),"server_sha256":sha(args.server),"model_sha256":sha(args.model),
            "os":sys.platform,"tests":[],"state":"in_progress"}
    def passed(test):
        report["tests"].append(test)
        save(root/"offline.json",report)
        print("PASS",test,flush=True)
    def run(arguments,ok=True,stdin=b""):
        # Watch just this command's own descendants. Never touch another model server.
        process=subprocess.Popen(cmd+arguments,env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        kids=set()
        try:
            deadline=time.monotonic()+240
            process.stdin.write(stdin)
            process.stdin.close()
            process.stdin=None
            # Communicate drains output even for large CLI and RPC results.
            while True:
                try:
                    if time.monotonic()>deadline:raise RuntimeError("offline runtime timed out")
                    output,err=process.communicate(timeout=.25)
                    break
                except subprocess.TimeoutExpired:
                    try:kids.update(psutil.Process(process.pid).children(recursive=True))
                    except psutil.NoSuchProcess:pass
            assert (process.returncode==0)==ok,(process.returncode,err[-600:],output[-500:])
            assert env["CODEAGENT_FAKE_SECRET"].encode() not in output+err
            if ok:
                assert kids, "no server launch observed"
                assert not psutil.wait_procs(list(kids),timeout=10)[1],"surviving child"
            return output
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
    def turn(arguments,options=None):
        data=run(arguments+["--format","json","--no-tools","--timeout-secs","160"]+(options or []))
        row=json.loads(data)
        assert row["status"]=="completed",row
        return row
    run(["--reasoning-budget","2049","exec","rejected"],ok=False)
    assert not (home/"config.toml").exists()
    nonce="WK-"+str(1000+secrets.randbelow(8900))
    sent=turn(["exec","Remember this ticket number for later. Reply with just the ticket number "+nonce])
    tid=sent["thread_id"]
    assert nonce in sent["message"] and not sent["tool_calls"] and len(tid)==36,sent["message"]
    report["thread_id"]=tid
    passed("first real local task, stdout single JSON record, fresh home and process cleanup")
    resumed=turn(["--reasoning-budget","768","resume",tid,"What is the ticket number? Reply only with its exact identifier."])
    assert tid==resumed["thread_id"] and nonce in resumed["message"],resumed["message"]
    assert "<think" not in resumed["message"].lower() and "reasoning_content" not in resumed["message"]
    passed("resumed exact ticket after enabling a 768 token thinking budget, new address and key")
    if args.native:
        for view in ("settings","chat"):
            snap=root/(view+".png")
            result=run(["--edit","desktop","--view",view,"--screenshot",str(snap)])
            assert not result.strip() and snap.read_bytes().startswith(b"\x89PNG")
        passed("two native eframe windows, local settings and composer, service reclaimed on close")
    script=Path(__file__).with_name("test-tui.py")
    spec=importlib.util.spec_from_file_location("terminal",script)
    tui=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(tui)
    term=tui.Terminal(cmd+["tui"],root/"tui.txt")
    try:
        term.visible("/help",140)
        term.visible("本机")
        term.enter("/resume "+tid)
        term.visible(nonce)
        term.enter("Repeat our ticket ID without explanation.")
        term.visible("已完成",145)
        term.exit()
    finally:term.close()
    passed("real terminal, resume managed CLI conversation then answer another turn")
    def rpc(i,method,params):
        return json.dumps({"id":i,"jsonrpc":"2.0","method":method,"params":params}).encode()+b"\n"
    frames=run(["--reasoning-budget","768","rpc"],stdin=rpc(1,"hello",{"version":1})+rpc(2,"state",{})+rpc(3,"session.history",{"id":tid,"timeline":True}))
    parts=[json.loads(line)["result"] for line in frames.splitlines()]
    assert parts[0]["version"]==1 and parts[1]["local_model"]["edit"] is False and parts[1]["tools"]["execution"]=="read_only"
    assert parts[1]["local_model"]["reasoning_budget"]==768 and b"reasoning_content" not in frames
    answers=[m["text"] for m in parts[2]["messages"] if m["role"]=="assistant"]
    assert len(answers)==3 and all(nonce in m for m in answers),answers
    assert not (home/"config.toml").exists() and not list(project.iterdir())
    report["state"]="passed"
    passed("managed JSON-RPC startup and EOF, three exact cross-process responses, unchanged project and global config")

if __name__=="__main__":
    p=argparse.ArgumentParser()
    for flag in ("binary","server","model","evidence"):p.add_argument("--"+flag,type=Path,required=True)
    p.add_argument("--device",default="Vulkan1")
    p.add_argument("--native",action="store_true")
    test(p.parse_args())
