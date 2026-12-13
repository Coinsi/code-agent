"""Probe Windows console encoding using only fixed commands in an isolated fixture."""
from pathlib import Path
import json
import subprocess
import sys
import tempfile

sys.stdout.reconfigure(encoding="utf-8")
binary = Path(sys.argv[1]).resolve(strict=True)
with tempfile.TemporaryDirectory() as tmp:
    home, project = Path(tmp) / "home", Path(tmp) / "project"
    home.mkdir()
    project.mkdir()
    (home / "config.toml").write_text(
        '[tools]\nexecution="workspace_write"\napproval="never"\n'
        '[sandbox]\nnative=true\nappcontainer=true\nrequired=true\nnetwork=false\n'
        '[features]\nexec=true\n', encoding="utf8")
    base = [binary, "--home", home, "-C", project]
    tests = [
        ("builtin", r"echo basic", "basic"),
        ("scratch", r'chcp 65001 >"%TEMP%\page" && cmd /D /V:OFF /S /C "echo 中文"', "中文"),
        ("quoted", r'echo "x & y" !literal! ^&', '"x & y" !literal! &'),
    ]
    for label, command, expected in tests:
        p = subprocess.run([*base, "runner", "native", command], capture_output=True, timeout=60)
        if p.returncode:
            raise RuntimeError((label, p.returncode, p.stderr[:180]))
        result = json.loads(p.stdout)
        output = result["output"]
        if (result["isolation"] != "appcontainer" or output["exit"] != 0
                or output["stdout"].strip() != expected or output["stderr"]):
            raise RuntimeError((label, output["exit"], ascii(output["stdout"][:100]), ascii(output["stderr"][:140])))
        print("PASS", label, flush=True)
