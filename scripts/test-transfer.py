"""Transfer acceptance via the product CLI and visible workbench.
The only network calls go to one ephemeral loopback sshd and a local stub.
A test runtime receives a disposable public key. No host mounts or user SSH config.
"""
import argparse,base64,contextlib,hashlib,http.server,io,json,os,secrets,shutil,socket,socketserver,subprocess,sys,tempfile,threading,time,uuid
from pathlib import Path

def sha(b):return hashlib.sha256(b).hexdigest()
def write(path,obj):
    if isinstance(obj,bytes):path.write_bytes(obj);return
    path.write_text(obj if isinstance(obj,str) else json.dumps(obj,ensure_ascii=False,indent=2),encoding="utf-8")
def free():
    with socket.socket() as s:
        s.bind(("127.0.0.1",0))
        return s.getsockname()[1]


# Docker Desktop can suppress port publication for internal-only networks.
# Forward one localhost TCP socket to the network-none sshd over docker exec.
RELAY="""
import os,socket,sys,threading
s=socket.create_connection(('127.0.0.1',2222),5)
s.settimeout(None)
def upstream():
    try:
        while data:=os.read(0,65536):s.sendall(data)
        s.shutdown(socket.SHUT_WR)
    except OSError:pass
threading.Thread(target=upstream,daemon=True).start()
while data:=s.recv(65536):
    sys.stdout.buffer.write(data)
    sys.stdout.buffer.flush()
"""
class SshRelay(socketserver.BaseRequestHandler):
    def handle(self):
        child=subprocess.Popen(["docker","exec","-i",self.server.container,"python3","-I","-u","-c",RELAY],stdin=subprocess.PIPE,stdout=subprocess.PIPE,bufsize=0)
        def upstream():
            try:
                while b:=self.request.recv(32768):
                    child.stdin.write(b)
            except OSError:pass
            finally:child.stdin.close()
        t=threading.Thread(target=upstream,daemon=True)
        t.start()
        try:
            while b:=child.stdout.read(32768):self.request.sendall(b)
        finally:
            with contextlib.suppress(OSError):self.request.shutdown(socket.SHUT_RDWR)
            t.join(3)
            try:child.wait(6)
            except subprocess.TimeoutExpired:child.kill();child.wait()

