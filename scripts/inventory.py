"""Describe the locked target-specific Cargo build graph and collect notices.

Run in the same checkout with the same target as the build. Only normal and
build dependencies reachable from codeagent-cli are included. Neither this
source inventory nor a schema check constitutes a legal review.
"""
import argparse
import build_identity
from collections import defaultdict
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile
import tomllib
import uuid

ROOT = Path(__file__).resolve().parents[1]


def digest(data):
    return hashlib.sha256(data).hexdigest()


def run(*args):
    return subprocess.check_output(args, cwd=ROOT, encoding="utf8")


def provenance(target):
    # metadata includes conditional packages outside this feature selection.
    # Intersect with cargo tree and reconstruct its depth-first parent edges.
    flags = ["--locked","--offline"]
    meta = json.loads(run("cargo","metadata",*flags,"--format-version","1","--filter-platform",target))
    tree = run("cargo","tree",*flags,"--target",target,"-e","normal,build","--prefix","depth",
               "--format","{p}|{f}","--charset","ascii","-p","codeagent-cli")
    # Build scripts and proc macros run on the host even during a cross build.
    host_target=host()
    packages={p["id"]:p for p in meta["packages"]}
    if target!=host_target:
        host_meta=json.loads(run("cargo","metadata",*flags,"--format-version","1","--filter-platform",host_target))
        packages.update({p["id"]:p for p in host_meta["packages"]})
    candidates = defaultdict(list)
    for p in packages.values():
        candidates[(p["name"], p["version"])].append(p)
    selected = {}
    edges = set()
    stack = []
    enabled = defaultdict(set)
    for line in tree.splitlines():
        match = re.fullmatch(r"(\d+)([a-zA-Z][\w-]*) v([^ |]+)[^|]*\|(.*)",line)
        if match is None:
            raise ValueError("unrecognized Cargo package record")
        level,name,version,features = match.groups()
        level = int(level)
        if level > len(stack) or len(candidates[name,version])!=1:
            raise ValueError(f"ambiguous package or depth: {name} {version}")
        key = name+"@"+version
        selected[key] = candidates[name,version][0]
        enabled[key].update(filter(None,features.removesuffix("(*)").strip().split(",")))
        if level:
            edges.add((stack[level-1],key))
        stack[level:] = [key]
    if len(selected)<5 or not stack or not stack[0].startswith("codeagent-cli@"):
        raise ValueError("incomplete Cargo dependency graph")
    checksums = {}
    for item in tomllib.loads((ROOT/"Cargo.lock").read_text("utf8"))["package"]:
        checksums[(item["name"],item["version"],item.get("source"))] = item.get("checksum")
    return selected, enabled, sorted(edges), checksums, stack[0]


def read_text(path):
    if path.is_symlink() or not path.is_file() or path.stat().st_size>2<<20:
        raise ValueError("unexpected license file")
    return path.read_bytes().decode("utf8").strip()


def source_notice(package, root, path):
    """Resolve a Git workspace license from the pinned commit, on both
    symlink-enabled Unix checkouts and Windows core.symlinks=false."""
    source=package.get("source") or ""
    if not source.startswith("git+"):
        if not path.resolve().is_relative_to(root.resolve()):
            raise ValueError("external license path")
        return read_text(path)
    revision=source.rsplit("#",1)[-1]
    if not re.fullmatch(r"[0-9a-f]{40}",revision):
        raise ValueError("missing Git notice revision")
    def git(*args):
        return subprocess.check_output(["git","--no-replace-objects","-C",str(root),*args],
                                        env={**os.environ,"GIT_NO_LAZY_FETCH":"1","GIT_TERMINAL_PROMPT":"0"})
    top=Path(os.fsdecode(git("rev-parse","--show-toplevel")).strip()).resolve()
    if git("rev-parse","--verify","HEAD").strip().decode()!=revision:
        raise ValueError("Git dependency is on another revision")
    name=(root.resolve()/path.relative_to(root)).relative_to(top)
    for _ in range(4):
        key=name.as_posix()
        entry=git("--literal-pathspecs","ls-tree","--full-tree","-z",revision,"--",key)
        if not entry or entry.count(b"\0")!=1:
            raise ValueError("untracked Git license "+key)
        modes,raw=entry.removesuffix(b"\0").split(b"\t",1)
        mode,typ,blob=modes.decode().split()
        if typ!="blob" or raw.decode()!=key or int(git("cat-file","-s",blob))>2<<20:
            raise ValueError("unexpected Git license object")
        data=git("cat-file","blob",blob).decode("utf8")
        if mode in ("100644","100755"):
            return data.strip()
        if mode!="120000" or Path(data).is_absolute() or "\\" in data or ":" in data:
            raise ValueError("unexpected Git license link")
        # Normalize only Git-internal relative paths. Never dereference them on disk.
        name=Path(os.path.normpath(name.parent/data))
        if ".." in name.parts or name.is_absolute():
            raise ValueError("external Git license link")
    raise ValueError("too many Git license links")


