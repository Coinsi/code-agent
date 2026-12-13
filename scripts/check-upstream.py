"""Inspect an existing upstream checkout. Run regressions in an isolated product copy.

No fetch, checkout or dependency update is performed in the developer's workspace.
Full checks require the candidate's dependencies to be present in the local Cargo cache.
"""
import argparse
import build_identity
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def git(root, *args):
    return subprocess.check_output(["git", "-C", root, *args], encoding="utf8").strip()


def inspect(root):
    lock = json.loads((ROOT / "upstream.lock.json").read_text("utf8"))
    sha = git(root, "rev-parse", "HEAD")
    status = git(root, "status", "--porcelain", "--untracked-files=normal")
    missing = [file for file in lock["sha256"] if not (root / file).is_file()]
    modified = [file for file, expected in lock["sha256"].items() if file not in missing
                and hashlib.sha256((root/file).read_bytes()).hexdigest()!=expected]
    return {"candidate": sha, "pinned": lock["commit"], "tree": git(root, "rev-parse", "HEAD^{tree}"),
            "clean": not bool(status), "missing": missing, "changed_from_pinned":modified,"same_commit": sha == lock["commit"],
            "gates": {}, "real_task": "unverified", "promotion_approved": False}


def copy_product(src, dest, result):
    # Copy an allow-listed source tree only. User files, caches, credentials,
    # transcripts and evaluation runs are never part of the staged product.
    dest.mkdir()
    for name in ("Cargo.toml", "Cargo.lock", "upstream.lock.json", "config.example.toml", "config.schema.json", "rust-toolchain.toml"):
        shutil.copy2(ROOT / name, dest / name)
    (dest / ".cargo").mkdir()
    shutil.copy2(ROOT / ".cargo/config.toml", dest / ".cargo/config.toml")
    for name in ("crates", "scripts", "editors/vscode"):
        shutil.copytree(ROOT / name, dest / name, ignore=shutil.ignore_patterns("__pycache__", "*.pyc"))
    vendor = dest / "vendor/codex"
    vendor.parent.mkdir()
    subprocess.run(["git", "-c", "core.autocrlf=false", "-c", "core.longpaths=true", "clone",
                    "--quiet", "--no-checkout", "--local", "--no-hardlinks", str(src), str(vendor)], check=True)
    subprocess.run(["git", "-C", str(vendor), "-c", "core.autocrlf=false", "-c", "core.longpaths=true",
                    "checkout", "--quiet", "--detach", result["candidate"]], check=True)
    if git(vendor, "rev-parse", "HEAD^{tree}") != result["tree"]:
        raise RuntimeError("upstream tree changed while staging")
    # Record the candidate identity in the temporary binary. Never relabel the
    # current workspace or mark an untested revision as promoted.
    protocol = dest / "crates/codeagent-protocol/src/lib.rs"
    data = protocol.read_bytes()
    needle = ('pub const UPSTREAM_COMMIT: &str = "' + result["pinned"] + '";').encode()
    if data.count(needle) != 1:
        raise RuntimeError("cannot stamp staged protocol")
    protocol.write_bytes(data.replace(needle, needle.replace(result["pinned"].encode(), result["candidate"].encode())))
    pin = dest / "upstream.lock.json"
    lock = json.loads(pin.read_bytes())
    lock.update(commit=result["candidate"],tree=result["tree"])
    pin.write_text(json.dumps(lock,indent=2)+"\n",encoding="utf8")
    result["staged_source_sha256"] = source_hash(dest)


def source_hash(product):
    return build_identity.source_sha256(build_identity.inputs(product))


