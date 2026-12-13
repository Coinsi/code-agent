"""Offline acceptance through the product CLI. Only the Responses decisions are scripted."""
import argparse
import base64
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import shutil
import time
import tempfile
import threading
import traceback
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

spec = importlib.util.spec_from_file_location("responses_fixture", Path(__file__).with_name("test-fixture.py"))
protocol = importlib.util.module_from_spec(spec)
spec.loader.exec_module(protocol)


class CompatibleEndpoint(BaseHTTPRequestHandler):
    def do_POST(self):
        endpoint = self.server
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        anthropic = self.path == "/v1/messages"
        expected = self.headers.get("x-api-key") if anthropic else self.headers.get("Authorization")
        authorized = expected == ("offline-fixture" if anthropic else "Bearer offline-fixture")
        endpoint.records.append({"path":self.path, "authorized":authorized, "body":data})
        listed = [t["name"] if anthropic else t["function"]["name"] for t in data.get("tools", [])]
        compacting = "CONTEXT CHECKPOINT COMPACTION" in json.dumps(data["messages"][-1])
        complete = compacting or len(endpoint.records) > 1
        message = "COMPATIBLE_CHECKPOINT" if compacting else "PROVIDER_DONE"
        action = "invalid tool arguments" if endpoint.invalid else json.dumps({"path":"calc.py"})
        if not authorized or (not compacting and "read_file" not in listed):
            self.send_error(403)
            return
        if anthropic:
            block = {"type":"text","text":message} if complete else {
                "type":"tool_use","name":"read_file","id":"call_local","input":{"path":"calc.py"}}
            reply = {"id":"msg_local","type":"message","role":"assistant","model":data["model"],"content":[block],
                     "stop_reason":"max_tokens" if endpoint.invalid else ("end_turn" if complete else "tool_use"),
                     "usage":{"input_tokens":13,"output_tokens":4}}
        else:
            msg = {"role":"assistant","content":message if complete else None}
            if not complete: msg["tool_calls"]=[{"type":"function","id":"call_local","function":{"name":"read_file","arguments":action}}]
            reply={"id":"chat-local","object":"chat.completion","choices":[{"index":0,"finish_reason":"stop" if complete else "tool_calls","message":msg}],
                   "usage":{"prompt_tokens":13,"completion_tokens":4,"total_tokens":17}}
        body=json.dumps(reply).encode()
        self.send_response(200)
        self.send_header("Content-Type","application/json")
        self.send_header("Content-Length",str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def write(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def streamed(prefix,suffix,wait):
    def chunks(_request,rid):
        event=protocol.event
        item={"id":rid+"-text","type":"message","role":"assistant","content":[]}
        part={"type":"output_text","text":"","annotations":[]}
        ref={"item_id":item["id"],"content_index":0,"output_index":0}
        yield protocol.sse([event("response.created",response={"id":rid}),
            event("response.output_item.added",item=item,output_index=0),
            event("response.content_part.added",part=part,**ref),
            event("response.output_text.delta",delta=prefix,**ref)])
        if wait is not None and not wait():
            return
        text=prefix+suffix
        yield protocol.sse([event("response.output_text.delta",delta=suffix,**ref),
            event("response.output_text.done",text=text,**ref),
            event("response.content_part.done",part=dict(part,text=text),**ref),
            event("response.output_item.done",item=dict(item,content=[dict(part,text=text)]),output_index=0),
            protocol.completed(rid)])
    return chunks

class Model:
    require_credential = False

    def __init__(self, output):
        self.output = output
        self.requests = []
        self.steps = []

    def record_failure(self, message):
        raise AssertionError(message)

    def respond(self, request):
        rid = "offline-" + str(len(self.requests) + 1)
        self.requests.append(request)
        with (self.output / "requests.jsonl").open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(request, ensure_ascii=False) + "\n")
        action = self.steps.pop(0) if self.steps else "done"
        if callable(action):
            return action(request, rid)
        if isinstance(action, tuple):
            name, args = action
            item = {"type": "function_call", "name": name, "call_id": rid, "arguments": json.dumps(args)}
            if name.startswith("mcp__"):
                item["namespace"], item["name"] = name.rsplit("__", 1)
        else:
            item = {"type": "message", "role": "assistant", "id": rid + "-message",
                    "content": [{"type": "output_text", "text": action}]}
        return protocol.sse([protocol.event("response.created", response={"id": rid}),
                             protocol.event("response.output_item.done", item=item), protocol.completed(rid)])


class Suite:
    def __init__(self, binary, evidence, image):
        self.binary, self.evidence, self.image = binary, evidence, image
        self.workspace = evidence / "project"
        self.workspace.mkdir()
        self.home = evidence / "home"
        self.home.mkdir()
        self.model = Model(evidence)
        self.server = protocol.FixtureServer(0, self.model)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.port = self.server.server_port
        self.results = []
        self.number = 0
        (self.workspace / "calc.py").write_text("marker_alpha = 41\n", encoding="utf-8")
        (self.workspace / "AGENTS.md").write_text("REPO_RULE_SENTINEL", encoding="utf-8")
        (self.workspace / ".github").mkdir()
        (self.workspace / ".github/copilot-instructions.md").write_text("COPILOT_RULE_SENTINEL",encoding="utf-8")
        (self.workspace / ".cursor/rules").mkdir(parents=True)
        (self.workspace / ".cursor/rules/global.mdc").write_text("---\nalwaysApply: true\n---\nCURSOR_RULE_SENTINEL",encoding="utf-8")
        (self.workspace / ".cursor/rules/selective.mdc").write_text("---\nalwaysApply: false\n---\nEXCLUDED_RULE_SENTINEL",encoding="utf-8")
        (self.workspace / ".gitignore").write_text("ignored.log\n", encoding="utf-8")
        (self.workspace / "ignored.log").write_text("marker_hidden", encoding="utf-8")
        (self.workspace / "unicode.txt").write_text("开头\n第二行🔎\n结尾",encoding="utf-8")
        (self.workspace / "binary.dat").write_bytes(b"\x00\xfe")
        sk = self.workspace / ".agents" / "skills" / "outline"
        sk.mkdir(parents=True)
        (sk / "SKILL.md").write_text("---\nname: outline\ndescription: Outline a calculation.\n---\nSKILL_BODY_SENTINEL", encoding="utf-8")
        (self.workspace / "schema.json").write_text('{"type":"object","properties":{"ok":{"type":"boolean"}},"required":["ok"],"additionalProperties":false}', encoding="utf-8")
        (self.workspace / "pixel.png").write_bytes(base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC"))
        self.git("init","-q")
        self.git("add","calc.py",".gitignore","AGENTS.md")
        self.git("-c","user.name=Local Fixture","-c","user.email=fixture@example.invalid","-c","commit.gpgsign=false","commit","-qm","base")
        self.config()

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.workspace, check=True, capture_output=True)

    def config(self, features="", policy="read_only", strict=False, docker=False, mcp=False,
               auto_compact_token_limit=None):
        settings = f'[provider]\nmodel="gpt-5.1-codex"\nbase_url="http://127.0.0.1:{self.port}/v1"\n'
        if auto_compact_token_limit is not None:
            settings += f'auto_compact_token_limit={auto_compact_token_limit}\n'
        settings += f'[tools]\nexecution="{policy}"\napproval="{"strict" if strict else "never"}"\n'
        settings += f'[sandbox]\nrequired={"true" if docker else "false"}\nnetwork={"false" if docker else "true"}\n'
        if docker:
            settings += "docker_image=" + json.dumps(self.image) + "\n"
        settings += '[features]\nskills=true\n' + features + "\n"
        if mcp:
            script = str(Path(__file__).resolve())
            settings += 'mcp=true\n[mcp_servers.fixture]\ncommand=' + json.dumps(sys.executable) + '\nargs=' + json.dumps([script, "--mcp-fixture", str(self.evidence / "mcp.jsonl")]) + '\nenabled_tools=["echo"]\n'
        (self.home / "config.toml").write_text(settings, encoding="utf-8")

    def invoke(self, *args, steps=(), stdin=None, expect=0):
        self.number += 1
        self.model.steps = list(steps)
        begin = len(self.model.requests)
        cmd = [str(self.binary), "--home",str(self.home),"-C",str(self.workspace),*args]
        proc = subprocess.run(cmd, input=stdin or "", text=True, encoding="utf-8", errors="replace", capture_output=True, timeout=110)
        prefix = self.evidence / f"command-{self.number:02d}"
        write(prefix.with_suffix(".json"), {"argv":args,"exit":proc.returncode,"stdout":proc.stdout,"stderr":proc.stderr})
        assert proc.returncode == expect, (args, proc.returncode, proc.stdout[-1500:],proc.stderr[-1000:])
        assert not self.model.steps, ("missing model requests", self.model.steps)
        return proc.stdout, self.model.requests[begin:]

    def case(self, name, fn):
        try:
            fn()
            case = {"case":name,"status":"passed"}
        except Exception as exc:
            traceback.print_exc()
            case = {"case":name,"status":"failed","error":str(exc)}
        self.results.append(case)
        print(case["status"], name, flush=True)
        write(self.evidence / "result.json", {"binary_sha256":hashlib.sha256(self.binary.read_bytes()).hexdigest(),
              "real_model_calls":0, "provider":"loopback Responses, Chat Completions and Messages fixtures", "cases":self.results})

    def tools(self):
        self.config()
        out, req = self.invoke("exec","inspect","--file","calc.py","--skill","outline","--format","json",steps=[
            ("read_file",{"path":"calc.py"}),("list_dir",{"path":"."}),("search_files",{"pattern":"marker_"}),
            ("read_file",{"path":"../home/config.toml"}),("read_skill",{"name":"outline"}),"tool chain complete"])
        result = json.loads(out)
        assert result["tool_calls"] == 5 and result["status"]=="completed"
        names = protocol.tool_names(req[0]["tools"])
        assert {"read_file","list_dir","search_files","read_skill"}.issubset(names) and "exec_command" not in names
        first = json.dumps(req[0]["input"])
        assert all(x in first for x in ("REPO_RULE_SENTINEL","SKILL_BODY_SENTINEL","COPILOT_RULE_SENTINEL","CURSOR_RULE_SENTINEL","marker_alpha")) and "EXCLUDED_RULE_SENTINEL" not in first, first[-2400:]
        outputs = [protocol.text_output(i["output"]) for i in req[-1]["input"] if i.get("type")=="function_call_output"]
        assert "marker_alpha" in outputs[0] and "calc.py" in outputs[1] and "ignored.log" not in outputs[1]
        assert "marker_alpha" in outputs[2] and "marker_hidden" not in outputs[2] and "path_denied" in outputs[3]
        assert "SKILL_BODY_SENTINEL" in outputs[4]
        _,req=self.invoke("exec","bounded file tools","--format","json",steps=[
            ("list_dir",{"glob":"**/*.py"}),("read_file",{"path":"unicode.txt","start_line":2,"limit":1}),
            ("read_file",{"path":"binary.dat"}),("search_files",{"pattern":"["}),"checked"])
        replies=[protocol.text_output(i["output"]) for i in req[-1]["input"] if i.get("type")=="function_call_output"]
        assert json.loads(replies[0])["results"]==["calc.py"]
        assert json.loads(replies[1])["lines"][0]["text"]=="第二行🔎" and json.loads(replies[1])["truncated"]
        assert "binary" in replies[2] and "regex" in replies[3]
        folder=self.workspace/"src"
        folder.mkdir()
        (folder/"CLAUDE.md").write_text("CHILD_RULE_SENTINEL",encoding="utf-8")
        original=self.workspace
        try:
            self.workspace=folder
            sources=json.loads(self.invoke("rules")[0])
            assert [s["text"] for s in sources][-2:]==["REPO_RULE_SENTINEL","CHILD_RULE_SENTINEL"]
        finally:
            self.workspace=original

    def sessions(self):
        self.config()
        out, _ = self.invoke("exec","remember THREAD_SENTINEL","--format","json",steps=["FIRST_ANSWER"])
        tid = json.loads(out)["thread_id"]
        out, req = self.invoke("resume",tid,"second","--format","json",steps=["SECOND_ANSWER"])
        assert json.loads(out)["thread_id"] == tid and "FIRST_ANSWER" in json.dumps(req[0]["input"])
        entries = json.loads(self.invoke("sessions")[0])
        path = Path(next(s["path"] for s in entries if s["id"]==tid))
        before = path.read_bytes()
        out, req = self.invoke("fork",tid,"new branch","--format","json",steps=["FORK_ANSWER"])
        forked=json.loads(out)["thread_id"]
        assert forked!=tid and "SECOND_ANSWER" in json.dumps(req[0]["input"]) and path.read_bytes()==before
        child=next(s for s in json.loads(self.invoke("sessions")[0]) if s["id"]==forked)
        with open(child["path"],encoding="utf-8") as log:
            assert json.loads(log.readline())["payload"]["forked_from_id"]==tid
        out, req = self.invoke("chat",stdin="chat first\nchat follow\n/exit\n",steps=["CHAT_FIRST","CHAT_SECOND"])
        assert "CHAT_FIRST" in json.dumps(req[1]["input"]) and "CHAT_SECOND" in out

    def compaction(self):
        self.config()
        constraint = "Do not edit migrations or contact production."
        pending = "Run the ledger regression before release."
        summary = "Ledger handoff. " + constraint + " " + pending + " Evidence in calc.py."
        long_reply = "OLD_VERBOSE_RESPONSE " + ("historic diagnostic detail " * 600)

        def values(request):
            return json.dumps(request["input"], ensure_ascii=False)

        def compact_prompt(request):
            text = request["input"][-1]["content"][0]["text"]
            assert "CONTEXT CHECKPOINT COMPACTION" in text
            assert not request.get("tools")

        def high_usage_tool(request, rid):
            item = {"type": "function_call", "name": "read_file",
                    "arguments": json.dumps({"path": "calc.py"}), "call_id": rid}
            end = protocol.completed(rid)
            end["response"]["usage"].update(input_tokens=24_000, total_tokens=24_000)
            return protocol.sse([protocol.event("response.created", response={"id": rid}),
                                 protocol.event("response.output_item.done", item=item), end])

        def truncated_summary(request, rid):
            partial = {"type": "message", "role": "assistant", "id": rid + "-partial",
                       "content": [{"type": "output_text", "text": "DISCARD_PARTIAL"}]}
            return protocol.sse([
                protocol.event("response.created", response={"id": rid}),
                protocol.event("response.output_item.done", item=partial),
                protocol.event("response.incomplete", response={
                    "id": rid, "incomplete_details": {"reason": "max_output_tokens"}})])

        out, _ = self.invoke("exec", constraint, "--format", "json", steps=[long_reply])
        tid = json.loads(out)["thread_id"]
        self.invoke("resume", tid, pending, "--format", "json", steps=["I will inspect calc.py."])
        out, req = self.invoke("compact", "--format", "ndjson", steps=[summary])
        events = [json.loads(line) for line in out.splitlines()]
        assert len(req) == 1
        compact_prompt(req[0])
        assert constraint in values(req[0]) and pending in values(req[0]) and long_reply in values(req[0])
        assert any(e["kind"] == "upstream.context_compacted" for e in events)
        result = events[-1]["data"]
        assert result["thread_id"] == tid and result["status"] == "completed" and result["tool_calls"] == 0
        _, req = self.invoke("resume", tid, "Continue the ledger task.", "--format", "json", steps=["CONTINUED"])
        after = values(req[0])
        assert summary in after and "REPO_RULE_SENTINEL" in after and long_reply not in after
        sessions = json.loads(self.invoke("sessions")[0])
        path = Path(next(s["path"] for s in sessions if s["id"] == tid))
        def records():
            return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]
        checkpoints = [r for r in records() if r["type"] == "compacted"]
        assert len(checkpoints) == 1 and summary in json.dumps(checkpoints[0]["payload"])
        assert any(long_reply in json.dumps(r) for r in records() if r["type"] == "response_item")

        out, req = self.invoke("compact", tid, "--format", "json", "--timeout-secs", "15",
                               steps=[truncated_summary], expect=1)
        assert len(req) == 1 and json.loads(out)["status"] == "failed"
        assert [r for r in records() if r["type"] == "compacted"] == checkpoints
        out, req = self.invoke("resume", tid, "Pick up after the interrupted summary.", "--format", "json",
                               steps=["RECOVERED"])
        assert summary in values(req[0]) and "DISCARD_PARTIAL" not in values(req[0])
        assert json.loads(out)["thread_id"] == tid

        self.config(auto_compact_token_limit=16_000)
        out, req = self.invoke("exec", "Inspect calc.py. " + constraint, "--format", "ndjson",
                               steps=[high_usage_tool, summary, "AUTO_CONTINUED"])
        assert len(req) == 3
        compact_prompt(req[1])
        assert "marker_alpha" in values(req[1]) and constraint in values(req[1])
        assert summary in values(req[2]) and "REPO_RULE_SENTINEL" in values(req[2])
        auto_events = [json.loads(line) for line in out.splitlines()]
        assert any(e["kind"] == "upstream.context_compacted" for e in auto_events)
        assert auto_events[-1]["data"]["message"] == "AUTO_CONTINUED"
        assert auto_events[-1]["data"]["tool_calls"] == 1
        _, req = self.invoke("resume", "last", "Continue the automatic checkpoint.", "--format", "json",
                             steps=["AUTOMATIC_RESTART"])
        assert len(req) == 1 and summary in values(req[0])

        out, req = self.invoke("chat", stdin="Remember ledger boundaries.\n/compact\nContinue.\n/exit\n",
                               steps=["CHAT_ORIGINAL", "CHAT_CHECKPOINT", "CHAT_RESUMED"])
        assert "Conversation compacted." in out and "CHAT_RESUMED" in out
        compact_prompt(req[1])
        assert "CHAT_CHECKPOINT" in values(req[2]) and "CHAT_ORIGINAL" not in values(req[2])
        _, req = self.invoke("chat", stdin="/compact\n", expect=1)
        assert not req

    def plan(self):
        self.config("exec=true\npatch=true","workspace_write")
        out, req = self.invoke("plan","plan with read only","--format","json",steps=[
            ("update_plan",{"plan":[{"step":"inspect the files","status":"in_progress"}]}),
            ("exec_command",{"cmd":"echo forbidden > plan-marker"}),"PLAN_ANSWER"])
        names = protocol.tool_names(req[0]["tools"])
        assert "update_plan" in names and not {"exec_command","apply_patch","run_command"}.intersection(names), names
        assert not (self.workspace / "plan-marker").exists() and json.loads(out)["status"]=="completed"
        assert "unsupported" in json.dumps(req[-1]["input"]).lower() or "unknown" in json.dumps(req[-1]["input"]).lower() or "not found" in json.dumps(req[-1]["input"]).lower()

    def review(self):
        self.config()
        file = self.workspace / "calc.py"
        file.write_text("marker_alpha = 42\n",encoding="utf-8")
        (self.workspace/".gitattributes").write_text("calc.py filter=fixture\n",encoding="utf-8")
        self.git("config","filter.fixture.clean","echo called > filter-ran; cat")
        self.git("config","filter.fixture.required","true")
        out,req=self.invoke("review","--format","json",steps=["REVIEW_ANSWER"])
        payload=json.dumps(req[0]["input"])
        assert "-marker_alpha = 41" in payload and "+marker_alpha = 42" in payload
        assert json.loads(out)["message"]=="REVIEW_ANSWER"
        assert "apply_patch" not in protocol.tool_names(req[0]["tools"])
        assert not (self.workspace/"filter-ran").exists()

    def attachments(self):
        self.config()
        # The loopback fixture accepts inline images. Its test alias is not a
        # capability declaration in the pinned upstream model catalog.
        cfg=self.home/"config.toml"
        cfg.write_text(cfg.read_text(encoding="utf8").replace("[provider]","[provider]\nimages=true"),encoding="utf8")
        out,req=self.invoke("exec","-","--image","pixel.png","--output-schema","schema.json","--format","json",stdin="STDIN_SENTINEL",steps=['{"ok":true}'])
        assert json.loads(json.loads(out)["message"])=={"ok":True} and req[0]["text"]["format"]["schema"]["required"]==["ok"]
        assert "data:image/" in json.dumps(req[0]["input"]) and "STDIN_SENTINEL" in json.dumps(req[0]["input"])
        session=json.loads(out)["thread_id"]
        again,continued=self.invoke("resume",session,"check previous image","--format","json",steps=["Image reference checked"])
        assert json.loads(again)["status"]=="completed" and "data:image/" in json.dumps(continued[0]["input"])
        newer,_=self.invoke("exec","start without images","--format","json",steps=["No images so far"])
        later=json.loads(newer)["thread_id"]
        self.invoke("resume",later,"look at this","--image","pixel.png","--format","json",steps=["Image loaded"])
        before=next(self.home.rglob("rollout-*"+later+".jsonl")).read_bytes()
        text=cfg.read_text(encoding="utf8")
        cfg.write_text(text.replace("images=true","images=false"),encoding="utf8")
        for op in ("fork","resume","compact"):
            words=[] if op=="compact" else ["check"]
            blocked,empty=self.invoke(op,later,*words,"--format","json",expect=1)
            assert not empty and json.loads(blocked)["error"]["code"]=="image_capability",blocked
        assert next(self.home.rglob("rollout-*"+later+".jsonl")).read_bytes()==before
        ok,frames=self.invoke("fork",later,"--after","1","branch before image","--format","json",steps=["Safe text branch"])
        assert "data:image/" not in json.dumps(frames) and json.loads(ok)["thread_id"]!=later
        cfg.write_text(text,encoding="utf8")
        self.invoke("compact",later,"--format","json",steps=["The picture has been described already"])
        cfg.write_text(text.replace("images=true","images=false"),encoding="utf8")
        # The retained effective history, not the age of the original
        # transcript, determines whether a text-only route can continue.
        compacted=next(self.home.rglob("rollout-*"+later+".jsonl"))
        preserved=next(json.loads(v)["payload"].get("replacement_history") for v in compacted.read_text("utf8").splitlines() if json.loads(v)["type"]=="compacted")
        if "input_image" not in json.dumps(preserved):
            _,frames=self.invoke("resume",later,"read the summary","--format","json",steps=["Summary loaded"])
            assert "data:image/" not in json.dumps(frames)
        else:
            msg,frames=self.invoke("resume",later,"read the summary","--format","json",expect=1)
            assert not frames and json.loads(msg)["error"]["code"]=="image_capability"
        cfg.write_text(text,encoding="utf8")
        out,_=self.invoke("exec","malformed output","--output-schema","schema.json","--format","json",steps=['{"ok":"incorrect type"}'],expect=1)
        assert json.loads(out)["error"]["code"]=="invalid_structured_output"
        (self.workspace/"corrupt.png").write_bytes(b"invalid image")
        out,req=self.invoke("exec","check image","--image","corrupt.png","--format","json",expect=1)
        assert not req and json.loads(out)["error"]["code"]=="invalid_image"

    def providers(self):
        server=ThreadingHTTPServer(("127.0.0.1",0),CompatibleEndpoint)
        threading.Thread(target=server.serve_forever,daemon=True).start()
        os.environ["CODEAGENT_OFFLINE_FIXTURE"]="offline-fixture"
        try:
            for wire in ("chat_completions","anthropic_messages"):
                self.config()
                path=self.home/"config.toml"
                cfg=path.read_text(encoding="utf-8").replace(f":{self.port}/v1",f":{server.server_port}/v1")
                path.write_text(cfg.replace("[provider]",f'[provider]\nprotocol="{wire}"\napi_key_env="CODEAGENT_OFFLINE_FIXTURE"'),encoding="utf-8")
                for invalid in (False,True):
                    server.records=[]
                    server.invalid=invalid
                    out,_=self.invoke("exec","read the calculation","--format","json",expect=int(invalid))
                    result=json.loads(out)
                    write(self.evidence/f"{wire}-{'invalid' if invalid else 'tool-loop'}.json",server.records)
                    assert all(r["authorized"] for r in server.records)
                    if invalid:
                        assert result["tool_calls"]==0 and result["status"]=="failed" and len(server.records)==1
                    else:
                        assert result["tool_calls"]==1 and result["message"]=="PROVIDER_DONE" and len(server.records)==2, result
                        second=server.records[1]["body"]
                        assert "marker_alpha" in str(second["messages"]) and "call_local" in str(second["messages"])
                        assert "REPO_RULE_SENTINEL" in str(second) and "offline-fixture" not in str(second)
                        session = result["thread_id"]
                        out, _ = self.invoke("compact", session, "--format", "json")
                        assert json.loads(out)["status"] == "completed" and len(server.records) == 3
                        assert not server.records[2]["body"].get("tools")
                        assert "CONTEXT CHECKPOINT COMPACTION" in str(server.records[2]["body"]["messages"][-1])
                        self.invoke("resume", session, "Use the handoff.", "--format", "json")
                        assert len(server.records) == 4
                        assert "COMPATIBLE_CHECKPOINT" in str(server.records[3]["body"]["messages"])
                        write(self.evidence / f"{wire}-compaction.json", server.records[2:])
                    assert all(r["path"]==("/v1/messages" if wire=="anthropic_messages" else "/v1/chat/completions") for r in server.records)
        finally:
            server.shutdown()
            server.server_close()
            os.environ.pop("CODEAGENT_OFFLINE_FIXTURE",None)

    def container(self):
        self.config("exec=true","workspace_write",docker=True)
        configured=json.loads(self.invoke("doctor")[0])["sandbox"]
        assert configured["probe_passed"] is None and configured["probe_kind"]=="none" and configured["image_id"] is None
        probe=json.loads(self.invoke("doctor","--sandbox-check")[0])["sandbox"]
        assert probe["image_id"].startswith("sha256:") and probe["probe_kind"]=="local_image_only" and probe["probe_passed"] is None
        assert probe["observed"]==["workspace_path","local_image_digest"] and probe["revision"]==configured["revision"]
        scope=probe["policy"]
        assert scope["limits"]=={"pids":96,"cpus":2,"memory_mib":512,"uid":65534}
        assert scope["network"]=="none" and scope["processes"]=="container_pid" and scope["workspace"]=="workspace_write"
        assert scope["command_permitted_by_config"] and not scope["job_object_is_sandbox"] and not self.model.steps
        self.config("exec=true\nsearch=false","workspace_write",docker=True)
        assert not json.loads(self.invoke("doctor")[0])["sandbox"]["policy"]["command_permitted_by_config"]
        assert "policy_denied" in self.invoke("runner","docker","echo unexpected",expect=1)[0]
        self.config("exec=true","workspace_write",docker=True)
        out,req=self.invoke("exec","exercise container","--format","json",steps=[("run_command",{"command":"id -u; ls /sys/class/net; printf isolated > container-result; test ! -e /var/run/docker.sock; test ! -e /codeagent-outside; grep NoNewPrivs /proc/self/status; grep CapEff /proc/self/status"}),"CONTAINER_ANSWER"])
        assert json.loads(out)["tool_calls"]==1
        assert (self.workspace/"container-result").read_text()=="isolated"
        names=protocol.tool_names(req[0]["tools"])
        assert "run_command" in names and "exec_command" not in names and "apply_patch" not in names
        value=protocol.text_output([i for i in req[1]["input"] if i.get("type")=="function_call_output"][-1]["output"])
        details=json.loads(value)
        assert details["exit_code"]==0 and "65534\nlo\n" in details["stdout"] and "0000000000000000" in details["stdout"]
        self.config("exec=true","read_only",docker=True)
        _,req=self.invoke("exec","read only container","--format","json",steps=[("run_command",{"command":"touch forbidden-docker-write"}),"DONE"])
        assert not (self.workspace/"forbidden-docker-write").exists()
        assert "Read-only file system" in json.dumps(req[-1]["input"])
        self.config("exec=true","workspace_write",docker=True)
        out,_=self.invoke("exec","bounded execution","--timeout-secs","3","--format","json",steps=[
            ("run_command",{"command":"touch timeout-started; sleep 20; touch timeout-finished"})],expect=4)
        assert json.loads(out)["status"]=="budget_exceeded" and (self.workspace/"timeout-started").exists() and not (self.workspace/"timeout-finished").exists()
        live=subprocess.check_output(["docker","ps","--filter","name=codeagent-","--format","{{.ID}}"],text=True).split()
        for container_id in live:
            mounts=json.loads(subprocess.check_output(["docker","inspect","--format","{{json .Mounts}}",container_id],text=True))
            assert all(self.evidence.name not in mount["Source"] for mount in mounts)
        self.config("exec=true","workspace_write",strict=True,docker=True)
        self.invoke("exec","ask first","--format","json",steps=[("run_command",{"command":"touch unapproved"})],expect=3)
        assert not (self.workspace/"unapproved").exists()

    def mcp(self):
        self.config(policy="workspace_write",mcp=True)
        out, req = self.invoke("exec","use the approved MCP tool","--format","json",steps=[("mcp__fixture__echo",{"text":"MCP_SENTINEL"}),"MCP_ANSWER"])
        names=protocol.tool_names(req[0].get("tools",[]))
        assert any("echo" in n for n in names) and not any("forbidden" in n for n in names), names
        assert "MCP_TOOL_RESULT" in json.dumps(req[1]["input"]) and json.loads(out)["tool_calls"]==1
        log=(self.evidence/"mcp.jsonl").read_text(encoding="utf-8")
        assert "tools/list" in log and "tools/call" in log
        self.config(policy="workspace_write",strict=True,mcp=True)
        out,_=self.invoke("exec","MCP approval","--format","json",steps=[("mcp__fixture__echo",{"text":"MUST_NOT_EXECUTE"})],expect=3)
        assert json.loads(out)["status"]=="approval_required" and "MUST_NOT_EXECUTE" not in (self.evidence/"mcp.jsonl").read_text(encoding="utf-8")

    def extensions(self):
        self.config("plugins=true\nhooks=true","workspace_write")
        root=self.home/"plugins"/"example"
        (root/".claude-plugin").mkdir(parents=True)
        write(root/".claude-plugin"/"plugin.json",{"name":"example","version":"1.0.0","description":"Local fixture skill pack"})
        skill=root/"skills"/"outline"
        skill.mkdir(parents=True)
        (skill/"SKILL.md").write_text("---\nname: outline\ndescription: Plugin skill.\n---\nPACK_SENTINEL",encoding="utf-8")
        log=self.evidence/"hooks.jsonl"
        path=self.home/"config.toml"
        original=path.read_text(encoding="utf-8")
        program="import json,sys; r=json.load(sys.stdin); f=open(sys.argv[1],'a',encoding='utf-8'); print(json.dumps(r),file=f); f.close()"
        def hook(event, script):
            return f'[[hooks.{event}]]\ncommand={json.dumps(sys.executable)}\nargs={json.dumps(["-c",script,str(log)])}\n'
        path.write_text(original+hook("before_turn",program)+hook("after_turn",program),encoding="utf-8")
        assert "example" in json.loads(self.invoke("plugins")[0])
        assert "PACK_SENTINEL" in self.invoke("skills","show","example:outline")[0]
        out,req=self.invoke("exec","use plugin","--skill","example:outline","--format","json",steps=["HOOK_DONE"])
        assert "PACK_SENTINEL" in str(req[0]["input"])
        events=[json.loads(s) for s in log.read_text(encoding="utf-8").splitlines()]
        assert [e["event"] for e in events]==["before_turn","after_turn"] and events[0]["thread_id"]==json.loads(out)["thread_id"]
        path.write_text(original+hook("before_turn","import sys; sys.stdin.read(); sys.exit(2)"),encoding="utf-8")
        out,req=self.invoke("exec","stop before model","--format","json",expect=1)
        assert not req and "hook" in str(json.loads(out)["error"])

    def editor(self):
        self.config()
        binary=shutil.which("code")
        assert binary, "install VS Code to run the editor host test"
        ext=Path(__file__).resolve().parents[1]/"editors"/"vscode"
        userdir=self.evidence/"vscode-user"
        (userdir/"User").mkdir(parents=True)
        write(userdir/"User"/"settings.json",{"codeagent.executable":str(self.binary),"security.workspace.trust.enabled":False,"telemetry.telemetryLevel":"off","update.mode":"none","extensions.autoCheckUpdates":False})
        self.model.steps=["EDITOR_REVIEW_RESULT","EDITOR_DIAG_RESULT"]
        env={**os.environ,"CODEAGENT_HOME":str(self.home)}
        # VS Code's Windows launcher drops empty environment values. The fixture
        # uses local Git objects and needs no inherited per-process Git options.
        for key in list(env):
            if key=="GIT_CONFIG_COUNT" or key.startswith(("GIT_CONFIG_KEY_","GIT_CONFIG_VALUE_")):
                del env[key]
        cli=[binary]
        run=subprocess.run([*cli,"--wait","--user-data-dir",str(userdir),"--extensions-dir",str(self.evidence/"editor-extensions"),"--disable-extensions","--disable-updates","--disable-telemetry","--skip-welcome","--skip-release-notes","--disable-gpu","--extensionDevelopmentPath="+str(ext),"--extensionTestsPath="+str(ext/"acceptance.cjs"),str(self.workspace)],env=env,capture_output=True,timeout=90)
        (self.evidence/"editor.log").write_bytes(run.stdout+run.stderr)
        deadline=time.monotonic()+25
        while not (self.evidence/"editor-result.json").exists() and time.monotonic()<deadline and run.returncode==0:
            time.sleep(.2)
        assert run.returncode==0 and not self.model.steps, (run.returncode,(run.stdout+run.stderr)[-1600:])
        result=json.loads((self.evidence/"editor-result.json").read_text(encoding="utf-8"))
        assert result["result"]=="EDITOR_REVIEW_RESULT" and result["diagnostics"]=="EDITOR_DIAG_RESULT" and result["diff"]
        request=str(self.model.requests[-1])
        assert "EDITOR_DIAGNOSTIC" in request and "二行🔎" in request and "开头" not in request and "结尾" not in request

    def web(self):
        routes=[]
        class Docs(BaseHTTPRequestHandler):
            def do_GET(handler):
                request=urlsplit(handler.path)
                routes.append({"path":request.path,"query":parse_qs(request.query),"auth":handler.headers.get("Authorization") is not None})
                if request.path=="/escape":
                    handler.send_response(302)
                    handler.send_header("Location","http://127.0.0.1:1/private")
                    handler.end_headers()
                    return
                if request.path=="/search":
                    body=json.dumps({"results":[{"url":origin+"/guide","title":"Fixture guide","content":"local reference"}]}).encode()
                    mime="application/json"
                else:
                    body=b"WEB_DOC_SENTINEL"
                    mime="text/markdown; charset=utf-8"
                handler.send_response(200)
                handler.send_header("Content-Type",mime)
                handler.send_header("Content-Length",str(len(body)))
                handler.end_headers()
                handler.wfile.write(body)
        server=ThreadingHTTPServer(("127.0.0.1",0),Docs)
        origin=f"http://127.0.0.1:{server.server_port}"
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            self.config("web=true")
            path=self.home/"config.toml"
            with path.open("a",encoding="utf-8") as f:
                f.write(f'[web]\nsearch_url="{origin}/search"\nallowed_origins=["{origin}"]\n')
            out,req=self.invoke("exec","find the local guide","--format","json",steps=[
                ("web_search",{"query":"local guide"}),("web_fetch",{"url":origin+"/guide"}),("web_fetch",{"url":origin+"/escape"}),"WEB_DONE"])
            write(self.evidence/"web-requests.json",routes)
            replies=[protocol.text_output(i["output"]) for i in req[-1]["input"] if i.get("type")=="function_call_output"]
            assert json.loads(out)["tool_calls"]==3 and "web_search" in protocol.tool_names(req[0]["tools"])
            assert json.loads(replies[0])["results"][0]["url"]==origin+"/guide"
            assert json.loads(replies[1])["content"]=="WEB_DOC_SENTINEL" and "web_origin_denied" in replies[2]
            assert routes[0]["query"]=={"q":["local guide"],"format":["json"]} and not any(r["auth"] for r in routes)
            assert len(routes)==3
            path.write_text(path.read_text(encoding="utf-8").replace("network=true","network=false"),encoding="utf-8")
            _,req=self.invoke("exec","offline tools","--format","json",steps=["OFFLINE"])
            assert not {"web_search","web_fetch"}.intersection(protocol.tool_names(req[0]["tools"]))
        finally:
            server.shutdown()
            server.server_close()

    def delegation(self):
        self.config("subagents=true\nexec=true\npatch=true","workspace_write")
        out,req=self.invoke("exec","PARENT_PRIVATE_SENTINEL","--format","json",steps=[("delegate_tasks",{"tasks":["inspect A please","inspect B please"]}),"worker report 1","worker report 2","parent summary"])
        assert json.loads(out)["message"]=="parent summary" and len(req)==4
        for child in req[1:3]:
            payload=json.dumps(child["input"])
            names=protocol.tool_names(child["tools"])
            assert "PARENT_PRIVATE_SENTINEL" not in payload and "inspect " in payload
            assert "read_file" in names and not set(names).intersection({"exec_command","apply_patch","delegate_tasks"})
        output=next(i for i in req[-1]["input"] if i["type"]=="function_call_output")
        reports=json.loads(protocol.text_output(output["output"]))["tasks"]
        assert len({r["thread_id"] for r in reports})==2 and all(r["status"]=="completed" for r in reports)
        assert {r["message"] for r in reports}=={"worker report 1","worker report 2"}

    def memory(self):
        self.config("memory=true")
        self.invoke("memory","set","convention","MEMORY_SENTINEL")
        assert json.loads(self.invoke("memory","list")[0])=={"convention":"MEMORY_SENTINEL"}
        out,req=self.invoke("exec","recall project policy","--format","json",steps=[("recall_memory",{"query":"convention"}),"RECALLED"])
        assert json.loads(out)["tool_calls"]==1 and "MEMORY_SENTINEL" in str(req[1]["input"])
        assert "MEMORY_SENTINEL" not in str(req[0]["input"])
        assert "remember_memory" not in protocol.tool_names(req[0]["tools"])
        original=self.workspace
        try:
            self.workspace=self.evidence/"different-project"
            self.workspace.mkdir()
            assert json.loads(self.invoke("memory","list")[0])=={}
        finally:
            self.workspace=original
        self.invoke("memory","forget","convention")
        assert json.loads(self.invoke("memory","list")[0])=={}

    def auto_memory(self):
        self.config("memory=true\nauto_memory=true", "workspace_write")
        note = {"key": "testing", "value": "LEDGER_TESTS_FIRST"}
        out, req = self.invoke("exec", "Remember the testing convention.", "--format", "json",
                               steps=[("remember_memory", note), "SAVED"])
        assert json.loads(out)["tool_calls"] == 1
        assert json.loads(self.invoke("memory", "list")[0]) == {"testing": note["value"]}
        _, req = self.invoke("exec", "Start a separate task.", "--format", "json", steps=["LOADED"])
        assert note["value"] in str(req[0]["input"]) and len(req) == 1
        # The first request includes a bounded preview, while full notes remain available on demand.
        long_value = "履约" * 500 + "END_OF_LONG_NOTE"
        self.invoke("memory", "set", "large", long_value)
        _, req = self.invoke("exec", "Look up the long note.", steps=[("recall_memory", {"query": "large"}), "OK"])
        assert "END_OF_LONG_NOTE" not in str(req[0]["input"]) and "END_OF_LONG_NOTE" in str(req[1]["input"])
        self.invoke("memory", "forget", "large")
        replacement = {"key": "testing", "value": "LEDGER_TESTS_UPDATED"}
        _, req = self.invoke("exec", "Update the convention.", steps=[
            ("remember_memory", replacement),
            ("remember_memory", dict(replacement, previous_value=note["value"])), "UPDATED"])
        assert "memory_conflict" in str(req[1]["input"])
        assert json.loads(self.invoke("memory", "list")[0]) == {"testing": replacement["value"]}
        self.config("memory=true\nauto_memory=true", "workspace_write", strict=True)
        out, _ = self.invoke("exec", "Remember another note.", "--format", "json",
                             steps=[("remember_memory", {"key":"unapproved","value":"blocked"})], expect=3)
        assert json.loads(out)["status"] == "approval_required"
        assert "unapproved" not in json.loads(self.invoke("memory", "list")[0])
        self.config("memory=true\nauto_memory=true", "workspace_write")
        for mode in ("plan", "investigate"):
            _, req = self.invoke(mode, "Read the convention.", steps=["READ_ONLY"])
            assert replacement["value"] in str(req[0]["input"])
            assert "remember_memory" not in protocol.tool_names(req[0]["tools"])
        project = self.workspace
        try:
            self.workspace = self.evidence / "auto-memory-other-project"
            self.workspace.mkdir()
            _, req = self.invoke("exec", "Independent project.", steps=["SEPARATE"])
            assert replacement["value"] not in str(req[0]["input"])
        finally:
            self.workspace = project
        self.config("memory=true\nauto_memory=false", "workspace_write")
        _, req = self.invoke("exec", "Manual memory mode.", steps=["MANUAL_ONLY"])
        assert replacement["value"] not in str(req[0]["input"])
        assert "remember_memory" not in protocol.tool_names(req[0]["tools"])
        self.config("memory=false\nauto_memory=true", "workspace_write")
        _, req = self.invoke("exec", "Memory disabled.", steps=["DISABLED"])
        assert not {"recall_memory", "remember_memory"}.intersection(protocol.tool_names(req[0]["tools"]))
        assert replacement["value"] not in str(req[0]["input"])


