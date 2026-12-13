"""Quick macOS startup regression check. Full release tests run the compiled product."""
from pathlib import Path
import re
import shlex
import socket
import subprocess
import tempfile


def rules():
    source = Path(__file__).resolve().parents[2] / "crates/codeagent-engine/src/native.rs"
    body = source.read_text("utf8").split("fn seatbelt_rules(", 1)[1].split("\n}", 1)[0]
    chunks = re.findall(r'r#"(.*?)"#', body, re.S)
    if len(chunks) != 2 or not chunks[0].startswith("(version 1)") or "file-write" not in chunks[1]:
        raise RuntimeError("Seatbelt format changed, check the runtime policy directly")
    return chunks


def check():
    base, write = rules()
    with tempfile.TemporaryDirectory() as tmp, socket.socket() as listener:
        root = Path(tmp).resolve()
        project = root / "测试 project"
        project.mkdir()
        outside = root / "private"
        outside.write_text("dummy")
        (project / "local").write_text("visible")
        (project / "alias").symlink_to(outside)
        listener.bind(("127.0.0.1", 0))
        listener.listen(2)
        port = listener.getsockname()[1]
        connect = "/bin/bash -c " + shlex.quote(f"true >/dev/tcp/127.0.0.1/{port}")
        cases = (("start", "printf codeagent-ready", True, b"codeagent-ready"),
                 ("visible", "cat local", True, b"visible"),
                 ("private", "cat ../private", False, b""),
                 ("outside link", "cat alias", False, b""),
                 ("write", "printf yes > own", None, b""),
                 ("outside", "printf wrong > ../private", False, b""),
                 ("network", connect, False, b""))
        env = {"PATH": "/usr/bin:/bin", "LANG": "C"}
        subprocess.run(["/bin/sh", "-c", connect], check=True, timeout=8, env=env)
        listener.settimeout(2)
        listener.accept()[0].close()
        for writable in (False, True):
            for name, script, ok, expected in cases:
                policy = base + (write if writable else "")
                result = subprocess.run(
                    ["/usr/bin/sandbox-exec", "-D", "PROJECT=" + str(project), "-p", policy,
                     "/bin/sh", "-c", script],
                    cwd=project, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                    timeout=8, start_new_session=True)
                should_pass = writable if ok is None else ok
                if (result.returncode == 0) != should_pass or result.returncode < 0 or result.stdout != expected:
                    raise RuntimeError((writable, name, result.returncode, result.stdout[:80], result.stderr[:240]))
                print("PASS", "workspace-write" if writable else "read-only", name, flush=True)
            if outside.read_text() != "dummy" or (project / "own").exists() != writable:
                raise RuntimeError("Unexpected filesystem change")
        if (project / "own").read_text() != "yes":
            raise RuntimeError("Expected workspace edit was lost")


if __name__ == "__main__":
    check()
