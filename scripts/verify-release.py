"""Check native release archives without executing them or extracting their contents.

Run from a checkout of the release tag. For individual assets, use --asset FILE.
To prepare a complete release, put the archives in a new directory and add
--write-sums. With a directory and no flag, verify an existing download set.
"""
import argparse
import hashlib
import json
from pathlib import Path
import plistlib
import stat
import struct
import sys
import tomllib
import zipfile
from xml.etree import ElementTree

import build_identity

ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text("utf8"))["workspace"]["package"]["version"]
EXT = ROOT / "editors/vscode"
EXT_META = json.loads((EXT / "package.json").read_bytes())
VSIX = f'{EXT_META["name"]}-{EXT_META["version"]}.vsix'
SUMS = "SHA256SUMS.txt"
TARGETS = {
    "windows-x64": ("x86_64-pc-windows-msvc", "windows-amd64"),
    "linux-x64": ("x86_64-unknown-linux-gnu", "linux-x86_64"),
    "macos-arm64": ("aarch64-apple-darwin", "darwin-arm64"),
    "macos-x64": ("x86_64-apple-darwin", "darwin-x86_64"),
}
FILES = {f"CodeAgent-{key}.zip": key for key in TARGETS}
APPS = {f"CodeAgent-{key}-app.zip": key for key in TARGETS if key.startswith("macos")}
RESOURCES = {
    "LICENSE": "LICENSE", "NOTICE": "NOTICE", "README.md": "docs/quickstart.md",
    "OFL.txt": "crates/codeagent-cli/assets/OFL.txt",
    "operator-guide.md": "docs/operator-guide.md", "config.example.toml": "config.example.toml",
    "config.schema.json": "config.schema.json", "package-release.py": "scripts/package-release.py",
    "update_feed.py": "scripts/update_feed.py", "requirements-update.txt": "scripts/requirements-update.txt",
}
GRAPH = {"inventory.json", "dependencies.spdx.json", "THIRD-PARTY-NOTICES.txt"}
LAUNCHER = "CodeAgent Desktop.exe"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def file_digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def unique(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs), "Repeated JSON key")
    return obj


def read(archive, name):
    return json.loads(archive.read(name), object_pairs_hook=unique)


def check_members(archive, allowed):
    names = archive.namelist()
    require(len(set(names)) == len(names) and len(names) <= 64, "Unexpected ZIP entries")
    require(sum(i.file_size for i in archive.infolist()) < 768 << 20, "Archive too large")
    for info in archive.infolist():
        name = info.filename
        mode = info.external_attr >> 16
        require(not info.flag_bits & 1 and info.orig_filename == name, "Encrypted or ambiguous entry")
        if info.is_dir():
            require(stat.S_ISDIR(mode) and info.file_size == 0 and any(n.startswith(name) for n in allowed),
                    "Unexpected directory")
            continue
        require(name in allowed and stat.S_ISREG(mode), f"Unexpected member {name!r}")
        if not name.endswith((".exe", "/codeagent", "/CodeAgentLauncher")) and name != "codeagent":
            require(info.file_size < 32 << 20, "Unexpected resource size")
    members = {n for n in names if not n.endswith("/")}
    require(members == allowed, f"Missing members {sorted(allowed - members)}")


def mach_text(stream, file_size):
    """Compare executable code even after codesign has rewritten the load commands."""
    header = stream.read(32)
    require(len(header) == 32, "Missing Mach-O header")
    count, size = struct.unpack_from("<II", header, 16)
    require(1 <= count <= 4096 and 8 * count <= size <= 2 << 20, "Invalid Mach-O command table")
    commands = stream.read(size)
    require(len(commands) == size, "Truncated Mach-O commands")
    pos, code, minimum = 0, None, None
    for _ in range(count):
        require(pos + 8 <= size, "Truncated load command")
        command, length = struct.unpack_from("<II", commands, pos)
        require(length >= 8 and length % 8 == 0 and pos + length <= size, "Invalid load command")
        if command == 0x32:  # LC_BUILD_VERSION
            require(length >= 24 and minimum is None, "Invalid build version")
            platform, minimum = struct.unpack_from("<II", commands, pos + 8)
            require(platform == 1, "Expected macOS")
        elif command & 0x7fff_ffff in {0x0c, 0x18, 0x1f, 0x20, 0x23}:
            require(length >= 24, "Short dylib command")
            rel = struct.unpack_from("<I", commands, pos + 8)[0]
            require(24 <= rel < length, "Invalid dylib name offset")
            name, separator, _ = commands[pos + rel:pos + length].partition(b"\0")
            require(separator and name.startswith((b"/usr/lib/", b"/System/Library/"))
                    and b".." not in name.split(b"/"), f"Non-system macOS library {name[:180]!r}")
        elif command == 0x19:  # LC_SEGMENT_64 and section_64
            require(length >= 72, "Short Mach-O segment")
            sections = struct.unpack_from("<I", commands, pos + 64)[0]
            require(72 + sections * 80 == length, "Segment size mismatch")
            for start in range(pos + 72, pos + length, 80):
                section, segment, _, nbytes, offset = struct.unpack_from("<16s16sQQI", commands, start)
                if (section.rstrip(b"\0"), segment.rstrip(b"\0")) == (b"__text", b"__TEXT"):
                    require(code is None and offset >= 32 + size and nbytes and offset + nbytes <= file_size,
                            "Invalid Mach-O code section")
                    code = offset, nbytes
        pos += length
    require(pos == size and minimum == 13 << 16 and code is not None, "Check macOS target 13.0 and code")
    offset, remain = code
    stream.seek(offset)
    digest = hashlib.sha256()
    while remain:
        data = stream.read(min(remain, 1024 * 1024))
        require(data, "Truncated Mach-O code")
        digest.update(data)
        remain -= len(data)
    return digest.hexdigest()


