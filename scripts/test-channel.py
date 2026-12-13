"""Offline, real TUF client and binary upgrade against a temporary loopback feed.

Fixture keys exist only in memory. Never distribute this temporary root.
"""
import argparse
import datetime as dt
import http.server
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading

from securesystemslib.signer import CryptoSigner
from tuf.api.metadata import Metadata, Root, Targets, Snapshot, Timestamp, MetaFile, TargetFile

from update_feed import channel, feed_url

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("release", HERE / "package-release.py")
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)
DAY = dt.timedelta(days=1)
NOW = dt.datetime.now(dt.timezone.utc).replace(microsecond=0)
ROLES = ["root", "timestamp", "snapshot", "targets"]


def keys():
    return {name: CryptoSigner.generate_ed25519() for name in ROLES}


def signed(data, *signers):
    envelope = Metadata(data)
    for signer in signers:
        envelope.sign(signer, append=True)
    return envelope.to_bytes()


def trust(roles, v=1, previous=None):
    data = Root(version=v, expires=NOW + 90 * DAY, consistent_snapshot=True)
    for role in ROLES:
        data.add_key(roles[role].public_key, role)
    signers = [roles["root"]]
    if previous:
        signers.append(previous["root"])
    return signed(data, *signers)


def publish(site, roles, v, archive, sequence, expired=False, branch="stable"):
    path = f"{branch}-{release.abi()}.zip"
    target = TargetFile.from_file(path, str(archive), ["sha256"])
    target.unrecognized_fields["custom"] = {"sequence": sequence}
    binary = site / "targets" / (target.hashes["sha256"] + "." + path)
    shutil.copyfile(archive, binary)
    meta = site / "metadata"
    targets = signed(Targets(version=v, expires=NOW + 7 * DAY, targets={path: target}), roles["targets"])
    (meta / f"{v}.targets.json").write_bytes(targets)
    snapshot = signed(Snapshot(version=v, expires=NOW + 3 * DAY,
        meta={"targets.json": MetaFile.from_data(v, targets, ["sha256"])}), roles["snapshot"])
    (meta / f"{v}.snapshot.json").write_bytes(snapshot)
    stamp = signed(Timestamp(version=v, expires=NOW - DAY if expired else NOW + DAY,
        snapshot_meta=MetaFile.from_data(v, snapshot, ["sha256"])), roles["timestamp"])
    (meta / "timestamp.json").write_bytes(stamp)
    return binary


