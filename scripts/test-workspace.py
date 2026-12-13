"""Exercise real local project files, JSON-RPC, code search, changes and rewind."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

def drive(binary,out):
    out.mkdir(parents=True,exist_ok=False)
    home,root=out/"home",out/"project"
    home.mkdir();root.mkdir()
    (home/"config.toml").write_text('[tools]\nexecution="workspace_write"\n[features]\npatch=true\n',encoding="utf8")
    cmd=[str(binary),"--home",str(home),"-C",str(root)]
    tests=[]
    status={"tests":tests,"product_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"real_model_calls":0}
    def passed(name,**evidence):
        print("PASS",name,flush=True);tests.append({"name":name,**evidence})
        (out/"workspace.json").write_text(json.dumps(status,ensure_ascii=False,indent=2),encoding="utf8")
    def cli(*args,ok=True):
        p=subprocess.run(cmd+list(args),capture_output=True,timeout=60)
        assert (p.returncode==0)==ok,(p.stdout[:500],p.stderr[:500])
        return json.loads(p.stdout)
    def rpc(method,opts,ok=True):
        queries=[("hello",{"version":1}),(method,opts)]
        lines="".join(json.dumps({"jsonrpc":"2.0","id":i+1,"method":m,"params":p})+"\n" for i,(m,p) in enumerate(queries))
        p=subprocess.run(cmd+["serve","rpc"],input=lines.encode(),capture_output=True,timeout=60)
        rows=[json.loads(s) for s in p.stdout.splitlines()]
        assert len(rows)==2 and (("result" in rows[1])==ok),(p.stderr[:350],str(rows)[:880])
        return rows[1]["result" if ok else "error"]
    old="前言\r\nAlpha[42]🧪\r\n下一行\r\n尾句\r\n"
    for name,codec,bom in [("utf-8","utf8",b""),("utf-8-bom","utf8",b"\xef\xbb\xbf"),("utf-16le","utf-16le",b"\xff\xfe"),("utf-16be","utf-16be",b"\xfe\xff")]:
        path=root/(name+".txt")
        binary_text=bom+old.encode(codec)
        path.write_bytes(binary_text)
        source=rpc("workspace.read",{"path":path.name,"start_line":2,"limit":1})
        assert source["encoding"]==name and source["lines"][0]["text"]=="Alpha[42]🧪"
        assert source["truncated"] and source["next_line"]==3 and source["total_lines"]==4
        assert source["sha256"]==hashlib.sha256(binary_text).hexdigest()
        preview=rpc("preview",{"path":path.name})
        assert preview["text"]==old and preview["sha256"]==source["sha256"]
        new=old.replace("下一行","测试行")
        (root/"batch.json").write_text(json.dumps({"edits":[{"operation":"replace","path":path.name,"expected_sha256":source["sha256"],"text":new}]}),encoding="utf8")
        receipt=cli("edit-batch","batch.json")
        assert path.read_bytes()==bom+new.encode(codec)
        assert "测试行" in cli("checkpoint",receipt["id"])["diff"][0]["unified"]
        cli("rewind",receipt["id"])
        assert path.read_bytes()==binary_text
        receipt=cli("edit","splice",path.name,"--expected-sha256",source["sha256"],"--old-text","下一行","--text","测试行")
        assert path.read_bytes()==bom+new.encode(codec)
        assert "edit_conflict" in str(cli("edit","splice",path.name,"--expected-sha256",source["sha256"],"--old-text","测试","--text","跳过",ok=False))
        cli("rewind",receipt["id"])
        assert path.read_bytes()==binary_text
        passed("raw SHA-256, numbered reads, exact splice, decoded diff and byte-perfect undo",encoding=name)
    overlap=root/"overlap.md";overlap.write_bytes(b"aaaa")
    for needle in ("aa","aaa","x",""):
        result=cli("edit","splice",overlap.name,"--old-text",needle,"--text","z","--expected-sha256",hashlib.sha256(overlap.read_bytes()).hexdigest(),ok=False)
        assert "edit_conflict" in str(result) and overlap.read_bytes()==b"aaaa"
    overlap.unlink()
    passed("empty, missing and overlapping ambiguous splice targets denied")
    lines=rpc("grep",{"glob":"**/*.txt","pattern":r"alpha\[42\].*?下一行","context":1,"multiline":True,"ignore_case":True})
    assert len(lines["results"])==4,lines
    for r in lines["results"]:
        assert (r["line"],r["column"],r["end_line"])==(2,1,3) and r["before"][0]["text"]=="前言" and r["after"][0]["text"]=="尾句"
    assert len(rpc("grep",{"pattern":"Alpha[42]","literal":True,"glob":"**/*.txt"})["results"])==4
    assert "regex" in str(rpc("grep",{"pattern":"("},False))
    passed("literal punctuation, invalid regex, Unicode multiline span and before/after context")
    (root/".ignore").write_text("skip.txt\n",encoding="utf8")
    (root/"skip.txt").write_text("ignore",encoding="utf8")
    (root/".meta").mkdir()
    (root/".meta/info.txt").write_text("visible on request",encoding="utf8")
    (root/".codex").mkdir();(root/".codex/private.txt").write_text("never exposed",encoding="utf8")
    sub=root/"范围"; sub.mkdir()
    (home/"ignore").write_text("/范围/personal.txt\n", encoding="utf8")
    (root/".gitignore").write_text("/范围/*.old\n/范围/generated/\n",encoding="utf8")
    (sub/".gitignore").write_text("!keep.old\n",encoding="utf8")
    (sub/".codeagentignore").write_text("*.log\n!personal.txt\n",encoding="utf8")
    (root/".git/info").mkdir(parents=True)
    (root/".git/info/exclude").write_text("*.repo\n",encoding="utf8")
    (sub/"generated").mkdir()
    (sub/"generated/out.md").write_bytes(b"scope_marker")
    for name in ("keep.old","skip.txt","scratch.old","personal.txt",".hidden.txt","a.repo","build.log","foo.txt"):
        (sub/name).write_text("scope_marker\n",encoding="utf8")
    scoped={"path":"范围","glob":"范围/*.*"}
    visible=["范围/foo.txt","范围/keep.old"]
    assert rpc("files",scoped)["results"]==visible
    assert [v["path"] for v in rpc("grep",dict(scoped,pattern="scope_marker"))["results"]]==visible
    assert sorted(v["path"] for v in cli("search","scope_marker")["results"])==visible
    assert not rpc("files",{"path":"范围/generated","hidden":True})["results"]
    assert "范围/.hidden.txt" in rpc("files",dict(scoped,hidden=True))["results"]
    assert rpc("preview",{"path":"范围/personal.txt"})["text"]==(sub/"personal.txt").read_bytes().decode("utf8")
    (home/"ignore").write_text("/范围/foo.txt\n",encoding="utf8")
    assert rpc("files",scoped)["results"]==["范围/keep.old","范围/personal.txt"]
    (root/"bad-ignore").mkdir()
    outside=out/"external-ignore"
    outside.write_text("keep.old\n",encoding="utf8")
    alias=root/"bad-ignore/.ignore"
    os.link(outside,alias)
    assert "invalid_ignore" in str(rpc("files",{"path":"bad-ignore"},False))
    alias.unlink()
    passed("inherited nested ignores and exceptions, per-user precedence, hidden opt-in, explicit reads and indirect ignore denial")
    code=sub/"分析.py"
    content="def configureHTTPServer_path():\n    '可撤销工作区编辑记录。'\n    return 'ConfidentialMarker649'\n"
    code.write_bytes(b"\xff\xfe"+content.encode("utf-16le"))
    for q in ("http server path", "撤销编辑", "ConfidentialMarker649"):
        found=cli("search",q)["results"][0]
        assert found["path"]=="范围/分析.py" and found["sha256"]==hashlib.sha256(code.read_bytes()).hexdigest(),found
    assert not list(home.rglob("terms/*.json"))
    policy=home/"policy.toml"
    policy.write_text('deny_paths=["范围/分析.py"]\n',encoding="utf8")
    assert not cli("search","ConfidentialMarker649")["results"]
    assert not rpc("grep",{"pattern":"ConfidentialMarker649"})["results"]
    policy.unlink()
    passed("identifier and CJK retrieval, raw UTF-16 revisions, no plaintext index and immediate policy changes")
    directory=root/"many";directory.mkdir()
    for n in range(800):
        (directory/f"part-{n:04}.txt").write_text("x\n",encoding="utf8")
    start=time.monotonic()
    names=[];offset=0
    while offset is not None:
        page=rpc("files",{"hidden":True,"offset":offset,"limit":120})
        names.extend(page["results"]);offset=page["next_offset"]
    assert len(names)==len(set(names)) and len([n for n in names if n.startswith("many/")])==800
    assert ".meta/info.txt" in names and ".codex/private.txt" not in names and "skip.txt" not in names
    assert ".meta/info.txt" not in rpc("files",{"glob":".meta/*"})["results"]
    passed("ignore, hidden directories, private paths and sorted pagination",files=len(names),ms=round((time.monotonic()-start)*1000))
    big=root/"big.txt";big.write_bytes(b"label\x0a"*250000+"终点\n".encode())
    assert rpc("workspace.read",{"path":"big.txt","start_line":250001})["lines"][0]["text"]=="终点"
    (root/"single.txt").write_text("x"*48000+" target",encoding="utf8")
    assert rpc("workspace.read",{"path":"single.txt"})["lines"][0]["clipped"]
    far=rpc("grep",{"path":".","glob":"single.txt","pattern":"target"})["results"][0]
    assert "target" in far["text"] and far["column"]==48002
    huge=root/"huge.txt"
    with huge.open("wb") as file:file.truncate((16<<20)+1)
    assert "invalid_file" in str(rpc("workspace.read",{"path":"huge.txt"},False))
    (root/"odd.txt").write_bytes(b"\xff\xfeQ")
    assert "UTF-16" in str(rpc("workspace.read",{"path":"odd.txt"},False))
    for text in ["../home/config.toml","utf-8.txt:ads",".codex/private.txt"]:
        assert "path_denied" in str(rpc("workspace.read",{"path":text},False))
    passed("long line clipping, 250001-line file, oversize rejection, malformed UTF-16, ADS and traversal")
    status["status"]="passed"
    (out/"workspace.json").write_text(json.dumps(status,ensure_ascii=False,indent=2),encoding="utf8")
if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    args=p.parse_args()
    drive(args.binary.resolve(strict=True),args.evidence.resolve())
