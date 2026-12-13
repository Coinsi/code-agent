"""Validate one downloaded native job, keeping a compact, path-free record.

Use a directory with the two unmodified artifact directories downloaded by
gh run download <run> --pattern '*' and a run.json from gh run view with
--json databaseId,attempt,displayTitle,headBranch,headSha,conclusion,event,url,jobs.
The metadata is checked for consistency, not a cryptographic attestation.
"""
import argparse
import importlib.util
import json
from pathlib import Path
import re
import struct
import zipfile

import build_identity

ROOT = Path(__file__).resolve().parents[1]
REPOSITORY = "https://github.com/Coinsi/code-agent"
EXPECTED = {"schema": 6, "guide": 8, "verification": 14, "memory": 6,
            "providers": 45, "basic": 13, "policy": 6, "cli": 6, "process": 6}
SYSTEMS = {"windows-x64": "Windows", "macos-x64": "Darwin",
           "macos-arm64": "Darwin", "linux-x64": "Linux"}
NATIVE = {"private-read", "outside-write", "workspace-write", "network", "diagnostic", "shell"}
REQUIRED = {"Compile the release", "Package and validate a clean install",
            "Exercise the product on this architecture", "Exercise command isolation",
            "Launch desktop and check the setup screen", "Save reports from this build",
            "Save native deliverables"}


def require(ok, label):
    if not ok:
        raise ValueError(label)


def read(path):
    return json.loads(path.read_bytes())


def validate(proof):
    """Also run on the tracked summary when rebuilding the feature index."""
    arch = proof["architecture"]
    system = SYSTEMS[arch]
    require(proof["schema"] == 1 and proof["status"] == "passed", arch)
    require(proof["run_url"] == f'{REPOSITORY}/actions/runs/{int(proof["run"])}'
            and int(proof["attempt"]) > 0 and re.fullmatch("[0-9a-f]{40}", proof["commit"]),
            "Invalid workflow identity")
    build = proof["build"]
    build_identity.verify(build, ROOT)
    os_part = {"Darwin": "apple-darwin", "Windows": "windows-msvc", "Linux": "linux-gnu"}[system]
    cpu = "aarch64" if arch.endswith("-arm64") else "x86_64"
    require(build["host"] == build["target"] and build["host"].startswith(cpu + "-")
            and build["host"].endswith(os_part) and build["profile"] == "release", "Wrong architecture")
    expected_files = {f"CodeAgent-{arch}.zip"}
    if system == "Darwin":
        expected_files.add(f"CodeAgent-{arch}-app.zip")
    require(set(proof["assets"]) == expected_files and proof["installation"] >= 10, "Incomplete package tests")
    suites = proof["suites"]
    require(suites.keys() == EXPECTED.keys() and all(suites[n]["checks"] >= k for n, k in EXPECTED.items()),
            "Incomplete command suite")
    require(proof["native_cases"] == {name: sorted(NATIVE) for name in ("workspace_write", "read_only")}
            and proof["native_execution"] is (system != "Windows"), "Incorrect isolation coverage")
    require(proof["appcontainer"] >= 6 if system == "Windows" else proof["appcontainer"] == 0, "AppContainer")
    require(min(proof["desktop"]["width"], proof["desktop"]["height"]) >= 300, "Missing desktop screenshot")
    require(proof["inventory"] > 0, "Empty dependency graph")
    for digest in [proof["binary_sha256"], proof["desktop"]["sha256"], *proof["reports"].values(),
                   *proof["assets"].values(), *(row["report_sha256"] for row in suites.values())]:
        require(re.fullmatch("[a-f0-9]{64}", digest), "Invalid SHA-256")
    expected_reports = {"contracts/acceptance-public.json", "installation/package.json",
                        "inventory/inventory.json", "native-results.json"}
    if system == "Windows":
        expected_reports.add("isolated/appcontainer.json")
    if "update" in proof:
        update = proof["update"]
        expected_reports.add("update-results.json")
        require(re.fullmatch("[0-9a-f]{64}", update["previous_binary_sha256"])
                and update["previous_binary_sha256"] != proof["binary_sha256"] and update["sessions"] > 0
                and update["events"] == ["installed_previous_and_read_history", "invalid_update_preserved_active",
                "installed_candidate_and_read_same_history", "rolled_back_and_read_same_history",
                "detected_installed_binary_corruption"], "Insufficient upgrade checks")
    require(set(proof["reports"]) == expected_reports, "Missing report")
    return sum(r["checks"] for r in suites.values())


