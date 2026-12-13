"""From a new private home to a real, approved edit, restart and resume."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import subprocess
import time
from urllib.parse import urlsplit
from urllib.request import Request, build_opener, ProxyHandler
from urllib.error import HTTPError

import psutil
from local_model import save, sha, environment


@contextlib.contextmanager
def launch(cmd, env, kill_model=False, kill_parent=False):
    proc = subprocess.Popen(cmd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    children = []
    try:
        first = proc.stdout.readline().decode("utf8")
        info = json.loads(first)
        if "url" not in info:
            raise AssertionError(info)
        children = psutil.Process(proc.pid).children(recursive=True)
        assert any(p.name().startswith("llama-server") for p in children)
        yield info["url"], children
        if kill_parent:
            proc.kill()
            assert proc.wait(35)!=0
        elif kill_model:
            assert proc.wait(40) != 0
            assert b"local_model_exited" in proc.stdout.read()
        else:
            assert proc.wait(40) == 0
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(30)
        proc.stdout.close()
        proc.stderr.close()
        _, live = psutil.wait_procs(children, timeout=10)
        assert not [child for child in live if child.status()!=psutil.STATUS_ZOMBIE], "orphaned model process"


def run(a):
    out, binary, model, server = [Path(p).resolve() for p in (a.evidence, a.binary, a.model, a.server)]
    out.mkdir(parents=True, exist_ok=False)
    home, project = out/"home", out/"project"
    project.mkdir()
    target = project/"calc.py"
    target.write_bytes(b"def add(a, b):\n    return a - b\n")
    original = target.read_bytes()
    checkpoints = []
    result = {"schema":1,"binary_sha256":sha(binary),"model_sha256":sha(model),"runner_sha256":sha(server),
              "checks":checkpoints,"service":"local GGUF, real model, no hosted calls", "status":"running"}
    def passed(what):
        print("PASS",what,flush=True)
        checkpoints.append(what)
        save(out/"first-run.json",result)
    env = environment()
    marker = "hidden-from-tools-and-config"
    env["CODEAGENT_TEST_OLD_TOKEN"] = marker
    base = [binary,"-C",project,"--home",home,"local","--no-open","--server",server,"--model",model,"--device",a.device]
    if a.projector:
        base.extend(["--projector",a.projector.resolve()])
    if os.name=="nt":
        env["CODEAGENT_TEST_PLATFORM"] = "windows"
    for path, data, error in [
        (home/"policy.toml",'version=1\nmax_execution="read_only"',"policy_denied"),
        (home/"config.toml",'[tools]\nexecution="read_only"',"policy_denied"),
        (home/"config.toml",'[sandbox]\nrequired=true',"policy_denied"),
        (project/".codeagent"/"config.toml",'[provider]\nbase_url="https://example.invalid/v1"',"project configuration")
    ]:
        path.parent.mkdir(exist_ok=True)
        path.write_text(data,encoding="utf8")
        denied = subprocess.run(base+["--edit"],env=env,timeout=120,capture_output=True)
        assert denied.returncode and error in denied.stdout.decode("utf8"), denied.stdout[-560:]
        path.unlink()
    passed("policy ceiling, read-only, explicit sandbox, project provider redirection rejected")
    def invoke(method, p=None, extra=None, error=None):
        headers = {"Content-Type": "application/json", "Authorization": "Bearer "+parts.fragment}
        headers.update(extra or {})
        try:
            with build_opener(ProxyHandler({})).open(Request(endpoint, data=json.dumps(
                {"version":1, "method":method, "params":p or {}}).encode(), headers=headers), timeout=35) as res:
                data=json.load(res)
            assert not error, (method, error, data)
            return data["result"]
        except HTTPError as exc:
            message=exc.read().decode("utf-8")
            if isinstance(error, int) and error==exc.code or isinstance(error, str) and error in message:
                return message
            raise AssertionError((method, exc.code, message)) from None

    def poll(task, until="result", limit=200):
        end = time.monotonic()+limit
        while time.monotonic()<end:
            page=invoke("run.events", {"id":task["id"]})
            if page[until] or page["result"]:
                assert page[until], (until,page["result"])
                return page
            time.sleep(.12)
        raise TimeoutError((until,page.get("status"),page.get("pending")))


    with launch(base+["--edit"],env) as (url,children):
        parts=urlsplit(url)
        endpoint=f"http://{parts.netloc}/api"
        state=invoke("state")
        assert state["tools"]=={"execution":"workspace_write","approval":"strict"}
        assert not state["issues"] and not state["host_exec"] and state["features"]["patch"]
        assert state["local_model"]["edit"] and state["provider"]["images"]==bool(a.projector)
        fingerprint=state["local_model"]["fingerprint"]
        assert state["provider"]["api_key_env"] is None and marker not in json.dumps(state)
        first=state["provider"]["base_url"]
        result["fingerprint"]=fingerprint
        invoke("settings.save",{"revision":state["revision"],"changes":{"features.exec":True}},error="local_mode")
        invoke("terminal.start",error="policy_denied")
        try:
            with build_opener(ProxyHandler({})).open(first+"/models",timeout=6):
                raise AssertionError("anonymous model access")
        except HTTPError as e:
            assert e.code in [401,403]
        passed("authenticated loopback, no shell, no persistent model credentials")
        process=subprocess.run(["node",str(Path(__file__).with_name("first-run.cjs")),str(out),a.browser],
                    capture_output=True,text=True,input=url,encoding="utf8",errors="replace",timeout=340)
        if process.returncode:raise RuntimeError(process.stderr[-1800:].replace(url,"[local]"))
        assert target.read_bytes()==original.replace(b"a - b",b"a + b")
        assert not (home/"config.toml").exists()
        [turn]=invoke("run.list")
        row=poll(turn)["result"]
        assert row["status"]=="completed" and row["tool_calls"]>=2
        tid=row["thread_id"]
        assert len(invoke("checkpoints"))==1
        result["edit"]={k:row.get(k) for k in ("thread_id","tool_calls","usage","status","elapsed_ms")}
        result["file_sha256"]=sha(target)
        passed("Chromium mobile and desktop controls, approved exact diff, file bytes and checkpoint")
        invoke("shutdown")
    passed("graceful shutdown reaps the model")
    old_config=b'[provider]\nmodel="unrelated"\nbase_url="https://example.invalid/v1"\napi_key_env="CODEAGENT_TEST_OLD_TOKEN"\n[tools]\napproval="never"\nexecution="workspace_write"\n[features]\nexec=true\npatch=true\n'
    (home/"config.toml").write_bytes(old_config)
    with launch(base,env,kill_model=True) as (url,children):
        parts=urlsplit(url)
        endpoint=f"http://{parts.netloc}/api"
        state=invoke("state")
        assert not state["local_model"]["edit"] and state["local_model"]["fingerprint"]==fingerprint
        assert state["provider"]["base_url"]!=first and marker not in json.dumps(state)
        assert state["tools"]=={"execution":"read_only","approval":"strict"}
        assert not state["features"]["patch"] and not state["features"]["exec"]
        assert [x["id"] for x in invoke("session.list")]==[tid]
        task=invoke("run.start",{"session":tid,"prompt":"只回复上一轮工单号，保持原样。","only_tools":[],"timeout_secs":160})
        row=poll(task)["result"]
        result["resume"]={k:row.get(k) for k in ("thread_id","tool_calls","usage","status","elapsed_ms","message")}
        save(out/"first-run.json",result)
        assert row["status"]=="completed" and row["thread_id"]==tid and "CA-7814" in row["message"],result["resume"]
        assert (home/"config.toml").read_bytes()==old_config and result["file_sha256"]==sha(target)
        passed("real resume on a new random port, old global config unchanged, previous ticket recovered")
        for child in children:
            if child.name().startswith("llama-server"):
                child.terminate()
                break
    passed("unexpected model exit closes the local workspace")
    with launch(base,env,kill_parent=True):
        pass
    result["status"]="passed"
    passed("forced foreground exit reaps the local worker")


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",required=True,type=Path)
    parser.add_argument("--model",required=True,type=Path)
    parser.add_argument("--server",required=True,type=Path)
    parser.add_argument("--projector",type=Path)
    parser.add_argument("--device",default="Vulkan1")
    parser.add_argument("--browser",default="C:/Program Files/Google/Chrome/Application/chrome.exe")
    parser.add_argument("--evidence",required=True,type=Path)
    run(parser.parse_args())
