"""Directory scope, skill provenance, policy and bounded structured output."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)


def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,evidence,"")
    root=s.workspace
    passed=[]
    def ok(title):
        passed.append(title)
        base.write(evidence/"context.json",{"cases":passed,"real_model_calls":0,"sha256":hashlib.sha256(binary.read_bytes()).hexdigest()})
        print("PASS",title,flush=True)
    def test(path,text):
        p=root/path
        p.parent.mkdir(parents=True,exist_ok=True)
        p.write_text(text,encoding="utf-8",newline="\n")
        return p
    def run(*args,steps=("RESULT",),expect=0):
        text,req=s.invoke("exec","Check the selected code","--format","json",*args,steps=steps,expect=expect)
        return json.loads(text),req
    try:
        test("src/AGENTS.md","SKIPPED_RULE")
        test("src/AGENTS.override.md","OVERRIDE_RULE")
        test("src/api/CLAUDE.md","DOMAIN_RULE")
        test("src/db/AGENTS.md","NOT_SELECTED")
        test("src/api/a.py","print('ok')\n")
        test(".cursor/rules/narrow.mdc","---\nglobs: ['src/**/*.py']\n---\nNARROW_RULE")
        test(".cursor/rules/never.mdc","---\nglobs: '**/*.rs'\n---\nRUST_ONLY_RULE")
        keys=["COPILOT_RULE_SENTINEL","CURSOR_RULE_SENTINEL","NARROW_RULE","REPO_RULE_SENTINEL","OVERRIDE_RULE","DOMAIN_RULE"]
        file=["--file","src/api/a.py"]
        rules=json.loads(s.invoke("rules",*file)[0])
        assert [r["text"] for r in rules]==keys,rules
        assert all(r["priority"]==i and hashlib.sha256(Path(r["path"]).read_bytes()).hexdigest()==r["sha256"] for i,r in enumerate(rules))
        r,req=run(*file)
        raw=json.dumps(req)
        assert all(k in raw for k in keys) and not any(k in raw for k in ["NOT_SELECTED","RUST_ONLY_RULE","SKIPPED_RULE","EXCLUDED_RULE_SENTINEL"])
        events=json.loads(s.invoke("trace",r["thread_id"])[0])["events"]
        assert [v["sha256"] for v in events[0]["data"]["sources"]]==[v["sha256"] for v in rules]
        ok("deterministic scoped rules, override precedence, selective globs and file hashes")
        s.config("cursor_rules=false\ncopilot_rules=false\nclaude_rules=false")
        rules=json.loads(s.invoke("rules",*file)[0])
        assert [r["text"] for r in rules]==["REPO_RULE_SENTINEL","OVERRIDE_RULE"]
        s.config()
        ok("independent compatibility switches")
        skill=next(root.rglob("outline/SKILL.md"))
        test(skill.parent.relative_to(root)/"references/guide.md","DETAIL_ONLY")
        _,req=run(steps=[("read_skill_resource",{"name":"outline","path":"references/guide.md"}),("read_skill_resource",{"name":"outline","path":"../../calc.py"}),"OK"])
        assert "DETAIL_ONLY" not in str(req[0]) and "DETAIL_ONLY" in str(req[1]) and "path_denied" in str(req[-1])
        r,req=run("--skill","outline")
        event=json.loads(s.invoke("trace",r["thread_id"])[0])["events"][0]
        assert event["data"]["selected_skills"][0]["sha256"]==hashlib.sha256(skill.read_bytes()).hexdigest()
        r,req=run("--skill","missing",steps=[],expect=1)
        assert not req and "skill_not_found" in str(r)
        ok("explicit skill identity, on-demand resource delivery, blocked traversal and missing skill")
        fmt={"type":"object","required":["tags"],"additionalProperties":False,"properties":{"tags":{"type":"array","uniqueItems":True,"minItems":1,"maxItems":2,"items":{"type":"string","pattern":"^ok","maxLength":4}}}}
        test("result-schema.json",json.dumps(fmt))
        opts=["--output-schema","result-schema.json"]
        run(*opts,steps=['{"tags":["ok_1"]}'])
        for answer in ['{"tags":[]}','{"tags":["ok","ok"]}','{"tags":["invalid"]}']:
            r,_=run(*opts,steps=[answer],expect=1)
            assert r["error"]["code"]=="invalid_structured_output"
        fmt["properties"]["tags"]["items"]["pattern"]="["
        test("result-schema.json",json.dumps(fmt))
        r,req=run(*opts,steps=[],expect=1)
        assert not req and "invalid_output_schema" in str(r)
        ok("array bounds, uniqueness and local pattern rejection before and after calls")
        s.config("patch=true","workspace_write")
        def outputs(req):
            return [base.protocol.text_output(i["output"]) for i in req["input"] if i.get("type")=="function_call_output"]
        def trace(res):
            return json.loads(s.invoke("trace",res["thread_id"])[0])["events"]
        def tool(name,**args):return name,args
        def insert(path,txt="demo"):return tool("edit_file",operation="create",path=path,text=txt)
        nested=tool("read_file",path="src/api/a.py")
        change=tool("edit_file",path="src/api/a.py",operation="splice",old_text="ok",text="ready")
        r,req=run(steps=[nested,change,"DONE"])
        assert "DOMAIN_RULE" not in str(req[0]) and "ready" in (root/"src/api/a.py").read_text()
        sources=json.loads(outputs(req[1])[-1])["applicable_rules"]["sources"]
        assert [v["text"] for v in sources]==["NARROW_RULE","OVERRIDE_RULE","DOMAIN_RULE"],sources
        assert all(not Path(v["path"]).is_absolute() and not Path(v["scope"]).is_absolute() for v in sources)
        scoped=[e["data"] for e in trace(r) if e["kind"]=="context.scoped"]
        assert len(scoped)==1 and scoped[0]["action"]=="included" and [v["sha256"] for v in scoped[0]["sources"]]==[v["sha256"] for v in sources]
        assert "DOMAIN_RULE" not in str(scoped)
        ok("unattached read loads just the scoped project rules before edit and records source hashes")
        def before_second(request,rid):
            assert not (root/"src/db/new.py").exists() and "NOT_SELECTED" in str(request)
            fc={"type":"function_call","name":"edit_file","call_id":rid,"arguments":json.dumps(insert("src/db/new.py")[1])}
            return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),
                base.protocol.event("response.output_item.done",item=fc),base.protocol.completed(rid)])
        r,req=run(steps=[insert("src/db/new.py"),before_second,"done"])
        assert "rules_required" in str(req[1]) and "DOMAIN_RULE" not in str(req[-1])
        assert (root/"src/db/new.py").read_bytes()==b"demo" and r["tool_calls"]==2
        assert [e["data"]["action"] for e in trace(r) if e["kind"]=="context.scoped"]==["retry_edit"]
        ok("unseen directory and glob rules require a new model response before create")
        batch=tool("edit_files",edits=[insert("never.txt")[1],
              {"operation":"rename","path":"src/db/new.py","destination":"src/api/moved.py","expected_sha256":hashlib.sha256(b"demo").hexdigest()}])
        r,req=run(steps=[batch,"stop"])
        assert "rules_required" in str(req[-1]) and "NOT_SELECTED" in str(req[-1]) and "DOMAIN_RULE" in str(req[-1])
        assert (root/"src/db/new.py").exists() and not (root/"never.txt").exists() and not (root/"src/api/moved.py").exists()
        ok("batch and rename destination checked without partially writing another file")
        r,req=run("--require-change","src/api/created.py",steps=[insert("src/api/created.py"),"done"])
        assert "DOMAIN_RULE" in str(req[0]) and r["verification"]["status"]=="passed"
        ok("explicit change target includes applicable rules before first inference, even for new paths")
        def dual(request,rid):
            items=[{"type":"function_call","name":t,"call_id":rid+str(n),"arguments":json.dumps(a)} for n,(t,a) in enumerate([nested,insert("src/api/never.py")])]
            return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),
              *(base.protocol.event("response.output_item.done",item=i) for i in items),base.protocol.completed(rid)])
        r,req=run(steps=[dual,"done"])
        assert "rules_required" in str(req[-1]) and not (root/"src/api/never.py").exists()
        ok("parallel calls from one response cannot acknowledge each other's rules")
        original="".join(f"{i:03} 需要确认📢" + ("a中\\"*36)+"\n" for i in range(105))
        test("large.txt",original)
        r,req=run("--file","large.txt",steps=[tool("read_file",path="large.txt",limit=105),"done"])
        received=[]
        for item in req[0]["input"]:
            for part in item.get("content",[]):
                if not isinstance(part,dict):continue
                v=part.get("text","")
                if v.startswith("<external_file large.txt "):
                    marker,value=v.split(">",1)
                    received.append(value.removesuffix("</"+marker[1:]+">"))
        assert "".join(received)==original and len(received)>3
        out=json.loads(outputs(req[-1])[-1])
        assert out["complete"] and "".join(v["text"]+"\n" for v in out["lines"])==original
        ok("multibyte, multiline and escaped file context reassembled byte-for-byte with valid full JSON read")
        read=("read_file",{"path":"calc.py"})
        edit=("edit_file",{"operation":"splice","path":"calc.py","expected_sha256":"last_read","old_text":"41","text":"42"})
        _,req=run(steps=[edit,"OK"])
        assert "no successful read_file" in str(req[-1]) and "41" in (root/"calc.py").read_text()
        r,req=run(steps=[read,edit,"OK"])
        assert "42" in (root/"calc.py").read_text()
        implicit=("edit_file",{"operation":"splice","path":"calc.py","old_text":"42","text":"53"})
        _,req=run(steps=[implicit,"OK"])
        assert "no successful read_file" in str(req[-1]) and "42" in (root/"calc.py").read_text()
        _,req=run(steps=[read,implicit,"OK"])
        assert "53" in (root/"calc.py").read_text()
        (root/"calc.py").write_text("x=41\ny=10\n",encoding="utf8")
        _,req=run(steps=[("read_file",{"path":"calc.py","limit":1}),implicit,"OK"])
        assert "no successful read_file" in str(req[-1])
        _,req=run("--only-tool","read_file",steps=[read,"OK"])
        assert set(base.protocol.tool_names(req[0]["tools"]))=={"read_file"}
        _,req=run("--no-tools",steps=["OK"])
        assert not base.protocol.tool_names(req[0].get("tools",[]))
        assert "Project instructions already loaded" in str(req[0])
        assert "Instructions from " + str(root) not in str(req[0])
        ok("tool-free conversation and rule paths independent of the host directory")
        ok("implicit versions require full turn-local reads and tool restrictions limit dispatch")
        cfg=s.home/"config.toml"
        original=cfg.read_text("utf8")
        cfg.write_text(original.replace("[provider]","[provider]\ncontext_window=16384\nconcise_instructions=true"),encoding="utf8")
        def external(request,rid):
            (root/"calc.py").write_bytes(b"someone_else=41\n")
            tool={"type":"function_call","name":edit[0],"call_id":rid,"arguments":json.dumps(edit[1])}
            return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),base.protocol.event("response.output_item.done",item=tool),base.protocol.completed(rid)])
        result,req=run(steps=[read,external,"OK"])
        assert "source hash changed" in str(req[-1]) and (root/"calc.py").read_bytes()==b"someone_else=41\n"
        assert "CodeAgent, a coding assistant" in str(req[0]),list(req[0])
        assert result["usage"]["model_context_window"]==15564,result.get("usage")
        ok("pinned current-turn read, concurrent writer protected, concise instructions and effective context window")
        cfg.write_text(original.replace("[provider]","[provider]\ncontext_window=8192\nauto_compact_token_limit=8100"),encoding="utf8")
        r,req=run(steps=[],expect=1)
        assert not req and "90%" in str(r)
        ok("invalid compaction window rejected before inference")
    finally:
        s.server.shutdown()
        s.server.server_close()


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    args=parser.parse_args()
    drive(args.binary.resolve(),args.evidence.resolve())