def machine(archive, name, key):
    entry = archive.getinfo(name)
    require(entry.file_size > 4096, f"Short executable {name}")
    if key != "windows-x64":
        require((entry.external_attr >> 16) & 0o111, f"Missing executable bit {name}")
    with archive.open(name) as f:
        header = f.read(4096)
    if key == "windows-x64":
        pe = struct.unpack_from("<I", header, 0x3c)[0]
        require(header.startswith(b"MZ") and header[pe:pe+6] == b"PE\0\0\x64\x86", "Not Windows x64")
        require(header[pe+24:pe+26] == b"\x0b\x02", "Not PE32+")
        subsystem = struct.unpack_from("<H", header, pe+24+68)[0]
        require(subsystem == (2 if name == LAUNCHER else 3), f"Invalid subsystem {name}")
    elif key == "linux-x64":
        require(header.startswith(b"\x7fELF\x02\x01") and header[18:20] == b">\0", "Not Linux x64 ELF")
    else:
        cpu = 0x0100000c if key == "macos-arm64" else 0x01000007
        require(struct.unpack_from("<II", header) == (0xfeedfacf, cpu), "Wrong Mach-O CPU")
        require(struct.unpack_from("<I", header, 12)[0] == 2, "Not a Mach-O executable")
        with archive.open(name) as stream:
            return mach_text(stream, entry.file_size)


def portable(z, key):
    target, abi = TARGETS[key]
    exe = "codeagent.exe" if key == "windows-x64" else "codeagent"
    extra = {LAUNCHER} if key == "windows-x64" else set()
    resources = set(RESOURCES) | GRAPH | extra
    check_members(z, resources | {exe, "manifest.json"})
    manifest = read(z, "manifest.json")
    require(manifest["schema"] == 2 and manifest["version"] == "codeagent " + VERSION, "Unexpected version")
    require(manifest["target"] == abi and manifest["file"] == exe, "Portable archive target mismatch")
    require(set(manifest["resources"]) == resources, "Incorrect manifest resources")
    build = manifest["build"]
    build_identity.verify(build, ROOT)
    require(build["target"] == build["host"] == target and build["profile"] == "release", "Build mismatch")
    for item in extra | {exe}:
        machine(z, item, key)
    for name in sorted(resources | {exe}):
        rec = manifest if name == exe else manifest["resources"][name]
        require(rec["size"] == z.getinfo(name).file_size, f"Incorrect size of {name}")
        with z.open(name) as f:
            require(rec["sha256"] == hashlib.file_digest(f, "sha256").hexdigest(), f"Bad hash for {name}")
        if name in RESOURCES:
            require(file_digest(ROOT / RESOURCES[name]) == rec["sha256"], f"Resource differs from tag {name}")
    inventory = read(z, "inventory.json")
    require(inventory["schema"] == 2 and inventory["target"] == inventory["host"] == target
            and inventory["build"] == build and inventory["binary_sha256"] == manifest["sha256"]
            and inventory["source_sha256"] == build["source_sha256"]
            and inventory["upstream"] == build["upstream_commit"] and inventory["lock_sha256"] == build["lock_sha256"],
            "The inventory belongs to a different build")
    for field, name in (("spdx_sha256", "dependencies.spdx.json"), ("notice_sha256", "THIRD-PARTY-NOTICES.txt")):
        require(inventory[field] == manifest["resources"][name]["sha256"], f"Incorrect inventory {name}")
    graph = read(z, "dependencies.spdx.json")
    require(graph["spdxVersion"] == "SPDX-2.3" and graph["name"] == inventory["root"] + "-" + target
            and len(graph["packages"]) == inventory["packages"] > 0
            and len(graph["relationships"]) == inventory["edges"] + 1, "Incomplete SPDX inventory")
    ids = {node["SPDXID"] for node in graph["packages"]}
    require(len(ids) == inventory["packages"] and all(r["relatedSpdxElement"] in ids
            and r["spdxElementId"] in ids | {"SPDXRef-DOCUMENT"} for r in graph["relationships"]), "Invalid SPDX edges")
    return {"target": target, "binary_sha256": manifest["sha256"], "source_sha256": build["source_sha256"],
            "inventory": inventory["packages"], "notices_to_review": len(inventory["requires_review"])}


