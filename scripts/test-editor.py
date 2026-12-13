"""Build twice, install under temporary VS Code directories, run the installed
extension via an independent no-op development harness, and uninstall it there.
No writes to the user's default extension directory or settings.
"""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from zipfile import ZipFile

spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)


def test(binary,out,managed=None):
    out.mkdir(parents=True,exist_ok=False)
    code=shutil.which("code")
    assert code,"VS Code CLI required"
    ext=Path(__file__).resolve().parents[1]/"editors"/"vscode"
    suite=base.Suite(binary,out,"")
    suite.config()
    tests=[]
    manifest=json.loads((ext/"package.json").read_text("utf8"))
    key=manifest["publisher"]+"."+manifest["name"]
    archive=out/(manifest["name"]+"-"+manifest["version"]+".vsix")
    target=out/"extensions"
    user=out/"data"
    (user/"User").mkdir(parents=True)
    base.write(user/"User/settings.json",{"codeagent.executable":str(binary),"security.workspace.trust.enabled":False,
          "telemetry.telemetryLevel":"off","update.mode":"none","extensions.autoCheckUpdates":False,"extensions.autoUpdate":False,
          "extensions.ignoreRecommendations":True,"workbench.enableExperiments":False,"git.autofetch":False})
    harness=out/"local-harness"
    harness.mkdir()
    base.write(harness/"package.json",{"name":"ca-install-check","publisher":"local-harness",
            "version":"0.0.1","engines":{"vscode":"^1.90.0"},"main":"./empty.js","activationEvents":[]})
    (harness/"empty.js").write_text("exports.activate = ()=>{};\n")
    env={k:v for k,v in os.environ.items() if not k.startswith(("GIT_CONFIG_","OPENAI_","ANTHROPIC_","CODEAGENT_"))}
    env.update(CODEAGENT_HOME=str(suite.home),CA_TEST_EXTENSIONS=str(target),NO_PROXY="127.0.0.1,localhost")
    args=[code,"--user-data-dir",str(user),"--extensions-dir",str(target),"--disable-updates","--disable-telemetry"]
    result={"source":"installed VSIX","binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"tests":tests,"extension":key,"version":manifest["version"]}
    def passed(title):
        tests.append(title)
        base.write(out/"editor.json",result)
        print("PASS",title,flush=True)
    def editor(*extra,n,timeout=90):
        call=subprocess.run(args+list(extra),env=env,capture_output=True,timeout=timeout)
        (out/(n+".log")).write_bytes(call.stdout+call.stderr)
        if call.returncode:
            err=out/"editor-error.txt"
            raise RuntimeError(err.read_text(encoding="utf8")[-900:] if err.is_file() else (call.stdout+call.stderr)[-1300:])
        return call.stdout.decode("utf8","replace").strip()
    try:
        result["editor"]=editor("--version",n="version")
        for package in [archive,out/"second.vsix"]:
            subprocess.run([sys.executable,ext/"package.py",package],check=True,capture_output=True)
        assert archive.read_bytes()==(out/"second.vsix").read_bytes()
        result["sha256"]=hashlib.sha256(archive.read_bytes()).hexdigest()
        with ZipFile(archive) as vsix:
            assert not any(name.endswith(".cjs") or "test" in name for name in vsix.namelist())
            for name in ("extension.js","history.js","client.js","package.json","package.nls.json","package.nls.zh-cn.json","README.md"):
                assert vsix.read("extension/"+name)==(ext/name).read_bytes()
        passed("reproducible archive with localized commands, readme, license and no harness files")
        editor("--install-extension",str(archive),n="install")
        assert key+"@"+manifest["version"] in editor("--list-extensions","--show-versions",n="installed")
        passed("VS Code CLI installed expected version in isolated extension directory")
        a,_=suite.invoke("exec","Other task","--format","json",steps=["SEPARATE_SESSION"])
        suite.invoke("session","archive",json.loads(a)["thread_id"])
        settings_dir=suite.workspace/".vscode"
        settings_dir.mkdir()
        base.write(settings_dir/"settings.json",{"codeagent.local.mode":"gguf","codeagent.local.server":"ignored-project-binary","codeagent.local.model":"ignored-project-model","codeagent.local.reasoningBudget":-1,"codeagent.local.edit":True})
        suite.model.steps=["EDITOR_REVIEW_RESULT","EDITOR_DIAG_RESULT"]
        editor("--wait","--skip-welcome","--skip-release-notes","--disable-gpu","--extensionDevelopmentPath="+str(harness),
               "--extensionTestsPath="+str(ext/"acceptance.cjs"),str(suite.workspace),n="host",timeout=150)
        assert not suite.model.steps
        evidence=json.loads((out/"editor-result.json").read_text("utf8"))
        assert Path(evidence["installed"]).resolve().is_relative_to(target)
        assert evidence["history"] and evidence["archived"] and evidence["diff"]
        assert evidence["diagnostics"]=="EDITOR_DIAG_RESULT" and evidence["result"]=="EDITOR_REVIEW_RESULT"
        request=str(suite.model.requests[-1])
        assert "EDITOR_DIAGNOSTIC" in request and "二行🔎" in request and "开头" not in request and "结尾" not in request
        passed("actual installed extension host, selection and diagnostic scope, review, native diff, archive and plain-text history")
        if managed:
            # Only user settings opt in. A workspace file points to a different
            # binary/model and tries to opt in to writes.
            env.update(CA_TEST_MANAGED="true")
            user_cfg=user/"User/settings.json"
            settings=json.loads(user_cfg.read_text(encoding="utf8"))
            settings.update({"codeagent.local.mode":"gguf","codeagent.local.model":str(managed.model.resolve()),
                  "codeagent.local.server":str(managed.server.resolve()),"codeagent.local.device":managed.device,"codeagent.local.reasoningBudget":768})
            base.write(user_cfg,settings)
            source=suite.workspace/"calc.py"
            source.write_bytes(b"def add(a,b):\n    return a - b\n")
            baseline=source.read_bytes()
            prior=len(suite.model.requests)
            editor("--wait","--skip-welcome","--skip-release-notes","--disable-gpu","--extensionDevelopmentPath="+str(harness),
                "--extensionTestsPath="+str(ext/"acceptance.cjs"),str(suite.workspace),n="real",timeout=365)
            evidence=json.loads((out/"editor-local.json").read_text("utf8"))
            assert evidence["history"] and evidence["status"]=="completed" and len(suite.model.requests)==prior
            assert source.read_bytes()==baseline and Path(evidence["installed"]).resolve().is_relative_to(target)
            assert "加" in evidence["message"] or "+" in evidence["message"] or "addition" in evidence["message"].lower(),evidence["message"][:380]
            result["managed_thread"]=evidence["thread_id"]
            result["model"]=managed.model.name
            result["configured_reasoning_budget"]=768
            passed("isolated installed extension, managed GGUF diagnosis, no requests to configured fixture, history and file integrity")
        editor("--uninstall-extension",key,n="uninstall")
        assert key not in editor("--list-extensions",n="uninstalled")
        passed("isolated uninstall preserves user profile")
    finally:
        suite.server.shutdown()
        suite.server.server_close()


if __name__=="__main__":
    cli=argparse.ArgumentParser()
    cli.add_argument("--binary",type=Path,required=True)
    cli.add_argument("--evidence",type=Path,required=True)
    cli.add_argument("--server",type=Path)
    cli.add_argument("--model",type=Path)
    cli.add_argument("--device",default="Vulkan1")
    a=cli.parse_args()
    if bool(a.server)!=bool(a.model):cli.error("supply both --server and --model")
    test(a.binary.resolve(),a.evidence.resolve(),a if a.model else None)
