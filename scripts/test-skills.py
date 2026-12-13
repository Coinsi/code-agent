"""Public CLI and UI tests for skill discovery, safe templates and complete plugin replay."""
import argparse,hashlib,importlib.util,json,os,subprocess,sys,time
from pathlib import Path

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
def drive(binary,evidence,browser,gui,examples):
    evidence.mkdir(parents=True,exist_ok=False)
    f=base.Suite(binary,evidence,"")
    report={"tests":[],"binary":hashlib.sha256(binary.read_bytes()).hexdigest(),"real_model_calls":0}
    f.config("plugins=true")
    def passed(test):
        report["tests"].append(test);base.write(evidence/"skills.json",report);print("PASS",test,flush=True)
    root=f.workspace
    def write(rel,body):
        p=root/rel
        p.parent.mkdir(parents=True,exist_ok=True)
        p.write_text(body,encoding="utf8",newline="\n")
        return p
    def skill(name,desc,extra="",body=None):
        return write(".agents/skills/"+name+"/SKILL.md","---\nname: "+name+"\ndescription: "+desc+"\n"+extra+"---\n"+(body or "BODY_"+name))
    def preview(text):
        return json.loads(f.invoke("skills","preview",text)[0])
    def run(text,*opts,steps=("complete",),err=None):
        out,req=f.invoke("exec",text,"--format","json",*opts,steps=[] if err else steps,expect=1 if err else 0)
        if err:assert err in out and not req,(out,len(req))
        else:assert req
        return json.loads(out),req
    def audit(result):
        return json.loads(f.invoke("trace",result["thread_id"])[0])["events"][0]["data"]
    try:
        skill("archive","生成变更记录，按日期整理发布的版本")
        skill("phases","Compile quarterly shipping statements")
        skill("background","summarize planning minutes","user-invocable: false\n")
        skill("billing","Generate monthly invoice templates","disable-model-invocation: true\n")
        skill("deploy","Create production manifests")
        write(".agents/skills/deploy/agents/openai.yaml","policy:\n  allow_implicit_invocation: false\n")
        write(".agents/skills/deploy/references/guide.md","KEEP_PRIVATE")
        write(".codeagent/commands/issue.md",r"""---
description: Format change ticket
arguments: [id, title]
argument-hint: "<id> <title>"
codeagent-required-arguments: 2
---
工单 $id · $title
INDEX $0 / $ARGUMENTS[1]
RAW $ARGUMENTS
KEEP \$id $HOME
STATIC !`echo never-run`
""")
        positive="请帮我生成变更记录"
        v=preview(positive)
        assert not v["selected"] and v["matches"][0]["name"]=="archive" and v["model_calls"]==0
        r,req=run(positive)
        assert not audit(r)["selected_skills"] and "BODY_archive" not in str(req)
        passed("automatic skill injection is opt-in independently of catalog discovery")
        f.config("auto_skills=true\nplugins=true")
        queries=[(positive,"archive"),("帮我生成变更记录，包含新版本","archive"),
         ("Compile quarterly shipping statements","phases"),("Shipping statement for the quarter",None),
         ("compile a shipping statement","phases"),("先不要生成变更记录",None),
         ("without quarterly shipping statements",None),("总结本周的讨论",None),
         ("Generate monthly invoice templates",None),("Create production manifests",None),
         ("summarize planning minutes","background"),("Format change ticket",None)]
        report["queries"]=[]
        for text,want in queries:
            v=preview(text)
            actual=[s["name"] for s in v["selected"]]
            assert actual==([want] if want else []),(text,v)
            r,req=run(text)
            assert [s["name"] for s in audit(r)["selected_skills"]]==actual
            assert v["activation"]==("automatic" if want else "catalog")
            for label in ("archive","phases","background","billing","deploy"):
                assert ("BODY_"+label in str(req))==(label==want),text
            report["queries"].append({"query":text,"expected":want,"actual":actual})
        passed("English and Chinese positive, close, unrelated, negated and manual-only requests with actual provider payloads")
        skill("conflict","Compile quarterly shipping statements")
        r,req=run("Compile quarterly shipping statements")
        a=audit(r)
        assert not a["selected_skills"] and len(a["skill_candidates"])>=2
        assert "BODY_phases" not in str(req) and "BODY_conflict" not in str(req)
        passed("ambiguous matches are suggested but withheld")
        prompt='/project:issue K-18 "发布 $id"'
        item=preview(prompt)
        assert not item["permission_change"]
        rendered=item["rendered"][0]
        for needle in ["工单 K-18 · 发布 $id","INDEX K-18 / 发布 $id",'RAW K-18 "发布 $id"',"KEEP $id $HOME","STATIC !`echo never-run`"]:
            assert needle in rendered["body"],rendered
        for mode,text,opts in [("slash",prompt,[]),("mention","$"+prompt[1:],[]),("explicit",prompt.split(" ",1)[1],["--skill","project:issue"])]:
            r,req=run(text,*opts)
            s=audit(r)["selected_skills"][0]
            assert s["mode"]==mode and s["name"]=="project:issue" and "arguments" not in s
            assert "K-18 · 发布 $id" in str(req)
            assert "run_program" not in base.protocol.tool_names(req[0]["tools"])
        for msg in ["/project:issue","/project:issue 2",'/project:issue 2 ""','/project:issue 2 "bad']:
            run(msg,err="skill_arguments")
        run("/background",err="skill_not_invocable")
        passed("namespaced slash, mention and explicit selection use one-pass templates without shell expansion, missing arguments fail before inference")
        r,req=run("check",steps=[("read_skill",{"name":"billing"}),("read_skill_resource",{"name":"deploy","path":"references/guide.md"}),"done"])
        assert "skill_not_found" in str(req[-1]) and "BODY_billing" not in str(req) and "KEEP_PRIVATE" not in str(req)
        assert "Create production manifests" not in str(req) and "Format change ticket" not in str(req)
        r,req=run("/deploy inspect",steps=[("read_skill_resource",{"name":"deploy","path":"references/guide.md"}),"done"])
        s=audit(r)["selected_skills"][0]
        assert s["config_sha256"] and "BODY_deploy" in str(req[0]) and "KEEP_PRIVATE" in str(req[-1])
        passed("both invocation policies enforced for descriptions, bodies and resources until explicit selection")
        def mutate(request,rid):
            write(".agents/skills/phases/agents/openai.yaml","policy: {allow_implicit_invocation: false}\n")
            fc={"type":"function_call","name":"read_skill","call_id":rid,"arguments":json.dumps({"name":"phases"})}
            return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),
                base.protocol.event("response.output_item.done",item=fc),base.protocol.completed(rid)])
        r,req=run("check",steps=[mutate,"done"])
        assert "skill_changed" in str(req[-1]) and "BODY_phases" not in str(req)
        passed("invocation policy changes invalidate stale catalog before a tool returns any body")
        r,req=run("/deploy", "--only-tool","read_file")
        assert "BODY_deploy" not in str(req) and not audit(r)["selected_skills"]
        policy=f.home/"policy.toml"
        policy.write_text('ask_tools=["read_skill"]',encoding="utf8")
        run("/billing",err="approval_required")
        r,req=run(positive)
        assert "BODY_archive" not in str(req)
        policy.write_text('deny_tools=["read_skill"]',encoding="utf8")
        r,req=run("/deploy")
        assert "BODY_deploy" not in str(req) and not audit(r)["selected_skills"] and not audit(r)["skill_candidates"]
        policy.write_text("",encoding="utf8")
        passed("per-turn allowlist, operator approval and deny policies prevent implicit payload delivery")
        if gui:
            before=len(f.model.requests)
            env={k:v for k,v in os.environ.items() if k not in ("OPENAI_API_KEY","ANTHROPIC_API_KEY","CODEAGENT_API_KEY")}
            env["NO_PROXY"]="localhost,127.0.0.1"
            p=subprocess.Popen([binary,"--home",f.home,"-C",f.workspace,"ui","--no-open"],stdout=subprocess.PIPE,env=env)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(Path(__file__).with_name("skills.cjs")),evidence,browser],input=url,capture_output=True,text=True,
                 encoding="utf8",errors="replace",timeout=130,env=env)
                if q.returncode:
                    import re
                    raise RuntimeError(re.sub(r"[a-f0-9]{64}","[private]",q.stderr[-1400:]))
                p.wait(30)
                assert len(f.model.requests)==before
                passed("desktop and phone skill preview, negative match and editable template without sending")
            finally:
                if p.poll() is None:p.terminate();p.wait()
        import tempfile
        report["plugins"]=[]
        for example in examples:
            with tempfile.TemporaryDirectory() as temp:
                t=base.Suite(binary,Path(temp),"")
                try:
                    t.config("plugins=true")
                    def cmd(*args):
                        proc=subprocess.run([binary,"--home",t.home,"-C",example,*args],capture_output=True,timeout=90)
                        assert proc.returncode==0,proc.stderr[-300:]
                        return json.loads(proc.stdout)
                    view=cmd("package","inspect",".")
                    name=view["name"]
                    cmd("package","install",name,".")
                    assert view["skills"] and not view["executes_install_scripts"]
                    for item in view["skills"]:
                        key=name+":"+Path(item).parent.name
                        p=example/item
                        sha=hashlib.sha256(p.read_bytes()).hexdigest()
                        out,req=t.invoke("exec","Use the supplied format","--skill",key,"--format","json",steps=["done"])
                        start=json.loads(t.invoke("trace",json.loads(out)["thread_id"])[0])["events"][0]["data"]
                        match=start["selected_skills"][0]
                        assert match["sha256"]==sha and match["name"]==key
                        source=p.read_text(encoding="utf-8")
                        pieces=[part.get("text","") for item in req[0]["input"] for part in item.get("content",[]) if isinstance(part,dict)]
                        received=[]
                        for part in pieces:
                            if not part.startswith("<external_selected skill "+key):continue
                            marker,content=part.split(">",1)
                            close="</"+marker[1:]+">"
                            assert content.endswith(close)
                            received.append(content[:-len(close)])
                        joined="".join(received).replace("\r\n","\n")
                        assert joined==source,(key,len(source),len(joined),len(received))
                        report["plugins"].append({"format":view["format"],"package_sha256":view["sha256"],"files":view["files"],
                            "name":key,"skill_sha256":sha,"provider_parts":len(received),"provider_chars":len(joined),"automatic":False})
                finally:
                    t.server.shutdown();t.server.server_close()
        if examples:
            passed("full local plugin snapshot, private staging, activation, provider delivery and payload identity")
    finally:f.server.shutdown();f.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    p.add_argument("--no-browser",action="store_true")
    p.add_argument("--example",type=Path,action="append",default=[])
    a=p.parse_args();drive(a.binary.resolve(),a.evidence.resolve(),a.browser,not a.no_browser,[x.resolve() for x in a.example])
