"""Create and smoke-test a local, ad-hoc signed macOS application from a verified package."""
from pathlib import Path
import argparse
import hashlib
import json
import os
import plistlib
import subprocess
import sys
import tempfile
import zipfile


def execute(*command, **kw):
    return subprocess.run(command,check=True,timeout=240,**kw)


def sign(path):
    execute("/usr/bin/codesign","--force","--sign","-","--timestamp=none",path)
    execute("/usr/bin/codesign","--verify","--strict","--verbose=2",path)


def package(source, out):
    if sys.platform!="darwin" or out.exists():
        raise ValueError("Requires a Mac and a new archive path")
    with tempfile.TemporaryDirectory() as folder, zipfile.ZipFile(source) as portable:
        root=Path(folder)
        app=root/"CodeAgent.app"
        mac=app/"Contents/MacOS"
        resources=app/"Contents/Resources"
        mac.mkdir(parents=True)
        resources.mkdir()
        manifest=json.loads(portable.read("manifest.json"))
        cli=mac/"codeagent"
        launcher=mac/"CodeAgentLauncher"
        cli.write_bytes(portable.read("codeagent"))
        cli.chmod(0o755)
        if hashlib.file_digest(cli.open("rb"),"sha256").hexdigest()!=manifest["sha256"]:
            raise ValueError("Wrong input binary")
        for name in ["LICENSE","NOTICE","OFL.txt","README.md","operator-guide.md","config.example.toml",
                     "config.schema.json","THIRD-PARTY-NOTICES.txt","dependencies.spdx.json"]:
            data=portable.read(name)
            if hashlib.sha256(data).hexdigest()!=manifest["resources"][name]["sha256"]:
                raise ValueError("Wrong resource "+name)
            (resources/name).write_bytes(data)
        stamp=manifest["build"]
        version=stamp["version"].split("-")[0]
        settings={"CFBundleExecutable":launcher.name,"CFBundleIdentifier":"io.github.coinsi.codeagent",
            "CFBundleName":"CodeAgent","CFBundleDisplayName":"CodeAgent",
            "CFBundlePackageType":"APPL","CFBundleInfoDictionaryVersion":"6.0",
            "CFBundleDevelopmentRegion":"zh_CN","CFBundleShortVersionString":version,
            "CFBundleVersion":str(int(os.environ.get("GITHUB_RUN_NUMBER","1"))),
            "NSHighResolutionCapable":True,"LSMinimumSystemVersion":os.environ.get("MACOSX_DEPLOYMENT_TARGET","13.0")}
        (app/"Contents/Info.plist").write_bytes(plistlib.dumps(settings))
        execute("/usr/bin/plutil","-lint",app/"Contents/Info.plist")
        execute("rustc","--edition","2024","-C","opt-level=s","-D","warnings",Path(__file__).with_name("launcher.rs"),"-o",launcher)
        sign(cli)
        sign(launcher)
        sign(app)
        execute("/usr/bin/ditto","-c","-k","--keepParent","--norsrc",app,out)
        copy=root/"copy"
        execute("/usr/bin/ditto","-x","-k",out,copy)
        installed=copy/"CodeAgent.app"
        execute("/usr/bin/codesign","--verify","--deep","--strict","--verbose=2",installed)
        after=execute(installed/"Contents/MacOS/CodeAgentLauncher","--check",capture_output=True)
        if json.loads(after.stdout)!=stamp:
            raise ValueError("Launcher did not start the verified product")
        print("Verified archived app",stamp["target"],stamp["version"],flush=True)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("portable",type=Path)
    parser.add_argument("output",type=Path)
    a=parser.parse_args()
    package(a.portable.resolve(strict=True),a.output.resolve())
