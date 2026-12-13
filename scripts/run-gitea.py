"""Run the real Gitea contract in a throw-away, networkless Linux container.

The operator supplies a local image with Git, xz-utils, Python 3.11+ and a
nobody user. No Git credentials, working directory or Docker socket are shared.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess

SOURCE = Path(__file__).with_name("test-gitea.py")
ARCHIVE = "acdc052132d7abea16353e41ac83227685e616ec844170043d8dc1cea83eba2e"
SERVICE = "4da93c2c10b6980c359bcb86d5573ebfd7770e2e151756534edee24c8c12d971"
RUN = """set -eu
umask 077
echo "$1  /input/gitea.xz" | sha256sum --check --status
xz -dc /input/gitea.xz > gitea
cp /input/codeagent codeagent
cp /input/test-gitea.py test-gitea.py
echo "$2  gitea" | sha256sum --check --status
echo "$3  codeagent" | sha256sum --check --status
echo "$4  test-gitea.py" | sha256sum --check --status
chmod 700 gitea codeagent
python3 -X utf8 -I -B test-gitea.py --binary /tmp/codeagent --gitea /tmp/gitea --evidence /tmp/result >&2
cat result/gitea.json
"""


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def mount(source, name):
    source = source.resolve(strict=True)
    if not source.is_file() or any(c in str(source) for c in ',"\n\r'):
        raise ValueError("Use a regular file and an unambiguous bind path")
    return ["--mount", f"type=bind,source={source},target=/input/{name},readonly"]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", type=Path, required=True, help="Linux x86-64 product")
    p.add_argument("--gitea-xz", type=Path, required=True, help="Pinned Gitea 1.27.3 Linux amd64 .xz")
    p.add_argument("--image", default="codeagent-gitea:debian12")
    p.add_argument("--evidence", type=Path, required=True)
    a = p.parse_args()
    if sha(a.gitea_xz) != ARCHIVE:
        raise ValueError("Expected the pinned Gitea archive")
    with a.binary.open("rb") as f:
        header = f.read(20)
    if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != b">\0":
        raise ValueError("Expected Linux x86-64 ELF")
    if not re.fullmatch(r"[A-Za-z0-9][a-zA-Z0-9.:_/@-]{0,254}", a.image):
        raise ValueError("Invalid image reference")
    image = subprocess.check_output(["docker","image","inspect","--format","{{.Id}}",a.image],
                                    timeout=30, text=True).strip()
    if not re.fullmatch("sha256:[a-f0-9]{64}", image):
        raise ValueError("Expected a local image ID")
    binary, test = sha(a.binary), sha(SOURCE)
    a.evidence.mkdir(exist_ok=False, parents=True)
    args = ["docker","run","--rm","--pull=never","--init","--network","none",
            "--user","65534:65534","--read-only","--cap-drop","ALL","--security-opt","no-new-privileges",
            "--memory","3g","--cpus","2","--pids-limit","420","--workdir","/tmp",
            "--env","HOME=/tmp","--env","USER=nobody","--env","GOMAXPROCS=2",
            "--env","GIT_TERMINAL_PROMPT=0","--tmpfs","/tmp:rw,exec,size=1280m,mode=1777",
            *mount(a.binary,"codeagent"),*mount(a.gitea_xz,"gitea.xz"),*mount(SOURCE,"test-gitea.py"),
            "--entrypoint","/usr/bin/timeout",image,"--kill-after=15","480","/bin/sh","-c",RUN,"probe",ARCHIVE,SERVICE,binary,test]
    # The service and repositories stay in tmpfs. Termination acts only on the
    # random, private test container when its embedded command exceeds the limit.
    process = subprocess.run(args, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                             stderr=subprocess.PIPE, timeout=620)
    for line in process.stderr.decode("utf8",errors="replace").splitlines():
        if line.startswith("PASS "):
            print(line, flush=True)
    if process.returncode:
        # Tracebacks in the test can contain temporary URLs, so do not export
        # their full text even though the disposable container is gone.
        safe = [s.strip() for s in process.stderr.decode("utf8",errors="replace").splitlines()
                if re.match(r'^\s*File ".+test-gitea.py", line \d+',s)]
        raise RuntimeError(f"Offline Gitea test exited {process.returncode}. " + " ".join(safe))
    row = json.loads(process.stdout)
    if (row["status"] != "passed" or row["network"] != "loopback only"
            or row["gitea_sha256"] != SERVICE or row["binary_sha256"] != binary
            or len(row["tests"]) < 7 or row["read_only_status"] != 403):
        raise ValueError("Evidence mismatch")
    row.update(image_sha256=image, test_sha256=test, archive_sha256=ARCHIVE)
    with (a.evidence/"gitea.json").open("x",encoding="utf8") as f:
        json.dump(row,f,indent=2)
        f.write("\n")


if __name__=="__main__":
    main()
