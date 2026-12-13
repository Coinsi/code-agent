"""Real Gitea service, repository and PRs inside one disposable networkless container.

Requires Linux, nonroot UID, no external interface, no capabilities and a
read-only root filesystem. Only synthetic files and users are created in tmpfs.
Example container setup and binary checksums are in docs/development.md.
"""
from __future__ import annotations
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request

GITEA_SHA256="4da93c2c10b6980c359bcb86d5573ebfd7770e2e151756534edee24c8c12d971"


def stamp(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f,"sha256").hexdigest()


def restrictions():
    assert os.getuid()!=0 and [k for _,k in socket.if_nameindex()]==["lo"]
    assert os.statvfs("/").f_flag&os.ST_RDONLY
    mounts=Path("/proc/self/mountinfo").read_text()
    assert any(" /tmp " in row and " - tmpfs " in row for row in mounts.splitlines())
    process=Path("/proc/self/status").read_text()
    assert re.search(r"^CapEff:\s+0+$",process,re.M) and re.search(r"^NoNewPrivs:\s+1$",process,re.M)
    assert __debug__ and Path(tempfile.gettempdir()).resolve()==Path("/tmp")


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--gitea",type=Path,required=True)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    a=parser.parse_args()
    if not __debug__:
        raise RuntimeError("assertions required")
    restrictions()
    product=a.binary.resolve(strict=True)
    gitea=a.gitea.resolve(strict=True)
    assert stamp(gitea)==GITEA_SHA256 and product.is_file()
    a.evidence.mkdir(parents=True,exist_ok=False)
    report=a.evidence/"gitea.json"
    out={"platform":"linux","gitea":"1.27.3","gitea_sha256":GITEA_SHA256,"binary_sha256":stamp(product),
         "tests":[],"network":"loopback only","disposable":True,"status":"running"}
    def passed(msg):
        out["tests"].append(msg)
        print("PASS",msg,flush=True)
        report.write_text(json.dumps(out,indent=2)+"\n")
    with tempfile.TemporaryDirectory() as root:
        tmp=Path(root)
        home=tmp/"agent"
        repo=tmp/"checkout"
        home.mkdir()
        repo.mkdir()
        with socket.socket() as probe:
            probe.bind(("127.0.0.1",0))
            port=probe.getsockname()[1]
        origin=f"http://127.0.0.1:{port}"
        cfg=tmp/"app.ini"
        cfg.write_text(f"""APP_NAME = CodeAgent disposable test
RUN_MODE = prod
RUN_USER = nobody
[server]
APP_DATA_PATH = {tmp}/data
HTTP_ADDR = 127.0.0.1
HTTP_PORT = {port}
ROOT_URL = {origin}/
DISABLE_SSH = true
OFFLINE_MODE = true
[repository]
ROOT = {tmp}/repositories
DEFAULT_BRANCH = trunk
[database]
DB_TYPE = sqlite3
PATH = {tmp}/test.db
[security]
INSTALL_LOCK = true
SECRET_KEY = {secrets.token_hex(40)}
INTERNAL_TOKEN = {secrets.token_hex(50)}
[service]
DISABLE_REGISTRATION = true
[mailer]
ENABLED = false
[webhook]
ALLOWED_HOST_LIST =
[actions]
ENABLED = false
[packages]
ENABLED = false
[log]
MODE = console
LEVEL = Warn
ROOT_PATH = {tmp}/logs
""")
        env={"HOME":root,"USER":"nobody","PATH":"/usr/bin:/bin","LC_ALL":"C.UTF-8","GOMAXPROCS":"2",
             "GIT_TERMINAL_PROMPT":"0","GIT_CONFIG_NOSYSTEM":"1"}
        command=[gitea,"--work-path",tmp,"--config",cfg]
        def invoke(cmd,over=None,exc=None,at=tmp,tag="service"):
            p=subprocess.run(cmd,capture_output=True,env={**env,**(over or {})},cwd=at,timeout=50)
            if (p.returncode!=0)!=(exc is not None) or (exc is not None and exc not in p.stdout+p.stderr):
                # Do not dump service logs, request bodies or credentials on errors.
                if tag=="product":
                    msg=(p.stdout+p.stderr).decode("utf-8","replace").strip()
                    if len(msg)<500 and "credential" not in msg.lower() and not re.search(r"[a-zA-Z0-9_-]{32}",msg):
                        print(msg,flush=True)
                raise RuntimeError(f"{tag} returned {p.returncode}, expected {exc!r}")
            return p.stdout.decode().strip()

        invoke([*command,"migrate"],tag="migrate")
        account="testowner"
        project="paper"
        repo_path=f"/repos/{account}/{project}"
        invoke([*command,"admin","user","create","--username",account,"--email","owner@local.invalid",
                "--random-password","--must-change-password=false"],tag="create account")
        def issue(name,scopes):
            value=invoke([*command,"admin","user","generate-access-token","--username",account,
                          "--token-name",name,"--scopes",scopes,"--raw"],tag="local test token")
            assert re.fullmatch(r"[0-9a-f]{40}",value)
            return value
        # Separate setup and product users' grants. No external tokens or account state.
        token=issue("setup","write:repository,write:user,write:issue")
        allowed=issue("submit","write:repository,write:issue")
        denied=issue("observe","read:repository,read:issue")
        opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
        def api(path,body=None):
            req=urllib.request.Request(origin+"/api/v1"+path,headers={"Authorization":"token "+token,
                                     "Content-Type":"application/json"},
                                       data=json.dumps(body).encode() if body is not None else None)
            with opener.open(req,timeout=10) as response:
                return json.load(response)

        def wait_pushed(name,expected):
            # A push can complete before the new ref appears in the service
            # index. Poll only its read-only listing, not a write or failed PR.
            end=time.monotonic()+15
            tries=0
            while True:
                refs=api(repo_path+"/branches?limit=20")
                if any(r["name"]==name and (r.get("commit") or {}).get("id")==expected for r in (refs or [])):
                    out.setdefault("branch_index_checks",[]).append(tries+1)
                    return
                if time.monotonic()>=end:
                    raise RuntimeError("The branch list does not include the pushed commit")
                tries+=1
                time.sleep(.2)

        svc=subprocess.Popen([*command,"web"],env=env,cwd=tmp,stdin=subprocess.DEVNULL,
                             stdout=subprocess.DEVNULL,stderr=subprocess.STDOUT)
        try:
            for _ in range(160):
                assert svc.poll() is None,"Gitea stopped"
                try:
                    version=api("/version")
                    break
                except urllib.error.URLError:
                    time.sleep(.1)
            else:
                raise RuntimeError("Gitea did not become ready")
            assert version["version"]=="1.27.3"
            result=api("/user/repos",{"name":project,"private":True,"auto_init":False,"default_branch":"trunk"})
            assert result["full_name"]==f"{account}/{project}" and result["private"]
            def git(*args,auth=False):
                extra={}
                if auth:
                    authorization="Basic "+base64.b64encode(f"{account}:{token}".encode()).decode()
                    extra={"GIT_CONFIG_COUNT":"1","GIT_CONFIG_KEY_0":"http.extraHeader",
                           "GIT_CONFIG_VALUE_0":"Authorization: "+authorization}
                return invoke(["git",*args],extra,at=repo,tag="git "+args[0])
            git("init","-b","trunk")
            git("config","user.name","isolated test")
            git("config","user.email","test@local.invalid")
            git("remote","add","origin",origin+f"/{account}/{project}.git")
            def commit(text):
                (repo/"spec.md").write_text(text+"\n")
                git("add","spec.md")
                git("commit","-qm","Test version "+text)
                return git("rev-parse","HEAD")
            base=commit("zero")
            git("push","-q","origin","trunk",auth=True)
            wait_pushed("trunk",base)
            head="quality/round-one"
            git("switch","-qc",head)
            sha=commit("one")
            git("push","-q","origin",head,auth=True)
            wait_pushed(head,sha)
            assert api(repo_path+"/branches/"+head)["commit"]["id"]==sha
            assert api(repo_path+"/branches/trunk")["commit"]["id"]==base
            passed("disposable private Gitea repository with real pushed Git branches and separate grants")
            (home/"config.toml").write_text("""[tools]
execution="workspace_write"
approval="strict"
[sandbox]
required=false
network=true
[features]
read=true
search=true
exec=true
patch=true
""")
            key="CODEAGENT_GITEA_LOCAL_DISPOSABLE"
            target={"workspace":str(repo),"owner":account,"repo":project,"base":"trunk","token_env":key,
                    "gitea_origin":origin,"gitea_draft_prefix":"WIP:"}
            def config(t):
                (home/"pulls.json").write_text(json.dumps({"test":t}))
            proposal={"head":head,"target":"test","title":"审阅第一轮","body":"定稿前检查格式。\n保留尾部换行。"}
            (repo/"proposal.json").write_text(json.dumps(proposal))
            (repo/"unpublished.txt").write_text("local operator notes\n")
            def pr(*args,failure=None,exit_code=0,credential=allowed):
                cmd=[product,"--home",home,"-C",repo,"pr",*args]
                p=subprocess.run(cmd,env={**env,key:credential},cwd=repo,capture_output=True,timeout=45)
                assert all(t.encode() not in p.stdout+p.stderr for t in [token,denied,allowed])
                if p.returncode!=exit_code or (failure and failure.encode() not in p.stdout+p.stderr):
                    msg=(p.stdout+p.stderr).decode("utf-8","replace").strip()
                    raise RuntimeError(f"pr {args[0]} returned {p.returncode}: {msg[:425]}")
                if not failure:
                    return json.loads(p.stdout)
            def preview(**kw):
                return pr("preview","proposal.json",**kw)
            def create(approval,**kw):
                return pr("create","proposal.json","--approve",approval,**kw)
            def pulls():
                return api(repo_path+"/pulls?state=all&limit=20")
            for endpoint in (origin+"/",origin+"/api",origin+"?x",origin.replace("127.0.0.1","localhost"),
                             "https://user@git.example.invalid","http://10.0.0.1:4444",origin+"/../","file:///tmp"):
                config({**target,"gitea_origin":endpoint})
                pr("list",failure="invalid pulls.json origin",exit_code=1)
            config({**target,"fixture_port":port})
            pr("list",failure="invalid pulls.json origin",exit_code=1)
            config({**target,"token_env":"CODEAGENT_PR_GITHUB"})
            preview(failure="policy_denied",exit_code=1)
            config({k:v for k,v in target.items() if k!="gitea_draft_prefix"})
            assert pr("list")[0]["draft_supported"] is False
            preview(failure="draft_unavailable",exit_code=1)
            config(target)
            before=git("status","--porcelain")
            original=preview()
            view=original["preview"]
            assert view["draft"] and view["request"]["title"]=="WIP: "+proposal["title"]
            assert "draft" not in view["request"] and view["destination"]["endpoint"]==origin+"/api/v1"+repo_path
            assert view["base_sha"]==base and view["head_sha"]==sha and view["remote_write"] is False
            assert "unpublished" not in json.dumps(view) and not pulls()
            passed("trusted exact origin, per-service credential namespace and fail-closed draft preview")
            ticket=original["scope_sha256"]
            config({**target,"gitea_draft_prefix":"[WIP]"})
            create(ticket,exit_code=1,failure="approval_expired")
            config(target)
            create(ticket,credential=denied,exit_code=1,failure="approval_expired")
            low=preview(credential=denied)["scope_sha256"]
            rejected=create(low,credential=denied,exit_code=1)
            assert rejected["status"]=="rejected" and rejected["http_status"]==403 and not pulls(),rejected
            create(low,credential=denied,exit_code=1,failure="approval_expired")
            passed("local preview changes invalidate approval and real read-only grants refuse PR creation")
            change=create(ticket)
            assert change["status"]=="created" and change["remote"]["matches"],change
            first=change["remote"]["number"]
            page=api(repo_path+f"/pulls/{first}")
            assert (page["draft"] is True and page["title"]==view["request"]["title"]
                    and page["body"]==proposal["body"] and page["state"]=="open"
                    and page["head"]["sha"]==sha and page["base"]["sha"]==base)
            assert page["html_url"]==change["remote"]["url"] and not page["allow_maintainer_edit"]
            assert [v["filename"] for v in api(repo_path+f"/pulls/{first}/files")]==["spec.md"]
            assert git("status","--porcelain")==before
            passed("one approved draft verified independently through its number, commits, body and private changed files")
            create(ticket,failure="approval_expired",exit_code=1)
            second=create(preview()["scope_sha256"],exit_code=1)
            assert second["status"]=="already_open" and len(pulls())==1
            assert pr("reconcile",ticket)["candidates"]==[change["remote"]]
            assert pr("status",ticket)==change
            passed("replay and matching open pull do not issue another write, reconcile is read only")
            next_head="quality/new-chapter"
            git("switch","-qc",next_head,"trunk")
            other=commit("two")
            git("push","-q","origin",next_head,auth=True)
            wait_pushed(next_head,other)
            release=commit("two ready")
            actual={**proposal,"head":next_head,"draft":False,"title":"第二轮"}
            (repo/"proposal.json").write_text(json.dumps({**actual,"title":"WIP: draft"}))
            preview(failure="invalid proposal",exit_code=1)
            (repo/"proposal.json").write_text(json.dumps(actual))
            approved=preview()["scope_sha256"]
            create(approved,exit_code=1,failure="remote_changed")
            assert api(repo_path+"/branches/"+next_head)["commit"]["id"]==other and len(pulls())==1
            git("push","-q","origin",next_head,auth=True)
            wait_pushed(next_head,release)
            ok=create(approved)
            assert ok["status"]=="created" and ok["remote"]["matches"] and not ok["remote"]["draft"]
            assert ok["remote"]["number"]!=first
            assert api(repo_path+"/branches/"+next_head)["commit"]["id"]==release
            assert {v["head"]["ref"] for v in pulls()}=={head,next_head}
            assert pr("reconcile",approved)["candidates"]==[ok["remote"]]
            assert pr("reconcile",ticket)["candidates"]==[change["remote"]]
            passed("stale branch blocks submission without an implicit push, unrelated PR filtered, second branch opens for review")
            assert (repo/"unpublished.txt").read_text()=="local operator notes\n"
            assert git("status","--porcelain")==before
            assert git("rev-parse","refs/heads/trunk")==api(repo_path+"/branches/trunk")["commit"]["id"]==base
            for f in home.rglob("*"):
                if f.is_file():
                    blob=f.read_bytes()
                    assert all(t.encode() not in blob for t in [token,denied,allowed])
            out.update(status="passed",drafts=1,ready=1,read_only_status=rejected["http_status"],
                       branches=[base,sha,release])
            passed("dirty files and base remain untouched, receipts contain no test credentials")
        finally:
            svc.terminate()
            try:
                svc.wait(8)
            except subprocess.TimeoutExpired:
                svc.kill()
                svc.wait()


if __name__=="__main__":
    main()
