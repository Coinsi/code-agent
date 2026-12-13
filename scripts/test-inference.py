"""Exercise local embedding retrieval, cache invalidation and editable audio input."""
from pathlib import Path
import sys, json, shutil, subprocess, argparse, site, hashlib, time, os

def main(a):
    p=a.evidence.resolve()
    p.mkdir(parents=True,exist_ok=False)
    home=p/"home"; home.mkdir()
    pr=p/"project"; pr.mkdir()
    env={k:v for k,v in os.environ.items() if not k.upper().endswith(("_KEY","TOKEN","SECRET"))}
    cmd=[a.binary.resolve(strict=True),"--home",home,"-C",pr]
    data={"binary":hashlib.sha256(cmd[0].read_bytes()).hexdigest(),"tests":[],"hosted_model_calls":0}
    def save():
        (p/"models.json").write_text(json.dumps(data,ensure_ascii=False,indent=2),encoding="utf8")
    def passed(s):
        data["tests"].append(s);print("PASS",s,flush=True);save()
    def call(*parts,err=None):
        r=subprocess.run([*cmd,*parts],capture_output=True,timeout=230,env=env)
        if err:
            assert r.returncode!=0 and err in str(r.stdout+r.stderr),(r.returncode,r.stderr[:400],r.stdout[:400])
            return
        assert r.returncode==0,(r.returncode,r.stderr[:720],r.stdout[:430])
        return json.loads(r.stdout)
    config={"python":sys.executable}
    if a.user_packages:config["packages"]=site.getusersitepackages()
    paths={"documents":dict(config,directory=str(a.embedding.resolve(strict=True)),kind="embedding",cache=True),
           "dictation":dict(config,directory=str(a.speech.resolve(strict=True)),kind="speech")}
    registry=home/"models.json"
    registry.write_text(json.dumps(paths),encoding="utf8")
    call("local-models",err="policy_denied")
    (home/"config.toml").write_text('[tools]\nexecution="workspace_write"\napproval="strict"\n[sandbox]\nrequired=false\nnetwork=true\n[features]\nexec=true\n',encoding="utf8")
    assert all(v["available"] for v in call("local-models"))
    files={"travel.md":"A railroad train leaves the station every hour.\n","宠物.md":"A small dog is chasing a red ball on the lawn.\n","food.md":"An apple pie was baked in the oven.\n"}
    for file,content in files.items():(pr/file).write_bytes(content.encode("utf8"))
    q="草地上有一只小狗在追球"
    assert all(q not in s for s in files.values())
    call("local-search","documents",q,"../home/config.toml",err="path_denied")
    call("local-search","documents",q,*files,"food.md",err="duplicate file")
    passed("explicit opt-in, model availability, path bounds and duplicate source denial")
    def search(label,query=q,names=None):
        v=call("local-search","documents",query,*(names or files.keys()))
        data[label]=v;save()
        assert not v["remote"] and v["dimensions"]==384 and v["cost_usd"] is None
        return v
    r=search("cross_language")
    assert r["results"][0]["path"]=="宠物.md" and not r["results"][0]["exact"] and r["cached_passages"]==0
    assert all(row["sha256"]==hashlib.sha256((pr/row["path"]).read_bytes()).hexdigest() for row in r["results"])
    passed("real multilingual MiniLM ranks an English paragraph from a Chinese question")
    r=search("cache_hit","a red ball")
    assert r["cached_passages"]==3 and r["results"][0]["exact"]
    (pr/"宠物.md").write_bytes(b"Computer networks use the Internet Protocol.")
    r=search("changed","baked apple dessert")
    assert r["results"][0]["path"]=="food.md" and r["cached_passages"]==2 and "red ball" not in str(r)
    (pr/"food.md").unlink()
    call("local-search","documents",q,*files,err="os error")
    r=search("deleted","train",["travel.md","宠物.md"])
    assert len(r["results"])==2 and "food.md" not in str(r)
    assert call("clear-vectors","documents")["cleared"] and not list(home.rglob("vectors/documents.json"))
    passed("literal match, opt-in vector reuse, edit/delete invalidation and cache purge")
    for file,content in files.items():(pr/file).write_bytes(content.encode("utf8"))
    shutil.copyfile(a.wav,pr/"command.wav")
    call("transcribe","dictation","travel.md",err="invalid_audio")
    call("transcribe","dictation","command.wav","--expected-sha256","1"*64,err="source_changed")
    r=call("transcribe","dictation","command.wav","--language","en")
    data["speech"]=r;save()
    assert r["language"]=="en" and 0<r["duration"]<=300 and not r["remote"] and len(r["segments"])>=1
    assert all(w.lower() in r["text"].lower() for w in a.contains),r["text"]
    passed("real Whisper transcription of synthetic spoken instruction with timing and input revision")
    if a.browser:
        with open(p/"web.log","wb") as log:
            service=subprocess.Popen([*cmd,"ui","--no-open"],stdout=subprocess.PIPE,stderr=log,env=env)
            try:
                url=json.loads(service.stdout.readline())["url"]
                from urllib.parse import urlsplit
                from urllib.request import Request, build_opener, ProxyHandler
                from urllib.error import HTTPError
                import psutil
                u=urlsplit(url)
                opener=build_opener(ProxyHandler({}))
                def rpc(method,params=None,error=None):
                    req=Request("http://"+u.netloc+"/api",headers={"Authorization":"Bearer "+u.fragment,"Content-Type":"application/json"},
                                data=json.dumps({"version":1,"method":method,"params":params or {}}).encode())
                    try:
                        with opener.open(req,timeout=190) as res:
                            assert not error
                            return json.load(res)["result"]
                    except HTTPError as exc:
                        if error and error in exc.read().decode():return
                        raise
                def workers():
                    return [ch for ch in psutil.Process(service.pid).children(recursive=True)
                            if ch.name().lower().startswith("python") and "--frames" in ch.cmdline()]
                def stopped(ch):
                    try:ch.wait(9)
                    except psutil.NoSuchProcess:pass
                    assert not ch.is_running()
                def registry_ttl(secs):
                    for model in paths.values():
                        model["keep_alive_secs"]=secs
                    registry.write_text(json.dumps(paths),encoding="utf8")
                def voice(name):
                    return rpc("model.speech",{"model":"dictation","language":"en","path":name})
                def find(q):
                    return rpc("model.search",{"model":"documents","files":list(files),"query":q})
                registry_ttl(601)
                rpc("model.list",error="invalid local model registry")
                registry_ttl(60)
                r1=voice("command.wav")
                child,=workers()
                r2=voice("command.wav")
                assert not r1["reused"] and r2["reused"] and r2["text"]==r1["text"]==r["text"] and workers()==[child]
                s1=find(q)
                stopped(child)
                child,=workers()
                s2=find("baked apple dessert")
                assert not s1["reused"] and s2["reused"] and workers()==[child]
                assert s1["results"][0]["path"]=="宠物.md" and s2["results"][0]["path"]=="food.md"
                stats={"speech_ms":[r1["elapsed_ms"],r2["elapsed_ms"]],"embedding_ms":[s1["elapsed_ms"],s2["elapsed_ms"]]}
                data["pool"]=stats;save()
                print("reuse",stats,flush=True)
                assert rpc("model.release")["released"] and not rpc("model.release")["released"]
                stopped(child)
                passed("weights reused within one workbench, independent inputs, replacement, explicit release and process exit")
                registry_ttl(3)
                assert not find(q)["reused"]
                child,=workers()
                stopped(child)
                registry_ttl(90)
                assert not find(q)["reused"]
                child,=workers()
                config=home/"config.toml"
                previous=config.read_text(encoding="utf8")
                config.write_text(previous.replace("exec=true","exec=false"),encoding="utf8")
                assert not rpc("state")["host_exec"]
                stopped(child)
                config.write_text(previous,encoding="utf8")
                passed("idle timeout and policy change release the adapter process")
                subprocess.run(["node",Path(__file__).with_name("inference.cjs"),p,a.browser],input=url.encode(),timeout=440,check=True,env=env)
                child,=workers()
                service.kill();service.wait(20)
                stopped(child)
            finally:
                if service.poll() is None:service.terminate();service.wait(20)
        passed("desktop speech draft, mobile semantic selection, no prompt sent")
if __name__=="__main__":
    ap=argparse.ArgumentParser()
    for option in ("binary","evidence","embedding","speech","wav"):
        ap.add_argument("--"+option,type=Path,required=True)
    ap.add_argument("--user-packages",action="store_true")
    ap.add_argument("--browser")
    ap.add_argument("--contains",nargs="+",required=True)
    main(ap.parse_args())
