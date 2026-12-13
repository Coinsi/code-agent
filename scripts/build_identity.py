"""Verify the declared inputs of a CodeAgent product binary without reading user state."""
from pathlib import Path
import hashlib
import json
import subprocess


def inputs(root):
    fixed=[".cargo/config.toml","Cargo.toml","Cargo.lock","rust-toolchain.toml",
           "config.example.toml","config.schema.json","upstream.lock.json"]
    files=[root/f for f in fixed]
    for p in (root/"crates").rglob("*"):
        if not p.is_file() or p.suffix not in (".rs",".toml",".css",".html",".js",".cjs",".py",".ttf"):
            continue
        if {"__pycache__","node_modules","target",".git"}.intersection(p.relative_to(root).parts):
            continue
        if p.is_symlink() or not p.resolve().is_relative_to(root.resolve()):
            raise ValueError("invalid product input")
        files.append(p)
    return {p.relative_to(root).as_posix():hashlib.sha256(p.read_bytes()).hexdigest()
            for p in sorted(files,key=lambda x:x.relative_to(root).as_posix())}


def source_sha256(items):
    h=hashlib.sha256()
    for name,sha in sorted(items.items()):
        h.update(name.encode("utf8")+b"\0"+bytes.fromhex(sha))
    return h.hexdigest()


def verify(build,root):
    items=inputs(root)
    commit=json.loads((root/"upstream.lock.json").read_bytes())["commit"]
    import tomllib
    pkg=tomllib.loads((root/"Cargo.toml").read_text("utf8"))["workspace"]["package"]
    fields={"schema":1,"version":pkg["version"],"inputs":len(items),"source_sha256":source_sha256(items),
            "upstream_commit":commit,"lock_sha256":items["Cargo.lock"],"rust_version":pkg["rust-version"]}
    mismatch=[key for key,value in fields.items() if build.get(key)!=value]
    if mismatch:
        raise ValueError("binary and product inputs differ for "+", ".join(mismatch))
    return items


def read_build(binary,root):
    data=json.loads(subprocess.check_output([binary.resolve(),"build-info"],stdin=subprocess.DEVNULL,timeout=30))
    verify(data,root)
    return data
