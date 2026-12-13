"""Runs inside a one-shot offline container. Only synthetic inputs and the local endpoint are visible."""
import base64,hashlib,http.server,json,os,secrets,subprocess,sys,threading,time,urllib.parse
from pathlib import Path

# The only channel is the Docker process's stdin/stdout. Children receive
# dedicated pipes. There is no network device or mount for the repository.
packet=json.loads(sys.stdin.buffer.readline())
project=Path("/tmp/project")
home=Path("/tmp/home")
home.mkdir()
project.mkdir()
os.chdir(project)
env={"PATH":"/usr/local/bin:/usr/bin:/bin","HOME":str(home),"LANG":"C.UTF-8","LC_ALL":"C.UTF-8","NO_PROXY":"127.0.0.1","no_proxy":"127.0.0.1",
     "GIT_CONFIG_GLOBAL":os.devnull,"GIT_CONFIG_NOSYSTEM":"1","GIT_TERMINAL_PROMPT":"0","GIT_AUTHOR_DATE":"2025-01-01T00:00:00+0000",
     "GIT_COMMITTER_DATE":"2025-01-01T00:00:00+0000","TERM":"dumb","NO_COLOR":"1"}
def write(mapping):
    for file,value in mapping.items():
        p=project/file
        assert p.resolve().is_relative_to(project)
        p.parent.mkdir(parents=True,exist_ok=True)
        p.write_bytes(value.encode())
def git(*args):
    return subprocess.check_output(["git","-c","user.name=Fixture","-c","user.email=fixture@example.invalid","-c","core.autocrlf=false",
        "-c","core.hooksPath=/dev/null","-c","core.fsmonitor=false","-c","commit.gpgsign=false","-c","core.quotePath=false",*args],
        stdin=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=8,env=env).decode().strip()
def snapshot():
    snap={}
    for d,dirs,files in os.walk(project):
        if Path(d)==project:dirs[:]=[k for k in dirs if k!=".git"]
        for child in [*dirs,*files]:
            if (Path(d)/child).is_symlink():raise ValueError("unexpected link")
        for file in files:
            f=Path(d)/file
            if not f.is_file() or f.stat().st_size>262144 or len(snap)>=80:raise ValueError("unexpected output")
            data=f.read_bytes()
            try:value=data.decode("utf8")
            except UnicodeDecodeError:
                # Keep generated binary files visible to the changed-file contract.
                value={"base64":base64.b64encode(data).decode("ascii")}
            snap[f.relative_to(project).as_posix()]=value
    if len(json.dumps(snap))>1048576:raise ValueError("oversize tree")
    return snap
def send(v):
    print(json.dumps(v,ensure_ascii=True,separators=(",",":")),flush=True)

write({**packet["files"],"LOCAL.txt":"unchanged\n"})
git("init","-q","-b","main")
git("add","--all")
git("commit","-qm",packet["key"])
head=git("rev-parse","HEAD")
write({**packet["before"],"LOCAL.txt":"private draft\n"})
initial=snapshot()
token=secrets.token_urlsafe(32)
lock=threading.Lock()
class Relay(http.server.BaseHTTPRequestHandler):
    protocol_version="HTTP/1.0"
    def log_message(self,*_):pass
    def do_GET(self):
        if urllib.parse.urlsplit(self.path).path=="/v1/models":
            self.send_response(200)
            self.send_header("Content-Type","application/json")
            self.end_headers()
            self.wfile.write(b'{"object":"list","data":[{"object":"model","id":"qwen3-local"}]}')
        else:self.send_error(404)
    def do_POST(self):
        path=urllib.parse.urlsplit(self.path).path
        if path not in ("/v1/responses","/v1/messages","/v1/messages/count_tokens","/v1/chat/completions"):
            self.send_error(404)
            return
        if self.headers.get("Authorization")!="Bearer "+token and self.headers.get("x-api-key")!=token:
            self.send_error(403)
            return
        size=int(self.headers.get("Content-Length",0))
        if size<=0 or size>2<<20 or self.headers.get("Content-Encoding") not in (None,"identity"):
            self.send_error(413)
            return
        data=json.loads(self.rfile.read(size))
        with lock:
            send({"request":path,"body":data})
            response=json.loads(sys.stdin.buffer.readline())
        self.send_response(response["status"])
        self.send_header("Content-Type",response["content_type"])
        self.send_header("Cache-Control","no-store")
        self.end_headers()
        self.wfile.write(base64.b64decode(response["data"]))