def save(path, result):
    temp = path.with_suffix(".tmp.json")
    temp.write_text(json.dumps(result, indent=2) + "\n", encoding="utf8")
    temp.replace(path)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("checkout", type=Path)
    cli.add_argument("--report", type=Path, required=True)
    cli.add_argument("--regress", action="store_true")
    cli.add_argument("--current", action="store_true", help="Run offline gates on the clean pinned vendor in this workspace")
    cli.add_argument("--previous-binary", type=Path, help="Pinned product executable for bidirectional history regression")
    cli.add_argument("--local-server", type=Path, help="Local llama-server for an actual bounded coding task")
    cli.add_argument("--local-model", type=Path, help="Local GGUF. All inference stays on loopback")
    cli.add_argument("--device", default="Vulkan1")
    cli.add_argument("--jobs", default=2, type=int, choices=range(1, 17))
    cli.add_argument("--gate-timeout", default=7200, type=int)
    a = cli.parse_args()
    if bool(a.local_model) != bool(a.local_server):
        cli.error("supply both --local-model and --local-server")
    report = a.report.resolve()
    report.parent.mkdir(exist_ok=True, parents=True)
    src = a.checkout.resolve(strict=True)
    result = inspect(src)
    result["source_sha256"] = source_hash(ROOT)
    result["regression_status"] = "not_requested"
    try:
        if result["missing"] or not result["clean"] or result["same_commit"] and result["changed_from_pinned"]:
            result["regression_status"] = "source_rejected"
            return 2
        if a.current and (not result["same_commit"] or src != (ROOT/"vendor/codex").resolve()):
            cli.error("--current requires this product's pinned vendor directory")
        if not a.current and not a.regress:
            return 0
        evidence = report.with_name(report.stem+"-evidence")
        if evidence.exists():
            cli.error("choose a fresh path for regression evidence")
        evidence.mkdir()
        result["regression_status"] = "running"
        result["evidence"] = evidence.name
        save(report, result)
        with tempfile.TemporaryDirectory(prefix="ca-") as temp:
            product = ROOT
            if not a.current:
                product = Path(temp) / "product"
                copy_product(src, product, result)
            env = {k: v for k, v in os.environ.items() if k.upper() in {
                "PATH", "SYSTEMROOT", "WINDIR", "COMSPEC", "TEMP", "TMP", "TMPDIR", "USERPROFILE", "HOME",
                "LANG", "PATHEXT", "LOCALAPPDATA", "APPDATA", "PROGRAMDATA", "PROGRAMFILES", "PROGRAMFILES(X86)",
                "COMMONPROGRAMFILES", "COMMONPROGRAMFILES(X86)", "PROCESSOR_ARCHITECTURE", "NUMBER_OF_PROCESSORS",
                "HOMEDRIVE", "HOMEPATH", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN", "PSMODULEPATH",
                "PROGRAMW6432", "SYSTEMDRIVE", "OS", "VCTOOLSINSTALLDIR", "INCLUDE", "LIB", "LIBPATH", "VCINSTALLDIR"}}
            env.update(CARGO_NET_OFFLINE="true", CARGO_TARGET_DIR=str(product/"target"), CARGO_BUILD_JOBS=str(a.jobs),
                       PYTHONUTF8="1", PYTHONDONTWRITEBYTECODE="1", NO_PROXY="localhost,127.0.0.1", GIT_TERMINAL_PROMPT="0")
            env["PATH"] = str(Path.home()/".cargo/bin")+os.pathsep+os.environ.get("PATH", "")
            binary = product / "target/debug" / ("codeagent.exe" if os.name == "nt" else "codeagent")

            def gate(title, command):
                log = evidence/(title+".log")
                status = {"log": log.name, "exit": None}
                result["gates"][title] = status
                save(report, result)
                print("BEGIN", title, flush=True)
                with log.open("wb") as output:
                    process = subprocess.run(command, cwd=product, env=env, stdout=output, stderr=subprocess.STDOUT, timeout=a.gate_timeout)
                status["exit"] = process.returncode
                status["log_sha256"] = hashlib.sha256(log.read_bytes()).hexdigest()
                status["tail"] = log.read_bytes()[-1600:].decode("utf8", "replace")
                save(report, result)
                print("END", title, process.returncode, flush=True)
                return process.returncode == 0

            def cargo(action):
                if os.name == "nt":
                    return ["pwsh", "-NoProfile", "-File", "scripts/build.ps1", "-Action", action]
                if action == "test":
                    return ["cargo", "test", "--offline", "--locked", "--workspace"]
                return ["cargo", "build", "--offline", "--locked", "-p", "codeagent-cli"]

            if not gate("rust_contracts", cargo("test")) or not gate("binary", cargo("product")):
                return 1
            with binary.open("rb") as f:
                result["binary_sha256"] = hashlib.file_digest(f, "sha256").hexdigest()
            result["build"] = build_identity.read_build(binary, product)
            result["source_unchanged"] = source_hash(product) == result.get("staged_source_sha256", result["source_sha256"])
            if not result["source_unchanged"]:
                return 1
            if not a.current:
                shutil.copy2(binary, evidence / binary.name)
            py = [sys.executable, "-X", "utf8"]
            def test(name, folder):
                return [*py, "scripts/test-"+name+".py", "--binary", binary, "--evidence", evidence/folder]
            gates = [
                ("provider_state", [*test("mainstream", "mainstream"), "--only", "sessions", "providers", "compaction"]),
                ("streaming", test("providers", "providers")),
                ("permission", [*py, "scripts/test-safety.py", "--binary", binary, "--output-root", evidence/"safety"]),
                ("verification", test("verification", "verification")),
                ("sdk", test("sdk", "sdk")),
            ]
            if a.previous_binary:
                gates.append(("cross_version", [*test("history-upgrade", "cross-version"),
                        "--previous", a.previous_binary.resolve(strict=True), "--pinned", result["pinned"],
                        "--candidate", result["candidate"]]))
            ok = all([gate(name, command) for name, command in gates])
            if a.local_model:
                passed = gate("local_coding", [*py, "scripts/local_model.py", "--binary", binary,
                    "--output", evidence/"local", "--model", a.local_model.resolve(strict=True),
                    "--server", a.local_server.resolve(strict=True), "--device", a.device])
                result["real_task"] = "local_passed" if passed else "local_failed"
                ok = ok and passed
            if not ok:
                return 1
            result["regression_status"] = "passed" if a.local_model and a.previous_binary else "partial"
            result["eligible_for_review"] = (not result["same_commit"] and
                result["regression_status"] == "passed" and not result["changed_from_pinned"])
            return 0
    finally:
        if result["regression_status"] == "running":
            result["regression_status"] = "failed"
        save(report, result)


if __name__ == "__main__":
    raise SystemExit(main())
