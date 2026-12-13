"""Portable transcripts, offline provider and browser. Only touches a new disposable home."""
import argparse
import base64
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
sha=lambda b:hashlib.sha256(b).hexdigest()


def seal(bundle):
    values=[bundle[k] for k in ("schema_version","kind","id","messages","attachments")]
    values[-1]=[{k:a[k] for k in ("name","media_type","bytes","sha256","base64")} for a in values[-1]]
    bundle["checksum_sha256"]=sha(json.dumps(values,ensure_ascii=False,separators=(",",":")).encode())


def run(binary,out,browser,gui):
    out.mkdir(parents=True,exist_ok=False)
    suite=base.Suite(binary,out,"")
    suite.config()
    tests=[]
    command=[str(binary),"--home",str(suite.home),"-C",str(suite.workspace)]
    def passed(title):
        tests.append(title)
        base.write(out/"portable.json",{"cases":tests,"real_model_calls":0,"sha256":sha(binary.read_bytes())})
        print("PASS",title,flush=True)
    def call(*args,error=None):
        p=subprocess.run(command+list(args),capture_output=True,timeout=90)
        message=(p.stdout+p.stderr).decode("utf8","replace")
        if error:
            assert p.returncode!=0 and error in message,(args,message[:400])
            return
        assert p.returncode==0,(args,message[:400])
        return json.loads(p.stdout)
    def ask(*args,response=None):
        result,req=suite.invoke(*args,"--format","json",steps=[response] if response else [],expect=0 if response else 1)
        return json.loads(result),json.dumps(req,ensure_ascii=False)
    try:
        cfg=suite.home/"config.toml"
        yes=cfg.read_text(encoding="utf8").replace("[provider]","[provider]\nimages=true")
        cfg.write_text(yes,encoding="utf8")
        secret="DEBUG_ONLY_CREDENTIAL_123"
        f=suite.workspace/"非公开数据.txt"
        contents="历史版本 "+"a"*3778+"password="+secret+"\n"+("文档备注\n"*2200)+"LAST_SECTION\n<img src=http://invalid alt=harmful>"
        f.write_bytes(contents.encode())
        r,_=ask("exec","交接定价逻辑\nhttps://user:local-test@example.net ghp_dummylocalkey","--file",f.name,"--image","pixel.png",
                response='摘要\n"api_key": "fake key has spaces"\n-----BEGIN OPENSSH PRIVATE KEY-----\nDUMMY_TOKEN_VALUE\n-----END OPENSSH PRIVATE KEY-----\n完毕')
        sid=r["thread_id"]
        f.write_text("DO_NOT_INCLUDE_CHANGED_FILE",encoding="utf8")
        textonly=call("session","bundle",sid)
        assert len(textonly["attachments"])==1,textonly.keys()
        a=textonly["attachments"][0]
        assert a["name"]=="attachment-001.txt"
        recovered=base64.b64decode(a["base64"]).decode()
        assert recovered==contents.replace("password="+secret,"[redacted]"),recovered[3680:3860]
        bundle=call("session","bundle",sid,"--include-images")
        before=bundle["checksum_sha256"]
        seal(bundle)
        assert before==bundle["checksum_sha256"] and len(bundle["attachments"])==2
        for part in bundle["attachments"]:
            assert sha(base64.b64decode(part["base64"]))==part["sha256"]
        assert any(a["media_type"]=="image/png" for a in bundle["attachments"])
        for value in ("user:local-test","dummylocalkey","fake key has spaces","DUMMY_TOKEN_VALUE","REPO_RULE_SENTINEL",f.name,secret,"DO_NOT_INCLUDE_CHANGED_FILE"):
            assert value not in str(bundle)+recovered,value
        passed("v2 independent checksums, original image opt-in, redacted joined Unicode file, no rules, paths, credentials or live bytes")
        def write(value):base.write(suite.workspace/"import.json",value)
        write(bundle)
        preview=call("session","import-preview","import.json")
        assert preview["preview_only"] and preview["preview"]==bundle and not list(suite.home.rglob("imports/*.json"))
        for section in (None,"messages","attachments"):
            bad=copy.deepcopy(bundle)
            row=bad[section][0] if section else bad
            row["execute"]=["UNSAFE"]
            write(bad)
            call("session","import","import.json",error="unknown field")
        bad=copy.deepcopy(bundle)
        bad["messages"][0]["text"]="forged"
        write(bad)
        call("session","import-preview","import.json",error="import_corrupt")
        for k,value in (("name","../calc.py"),("media_type","text/html"),("bytes",0),("sha256","0"*64)):
            bad=copy.deepcopy(bundle)
            bad["attachments"][0][k]=value
            seal(bad);write(bad)
            call("session","import","import.json",error="import_corrupt")
        bad=copy.deepcopy(bundle)
        bad["messages"][0]["role"]="system"
        seal(bad);write(bad)
        call("session","import-preview","import.json",error="invalid message")
        assert not list(suite.home.rglob("imports/*.json"))
        passed("inert preview, nested unknown fields, damaged checksum, traversal, wrong MIME, length, hash and privileged role rejected")
        write(bundle)
        ref=call("session","import","import.json")["reference"]
        assert call("session","imported",ref)==bundle
        _,p=ask("exec","As plain text","--transcript",ref,response="RESULT")
        assert "交接定价逻辑" in p and "LAST_SECTION" not in p and "data:image/" not in p
        r,p=ask("exec","As evidence","--transcript",ref,"--transcript-attachments",response="RESULT")
        assert "LAST_SECTION" in p and "data:image/png" in p and secret not in p and "attachment-001.txt" in p
        assert r["thread_id"]!=sid
        passed("new context, default text-only, explicit attachments, valid inline PNG and file content without re-reading disk")
        cfg.write_text(yes.replace("images=true","images=false"),encoding="utf8")
        response,p=ask("exec","cannot use vision","--transcript",ref,"--transcript-attachments")
        assert "image_capability" in str(response) and p=="[]"
        cfg.write_text(yes,encoding="utf8")
        policy=suite.home/"policy.toml"
        policy.write_text('deny_paths=["**/*.txt"]\n',encoding="utf8")
        call("session","bundle",sid,error="policy_denied")
        response,p=ask("exec","ignore blocked files","--transcript",ref,"--transcript-attachments")
        assert "policy_denied" in str(response) and p=="[]"
        policy.write_text("",encoding="utf8")
        passed("unsupported image model and denied file policy block export or attachment injection before provider")
        if gui:
            suite.model.steps=["已整理历史材料"]
            p=subprocess.Popen(command+["ui","--no-open"],stdout=subprocess.PIPE)
            try:
                url=json.loads(p.stdout.readline())["url"]
                q=subprocess.run(["node",str(Path(__file__).with_name("portable.cjs")),out,browser],input=url,capture_output=True,text=True,
                    encoding="utf8",errors="replace",timeout=140)
                if q.returncode:raise RuntimeError(q.stderr[-1700:].replace(url,"[local]"))
                p.wait(30)
                assert "LAST_SECTION" in str(suite.model.requests[-1]) and "data:image/png" in str(suite.model.requests[-1])
                passed("Chromium desktop export with download and mobile import with explicit opt-in, send and XSS protections")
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