def app(z, key, sibling):
    base = "CodeAgent.app/Contents/"
    launcher = base + "MacOS/CodeAgentLauncher"
    cli = base + "MacOS/codeagent"
    info = base + "Info.plist"
    signature = base + "_CodeSignature/CodeResources"
    names = {"LICENSE", "NOTICE", "OFL.txt", "README.md", "operator-guide.md", "config.example.toml",
             "config.schema.json", "THIRD-PARTY-NOTICES.txt", "dependencies.spdx.json"}
    assets = {base + "Resources/" + n for n in names}
    check_members(z, assets | {launcher, cli, info, signature})
    machine(z, launcher, key)
    app_text = machine(z, cli, key)
    meta = plistlib.loads(z.read(info))
    require(meta["LSMinimumSystemVersion"] == "13.0" and meta["CFBundleExecutable"] == "CodeAgentLauncher"
            and meta["CFBundleIdentifier"] == "io.github.coinsi.codeagent"
            and meta["CFBundleShortVersionString"] == VERSION.split("-")[0], "Wrong app metadata")
    # Only macOS codesign verifies signatures. This checks the ZIP and its resource hashes.
    sealed = plistlib.loads(z.read(signature)).get("files2", {})
    for entry in assets:
        signed = sealed.get(entry.removeprefix(base), {})
        require(isinstance(signed, dict) and signed.get("hash2") == hashlib.sha256(z.read(entry)).digest(),
                "Resource hash absent or changed in app signature: " + entry)
    graph = read(z, base + "Resources/dependencies.spdx.json")
    require(graph["name"] == f"codeagent-cli@{VERSION}-" + TARGETS[key][0], "Wrong app inventory")
    for n in names & RESOURCES.keys():
        require(z.read(base + "Resources/" + n) == (ROOT / RESOURCES[n]).read_bytes(), "Wrong app resource " + n)
    if sibling is not None:
        require(not sibling.is_symlink(), "Unexpected sibling symlink")
        with zipfile.ZipFile(sibling) as portable_zip:
            require(machine(portable_zip, "codeagent", key) == app_text, "App CLI differs from portable code")
            for n in names:
                require(z.read(base + "Resources/" + n) == portable_zip.read(n), "App and portable differ " + n)
    require(z.testzip() is None, "Damaged app archive")
    return {"target": TARGETS[key][0], "bundle": meta["CFBundleShortVersionString"],
            "minimum": meta["LSMinimumSystemVersion"], "text_sha256": app_text}


def extension(z):
    source = {name: EXT / name for name in (
        "extension.js", "history.js", "client.js", "package.json", "package.nls.json",
        "package.nls.zh-cn.json", "README.md")}
    source.update({"LICENSE.txt": ROOT / "LICENSE", "NOTICE.txt": ROOT / "NOTICE"})
    check_members(z, {"extension/" + n for n in source} | {"extension.vsixmanifest", "[Content_Types].xml"})
    for name, path in source.items():
        require(path.read_bytes() == z.read("extension/" + name), "Wrong VSIX resource " + name)
    xml = {}
    for filename in ("extension.vsixmanifest", "[Content_Types].xml"):
        data = z.read(filename)
        require(len(data) < 65536 and b"<!" not in data and b"\0" not in data, "Unexpected VSIX metadata")
        xml[filename] = ElementTree.fromstring(data.decode("utf8"))
    manifest = xml["extension.vsixmanifest"]
    identity = manifest.findall("{*}Metadata/{*}Identity")
    require(len(identity) == 1 and all(identity[0].get(field) == EXT_META[key] for field, key in
            (("Id", "name"), ("Version", "version"), ("Publisher", "publisher"))), "Wrong VSIX metadata")
    paths = [a.get("Path") for a in manifest.findall("{*}Assets/{*}Asset")]
    require(sorted(paths) == ["extension/LICENSE.txt", "extension/README.md", "extension/package.json"],
            "Unexpected VSIX assets")
    require(z.testzip() is None, "Damaged VSIX")
    return {"version": EXT_META["version"], "extension": EXT_META["name"]}