@contextlib.contextmanager
def sshd(image):
    name="codeagent-ssh-"+uuid.uuid4().hex
    def dock(*args,check=True):
        return subprocess.run(["docker",*args],check=check,capture_output=True,timeout=45).stdout.decode().strip()
    with tempfile.TemporaryDirectory(prefix="runner fixture ") as temp:
        key=Path(temp)/"private"
        subprocess.run([shutil.which("ssh-keygen"),"-t","ed25519","-C","test","-N","","-q","-f",key],timeout=20,check=True,capture_output=True)
        network="none"
        relay=None
        p=None
        try:
            p=subprocess.Popen(["docker","run","--pull=never","--network",network,"--rm","-i","--name",name,
                "--read-only","--tmpfs","/run:rw,nosuid,nodev,size=12m",
                "--tmpfs","/tmp:rw,nosuid,nodev,size=32m,mode=1777","--cpus","1","--memory","240m","--pids-limit","40",image],
                 stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
            p.stdin.write(key.with_suffix(".pub").read_bytes());p.stdin.close()
            line=p.stdout.readline()
            if not line:raise RuntimeError(p.stderr.read(1200))
            host=json.loads(line)["key"]
            time.sleep(.3)
            if p.poll() is not None:raise RuntimeError(p.stderr.read(2000))
            relay=socketserver.ThreadingTCPServer(("127.0.0.1",0),SshRelay)
            relay.daemon_threads=True
            relay.container=name
            threading.Thread(target=relay.serve_forever,daemon=True).start()
            port=relay.server_address[1]
            known=Path(temp)/"known_hosts"
            write(known,"[127.0.0.1]:"+str(port)+" "+host+"\n")
            server={"ssh":shutil.which("ssh"),"user":"project","host":"127.0.0.1","port":port,"identity":str(key),
                    "known_hosts":str(known),"timeout_secs":45,"ports":[17531]}
            yield server,name
        finally:
            if p is not None:
                dock("stop","-t","1",name,check=False)
                p.wait(20)
            if relay:relay.shutdown();relay.server_close()

class Gateway(http.server.BaseHTTPRequestHandler):
    def log_message(self,*args):pass
    def send(self,data):
        raw=json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Type","application/json")
        self.send_header("Content-Length",str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)
    def auth(self):
        assert self.headers.get("Authorization")=="Bearer "+self.server.key
    def do_POST(self):
        self.auth()
        assert self.path=="/v1/jobs"
        r=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        body=base64.b64decode(r["base64"],validate=True)
        assert r["input_sha256"]==sha(body) and r["version"]==1 and r["max_microusd"]==50000
        id=r["id"]
        assert str(uuid.UUID(id))==id==self.headers["Idempotency-Key"]
        assert id not in self.server.items
        self.server.items[id]=r["profile"]
        if r["profile"]=="redirect":
            self.send_response(307);self.send_header("Location","/other");self.end_headers();return
        self.send({"id":id,"version":1,"status":"queued"})
    def do_GET(self):
        self.auth()
        id=self.path.split("/")[-1];kind=self.server.items[id]
        res={"version":1,"id":id,"status":"completed","microusd":10999}
        if kind=="waiting":res.update(status="running",progress=33)
        elif kind=="denied":res.update(status="failed",microusd=0)
        elif kind=="over":res.update(microusd=70000)
        elif kind=="missing":del res["microusd"]
        if res["status"]=="completed":
            data=b"Media fixture\n"
            res.update(output_type="text/plain",sha256=sha(data) if kind!="tamper" else "bad",base64=base64.b64encode(data).decode())
        self.send(res)
    def do_DELETE(self):
        self.auth()
        id=self.path.split("/")[-1]
        assert self.server.items[id]=="waiting"
        self.server.cancelled.add(id)
        self.send({"id":id,"version":1,"status":"cancelled","microusd":103})

def main(a):
    home=a.evidence/"home";root=a.evidence/"project";binary=a.binary.resolve()
    a.evidence.mkdir(parents=True,exist_ok=False);home.mkdir();root.mkdir()
    report={"tests":[],"binary":sha(binary.read_bytes()),"external_services":0,"actual_charges":0,"media_gateway":"loopback fixture only"}
    def passed(title):
        report["tests"].append(title);write(a.evidence/"results.json",report);print("PASS",title,flush=True)
    env={k:v for k,v in os.environ.items() if k.upper() not in ("OPENAI_API_KEY","ANTHROPIC_API_KEY","CODEAGENT_API_KEY","SSH_AUTH_SOCK")}
    env["CODEAGENT_MEDIA_FIXTURE"]=secrets.token_urlsafe(32)
    env["NO_PROXY"]="127.0.0.1,localhost"
    cmd=[binary,"--home",home,"-C",root]
    def invoke(*args,exit=0,error=None,raw=False):
        p=subprocess.run([*cmd,*args],env=env,capture_output=True,timeout=115)
        assert env["CODEAGENT_MEDIA_FIXTURE"].encode() not in p.stderr+p.stdout
        if error:
            assert p.returncode!=0 and error in (p.stdout+p.stderr).decode(errors="replace"),(p.stdout[:300],p.stderr[:380])
            return
        assert p.returncode==exit,(args[:4],p.returncode,p.stdout[-900:],p.stderr[:800])
        return p.stdout if raw else json.loads(p.stdout)
    def preview(*params):
        r=invoke("transfer",*params)
        assert r["status"]=="approval_required" and len(r["scope_sha256"])==64
        return r
    def execute(*params,exit=0):
        key=preview(*params)["scope_sha256"]
        r=invoke("transfer",*params,"--approve",key,exit=exit)
        assert r==invoke("transfers","status",r["id"])
        return r
    def artifact(r,index=0):
        file=r["outputs"][index]
        b=invoke("artifact","get",file["sha256"],raw=True)
        assert sha(b)==file["sha256"] and len(b)==file["bytes"]
        return b
    @contextlib.contextmanager
    def start(*params):
        key=preview(*params)["scope_sha256"]
        p=subprocess.Popen([*cmd,"transfer",*params,"--approve",key],stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env)
        try:
            deadline=time.monotonic()+50
            while time.monotonic()<deadline and p.poll() is None:
                items=invoke("transfers","list")
                ready=[x for x in items if x["request"]["name"]==params[1] and x["status"]=="running" and x["phase"]=="running"]
                if ready:
                    yield ready[0]["id"],p;break
                time.sleep(.25)
            else:
                if p.poll() is not None:raise RuntimeError(p.communicate())
                raise RuntimeError("job did not become ready")
        finally:
            if p.poll() is None:p.terminate();p.wait(10)
    write(root/"calc.py","print('ok')\n")
    write(root/"notes.txt","Hello from CodeAgent\n")
    config='[provider]\nmodel="local"\nbase_url="http://127.0.0.1:1/v1"\n[tools]\nexecution="workspace_write"\napproval="strict"\n[sandbox]\nrequired=false\nnetwork=true\n[features]\nexec=true\npatch=true\n'
    invoke("transfers","ssh",error="policy_denied")
    write(home/"config.toml",config)
    passed("no host access by default")
    if not a.no_ssh:
        with sshd(a.image) as (server,name):
            script="""from pathlib import Path
import os,sys,hashlib
assert {x.name for x in Path().iterdir()}=={'notes.txt','source data'}
assert 'CODEAGENT_MEDIA_FIXTURE' not in os.environ and 'SSH_AUTH_SOCK' not in os.environ
assert sys.argv[-1]=='x ; echo error'
Path('result.txt').write_bytes(Path('notes.txt').read_bytes().upper())
Path('nested').mkdir()
Path('nested/raw.bin').write_bytes(Path('source data/中文.txt').read_bytes())
print('worker-ready')
"""
            service="""import socket,time
s=socket.socket()
s.bind(('127.0.0.1',17531));s.listen()
c,addr=s.accept()
c.sendall(b'service-ready\\n')
c.close()
time.sleep(80)
"""
            def runner(source):return {**server,"argv":["/usr/bin/python3","-I","-B","-c",source,"x ; echo error"]}
            hosts={"build":runner(script),"forward":runner(service),
              "reject":runner("import sys; print('expected failure',file=sys.stderr);sys.exit(17)"),
              "unsafe":runner("import os;os.symlink('notes.txt','result.txt')"),
              "timeout":dict(runner("import time;time.sleep(50)"),timeout_secs=4)}
            write(home/"runners.json",hosts)
            assert all(x["available"] for x in invoke("transfers","ssh"))
            old="原始素材🌈".encode()*12000
            (root/"source data").mkdir()
            write(root/"source data/中文.txt",old)
            write(root/"private.md","must not transfer")
            plan={"version":1,"inputs":["notes.txt","source data/中文.txt"],"outputs":["result.txt","nested/raw.bin"]}
            path=root/"ssh.json";write(path,plan)
            args=["ssh","build",path.name]
            v=preview(*args)
            assert len(v["preview"]["inputs"])==2 and v["preview"]["host"].startswith("project@127.0.0.1")
            key=v["scope_sha256"]
            write(root/"notes.txt","new version")
            invoke("transfer",*args,"--approve",key,error="approval_expired")
            write(root/"notes.txt","Hello from CodeAgent\n")
            hosts["build"]["argv"][-1]="different";write(home/"runners.json",hosts)
            invoke("transfer",*args,"--approve",key,error="approval_expired")
            hosts["build"]=runner(script);write(home/"runners.json",hosts)
            assert invoke("transfers","list")==[]
            r=invoke("transfer",*args,"--approve",key)
            assert r["status"]=="completed" and r["exit"]==0 and r["contact"]=="confirmed"
            assert r["host"]==v["preview"]["host"] and r["stdout"]["text"].strip()=="worker-ready"
            assert artifact(r)==(root/"notes.txt").read_bytes().upper() and artifact(r,1)==old
            assert not (root/"result.txt").exists()
            invoke("transfer",*args,"--approve",key,error="approval_expired")
            passed("real OpenSSH private key, host verification, literal argv, Unicode, input hashes, selected files only and verified output artifacts")
            passed("single-use, versioned manifest and command approval, no direct writes to the original project")
            for test in [dict(plan,inputs=["../outside"]),dict(plan,inputs=[".env"]),dict(plan,outputs=["/etc/passwd"]),dict(plan,forward={"local":30001,"remote":17532})]:
                write(path,test);invoke("transfer",*args,error="denied")
            write(path,plan)
            secret=Path(server["known_hosts"]);saved=secret.read_bytes()
            write(secret,"# no trusted host key\n")
            bad=execute(*args,exit=1)
            assert bad["status"]=="failed" and bad["contact"]=="not_started" and not bad["outputs"],bad
            write(secret,saved)
            passed("unlisted destination, private name, traversal, output escape and unknown server key refused")
            write(path,dict(plan,outputs=["result.txt"]))
            r=execute("ssh","unsafe",path.name,exit=1)
            assert not r["outputs"] and r["status"]=="failed"
            r=execute("ssh","reject",path.name,exit=17)
            assert r["status"]=="failed" and r["exit"]==17 and "expected failure" in r["stderr"]["text"]
            r=execute("ssh","timeout",path.name,exit=124)
            assert r["contact"]=="confirmed" and r["status"]=="timeout"
            passed("symlink output blocked, exit status and stderr retained, controlled remote timeout")
            local=free()
            write(path,dict(version=1,inputs=[],outputs=[],forward={"local":local,"remote":17531}))
            with start("ssh","forward",path.name) as (id,p):
                with socket.create_connection(("127.0.0.1",local),timeout=8) as s:
                    assert s.recv(128)==b"service-ready\n"
                assert invoke("transfers","cancel",id)["status"]=="stopping"
                out,err=p.communicate(timeout=18)
                assert p.returncode==130,(p.returncode,out,err)
                r=json.loads(out)
                assert r["status"]=="cancelled" and r["contact"]=="confirmed"
            with socket.socket() as s:
                s.settimeout(2)
                assert s.connect_ex(("127.0.0.1",local))!=0
            tmp=subprocess.check_output(["docker","exec",name,"ls","-A","/tmp"],timeout=15)
            assert not tmp,tmp
            passed("actual allowlisted loopback forward, cross-process cancellation, confirmed cleanup of temporary remote directory and port")
            write(path,plan)
    if a.no_media:return
    with http.server.ThreadingHTTPServer(("127.0.0.1",0),Gateway) as server:
        server.key=env["CODEAGENT_MEDIA_FIXTURE"]
        server.items={};server.cancelled=set()
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            from pypdf import PdfReader
            from PIL import Image
            import reportlab
            py=sys.executable
            packages=str(Path(reportlab.__file__).resolve().parents[1])
            preset=Path(__file__).resolve().parents[1]/"examples"/"converters"/"document.py"
            ffmpeg=shutil.which("ffmpeg")
            assert ffmpeg
            commands={"pdf":{"command":py,"args":["-I","-B",str(preset),"pdf",packages]},
              "extract":{"command":py,"args":["-I","-B",str(preset),"extract",packages]},
              "image":{"command":ffmpeg,"args":["-hide_banner","-loglevel","error","-protocol_whitelist","pipe","-f","image2pipe","-i","pipe:0","-vf","scale=160:90","-frames:v","1","-c:v","png","-f","image2pipe","pipe:1"]},
              "clip":{"command":ffmpeg,"args":["-hide_banner","-loglevel","error","-protocol_whitelist","pipe","-f","image2pipe","-i","pipe:0","-vf","loop=loop=11:size=1:start=0,format=yuv420p","-frames:v","12","-r","12","-an","-c:v","libx264","-f","mp4","-movflags","frag_keyframe+empty_moov","pipe:1"]}}
            write(home/"integrations.json",commands)
            def local(name,ext,mime):
                return {"accepts":[ext],"integration":name,"timeout_secs":40,"resources":[str(preset)] if name in ("pdf","extract") else [],"output_type":mime}
            profiles={"pdf":local("pdf","txt","application/pdf"),"extract":local("extract","pdf","text/plain"),
                      "thumbnail":local("image","png","image/png"),"video":local("clip","png","video/mp4")}
            for key in ["async","over","waiting","denied","missing","tamper","redirect"]:
                profiles[key]={"gateway":f"http://127.0.0.1:{server.server_port}/v1","token_env":"CODEAGENT_MEDIA_FIXTURE",
                    "max_microusd":50000,"accepts":["txt"],"timeout_secs":60,"output_type":"text/plain"}
            write(home/"media.json",profiles)
            Image.new("RGB",(480,270),"#1d7869").save(root/"frame.png")
            assert all(x["available"] for x in invoke("transfers","media"))
            r=execute("media","pdf","notes.txt")
            pdf=artifact(r)
            assert "Hello from CodeAgent" in PdfReader(io.BytesIO(pdf)).pages[0].extract_text()
            assert r["cost_usd"] is None and r["charge_status"]=="local_unpriced"
            write(root/"source.pdf",pdf)
            assert b"Hello from CodeAgent" in artifact(execute("media","extract","source.pdf"))
            passed("actual text to PDF conversion and PDF text extraction using opt-in local programs")
            png=artifact(execute("media","thumbnail","frame.png"))
            assert Image.open(io.BytesIO(png)).size==(160,90)
            v=execute("media","video","frame.png")
            video=artifact(v)
            assert v["outputs"][0]["mime"]=="video/mp4" and video[4:8]==b"ftyp"
            subprocess.run([ffmpeg,"-loglevel","error","-i","pipe:0","-frames:v","1","-f","null","-"],input=video,check=True,timeout=20)
            passed("real FFmpeg image resize and MP4 encode with first frame decode")
            args=["media","async","notes.txt"]
            view=preview(*args)
            assert view["preview"]["cost_limit_usd"]==0.05 and not server.items
            profiles["async"]["max_microusd"]=70000
            write(home/"media.json",profiles)
            invoke("transfer",*args,"--approve",view["scope_sha256"],error="approval_expired")
            assert not server.items
            profiles["async"]["max_microusd"]=50000
            write(home/"media.json",profiles)
            r=execute(*args)
            assert r["cost_usd"]==0.010999 and r["charge_status"]=="provider_reported" and artifact(r)==b"Media fixture\n"
            passed("loopback async submission, polling, verified result, user price binding, cost and idempotency")
            for key,expected in [("over","disputed"),("denied","provider_reported"),("missing","unknown"),("tamper","provider_reported"),("redirect","unknown")]:
                r=execute("media",key,"notes.txt",exit=1)
                assert r["charge_status"]==expected and not r["outputs"],r
                if key=="redirect":assert r["status"]=="unknown"
            passed("overcharge, missing usage, rejection, wrong content hash and redirect cannot publish artifacts")
            with start("media","waiting","notes.txt") as (id,p):
                invoke("transfers","cancel",id)
                out,err=p.communicate(timeout=18)
                assert p.returncode==130 and id in server.cancelled and json.loads(out)["cost_usd"]==.000103,(out,err)
            assert all(env["CODEAGENT_MEDIA_FIXTURE"].encode() not in p.read_bytes() for p in home.rglob("*.json"))
            passed("acknowledged provider cancellation with charge, private access token absent from stored states")
            if not a.no_browser:
                p=subprocess.Popen([*cmd,"ui","--no-open"],stdout=subprocess.PIPE,env=env)
                try:
                    url=json.loads(p.stdout.readline())["url"]
                    q=subprocess.run(["node",str(Path(__file__).with_name("transfer.cjs")),a.evidence,a.browser],input=url,capture_output=True,text=True,
                        encoding="utf8",errors="replace",timeout=280,env=env)
                    if q.returncode:
                        import re
                        raise RuntimeError(re.sub(r"[a-f0-9]{64}","[private]",q.stderr[-1400:]))
                    p.wait(30)
                    passed("Chromium file review, charge disclosure, progress, verified PDF download, cancellation and mobile layout")
                finally:
                    if p.poll() is None:p.terminate();p.wait()
        finally:server.shutdown()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))
    p.add_argument("--no-browser",action="store_true")
    p.add_argument("--no-ssh",action="store_true")
    p.add_argument("--no-media",action="store_true")
    p.add_argument("--image",default="codeagent-ssh-test:debian12")
    a=p.parse_args();a.evidence=a.evidence.resolve();main(a)
