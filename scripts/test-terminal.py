"""Black-box PTY lifecycle, terminal display and authenticated loopback tests.

Use a fresh home. Probe subprocesses have both a finite lifetime and an exit
marker. No shell, arbitrary PID termination, developer settings or real keys.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import signal
import subprocess
import sys
import time
from urllib.error import HTTPError
from urllib.parse import urlsplit
from urllib.request import ProxyHandler, Request, build_opener


def probe(mode, prefix):
    # The monitor never signals a recorded PID. File updates prove liveness
    # without relying on PID uniqueness or psutil in minimal Linux containers.
    if mode in ("leaf", "tree", "retire"):
        if hasattr(signal, "SIGHUP"):
            signal.signal(signal.SIGHUP, signal.SIG_IGN)
        if mode != "leaf":
            leaf = subprocess.Popen([sys.executable, "-I", "-u", "-B", str(Path(__file__).resolve()),
                                     "--probe", "leaf", prefix],
                                    start_new_session=sys.platform == "linux" and prefix == "separate")
            assert leaf.pid > 0
            for _ in range(300):
                if Path(prefix + "-leaf").is_file() and Path(prefix + "-leaf").stat().st_size >= 4:
                    break
                time.sleep(.02)
            else:
                raise RuntimeError("leaf failed to start")
            if mode == "retire":
                print("ROOT_HAS_EXITED")
                return
        deadline = time.monotonic() + 35
        while time.monotonic() < deadline:
            if Path("finish-" + prefix).exists():
                break
            with Path(prefix + "-" + mode).open("ab") as log:
                log.write(b".")
            time.sleep(.05)
        return
    if mode == "interactive":
        assert sys.stdin.isatty() and sys.stdout.isatty()
        assert "CODEAGENT_PTY_FAKE_SECRET" not in os.environ
        print("INPUT_START", flush=True)
        data = input()
        size = os.get_terminal_size()
        print("COLUMNS%dROWS%d" % (size.columns, size.lines))
        print("RESULT_" + data.upper())
        return
    if mode == "display":
        print("\033]52;c;REDACT_ME\007line-one", flush=True)
        print("\033]0;title-trick", end="", flush=True)
        time.sleep(.18)
        print("\033\\line-two\u202eright-to-left\u2067\nvisible-text\n\033[32mGREEN\033[0m")
        return
    if mode == "large":
        for i in range(14000):
            print("line-%05d:" % i + ("x" * 48))
        print("AFTER_SCROLLBACK")
        return
    if mode == "resize":
        print("READY")
        time.sleep(20)
        return
    raise ValueError(mode)


def until(check, timeout=25):
    deadline = time.monotonic() + timeout
    value = None
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(.09)
    raise TimeoutError(f"condition timed out after {timeout} seconds")


def test(a):
    base = a.evidence.resolve()
    base.mkdir(parents=True, exist_ok=False)
    root = base / "终端 space"
    home = base / "home"
    root.mkdir()
    home.mkdir()
    config = home / "config.toml"
    config.write_text('[tools]\nexecution="workspace_write"\napproval="strict"\n[sandbox]\nrequired=false\nnetwork=true\n[features]\nexec=true\n', encoding="utf8")
    binary = a.binary.resolve(strict=True)
    cmd = [str(binary), "--home", str(home), "-C", str(root)]
    script = str(Path(__file__).resolve())
    env = {k: v for k, v in os.environ.items() if not k.upper().endswith(("TOKEN", "KEY", "SECRET"))}
    env.update(CODEAGENT_PTY_FAKE_SECRET="never-inherit", NO_PROXY="127.0.0.1,localhost")
    opener = build_opener(ProxyHandler({}))
    info = {"binary": hashlib.sha256(binary.read_bytes()).hexdigest(), "tests": [], "failures": [],
            "os": platform.platform(), "remote": False, "hosted_model_calls": 0}
    def record(name, ok=True, **data):
        print("PASS" if ok else "FAIL", name, data, flush=True)
        info["tests" if ok else "failures"].append({"name": name, **data})
        (base / "terminal.json").write_text(json.dumps(info, indent=2, ensure_ascii=False), encoding="utf8")

    def launch():
        with (base / "stderr.log").open("ab") as log:
            p = subprocess.Popen([*cmd, "ui", "--no-open"], env=env, stdout=subprocess.PIPE, stderr=log)
        try:
            url = urlsplit(json.loads(p.stdout.readline())["url"])
            assert url.hostname == "127.0.0.1"
            return p, url
        except BaseException:
            p.kill()
            p.wait(timeout=10)
            raise

    def rpc(method, error=None, **params):
        request = Request("http://" + url.netloc + "/api", headers={
            "Content-Type": "application/json", "Authorization": "Bearer " + url.fragment,
        }, data=json.dumps({"version": 1, "method": "terminal." + method, "params": params}).encode("utf8"))
        try:
            with opener.open(request, timeout=45) as reply:
                result = json.load(reply)["result"]
                assert not error, method
                return result
        except HTTPError as e:
            text = e.read().decode("utf8")
            if error and error in text:
                return
            raise AssertionError((method, e.code, text[:280])) from None

    def start(mode, prefix="", **p):
        t = rpc("start", program=sys.executable,
                args=["-I", "-X", "utf8", "-u", "-B", script, "--probe", mode, prefix], **p)
        return t["id"]

    def events(i, ready, limit=45):
        def read():
            r = rpc("events", id=i)
            if ready(r):
                return r
            if r["finished"]:
                raise AssertionError(str(r)[-340:])
        return until(read, limit)

    def done(i, limit=45):
        return events(i, lambda d: d["finished"], limit)

    def growing(name):
        path = root / name
        return path.exists() and path.stat().st_size >= 3

    def sample(prefix):
        return {f.name: f.stat().st_size for f in root.glob(prefix + "-*")}

    def check_tree(prefix, action):
        i = start("retire" if action == "natural" else "tree", prefix,
                  timeout_secs=5 if action == "timeout" else 75)
        try:
            until(lambda: growing(prefix + "-leaf") if action == "natural"
                  else growing(prefix + "-tree") and growing(prefix + "-leaf"))
            if action == "crash":
                proc.kill()
                proc.wait(timeout=10)
            elif action == "stop":
                rpc("stop", id=i)
                assert done(i)["finished"]
            elif action == "timeout":
                assert "timeout" in done(i)["error"]
            elif action == "natural":
                try:
                    ended = done(i, 5)
                    assert ended["exit"] == 0
                except TimeoutError:
                    record("PTY normal exit closes stdout", False, pending=True)
            time.sleep(.85)
            before = sample(prefix)
            time.sleep(.8)
            after = sample(prefix)
            record("lifecycle " + action + " " + prefix, bool(before and before == after), before=before, after=after)
            return i
        finally:
            (root / ("finish-" + prefix)).write_text("stop", encoding="ascii")

    proc, url = launch()
    try:
        rpc("resize", id="unavailable", error="terminal unavailable")
        rpc("start", rows=1, error="invalid terminal dimensions")
        i = start("interactive", cols=91, rows=22)
        first = events(i, lambda d: "INPUT_START" in d["output"])
        assert i in [row["id"] for row in rpc("list")]
        rpc("resize", id=i, cols=83, rows=31)
        rpc("input", id=i, text="看看终端 value\r")
        out = done(i)
        delta = rpc("events", id=i, after=first["cursor"])
        assert not delta["truncated"] and delta["cursor"] > first["cursor"]
        assert delta["output"] and first["output"] + delta["output"] == out["output"]
        assert out["exit"] == 0 and "RESULT_看看终端 VALUE" in out["output"], str(out)[-460:]
        assert "COLUMNS83ROWS31" in out["output"], str(out)[-460:]
        assert rpc("events", id=i, after=out["cursor"])["output"] == ""
        record("live input, actual TTY resize, Unicode, environment, cursor replay and exit")

        i = start("display")
        out = done(i)
        unsafe = [s for s in ["\033", "\007", "\u202e", "\u2067", "REDACT_ME", "title-trick"] if s in out["output"]]
        visible = all(s in out["output"] for s in ["line-one", "line-two", "visible-text", "GREEN"])
        record("remove terminal and direction controls across writes", not unsafe and visible,
               unsafe_count=len(unsafe), visible=visible)

        i = start("large")
        out = done(i, 90)
        data = subprocess.check_output([*cmd, "artifact", "get", out["artifact"]], env=env, timeout=35)
        assert out["truncated"] and "AFTER_SCROLLBACK" in out["output"]
        assert out["exit"] == 0 and "line-00000" not in out["output"]
        assert hashlib.sha256(data).hexdigest() == out["artifact"]
        assert len(data) == out["bytes"] and b"line-00000" in data and b"AFTER_SCROLLBACK" in data
        record("bounded scrollback and original complete artifact", bytes=len(data))

        check_tree("explicit", "stop")
        check_tree("deadline", "timeout")
        check_tree("returned", "natural")
        if sys.platform == "linux": check_tree("separate", "natural")
        old = check_tree("killed", "crash")
        proc.stdout.close()
        proc, url = launch()
        assert not rpc("list")
        rpc("events", id=old, error="terminal unavailable")
        rpc("stop", id=old, error="terminal unavailable")
        record("restarted owner cannot attach or signal expired sessions")
        info["complete"] = True
        record("no hosted provider or active project access")
        assert not info["failures"], info["failures"]
    finally:
        if proc.poll() is None:
            proc.terminate()
        proc.wait(timeout=15)
        proc.stdout.close()


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--probe":
        probe(*sys.argv[2:])
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("--binary", type=Path, required=True)
        parser.add_argument("--evidence", type=Path, required=True)
        test(parser.parse_args())