def inspect(path, pair=False):
    name = path.name
    require(path.is_file() and not path.is_symlink() and path.stat().st_size < 768 << 20, "Invalid asset")
    with zipfile.ZipFile(path) as z:
        if name == VSIX:
            detail = extension(z)
        elif name in FILES:
            detail = portable(z, FILES[name])
        elif name in APPS:
            sibling = path.with_name(name.removesuffix("-app.zip") + ".zip") if pair else None
            detail = app(z, APPS[name], sibling)
        else:
            raise ValueError("Unknown asset " + name)
    return {"asset": name, "sha256": file_digest(path), "size": path.stat().st_size, **detail}


def checked_digests(root, index):
    """Bind downloads to the independently checked workflow and installed VSIX."""
    require(index["schema"] == 2 and index["draft"] is False and index["missing"] == [],
            "Use a completed verification index")
    require(index["source_sha256"] == build_identity.source_sha256(build_identity.inputs(root)),
            "Verification index was built for different sources")
    hashes = {}
    extra = index["extra"]
    from native_evidence import validate
    for label, arch in (("@winBuild", "windows-x64"), ("@linuxBuild", "linux-x64"),
                        ("@macArm", "macos-arm64"), ("@macIntel", "macos-x64")):
        record = extra[label]
        proof_path = root / "docs" / "validation" / (arch + ".json")
        require(record["kind"] == "native-build" and record["sha256"] == file_digest(proof_path),
                f"Invalid test record for {arch}")
        proof = json.loads(proof_path.read_bytes(), object_pairs_hook=unique)
        require(validate(proof) == record["checks"] and proof["architecture"] == arch
                and proof["run_url"] == record["run"] and proof["commit"] == record["commit"]
                and proof["assets"] == record["assets"] and proof["binary_sha256"] == record["binary_sha256"]
                and proof["build"] == record["build"], f"Wrong evidence for {arch}")
        hashes.update(proof["assets"])
    editor = extra["@editor"]
    require(editor["binary_sha256"] == extra["@winBuild"]["binary_sha256"]
            and editor["archive"] == VSIX and editor["checks"] >= 5, "Different VS Code integration test")
    hashes[VSIX] = editor["archive_sha256"]
    require(set(hashes) == set(FILES) | set(APPS) | {VSIX}, "Wrong download list")
    return hashes


def compare_evidence(rows, index_path):
    index = json.loads(index_path.read_bytes(), object_pairs_hook=unique)
    hashes = checked_digests(ROOT, index)
    for row in rows:
        require(row["sha256"] == hashes[row["asset"]], f'File differs from tested archive {row["asset"]}')


def verify(directory, write, evidence=None):
    expected = set(FILES) | set(APPS) | {VSIX}
    if not write:
        expected.add(SUMS)
    found = {p.name for p in directory.iterdir()}
    require(expected == found, f"Release file set differs {sorted(found ^ expected)}")
    rows = [inspect(directory / name, True) for name in sorted(expected - {SUMS})]
    if evidence is not None:
        compare_evidence(rows, evidence)
    sums = "".join(f'{row["sha256"]}  {row["asset"]}\n' for row in rows).encode("ascii")
    file = directory / SUMS
    if write:
        with file.open("xb") as f:
            f.write(sums)
    else:
        require(not file.is_symlink() and file.is_file() and file.read_bytes() == sums, "SHA256SUMS.txt mismatch")
    return rows


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("directory", type=Path, nargs="?")
    ap.add_argument("--write-sums", action="store_true")
    ap.add_argument("--asset", type=Path, action="append")
    ap.add_argument("--evidence", action="store_const", const=ROOT / "docs/verification-index.json",
                    help="Also compare each archive with tested release hashes in the checked-out tag.")
    a = ap.parse_args()
    if bool(a.directory) == bool(a.asset) or (a.write_sums and not a.directory):
        ap.error("Specify a directory or one or more --asset arguments")
    rows = verify(a.directory, a.write_sums, a.evidence) if a.directory else [inspect(p) for p in a.asset]
    if a.asset and a.evidence:
        compare_evidence(rows, a.evidence)
    for row in rows:
        print(json.dumps(row, sort_keys=True))


if __name__ == "__main__":
    try:
        main()
    except (ValueError, TypeError, KeyError, OSError, zipfile.BadZipFile, struct.error, ElementTree.ParseError) as error:
        sys.exit(f"Release verification failed: {error}")