def asset_notices(package):
    root=Path(package["manifest_path"]).parent
    paths = set()
    for f in root.iterdir():
        if f.name.lower().startswith(("licence","license","copyright","copying","unlicense","notice")):
            if f.is_file():
                paths.add(f)
            elif f.is_dir():
                paths.update(p for p in f.rglob("*") if p.is_file() and p.suffix.lower() in ("",".txt",".md"))
    if package["name"]=="epaint_default_fonts":
        paths.update((root/"fonts").glob("*.txt"))
    if package["name"]=="aws-lc-sys":
        paths.update(p for p in (root/"aws-lc").glob("*") if p.name.upper().startswith(("LICENSE","NOTICE")))
    if package["name"]=="libsqlite3-sys":
        paths.update(p for p in root.glob("*/LICENSE*") if p.is_file())
    for path in sorted(paths):
        yield path.relative_to(root).as_posix(),source_notice(package,root,path)


def spdx_id(key):
    return "SPDXRef-"+re.sub("[^a-zA-Z0-9.-]","-",key)+"-"+digest(key.encode())[:10]


def license_expression(s):
    return re.sub(r"\s*/\s*"," OR ",s) if s else "NOASSERTION"


def source(p, commit):
    src=p["source"]
    if not src:
        manifest=Path(p["manifest_path"]).resolve()
        if manifest.is_relative_to(ROOT/"vendor"/"codex"):
            return f"https://github.com/openai/codex/tree/{commit}", "upstream"
        if not manifest.is_relative_to(ROOT/"crates"):
            raise ValueError("unexpected local dependency")
        return "NOASSERTION", "product"
    if src.startswith("registry+https://github.com/rust-lang/crates.io-index"):
        return "https://crates.io/api/v1/crates/"+p["name"]+"/"+p["version"]+"/download", "registry"
    if src.startswith("git+https://") and re.search(r"#[a-f0-9]{40}$",src):
        return src, "git"
    raise ValueError("unrecognized package source")


def relation(a,kind,b):
    return {"spdxElementId":a,"relationshipType":kind,"relatedSpdxElement":b}

def verify_upstream(commit, archive=None, pinned=None):
    if not archive:
        if pinned:
            raise ValueError("supply both archive path and independently pinned digest")
        if run("git","-C","vendor/codex","rev-parse","HEAD").strip()!=commit:
            raise ValueError("upstream differs from lock")
        if run("git","-C","vendor/codex","status","--porcelain","--untracked-files=normal").strip():
            raise ValueError("uncommitted upstream changes")
        return {"kind":"git","tree":run("git","-C","vendor/codex","rev-parse","HEAD^{tree}").strip()}
    if not pinned or not re.fullmatch(r"[0-9a-fA-F]{64}",pinned):
        raise ValueError("the archive digest must be pinned separately")
    checkout=ROOT/"vendor"/"codex"
    if checkout.is_symlink() or not checkout.is_dir():
        raise ValueError("invalid upstream checkout")
    expected=set()
    with archive.open("rb") as source:
        if hashlib.file_digest(source,"sha256").hexdigest()!=pinned.lower():
            raise ValueError("upstream archive checksum mismatch")
        source.seek(0)
        with tarfile.open(mode="r:",fileobj=source) as tar:
            if tar.pax_headers.get("comment")!=commit:
                raise ValueError("upstream git archive commit differs from lock")
            for item in tar:
                rel=Path(item.name)
                if (rel.is_absolute() or ".." in rel.parts or "\\" in item.name or
                    rel.parts[:2]!=("vendor","codex") or rel in expected):
                    raise ValueError("invalid upstream member")
                expected.add(rel)
                path=ROOT/rel
                if item.isdir():
                    ok=not path.is_symlink() and path.is_dir()
                elif item.issym():
                    ok=path.is_symlink() and os.readlink(path)==item.linkname
                elif item.isfile():
                    ok=not path.is_symlink() and path.is_file() and path.stat().st_size==item.size
                    if ok:
                        with path.open("rb") as disk, tar.extractfile(item) as original:
                            ok=hashlib.file_digest(disk,"sha256").digest()==hashlib.file_digest(original,"sha256").digest()
                else:
                    ok=False
                if not ok:
                    raise ValueError(f"upstream archive and checkout differ at {rel}")
    actual={checkout.relative_to(ROOT),*(p.relative_to(ROOT) for p in checkout.rglob("*"))}
    if actual!=expected or len(actual)<100:
        raise ValueError("upstream checkout has unaccounted files")
    return {"kind":"git-archive","digest":pinned.lower(),"entries":len(actual)}