server=http.server.ThreadingHTTPServer(("127.0.0.1",0),Relay)
threading.Thread(target=server.serve_forever,daemon=True).start()
url="http://127.0.0.1:"+str(server.server_port)
prompt=packet["prompt"]
binary=packet["client"]
if binary=="claude":
    env.update(ANTHROPIC_BASE_URL=url,ANTHROPIC_API_KEY=token,CLAUDE_CONFIG_DIR=str(home/".claude"),CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
               DISABLE_AUTOUPDATER="1",DISABLE_TELEMETRY="1",DISABLE_ERROR_REPORTING="1",CLAUDE_CODE_MAX_OUTPUT_TOKENS="1200",MAX_THINKING_TOKENS="0")
    tools="Read,Glob,Grep"+(",Edit,Write" if packet["writable"] else "")
    cmd=["/opt/ref/claude","--bare","--model","qwen3-local","--tools",tools,"--allowedTools",tools,"--permission-mode","dontAsk",
        "--disable-slash-commands","--strict-mcp-config","--no-session-persistence","--output-format","stream-json","--verbose","--max-turns","10","--print",prompt]
elif binary=="codex":
    env.update(CODEX_HOME=str(home/".codex"),CODEAGENT_LOCAL_ACCESS=token)
    (home/".codex").mkdir()
    conf=['model="qwen3-local"','model_context_window=16384','model_provider="local_eval"','model_providers.local_eval.name="Local eval"',
          'model_providers.local_eval.base_url="'+url+'/v1"','model_providers.local_eval.env_key="CODEAGENT_LOCAL_ACCESS"',
          'model_providers.local_eval.wire_api="responses"','model_providers.local_eval.supports_websockets=false',
          'model_providers.local_eval.stream_max_retries=0','model_providers.local_eval.request_max_retries=0',
          'approval_policy="never"','web_search="disabled"','features.shell_snapshot=false','features.multi_agent=false','features.apps=false',
          'features.memories=false','features.plugins=false','features.remote_models=false','features.unified_exec=false',
          'check_for_update_on_startup=false','analytics.enabled=false']
    # The isolation boundary here is a disposable, non-root, read-only,
    # network-none Docker jail with no host bind mounts. Nested user
    # namespaces are unavailable. Never execute this option on the host.
    assert os.getuid()==65534 and Path("/.dockerenv").is_file()
    assert set(os.listdir("/sys/class/net"))=={"lo"} and os.statvfs("/").f_flag & os.ST_RDONLY
    assert "CapEff:\t0000000000000000" in Path("/proc/self/status").read_text()
    cmd=["/opt/ref/codex-exec","--json","--ephemeral","--ignore-user-config","--skip-git-repo-check","--sandbox","danger-full-access"]
    for opt in conf:cmd.extend(["-c",opt])
    cmd.append(prompt)
elif binary=="codeagent":
    agent=home/"codeagent"
    env["CODEAGENT_LOCAL_ACCESS"]=token
    agent.mkdir()
    policy='workspace_write' if packet["writable"] else 'read_only'
    (agent/"config.toml").write_text(f'''[provider]
model="qwen3-local"
api_key_env="CODEAGENT_LOCAL_ACCESS"
context_window=16384
concise_instructions=true
protocol="chat_completions"
base_url="{url}/v1"
stream=true
[tools]
execution="{policy}"
approval="never"
[sandbox]
required=false
network=false
[features]
patch={str(packet["writable"]).lower()}
exec=false
''')
    tools="read_file,list_dir,search_files"+(",edit_file,edit_files" if packet["writable"] else "")
    cmd=["/opt/ref/codeagent","--home",str(agent),"-C",str(project),packet["mode"],prompt,"--timeout-secs","180",
         "--max-tool-calls","9","--max-tokens","100000","--only-tool",tools,"--format","ndjson"]
else:raise ValueError("unknown client")
begin=time.monotonic()
p=subprocess.Popen(cmd,stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env,stdin=subprocess.DEVNULL,start_new_session=True)
try:
    stdout,err=p.communicate(timeout=180)
except subprocess.TimeoutExpired:
    os.killpg(p.pid,9)
    stdout,err=p.communicate(timeout=4)
elapsed=time.monotonic()-begin
def cleaned(data,n):
    return data[-n:].decode("utf8","replace").replace(token,"[ephemeral]")
server.shutdown()
send({"outcome":True,"exit":p.returncode,"time_seconds":round(elapsed,3),"before":initial,"after":snapshot(),
      "git_head":head,"unchanged_head":git("rev-parse","HEAD")==head,"stdout":cleaned(stdout,512000),"stderr":cleaned(err,8000)})