class Server(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        self.server.hits.append(self.path)
        if self.server.redirect:
            self.send_response(302)
            self.send_header("Location", "/forbidden")
            self.end_headers()
        else:
            super().do_GET()

    def log_message(self, *args):
        pass


def main(args):
    events = []
    def passed(test):
        print("PASS", test, flush=True)
        events.append(test)

    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        root = base / "installed"
        site = base / "feed"
        meta = site / "metadata"
        meta.mkdir(parents=True)
        (site / "targets").mkdir()
        roles = keys()
        initial = trust(roles)
        bootstrap = base / "trusted.json"
        bootstrap.write_bytes(initial)
        pin = release.digest(initial)
        one, two = base / "v1.zip", base / "v2.zip"
        a = release.pack(args.previous.resolve(), one)
        b = release.pack(args.candidate.resolve(), two)
        assert a["manifest"]["sha256"] != b["manifest"]["sha256"]
        first, second = a["sha256"], b["sha256"]
        publish(site, roles, 1, one, 1)
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0),
            lambda *p: Server(*p, directory=str(site)))
        server.redirect = False
        server.hits = []
        url = f"http://127.0.0.1:{server.server_port}/"
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            def run(approve=None, folder=root, branch="stable", anchor=pin):
                return channel(release, folder, url, branch, bootstrap, anchor, approve)
            def reject(fn, message=""):
                try:
                    fn()
                except Exception as err:
                    assert message.lower() in str(err).lower(), repr(err)
                    assert type(err).__module__.startswith(("tuf.", "securesystemslib", "builtins")), repr(err)
                    assert not isinstance(err, (AttributeError, TypeError, AssertionError, KeyError, ImportError))
                    return
                raise AssertionError("invalid update succeeded: " + message)
            for addr in ["http://test.invalid", "https://user@example.org", "file:///C:/test",
                         "https://example.org/?secret", "http://127.0.0.1/a/../b", "http://127.0.0.1:8080\\@example.org"]:
                reject(lambda: feed_url(addr))
            reject(lambda: run(anchor="0"*64), "bootstrap")
            assert not server.hits
            passed("source, transport and bootstrap trust enforced before network")
            verified = run()
            assert verified["sha256"] == first and verified["status"] == "verified_metadata"
            assert not any(x.startswith("/targets/") for x in server.hits)
            assert not (root / "current.json").exists()
            reject(lambda: run(branch="beta"))
            reject(lambda: run(second), "review")
            assert not (root / "current.json").exists()
            passed("metadata-only preview, channel isolation, exact package approval")
            installed = run(first)["installation"]
            assert installed["active"] == a["manifest"]["sha256"]
            prior = (root / "current.json").read_bytes()
            passed("signed TUF targets and executable installed with self-check")
            updated = keys()
            (meta / "2.root.json").write_bytes(trust(updated, 2))
            reject(run)
            assert (root / "current.json").read_bytes() == prior
            (meta / "2.root.json").write_bytes(trust(updated, 2, roles))
            binary = publish(site, updated, 2, two, 2)
            assert run()["sha256"] == second
            passed("old and new root signatures required for key rotation")
            reject(lambda: run(first), "review")
            with binary.open("ab") as damaged:
                damaged.write(b"extra")
            reject(lambda: run(second))
            assert (root / "current.json").read_bytes() == prior
            shutil.copyfile(two, binary)
            passed("candidate changed or corrupted after review leaves active pointer unchanged")
            stamp = meta / "timestamp.json"
            original = stamp.read_bytes()
            stamp.write_bytes(signed(Timestamp(version=3, expires=NOW + DAY), roles["timestamp"]))
            reject(run)
            stamp.write_bytes(original)
            passed("retired metadata key rejected")
            server.redirect = True
            reject(run)
            server.redirect = False
            assert "/forbidden" not in server.hits
            passed("redirect not followed")
            cmd = [sys.executable, str(HERE / "package-release.py"), "update", str(root), "--url", url,
                   "--channel", "stable", "--bootstrap", str(bootstrap), "--root-sha256", pin,
                   "--approve", second]
            active = json.loads(subprocess.check_output(cmd, timeout=150))["installation"]
            assert active["active"] == b["manifest"]["sha256"] and active["previous"] == installed["active"]
            restored = release.install("rollback", root)
            assert restored["active"] == installed["active"]
            passed("CLI verified update across restart and explicit local rollback")
            publish(site, updated, 3, one, 1)
            reject(lambda: run(first), "rollback")
            publish(site, updated, 4, one, 2)
            reject(lambda: run(first), "sequence")
            publish(site, updated, 5, two, 3, expired=True)
            reject(run, "expired")
            assert release.install("status", root)["active"] == installed["active"]
            passed("replay floor survives local rollback, conflicting sequence and expired data rejected")
            args.report.parent.mkdir(parents=True, exist_ok=True)
            args.report.write_text(json.dumps({"schema": 1, "events": events, "platform": release.abi(),
                "packages": [a["manifest"], b["manifest"]], "feed": "loopback",
                "keys": "temporary ed25519"}, indent=2) + "\n", encoding="utf-8")
        finally:
            server.shutdown()
            thread.join(timeout=10)
            server.server_close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--previous", required=True, type=Path)
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--report", required=True, type=Path)
    main(parser.parse_args())
