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
    for command in [r'echo basic', r'chcp', r'"%SystemRoot%\System32\chcp.com" 65001',
                    r'chcp 65001 & echo 中文', r'chcp 65001 >nul && echo muted',r'echo hi >nul && echo nul',
                    r'chcp 65001 1>&2 && cmd /D /A /V:OFF /S /C "echo 中文"',
                    r'chcp 65001 >"%TEMP%\page" && cmd /D /A /V:OFF /S /C "echo nested"',
                    r'cmd /S /D /V:ON /C "echo !CODEAGENT_SANDBOX!"',r'cmd /D /C echo nested',
                    r'chcp 65001 >nul && cmd /D /V:OFF /S /C "echo 中文"',
                    r'cmd /D /A /V:ON /S /C ""%SystemRoot%\System32\chcp.com" 65001 >nul && "%SystemRoot%\System32\cmd.exe" /D /A /V:OFF /S /C "echo nested""',
                    r'echo 中文 & "%SystemRoot%\System32\cmd.exe" /D /U /C echo 中文',
                    r'echo %ComSpec% %SystemRoot%']:
        p = subprocess.run([*base, "runner", "native", command], capture_output=True, timeout=60)
        if p.returncode:
            print("ERR", command, p.returncode, p.stdout[:320], p.stderr[:120])
            continue
        output = json.loads(p.stdout)["output"]
        print("OUT", command, output["exit"], ascii(output["stdout"][:160]), ascii(output["stderr"][:180]), flush=True)
