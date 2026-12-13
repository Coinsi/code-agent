"""Build and install a pinned CodeAgent package without changing project data.

An install accepts the expected SHA-256 from a separately trusted channel. A failed
validation leaves the active version available. Installations use one native ABI.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import stat
import subprocess
import tempfile
import time
import zipfile


def digest(data):
    return hashlib.sha256(data).hexdigest()


def abi():
    return platform.system().lower() + "-" + platform.machine().lower()


def executable():
    return "codeagent.exe" if os.name == "nt" else "codeagent"


def mutate(fn,*args):
    # A recently exited executable can still hold its parent directory on
    # Windows. Keep the install lock and never retry a whole installation.
    for index in range(10):
        try:
            return fn(*args)
        except PermissionError as error:
            if index>=9 or os.name!="nt" or getattr(error,"winerror",None) not in (5,32,33):
                raise
            time.sleep(min(0.02*2**index,1))


def publish(path, content):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as temp:
        try:
            temp.write(content)
            temp.flush()
            os.fsync(temp.fileno())
            name = temp.name
        except BaseException:
            Path(temp.name).unlink(missing_ok=True)
            raise
    try:
        mutate(os.replace,name,path)
    finally:
        Path(name).unlink(missing_ok=True)


ROOT = Path(__file__).resolve().parents[1]
# Always extract a fixed flat set. Never infer filenames from archive entries.
CLASSIC = {"LICENSE":"LICENSE","NOTICE":"NOTICE","README.md":"README.md","config.example.toml":"config.example.toml",
             "package-release.py":"scripts/package-release.py", "update_feed.py":"scripts/update_feed.py",
             "requirements-update.txt":"scripts/requirements-update.txt"}
PORTABLE = {**CLASSIC, "README.md":"docs/quickstart.md","config.schema.json":"config.schema.json",
             "operator-guide.md":"docs/operator-guide.md"}
RESOURCES = {**PORTABLE, "OFL.txt":"crates/codeagent-cli/assets/OFL.txt"}
LAUNCHER = "CodeAgent Desktop.exe"
INVENTORY = {"inventory.json", "dependencies.spdx.json", "THIRD-PARTY-NOTICES.txt"}
MAX_BUNDLE = 768 << 20
MAX_NOTICES = 32 << 20


def regular(path):
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or
            getattr(info,"st_file_attributes",0) & stat.FILE_ATTRIBUTE_REPARSE_POINT):
        raise ValueError("unexpected link or file type in installation")


def directory(path):
    info = path.lstat()
    if not stat.S_ISDIR(info.st_mode) or getattr(info,"st_file_attributes",0)&stat.FILE_ATTRIBUTE_REPARSE_POINT:
        raise ValueError("unexpected link or directory in installation")


def lexists(path):
    return os.path.lexists(path)


def file_hash(path):
    regular(path)
    with path.open("rb") as source:
        return hashlib.file_digest(source,"sha256").hexdigest()


def recognized(resources, *, archive=False):
    # Legacy resource-free receipts are only valid for the original format.
    if not resources:
        return not archive
    layouts = [set(CLASSIC), set(PORTABLE), set(RESOURCES)]
    if os.name == "nt":
        layouts.extend([set(PORTABLE) | {LAUNCHER}, set(RESOURCES) | {LAUNCHER}])
    return any(set(resources)==layout|extra for layout in layouts for extra in [set(), INVENTORY])


def pack(binary, path, inventory=None, launcher=None):
    name = executable()
    data = binary.read_bytes()
    if not data or len(data)>MAX_BUNDLE:
        raise ValueError("invalid binary size")
    version = subprocess.check_output([binary,"--version"],encoding="utf8",timeout=25).strip()
    files = {key:(ROOT/relative).read_bytes() for key,relative in RESOURCES.items()}
    if launcher is not None:
        if os.name != "nt":
            raise ValueError("the desktop launcher requires Windows")
        regular(launcher)
        files[LAUNCHER]=launcher.read_bytes()
        if not files[LAUNCHER].startswith(b"MZ"):
            raise ValueError("invalid Windows launcher")
    if inventory is not None:
        files.update({key:(inventory/key).read_bytes() for key in sorted(INVENTORY)})
        record = json.loads(files["inventory.json"])
        if (record["binary_sha256"]!=digest(data) or record["lock_sha256"]!=digest((ROOT/"Cargo.lock").read_bytes())
                or record["target"]!=record["host"] or record["upstream"]!=json.loads((ROOT/"upstream.lock.json").read_bytes())["commit"]):
            raise ValueError("inventory and binary, target or source lock differ")
        if (record.get("schema")!=2 or digest(files["dependencies.spdx.json"])!=record.get("spdx_sha256")
                or digest(files["THIRD-PARTY-NOTICES.txt"])!=record.get("notice_sha256")):
            raise ValueError("inventory requires verified notices and SPDX digests")
        # Only packaging uses checkout tools. Installation of a pinned archive
        # remains self-contained, including installations of older formats.
        import runpy
        read_build=runpy.run_path(str(Path(__file__).with_name("build_identity.py")))["read_build"]
        if (record["build"]!=read_build(binary,ROOT) or record["build"]["target"]!=record["target"]
                or record["build"]["host"]!=record["host"] or file_hash(binary)!=digest(data)):
            raise ValueError("inventory source and package build differ")
    if sum(map(len,files.values()))>MAX_NOTICES:
        raise ValueError("package resources too large")
    manifest = {"schema":2,"target":abi(),"version":version,"file":name,"size":len(data),"sha256":digest(data),
                "resources":{key:{"size":len(content),"sha256":digest(content)} for key,content in files.items()}}
    if inventory is not None:
        manifest["build"]=record["build"]
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=3) as archive:
        for filename, content in [("manifest.json",json.dumps(manifest,sort_keys=True).encode()),(name,data),*files.items()]:
            info=zipfile.ZipInfo(filename, date_time=(1980, 1, 1, 0, 0, 0))
            info.create_system=3
            info.external_attr=(0o100755 if filename in (name, LAUNCHER) else 0o100644)<<16
            archive.writestr(info, content, compress_type=zipfile.ZIP_DEFLATED, compresslevel=3)
    return {"path":str(path),"sha256":file_hash(path),"manifest":manifest}


def contents(archive, expected):
    name=executable()
    with archive.open("rb") as source:
        if os.fstat(source.fileno()).st_size>MAX_BUNDLE:
            raise ValueError("package too large")
        if hashlib.file_digest(source,"sha256").hexdigest()!=identity(expected):
            raise ValueError("package checksum mismatch")
        source.seek(0)
        with zipfile.ZipFile(source) as package:
            if package.getinfo("manifest.json").file_size>16384 or package.getinfo(name).file_size>MAX_BUNDLE:
                raise ValueError("invalid manifest or binary size")
            manifest=json.loads(package.read("manifest.json"))
            if manifest["schema"] not in (1,2) or (manifest["target"],manifest["file"])!=(abi(),name):
                raise ValueError("incompatible package")
            resources=manifest["resources"] if manifest["schema"]==2 else {}
            if not isinstance(resources,dict) or (manifest["schema"]==2 and not recognized(resources,archive=True)):
                raise ValueError("unexpected package resources")
            if sorted(package.namelist())!=sorted(["manifest.json",name,*resources]):
                raise ValueError("unexpected package layout")
            if sum(package.getinfo(f).file_size for f in resources)>MAX_NOTICES:
                raise ValueError("package resources too large")
            data={}
            for filename,entry in [(name,manifest),*resources.items()]:
                content=package.read(filename)
                if len(content)!=entry["size"] or digest(content)!=identity(entry["sha256"]):
                    raise ValueError("binary checksum mismatch" if filename==name else "resource checksum mismatch")
                data[filename]=content
        return manifest,data


def identity(value):
    if not isinstance(value,str) or not re.fullmatch("[a-f0-9]{64}", value):
        raise ValueError("invalid version digest")
    return value


def lock_install(stream):
    if os.name == "nt":
        import msvcrt
        stream.seek(0)
        msvcrt.locking(stream.fileno(), msvcrt.LK_NBLCK, 1)
    else:
        import fcntl
        fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)


def variants(state):
    if not state:
        return {}
    if state["schema"] not in (1,2):
        raise ValueError("unsupported installation schema")
    versions=state.get("versions",{})
    for field in ("active","previous"):
        if state.get(field):
            versions.setdefault(identity(state[field]),{})
    for version,values in versions.items():
        identity(version)
        if not isinstance(values,dict) or not recognized(values):
            raise ValueError("invalid receipt")
        for checksum in values.values():
            identity(checksum)
    return versions


def verify(root,version,resources,partial=False):
    folder=root/identity(version)
    approved={executable():version,**resources}
    if partial and not lexists(folder):
        return []
    directory(folder)
    if set(os.listdir(folder))-set(approved):
        raise ValueError("unexpected installed file, move unrelated files out of the version directory")
    verified=[]
    for name,sha in approved.items():
        path=folder/name
        if partial and not lexists(path):
            continue
        if file_hash(path)!=identity(sha):
            raise ValueError("installed binary checksum mismatch" if name==executable() else "installed resource checksum mismatch")
        verified.append(path)
    return verified


def uninstall(root,pointer,state,versions,approved):
    # Only remove exact recorded files. No glob deletion or home traversal.
    if not versions:
        return {"status":"not_installed"}
    plan={"schema":1,"root":str(root.resolve()),"active":state.get("active"),"versions":versions}
    confirmation=digest(json.dumps(plan,sort_keys=True).encode())
    pending=state.get("uninstalling")
    if pending and pending!=confirmation:
        raise ValueError("uninstall record changed")
    work={k:verify(root,k,v,partial=bool(pending)) for k,v in versions.items()}
    if not approved:
        return {"status":"uninstall_pending" if pending else "preview","plan":plan,
                "preserves":"home, workspaces, update history","approval_sha256":confirmation}
    if identity(approved)!=confirmation:
        raise ValueError("uninstall approval expired")
    if not pending:
        publish(pointer,json.dumps({**state,"uninstalling":confirmation}).encode())
    for key,files in work.items():
        for path in files:
            mutate(path.unlink)
        folder=root/key
        if lexists(folder):
            mutate(folder.rmdir)
    mutate(pointer.unlink)
    return {"status":"uninstalled","removed":sorted(versions),"preserved":"home, workspaces, update history"}


def install(action, root, archive=None, expected=None):
    if action not in ("install","rollback","status","uninstall"):
        raise ValueError("invalid action")
    if action=="install":
        root.mkdir(mode=0o700,parents=True,exist_ok=True)
    if not lexists(root) and action in ("status","uninstall"):
        return {"status":"not_installed"}
    directory(root)
    name=executable()
    lock=root/"install.lock"
    if lexists(lock):
        regular(lock)
    with lock.open("a+b") as guard:
        lock_install(guard)
        pointer=root/"current.json"
        state={}
        if lexists(pointer):
            regular(pointer)
            if pointer.stat().st_size>1<<20:
                raise ValueError("invalid installation receipt")
            state=json.loads(pointer.read_bytes())
        versions=variants(state)
        if action=="uninstall":
            return uninstall(root,pointer,state,versions,expected)
        if state.get("uninstalling"):
            raise ValueError("uninstall in progress. Resume with uninstall")
        if action=="status" and not state:
            return {"status":"not_installed"}
        if action=="install":
            manifest,data=contents(archive,expected)
            version=manifest["sha256"]
            resources={key:v["sha256"] for key,v in manifest.get("resources",{}).items()}
            if version in versions and versions[version]!=resources:
                raise ValueError("conflicting resources for the same installed executable")
            dest=root/version
            if not lexists(dest):
                with tempfile.TemporaryDirectory(prefix=".install-",dir=root) as tmp:
                    staged=Path(tmp)/"version"
                    staged.mkdir()
                    for key,content in data.items():
                        publish(staged/key,content)
                    (staged/name).chmod(0o755)
                    mutate(staged.rename,dest)
            versions[version]=resources
        elif action=="rollback":
            version=identity(state.get("previous") or "")
        else:
            version=identity(state.get("active") or "")
        verify(root,version,versions[version])
        binary=root/version/name
        if action=="install" and subprocess.check_output([binary.resolve(),"--version"],cwd=root.resolve(),timeout=25,encoding="utf8").strip()!=manifest["version"]:
            raise ValueError("version self-check failed")
        if action!="status" and version!=state.get("active"):
            state={"schema":2,"active":version,"previous":state.get("active"),"versions":versions}
            data=json.dumps(state,sort_keys=True).encode()
            if len(data)>1<<20:
                raise ValueError("installation receipt exceeds size limit")
            publish(pointer,data)
        return {"status":"installed","schema":state["schema"],"active":state["active"],"previous":state.get("previous"),
                "binary":str(binary),"versions":sorted(versions)}


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    commands = cli.add_subparsers(dest="command", required=True)
    build = commands.add_parser("pack")
    build.add_argument("binary", type=Path)
    build.add_argument("archive", type=Path)
    build.add_argument("--launcher",type=Path,help="Optional Windows GUI launcher, built from scripts/desktop-launcher.rs")
    build.add_argument("--inventory",type=Path,help="inventory.py output tied to this binary")
    for name in ("install", "rollback", "status","uninstall"):
        cmd = commands.add_parser(name)
        cmd.add_argument("root", type=Path)
        if name=="uninstall":
            cmd.add_argument("--approve", help="Digest returned by the uninstall preview")
        if name == "install":
            cmd.add_argument("archive", type=Path)
            cmd.add_argument("--sha256", required=True)
    for name in ("check", "update"):
        cmd = commands.add_parser(name)
        cmd.add_argument("root", type=Path)
        cmd.add_argument("--url", required=True, help="TUF feed root (HTTPS or literal loopback)")
        cmd.add_argument("--channel", default="stable")
        cmd.add_argument("--bootstrap", required=True, type=Path, help="out-of-band root metadata")
        cmd.add_argument("--root-sha256", required=True)
        if name == "update":
            cmd.add_argument("--approve", required=True, help="reviewed package digest from check")
    a = cli.parse_args()
    if a.command == "pack":
        result = pack(a.binary.resolve(), a.archive,a.inventory,a.launcher)
    elif a.command=="uninstall":
        result=install(a.command,a.root.absolute(),expected=a.approve)
    elif a.command in ("check", "update"):
        # Load the adjacent helper without populating __pycache__ in the
        # version directory. Its fixed inventory must survive update checks.
        import sys
        import importlib.util
        spec=importlib.util.spec_from_file_location("update_feed",Path(__file__).resolve().with_name("update_feed.py"))
        feed=importlib.util.module_from_spec(spec)
        sys.dont_write_bytecode=True
        spec.loader.exec_module(feed)
        result = feed.channel(sys.modules[__name__], a.root.absolute(), a.url, a.channel, a.bootstrap,
                         a.root_sha256, getattr(a, "approve", None))
    else:
        result = install(a.command, a.root.absolute(), getattr(a, "archive", None), getattr(a, "sha256", None))
    print(json.dumps(result))


if __name__ == "__main__":
    main()