def collect(directory, arch):
    spec = importlib.util.spec_from_file_location("verify_release", ROOT / "scripts/verify-release.py")
    release = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(release)
    run = read(directory / "run.json")
    system = SYSTEMS[arch]
    require(run["displayTitle"] == f"Packages · {arch} · main" and run["headBranch"] == "main"
            and run["event"] == "workflow_dispatch" and run["conclusion"] == "success",
            "Not a successful main-branch package run")
    job, = run["jobs"]
    require(job["conclusion"] == "success" and REQUIRED <= {s["name"] for s in job["steps"]
            if s["conclusion"] == "success"}, "Missing job steps")
    suffix = f'-{arch}-{run["attempt"]}'
    evidence = directory / ("evidence" + suffix)
    assets = directory / ("packages" + suffix)
    records = {}

    def report(name):
        path = evidence / name
        records[name] = release.file_digest(path)
        return read(path)

    packages = {p.name: release.inspect(p, pair=True) for p in assets.iterdir()}
    filename = f"CodeAgent-{arch}.zip"
    package = packages[filename]
    stamp = package["binary_sha256"]
    install = report("installation/package.json")
    require(install["status"] == "passed" and install["package"]["sha256"] == package["sha256"]
            and len(set(install["tests"])) == len(install["tests"]), "Unverified archive")
    inventory = report("inventory/inventory.json")
    with zipfile.ZipFile(assets / filename) as archive:
        require(install["package"]["manifest"] == release.read(archive, "manifest.json")
                and inventory == release.read(archive, "inventory.json"), "Wrong archive reports")
        for name in release.GRAPH:
            require(archive.read(name) == (evidence / "inventory" / name).read_bytes(), "Wrong inventory")
    tests = report("contracts/acceptance-public.json")
    suites = tests["suites"]
    require(tests["status"] == "passed" and tests["binary_sha256"] == stamp and tests["build"] == inventory["build"]
            and sorted(tests["selected"]) == sorted(suites) and all(r["state"] == "passed" and r["exit"] == 0
            for r in suites.values()) and tests["summary"] == {"passed": len(suites), "failed": 0, "running": 0,
            "pending": 0, "checks": sum(r["checks"] for r in suites.values())}, "Incomplete acceptance")
    native = report("native-results.json")
    require(native["platform"] == system and all(c["passed"] is True for c in native["checks"]), "Native probe failed")
    cases = {}
    for check in native["checks"]:
        cases.setdefault(check["mode"], []).append(check["case"])
    appcontainer = 0
    if system == "Windows":
        isolation = report("isolated/appcontainer.json")
        require(isolation["binary"] == stamp, "Wrong AppContainer executable")
        appcontainer = len({case["name"] for case in isolation["tests"]})
    screen = evidence / "desktop-test/setup.png"
    with screen.open("rb") as stream:
        header = stream.read(24)
    require(header[:16] == b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR", "Wrong screenshot type")
    width, height = struct.unpack(">II", header[16:])
    proof = {
        "schema": 1, "status": "passed", "architecture": arch, "run": run["databaseId"],
        "attempt": run["attempt"], "run_url": run["url"], "commit": run["headSha"],
        "platform": tests["platform"], "build": tests["build"], "binary_sha256": stamp,
        "assets": {n: p["sha256"] for n, p in sorted(packages.items())}, "inventory": inventory["packages"],
        "installation": len(install["tests"]), "native_execution": native["native_execution"],
        "native_cases": {k: sorted(v) for k, v in cases.items()}, "appcontainer": appcontainer,
        "desktop": {"width": width, "height": height, "sha256": release.file_digest(screen)},
        "suites": {k: {n: r[n] for n in ("checks", "report_sha256")} for k, r in sorted(suites.items())},
        "reports": records,
    }
    if (evidence / "update-results.json").is_file():
        require(any(s["name"] == "Upgrade and roll back a saved session" and s["conclusion"] == "success"
                    for s in job["steps"]), "Upgrade step did not pass")
        update = report("update-results.json")
        old, new = update["packages"]
        require(new["sha256"] == stamp and new["archive_sha256"] == package["sha256"]
                and new["build"] == proof["build"], "Update did not install this ZIP")
        proof["update"] = {"previous_binary_sha256": old["sha256"], "sessions": update["session_count"],
                           "events": update["events"]}
    validate(proof)
    return proof


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("architecture", choices=sorted(SYSTEMS))
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    data = json.dumps(collect(args.directory, args.architecture), ensure_ascii=False, indent=2)
    if args.out:
        with args.out.open("x", encoding="utf8", newline="\n") as f:
            f.write(data + "\n")
    else:
        print(data)
