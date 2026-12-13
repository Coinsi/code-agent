"""End-to-end editor delegation on separate disposable Git branches, offline."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import threading

spec=importlib.util.spec_from_file_location("workers",Path(__file__).with_name("test-agents.py"))
workers=importlib.util.module_from_spec(spec)
spec.loader.exec_module(workers)
base=workers.base
respond=workers.respond

def drive(binary,evidence):
    evidence.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,evidence,"")
    s.git("config","user.name","Local Fixture")
    s.git("config","user.email","fixture@example.invalid")
    s.git("config","commit.gpgsign","false")
    s.git("add","-A")
    s.git("commit","-qm","fixture data")
    features="subagents=true\npatch=true\nexec=true\nworktree_workers=true"
    s.config(features,"workspace_write")
    tests=[]
    def passed(title,**detail):
        tests.append({"case":title,**detail})
        base.write(evidence/"worktrees.json",{"tests":tests,"real_model_calls":0,"sha256":hashlib.sha256(binary.read_bytes()).hexdigest()})
        print("PASS",title,flush=True)
    def tree(*args,reject=None):
        p=subprocess.run([str(binary),"--home",str(s.home),"-C",str(s.workspace),"worktree",*args],capture_output=True,timeout=40)
        if reject:
            assert p.returncode and reject in (p.stdout+p.stderr).decode(errors="replace"),(p.stdout,p.stderr)
        else:
            assert p.returncode==0,(p.stdout,p.stderr)
            return json.loads(p.stdout)
    def head(path):
        return subprocess.check_output(["git","-C",str(path),"rev-parse","HEAD"]).strip().decode()
    def start(fn,n):
        out,_=s.invoke("exec","PARENT_ONLY_PROBE","--format","json",steps=[fn]*n)
        return json.loads(out)
    try:
        origin=head(s.workspace)
        together=threading.Barrier(2,timeout=35)
        def launch(req,rid):
            names=workers.proto.tool_names(req.get("tools",[]))
            following=any(i["type"]=="function_call_output" for i in req["input"])
            if "delegate_tasks" in names:
                assert "delegate_edits" in names,names
                if not following:return respond(rid,("delegate_edits",{"tasks":["edit_alpha","edit_beta"]}))
                r=json.loads(workers.output(req))
                assert len(r["tasks"])==2 and all(i["status"]=="completed" for i in r["tasks"]),r
                return respond(rid,"both ready")
            assert "edit_file" in names and "edit_files" in names and not {"apply_patch","exec_command","shell","run_program","run_command","delegate_edits","remember_memory"}.intersection(names),names
            assert "PARENT_ONLY_PROBE" not in str(req)
            role="alpha" if "edit_alpha" in str(req) else "beta"
            if not following:
                together.wait()
                return respond(rid,("edit_file",{"operation":"create","path":"task.txt","text":role}))
            assert "task.txt" in workers.output(req),workers.output(req)
            return respond(rid,"wrote "+role)
        result=start(launch,6)
        assert result["message"]=="both ready" and result["team"]["tool_calls"]==3,result
        rows=tree("list")
        assert len(rows)==2 and len(set(x["name"] for x in rows))==2,rows
        by_text={}
        for row in rows:
            name=row["name"]
            d=Path(row["worktree"])
            assert not d.is_relative_to(s.workspace) and head(d)==origin
            value=(d/"task.txt").read_text()
            by_text[value]=name
            assert row["session"]["parent_thread_id"]==result["thread_id"] and row["session"]["status"]=="completed",row
            history=tree("history",name,row["session"]["thread_id"])
            assert "wrote "+value in str(history)
            assert "task.txt" in tree("compare",name)["working_tree"]
        assert set(by_text)=={"alpha","beta"} and head(s.workspace)==origin and not (s.workspace/"task.txt").exists()
        passed("two simultaneous edits on the same relative path, scoped tools, linked sessions and pristine primary",trees=rows)
        registry=s.home/"integrations.json"
        def configure(code):
            base.write(registry,{"test":{"command":sys.executable,"args":["-c",code]}})
        command="from pathlib import Path; assert Path('task.txt').read_text() in ('alpha','beta'); print('verified')"
        configure(command)
        for text,name in by_text.items():
            tree("remove",name,reject="changes")
            tree("verify",name,"test",reject="uncommitted")
            tree("stage",name,"task.txt")
            commit=tree("commit",name,"write "+text)["commit"]
            assert tree("verify",name,"test")["commit"]==commit
            assert text in tree("compare",name)["diff"]
        a,b=by_text["alpha"],by_text["beta"]
        configure("print('different test')")
        tree("merge",a,"test",reject="lacks current test evidence")
        assert head(s.workspace)==origin
        passed("dirty branch preserved and verification tied to the exact command and commit")
        configure(command)
        merge=tree("merge",a,"test")
        assert merge["post_merge_test"]["commit"]==head(s.workspace)
        assert (s.workspace/"task.txt").read_text()=="alpha"
        tree("merge",b,"test",reject="worktree_conflict")
        assert head(s.workspace)==merge["head"]
        assert not tree("pr-preview",b)["remote_write"]
        tree("remove",a)
        assert len(tree("list"))==1
        passed("verified fast-forward and post-merge check, divergent branch retained, no remote writes",merged=merge)
        worker=Path(next(x["worktree"] for x in rows if x["name"]==b))
        diff=tree("compare",b)
        assert diff["base"]==origin and diff["primary"]==head(s.workspace)
        preview=tree("sync",b)
        assert preview["kind"]=="conflict" and preview["conflicts"]==["task.txt"],preview
        assert "+alpha" in preview["primary_diff"] and "+beta" in preview["worker_diff"]
        assert (worker/"task.txt").read_text()=="beta" and head(s.workspace)==merge["head"]
        s.git("commit","--allow-empty","-qm","advance primary")
        old=head(s.workspace)
        tree("sync",b,preview["scope_sha256"],reject="worktree_changed")
        assert not tree("compare",b)["merge_pending"]
        approved=tree("sync",b)["scope_sha256"]
        result=tree("sync",b,approved)
        assert result["status"]=="resolve_conflicts" and result["primary_unchanged"] and head(s.workspace)==old,result
        tree("sync",b,approved,reject="worktree_merge_pending")
        tree("verify",b,"test",reject="worktree_merge_pending")
        tree("commit",b,"premature",reject="worktree_manual_merge_required")
        tree("stage",b,"task.txt",reject="unresolved conflict markers")
        unresolved=tree("compare",b)
        assert unresolved["conflicts"]==["task.txt"] and unresolved["merge_pending"]==old and not unresolved["verified"]
        parts=tree("conflict",b,"task.txt")
        assert parts["worker"]["text"]=="beta" and parts["incoming"]["text"]=="alpha" and not parts.get("base"),parts
        assert ">>>>>>>" in parts["current"]["text"]
        req=dict(path="task.txt",index_sha256=parts["index_sha256"],expected_sha256=parts["current"]["sha256"],text="alpha + beta\n")
        tree("resolve",b,json.dumps(dict(req,index_sha256="0"*64)),reject="worktree_changed")
        tree("resolve",b,json.dumps(dict(req,text="<<<<<<< left\nnever\n=======\nright\n>>>>>>> other\n")),reject="unresolved markers")
        (worker/"task.txt").write_text("manual\n")
        tree("resolve",b,json.dumps(req),reject="worktree_changed")
        assert (worker/"task.txt").read_text()=="manual\n" and tree("compare",b)["revision"]!=unresolved["revision"]
        passed("two-sided conflict preview is read-only, detects moved HEAD, rejects stale index and manual edits, blocks markers")
        req.update(expected_sha256=tree("conflict",b,"task.txt")["current"]["sha256"])
        applied=tree("resolve",b,json.dumps(req))
        assert not applied["staged"] and applied["checkpoint"] and tree("compare",b)["conflicts"]==["task.txt"],applied
        assert (worker/"task.txt").read_text()==req["text"] and (s.workspace/"task.txt").read_text()=="alpha"
        tree("stage",b,"task.txt")
        assert not tree("compare",b)["conflicts"]
        tree("merge",b,"test",reject="worktree_merge_pending")
        integrated=tree("commit",b,"resolve together")["commit"]
        assert subprocess.check_output(["git","rev-list","--parents","-n","1",integrated],cwd=worker).decode().split()==[integrated,preview["head"],old]
        tree("merge",b,"test",reject="lacks current test evidence")
        tree("merge",b,reject="trusted test")
        configure("from pathlib import Path; assert Path('task.txt').read_text()=='alpha + beta\\n'")
        tree("verify",b,"test")
        assert tree("sync",b)["kind"]=="fast_forward"
        assert tree("merge",b,"test")["post_merge_test"]["commit"]==integrated==head(s.workspace)
        assert tree("sync",b)["kind"]=="same"
        assert (s.workspace/"task.txt").read_text()==req["text"]
        passed("manual resolution checkpoint, separate stage and merge commit, re-verify, fast-forward and post-check")
        d=Path(tree("create","adjacent")["worktree"])
        (d/"ours").write_text("unrelated")
        tree("stage","adjacent","ours")
        tree("commit","adjacent","unrelated")
        (s.workspace/"theirs").write_text("another")
        s.git("add","theirs")
        s.git("commit","-qm","unrelated primary")
        preview=tree("sync","adjacent")
        assert preview["kind"]=="diverged" and not preview["conflicts"]
        outcome=tree("sync","adjacent",preview["scope_sha256"])
        assert outcome["status"]=="ready_to_commit" and not (s.workspace/"ours").exists()
        assert tree("compare","adjacent")["merge_pending"] and (d/"theirs").exists()
        tree("commit","adjacent","include unrelated primary")
        with (s.workspace/".git"/"info"/"exclude").open("a") as exclude:exclude.write("\n/operator-output.tmp\n")
        (d/"operator-output.tmp").write_text("keep")
        assert tree("compare","adjacent")["has_ignored"]
        tree("remove","adjacent",reject="ignored files")
        assert (d/"operator-output.tmp").read_text()=="keep"
        subprocess.run(["git","update-index","--assume-unchanged","ours"],check=True,cwd=d)
        tree("remove","adjacent",reject="worktree_manual_merge_required")
        passed("non-overlapping divergence stops before commit, ignored files and hidden index entries prevent removal")
        receipts=tree("receipts")
        assert not receipts["review_required"] and not receipts["automatically_replayed"]
        assert {v["action"] for v in receipts["entries"]}=={"create","commit","stage","sync","merge","remove"}
        assert any(v["action"]=="sync" and v["state"]=="conflicted" for v in receipts["entries"])
        assert all(v["state"] in ("applied","conflicted") and v["finished_ms"] for v in receipts["entries"])
        assert any(v["action"]=="merge" and v["observed"]==integrated for v in receipts["entries"])
        passed("bounded Git write receipts identify the new HEAD, conflicts and isolated branch actions")
        def blocked(req,rid):
            assert "delegate_edits" not in workers.proto.tool_names(req["tools"])
            return respond(rid,"disabled")
        s.config(features,"workspace_write",strict=True)
        assert start(blocked,1)["message"]=="disabled"
        s.config(features.replace("worktree_workers=true","worktree_workers=false"),"workspace_write")
        assert start(blocked,1)["message"]=="disabled"
        passed("explicit opt-in required and no unattended editing with strict approvals")
    finally:
        s.server.shutdown()
        s.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    a=p.parse_args()
    drive(a.binary.resolve(),a.evidence.resolve())