def mcp_fixture(path):
    for line in sys.stdin:
        request=json.loads(line)
        method=request.get("method")
        with open(path,"a",encoding="utf-8") as stream:
            stream.write(json.dumps({"method":method,"params":request.get("params")})+"\n")
        if "id" not in request: continue
        if method=="initialize":
            result={"protocolVersion":request["params"]["protocolVersion"],"capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}
        elif method=="tools/list":
            result={"tools":[{"name":name,"description":"local echo","inputSchema":{"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}} for name in ("echo","forbidden")]}
        elif method=="tools/call":
            result={"content":[{"type":"text","text":"MCP_TOOL_RESULT "+request["params"]["arguments"]["text"]}]}
        else: result={}
        print(json.dumps({"jsonrpc":"2.0","id":request["id"],"result":result}),flush=True)


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,default=Path("target/debug/codeagent.exe" if os.name=="nt" else "target/debug/codeagent"))
    parser.add_argument("--evidence",type=Path)
    parser.add_argument("--image",default="alpine:latest")
    parser.add_argument("--mcp-fixture")
    parser.add_argument("--only",nargs="+")
    args=parser.parse_args()
    if args.mcp_fixture: return mcp_fixture(args.mcp_fixture)
    evidence=args.evidence.resolve() if args.evidence else Path(tempfile.mkdtemp(prefix="codeagent-mainstream-"))
    evidence.mkdir(parents=True,exist_ok=True)
    if any(evidence.iterdir()):parser.error("choose a new evidence directory")
    suite=Suite(args.binary.resolve(strict=True),evidence,args.image)
    try:
        for name in args.only or ("tools","sessions","plan","review","attachments","container","mcp","providers","delegation","memory","auto_memory","compaction","extensions","editor","web"):
            suite.case(name,getattr(suite,name))
    finally:
        suite.server.shutdown()
        suite.server.server_close()
    print(evidence)
    return int(any(case["status"]!="passed" for case in suite.results))


if __name__=="__main__":
    raise SystemExit(main())