def generate(target, out, binary=None, archive=None, pinned=None):
    out.mkdir(parents=True,exist_ok=True)
    selected,enabled,edges,checksums,root=provenance(target)
    lock=json.loads((ROOT/"upstream.lock.json").read_bytes())
    commit=lock["commit"]
    verified=verify_upstream(commit,archive,pinned)
    packages=[]
    counts=defaultdict(int)
    warnings=[]
    contents={}
    index=[]
    texts=defaultdict(list)
    extra=json.loads((ROOT/"licenses"/"sources.json").read_bytes())
    for key,p in sorted(selected.items()):
        download,kind=source(p,commit)
        counts[kind]+=1
        checksum=checksums[p["name"],p["version"],p["source"]]
        if kind=="registry" and not checksum:
            raise ValueError("missing registry checksum")
        license_id=license_expression(p.get("license"))
        row={"SPDXID":spdx_id(key),"name":p["name"],"versionInfo":p["version"],"filesAnalyzed":False,
             "downloadLocation":download,"licenseDeclared":license_id,"licenseConcluded":"NOASSERTION",
             "copyrightText":"NOASSERTION","primaryPackagePurpose":"APPLICATION" if key==root else "LIBRARY",
             "comment":"MSRV "+(p.get("rust_version") or "unknown")+". Features: "+",".join(sorted(enabled[key]))}
        if checksum:
            row["checksums"]=[{"algorithm":"SHA256","checksumValue":checksum}]
        packages.append(row)
        index.append("\n"+key+" | "+license_id+" | "+kind)
        if download!="NOASSERTION":
            index.append(download)
        if p.get("authors"):
            index.append("Declared authors: "+", ".join(p["authors"]))
        files=list(asset_notices(p))
        if key in extra:
            record=extra[key]
            path=ROOT/"licenses"/record["file"]
            if path.parent!=ROOT/"licenses" or digest(path.read_bytes())!=record["sha256"]:
                raise ValueError("supplemental notice digest mismatch for "+key)
            files.append((record["file"],read_text(path)))
            index.append("Source notice: "+record["source"])
            if record["file"]=="objc2-new.txt":
                files.append(("LICENSE.txt from earlier objc2 revision 4fc083f1",read_text(ROOT/"licenses/objc2-old.txt")))
        if not files:
            if "Apache-2.0" in license_id:
                index.append("See bundled Apache-2.0 text in LICENSE.")
            elif license_id=="MIT":
                warnings.append(key+" declares MIT but no original license file was found. Check author attribution before distribution.")
                files.append(("MIT template from SPDX license-list-data v3.27.0, original notice unavailable",
                              read_text(ROOT/"licenses"/"MIT-template.txt")))
            else:
                warnings.append(key+" has no packaged license text. Review "+license_id)
        for name,text in files:
            sha=digest(text.encode())
            contents[sha]=text
            texts[sha].append(f"{key}/{name}")
            index.append(f"Notice {sha[:16]} ({name})")
    ids={p["SPDXID"] for p in packages}
    if len(ids)!=len(selected):
        raise ValueError("ambiguous SPDX IDs")
    relations=[relation("SPDXRef-DOCUMENT","DESCRIBES",spdx_id(root))]
    relations.extend(relation(spdx_id(a),"DEPENDS_ON",spdx_id(b)) for a,b in edges)
    locked=digest((ROOT/"Cargo.lock").read_bytes())
    pkg_hash=None
    items=build_identity.inputs(ROOT)
    source_digest=build_identity.source_sha256(items)
    declared={k:v.get("rust_version") for k,v in selected.items()}
    by_version=defaultdict(list)
    for k,v in declared.items():
        by_version[v or "unknown"].append(k)
    cargo=tomllib.loads((ROOT/"Cargo.toml").read_text("utf8"))
    minimum=cargo["workspace"]["package"]["rust-version"]
    def pair(version):
        return tuple(int(x) for x in version.split(".")[:2])
    above={k:v for k,v in declared.items() if v and pair(v)>pair(minimum)}
    toolchain=run("rustc","-V").strip()
    metadata=None
    if above:
        raise ValueError("dependency declares higher minimum Rust than product: "+str(above))
    if binary:
        metadata=build_identity.read_build(binary,ROOT)
        if metadata["rustc"]!=toolchain or metadata["target"]!=target:
            raise ValueError("inventory toolchain or target differs from binary")
        with binary.open("rb") as f:
            pkg_hash=hashlib.file_digest(f,"sha256").hexdigest()
        if target!=host():
            raise ValueError("bind a binary only when building for this host")
    header=["CodeAgent third-party notices",f"Cargo target {target}, {len(packages)} packages (including build dependencies)",
            "Original notices and declared authors are listed below. Source locations identify the versions used.",
            "License expressions are declarations from each Cargo manifest. Automated collection may need corrections.",
            "Cargo.lock SHA-256 "+locked,"OpenAI Codex "+commit,"Review items: "+str(len(warnings)),*warnings]
    font="crates/codeagent-cli/assets/CodeAgentCJK-Regular.ttf"
    if font in items:
        font_notice=read_text(ROOT/"crates/codeagent-cli/assets/OFL.txt")
        if "SIL OPEN FONT LICENSE" not in font_notice:
            raise ValueError("Missing desktop font license")
        header.extend(["", "Embedded CodeAgent CJK Regular, SHA-256 "+items[font],
                       "Modified from Noto Sans SC. Static weight 400, renamed, all original characters retained.",
                       "https://github.com/google/fonts/tree/97b86ff6f36da243cc5de16185f9e82eebec2970/ofl/notosanssc",
                       font_notice,""])
    body=header+index
    for sha,notice in sorted(contents.items()):
        body.extend(["","\n--- "+sha[:16]+" ---",*texts[sha],"",notice])
    stamp=datetime.fromtimestamp(int(os.environ.get("SOURCE_DATE_EPOCH",datetime.now(timezone.utc).timestamp())),timezone.utc)
    spdx={"spdxVersion":"SPDX-2.3","SPDXID":"SPDXRef-DOCUMENT","dataLicense":"CC0-1.0",
        "name":root+"-"+target,
        "documentNamespace":"https://spdx.org/spdxdocs/codeagent-"+str(uuid.uuid5(uuid.NAMESPACE_OID,locked+target+(pkg_hash or "")+json.dumps(packages,sort_keys=True)+stamp.isoformat())),
        "creationInfo":{"creators":["Tool: CodeAgent-inventory-1"],"created":stamp.strftime("%Y-%m-%dT%H:%M:%SZ")},
        "comment":"Cargo normal and build dependency graph, default features. System libraries, optional tools and user models excluded.",
        "packages":packages,"relationships":relations}
    notice_bytes=("\n".join(body)+"\n").encode("utf8")
    spdx_bytes=(json.dumps(spdx,indent=2)+"\n").encode("utf8")
    summary={"schema":2,"root":root,"target":target,"host":host(),"toolchain":toolchain,
         "build":metadata,"source_sha256":source_digest,
         "rust_version":minimum,"rust_declarations":{v:len(p) for v,p in sorted(by_version.items())},
         "notice_sha256":digest(notice_bytes),"spdx_sha256":digest(spdx_bytes),
         "upstream":commit,"source_verification":verified,"lock_sha256":locked,"binary_sha256":pkg_hash,"packages":len(packages),"edges":len(edges),
         "origins":dict(counts),"unique_texts":len(contents),"requires_review":warnings}
    for name,content in [("dependencies.spdx.json",json.dumps(spdx,indent=2)),
                         ("inventory.json",json.dumps(summary,indent=2)),("THIRD-PARTY-NOTICES.txt","\n".join(body))]:
        (out/name).write_text(content+"\n",encoding="utf8",newline="\n")
    print(json.dumps({k:v for k,v in summary.items() if k not in ("rust_declarations","build")}))
    return summary


def host():
    return next(s[6:] for s in run("rustc","-vV").splitlines() if s.startswith("host: "))


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target",help="Rust target triple, default is rustc host")
    parser.add_argument("--binary",type=Path)
    parser.add_argument("--out",type=Path,required=True)
    parser.add_argument("--require-reviewed",action="store_true",help="Fail if any package still needs notice review")
    parser.add_argument("--source-archive",type=Path,help="pinned git-archive with vendor/codex/ prefix for offline builds without .git")
    parser.add_argument("--archive-sha256",help="trusted SHA-256 of --source-archive")
    args=parser.parse_args()
    info=generate(args.target or host(),args.out,args.binary,args.source_archive,args.archive_sha256)
    if args.require_reviewed and info["requires_review"]:
        raise SystemExit(2)
