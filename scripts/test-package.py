"""Isolated packaged product smoke test with an optional real-model run."""
import argparse
from pathlib import Path
import importlib.util
import json
import os
import platform
import subprocess
import sys
import tempfile
import zipfile

HERE=Path(__file__).resolve().parent

def module(name):
    spec=importlib.util.spec_from_file_location("fixture",HERE/(name+".py"))
    part=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(part)
    return part

release=module("package-release")
fixture=module("test-mainstream")


def check_launcher(launcher, home, workspace):
    """Close only the visible window of this launcher's exact CLI child."""
    import ctypes
    from ctypes import wintypes as w
    import psutil
    import time
    user = ctypes.WinDLL("user32", use_last_error=True)
    callback = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    user.EnumWindows.argtypes=[callback, w.LPARAM]
    user.GetWindowThreadProcessId.argtypes=[w.HWND, ctypes.POINTER(w.DWORD)]
    user.GetWindowTextW.argtypes=[w.HWND,w.LPWSTR,ctypes.c_int]
    user.IsWindowVisible.argtypes=[w.HWND]
    user.PostMessageW.argtypes=[w.HWND,w.UINT,w.WPARAM,w.LPARAM]
    def produced(hwnd, pid):
        selected=w.DWORD()
        user.GetWindowThreadProcessId(hwnd,ctypes.byref(selected))
        if pid!=selected.value or not user.IsWindowVisible(hwnd):
            return False
        title=ctypes.create_unicode_buffer(128)
        return user.GetWindowTextW(hwnd,title,128)>0 and title.value=="CodeAgent"
    env={**os.environ,"CODEAGENT_HOME":str(home)}
    root=workspace.parent
    assert (root/"codeagent.exe").exists() is False
    # A same-named file in the invoking directory must not be launched.
    (root/"codeagent.exe").write_bytes(b"NOT A PROGRAM")
    for drag in (True, False):
        exe=launcher.with_name(release.executable())
        command=[str(launcher),*([str(workspace)] if drag else [])]
        parent=psutil.Popen(command,env=env,cwd=root,stdin=subprocess.DEVNULL)
        child=None
        try:
            deadline=time.monotonic()+65
            match=[]
            while time.monotonic()<deadline and not match:
                assert parent.poll() is None
                if child is None:
                    child=next((p for p in parent.children() if Path(p.exe()).samefile(exe)),None)
                if child:
                    assert child.is_running() and child.ppid()==parent.pid
                    @callback
                    def find(hwnd,_):
                        if produced(hwnd,child.pid):
                            match.append(hwnd)
                            return False
                        return True
                    user.EnumWindows(find,0)
                time.sleep(.15)
            assert child and match, "no native setup window from the installed binary"
            args=child.cmdline()
            assert args[-3:]==["desktop","--view","setup"]
            if drag:
                assert args[1]=="-C" and Path(args[2]).samefile(workspace)
            else:
                assert len(args)==4
            time.sleep(.6)
            assert child.is_running() and child.ppid()==parent.pid and produced(match[0],child.pid)
            assert user.PostMessageW(match[0],0x0010,0,0) # WM_CLOSE
            assert parent.wait(timeout=45)==0
            assert not child.is_running()
        finally:
            if child is not None and child.is_running() and child.ppid()==parent.pid:
                child.kill()
                child.wait(timeout=15)
            if parent.poll() is None:
                parent.kill()
                parent.wait(timeout=15)
    assert not (home/"config.toml").exists()


