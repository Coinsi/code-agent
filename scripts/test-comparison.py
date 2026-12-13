"""Git revision scopes, offline provider and browser. Only touches a new disposable home."""
import argparse
import os
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
sha=lambda b:hashlib.sha256(b).hexdigest()



def run(binary,out,browser,gui):
    out.mkdir(parents=True,exist_ok=False)
    suite=base.Suite(binary,out,"")
    suite.config()
    tests=[]
    command=[str(binary),"--home",str(suite.home),"-C",str(suite.workspace)]
    def git(*args):
        p=subprocess.run(["git","-c","user.name=Review Fixture","-c","user.email=fixture@example.invalid","-c","core.autocrlf=false","-c","commit.gpgsign=false","-c","core.hooksPath=nul" if os.name=="nt" else "core.hooksPath=/dev/null",*args],cwd=suite.workspace,check=True,capture_output=True)
        return p.stdout.decode("utf8").strip()
    def passed(title):
        tests.append(title)
        base.write(out/"comparison.json",{"cases":tests,"real_model_calls":0,"binary_sha256":sha(binary.read_bytes())})
        print("PASS",title,flush=True)
    def diff(*args):
        p=subprocess.run(command+["diff",*args],timeout=60,capture_output=True,check=True)
        return p.stdout.decode("utf8").replace("\r\n","\n")
    def review(*args,response=None):
        result,req=suite.invoke("review",*args,"--format","json",steps=[response] if response else [],expect=0 if response else 1)
        if not response:assert not req
        elif req:assert not {"apply_patch","edit_file","run_program","run_command"}.intersection(base.protocol.tool_names(req[0]["tools"]))
        return json.loads(result),json.dumps(req,ensure_ascii=False)
    def write(name,value):
        (suite.workspace/name).write_bytes(value.encode())
    try:
        root=git("rev-parse","HEAD")
        git("branch","baseline",root)
        git("checkout","-q","-b","topic")
        write("calc.py","def ratio(cost,count):\n    return cost / count\n")
        write("账单 摘要.txt","确认账单\n")
        write("notes.txt","TOPIC_NOTE\n")
        (suite.workspace/".codex").mkdir(exist_ok=True)
        write(".codex/secret","PRIVATE_METADATA_SENTINEL")
        git("add","calc.py","账单 摘要.txt","notes.txt")
        git("add","-f",".codex/secret")
        git("commit","-qm","test feature")
        target=git("rev-parse","HEAD")
        git("checkout","-q","baseline")
        write("upstream.txt","UPSTREAM_ONLY")
        git("add","upstream.txt");git("commit","-qm","upstream-only")
        git("checkout","-q","topic")
        write("calc.py","STAGED_ONLY\n");git("add","calc.py")
        write("calc.py","WORKTREE_ONLY\n");write("new.txt","NEW_UNTRACKED\n")
        write(".gitattributes","calc.py filter=fixture diff=fixture\n")
        git("config","filter.fixture.clean","echo called > filter-ran; cat")
        git("config","filter.fixture.required","true")
        git("config","diff.fixture.textconv","echo called > textconv-ran; cat")
        git("config","diff.external","echo called > external-ran")
        d=diff("--base","baseline")
        assert "cost / count" in d and "TOPIC_NOTE" in d and root in d and target in d,d[:1100]
        assert not any(x in d for x in ("UPSTREAM_ONLY","PRIVATE_METADATA_SENTINEL","STAGED_ONLY","WORKTREE_ONLY","NEW_UNTRACKED"))
        r=diff("--commit",root,"--path","calc.py")
        assert "+marker_alpha = 41" in r and "empty tree" in r and "REPO_RULE" not in r,r
        d=diff("--commit",target[:10],"--path","calc.py")
        assert "cost / count" in d and "TOPIC_NOTE" not in d
        passed("merge-base over divergent history, root commit, abbreviated hash, literal path and private metadata exclusion")
        staged=diff("--staged","--path","calc.py")
        assert "+STAGED_ONLY" in staged and "WORKTREE_ONLY" not in staged and "NEW_UNTRACKED" not in staged
        current=diff("--path","calc.py","--path","new.txt")
        assert "+STAGED_ONLY" in current and "+WORKTREE_ONLY" in current and "NEW_UNTRACKED" in current
        assert "外" not in current and "REPO_RULE" not in current
        for name in ("filter-ran","textconv-ran","external-ran"):assert not (suite.workspace/name).exists()
        passed("separate staged and working comparisons, untracked additions, no configured filter or external diff")
        answer="calc.py:2 cost / count can divide by zero when count is zero\ncalc.py:50 outside hunk\nother.py:3 unverified"
        result,p=review("--commit","HEAD","--path","calc.py","--expected-sha256",sha(d.encode()),response=answer)
        info=result["review"]
        assert info["matched"]==1 and info["unmatched"]==2 and "cost / count" in info["citations"][0]["excerpt"],info
        assert "TOPIC_NOTE" not in p and "WORKTREE_ONLY" not in p and "cost / count" in p
        r,p=review("--base","baseline",response="账单 摘要.txt:1 中文引文")
        assert r["review"]["matched"]==1 and r["review"]["comparison"]["from"]==root,r["review"]
        trace=json.loads(subprocess.check_output(command+["trace",result["thread_id"]]))
        metadata=trace["events"][-1]["data"]["review"]
        assert metadata["sha256"]==sha(d.encode()) and metadata["unmatched"]==2 and "cost / count" not in str(metadata)
        passed("read-only review, exact +/- citation matching, unmatched claims retained, Unicode spaces and content-free trace")
        named,_=review("--commit","HEAD","--path","calc.py",response="**File:** `calc.py`\n**Line:** 2\n文件：calc.py\n行号：20\nFile: other.py\nmore text\nLine: 2")
        cited=named["review"]
        assert (cited["matched"],cited["unmatched"])==(1,1) and cited["citations"][0]["answer_line"]==2,cited
        passed("adjacent Markdown file and line fields in English and Chinese, stale locations distinct from verified lines")
        for args in (("--path","../calc.py"),("--path",".codex/secret"),("--path",":(glob)*"),("--base","HEAD~1"),("--commit","missing-branch")):
            review(*args)
        write("calc.py","CHANGED_AFTER_PREVIEW\n")
        err,_=review("--path","calc.py","--path","new.txt","--expected-sha256",sha(current.encode()))
        assert "review_changed" in str(err)
        passed("revision expressions and traversal rejected, stale working diff blocked before inference")
        if gui:
            suite.model.steps=[answer]
            p=subprocess.Popen(command+["ui","--no-open"],stdout=subprocess.PIPE)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(Path(__file__).with_name("comparison.cjs")),out,browser],input=url,capture_output=True,text=True,
                    encoding="utf8",errors="replace",timeout=160)
                if q.returncode:raise RuntimeError(q.stderr[-1800:].replace(url,"[local]"))
                p.wait(30)
                assert "cost / count" in str(suite.model.requests[-1]) and "CHANGED_AFTER_PREVIEW" not in str(suite.model.requests[-1])
                passed("Chromium preview, mobile selection, read-only review and citation panel reflects the actual diff")
            finally:
                if p.poll() is None:p.terminate();p.wait()
    finally:
        suite.server.shutdown()
        suite.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    p.add_argument("--no-browser",action="store_true")
    a=p.parse_args();run(a.binary.resolve(),a.evidence.resolve(),a.browser,not a.no_browser)
