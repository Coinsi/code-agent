"""POSIX OpenSSH worker. Reads one immutable JSON snapshot and watches stdin.
This is a temporary working directory on a trusted execution host, not a sandbox.
"""
import base64,hashlib,json,os,pathlib,selectors,signal,stat,subprocess,sys,tempfile,time

def send(data):
    print(json.dumps(data,ensure_ascii=True,separators=(",",":")),flush=True)

def read_artifact(root,name,remaining):
    # Never dereference a symlink planted by a tool or follow a directory outside this run.
    parent=os.open(root,os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW)
    try:
        parts=name.split("/")
        for part in parts[:-1]:
            child=os.open(part,os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW,dir_fd=parent)
            os.close(parent)
            parent=child
        fd=os.open(parts[-1],os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK,dir_fd=parent)
        with os.fdopen(fd,"rb") as f:
            st=os.fstat(fd)
            if not stat.S_ISREG(st.st_mode) or st.st_nlink!=1 or st.st_size>remaining:
                raise ValueError("expected a regular single-link file within output limit")
            data=f.read(remaining+1)
            if len(data)>remaining:raise ValueError("output too large")
            return data
    finally:
        os.close(parent)

def execute(root,req):
    for item in req["inputs"]:
        p=root/item["name"]
        p.parent.mkdir(parents=True,exist_ok=True)
        raw=base64.b64decode(item["base64"],validate=True)
        if hashlib.sha256(raw).hexdigest()!=item["sha256"]:raise ValueError("digest mismatch")
        with p.open("xb") as f:f.write(raw)
    env={"HOME":str(root),"TMPDIR":str(root),"PATH":"/usr/local/bin:/usr/bin:/bin","LC_ALL":"C.UTF-8","LANG":"C.UTF-8"}
    deadline=time.monotonic()+req["seconds"]
    reason=None
    streams=[bytearray(),bytearray()]
    over=[False,False]
    child=subprocess.Popen(req["argv"],cwd=root,env=env,stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,stderr=subprocess.PIPE,start_new_session=True,close_fds=True)
    def kill():
        if child.returncode is not None:return
        try:os.killpg(child.pid,signal.SIGKILL)
        except ProcessLookupError:pass
    signal.signal(signal.SIGHUP,lambda *_:kill())
    signal.signal(signal.SIGTERM,lambda *_:kill())
    try:
        send({"kind":"started","version":1,"id":req["id"]})
        with selectors.DefaultSelector() as sel:
            for n,stream in enumerate((child.stdout,child.stderr,sys.stdin.buffer)):
                sel.register(stream,selectors.EVENT_READ,n)
            while True:
                if time.monotonic()>deadline and not reason:
                    reason="timeout"
                    kill()
                for key,_ in sel.select(.08):
                    idx=key.data
                    if idx==2:
                        sel.unregister(key.fileobj)
                        if not reason:reason="cancelled"
                        kill()
                        continue
                    block=os.read(key.fd,32768)
                    if not block:
                        sel.unregister(key.fileobj)
                        continue
                    size=max(0,1048576-len(streams[idx]))
                    streams[idx].extend(block[:size])
                    if len(block)>size:over[idx]=True
                # Leave the process unreaped while signalling its group. This
                # keeps the PID reserved until descendant streams are closed.
                if os.waitid(os.P_PID,child.pid,os.WEXITED|os.WNOWAIT|os.WNOHANG):
                    kill()
                    if all(k.data==2 for k in sel.get_map().values()):break
                    if time.monotonic()>deadline+2:raise RuntimeError("pipe did not close")
    finally:
        kill()
        signal.signal(signal.SIGHUP,signal.SIG_IGN)
        signal.signal(signal.SIGTERM,signal.SIG_IGN)
        child.wait(timeout=3)
        child.stdout.close()
        child.stderr.close()
    status=reason or ("completed" if child.returncode==0 else "failed")
    outputs=[]
    if status=="completed":
        left=8388608
        for name in req["outputs"]:
            data=read_artifact(root,name,left)
            left-=len(data)
            outputs.append({"name":name,"sha256":hashlib.sha256(data).hexdigest(),"base64":base64.b64encode(data).decode("ascii")})
    return {"version":1,"id":req["id"],"kind":"result","status":status,"exit":child.returncode,
            "stdout":base64.b64encode(streams[0]).decode("ascii"),"stderr":base64.b64encode(streams[1]).decode("ascii"),
            "clipped":over,"outputs":outputs}

os.umask(0o077)
req=json.loads(sys.stdin.buffer.readline(12582912))
try:
    with tempfile.TemporaryDirectory(prefix="codeagent-",dir="/tmp") as d:
        result=execute(pathlib.Path(d),req)
except Exception as e:
    result={"version":1,"id":req["id"],"kind":"result","status":"failed","outputs":[],"error":type(e).__name__}
send(result)