def exercise(a):
    evidence=a.evidence.resolve()
    evidence.mkdir(exist_ok=False,parents=True)
    original=a.binary.resolve(strict=True)
    executable=release.executable()
    checks=[]
    record={"schema":1,"os":platform.platform(),"status":"running","tests":checks}
    def done(test):
        print("PASS",test,flush=True)
        checks.append(test)
        fixture.write(evidence/"package.json",record)
    def reject(action,why):
        try:
            action()
        except (ValueError,KeyError,FileNotFoundError) as e:
            assert why in str(e), (e,why)
            return
        raise AssertionError("request unexpectedly accepted")
    package=evidence/"codeagent.zip"
    receipt=release.pack(original,package,a.inventory,a.launcher)
    record["package"]=receipt
    key=receipt["manifest"]["sha256"]
    if a.inventory:
        assert set(receipt["manifest"]["resources"])==set(release.RESOURCES)|release.INVENTORY|({release.LAUNCHER} if a.launcher else set())
        build=json.loads(subprocess.check_output([original,"build-info"],timeout=25))
        assert receipt["manifest"]["build"]==build
        with tempfile.TemporaryDirectory(dir=evidence) as fake_inventory:
            inventory=Path(fake_inventory)
            for file in release.INVENTORY:
                (inventory/file).write_bytes((a.inventory/file).read_bytes())
            fake=inventory/"wrong.zip"
            packed=inventory/"inventory.json"
            changed=json.loads(packed.read_bytes())
            changed["build"]["source_sha256"]="0"*64
            packed.write_text(json.dumps(changed),"utf8")
            reject(lambda:release.pack(original,fake,inventory),"source and package build differ")
            packed.write_bytes((a.inventory/"inventory.json").read_bytes())
            for filename in ["dependencies.spdx.json","THIRD-PARTY-NOTICES.txt"]:
                item=inventory/filename
                item.write_bytes(item.read_bytes()+b" ")
                reject(lambda:release.pack(original,fake,inventory),"verified notices and SPDX digests")
                item.write_bytes((a.inventory/filename).read_bytes())
            assert not fake.exists()
        done("binary build identity, SPDX and notices verified before archive creation")
    assert key==release.file_hash(original)
    done("bundle, license, operator tools and native ABI")
    with tempfile.TemporaryDirectory(dir=evidence) as tmp:
        root=Path(tmp)
        install=root/"安装 测试"
        def cmd(*args,tool=HERE/"package-release.py"):
            result=subprocess.run([sys.executable,"-I","-B",tool,*args],capture_output=True,timeout=140,check=True)
            return json.loads(result.stdout)
        def use(*args):
            return release.install(args[0],install,*args[1:])
        assert use("status")=={"status":"not_installed"}
        old_file=install/"private.txt"
        install.mkdir()
        old_file.write_bytes(b"keep existing files")
        assert cmd("status",install)=={"status":"not_installed"}
        fake=root/"wrong.zip"
        with zipfile.ZipFile(fake,"x") as z:
            z.writestr("manifest.json",json.dumps(receipt["manifest"]))
            z.writestr(executable,b"payload")
            z.writestr("../outside",b"preserve")
        reject(lambda:use("install",fake,release.file_hash(fake)),"unexpected package layout")
        reject(lambda:use("install",package,"0"*64),"checksum mismatch")
        assert not (root/"outside").exists()
        done("failed checksum and archive traversal leave no active version")
        active=cmd("install",install,package,"--sha256",receipt["sha256"])
        binary=Path(active["binary"])
        bundled=binary.with_name("package-release.py")
        if a.inventory:
            assert json.loads(subprocess.check_output([binary,"build-info"],timeout=25))==build
            assert json.loads(binary.with_name("inventory.json").read_bytes())["build"]==build
            done("installed executable reports precisely the packaged build")
        assert cmd("status",install,tool=bundled)==active and active["active"]==key
        assert use("install",package,receipt["sha256"])==active
        assert binary.with_name("config.schema.json").read_bytes()==(HERE.parent/"config.schema.json").read_bytes()
        assert binary.with_name("OFL.txt").read_bytes()==(HERE.parent/"crates/codeagent-cli/assets/OFL.txt").read_bytes()
        for doc in ("operator-guide.md","README.md"):
            assert "CodeAgent" in binary.with_name(doc).read_text("utf8")
        if a.launcher:
            installed=binary.with_name(release.LAUNCHER)
            assert installed.read_bytes()==a.launcher.read_bytes()
            if a.desktop:
                project=root/"中文 工作区"
                project.mkdir()
                check_launcher(installed,root/"私有配置",project)
                done("installed Windows GUI, direct and folder drop, exact child process and safe window close")
        done("fresh install through CLI, status from installed scripts and idempotent install")
        suite=fixture.Suite(binary,evidence,"")
        try:
            doctor=json.loads(suite.invoke("doctor")[0])
            assert doctor["product"]=="CodeAgent"
            suite.config("patch=true","workspace_write")
            cfg=(suite.home/"config.toml").read_bytes()
            file=suite.workspace/"calc.py"
            file.write_bytes(b"marker_alpha = 41\n")
            steps=[("read_file",{"path":"calc.py"}),("edit_file",{"operation":"splice","path":"calc.py","expected_sha256":"last_read",
                         "old_text":"41","text":"42"}),"Updated P-491"]
            start,req=suite.invoke("exec","Update calc.py from 41 to 42","--format","json",steps=steps)
            tid=json.loads(start)["thread_id"]
            assert len(req)==3 and file.read_bytes()==b"marker_alpha = 42\n"
            resume,req=suite.invoke("resume",tid,"Repeat identifier","--format","json",steps=["P-491"])
            assert json.loads(resume)["message"]=="P-491" and "Updated P-491" in str(req[0])
            done("installed product, scripted loopback turn, exact edit and resume")
            if a.server:
                subprocess.run([sys.executable,"-X","utf8",HERE/"test-first-run.py","--binary",binary,
                    "--evidence",evidence/"first-run","--server",a.server.resolve(),"--model",a.model.resolve(),
                    "--device",a.device,"--browser",a.browser],check=True,timeout=1000)
                record["model_run"]="first-run/first-run.json"
                done("packaged product local model, approval, restart, resume and cleanup")
            manifest=binary.with_name("NOTICE")
            saved=manifest.read_bytes()
            manifest.write_bytes(b"modified")
            reject(lambda:use("status"),"resource checksum")
            reject(lambda:use("uninstall"),"resource checksum")
            manifest.write_bytes(saved)
            if os.name!="nt":
                manifest.unlink()
                manifest.symlink_to(old_file)
                reject(lambda:use("status"),"link")
                manifest.unlink()
                manifest.write_bytes(saved)
            unrelated=binary.with_name("user.txt")
            unrelated.write_bytes(b"do not delete")
            reject(lambda:use("uninstall"),"unexpected installed file")
            assert unrelated.exists()
            unrelated.unlink()
            done("resource drift and unknown files block removal")

            preview=cmd("uninstall",install)
            assert preview["status"]=="preview" and preview["plan"]["active"]==key
            reject(lambda:use("uninstall",None,"0"*64),"approval expired")
            assert binary.exists() and old_file.exists()
            removed=cmd("uninstall",install,"--approve",preview["approval_sha256"],tool=bundled)
            assert removed["status"]=="uninstalled" and use("status")["status"]=="not_installed"
            assert old_file.read_bytes()==b"keep existing files" and not (install/key).exists()
            assert (suite.home/"config.toml").read_bytes()==cfg and file.read_bytes()==b"marker_alpha = 42\n"
            done("uninstall plan and confirmation preserve project edits, settings and unrelated files")
            use("install",package,receipt["sha256"])
            assert tid in {v["id"] for v in json.loads(suite.invoke("sessions")[0])}
            done("reinstallation sees prior session")
            preview=use("uninstall")
            interrupted=False
            unlink=Path.unlink
            def fail_once(path,*args,**kwargs):
                nonlocal interrupted
                if path.name=="NOTICE":
                    interrupted=True
                    raise PermissionError("in use")
                return unlink(path,*args,**kwargs)
            Path.unlink=fail_once
            try:
                use("uninstall",None,preview["approval_sha256"])
            except PermissionError:
                assert interrupted
            else:
                raise AssertionError("simulated failure was not detected")
            finally:
                Path.unlink=unlink
            reject(lambda:use("status"),"uninstall in progress")
            retry=use("uninstall")
            assert retry["status"]=="uninstall_pending" and preview["approval_sha256"]==retry["approval_sha256"]
            assert use("uninstall",None,retry["approval_sha256"])["status"]=="uninstalled"
            assert old_file.read_bytes()==b"keep existing files"
            record["status"]="passed"
            done("interrupted uninstall resumes from receipt without touching project files")
        finally:
            suite.server.shutdown()
            suite.server.server_close()


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--inventory",type=Path)
    p.add_argument("--launcher",type=Path)
    p.add_argument("--desktop",action="store_true")
    p.add_argument("--server",type=Path)
    p.add_argument("--model",type=Path)
    p.add_argument("--device",default="Vulkan1")
    p.add_argument("--browser",default="C:/Program Files/Google/Chrome/Application/chrome.exe")
    args=p.parse_args()
    if args.desktop and not args.launcher:
        p.error("--desktop requires --launcher")
    if bool(args.server)!=bool(args.model):
        p.error("give both --server and --model")
    exercise(args)
