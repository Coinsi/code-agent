"""Run CodeAgent and a loopback model, then drive an actual Chromium process.
No external model calls, no fixture switches in product binaries or renderers.
"""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import traceback
from urllib.parse import urlsplit
from urllib.request import Request, build_opener, ProxyHandler
from urllib.error import HTTPError

spec = importlib.util.spec_from_file_location("base", Path(__file__).with_name("test-mainstream.py"))
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
write = base.write


def drive(binary, evidence, browser, gui=True, pause=False):
    assert not evidence.exists() or not any(evidence.iterdir()), "new evidence directory required"
    evidence.mkdir(parents=True, exist_ok=True)
    fixture = base.Suite(binary, evidence, "")
    binary = str(binary)
    fixture.config("patch=true\nmemory=true\nplugins=true\nsubagents=true", "workspace_write", strict=True)
    cfg=fixture.home/"config.toml"
    cfg.write_text(cfg.read_text("utf8").replace("[provider]","[provider]\nimages=true"),"utf8")
    project = fixture.workspace
    (project / "calc.py").write_bytes(b"def total(items):\n    return sum(items) or None\n")
    (project / "tests.py").write_bytes(b"from calc import total\nassert total([]) == 0\nassert total([0]) is None\nassert total([1,-1]) is None\nassert total([-2,1]) == -1\n")
    fixture.git("add", ".")
    fixture.git("-c", "user.name=Local Fixture", "-c", "user.email=fixture@example.invalid",
                "-c", "commit.gpgsign=false", "commit", "-qm", "Prepare the checkout")
    cmd = [binary, "--home", str(fixture.home), "-C", str(project)]
    env = {**os.environ}
    for name in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "CODEAGENT_API_KEY"]:
        env.pop(name, None)
    env.update({"NO_PROXY": "127.0.0.1,localhost", "no_proxy": "127.0.0.1,localhost"})
    err = (evidence / "runtime.stderr").open("wb")
    proc = subprocess.Popen([*cmd, "ui", "--no-open"], stdout=subprocess.PIPE, stderr=err, env=env)
    passed = []
    report = {"tests": passed, "binary":hashlib.sha256(Path(binary).read_bytes()).hexdigest(),
              "service": "scripted Responses on loopback", "live_model_calls": 0}
    def status(case):
        passed.append(case)
        print("PASS", case, flush=True)
        write(evidence / "workbench.json", report)

    def invoke(method, p=None, extra=None, error=None):
        headers = {"Content-Type": "application/json", "Authorization": "Bearer "+parts.fragment}
        headers.update(extra or {})
        try:
            with build_opener(ProxyHandler({})).open(Request(endpoint, data=json.dumps(
                {"version":1, "method":method, "params":p or {}}).encode(), headers=headers), timeout=35) as res:
                data=json.load(res)
            assert not error, (method, error, data)
            return data["result"]
        except HTTPError as exc:
            message=exc.read().decode("utf-8")
            if isinstance(error, int) and error==exc.code or isinstance(error, str) and error in message:
                return message
            raise AssertionError((method, exc.code, message)) from None

    def poll(task, until="result", limit=48):
        end = time.monotonic()+limit
        while time.monotonic()<end:
            page=invoke("run.events", {"id":task["id"]})
            if page[until] or page["result"]:
                assert page[until], (until,page["result"])
                return page
            time.sleep(.12)
        raise TimeoutError((until,page.get("status"),page.get("pending")))

    try:
        first=proc.stdout.readline().decode("utf8")
        info=json.loads(first)
        parts=urlsplit(info["url"])
        endpoint=f"http://{parts.netloc}/api"
        invoke("state",extra={"Origin":"https://example.invalid"},error=403)
        invoke("state",extra={"Authorization":"Bearer invalid"},error=403)
        invoke("state",extra={"Host":"example.invalid"},error=403)
        invoke("preview",{"path":"../home/config.toml"},error="path_denied")
        invoke("preview",{"path":"binary.dat"},error="binary")
        assert invoke("preview",{"path":"pixel.png"})["mime"]=="image/png"
        assert invoke("git.info")["head"] and "Prepare" in invoke("git.log")["text"]
        assert "sum(items)" in invoke("git.blame",{"path":"calc.py"})["text"]
        status("request authentication, path, text/image and Git boundaries")

        initial = invoke("state")
        assert initial["host_exec"] is False
        invoke("terminal.start",error="policy_denied")
        invoke("settings.save",{"revision":"old","changes":{"features.exec":True}},error="settings_changed")
        invoke("settings.save",{"revision":initial["revision"],"changes":{"provider.api_key_env":"sk-no-secret"}},error="environment variable")
        assert invoke("state")["revision"]==initial["revision"]
        invoke("memory.set",{"key":"测试","value":"先看断言"})
        invoke("memory.set",{"key":"测试","value":"后来的修改"},error="memory_conflict")
        assert invoke("memory.list")=={"测试":"先看断言"}
        invoke("memory.forget",{"key":"测试","previous":"先看断言"})
        status("settings validation, memory compare-and-swap and locked terminal")

        entry=invoke("preview",{"path":"calc.py"})
        stale=invoke("run.start",{"prompt":"stale","references":[{"path":"calc.py","sha256":"c"*64}]})
        assert poll(stale)["result"]["error"]["code"]=="stale_reference"
        assert not fixture.model.requests
        preview=invoke("preview",{"path":"pixel.png"})
        pixel=project/"pixel.png"
        original=pixel.read_bytes()
        try:
            pixel.write_bytes(original+b"modified")
            invoke("run.start",{"prompt":"missing hash","images":["pixel.png"],"image_sha256":[]},error="invalid limits")
            stale=invoke("run.start",{"prompt":"stale image","images":["pixel.png"],"image_sha256":[preview["sha256"]]})
            result=poll(stale)["result"]
            assert result["error"]["code"]=="stale_reference",result["error"]
            assert not fixture.model.requests
        finally:
            pixel.write_bytes(original)
        status("text and image contents checked again before contacting model")
        tab="6d3c958b-aebe-48d7-bffc-8ad73ab43aba"
        saved=invoke("draft.save",{"tab":tab,"state":{"text":"未发送"}})
        invoke("draft.save",{"tab":tab,"state":{"text":"old"}},error="draft_changed")
        invoke("draft.get",{"tab":tab},extra={"Authorization":"Bearer invalid"},error=403)
        assert invoke("draft.get",{"tab":tab})["state"]=={"text":"未发送"}
        assert invoke("draft.save",{"tab":tab,**saved}) is None
        assert invoke("draft.get",{"tab":tab}) is None
        status("private tab drafts require current revision for replacement or deletion")
        source=(project/"calc.py").read_bytes()
        change=("edit_file",{"operation":"replace","path":"calc.py","text":"def total(items):\n    if items == []:\n        return 0\n    return sum(items) or None\n",
                            "expected_sha256":entry["sha256"]})
        fixture.model.steps=[change]
        task=invoke("run.start",{"prompt":"检查修改前的审批与停止"})
        waiting=poll(task,"pending")
        assert waiting["pending"]["kind"]=="approval"
        assert "+    if items == []:" in waiting["pending"]["data"]["proposed"][0]["unified"]
        invoke("run.answer",{"id":task["id"],"request_id":"wrong","answer":"yes"},error="expired")
        invoke("run.cancel",{"id":task["id"]})
        assert poll(task)["result"]["status"]=="cancelled"
        assert source==(project/"calc.py").read_bytes()
        fixture.model.steps=[change]
        task=invoke("run.start",{"prompt":"检查审批绑定的配置版本"})
        consent=poll(task,"pending")["pending"]
        assert len(consent["data"]["scope_sha256"])==64
        config=fixture.home/"config.toml"
        original=config.read_bytes()
        config.write_bytes(original.replace(b"plugins=true",b"plugins=false"))
        try:
            invoke("run.answer",{"id":task["id"],"request_id":consent["id"],"answer":"yes"})
            expired=poll(task)
            assert expired["result"]["status"]=="failed" and "approval_expired" in expired["result"]["error"]["message"]
            assert any(e["kind"]=="approval.resolved" and e["data"]["expired"] for e in expired["events"])
            assert (project/"calc.py").read_bytes()==source
        finally:
            config.write_bytes(original)
        status("changed configuration invalidates the displayed approval before writing")
        fixture.model.steps=[change,"操作已拒绝"]
        task=invoke("run.start",{"prompt":"拒绝未授权的文件编辑"})
        pending=poll(task,"pending")["pending"]
        answer={"id":task["id"],"request_id":pending["id"],"answer":"no"}
        invoke("run.answer",answer)
        invoke("run.answer",answer,error="expired")
        end=poll(task)
        assert end["result"]["message"]=="操作已拒绝" and source==(project/"calc.py").read_bytes()
        assert "approval_denied" in str(fixture.model.requests[-1])
        assert len([e for e in end["events"] if e["kind"]=="run.completed"])==1
        status("approval identity, cancellation while blocked, deny and replay protection")

        batch={"edits":[{"operation":"create","path":"api.md","text":"sum of items\n"},
                        {**change[1],"expected_sha256":"a"*64}]}
        (project/"changes.json").write_text(json.dumps(batch),encoding="utf-8")
        bad=subprocess.run([*cmd,"edit-batch","changes.json"],capture_output=True,env=env,timeout=15)
        assert bad.returncode and b"edit_conflict" in bad.stdout and not (project/"api.md").exists()
        batch["edits"][1]=change[1]
        invoke("run.start",{"prompt":"no empty grant","only_edit":[]},error="invalid_edit_scope")
        invoke("run.start",{"prompt":"no plan grant","mode":"plan","only_edit":["api.md"]},error="invalid_edit_scope")
        fixture.model.steps=[("edit_files",batch),"没有写入"]
        task=invoke("run.start",{"prompt":"检查模型范围限制","only_edit":["api.md"]})
        assert task["only_edit"]==["api.md"] and not task.get("can_queue")
        observed=poll(task)
        invoke("run.queue",{"id":task["id"],"turn_id":observed["turn_id"],"prompt":"must remain paused",
               "request_id":"477e955c-b638-4251-98b0-5225d2db32ec"},error="queue_unavailable")
        assert observed["result"]["status"]=="completed"
        assert any(e["kind"]=="tool.rejected" and e["data"]["code"]=="edit_scope_denied" for e in observed["events"])
        assert not (project/"api.md").exists() and source==(project/"calc.py").read_bytes()
        status("web edit restriction rejects inconsistent grants and an entire mixed batch, no queued bypass")
        fixture.model.steps=[("edit_files",batch),"两项文件编辑已完成"]
        task=invoke("run.start",{"prompt":"增加接口说明并修正计算结果"})
        req=poll(task,"pending")["pending"]
        assert len(req["data"]["proposed"])==2
        invoke("run.answer",{"id":task["id"],"request_id":req["id"],"answer":"yes"})
        assert poll(task)["result"]["status"]=="completed"
        assert (project/"api.md").exists() and source!=(project/"calc.py").read_bytes()
        record=next(x for x in invoke("checkpoints") if len(x["files"])==2)
        assert record["thread_id"]==poll(task)["thread_id"] and record["created_ms"]>0
        invoke("rewind",{"id":record["id"]})
        assert source==(project/"calc.py").read_bytes() and not (project/"api.md").exists()
        (project/"changes.json").unlink()
        status("batch stale target preflight, exact approval diff, conditional multi-file undo")

        def counted(req,rid):
            done=base.protocol.completed(rid)
            done["response"]["usage"].update(input_tokens=1400,output_tokens=300,total_tokens=1700)
            return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),done])

        task=invoke("run.start",{"prompt":"cost","max_cost_usd":1.0})
        assert poll(task)["result"]["error"]["code"]=="cost_unknown"
        invoke("price.set",{"model":initial["provider"]["model"],"rates":{"input":10,"output":20,"cached":1}})
        fixture.model.steps=[counted]
        task=invoke("run.start",{"prompt":"费用上限与统计","max_cost_usd":0.01})
        end=poll(task)
        assert end["result"]["status"]=="budget_exceeded" and abs(end["result"]["cost"]-.02)<.000001,end["result"]
        stats=invoke("stats")
        assert stats["known_tokens"]>=1700
        status("configured USD price and unknown cost handling")

        fixture.model.steps=[("read_file",{"path":"calc.py"}), "`calc.py` 的第二行会在结果为零时返回 `None`。"]
        task=invoke("run.start",{"mode":"plan","prompt":"梳理结算函数的边界条件","references":[{"path":"calc.py","sha256":entry["sha256"],"start":1,"end":2}]})
        end=poll(task)
        assert end["result"]["status"]=="completed",end["result"]
        tid=end["thread_id"]
        events=end["events"]
        assert len(events)==len({e["event_id"] for e in events}) and any(e["kind"]=="tool.completed" for e in events)
        assert invoke("run.events",{"id":task["id"],"after":events[2]["seq"]})["events"]==events[3:]
        assert "lines 1-2" in str(fixture.model.requests[-2])
        fixture.model.steps=["应该通过空列表测试。"]
        follow=invoke("run.start",{"session":tid,"prompt":"测试如何验证？","mode":"plan"})
        assert poll(follow)["result"]["thread_id"]==tid
        trace=invoke("trace",{"id":tid})
        assert not trace["unconfirmed_tools"] and not trace["unfinished_runs"]
        assert [e["seq"] for e in trace["events"]]==list(range(1,len(trace["events"])+1))
        assert len([e for e in trace["events"] if e["kind"]=="run.completed"])==2
        assert "sum(items)" not in json.dumps(trace)
        assert invoke("trace",{"id":tid,"after":3})["events"]==trace["events"][3:]
        write(evidence/"trace.json",trace)
        write(evidence/"transcript.json",invoke("session.history",{"id":tid}))
        status("resume, selection, monotonic replay, metadata privacy and thread accounting")

        # Trusted foreground setting, intentionally scoped to this disposable home.
        c = invoke("settings.save",{"revision":initial["revision"],"changes":{"features.exec":True}})
        assert c["host_exec"] and c["features"]["memory"]
        t=invoke("terminal.start",{"program":sys.executable,"args":["-u","-c","print('STARTED');print(input().upper())"],"timeout_secs":20})
        invoke("terminal.resize",{"id":t["id"],"cols":94,"rows":30})
        invoke("terminal.input",{"id":t["id"],"text":"workbench42\r"})
        for _ in range(120):
            term=invoke("terminal.events",{"id":t["id"]})
            if term["finished"]:break
            time.sleep(.12)
        assert "WORKBENCH42" in term["output"] and term["exit"]==0 and term["artifact"],term
        out=subprocess.check_output([*cmd,"artifact","get",term["artifact"]],env=env,timeout=20)
        assert hashlib.sha256(out).hexdigest()==term["artifact"]
        t=invoke("terminal.start",{"program":sys.executable,"args":["-c","import time; time.sleep(80)"]})
        invoke("terminal.stop",{"id":t["id"]})
        for _ in range(100):
            if invoke("terminal.events",{"id":t["id"]})["finished"]:break
            time.sleep(.1)
        else: raise AssertionError("terminal did not stop")
        c=invoke("settings.save",{"revision":c["revision"],"changes":{"features.worktree_workers":True}})
        status("persistent PTY, send, resize, stop, exit and artifact retrieval")

        def worker_step(req,rid):
            names=base.protocol.tool_names(req.get("tools",[]))
            following=any(i["type"]=="function_call_output" for i in req["input"])
            if "delegate_tasks" in names:
                payload="已完成两个独立分支的编辑检查" if following else ("delegate_edits",{"tasks":["task_one","task_two"]})
            else:
                text="one" if "task_one" in str(req) else "two"
                payload="完成审批 "+text if following else ("edit_file",{"operation":"create","path":"task.txt","text":text})
            if isinstance(payload,tuple):
                name,args=payload
                item={"type":"function_call","name":name,"call_id":rid,"arguments":json.dumps(args)}
            else:
                item={"type":"message","role":"assistant","id":rid+"-message","content":[{"type":"output_text","text":payload}]}
            return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),base.protocol.event("response.output_item.done",item=item),base.protocol.completed(rid)])
        fixture.model.steps=[worker_step]*6
        run=invoke("run.start",{"prompt":"并行修改两个独立分支"})
        def reply(p,allow):
            invoke("run.answer",{"id":run["id"],"request_id":p["id"],"answer":allow})
        top=poll(run,"pending")["pending"]
        assert top["data"]["arguments"]["tasks"]==["task_one","task_two"]
        reply(top,"yes")
        first=poll(run,"pending")["pending"]
        assert first["data"]["worktree"] and first["data"]["proposed"][0]["path"]=="task.txt"
        reply(first,"yes")
        second=poll(run,"pending")["pending"]
        assert second["data"]["worker_id"]!=first["data"]["worker_id"]
        assert second["data"]["worktree"]!=first["data"]["worktree"]
        invoke("run.answer",{"id":run["id"],"request_id":first["id"],"answer":"yes"},error="expired")
        reply(second,"no")
        result=poll(run)["result"]
        assert result["status"]=="completed" and len(result["team"]["workers"])==2,result
        rows=invoke("worktree",{"action":"list"})
        paths={i["name"]:Path(i["worktree"])/"task.txt" for i in rows}
        assert paths[first["data"]["worktree"]].read_text()==first["data"]["arguments"]["text"]
        assert not paths[second["data"]["worktree"]].exists() and not (project/"task.txt").exists()
        invoke("worktree",{"action":"merge","name":first["data"]["worktree"]},error="trusted verification")
        status("separate delegated worktree approvals through the parent, stale answer rejected, opposite decisions")
        write(evidence/"tree-info.json",{"name":first["data"]["worktree"]})
        write(fixture.home/"integrations.json",{"sanity":{"command":sys.executable,"args":["-c","print('ok')"]}})
        write(fixture.home/"checks.json",{"fixture-test":{"kind":"test","integration":"sanity"}})
        fixture.git("config","user.name","Fixture")
        fixture.git("config","user.email","local@example.invalid")
        fixture.git("config","commit.gpgsign","false")

        if gui:
            blocked=("edit_file",{"operation":"create","path":"out-of-scope.txt","text":"must not write"})
            fixture.model.steps=[("read_file",{"path":"calc.py"}),blocked,change,
                "已在 `calc.py` 中单独处理空列表。空列表的结果现在是 `0`，非空列表仍沿用原逻辑。\n\n测试尚未运行。",
                "已记录后续检查，继续时请运行 `python tests.py`。","上下文摘要 · 保留空输入断言。","已读取任务上下文。"]
            result=subprocess.run(["node",str(Path(__file__).with_name("workbench.cjs")),str(evidence),str(browser)],
                input=info["url"],text=True,encoding="utf-8",errors="replace",capture_output=True,timeout=210,env=env)
            (evidence/"browser.log").write_text(result.stdout+result.stderr,encoding="utf8")
            assert result.returncode==0,(result.stdout+result.stderr)[-2400:]
            assert (project/"calc.py").read_bytes()==source
            assert invoke("memory.list")=={"测试策略":"结算模块优先运行空输入断言。"}
            assert not (project/"out-of-scope.txt").exists()
            status("Chromium visible controls, mobile, settings, run/approval, diff, actual unit assertion, reload, rewind and memory")
        if pause:
            # Pass a disposable loopback URL to the reviewer without logging the session token.
            ticket=evidence/".review-url"
            fixture.model.steps=[("read_file",{"path":"calc.py"}),change,
                "已检查 calc.py，对空列表的处理可以用 python tests.py 验证。",
                "本地离线示例已完成。"]*10
            ticket.write_text(info["url"],encoding="utf8")
            print("Review service is ready",flush=True)
            try:
                deadline=time.monotonic()+1200
                while proc.poll() is None and time.monotonic()<deadline and not (evidence/"finish-review").exists():
                    time.sleep(.5)
            finally:
                ticket.unlink(missing_ok=True)
        report["status"]="passed"
    except BaseException as exc:
        report["status"]="failed"
        report["failure"]=str(exc)
        traceback.print_exc()
        raise
    finally:
        report["model_requests"]=len(fixture.model.requests)
        write(evidence/"workbench.json",report)
        try:
            if proc.poll() is None:invoke("shutdown")
            proc.wait(30)
        except Exception:
            proc.kill();proc.wait()
        fixture.server.shutdown()
        fixture.server.server_close()
        err.close()


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,default=Path("target/debug/codeagent.exe" if os.name=="nt" else "target/debug/codeagent"))
    parser.add_argument("--evidence",type=Path,required=True)
    parser.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    parser.add_argument("--no-browser",action="store_true")
    parser.add_argument("--pause",action="store_true")
    args=parser.parse_args()
    drive(args.binary.resolve(),args.evidence.resolve(),args.browser,not args.no_browser,args.pause)
